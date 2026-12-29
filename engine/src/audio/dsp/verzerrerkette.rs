//! Verzerrerkette: ein Vollsignal-Insert der Effektfolge für Acid, Bässe und Synths — in der Oberfläche „Verzerrer“, im
//! Projekt `distortionChain`.
//!
//! Signalweg je Kanal und Frame: Split an der Körpergrenze f_k (Linkwitz-Riley 4. Ordnung aus Butterworth-SVF, Summe =
//! Allpass), Biss, Hochtasten, Stufe A, Gleichanteilsperre, Stufe B, Heruntertasten, Glanz und Nachhochpass.

use core::f32::consts::{PI, SQRT_2};

/// Latenz des Nasswegs in Frames bei jeder Abtastrate: je 35 Hochratenframes Gruppenlaufzeit für Hoch- und
/// Heruntertasten (35 Frames) und vier Pipelineregister (siehe [`frame`]).
pub(crate) const LATENZ_FRAMES: usize = 39;

pub(crate) const SPLIT_HZ: usize = 0;
pub(crate) const BODY_DB: usize = 1;
pub(crate) const BITE_HZ: usize = 2;
pub(crate) const DISTORTION_DB: usize = 3;
pub(crate) const HARDNESS: usize = 4;
pub(crate) const ASYMMETRY: usize = 5;
pub(crate) const TONE_HZ: usize = 6;
pub(crate) const TIGHTNESS: usize = 7;
pub(crate) const MIX: usize = 8;
pub(crate) const PARAMETER_COUNT: usize = 9;

/// Ein Regler: Schlüssel im Projekt (`Effect.parameters`, Mischung = `Effect.mix`), Bereich und Vorgabe.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ParameterInfo {
    pub(crate) name: &'static str,
    pub(crate) min: f32,
    pub(crate) max: f32,
    pub(crate) default: f32,
}

/// Die Tafel der Regler. Untergrenze 20 Hz bei Körpergrenze und Biss heißt „aus“, −60 dB beim Körper heißt „aus“.
pub(crate) const PARAMETERS: [ParameterInfo; PARAMETER_COUNT] = [
    ParameterInfo {
        name: "splitHz",
        min: 20.0,
        max: 300.0,
        default: 150.0,
    },
    ParameterInfo {
        name: "bodyDb",
        min: -60.0,
        max: 6.0,
        default: 0.0,
    },
    ParameterInfo {
        name: "biteHz",
        min: 20.0,
        max: 900.0,
        default: 500.0,
    },
    ParameterInfo {
        name: "distortionDb",
        min: 0.0,
        max: 40.0,
        default: 24.0,
    },
    ParameterInfo {
        name: "hardness",
        min: 0.0,
        max: 1.0,
        default: 0.25,
    },
    ParameterInfo {
        name: "asymmetry",
        min: 0.0,
        max: 0.5,
        default: 0.15,
    },
    ParameterInfo {
        name: "toneHz",
        min: 2000.0,
        max: 16000.0,
        default: 6500.0,
    },
    ParameterInfo {
        name: "tightness",
        min: 0.0,
        max: 1.0,
        default: 0.5,
    },
    ParameterInfo {
        name: "mix",
        min: 0.0,
        max: 1.0,
        default: 0.8,
    },
];

/// Index eines Reglers nach seinem Schlüssel.
pub(crate) fn parameter_index(name: &str) -> Option<usize> {
    PARAMETERS.iter().position(|p| p.name == name)
}

/// Die Vorgaben als Werteblock.
pub(crate) fn default_values() -> [f32; PARAMETER_COUNT] {
    let mut w = [0.0; PARAMETER_COUNT];
    let mut i = 0;
    while i < PARAMETER_COUNT {
        w[i] = PARAMETERS[i].default;
        i += 1;
    }
    w
}

// ------------------------------------------------------------------------------------------------ Konstanten

/// Halbband: firwin(71, 24000, kaiser(9,0), fs = 96000), SciPy 1.15.2. Die Taps in den Abständen 1, 3, 5, … 35
/// von der Mitte (die Mitte ist 0,5, alle geraden Abstände sind null); Summe 0,25.
// Zehn signifikante Stellen; der Übersetzer rundet sie auf denselben f32-Wert wie die kürzeste Darstellung.
#[allow(clippy::excessive_precision)]
const HB: [f32; 18] = [
    3.172087675e-01,
    -1.028417226e-01,
    5.835787314e-02,
    -3.831372881e-02,
    2.659739254e-02,
    -1.883903346e-02,
    1.336400976e-02,
    -9.383757588e-03,
    6.465232263e-03,
    -4.337717406e-03,
    2.812573861e-03,
    -1.747274051e-03,
    1.028697469e-03,
    -5.652624759e-04,
    2.830887291e-04,
    -1.238297962e-04,
    4.300719691e-05,
    -8.316249031e-06,
];
/// Fensterlänge der Polyphasen: 36 Basisframes.
const WIN: usize = 36;
/// Gelesen werden 40 Werte am Stück (zwei Skalarprodukte zu je 20, die letzten zwei Taps sind null); der doppelte Ring
/// hat dafür 2·36 + 4 Plätze.
const WIN_LESEN: usize = 40;
const UP_RING: usize = 2 * WIN + 4;
/// Linke Hälfte des Halbbands rückwärts (Gewicht von w[j], j = 0 … 17) und rechte vorwärts (w[18 + i]), je auf 20.
const HB_LINKS: [f32; 20] = {
    let mut t = [0.0f32; 20];
    let mut j = 0;
    while j < 18 {
        t[j] = HB[17 - j];
        j += 1;
    }
    t
};
const HB_RECHTS: [f32; 20] = {
    let mut t = [0.0f32; 20];
    let mut i = 0;
    while i < 18 {
        t[i] = HB[i];
        i += 1;
    }
    t
};
/// Ring der Verzögerungen (Maske 63 ≥ Latenz 35).
const RING: usize = 64;
const RING_MASK: usize = RING - 1;
/// Ring der ungeraden Hochratenwerte für die Mitte des Abwärtsfilters (Abstand 18, Maske 31).
const ODD_RING: usize = 32;

/// Kontrolltakt der Filterkoeffizienten und der Denormal-Säuberung.
const CONTROL: u32 = 8;
/// Rampen: kürzeste, längste, Vorgabe (ohne vorigen Wert) und der Abstand, ab dem ein Wert als neuer Griff gilt.
const RAMP_MIN_S: f32 = 0.005;
const RAMP_MAX_S: f32 = 0.050;
const RAMP_DEFAULT_S: f32 = 0.030;
const RAMP_NEW_GESTURE_S: f32 = 0.080;
/// Gleichanteilsperre der Summe.
const DC_HZ: f32 = 7.0;
/// Zwischenfilter vor Stufe B.
const B_HP_HZ: f32 = 80.0;
const B_LP_HZ: f32 = 6000.0;
/// Bandbreite der weichen Stufe: Produkt aus Verstärkung und Grenzfrequenz (Vorbild Diodenstufe, 0,7 MHz).
const GAIN_BANDWIDTH_HZ: f32 = 700_000.0;
const VOR_TP_MAX_HZ: f32 = 16_000.0;
/// ADAA: Unter diesem Abstand der Argumente gilt das Mittel der Kennlinie (Auslöschung im Differenzenquotienten).
const ADAA_EPS: f64 = 1.0e-5;
const ENV_ATTACK_S: f32 = 0.001;
const ENV_RELEASE_S: f32 = 0.005;
const ENV_PEAK_S: f32 = 0.5;
/// Schwelle der Straffung: −24 dB bei 0, −12 dB ab ½. Über ½ steigt sie nicht
/// weiter, dort wird der Expander steiler.
const STRAFF_SCHWELLE_DB: f32 = -24.0;
const STRAFF_SCHWELLE_MAX_DB: f32 = -12.0;
/// Nach so viel Stille am Eingang ruht die Kette (alle Zustände sind dann unter −90 dB und werden genullt).
const REST_S: f32 = 0.25;

/// Pegel des Nasswegs über die Zerrung (0, 5, … 40 dB), linear interpoliert.
const LEVEL: [f32; 9] = [
    1.8692, 1.1326, 0.7134, 0.4691, 0.3614, 0.2947, 0.2591, 0.2264, 0.2064,
];

// ------------------------------------------------------------------------------------------------ Rechenbausteine

const LN_2: f64 = core::f64::consts::LN_2;

