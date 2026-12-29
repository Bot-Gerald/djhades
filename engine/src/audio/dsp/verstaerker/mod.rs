//! Verstärker: ein ganzer Gitarren- oder Bassverstärker samt Lautsprecherbox für jede Spur. Im Projekt `amplifier`.
//!
//! Weg: [reine Tiefe ab] → Straffung (Hochpass) → Farbe je Art → vierfache Überabtastung → drei Vorstufen →
//! Klangregelung ([`netz`]) → Endstufe → zurück → Tiefton der Box (Hochpass mit Resonanz) → Mikrofon (Kuhschwanz) →
//! Lautsprecher ([`lautsprecher`], Faltung). Die reine Tiefe läuft unverzerrt daneben und kommt am Ende wieder dazu.
//!
//! Kennlinie jeder Stufe: `x / √(1 + q·x²)`, oben und unten mit eigener Grenze `1/√q`.

mod lautsprecher;
mod netz;

use super::allpasspaar::{Allpasskette, HALBBAND_FEIN, HALBBAND_WEIT};
use super::bewegung::{raeume, rein};
use super::spureffekt::{Rampe, Spureffekt};
use super::svf::{Svf, SvfKoeffizienten};
use super::{Glaetter, db_zu_linear};
use crate::projekt::spureffekte::Spurwerte;
use netz::{BAUTEILE, netz};
use std::f32::consts::TAU;

const KONTROLLTAKT: u32 = 8;
/// Anteil einer Rampe je Frame.
const JE_FRAME: f32 = 1.0 / KONTROLLTAKT as f32;
const TAU_MS: f32 = 12.0;
/// Vierfach: so viele Teilabtastwerte je Frame.
const TEILE: usize = 4;
/// Laufzeit von Überabtastung und Stufen in Frames bei jeder Rate, dazu die der Box in Frames bei 48 kHz.
const LAUFZEIT: f32 = 5.2;
const LAUFZEIT_BOX: f32 = 2.5;
/// So lang ist die Leitung für das Trockene und die reine Tiefe.
const LEITUNG: usize = 32;
/// Bei diesem Pegel (−17 dBFS) ist der Verstärker so laut wie sein Eingang.
const EICHPEGEL: f32 = 0.14;
/// Ab hier gilt die Versorgung als erholt (die Lautstärke ändert sich dann noch um weniger als 0,001 dB).
const ERHOLT: f32 = 1.0e-4;

/// Je Art: Verstärkung der drei Vorstufen in dB am linken und rechten Anschlag von `gain`, Arbeitspunkte, Koppelhochpass
/// (Hz) und Tiefpass (kHz) je Stufe, das Netz, die Endstufe in dB und die Farbe davor.
struct Kanal {
    unten: [f32; 3],
    oben: [f32; 3],
    arbeitspunkt: [f32; 3],
    koppel: [f32; 4],
    miller: [f32; 4],
    netz: usize,
    endstufe: f32,
    farbe: Farbe,
}

enum Farbe {
    /// Frequenz, Güte, dB.
    Glocke(f32, f32, f32),
    Hoehen(f32, f32, f32),
}

/// In der Folge der Wahl `channel`: rau, klar, solo, Wand, Bass.
const KANAELE: [Kanal; 5] = [
    Kanal {
        unten: [-10.0, -2.0, -4.0],
        oben: [6.0, 16.0, 9.0],
        arbeitspunkt: [0.22, 0.26, 0.16],
        koppel: [40.0, 60.0, 40.0, 30.0],
        miller: [13.0, 9.5, 9.0, 9.5],
        netz: 0,
        endstufe: 3.0,
        farbe: Farbe::Glocke(900.0, 0.5, 4.0),
    },
    Kanal {
        unten: [-16.0, -10.0, -6.0],
        oben: [-1.0, 5.0, 3.0],
        arbeitspunkt: [0.18, 0.15, 0.10],
        koppel: [20.0, 30.0, 30.0, 28.0],
        miller: [15.0, 13.0, 12.0, 11.0],
        netz: 0,
        endstufe: 0.0,
        farbe: Farbe::Hoehen(2_200.0, 0.6, 3.0),
    },
    Kanal {
        unten: [-6.0, 4.0, 0.0],
        oben: [8.0, 20.0, 12.0],
        arbeitspunkt: [0.22, 0.30, 0.18],
        koppel: [60.0, 110.0, 70.0, 32.0],
        miller: [10.0, 7.0, 6.5, 8.5],
        netz: 1,
        endstufe: 4.0,
        farbe: Farbe::Glocke(820.0, 0.55, 5.0),
    },
    Kanal {
        unten: [-6.0, 6.0, 0.0],
        oben: [8.0, 24.0, 14.0],
        arbeitspunkt: [0.16, 0.22, 0.14],
        koppel: [80.0, 150.0, 60.0, 34.0],
        miller: [10.0, 7.5, 7.0, 9.0],
        netz: 1,
        endstufe: 4.0,
        farbe: Farbe::Hoehen(2_200.0, 0.6, 3.0),
    },
    Kanal {
        unten: [-10.0, -4.0, -6.0],
        oben: [6.0, 15.0, 11.0],
        arbeitspunkt: [0.26, 0.30, 0.20],
        koppel: [15.0, 20.0, 20.0, 18.0],
        miller: [11.0, 7.0, 6.5, 8.0],
        netz: 0,
        endstufe: 2.0,
        farbe: Farbe::Glocke(700.0, 0.5, 2.0),
    },
];