/// g(a) = ln(1 + e^(-2a)) in 76 Abschnitten zu 1/4, Polynom 7. Grades in u = 4a - (j + 1/2). Groesster Fehler
/// 2.6e-12, der Ableitung 1.3e-09, Sprung an den Grenzen 2.9e-12.
// 18 Stellen je Koeffizient; der Übersetzer rundet auf denselben f64-Wert wie die kürzeste Darstellung.
#[allow(clippy::excessive_precision)]
const G_TAFEL: [[f64; 8]; 76] = [
    [
        5.75939419881287717e-01,
        -2.18911749557381380e-01,
        3.07667600293116128e-02,
        -6.37656464731628514e-04,
        -3.05613105824553808e-04,
        1.55709264539893866e-05,
        4.69138927883250205e-06,
        -3.76925186174048629e-07,
    ],
    [
        3.86871006114163807e-01,
        -1.60410650412599998e-01,
        2.72368743144777437e-02,
        -1.62675585961033486e-03,
        -1.74414326334249080e-04,
        3.28340891382339350e-05,
        7.71267153254484371e-07,
        -6.02575823904771929e-07,
    ],
    [
        2.51929081343651440e-01,
        -1.11350069412596120e-01,
        2.16380985944282511e-02,
        -2.00008056590647576e-03,
        -1.74179950932496009e-05,
        2.69326714263939948e-05,
        -2.21560276258969637e-06,
        -2.09491474834067075e-07,
    ],
    [
        1.60224150437442453e-01,
        -7.40235990157151191e-02,
        1.57661532308570329e-02,
        -1.84964727554222386e-03,
        7.98882889396779477e-05,
        1.18739278898161160e-05,
        -2.38406395425272379e-06,
        1.13565249648672775e-07,
    ],
    [
        1.00206558916897059e-01,
        -4.76747324495108427e-02,
        1.07822430361311228e-02,
        -1.45434681294677459e-03,
        1.08373682981777227e-04,
        6.38122616081204797e-07,
        -1.30324526992353619e-06,
        1.61261141329305273e-07,
    ],
    [
        6.19675890034755775e-02,
        -3.00433250870101934e-02,
        7.05953054515786466e-03,
        -1.03519391450292847e-03,
        9.72372910116592597e-05,
        -4.17036024868977506e-06,
        -3.86369990224011311e-07,
        9.56376169369832629e-08,
    ],
    [
        3.80413716879524355e-02,
        -1.86634436720782317e-02,
        4.49169883149560731e-03,
        -6.92729428106168138e-04,
        7.34021342253949043e-05,
        -4.92531409213015081e-06,
        5.72246552366095652e-08,
        3.58464333771735321e-08,
    ],
    [
        2.32454643724942824e-02,
        -1.14886849550210994e-02,
        2.80617628889143905e-03,
        -4.46203198292843134e-04,
        5.05875580031484164e-05,
        -4.07501132038134983e-06,
        1.87404300966420525e-07,
        5.63089486149692758e-09,
    ],
    [
        1.41634569315230909e-02,
        -7.03181352162627823e-03,
        1.73323017738617052e-03,
        -2.80746528558237229e-04,
        3.31049215434448121e-05,
        -2.92542256474792595e-06,
        1.82384248148537101e-07,
        -4.89877294285179315e-09,
    ],
    [
        8.61448376217445466e-03,
        -4.28874270685709619e-03,
        1.06298901985258862e-03,
        -1.74125578874466391e-04,
        2.10156560763938362e-05,
        -1.95446024076062486e-06,
        1.39085599926147525e-07,
        -6.66470967303212175e-09,
    ],
    [
        5.23379815173706520e-03,
        -2.61006284677936734e-03,
        6.49109498426503340e-04,
        -1.07055438535081510e-04,
        1.31017561136245792e-05,
        -1.25480452861648217e-06,
        9.55992094375801306e-08,
        -5.55848522765245517e-09,
    ],
    [
        3.17772647140415190e-03,
        -1.58634142124247169e-03,
        3.95327116497382492e-04,
        -6.54697701236110069e-05,
        8.07968326628147665e-06,
        -7.87313425593128002e-07,
        6.22983790110609315e-08,
        -3.96657107160081151e-09,
    ],
    [
        1.92859320421503717e-03,
        -9.63367331663576073e-04,
        2.40377795164051960e-04,
        -3.99085843795932843e-05,
        4.95007811730612149e-06,
        -4.87345111072068349e-07,
        3.94143769288923740e-08,
        -2.63347743612030213e-09,
    ],
    [
        1.17019467585160282e-03,
        -5.84755132527624137e-04,
        1.46017814227700801e-04,
        -2.42793792148614327e-05,
        3.02070902155659059e-06,
        -2.99237625379922267e-07,
        2.45144916588557682e-08,
        -1.68300662295450841e-09,
    ],
    [
        7.09922334337394450e-04,
        -3.54835199550198590e-04,
        8.86458461230092655e-05,
        -1.47533378809987323e-05,
        1.83892547302860817e-06,
        -1.82847091571847198e-07,
        1.50947453148031452e-08,
        -1.05277964124184130e-09,
    ],
    [
        4.30649797637614666e-04,
        -2.15278540662245478e-04,
        5.37964628948038115e-05,
        -8.95835631547006739e-06,
        1.11786249606124877e-06,
        -1.11400979118519983e-07,
        9.23902446214874663e-09,
        -6.50410059144235323e-10,
    ],
    [
        2.61224435227031448e-04,
        -1.30595159547820165e-04,
        3.26402624348106035e-05,
        -5.43720195477870143e-06,
        6.78938164962650113e-07,
        -6.77519559778155811e-08,
        5.63461206859461162e-09,
        -3.98881427887687375e-10,
    ],
    [
        1.58448771445676218e-04,
        -7.92181095512385771e-05,
        1.98013896922035777e-05,
        -3.29918585630186226e-06,
        4.12135679203477145e-07,
        -4.11613652485237624e-08,
        3.42894167920659771e-09,
        -2.43553094358972596e-10,
    ],
    [
        9.61070336322035013e-05,
        -4.80512077497217678e-05,
        1.20116475141233649e-05,
        -2.00155646554390143e-06,
        2.50097656748064364e-07,
        -2.49905660306207200e-08,
        2.08394883641216347e-09,
        -1.48319467818680576e-10,
    ],
    [
        5.82929646628185149e-05,
        -2.91456328305600726e-05,
        7.28598349561118610e-06,
        -1.21418901041615650e-06,
        1.51737798348422675e-07,
        -1.51667226390775345e-08,
        1.26552168917826148e-09,
        -9.01800994990154110e-11,
    ],
    [
        3.53568757886062868e-05,
        -1.76781253708665398e-05,
        4.41937509799743823e-06,
        -7.36510430664313111e-07,
        9.20505166597014725e-08,
        -9.20245977467301635e-09,
        7.68145529822516841e-10,
        -5.47779113735380528e-11,
    ],
    [
        2.14451783670444812e-05,
        -1.07224742104535147e-05,
        2.68056107499217315e-06,
        -4.46741016763113180e-07,
        5.58376747475451710e-08,
        -5.58281673147809077e-09,
        4.66112775980575996e-10,
        -3.32542743342045875e-11,
    ],
    [
        1.30072130598666034e-05,
        -6.50356423323590464e-06,
        1.62586991505653627e-06,
        -2.70971269328123935e-07,
        3.38695479341227402e-08,
        -3.38660674135092543e-09,
        2.82788570338254834e-10,
        -2.01807043298529753e-11,
    ],
    [
        7.88929370661745805e-06,
        -3.94463129312125214e-06,
        9.86150046209206372e-07,
        -1.64355747369343795e-07,
        2.05437603491795765e-08,
        -2.05424904230156954e-09,
        1.71548223976830646e-10,
        -1.22442386091270466e-11,
    ],
    [
        4.78510594347714488e-06,
        -2.39254724744428396e-06,
        5.98133951532269001e-07,
        -9.96880376776769557e-08,
        1.24607299483902294e-08,
        -1.24602691017753134e-09,
        1.04059663229988360e-10,
        -7.42799658587367679e-12,
    ],
    [
        2.90231619691808676e-06,
        -1.45115599260508031e-06,
        3.62787946323959022e-07,
        -6.04643066235119668e-08,
        7.55792859084317446e-09,
        -7.55776291810200673e-10,
        6.31192057171450642e-11,
        -4.50585142114379248e-12,
    ],
    [
        1.76034476274320774e-06,
        -8.80171606670957431e-07,
        2.20042514983711948e-07,
        -3.66736233062362226e-08,
        4.58415729235336745e-09,
        -4.58409867899224610e-10,
        3.82851416584964401e-11,
        -2.73313966944743787e-12,
    ],
    [
        1.06770344003610133e-06,
        -5.33851435021900457e-07,
        1.33462716661385597e-07,
        -2.22437385656574163e-08,
        2.78044735295747451e-09,
        -2.78042721096503301e-10,
        2.32216302935815624e-11,
        -1.65780627073286466e-12,
    ],
    [
        6.47595007892611415e-07,
        -3.23797399102358018e-07,
        8.09492975986213030e-08,
        -1.34915320983240567e-08,
        1.68643223489603897e-09,
        -1.68642568558138601e-10,
        1.40848214168209885e-11,
        -1.00553766702038436e-12,
    ],
    [
        3.92786277406401121e-07,
        -1.96393100133458136e-07,
        4.90982558970942414e-08,
        -8.18303620456482220e-09,
        1.02287494098969502e-09,
        -1.02287305433031899e-10,
        8.54294618986978065e-12,
        -6.09899175434136621e-13,
    ],
    [
        2.38236938371054910e-07,
        -1.19118454996633207e-07,
        2.97796067448391826e-08,
        -4.96326541586863757e-09,
        6.20405779817443669e-10,
        -6.20405403686428124e-11,
        5.18158453156110979e-12,
        -3.69925986544450464e-13,
    ],
    [
        1.44498014170658106e-07,
        -7.22490018656004828e-08,
        1.80622479112036365e-08,
        -3.01037377578761799e-09,
        3.76295409081934736e-10,
        -3.76295461931231887e-11,
        3.14279940911770933e-12,
        -2.24373091720769827e-13,
    ],
    [
        8.76424783535747646e-08,
        -4.38212372566017015e-08,
        1.09553083872165062e-08,
        -1.82588440748181769e-09,
        2.28234806511627926e-10,
        -2.28234939679024381e-11,
        1.90620772205080073e-12,
        -1.36090330627933212e-13,
    ],
    [
        5.31578511312082365e-08,
        -2.65789248592347496e-08,
        6.64473088173611630e-09,
        -1.10745502699007029e-09,
        1.38431445949823045e-10,
        -1.38431564888363032e-11,
        1.15617471617369853e-12,
        -8.25431438694970836e-14,
    ],
    [
        3.22418668527028886e-08,
        -1.61209331665093606e-08,
        4.03023317390481269e-09,
        -6.71705484320207254e-10,
        8.39629302865819302e-11,
        -8.39630164110126268e-12,
        7.01255883467062780e-13,
        -5.00650343122736937e-14,
    ],
    [
        1.95556808965802723e-08,
        -9.77784035270969430e-09,
        2.44446004778599202e-09,
        -4.07409991211020644e-10,
        5.09260966663657290e-11,
        -5.09261540993023493e-12,
        4.25333367769340015e-13,
        -3.03659956337951128e-14,
    ],
    [
        1.18611200809656292e-08,
        -5.93056000532686100e-09,
        1.48263998824141931e-09,
        -2.47106658348473107e-10,
        3.08882409082795854e-11,
        -3.08882776334973481e-12,
        2.57977793637840454e-13,
        -1.84179182864153999e-14,
    ],
    [
        7.19413300442631044e-09,
        -3.59706648928373743e-09,
        8.99266618578116000e-10,
        -1.49877767305069652e-10,
        1.87346658350466875e-11,
        -1.87346888299397911e-12,
        1.56471464398286660e-13,
        -1.11710313444252448e-14,
    ],
    [
        4.36346224341088194e-09,
        -2.18173111695123115e-09,
        5.45432778511622309e-10,
        -9.09054621092068436e-11,
        1.13631494856127981e-11,
        -1.13631636804142638e-12,
        9.49047496897481197e-14,
        -6.77557663431418026e-15,
    ],
    [
        2.64657363539910519e-09,
        -1.32328681595194537e-09,
        3.30821704115507297e-10,
        -5.51369502832433276e-11,
        6.89209864873430917e-12,
        -6.89210735270425203e-13,
        5.75626431125302196e-14,
        -4.10959548997284148e-15,
    ],
    [
        1.60522805389248040e-09,
        -8.02614026304162550e-10,
        2.00653506862337101e-10,
        -3.34422509691447965e-11,
        4.18026917504248171e-12,
        -4.18027448824854765e-13,
        3.49135090633225454e-14,
        -2.49259604113722567e-15,
    ],
    [
        9.73620030824105903e-10,
        -4.86810015176348456e-10,
        1.21702504044603700e-10,
        -2.02837505938578934e-11,
        2.53546143332606945e-12,
        -2.53546466791245646e-13,
        2.11761141077792951e-14,
        -1.51183607326925795e-15,
    ],
    [
        5.90530399718292527e-10,
        -2.95265199772741252e-10,
        7.38163001234075603e-11,
        -1.23027166479763172e-11,
        1.53783510055595265e-12,
        -1.53783706824347381e-13,
        1.28439626022295435e-14,
        -9.16974681170574658e-16,
    ],
    [
        3.58174792963113054e-10,
        -1.79087396449955849e-10,
        4.47718492322030060e-11,
        -7.46197485167938377e-12,
        9.32744139797967808e-13,
        -9.32745335358502674e-14,
        7.79025717475546674e-15,
        -5.56173268111961634e-16,
    ],
    [
        2.17243993483661024e-10,
        -1.08621996730317424e-10,
        2.71554992590178369e-11,
        -4.52591653210781778e-12,
        5.65737919078355141e-13,
        -5.65738644425692859e-14,
        4.72502988299223166e-15,
        -3.37336218139504702e-16,
    ],
    [
        1.31765142691883541e-10,
        -6.58825713417747705e-11,
        1.64706428832125523e-11,
        -2.74510714095341460e-12,
        3.43137393529021708e-13,
        -3.43137834414220147e-14,
        2.86587547373619983e-15,
        -2.04604593587759314e-16,
    ],
    [
        7.99195989261091335e-11,
        -3.99597994615629210e-11,
        9.98994989488190660e-12,
        -1.66499164553292894e-12,
        2.08123349756546484e-13,
        -2.08123617014156228e-14,
        1.73824134277309672e-15,
        -1.24099008860464381e-16,
    ],
    [
        4.84736870613841854e-11,
        -2.42368435301684163e-11,
        6.05921090062024622e-12,
        -1.00986848130919809e-12,
        1.26233192658733933e-13,
        -1.26233354701322081e-14,
        1.05429667504851120e-15,
        -7.52698755569691025e-17,
    ],
    [
        2.94007773923254695e-11,
        -1.47003886959853724e-11,
        3.67509718503130486e-12,
        -6.12516196236409120e-13,
        7.65643016331634216e-14,
        -7.65644000386274205e-15,
        6.39463256104853781e-16,
        -4.56534678178959914e-17,
    ],
    [
        1.78324729079345950e-11,
        -8.91623645391124795e-12,
        2.22905912019656430e-12,
        -3.71509852606226606e-13,
        4.64385963852740013e-14,
        -4.64386560110827174e-15,
        3.87854067960487041e-16,
        -2.76902382734045780e-17,
    ],
    [
        1.08159415571951782e-11,
        -5.40797077858257625e-12,
        1.35199269873029121e-12,
        -2.25332115997046816e-13,
        2.81664325028603970e-14,
        -2.81664686854852147e-15,
        2.35245385106140465e-16,
        -1.67949758956031706e-17,
    ],
    [
        6.56020016811283884e-12,
        -3.28010008405429250e-12,
        8.20025023494524870e-13,
        -1.36670836972465707e-13,
        1.70838048882306382e-14,
        -1.70838268304242261e-15,
        1.42683538932923149e-16,
        -1.01866696865864335e-17,
    ],
    [
        3.97896253581754340e-12,
        -1.98948126791005488e-12,
        4.97370318483555262e-13,
        -8.28950529131378123e-14,
        1.03618514496734328e-14,
        -1.03618647665397372e-15,
        8.65419404172794566e-17,
        -6.17852549661072207e-18,
    ],
    [
        2.41336277182315643e-12,
        -1.20668138591330104e-12,
        3.01670347392290971e-13,
        -5.02783911306111644e-14,
        6.28478059536327067e-15,
        -6.28478867626838692e-16,
        5.24903410907612439e-17,
        -3.74746401019391267e-18,
    ],
    [
        1.46377851412050357e-12,
        -7.31889257061641592e-13,
        1.82972314819919610e-13,
        -3.04953857419276576e-14,
        3.81191212081246645e-15,
        -3.81191701595181548e-16,
        3.18370008734440330e-17,
        -2.27295335695281153e-18,
    ],
    [
        8.87826547842943378e-13,
        -4.43913273922444070e-13,
        1.10978318816999950e-13,
        -1.84963864322447375e-14,
        2.31204157340910590e-15,
        -2.31204454591535196e-16,
        1.93101171893586921e-17,
        -1.37861498444236903e-18,
    ],
    [
        5.38494021773664276e-13,
        -2.69247010887468427e-13,
        6.73117529259260863e-14,
        -1.12186254650847638e-14,
        1.40232410076874883e-15,
        -1.40232590202198303e-16,
        1.17121781959405318e-17,
        -8.36172686196938597e-19,
    ],
    [
        3.26613134277724338e-13,
        -1.63306567139265006e-13,
        4.08266419085908120e-14,
        -6.80444030441638939e-15,
        8.50552561997931664e-16,
        -8.50553654349706969e-17,
        7.10379509905545199e-18,
        -5.07164389288539206e-19,
    ],
    [
        1.98100879804291841e-13,
        -9.90504399023965889e-14,
        2.47626100506755760e-14,
        -4.12710166681704411e-15,
        5.15886206544513015e-16,
        -5.15886868921909120e-17,
        4.30866954354191443e-18,
        -3.07610788822877719e-19,
    ],
    [
        1.20154257317354913e-13,
        -6.00771286588317829e-14,
        1.50192822102443924e-14,
        -2.50321369667581669e-15,
        3.12900801202560834e-16,
        -3.12901203061180065e-17,
        2.61334015003468461e-18,
        -1.86575343449857596e-19,
    ],
    [
        7.28772409579785021e-14,
        -3.64386204790838070e-14,
        9.10965514739092054e-15,
        -1.51827585484560873e-15,
        1.89783929372978501e-16,
        -1.89784173166111917e-17,
        1.58507094183069035e-18,
        -1.13163658621841662e-19,
    ],
    [
        4.42022810362798802e-14,
        -2.21011405181976027e-14,
        5.52528514630223145e-15,
        -9.20880855864942527e-16,
        1.15109771883148738e-16,
        -1.15109919812642799e-17,
        9.61394129142984154e-19,
        -6.86372112570569411e-20,
    ],
    [
        2.68100386777382955e-14,
        -1.34050193389042158e-14,
        3.35125484488721191e-15,
        -5.58542473025652483e-16,
        6.98176058797034458e-17,
        -6.98176954857951782e-18,
        5.83115015341700534e-19,
        -4.16306043625102057e-20,
    ],
    [
        1.62611104461299135e-14,
        -8.13055522308629543e-15,
        2.03263881193463251e-15,
        -3.38773134641023331e-16,
        4.23465185537018600e-17,
        -4.23465729701348834e-18,
        3.53677135487712747e-19,
        -2.52502213419353574e-20,
    ],
    [
        9.86286204655120654e-15,
        -4.93143102328900917e-15,
        1.23285775955995257e-15,
        -2.05476292835432941e-16,
        2.56844618381769096e-17,
        -2.56844956982768303e-18,
        2.14516017797838834e-19,
        -1.53148451446358373e-20,
    ],
    [
        5.98212822374940733e-15,
        -2.99106411188284313e-15,
        7.47766030237802756e-16,
        -1.24627671448736191e-16,
        1.55784135824055586e-17,
        -1.55784341218033923e-18,
        1.30110543635844860e-19,
        -9.28892323947939323e-21,
    ],
    [
        3.62834417803629579e-15,
        -1.81417208902308616e-15,
        4.53543023630849973e-16,
        -7.55905037822480615e-17,
        9.44878546734527105e-18,
        -9.44879792719185121e-19,
        7.89160338140407345e-20,
        -5.63401600939103634e-21,
    ],
    [
        2.20070198796884930e-15,
        -1.10035099398742193e-15,
        2.75087749330869356e-16,
        -4.58479581270311377e-17,
        5.73097808309405151e-18,
        -5.73098564122639202e-19,
        4.78649938564110535e-20,
        -3.41720347169803308e-21,
    ],
    [
        1.33479322859365088e-15,
        -6.67396614298644354e-16,
        1.66849154080517232e-16,
        -2.78081922892288718e-17,
        3.47601391749798673e-18,
        -3.47601850478883564e-19,
        2.90315864334968411e-20,
        -2.07263794576120862e-21,
    ],
    [
        8.09593017518862903e-16,
        -4.04796508760534427e-16,
        1.01199127496952834e-16,
        -1.68665212146214138e-17,
        2.10830901454811197e-18,
        -2.10831179525243096e-19,
        1.76085472605631299e-20,
        -1.25711884308900951e-21,
    ],
    [
        4.91042987014457634e-16,
        -2.45521493507897130e-16,
        6.13803735630685175e-17,
        -1.02300622393819117e-17,
        1.27875405747936475e-18,
        -1.27875574265349643e-19,
        1.06801237735086292e-20,
        -7.62481396550421265e-22,
    ],
    [
        2.97832626861141114e-16,
        -1.48916313430976328e-16,
        3.72290784706174002e-17,
        -6.20484639894408532e-18,
        7.75603542076369336e-19,
        -7.75604564903755210e-20,
        6.47782256603007842e-21,
        -4.62468178451105757e-22,
    ],
    [
        1.80644619654034543e-16,
        -9.03223098272632973e-17,
        2.25805775252769115e-17,
        -3.76342957976608931e-18,
        4.70427328053376772e-19,
        -4.70427948515651324e-20,
        3.92899798659290359e-21,
        -2.80501115951021092e-22,
    ],
    [
        1.09566500332299312e-16,
        -5.47832501662988369e-17,
        1.36958125830985662e-17,
        -2.28263542580060693e-18,
        2.85328597629547722e-19,
        -2.85328973705277731e-20,
        2.38305774434699568e-21,
        -1.70132583821733506e-22,
    ],
    [
        6.64554417289539715e-17,
        -3.32277208645674582e-17,
        8.30693024132688990e-18,
        -1.38448837069398573e-18,
        1.73060542559994495e-19,
        -1.73060770677268992e-20,
        1.44539757222543602e-21,
        -1.03190629954696412e-22,
    ],
    [
        4.03072629133569285e-17,
        -2.01536314567333918e-17,
        5.03840787945898918e-18,
        -8.39734644840032509e-19,
        1.04966525046742847e-19,
        -1.04966663527823456e-20,
        8.76677951952940406e-22,
        -6.25882494637840555e-23,
    ],
];