/// Ab hier hebt oder senkt das Mikrofon: +2 dB über der Mitte der Membran, −9 dB am Rand.
const MIKROFON_HZ: f32 = 2_500.0;
/// Die Grenzen der Kennlinie je Stufe, oben und unten.
const GRENZEN: [(f32, f32); 4] = [(0.95, 1.30), (0.90, 1.35), (0.95, 1.20), (1.0, 1.0)];
/// Wie weit Kathode und Gitter den Arbeitspunkt je Stufe verschieben, und ab wo das Gitter zieht.
const KATHODE: [f32; 4] = [0.55, 0.55, 0.45, 0.0];
const GITTER: [f32; 4] = [0.25, 0.5, 0.4, 0.0];
const GITTER_AB: f32 = 0.45;

/// Acht Bahnen: vier Stufen links, dahinter dieselben vier rechts.
type Bahnen = [f32; 8];
/// Bahnen einer Seite.
const SEITE: usize = 4;

/// Ein Wert je Stufe auf beide Seiten.
fn beide(w: [f32; SEITE]) -> Bahnen {
    std::array::from_fn(|i| w[i % SEITE])
}

/// Rechts auf den Stand von links.
fn spiegle(bahnen: &mut Bahnen) {
    let (links, rechts) = bahnen.split_at_mut(SEITE);
    rechts.copy_from_slice(links);
}

#[derive(Clone, Copy, Default)]
struct Bahnrampe {
    wert: Bahnen,
    schritt: Bahnen,
    ziel: Bahnen,
}

impl Bahnrampe {
    fn nach(&mut self, ziel: Bahnen, sofort: bool) {
        self.wert = if sofort { ziel } else { self.ziel };
        self.schritt = std::array::from_fn(|i| (ziel[i] - self.wert[i]) * JE_FRAME);
        self.ziel = ziel;
    }

    /// Kein neues Ziel: Die Werte stehen genau auf dem letzten.
    fn halte(&mut self) {
        self.nach(self.ziel, false);
    }
}

/// Die Regler in der Folge des Feldes [`Verstaerker::regler`].
const ZERRUNG: usize = 0;
const STRAFF: usize = 1;
const BASS: usize = 2;
const MITTEN: usize = 3;
const HOEHEN: usize = 4;
const ENDSTUFE: usize = 5;
const NACHGEBEN: usize = 6;
const MIKROFON: usize = 7;
const REIN: usize = 8;

/// Name, kleinster und grösster Wert, und ob der Regler in Oktaven gleitet.
const REGLER: [(&str, f32, f32, bool); 9] = [
    ("gain", 0.0, 1.0, false),
    ("tightHz", 20.0, 500.0, true),
    ("bass", 0.0, 1.0, false),
    ("middle", 0.0, 1.0, false),
    ("treble", 0.0, 1.0, false),
    ("powerDb", 0.0, 18.0, false),
    ("sag", 0.0, 1.0, false),
    ("mic", 0.0, 1.0, false),
    ("cleanHz", 20.0, 300.0, true),
];

/// Die Plätze der Filter.
const TIEFE: usize = 0;
const REST: usize = 1;
const STRAFFUNG: usize = 2;
const FAERBUNG: usize = 3;
const TIEFTON: usize = 4;
const ABNAHME: usize = 5;
const FILTER: usize = 6;

pub(crate) struct Verstaerker {
    rate: f32,
    kanal: &'static Kanal,
    regler: [Glaetter; 9],
    /// Für welche Werte Verstärkung, Klangregelung und Filter gestellt sind.
    gestellt: [f32; 9],

    /// Reine Tiefe und ihr Gegenstück, Straffung, Farbe, Tiefton, Mikrofon ([`FILTER`]).
    filter: [SvfKoeffizienten; FILTER],
    filter_z: [[Svf; 2]; FILTER],
    /// Anteil der abgetrennten Tiefe: null, solange der Regler am linken Anschlag steht.
    getrennt: Rampe,

    auf: Allpasskette<3>,
    auf_hoch: Allpasskette<1>,
    ab: Allpasskette<3>,
    ab_hoch: Allpasskette<1>,
    stufen: Stufen,
    klang: Klangregelung,

    // Box
    antwort: Box<[f32]>,
    ring: [Box<[f32]>; 2],
    platz: usize,
    still: usize,

    laut: Rampe,
    /// Trocken und reine Tiefe, je links und rechts, um die Laufzeit verzögert.
    leitung: [[f32; 4]; LEITUNG],
    stelle: usize,
    laufzeit: usize,
    mix: Glaetter,

    takt: u32,
    leer: bool,
    gleich: bool,
}

/// Die vier Stufen beider Seiten.
struct Stufen {
    k: Bahnrampe,
    /// Kehrwerte der Grenzen im Quadrat, oben und unten.
    q_oben: Bahnen,
    q_unten: Bahnen,
    /// Arbeitspunkt in Ruhe und was die Kennlinie dort gibt.
    ruhe: Bahnen,
    ruhe_aus: Bahnen,
    koppel: Bahnen,
    miller: Bahnen,
    /// Beiwerte: Kathode; Gitter auf und ab; Versorgung auf und ab.
    traege: [f32; 5],

    ein: Bahnen,
    kondensator: Bahnen,
    tief: Bahnen,
    /// Der vorige Wert der Kennlinie und seine Wurzel.
    vor: Bahnen,
    wurzel: Bahnen,
    /// Arbeitspunkt jetzt und am Ende des Frames.
    punkt: Bahnen,
    kathode: Bahnen,
    gitter: Bahnen,
    summe: Bahnen,
    zug: Bahnen,
    /// Versorgung der Endstufe je Seite: Last, Einbruch, Spannung.
    last: [f32; 2],
    einbruch: [f32; 2],
}