/// Ein Abschnitt der Tafel und die lokale Koordinate u in [-1/2, 1/2); jenseits der Tafel `None` (dort ist g < 4e-17).
#[inline]
fn g_abschnitt(a: f64) -> Option<(&'static [f64; 8], f64)> {
    let x = a * 4.0;
    if x.is_nan() || x >= 76.0 {
        return None;
    }
    let j = x as usize;
    G_TAFEL.get(j).map(|c| (c, x - (j as f64 + 0.5)))
}

/// ln cosh(w) = |w| - ln 2 + g(|w|), g aus der Tafel (Estrin-Schema: vier Stufen statt sieben).
/// Kein exp, kein log, keine Division; Fehler 2,6e-12, glatt.
#[inline]
pub(crate) fn ln_cosh(w: f64) -> f64 {
    let a = w.abs();
    let Some((c, u)) = g_abschnitt(a) else {
        return a - LN_2;
    };
    let u2 = u * u;
    let u4 = u2 * u2;
    let g = (c[0] + c[1] * u + u2 * (c[2] + c[3] * u))
        + u4 * ((c[4] + c[5] * u) + u2 * (c[6] + c[7] * u));
    a - LN_2 + g
}

/// tanh(w) als Ableitung derselben Näherung (tanh |w| = 1 + g'(|w|)): Grenzwert des Differenzenquotienten von
/// [`ln_cosh`], darum hebt sich die Stufe bei stehendem Eingang exakt auf. Fehler 1,3e-9.
#[inline]
pub(crate) fn tanh_poly(w: f64) -> f64 {
    let a = w.abs();
    let th = match g_abschnitt(a) {
        Some((c, u)) => {
            let u2 = u * u;
            let d = (c[1] + 2.0 * c[2] * u + u2 * (3.0 * c[3] + 4.0 * c[4] * u))
                + u2 * u2 * ((5.0 * c[5] + 6.0 * c[6] * u) + 7.0 * c[7] * u2);
            1.0 + 4.0 * d
        }
        None => 1.0,
    };
    if w < 0.0 { -th } else { th }
}