/// Die Klangregelung in acht Bahnen: drei Pole und der gerade Anteil links, dahinter dieselben rechts.
#[derive(Default)]
struct Klangregelung {
    g: Bahnen,
    gewicht: Bahnrampe,
    z: Bahnen,
}

/// Wie laut der Verstärker mit diesen Verstärkungen einen Ton beim Eichpegel macht; der Kehrwert gleicht es aus.
fn ausgleich(k: [f32; 4], nachgeben: f32) -> f32 {
    let mut a = EICHPEGEL;
    for (i, k) in k.into_iter().enumerate() {
        // Die Klangregelung nimmt im Mittel zwölf Dezibel.
        a *= k.abs() * if i == 3 { 0.25 } else { 1.0 };
        a /= (1.0 + 0.6 * a * a).sqrt();
    }
    EICHPEGEL / (a * (1.0 - 0.4 * nachgeben * a)).max(1.0e-4)
}

impl Verstaerker {
    pub(crate) fn neu(rate: u32, w: &Spurwerte) -> Self {
        let fs = (rate as f32).max(8_000.0);
        let kanal = KANAELE.get(w.wahl("channel")).unwrap_or(&KANAELE[0]);
        let gehaeuse = w.wahl("cabinet");
        let regler = REGLER.map(|(name, _, _, oktaven)| {
            let wert = w.zahl(name);
            Glaetter::neu(
                fs / KONTROLLTAKT as f32,
                TAU_MS,
                if oktaven { wert.log2() } else { wert },
            )
        });
        let antwort = lautsprecher::antwort(gehaeuse, fs);
        let ring = || vec![0.0f32; 2 * antwort.len()].into_boxed_slice();
        let (hz, q) = lautsprecher::tiefton(gehaeuse);
        let offen = SvfKoeffizienten::kuhschwanz_hoch(fs, MIKROFON_HZ, 0.5, 0.0);
        let mut filter = [offen; FILTER];
        filter[TIEFTON] = SvfKoeffizienten::hochpass(fs, hz, q);
        filter[FAERBUNG] = match kanal.farbe {
            Farbe::Glocke(hz, q, db) => SvfKoeffizienten::glocke(fs, hz, q, db),
            Farbe::Hoehen(hz, q, db) => SvfKoeffizienten::kuhschwanz_hoch(fs, hz, q, db),
        };
        let mut s = Self {
            rate: fs,
            kanal,
            gestellt: [f32::NAN; 9],
            regler,
            filter,
            filter_z: [[Svf::neu(); 2]; FILTER],
            getrennt: Rampe::default(),
            auf: Allpasskette::neu(),
            auf_hoch: Allpasskette::neu(),
            ab: Allpasskette::neu(),
            ab_hoch: Allpasskette::neu(),
            stufen: Stufen::neu(kanal, fs),
            klang: Klangregelung::default(),
            ring: [ring(), ring()],
            antwort,
            platz: 0,
            still: 0,
            laut: Rampe::default(),
            leitung: [[0.0; 4]; LEITUNG],
            stelle: 0,
            laufzeit: ((LAUFZEIT + LAUFZEIT_BOX * fs / 48_000.0).round() as usize).min(LEITUNG - 1),
            mix: Glaetter::neu(fs, TAU_MS, w.mix()),
            takt: 0,
            leer: true,
            gleich: true,
        };
        s.stelle(true);
        s
    }

    /// Rechnet aus den Reglern, was sich bewegt hat.
    fn stelle(&mut self, sofort: bool) {
        let r = self.regler.each_ref().map(Glaetter::wert);
        let alt = std::mem::replace(&mut self.gestellt, r);
        let anders = |i: usize| r[i] != alt[i];
        let fs = self.rate;
        if sofort || anders(ZERRUNG) || anders(ENDSTUFE) || anders(NACHGEBEN) {
            let k = self.kanal;
            let vor = |i: usize| db_zu_linear(k.unten[i] + (k.oben[i] - k.unten[i]) * r[ZERRUNG]);
            // Die erste Stufe bekommt Musik statt eines Tonabnehmers: achtfach. Die übrigen drehen die Polung.
            let stufen = [
                8.0 * vor(0),
                -vor(1),
                -vor(2),
                -db_zu_linear(k.endstufe + r[ENDSTUFE] + 9.0),
            ];
            self.stufen.k.nach(beide(stufen), sofort);
            self.laut
                .nach(ausgleich(stufen, r[NACHGEBEN]), JE_FRAME, sofort);
        } else {
            self.stufen.k.halte();
            self.laut.halte();
        }
        if sofort || anders(BASS) || anders(MITTEN) || anders(HOEHEN) {
            let n = netz(
                &BAUTEILE[self.kanal.netz],
                f64::from(r[HOEHEN]),
                f64::from(r[MITTEN]),
                0.004 * 250.0f64.powf(f64::from(r[BASS])),
            );
            self.klang.stelle(&n, TEILE as f64 * f64::from(fs), sofort);
        } else {
            self.klang.gewicht.halte();
        }
        if anders(STRAFF) {
            self.filter[STRAFFUNG] = SvfKoeffizienten::hochpass(fs, r[STRAFF].exp2(), 0.72);
        }
        if anders(MIKROFON) {
            self.filter[ABNAHME] =
                SvfKoeffizienten::kuhschwanz_hoch(fs, MIKROFON_HZ, 0.5, 2.0 - 11.0 * r[MIKROFON]);
        }
        let hz = r[REIN].exp2();
        if anders(REIN) {
            // Güte ½: Tief minus Hoch ist ein Allpass, die Summe hat keine Senke.
            self.filter[TIEFE] = SvfKoeffizienten::tiefpass(fs, hz, 0.5);
            self.filter[REST] = SvfKoeffizienten::hochpass(fs, hz, 0.5);
        }
        self.getrennt
            .nach(((hz - 20.0) * 0.1).clamp(0.0, 1.0), JE_FRAME, sofort);
    }