/// Stammfunktion der Klemme ±1.
#[inline]
fn clamp_integral(u: f64) -> f64 {
    let a = u.abs();
    if a <= 1.0 { 0.5 * u * u } else { a - 0.5 }
}

/// Der Bereich der Klemme: −1 unter −1, 0 dazwischen, +1 darüber.
#[inline]
fn bereich(u: f64) -> i8 {
    if u > 1.0 {
        1
    } else if u < -1.0 {
        -1
    } else {
        0
    }
}

#[inline]
fn db_to_gain(db: f32) -> f32 {
    (db * (core::f32::consts::LOG2_10 / 20.0)).exp2()
}

/// Pegel des Körpers: −60 dB heißt aus (exakt 0). Unter −54 dB läuft er linear auf 0 aus, damit das Ende einer Rampe
/// nach „aus“ keine Stufe von −60 dB auf null ist; darüber gilt das Hörmaß.
#[inline]
fn koerper_gain(db: f32) -> f32 {
    const AUSLAUF_DB: f32 = -54.0;
    let min = PARAMETERS[BODY_DB].min;
    if db <= min {
        0.0
    } else if db < AUSLAUF_DB {
        db_to_gain(AUSLAUF_DB) * (db - min) / (AUSLAUF_DB - min)
    } else {
        db_to_gain(db)
    }
}

/// Einpol-Glied (TPT): G = g/(1 + g), g = tan(π·f/fs).
#[inline]
fn one_pole_g(hz: f32, fs: f32) -> f32 {
    let g = (PI * hz.min(0.49 * fs) / fs).tan();
    g / (1.0 + g)
}

#[inline]
fn one_pole_lp(s: &mut f32, x: f32, g: f32) -> f32 {
    let v = g * (x - *s);
    let y = v + *s;
    *s = y + v;
    y
}

/// Schwelle der Denormal-Säuberung (−300 dBFS, unhörbar). Die Schwelle nullt beide Partner, bevor einer subnormal
/// werden kann; zwischen zwei Säuberungen (8 Frames) fällt kein Zustand dieser Kette von 1e-15 bis unter 1,2e-38.
pub(crate) const DENORMAL_SCHWELLE: f32 = 1.0e-15;

#[inline]
fn flush(x: &mut f32) {
    if x.abs() < DENORMAL_SCHWELLE {
        *x = 0.0;
    }
}

#[inline]
fn flush64(x: &mut f64) {
    if x.abs() < f64::from(DENORMAL_SCHWELLE) {
        *x = 0.0;
    }
}

/// Eingang beim Eintritt: Werte unter der Schwelle werden 0, damit ein subnormaler Eingang weder durch die Kette läuft
/// noch das Ruhen verhindert.
#[inline]
fn saeubere_eingang(x: f32) -> f32 {
    if !x.is_finite() || x.abs() < DENORMAL_SCHWELLE {
        0.0
    } else {
        x
    }
}

/// Koeffizienten eines Butterworth-SVF (TPT, Simper).
#[derive(Debug, Clone, Copy)]
struct SvfCoef {
    a1: f32,
    a2: f32,
    a3: f32,
}

impl SvfCoef {
    fn butterworth(hz: f32, fs: f32) -> Self {
        let g = (PI * hz.min(0.49 * fs) / fs).tan();
        let a1 = 1.0 / (1.0 + g * (g + SQRT_2));
        let a2 = g * a1;
        Self { a1, a2, a3: g * a2 }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// Ein Schritt: (Tiefpass, Hochpass).
    #[inline]
    fn step(&mut self, x: f32, c: &SvfCoef) -> (f32, f32) {
        let v3 = x - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, x - SQRT_2 * v1 - v2)
    }

    /// Ein Schritt: (Tiefpass, Bandpass). Allpass 2. Ordnung = x − 2k·Bandpass.
    #[inline]
    fn step_lp_bp(&mut self, x: f32, c: &SvfCoef) -> (f32, f32) {
        let v3 = x - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1)
    }

    #[inline]
    fn flush(&mut self) {
        flush(&mut self.ic1);
        flush(&mut self.ic2);
    }
}

/// Die Polyphase des Halbbands: Σ HB[i]·(w[17−i] + w[18+i]) als zwei vorwärts laufende Skalarprodukte zu je 20 (vier
/// Summen nebeneinander, vom Übersetzer vektorisierbar). `win` sind 40 Werte am Stück, w[36…39] tragen Gewicht null.
#[inline(always)]
fn halfband_sum(win: &[f32; WIN_LESEN]) -> f32 {
    let mut s = [0.0f32; 4];
    let mut i = 0;
    while i < 20 {
        s[0] += HB_LINKS[i] * win[i] + HB_RECHTS[i] * win[18 + i];
        s[1] += HB_LINKS[i + 1] * win[i + 1] + HB_RECHTS[i + 1] * win[19 + i];
        s[2] += HB_LINKS[i + 2] * win[i + 2] + HB_RECHTS[i + 2] * win[20 + i];
        s[3] += HB_LINKS[i + 3] * win[i + 3] + HB_RECHTS[i + 3] * win[21 + i];
        i += 4;
    }
    (s[0] + s[1]) + (s[2] + s[3])
}

// ------------------------------------------------------------------------------------------------ Rampen

/// Eine lineare Rampe im Hörmaß des Reglers.
#[derive(Debug, Clone, Copy)]
struct Ramp {
    value: f32,
    target: f32,
    step: f32,
    rest: u32,
    last_set: u64,
    /// Der Abstand davor (Frames): Am Blockraster wechseln die Abstände (bei 60 Werten je Sekunde 10 und 20 ms), die
    /// Rampe dauert anderthalbmal so lange wie der grössere der beiden letzten, damit sie vor dem nächsten Wert nicht endet.
    last_interval: u64,
}

impl Ramp {
    fn at(v: f32) -> Self {
        Self {
            value: v,
            target: v,
            step: 0.0,
            rest: 0,
            last_set: u64::MAX,
            last_interval: 0,
        }
    }

    #[inline]
    fn advance(&mut self) -> bool {
        if self.rest == 0 {
            return false;
        }
        self.rest -= 1;
        self.value = if self.rest == 0 {
            self.target
        } else {
            self.value + self.step
        };
        true
    }
}

/// Wie ein Regler gleitet: in Oktaven (Frequenzen), in dB oder linear.
#[inline]
fn to_domain(index: usize, v: f32) -> f32 {
    match index {
        SPLIT_HZ | BITE_HZ | TONE_HZ => v.max(1.0).log2(),
        _ => v,
    }
}

#[inline]
fn from_domain(index: usize, v: f32) -> f32 {
    match index {
        SPLIT_HZ | BITE_HZ | TONE_HZ => v.exp2(),
        _ => v,
    }
}

// ------------------------------------------------------------------------------------------------ Zustand

#[derive(Debug, Clone, Copy)]
struct Derived {
    drive_a: f64,
    drive_b: f64,
    stage_b: f32,
    bias: f64,
    tanh_bias: f64,
    body_gain: f32,
    mix: f32,
    level: f32,
    theta: f32,
    strength: f32,
    /// Steilheit des Expanders über Straffung ½: 0 = Exponent 2, 1 = Exponent 4.
    steil: f32,
}

#[derive(Debug, Clone, Copy)]
struct Coefficients {
    split: SvfCoef,
    bite: f32,
    pre_lp: f32,
    tone: SvfCoef,
}

/// Der Zustand eines Kanals.
#[derive(Debug, Clone, Copy)]
struct Channel {
    split1: Svf,
    split_lp: Svf,
    bite: f32,
    up: [f32; UP_RING],
    up_pos: usize,
    pre_lp: f32,
    a_w: f64,
    a_l: f64,
    dc_x1: f32,
    dc_y1: f32,
    b_hp: f32,
    b_lp: f32,
    b_u: f64,
    b_active: bool,
    even: [f32; UP_RING],
    even_pos: usize,
    odd: [f32; ODD_RING],
    odd_pos: usize,
    tone1: Svf,
    tone2: Svf,
    post_hp: Svf,
    /// Pipelineregister: Stufe A → Gleichanteil/Stufe B → Heruntertasten → Glanz (je ein Frame).
    pipe_a: [f32; 2],
    pipe_s: [f32; 2],
    pipe_z: f32,
    dry: [f32; RING],
    body: [f32; RING],
    delay_pos: usize,
}

impl Channel {
    fn new(bias: f64) -> Self {
        Self {
            split1: Svf::default(),
            split_lp: Svf::default(),
            bite: 0.0,
            up: [0.0; UP_RING],
            up_pos: 0,
            pre_lp: 0.0,
            a_w: bias,
            a_l: ln_cosh(bias),
            dc_x1: 0.0,
            dc_y1: 0.0,
            b_hp: 0.0,
            b_lp: 0.0,
            b_u: 0.0,
            b_active: false,
            even: [0.0; UP_RING],
            even_pos: 0,
            odd: [0.0; ODD_RING],
            odd_pos: 0,
            tone1: Svf::default(),
            tone2: Svf::default(),
            post_hp: Svf::default(),
            pipe_a: [0.0; 2],
            pipe_s: [0.0; 2],
            pipe_z: 0.0,
            dry: [0.0; RING],
            body: [0.0; RING],
            delay_pos: 0,
        }
    }

    fn flush(&mut self) {
        self.split1.flush();
        self.split_lp.flush();
        flush(&mut self.bite);
        flush(&mut self.pre_lp);
        flush(&mut self.dc_x1);
        flush(&mut self.dc_y1);
        flush(&mut self.b_hp);
        flush(&mut self.b_lp);
        flush64(&mut self.b_u);
        self.tone1.flush();
        self.tone2.flush();
        self.post_hp.flush();
    }

    fn finite(&self) -> bool {
        let s = [
            self.split1.ic1,
            self.split1.ic2,
            self.split_lp.ic1,
            self.split_lp.ic2,
            self.bite,
            self.pre_lp,
            self.dc_y1,
            self.b_hp,
            self.b_lp,
            self.tone1.ic1,
            self.tone1.ic2,
            self.tone2.ic1,
            self.tone2.ic2,
            self.post_hp.ic1,
            self.post_hp.ic2,
            self.pipe_a[0],
            self.pipe_a[1],
            self.pipe_s[0],
            self.pipe_s[1],
            self.pipe_z,
        ];
        s.iter().all(|x| x.is_finite())
            && self.a_w.is_finite()
            && self.a_l.is_finite()
            && self.b_u.is_finite()
    }
}

/// Die Verzerrerkette, Stereo, fester Zustand (rund 3 KB; im Kanal als `Box` wie der Hall).
#[derive(Debug, Clone)]
pub(crate) struct DistortionChain {
    rate: f32,
    rate_hi: f32,
    frame: u64,
    tick: u32,
    ramps: [Ramp; PARAMETER_COUNT],
    moving: bool,
    derived: Derived,
    coef: Coefficients,
    post_hp: SvfCoef,
    dc_r: f32,
    b_hp_g: f32,
    b_lp_g: f32,
    env_attack: f32,
    env_release: f32,
    env_decay: f32,
    env: f32,
    env_max: f32,
    channels: [Channel; 2],
    mono: bool,
    silent: u32,
    rest_frames: u32,
    resting: bool,
    ramp_min: u64,
    ramp_max: u64,
    ramp_default: u64,
    ramp_gesture: u64,
}

impl DistortionChain {
    /// Nur Steuerpfad: baut die Kette mit diesen Reglern (begrenzt) auf ihren Zielen, ohne Rampe.
    pub(crate) fn neu(rate: u32, werte: &[f32; PARAMETER_COUNT]) -> Self {
        let rate = (rate as f32).max(8_000.0);
        let rate_hi = 2.0 * rate;
        let mut ramps = [Ramp::at(0.0); PARAMETER_COUNT];
        for (i, r) in ramps.iter_mut().enumerate() {
            let p = PARAMETERS[i];
            let v = if werte[i].is_finite() {
                werte[i].clamp(p.min, p.max)
            } else {
                p.default
            };
            *r = Ramp::at(to_domain(i, v));
        }
        let coef = Coefficients {
            split: SvfCoef::butterworth(150.0, rate),
            bite: 0.0,
            pre_lp: 0.0,
            tone: SvfCoef::butterworth(6500.0, rate),
        };
        let derived = Derived {
            drive_a: 1.0,
            drive_b: 1.0,
            stage_b: 0.0,
            bias: 0.0,
            tanh_bias: 0.0,
            body_gain: 1.0,
            mix: 1.0,
            level: 1.0,
            theta: 0.0,
            strength: 0.0,
            steil: 0.0,
        };
        let s = |sek: f32| (sek * rate) as u64;
        let mut k = Self {
            rate,
            rate_hi,
            frame: 0,
            tick: 0,
            ramps,
            moving: false,
            derived,
            coef,
            post_hp: SvfCoef::butterworth(150.0, rate),
            dc_r: 1.0 - 2.0 * PI * DC_HZ / rate,
            b_hp_g: one_pole_g(B_HP_HZ, rate_hi),
            b_lp_g: one_pole_g(B_LP_HZ, rate_hi),
            env_attack: 1.0 - (-1.0 / (ENV_ATTACK_S * rate)).exp(),
            env_release: 1.0 - (-1.0 / (ENV_RELEASE_S * rate)).exp(),
            env_decay: (-1.0 / (ENV_PEAK_S * rate)).exp(),
            env: 0.0,
            env_max: 0.0,
            channels: [Channel::new(0.0); 2],
            mono: true,
            silent: 0,
            rest_frames: (REST_S * rate) as u32,
            resting: false,
            ramp_min: s(RAMP_MIN_S),
            ramp_max: s(RAMP_MAX_S),
            ramp_default: s(RAMP_DEFAULT_S),
            ramp_gesture: s(RAMP_NEW_GESTURE_S),
        };
        k.update_derived();
        k.update_coefficients();
        let b = k.derived.bias;
        k.channels = [Channel::new(b); 2];
        k
    }

    /// Ein Regler nach Index: Der Wert wird begrenzt und als Rampe angefahren (Dauer = Abstand zum vorigen Wert).
    #[inline]
    pub(crate) fn setze(&mut self, index: usize, wert: f32) {
        let Some(info) = PARAMETERS.get(index) else {
            return;
        };
        if !wert.is_finite() {
            return;
        }
        let ziel = to_domain(index, wert.clamp(info.min, info.max));
        let frame = self.frame;
        let (min, max, default, gesture) = (
            self.ramp_min,
            self.ramp_max,
            self.ramp_default,
            self.ramp_gesture,
        );
        let Some(r) = self.ramps.get_mut(index) else {
            return;
        };
        // Ohne vorigen Wert (frisch gebaut) gilt der Griff als neu: Vorgaberampe.
        let abstand = if r.last_set == u64::MAX {
            u64::MAX
        } else {
            frame.wrapping_sub(r.last_set)
        };
        r.last_set = frame;
        let vorher = r.last_interval;
        // Mehrere Werte im selben Frame (gebündelt im Ring) sind kein Abstand von null: Der letzte echte Abstand bleibt
        // stehen, sonst fiele die Rampe ab dem dritten Wert auf 5 ms und stünde den Rest des Blocks.
        if abstand > 0 {
            r.last_interval = if abstand <= gesture { abstand } else { default };
        }
        if ziel == r.target {
            return;
        }
        // Anderthalbmal der grössere der beiden letzten Abstände: Am Blockraster schwankt der Abstand (30/40 ms bei 30
        // Werten je Sekunde), und eine Rampe, die vor dem nächsten Wert endet, ist eine Treppe.
        let dauer = if abstand <= gesture {
            (abstand.max(vorher) * 3 / 2).max(min).min(max)
        } else {
            default
        }
        .max(1);
        r.target = ziel;
        r.rest = dauer as u32;
        r.step = (ziel - r.value) / dauer as f32;
        self.moving = true;
    }

    /// Ein Regler nach Schlüssel (Gruppenbus und Live-Weg rufen nach Namen); unbekannte Schlüssel wirken nicht.
    #[inline]
    pub(crate) fn parameter(&mut self, name: &str, wert: f64) {
        if let Some(i) = parameter_index(name) {
            self.setze(i, wert as f32);
        }
    }

    /// Der aktuelle (gleitende) Wert eines Reglers in seiner Einheit (nur Tests).
    #[cfg(test)]
    pub(crate) fn wert(&self, index: usize) -> f32 {
        self.ramps
            .get(index)
            .map_or(0.0, |r| from_domain(index, r.value))
    }