    /// Wahr, wenn nichts mehr klingt.
    fn kontrolle(&mut self) -> bool {
        for g in &mut self.regler {
            g.naechstes();
        }
        self.stelle(false);
        if self.gleich {
            self.spiegle();
        }
        let mut leer = self.stufen.raeume() & raeume(std::slice::from_mut(&mut self.klang.z));
        for z in self.filter_z.iter_mut().flatten() {
            leer &= z.raeume();
        }
        leer &= self.auf.raeume() & self.auf_hoch.raeume();
        leer &= self.ab.raeume() & self.ab_hoch.raeume();
        leer && self.still > self.antwort.len().max(LEITUNG)
            && self.mix.fest().is_some()
            && self.regler.iter().all(|g| g.fest().is_some())
    }

    /// Alles, was die Seiten getrennt führen, rechts auf den Stand von links.
    fn spiegle(&mut self) {
        self.stufen.spiegle();
        spiegle(&mut self.klang.z);
        spiegle(&mut self.klang.gewicht.wert);
        for [links, rechts] in &mut self.filter_z {
            rechts.clone_from(links);
        }
    }

    /// Ein Filter für beide Seiten, solange sie gleich sind, einmal gerechnet.
    #[inline(always)]
    fn filtere(&mut self, platz: usize, x: [f32; 2]) -> [f32; 2] {
        let (c, [links, rechts]) = (&self.filter[platz], &mut self.filter_z[platz]);
        if self.gleich {
            return [links.schritt(x[0], c); 2];
        }
        let (l, r) = Svf::schritt_stereo(links, rechts, x[0], x[1], c, c);
        [l, r]
    }

    /// Die Box: Faltung über den doppelt geführten Ring, beide Seiten in einem Durchgang.
    #[inline]
    #[allow(
        clippy::needless_range_loop,
        reason = "acht Summen über gleich lange Felder"
    )]
    fn lautsprecher(&mut self, x: [f32; 2]) -> [f32; 2] {
        let n = self.antwort.len();
        if self.still > n {
            return [0.0; 2];
        }
        self.platz = if self.platz == 0 { n } else { self.platz } - 1;
        let von = self.platz;
        for (ring, x) in self.ring.iter_mut().zip(x) {
            for p in [von, von + n] {
                if let Some(z) = ring.get_mut(p) {
                    *z = x;
                }
            }
        }
        let [Some(l), Some(r)] = self.ring.each_ref().map(|z| z.get(von..von + n)) else {
            return [0.0; 2];
        };
        let (h, _) = self.antwort.as_chunks::<8>();
        let (l, _) = l.as_chunks::<8>();
        let (r, _) = r.as_chunks::<8>();
        let (mut a, mut b) = ([0.0f32; 8], [0.0f32; 8]);
        let summe = |s: [f32; 8]| ((s[0] + s[4]) + (s[2] + s[6])) + ((s[1] + s[5]) + (s[3] + s[7]));
        if self.gleich {
            for (h, l) in h.iter().zip(l) {
                for i in 0..8 {
                    a[i] += h[i] * l[i];
                }
            }
            return [summe(a); 2];
        }
        for ((h, l), r) in h.iter().zip(l).zip(r) {
            for i in 0..8 {
                a[i] += h[i] * l[i];
                b[i] += h[i] * r[i];
            }
        }
        [summe(a), summe(b)]
    }

    /// Alles in die Ruhelage.
    fn ruhe(&mut self) {
        self.stufen.ruhelage();
        // Der Ring ist schon leer (`still`); wo er weiterschreibt, hört man nicht. Die Stellen zurückzusetzen hält live und
        // Render trotzdem auf demselben Stand.
        self.platz = 0;
        self.stelle = 0;
        self.leer = true;
        self.gleich = true;
    }
}

impl Stufen {
    fn neu(kanal: &Kanal, fs: f32) -> Self {
        let hoch = TEILE as f32 * fs;
        let traege = |s: f32| 1.0 - (-1.0 / (s * fs)).exp();
        let [a, b, c] = kanal.arbeitspunkt;
        let q = |f: &dyn Fn(&(f32, f32)) -> f32| {
            beide(std::array::from_fn(|i| 1.0 / f(&GRENZEN[i]).powi(2)))
        };
        let (q_oben, q_unten) = (q(&|g| g.0), q(&|g| g.1));
        let ruhe = beide([a, b, c, 0.0]);
        let mut s = Self {
            k: Bahnrampe::default(),
            q_oben,
            q_unten,
            ruhe,
            ruhe_aus: [0.0; 8],
            koppel: beide(kanal.koppel.map(|hz| TAU * hz / fs)),
            miller: beide(
                kanal
                    .miller
                    .map(|khz| 1.0 - (-TAU * khz * 1_000.0 / hoch).exp()),
            ),
            traege: [
                traege(0.018),
                traege(0.003),
                traege(0.024),
                traege(0.012),
                traege(0.15),
            ],
            ein: [0.0; 8],
            kondensator: [0.0; 8],
            tief: [0.0; 8],
            vor: [0.0; 8],
            wurzel: [0.0; 8],
            punkt: [0.0; 8],
            kathode: [0.0; 8],
            gitter: [0.0; 8],
            summe: [0.0; 8],
            zug: [0.0; 8],
            last: [0.0; 2],
            einbruch: [0.0; 2],
        };
        s.ruhelage();
        s.ruhe_aus = std::array::from_fn(|i| s.vor[i] / s.wurzel[i]);
        s
    }