    fn update_derived(&mut self) {
        let z = self.ramps[DISTORTION_DB].value;
        let h = self.ramps[HARDNESS].value;
        let za = z * (1.0 - 0.5 * h);
        let zb = z * 0.5 * h;
        let body = self.ramps[BODY_DB].value;
        let s = self.ramps[TIGHTNESS].value;
        let pos = (z / 5.0).clamp(0.0, 8.0);
        let i = (pos as usize).min(7);
        let t = pos - i as f32;
        let level = LEVEL[i] + (LEVEL[i + 1] - LEVEL[i]) * t;
        let bias = f64::from(self.ramps[ASYMMETRY].value);
        // Darueber nicht hoeher, sondern steiler: Exponent 2 bei 0,5, 4 bei 1. −24 − (−24·s) ist Bit für Bit −24 +
        // 24·s: Bis 0,5 bleibt die Straffung unverändert.
        let theta_db = (STRAFF_SCHWELLE_DB - STRAFF_SCHWELLE_DB * s).min(STRAFF_SCHWELLE_MAX_DB);
        let steil = (2.0 * s - 1.0).clamp(0.0, 1.0);
        self.derived = Derived {
            drive_a: f64::from(db_to_gain(za)),
            drive_b: f64::from(db_to_gain(zb)),
            stage_b: (10.0 * h).clamp(0.0, 1.0),
            bias,
            tanh_bias: tanh_poly(bias),
            body_gain: koerper_gain(body),
            mix: self.ramps[MIX].value,
            level,
            theta: db_to_gain(theta_db),
            strength: (4.0 * s).min(1.0),
            steil,
        };
    }

    fn update_coefficients(&mut self) {
        let fk = from_domain(SPLIT_HZ, self.ramps[SPLIT_HZ].value);
        let fb = from_domain(BITE_HZ, self.ramps[BITE_HZ].value);
        let fg = from_domain(TONE_HZ, self.ramps[TONE_HZ].value);
        let deckel = VOR_TP_MAX_HZ.min(0.45 * self.rate_hi);
        let pre = deckel.min(GAIN_BANDWIDTH_HZ / self.derived.drive_a.max(1.0) as f32);
        self.coef = Coefficients {
            split: SvfCoef::butterworth(fk, self.rate),
            bite: one_pole_g(fb, self.rate),
            pre_lp: one_pole_g(pre, self.rate_hi),
            tone: SvfCoef::butterworth(fg, self.rate),
        };
        self.post_hp = self.coef.split;
    }

    /// Je Frame: Rampen weiter, abgeleitete Gains, im Kontrolltakt Koeffizienten und Denormal-Säuberung.
    #[inline]
    fn advance_controls(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        if self.moving {
            let mut any = false;
            for r in &mut self.ramps {
                any |= r.advance();
            }
            self.update_derived();
            if self.tick == 0 || !any {
                self.update_coefficients();
            }
            self.moving = any;
        }
        if self.tick == 0 {
            let n = if self.mono { 1 } else { 2 };
            for ch in self.channels.iter_mut().take(n) {
                ch.flush();
            }
            flush(&mut self.env);
            flush(&mut self.env_max);
        }
        self.tick = (self.tick + 1) % CONTROL;
    }

    /// Ein Stereoframe. Die Latenz ist [`LATENZ_FRAMES`].
    #[inline]
    pub(crate) fn schritt(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.advance_controls();
        let (l, r) = (saeubere_eingang(l), saeubere_eingang(r));
        let still = l == 0.0 && r == 0.0;
        if still {
            self.silent = self.silent.saturating_add(1);
            if self.resting {
                return (0.0, 0.0);
            }
            if self.silent >= self.rest_frames && !self.moving {
                let b = self.derived.bias;
                self.channels = [Channel::new(b); 2];
                self.env = 0.0;
                self.env_max = 0.0;
                self.mono = true;
                self.resting = true;
                return (0.0, 0.0);
            }
        } else {
            self.silent = 0;
            if self.resting {
                // Wecken: Der ADAA-Vorgänger steht auf der Ruhelage dieser Schieflage.
                let b = self.derived.bias;
                self.channels = [Channel::new(b); 2];
                self.resting = false;
            }
        }
        let mono = self.mono && l.to_bits() == r.to_bits();
        if self.mono && !mono {
            self.channels[1] = self.channels[0];
            self.mono = false;
        }
        let d = self.derived;
        let c = self.coef;
        let post = self.post_hp;
        let k = Konst {
            dc_r: self.dc_r,
            b_hp_g: self.b_hp_g,
            b_lp_g: self.b_lp_g,
        };
        let p = if mono {
            frame::<1>(&mut self.channels, [l, r], &d, &c, &post, &k)
        } else {
            frame::<2>(&mut self.channels, [l, r], &d, &c, &post, &k)
        };
        let a = p[0];
        let b = if mono { a } else { p[1] };
        // Straffung: Hüllkurve des ganzen verzögerten Eingangs (zeitgleich mit dem Nassweg).
        let e_in = (a.dry + a.body).abs().max((b.dry + b.body).abs());
        let coef = if e_in > self.env {
            self.env_attack
        } else {
            self.env_release
        };
        self.env += coef * (e_in - self.env);
        self.env_max = (self.env_max * self.env_decay).max(self.env);
        let schwelle = d.theta * self.env_max;
        let g = if self.env >= schwelle || schwelle <= 0.0 {
            1.0
        } else {
            // Expander unter der Schwelle: q² bis Straffung ½, darüber stetig bis q⁴ (bei `steil` 0 Bit für Bit q²).
            let q = self.env / schwelle;
            let q2 = q * q;
            q2 * (1.0 - d.steil * (1.0 - q2))
        };
        let straff = 1.0 - d.strength * (1.0 - g);
        let nass = d.level * straff;
        let out = |p: &Paths| p.dry + d.mix * (p.wet * nass - p.dry) + p.body * d.body_gain;
        let yl = dc_sperre(&mut self.channels[0], out(&a), &k);
        let yr = if mono {
            yl
        } else {
            dc_sperre(&mut self.channels[1], out(&b), &k)
        };
        (yl, yr)
    }

    /// Ob die Kette still steht (kein Ausklang, keine Rampe): Der Kanal darf sie dann überspringen.
    pub(crate) fn ruht(&self) -> bool {
        self.resting && !self.moving
    }

    /// Einmal je Block: Denormals räumt schon der Kontrolltakt; hier nur ein Notanker gegen NaN/Inf im Zustand.
    pub(crate) fn saeubere(&mut self) {
        let kaputt = !self.channels.iter().all(Channel::finite)
            || !self.env.is_finite()
            || !self.env_max.is_finite();
        if kaputt {
            let b = self.derived.bias;
            self.channels = [Channel::new(b); 2];
            self.env = 0.0;
            self.env_max = 0.0;
            self.mono = true;
        }
    }

    /// Nur Tests: ob ein rekursiver Zustand (Filter beider Kanäle, Hüllkurve) subnormal ist.
    #[cfg(test)]
    fn test_subnormal(&self) -> bool {
        self.channels.iter().any(|ch| {
            [
                ch.split1.ic1,
                ch.split1.ic2,
                ch.split_lp.ic1,
                ch.split_lp.ic2,
                ch.bite,
                ch.pre_lp,
                ch.dc_x1,
                ch.dc_y1,
                ch.b_hp,
                ch.b_lp,
                ch.tone1.ic1,
                ch.tone1.ic2,
                ch.tone2.ic1,
                ch.tone2.ic2,
                ch.post_hp.ic1,
                ch.post_hp.ic2,
            ]
            .iter()
            .any(|x| x.is_subnormal())
                || ch.b_u.is_subnormal()
        }) || self.env.is_subnormal()
            || self.env_max.is_subnormal()
    }

    /// Nur Tests: der Faktor der Straffung nach dem letzten Frame (dieselbe Formel wie in [`Self::schritt`]).
    #[cfg(test)]
    fn test_straffung(&self) -> f32 {
        let d = self.derived;
        let schwelle = d.theta * self.env_max;
        let g = if self.env >= schwelle || schwelle <= 0.0 {
            1.0
        } else {
            let q2 = (self.env / schwelle) * (self.env / schwelle);
            q2 * (1.0 - d.steil * (1.0 - q2))
        };
        1.0 - d.strength * (1.0 - g)
    }

    /// Nur Tests: der aktuelle Körperfaktor.
    #[cfg(test)]
    fn test_koerper(&self) -> f32 {
        self.derived.body_gain
    }
}

/// Feste Größen für den Frame.
#[derive(Clone, Copy)]
struct Konst {
    dc_r: f32,
    b_hp_g: f32,
    b_lp_g: f32,
}

#[derive(Clone, Copy, Default)]
struct Paths {
    dry: f32,
    body: f32,
    wet: f32,
}