    fn ruhelage(&mut self) {
        for z in [
            &mut self.ein,
            &mut self.kondensator,
            &mut self.tief,
            &mut self.kathode,
            &mut self.gitter,
            &mut self.summe,
            &mut self.zug,
        ] {
            *z = [0.0; 8];
        }
        self.vor = self.ruhe;
        self.punkt = self.ruhe;
        self.wurzel = std::array::from_fn(|i| {
            let b = self.ruhe[i];
            (1.0 + self.q_oben[i] * b * b).sqrt()
        });
        self.last = [0.0; 2];
        self.einbruch = [0.0; 2];
    }

    fn spiegle(&mut self) {
        for z in [
            &mut self.k.wert,
            &mut self.ein,
            &mut self.kondensator,
            &mut self.tief,
            &mut self.vor,
            &mut self.wurzel,
            &mut self.punkt,
            &mut self.kathode,
            &mut self.gitter,
            &mut self.summe,
            &mut self.zug,
        ] {
            spiegle(z);
        }
        self.last[1] = self.last[0];
        self.einbruch[1] = self.einbruch[0];
    }

    /// Ausgeklungenes auf null; wahr, wenn die Stufen in Ruhe sind.
    fn raeume(&mut self) -> bool {
        let mut felder = [
            self.ein,
            self.kondensator,
            self.tief,
            self.kathode,
            self.gitter,
        ];
        let leer = raeume(&mut felder);
        [
            self.ein,
            self.kondensator,
            self.tief,
            self.kathode,
            self.gitter,
        ] = felder;
        for e in &mut self.einbruch {
            if *e < ERHOLT {
                *e = 0.0;
            }
        }
        leer && self.einbruch == [0.0; 2]
    }

    /// Vier Teilabtastwerte durch alle Stufen; heraus kommt die Endstufe. `N` sind die gerechneten Bahnen: acht, oder vier,
    /// solange beide Seiten gleich sind.
    #[inline(always)]
    #[allow(
        clippy::needless_range_loop,
        reason = "gleich viele Bahnen über gleich lange Felder"
    )]
    fn schritt<const N: usize>(
        &mut self,
        u: [[f32; 2]; TEILE],
        klang: &mut Klangregelung,
        nachgeben: f32,
    ) -> [[f32; 2]; TEILE] {
        let teil = 1.0 / TEILE as f32;
        let traege = self.traege;
        // Der Arbeitspunkt: wohin Kathode und Gitter ihn nach dem vorigen Frame schieben, in vier gleichen Schritten. Am
        // Ende steht er genau dort; um einen Rundungsfehler daneben kämen die Stufen nie zur Ruhe.
        let (mut weg, mut ziel) = ([0.0f32; 8], [0.0f32; 8]);
        for i in 0..N {
            let (mittel, zug) = (self.summe[i] * teil, self.zug[i] * teil);
            self.kathode[i] += (mittel - self.kathode[i]) * traege[0];
            let d = zug - self.gitter[i];
            self.gitter[i] += d * if d > 0.0 { traege[1] } else { traege[2] };
            let last = KATHODE[i % SEITE] * self.kathode[i] + GITTER[i % SEITE] * self.gitter[i];
            ziel[i] = self.ruhe[i] - nachgeben * last;
            weg[i] = (ziel[i] - self.punkt[i]) * teil;
        }
        // Die Versorgung der Endstufe.
        let mut spannung = [1.0f32; 2];
        for c in 0..N / SEITE {
            let d = self.last[c] * teil - self.einbruch[c];
            self.einbruch[c] += d * if d > 0.0 { traege[3] } else { traege[4] };
            spannung[c] = 1.0 - 0.5 * nachgeben * self.einbruch[c].min(1.0);
        }
        for i in 0..N {
            self.k.wert[i] += self.k.schritt[i];
            klang.gewicht.wert[i] += klang.gewicht.schritt[i];
        }
        let mut k = self.k.wert;
        k[3] /= spannung[0];
        k[7] /= spannung[1];

        let (mut mittel, mut summe, mut zug) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
        let mut aus = [[0.0f32; 2]; TEILE];
        self.last = [0.0; 2];
        for (u, aus) in u.into_iter().zip(&mut aus) {
            self.ein[0] = u[0];
            self.ein[SEITE] = u[1];
            for i in 0..N {
                self.punkt[i] += weg[i];
                let v = self.ein[i] * k[i] - self.kondensator[i];
                mittel[i] += v;
                let x = v + self.punkt[i];
                let q = if x < 0.0 {
                    self.q_unten[i]
                } else {
                    self.q_oben[i]
                };
                let s = (1.0 + q * x * x).sqrt();
                let (a, sa) = (self.vor[i], self.wurzel[i]);
                let gleich = a * x >= 0.0;
                let zaehler = if gleich {
                    a + x
                } else {
                    x * x * (sa + 1.0) - a * a * (s + 1.0)
                };
                let nenner = if gleich {
                    sa + s
                } else {
                    (sa + 1.0) * (s + 1.0) * (x - a)
                };
                let y = zaehler / nenner - self.ruhe_aus[i];
                self.vor[i] = x;
                self.wurzel[i] = s;
                summe[i] += y;
                let strom = if x > GITTER_AB { x - GITTER_AB } else { 0.0 };
                zug[i] += if strom < 2.0 { strom } else { 2.0 };
                self.tief[i] += self.miller[i] * (y - self.tief[i]);
            }
            for c in 0..N / SEITE {
                let endstufe = self.tief[SEITE * c + 3];
                self.last[c] += endstufe.abs();
                aus[c] = endstufe * spannung[c];
            }
            if N == SEITE {
                aus[1] = aus[0];
            }
            let t = self.tief;
            let klang = klang.schritt::<N>([t[2], t[SEITE + 2]]);
            self.ein = [0.0, t[0], t[1], klang[0], 0.0, t[4], t[5], klang[1]];
        }
        for i in 0..N {
            self.kondensator[i] += self.koppel[i] * mittel[i] * teil;
        }
        self.punkt = ziel;
        self.summe = summe;
        self.zug = zug;
        aus
    }
}