/// Ein Frame für N Kanäle (1 im Mono-Weg, 2 in Stereo) als Pipeline: Jede Stufe rechnet auf dem Register, das die
/// Stufe davor im vorigen Frame geschrieben hat, darum hängen die Stufen eines Frames nicht voneinander ab und die CPU
/// überlappt sie (die Kette eines Frames ist sonst rund 300 Takte lang und lässt keinen zweiten Frame in das
/// Rechenfenster). Gerechnet wird von hinten nach vorn, damit jedes Register vor dem Überschreiben gelesen ist:
/// D Glanz/Nachhochpass ← C Heruntertasten ← B2 Gleichanteil/Stufe B ← B1 Hochtasten/Stufe A ← A Split/Biss.
#[inline(always)]
fn frame<const N: usize>(
    chs: &mut [Channel; 2],
    x: [f32; 2],
    d: &Derived,
    c: &Coefficients,
    post: &SvfCoef,
    k: &Konst,
) -> [Paths; 2] {
    const { assert!(N >= 1 && N <= 2) };
    let mut out = [Paths::default(); 2];
    for i in 0..N {
        let ch = &mut chs[i];
        // D: Glanz und Nachhochpass auf dem Heruntergetasteten des vorigen Frames.
        let (t1, _) = ch.tone1.step(ch.pipe_z, &c.tone);
        let (toned, _) = ch.tone2.step(t1, &c.tone);
        out[i].wet = ch.post_hp.step(toned, post).1;
        // C: 2× runter mit dem Hochratenpaar des vorigen Frames. Mitte auf den ungeraden Wert von vor 18 Frames, Seiten
        // auf das gerade Fenster.
        let q = (if ch.even_pos == 0 {
            WIN - 1
        } else {
            ch.even_pos - 1
        })
        .min(WIN - 1);
        ch.even_pos = q;
        ch.even[q] = ch.pipe_s[0];
        ch.even[q + WIN] = ch.pipe_s[0];
        ch.odd_pos = (ch.odd_pos + 1) & (ODD_RING - 1);
        ch.odd[ch.odd_pos] = ch.pipe_s[1];
        let mitte = ch.odd[(ch.odd_pos + ODD_RING - 18) & (ODD_RING - 1)];
        let z = match ch.even.get(q..).and_then(|s| s.first_chunk::<WIN_LESEN>()) {
            Some(win) => 0.5 * mitte + halfband_sum(win),
            None => 0.0,
        };
        // Den Gleichanteil der Schieflage sperren vor Stufe B deren 80-Hz-Hochpass, im Nassweg der Nachhochpass an f_k
        // und am Ausgang die Gleichanteilsperre der Summe (`DistortionChain::schritt`).
        ch.pipe_z = z;
        // Gleichanteilsperre und Stufe B auf dem Paar aus Stufe A des vorigen Frames (in der Zeitfolge).
        let a = ch.pipe_a;
        let s_e = dc_and_stage_b(ch, a[0], d, k);
        let s_o = dc_and_stage_b(ch, a[1], d, k);
        ch.pipe_s = [s_e, s_o];
    }
    // 2× hoch aus dem Ring, wie er nach dem vorigen Frame steht (ohne den neuen Wert), Vortiefpass, Stufe A.
    let mut w_e = [0.0f64; 2];
    let mut w_o = [0.0f64; 2];
    for i in 0..N {
        let ch = &mut chs[i];
        let (y_e, y_o) = match ch
            .up
            .get(ch.up_pos..)
            .and_then(|s| s.first_chunk::<WIN_LESEN>())
        {
            Some(win) => (2.0 * halfband_sum(win), win[17]),
            None => (0.0, 0.0),
        };
        let v_e = one_pole_lp(&mut ch.pre_lp, y_e, c.pre_lp);
        let v_o = one_pole_lp(&mut ch.pre_lp, y_o, c.pre_lp);
        w_e[i] = d.drive_a * f64::from(v_e) + d.bias;
        w_o[i] = d.drive_a * f64::from(v_o) + d.bias;
    }
    let mut l_e = [0.0f64; 2];
    let mut l_o = [0.0f64; 2];
    for i in 0..N {
        l_e[i] = ln_cosh(w_e[i]);
        l_o[i] = ln_cosh(w_o[i]);
    }
    for i in 0..N {
        let ch = &mut chs[i];
        let a_e = (adaa_tanh(w_e[i], l_e[i], ch.a_w, ch.a_l) - d.tanh_bias) as f32;
        let a_o = (adaa_tanh(w_o[i], l_o[i], w_e[i], l_e[i]) - d.tanh_bias) as f32;
        ch.a_w = w_o[i];
        ch.a_l = l_o[i];
        ch.pipe_a = [a_e, a_o];
    }
    // A: Split (LR4: Tiefpass 4. Ordnung aus zwei SVF, Hochpass = Allpass − Tiefpass), Biss, Verzögerungen, in den Ring.
    for i in 0..N {
        let ch = &mut chs[i];
        let (lp2, bp) = ch.split1.step_lp_bp(x[i], &c.split);
        let allpass = x[i] - 2.0 * SQRT_2 * bp;
        let (low, _) = ch.split_lp.step(lp2, &c.split);
        let high = allpass - low;
        let bitten = high - one_pole_lp(&mut ch.bite, high, c.bite);
        ch.delay_pos = (ch.delay_pos + 1) & RING_MASK;
        ch.dry[ch.delay_pos] = high;
        ch.body[ch.delay_pos] = low;
        let lese = (ch.delay_pos + RING - LATENZ_FRAMES) & RING_MASK;
        out[i].dry = ch.dry[lese];
        out[i].body = ch.body[lese];
        // Doppelter Ring, das Fenster liegt am Stück (w[j] = x[m − 1 − j] beim nächsten Frame).
        let p = (if ch.up_pos == 0 {
            WIN - 1
        } else {
            ch.up_pos - 1
        })
        .min(WIN - 1);
        ch.up_pos = p;
        ch.up[p] = bitten;
        ch.up[p + WIN] = bitten;
    }
    out
}

/// Gleichanteilsperre der Summe (7 Hz, erster Ordnung): Die Schieflage trägt einen Gleichanteil, der mit der Hüllkurve
/// schwankt, und manche Quellen bringen ihren eigenen mit (Leiterkern mit Resonanz).
#[inline(always)]
fn dc_sperre(ch: &mut Channel, x: f32, k: &Konst) -> f32 {
    let y = x - ch.dc_x1 + k.dc_r * ch.dc_y1;
    ch.dc_x1 = x;
    ch.dc_y1 = y;
    y
}

/// ADAA 1. Ordnung von tanh über ln cosh: Differenzenquotient, unter [`ADAA_EPS`] das Mittel der Ableitung.
#[inline(always)]
fn adaa_tanh(w: f64, l: f64, w_prev: f64, l_prev: f64) -> f64 {
    let dw = w - w_prev;
    if dw.abs() > ADAA_EPS {
        (l - l_prev) / dw
    } else {
        0.5 * (tanh_poly(w) + tanh_poly(w_prev))
    }
}

/// Ein Hochratenwert nach Stufe A durch Stufe B (ab Härte > 0 eingeblendet).
#[inline(always)]
fn dc_and_stage_b(ch: &mut Channel, y: f32, d: &Derived, k: &Konst) -> f32 {
    if d.stage_b <= 0.0 {
        if ch.b_active {
            ch.b_hp = 0.0;
            ch.b_lp = 0.0;
            ch.b_u = 0.0;
            ch.b_active = false;
        }
        return y;
    }
    ch.b_active = true;
    let hp = y - one_pole_lp(&mut ch.b_hp, y, k.b_hp_g);
    let lp = one_pole_lp(&mut ch.b_lp, hp, k.b_lp_g);
    let u = d.drive_b * f64::from(lp);
    // ADAA der Klemme ohne Division im Regelfall: Im selben Bereich ist der Differenzenquotient geschlossen
    // (Mittel der Argumente oder ±1); nur beim Wechsel des Bereichs wird geteilt (dann ist u ≠ u_vorher).
    let (rn, rp) = (bereich(u), bereich(ch.b_u));
    let yb = if rn == rp {
        if rn == 0 {
            0.5 * (u + ch.b_u)
        } else {
            f64::from(rn)
        }
    } else {
        (clamp_integral(u) - clamp_integral(ch.b_u)) / (u - ch.b_u)
    };
    ch.b_u = u;
    y + d.stage_b * (yb as f32 - y)
}

#[cfg(test)]
mod tests {
    //! Die Zusagen der Kette, blockweise geprüft, jede mit Kontrolle.
    use super::*;

    const FS: u32 = 48_000;

    /// Bandbegrenzt genug für die Zusagen: Säge 61 Hz plus 1,76-kHz-Ton, 0,6 s an, 0,4 s still (Ruhen und Wecken).
    fn eingang(n: usize, stereo: bool) -> Vec<(f32, f32)> {
        (0..n)
            .map(|i| {
                let t = i as f32 / FS as f32;
                let x = if t % 1.0 < 0.6 {
                    0.4 * (2.0 * ((t * 61.0) % 1.0) - 1.0) + 0.1 * (2.0 * PI * 1760.0 * t).sin()
                } else {
                    0.0
                };
                (x, if stereo { 0.9 * x } else { x })
            })
            .collect()
    }

    /// Reglerwechsel (Frame, Index, Wert).
    fn wechsel(n: usize) -> Vec<(usize, usize, f32)> {
        let mut w: Vec<(usize, usize, f32)> = (1..n / 1_600 - 6)
            .map(|k| (k * 1_600, DISTORTION_DB, 10.0 + (k % 22) as f32 * 1.3))
            .collect();
        w.extend([
            (20_000, TONE_HZ, 3_000.0),
            (20_000, TONE_HZ, 3_500.0),
            (20_000, TONE_HZ, 4_000.0),
            (40_000, HARDNESS, 0.8),
            (60_000, TIGHTNESS, 0.9),
            (70_000, SPLIT_HZ, 280.0),
            (90_000, ASYMMETRY, 0.45),
            (100_000, MIX, 0.3),
            (110_000, BODY_DB, -60.0),
            (125_000, BODY_DB, -3.0),
            (130_000, BITE_HZ, 900.0),
            (150_000, HARDNESS, 0.0),
        ]);
        w.sort_by_key(|e| e.0);
        w
    }

    /// Am Stück, Wechsel an `frame_von(wechsel)`; `bloecke` > 0 säubert je Block wie der Kanal.
    fn rechne(
        x: &[(f32, f32)],
        w: &[(usize, usize, f32)],
        frame_von: impl Fn(usize) -> usize,
    ) -> Vec<(f32, f32)> {
        let mut k = DistortionChain::neu(FS, &default_values());
        let mut j = 0;
        x.iter()
            .enumerate()
            .map(|(i, &(l, r))| {
                while j < w.len() && frame_von(w[j].0) == i {
                    k.setze(w[j].1, w[j].2);
                    j += 1;
                }
                k.schritt(l, r)
            })
            .collect()
    }

    fn gleich(a: &[(f32, f32)], b: &[(f32, f32)]) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(p, q)| p.0.to_bits() == q.0.to_bits() && p.1.to_bits() == q.1.to_bits())
    }

    #[test]
    fn die_tafel_der_kette_ist_die_des_projekts() {
        let projekt = crate::projekt::effekt_parameter::VERZERRER_REGLER;
        assert_eq!(projekt.len() + 1, PARAMETER_COUNT);
        for (p, &(name, min, max, vorgabe)) in PARAMETERS.iter().zip(projekt.iter()) {
            assert_eq!(
                (p.name, p.min, p.max, p.default),
                (name, min as f32, max as f32, vorgabe as f32)
            );
        }
        assert_eq!(PARAMETERS[MIX].name, "mix");
        assert_eq!(
            PARAMETERS[MIX].default,
            crate::projekt::EffectKind::DistortionChain.vorgabe_mix() as f32
        );
        // Die Live-Kennungen der Effektfolge tragen dieselben acht Namen.
        for &(name, ..) in &projekt {
            let kennung = crate::audio::effekt_live_kennung(name).expect("Live-Parameter");
            assert!(crate::audio::effektfolge::effekt_live_passt(
                crate::projekt::EffectKind::DistortionChain,
                kennung
            ));
            assert!(!crate::audio::effektfolge::effekt_live_passt(
                crate::projekt::EffectKind::Saturation,
                kennung
            ));
        }
    }

    #[test]
    fn blockweise_klingt_wie_am_stueck_und_der_rechenweg_alloziert_nicht() {
        let n = 4 * FS as usize;
        let w = wechsel(n);
        for stereo in [false, true] {
            let x = eingang(n, stereo);
            for block in [128usize, 480, 1024] {
                let am_block = |f: usize| f / block * block;
                let referenz = rechne(&x, &w, am_block);
                let mut k = DistortionChain::neu(FS, &default_values());
                let mut y = Vec::with_capacity(n);
                let mut j = 0;
                crate::haufenzaehler::nullen();
                for (b, stueck) in x.chunks(block).enumerate() {
                    while j < w.len() && am_block(w[j].0) == b * block {
                        k.setze(w[j].1, w[j].2);
                        j += 1;
                    }
                    for &(l, r) in stueck {
                        y.push(k.schritt(l, r));
                    }
                    k.saeubere();
                }
                assert_eq!(
                    crate::haufenzaehler::rufe(),
                    0,
                    "Block {block}: kein Haufenaufruf"
                );
                assert!(
                    gleich(&y, &referenz),
                    "stereo {stereo}, Block {block}: blockweise = am Stück"
                );
                // Kontrolle: Wechsel samplegenau statt am Blockanfang muss ungleich sein, sonst misst der
                // Vergleich nichts.
                assert!(
                    !gleich(&y, &rechne(&x, &w, |f| f)),
                    "Kontrolle Block {block}"
                );
            }
        }
    }

    #[test]
    fn nach_dem_notenende_bleibt_kein_zustand_subnormal_und_die_kette_ruht() {
        for (fall, nachher) in [("exakt 0", 0.0f32), ("subnormaler Eingang", 1.0e-40)] {
            let mut k = DistortionChain::neu(FS, &default_values());
            let note = FS as usize / 2;
            let mut subnormal = 0usize;
            for i in 0..3 * FS as usize {
                let t = i as f32 / FS as f32;
                let x = if i < note {
                    0.5 * (2.0 * PI * 55.0 * t).sin() + 0.2 * (2.0 * PI * 3000.0 * t).sin()
                } else {
                    nachher
                };
                k.schritt(x, x);
                if i % 480 == 479 {
                    k.saeubere();
                }
                if i >= note && k.test_subnormal() {
                    subnormal += 1;
                }
            }
            assert_eq!(subnormal, 0, "{fall}: kein Frame mit subnormalem Zustand");
            assert!(k.ruht(), "{fall}: die Kette ruht nach der Stille");
        }
        // Kontrolle: Der Melder findet einen subnormalen Zustand, wenn einer da ist.
        let mut k = DistortionChain::neu(FS, &default_values());
        k.channels[0].tone1.ic1 = 1.0e-40;
        assert!(k.test_subnormal());
    }

    #[test]
    fn gebuendelte_werte_rampen_ohne_stillstand() {
        // Drei Werte je 10-ms-Block.
        let mut k = DistortionChain::neu(FS, &default_values());
        k.setze(DISTORTION_DB, 10.0);
        let mut spur = Vec::new();
        for b in 0..120usize {
            // 10 bis 28 dB: unter der Obergrenze, sonst stünde der Wert dort zu Recht.
            for z in 0..3 {
                k.setze(DISTORTION_DB, 10.0 + 0.05 * (3 * b + z) as f32);
            }
            for _ in 0..480 {
                k.schritt(0.1, 0.1);
                spur.push(k.wert(DISTORTION_DB));
            }
        }
        let mitte = &spur[spur.len() / 5..spur.len() * 4 / 5];
        let steht = mitte.windows(2).filter(|p| p[1] == p[0]).count();
        assert_eq!(
            steht, 0,
            "die Zerrung steht in {steht} Frames mitten in der Fahrt"
        );
    }

    #[test]
    fn der_koerper_laeuft_ohne_stufe_aus() {
        let mut k = DistortionChain::neu(FS, &default_values());
        for _ in 0..4_800 {
            k.schritt(0.3, 0.3);
        }
        k.setze(BODY_DB, -60.0);
        let mut spur = Vec::new();
        for _ in 0..4_800 {
            k.schritt(0.3, 0.3);
            spur.push(k.test_koerper());
        }
        assert_eq!(*spur.last().unwrap(), 0.0, "aus heisst exakt null");
        let schritte: Vec<f32> = spur.windows(2).map(|p| (p[1] - p[0]).abs()).collect();
        let letzter = schritte
            .iter()
            .rposition(|s| *s > 0.0)
            .map_or(0.0, |i| schritte[i]);
        // Die grössten Schritte im letzten Drittel der 30-ms-Rampe (1440 Frames) davor.
        let davor = schritte[960..1_400].iter().fold(0.0f32, |m, s| m.max(*s));
        assert!(
            letzter <= davor,
            "letzter Schritt {letzter:e} gegen {davor:e} davor"
        );
    }

    #[test]
    fn die_straffung_gatet_tiefe_toene_nicht() {
        // Gehaltene bandbegrenzte Säge 41,2 Hz (Spitze 0,5).
        let n = FS as usize;
        let mut x = vec![0.0f32; n];
        let mut h = 1.0f32;
        while h * 41.2 < 20_000.0 {
            for (i, v) in x.iter_mut().enumerate() {
                *v += (2.0 * PI * h * 41.2 * i as f32 / FS as f32).sin() / h;
            }
            h += 1.0;
        }
        let spitze = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        for straffung in [0.5f32, 0.7, 1.0] {
            let mut w = default_values();
            w[TIGHTNESS] = straffung;
            let mut k = DistortionChain::neu(FS, &w);
            let (mut lo, mut hi) = (f32::MAX, 0.0f32);
            for (i, v) in x.iter().enumerate() {
                let s = 0.5 * v / spitze;
                k.schritt(s, s);
                if i >= n / 2 {
                    let g = k.test_straffung();
                    lo = lo.min(g);
                    hi = hi.max(g);
                }
            }
            let schwankung = 20.0 * (lo / hi).log10();
            assert!(
                schwankung > -1.0,
                "Straffung {straffung}: {schwankung:.1} dB"
            );
        }
    }

    #[test]
    fn grenzen_unbekanntes_und_nicht_endliches_aendern_nichts_falsches() {
        let mut k = DistortionChain::neu(FS, &default_values());
        k.setze(DISTORTION_DB, 99.0);
        k.setze(SPLIT_HZ, f32::NAN);
        k.parameter("gibtsnicht", 1.0);
        k.setze(PARAMETER_COUNT, 1.0);
        for _ in 0..4_800 {
            k.schritt(0.1, 0.1);
        }
        assert_eq!(k.wert(DISTORTION_DB), 40.0, "geklemmt auf die Obergrenze");
        // Frequenzen gleiten in Oktaven: 2^(log2 150) trifft 150 nur auf 1e-4 genau.
        assert!((k.wert(SPLIT_HZ) - 150.0).abs() < 1.0e-3, "NaN wirkt nicht");
        // NaN und Inf im Eingang zählen als Stille (wie Clubhall und Taktdelay): kein Frame wird nicht endlich, auch
        // nicht vor dem nächsten `saeubere`.
        let endlich = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY]
            .into_iter()
            .chain(std::iter::repeat_n(0.2, 9_600))
            .all(|x| {
                let (l, r) = k.schritt(x, -x);
                l.is_finite() && r.is_finite()
            });
        assert!(endlich);
    }

    #[test]
    fn mischung_null_ist_ein_allpass_im_betrag() {
        // Bei Mischung 0 bleiben Weiche (Summe Allpass) und Körper mit Laufzeitausgleich: Rauschen und ein 60-Hz-Ton
        // behalten ihren Effektivwert (±0,5 dB). Kontrolle: Körper aus nimmt den 60-Hz-Ton weg.
        let mut s = 0x1234_5678u32;
        let rauschen: Vec<f32> = (0..2 * FS as usize)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32 - 0.5) * 0.5
            })
            .collect();
        let ton: Vec<f32> = (0..2 * FS as usize)
            .map(|i| 0.3 * (2.0 * PI * 60.0 * i as f32 / FS as f32).sin())
            .collect();
        let effektiv = |v: &[f32]| {
            (v.iter().map(|a| f64::from(*a).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
        };
        let db = |x: &[f32], koerper_db: f32| {
            let mut w = default_values();
            w[MIX] = 0.0;
            w[BODY_DB] = koerper_db;
            let mut k = DistortionChain::neu(FS, &w);
            let y: Vec<f32> = x.iter().map(|&v| k.schritt(v, v).0).collect();
            20.0 * (effektiv(&y[9_600 + LATENZ_FRAMES..])
                / effektiv(&x[9_600..x.len() - LATENZ_FRAMES]))
            .log10()
        };
        for (name, x) in [("Rauschen", &rauschen), ("60 Hz", &ton)] {
            let d = db(x, 0.0);
            assert!(d.abs() < 0.5, "{name}: {d:.2} dB");
        }
        let aus = db(&ton, -60.0);
        assert!(aus < -6.0, "Kontrolle Körper aus: {aus:.1} dB");
    }

    #[test]
    fn ln_cosh_und_tanh_treffen_die_bibliothek() {
        let mut w = -15.0f64;
        while w < 15.0 {
            assert!(
                (ln_cosh(w) - w.cosh().ln()).abs() < 1.0e-11,
                "ln cosh bei {w}"
            );
            assert!((tanh_poly(w) - w.tanh()).abs() < 2.0e-9, "tanh bei {w}");
            w += 0.001_7;
        }
        assert_eq!(
            ln_cosh(1.0e6),
            1.0e6 - LN_2,
            "jenseits der Tafel ohne Überlauf"
        );
    }
}