impl Klangregelung {
    fn stelle(&mut self, n: &netz::Netz, hoch: f64, sofort: bool) {
        // Die letzte Bahn folgt ihrem Eingang ganz: der gerade Anteil.
        self.g = std::array::from_fn(|i| {
            n.pol
                .get(i % SEITE)
                .map_or(1.0, |p| (1.0 - (-p / hoch).exp()) as f32)
        });
        let gewicht = |i: usize| *n.gewicht.get(i % SEITE).unwrap_or(&n.gerade) as f32;
        self.gewicht.nach(std::array::from_fn(gewicht), sofort);
    }

    #[inline(always)]
    fn schritt<const N: usize>(&mut self, x: [f32; 2]) -> [f32; 2] {
        let x: Bahnen = std::array::from_fn(|i| x[i / SEITE]);
        let mut y = [0.0f32; 8];
        for i in 0..N {
            self.z[i] += self.g[i] * (x[i] - self.z[i]);
            y[i] = self.gewicht.wert[i] * self.z[i];
        }
        [(y[0] + y[2]) + (y[1] + y[3]), (y[4] + y[6]) + (y[5] + y[7])]
    }
}

impl Spureffekt for Verstaerker {
    fn parameter(&mut self, name: &str, wert: f64) {
        if !wert.is_finite() {
            return;
        }
        let wert = wert as f32;
        if name == "mix" {
            let mix = wert.clamp(0.0, 1.0);
            if self.leer {
                self.mix.setze_sofort(mix);
            } else {
                self.mix.setze_ziel(mix);
            }
            return;
        }
        let gefunden = REGLER
            .iter()
            .zip(&mut self.regler)
            .find(|(r, _)| r.0 == name);
        let Some((&(_, min, max, oktaven), regler)) = gefunden else {
            return;
        };
        let wert = wert.clamp(min, max);
        let wert = if oktaven { wert.log2() } else { wert };
        if self.leer {
            regler.setze_sofort(wert);
            self.stelle(true);
        } else {
            regler.setze_ziel(wert);
        }
    }

    #[inline]
    fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let x = [rein(links), rein(rechts)];
        let stille = x == [0.0; 2];
        if self.leer {
            if stille {
                return (0.0, 0.0);
            }
            self.leer = false;
            self.takt = 0;
            self.still = 0;
        }
        if self.takt == 0 {
            if self.kontrolle() && stille {
                self.ruhe();
                return (0.0, 0.0);
            }
            self.takt = KONTROLLTAKT;
        }
        self.takt -= 1;
        if self.gleich && x[0] != x[1] {
            self.spiegle();
            self.gleich = false;
        }

        self.getrennt.wert += self.getrennt.schritt;
        let g = self.getrennt.wert;
        let (mut ein, mut tief) = (x, [0.0; 2]);
        if g > 0.0 {
            let (t, h) = (self.filtere(TIEFE, x), self.filtere(REST, x));
            for c in 0..2 {
                ein[c] = x[c] - g * (h[c] + x[c]);
                tief[c] = g * t[c];
            }
        }
        let y = self.filtere(STRAFFUNG, ein);
        let y = self.filtere(FAERBUNG, y);
        let [a, b] = self.auf.hinauf(&HALBBAND_FEIN, y);
        let [a, b] = [a, b].map(|x| self.auf_hoch.hinauf(&HALBBAND_WEIT, x));
        let nachgeben = self.regler[NACHGEBEN].wert();
        let u = [a[0], a[1], b[0], b[1]];
        let z = if self.gleich {
            self.stufen.schritt::<4>(u, &mut self.klang, nachgeben)
        } else {
            self.stufen.schritt::<8>(u, &mut self.klang, nachgeben)
        };
        let z = [[z[0], z[1]], [z[2], z[3]]].map(|w| self.ab_hoch.hinunter(&HALBBAND_WEIT, w));
        let y = self.ab.hinunter(&HALBBAND_FEIN, z);
        let y = self.filtere(TIEFTON, y);
        let y = self.filtere(ABNAHME, y).map(rein);
        self.still = if stille && y == [0.0; 2] {
            self.still.saturating_add(1)
        } else {
            0
        };
        let box_ = self.lautsprecher(y);
        self.laut.wert += self.laut.schritt;

        self.leitung[self.stelle] = [x[0], x[1], tief[0], tief[1]];
        let alt = self.leitung[(self.stelle + LEITUNG - self.laufzeit) % LEITUNG];
        self.stelle = (self.stelle + 1) % LEITUNG;
        let mix = self.mix.naechstes();
        // Drei Stufen drehen die Polung; das Minus stellt sie wieder her.
        let aus = |c: usize| (1.0 - mix) * alt[c] + mix * (alt[c + 2] - self.laut.wert * box_[c]);
        (aus(0), aus(1))
    }

    fn ruht(&self) -> bool {
        self.leer
    }
}

#[cfg(test)]
mod tests {
    use super::super::spureffekt::probe::{
        RATE, Rauschen, bau, groesster_schritt, haelt_extreme_aus, miss_kosten, ruhe_ist_bitgleich,
    };
    use super::*;
    use crate::projekt::EffectKind::Amplifier;
    use crate::projekt::spureffekte::effekt_fuer_test;

    const ARTEN: [&str; 5] = ["crunch", "clean", "lead", "wall", "bass"];
    const BOXEN: [&str; 4] = ["stack", "combo", "tower", "direct"];

    fn effektiv(x: &[f32]) -> f32 {
        (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Betrag je Frequenz in ganzen Hertz über eine Sekunde, `(Amplitude)`.
    fn linie(y: &[f32], hz: usize) -> f64 {
        let n = RATE as usize;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, y) in y.iter().take(n).enumerate() {
            let w = std::f64::consts::TAU * ((i * hz) % n) as f64 / n as f64;
            re += f64::from(*y) * w.cos();
            im += f64::from(*y) * w.sin();
        }
        2.0 * re.hypot(im) / n as f64
    }

    /// Eine Sekunde des Tons, nachdem er eine halbe eingeschwungen ist.
    fn antwort_auf(e: &mut dyn Spureffekt, ton: &dyn Fn(usize) -> f32) -> Vec<f32> {
        (0..RATE as usize * 3 / 2)
            .map(|n| e.schritt(ton(n), ton(n)).0)
            .skip(RATE as usize / 2)
            .collect()
    }

    fn sinus(hz: f32, hoch: f32) -> impl Fn(usize) -> f32 {
        move |n| hoch * (std::f32::consts::TAU * hz * (n % 48_000) as f32 / 48_000.0).sin()
    }

    /// Ein Dreiklang in jeder Art, Zerrung und Box: gleich laut wie sein Eingang.
    #[test]
    fn jede_stellung_ist_gleich_laut() {
        let ton = |n: usize| {
            [110.0f32, 165.0, 220.0, 277.0]
                .iter()
                .map(|hz| sinus(*hz, 0.07)(n))
                .sum::<f32>()
        };
        let ein: Vec<f32> = (0..48_000).map(ton).collect();
        for art in ARTEN {
            for (gehaeuse, zerrung) in [("stack", 0.0), ("combo", 0.5), ("tower", 1.0)] {
                let mut e = bau(
                    Amplifier,
                    1.0,
                    &[("gain", zerrung)],
                    &[("channel", art), ("cabinet", gehaeuse)],
                );
                let db = 20.0 * (effektiv(&antwort_auf(&mut *e, &ton)) / effektiv(&ein)).log10();
                assert!(
                    db.abs() < 5.0,
                    "{art}, {gehaeuse}, Zerrung {zerrung}: {db} dB"
                );
            }
        }
    }

    /// Mehr Zerrung heisst mehr Obertöne; die reine Tiefe lässt einen Bass unberührt.
    #[test]
    fn zerrung_macht_obertoene_und_die_tiefe_bleibt_rein() {
        let klirr = |zahlen: &[(&str, f64)], hz: usize| {
            let mut e = bau(Amplifier, 1.0, zahlen, &[("cabinet", "direct")]);
            let y = antwort_auf(&mut *e, &sinus(hz as f32, 0.2));
            let grund = linie(&y, hz);
            (2..12)
                .map(|k| linie(&y, k * hz).powi(2))
                .sum::<f64>()
                .sqrt()
                / grund
        };
        assert!(klirr(&[("gain", 0.1)], 220) < 0.5 * klirr(&[("gain", 0.9)], 220));
        let (verzerrt, sauber) = (
            klirr(&[("gain", 0.8)], 50),
            klirr(&[("gain", 0.8), ("cleanHz", 300.0)], 50),
        );
        // 23 % bei 50 Hz, 41 % bei 220 Hz: Der Hochpass vor den Stufen strafft den Bass, bevor er zerrt. So ist es gewollt.
        assert!(
            verzerrt > 0.2 && sauber < 0.01 * verzerrt,
            "{verzerrt} und {sauber}"
        );
    }

    /// Voll aufgedreht: Zwischen den Obertönen steht nichts, was dort nicht hingehört.
    #[test]
    fn keine_spiegeltoene() {
        for (art, hz, grenze) in [
            ("lead", 661usize, -66.0),
            ("wall", 1_237, -58.0),
            ("crunch", 2_633, -60.0),
        ] {
            let mut e = bau(
                Amplifier,
                1.0,
                &[("gain", 1.0), ("sag", 0.0)],
                &[("channel", art)],
            );
            let y = antwort_auf(&mut *e, &sinus(hz as f32, 0.3));
            let n = y.len();
            let (mut re, mut im) = (vec![0.0f64; 65_536], vec![0.0f64; 65_536]);
            // Eine Sekunde ist keine Zweierpotenz: Fenster (Blackman-Harris) statt ganzer Perioden.
            for (i, re) in re.iter_mut().enumerate().take(n) {
                let t = std::f64::consts::TAU * i as f64 / n as f64;
                let fenster = 0.358_75 - 0.488_29 * t.cos() + 0.141_28 * (2.0 * t).cos()
                    - 0.011_68 * (3.0 * t).cos();
                *re = f64::from(y[i]) * fenster;
            }
            crate::analyze::fft::fft(&mut re, &mut im);
            let (mut oben, mut fremd) = (0.0f64, 0.0f64);
            for k in 200..29_000 {
                let f = k as f64 * f64::from(RATE) / 65_536.0;
                let b = re[k].hypot(im[k]);
                oben = oben.max(b);
                let abstand = (f / hz as f64 - (f / hz as f64).round()).abs() * hz as f64;
                if abstand > 8.0 {
                    fremd = fremd.max(b);
                }
            }
            let db = 20.0 * (fremd / oben).log10();
            assert!(db < grenze, "{art}, {hz} Hz: {db} dB");
        }
    }

    /// Trocken und nass liegen übereinander: Beim Mischen entsteht kein Kammfilter.
    #[test]
    fn trocken_und_nass_kommen_gleichzeitig() {
        let mut e = bau(
            Amplifier,
            1.0,
            &[("gain", 0.0), ("sag", 0.0)],
            &[("channel", "clean"), ("cabinet", "direct")],
        );
        let mut r = Rauschen(0x5a5a_1234);
        let ein: Vec<f32> = (0..48_000).map(|_| 0.05 * r.wert()).collect();
        let aus: Vec<f32> = ein.iter().map(|x| e.schritt(*x, *x).0).collect();
        let passt = |v: usize| (4_800..47_000).map(|n| ein[n] * aus[n + v]).sum::<f32>();
        let ort = (0..40)
            .max_by(|a, b| passt(*a).total_cmp(&passt(*b)))
            .unwrap();
        let soll = (LAUFZEIT + LAUFZEIT_BOX).round() as usize;
        assert!(ort.abs_diff(soll) <= 1, "Laufzeit {ort} statt {soll}");
        assert!(passt(ort) > 0.0, "gleiche Polung");
    }

    #[test]
    fn ruhe_ist_bitgleich_ohne_und_mit_gerechneten_pausen() {
        for (art, zerrung) in ARTEN.into_iter().zip([0.5, 1.0, 1.0, 0.0, 0.9]) {
            ruhe_ist_bitgleich(
                &|| {
                    bau(
                        Amplifier,
                        0.8,
                        &[("cleanHz", 120.0), ("gain", zerrung)],
                        &[("channel", art)],
                    )
                },
                &[
                    ("gain", 0.9),
                    ("treble", 0.2),
                    ("mix", 1.0),
                    ("tightHz", 200.0),
                    ("cleanHz", 20.0),
                ],
                2 * RATE as usize,
            );
        }
    }

    #[test]
    fn sechzig_sekunden_an_den_anschlaegen() {
        for (art, gehaeuse) in ARTEN.into_iter().zip(BOXEN.into_iter().cycle()) {
            haelt_extreme_aus(Amplifier, &[("channel", art), ("cabinet", gehaeuse)], 6.0);
        }
    }

    /// Gleicher Ton auf beiden Seiten kostet die halbe Rechnung und klingt Bit für Bit wie die ganze: gegen einen zweiten
    /// Verstärker, der immer beide Seiten rechnet; danach hören beide zwei verschiedene Seiten, dann wieder Stille.
    #[test]
    fn eine_seite_genuegt_solange_beide_gleich_sind() {
        for art in ARTEN {
            let effekt =
                effekt_fuer_test(Amplifier, 0.8, &[("cleanHz", 90.0)], &[("channel", art)]);
            let neu = || Verstaerker::neu(RATE, &Spurwerte::neu(&effekt).unwrap());
            let (mut halb, mut ganz) = (neu(), neu());
            let mut rauschen = Rauschen(0x1234_5678);
            let ton = sinus(110.0, 0.3);
            for n in 0..4 * RATE as usize {
                let x = if n < 60_000 {
                    ton(n) + 0.05 * rauschen.wert()
                } else {
                    0.0
                };
                let r = if n > 30_000 && n < 60_000 { 0.3 * x } else { x };
                if n % 7_000 == 5_000 {
                    for e in [&mut halb, &mut ganz] {
                        e.parameter("gain", (n % 3) as f64 / 3.0);
                    }
                }
                let (a, b) = (halb.schritt(x, r), ganz.schritt(x, r));
                if ganz.gleich {
                    ganz.spiegle();
                    ganz.gleich = false;
                }
                assert_eq!(
                    (a.0.to_bits(), a.1.to_bits()),
                    (b.0.to_bits(), b.1.to_bits()),
                    "{art}, Frame {n}"
                );
                assert_eq!(halb.gleich, halb.leer || n <= 30_000, "{art}, Frame {n}");
            }
            assert!(halb.leer && ganz.leer && halb.gleich);
        }
    }

    /// Jeder Regler springt von Anschlag zu Anschlag, ohne dass es knackt.
    #[test]
    fn regler_springen_ohne_knack() {
        for (name, von, bis) in REGLER
            .iter()
            .map(|r| (r.0, r.1, r.2))
            .chain([("mix", 0.0, 1.0)])
        {
            let mix = if name == "mix" { von } else { 1.0 };
            let mut e = bau(Amplifier, f64::from(mix), &[], &[("channel", "clean")]);
            e.parameter(name, f64::from(von));
            let (ruhig, sprung) = groesster_schritt(&mut *e, &sinus(150.0, 0.12), &|e| {
                e.parameter(name, f64::from(bis))
            });
            assert!(
                sprung < 1.25 * ruhig + 0.004,
                "{name}: {sprung} statt {ruhig}"
            );
        }
    }

    #[test]
    #[ignore = "Messung: cargo test --profile probe kosten -- --ignored --nocapture"]
    fn kosten() {
        for art in ["clean", "lead"] {
            miss_kosten(
                &format!("Verstärker {art}"),
                &mut *bau(Amplifier, 1.0, &[], &[("channel", art)]),
            );
        }
        miss_kosten(
            "Verstärker mit reiner Tiefe",
            &mut *bau(Amplifier, 1.0, &[("cleanHz", 120.0)], &[]),
        );
    }
}
