//! Clubfilter: ein Regler von zu bis offen. Links schliesst ein Tiefpass, rechts ein Hochpass, in der Mitte ist der
//! Effekt weg — dort ist der Ausgang der Eingang, Bit für Bit. Im Projekt `clubFilter`.
//!
//! Alles rechnet bei doppelter Abtastrate ([`super::allpasspaar`]). Zuerst der Biss: eine weiche Sättigung
//! `G·x / √(1 + (G²−1)·x²)`, im Pegel ausgeglichen.

use super::Glaetter;
use super::allpasspaar::{Allpasskette, HALBBAND_FEIN};
use super::bewegung::{GROSS, raeume, sinus};
use super::mixkern::Regler;
use super::spureffekt::{Rampe, Spureffekt, Taktlage};
use crate::projekt::spureffekte::Spurwerte;

/// Die Regler des Filters über einem ganzen Mix, mit denselben Bereichen wie am Effekt einer Spur.
pub(crate) const CLUBFILTER_REGLER: [Regler; 3] = [
    Regler {
        kennung: "clubfilter.position",
        min: -1.0,
        max: 1.0,
        vorgabe: 0.0,
        einheit: "",
    },
    Regler {
        kennung: "clubfilter.resonanz",
        min: 0.0,
        max: 1.0,
        vorgabe: 0.5,
        einheit: "",
    },
    Regler {
        kennung: "clubfilter.bissDb",
        min: 0.0,
        max: 24.0,
        vorgabe: 6.0,
        einheit: "dB",
    },
];

/// Kontrolltakt der Koeffizienten.
const KONTROLLTAKT: u32 = 8;
/// So nah an der Mitte ist die Mitte.
const TOTGANG: f32 = 0.004;
/// Die Fahrt links: von hier (offen) so viele Oktaven hinab.
const TIEF_OFFEN_HZ: f32 = 28_000.0;
const TIEF_OKTAVEN: f32 = 8.87;
const HOCH_OFFEN_HZ: f32 = 10.0;
const HOCH_OKTAVEN: f32 = 10.228_819;
/// Die Frequenz der Form: von hier je Seite so viele Oktaven, 30 Hz bis 18 kHz.
const FORM_MITTE_HZ: f32 = 734.85;
const FORM_OKTAVEN: f32 = 4.614_4;
/// Bis hierher wachsen Biss, Resonanz und Abstand von der Mitte aus: links bis 15 kHz, rechts bis 41 Hz.
const ANLAUF_TIEF: f32 = 0.1;
const ANLAUF_HOCH: f32 = 0.2;
/// Dämpfung der beiden Stufen eines Butterworth 4. Ordnung: `1/0,5412` und `1/1,3066`.
const DAEMPFUNG_VOR: f32 = 1.847_759;
const DAEMPFUNG_STEIL: f32 = 0.765_366_9;
/// Eine Stufe allein.
const DAEMPFUNG_SANFT: f32 = std::f32::consts::SQRT_2;
/// Die Dämpfung bei neun Zehnteln des Reglers, und am Anschlag: darunter null, dort schwingt es von selbst.
const DAEMPFUNG_KNAPP: f32 = 0.03;
const DAEMPFUNG_FREI: f32 = -0.06;
/// Bei diesem Pegel ist der Biss laut wie trocken (−9 dBFS).
const EICHPEGEL: f32 = 0.35;
/// Blende beim Einsetzen und Verlassen einer Seite.
const BLENDE_S: f32 = 0.010;
const TAU_LAGE_MS: f32 = 5.0;
const TAU_MS: f32 = 12.0;
/// Nach so langer Stille pfeift nichts mehr weiter.
const AUSKLANG_S: f32 = 1.5;
const DAEMPFUNG_AUSKLANG: f32 = 0.1;
/// Die Hüllkurve für „Folgt“, und wo sie still ist.
const HUELLE_AUF_S: f32 = 0.005;
const HUELLE_AB_S: f32 = 0.075;
const HUELLE_STILL: f32 = 1.0e-5;

/// Die Dämpfung der Resonanzstufe bei `r` (0 bis 1): gleichmässig in Dezibel, das letzte Zehntel führt ins Pfeifen.
fn daempfung(r: f32, steil: bool) -> f32 {
    let offen = if steil {
        DAEMPFUNG_STEIL
    } else {
        DAEMPFUNG_SANFT
    };
    if r <= 0.9 {
        offen * (DAEMPFUNG_KNAPP / offen).powf((r / 0.9).max(0.0).powf(1.3))
    } else {
        DAEMPFUNG_KNAPP + (r.min(1.0) - 0.9) * 10.0 * (DAEMPFUNG_FREI - DAEMPFUNG_KNAPP)
    }
}

/// Tief, Band und Hoch, wie `form` (−1 bis 1) sie mischt.
#[inline(always)]
fn anteile(form: f32) -> [f32; 3] {
    [(-form).max(0.0), 1.0 - form.abs(), form.max(0.0)]
}

/// Eine der beiden Stufen: zwei Speicher je Seite.
#[derive(Debug, Clone, Copy, Default)]
struct Stufe {
    z: [[f32; 2]; 2],
    /// Die Bandschwingung zuletzt: der Anfang der Näherung (ein Feld im Feld, damit `raeume` beide gleich liest).
    band: [[f32; 2]; 1],
}

impl Stufe {
    /// Mit Resonanz: `y·(1+g)² − g·k·y/√(1+y²) = g·(x − z₂) + z₁` hat eine Lösung; zwei Schritte nach Newton vom
    /// letzten Wert aus.
    #[inline(always)]
    #[allow(
        clippy::needless_range_loop,
        reason = "beide Seiten über gleich lange Felder"
    )]
    fn schwinge(&mut self, x: [f32; 2], g: f32, k: f32, an: [f32; 3]) -> [f32; 2] {
        let nenner = (1.0 + g) * (1.0 + g);
        let gk = g * k;
        let z = &mut self.z;
        let mut aus = [0.0; 2];
        for c in 0..2 {
            let rechts = g * (x[c] - z[1][c]) + z[0][c];
            let mut y = self.band[0][c];
            for _ in 0..2 {
                let w = 1.0 / (1.0 + y * y).sqrt();
                let w3 = w * w * w;
                y = (rechts + gk * y * y * y * w3) / (nenner - gk * w3);
            }
            self.band[0][c] = y;
            let tief = g * y + z[1][c];
            z[0][c] = 2.0 * y - z[0][c];
            z[1][c] = 2.0 * tief - z[1][c];
            let hoch = x[c] - (2.0 * y - k * y / (1.0 + y * y).sqrt()) - tief;
            aus[c] = an[0] * tief + an[1] * y + an[2] * hoch;
        }
        aus
    }

    /// Ohne Resonanz, geradlinig: die erste Stufe des steilen Filters.
    #[inline(always)]
    #[allow(
        clippy::needless_range_loop,
        reason = "beide Seiten über gleich lange Felder"
    )]
    fn ebne(&mut self, x: [f32; 2], g: f32, an: [f32; 3]) -> [f32; 2] {
        let a = 1.0 / (1.0 + g * (g + DAEMPFUNG_VOR));
        let z = &mut self.z;
        let mut aus = [0.0; 2];
        for c in 0..2 {
            let band = a * (z[0][c] + g * (x[c] - z[1][c]));
            let tief = z[1][c] + g * band;
            z[0][c] = 2.0 * band - z[0][c];
            z[1][c] = 2.0 * tief - z[1][c];
            self.band[0][c] = band;
            let breit = DAEMPFUNG_VOR * band;
            aus[c] = an[0] * tief + an[1] * breit + an[2] * (x[c] - breit - tief);
        }
        aus
    }

    fn raeume(&mut self) -> bool {
        raeume(&mut self.z) & raeume(&mut self.band)
    }
}

/// Ein ganzes Filter aus zwei Stufen: im Griff der Tiefpass oder der Hochpass, in der Form das einzige.
#[derive(Debug, Clone, Copy, Default)]
struct Zweig {
    /// `tan(π f / Rate)`, untere und obere Stufe.
    g: [Rampe; 2],
    /// `2 − Dämpfung`.
    k: [Rampe; 2],
    /// Bandverstärkung der unteren Stufe und ihr Anteil, wenn beide nebeneinander stehen.
    band: Rampe,
    neben: Rampe,
    form: Rampe,
    /// Ob die Stufen auseinander stehen.
    doppelt: bool,
    stufen: [Stufe; 2],
}

impl Zweig {
    #[inline(always)]
    fn schritt(&mut self, steil: bool, x: [f32; 2]) -> [f32; 2] {
        let an = anteile(self.form.wert);
        let (g, k) = (self.g, self.k);
        let [unten, oben] = &mut self.stufen;
        match (steil, self.doppelt) {
            (true, false) => {
                let x = unten.ebne(x, g[0].wert, an);
                oben.schwinge(x, g[1].wert, k[1].wert, an)
            }
            (true, true) => {
                let erst = [an[0], an[1] * self.band.wert, an[2]];
                let x = unten.schwinge(x, g[0].wert, k[0].wert, erst);
                oben.schwinge(x, g[1].wert, k[1].wert, an)
            }
            (false, false) => oben.schwinge(x, g[1].wert, k[1].wert, an),
            (false, true) => {
                let a = unten.schwinge(x, g[0].wert, k[0].wert, an);
                let b = oben.schwinge(x, g[1].wert, k[1].wert, an);
                let n = self.neben.wert;
                [b[0] + n * (a[0] - b[0]), b[1] + n * (a[1] - b[1])]
            }
        }
    }

    #[inline(always)]
    fn weiter(&mut self) {
        let ([g0, g1], [k0, k1]) = (&mut self.g, &mut self.k);
        for r in [g0, g1, k1, &mut self.form] {
            r.wert += r.schritt;
        }
        if self.doppelt {
            for r in [k0, &mut self.band, &mut self.neben] {
                r.wert += r.schritt;
            }
        }
    }

    fn stelle(
        &mut self,
        steil: bool,
        g: [f32; 2],
        d: f32,
        abstand: f32,
        form: f32,
        wie: (f32, bool),
    ) {
        let (anteil, sofort) = wie;
        let weit = abstand.min(1.0);
        // Die untere Stufe geht von der ebenen zur vollen Resonanz über, ihr Band entsprechend von Höhe 1 zu Güte.
        let d0 = if steil {
            DAEMPFUNG_VOR + weit * (d - DAEMPFUNG_VOR)
        } else {
            d
        };
        let doppelt = abstand > 0.0;
        if doppelt && !self.doppelt && !steil {
            // Nebeneinander fängt die untere als Abbild der oberen an.
            self.stufen[0] = self.stufen[1];
        }
        let ziele = [
            (&mut self.k[0], 2.0 - d0),
            (&mut self.band, DAEMPFUNG_VOR + weit * (1.0 - DAEMPFUNG_VOR)),
            (&mut self.neben, 0.5 * (4.0 * abstand).min(1.0)),
        ];
        for (r, ziel) in ziele {
            r.nach(ziel, anteil, sofort || !self.doppelt);
        }
        // Bis der Abstand angekommen ist, bleiben beide Stufen in Betrieb.
        self.doppelt = doppelt || (self.doppelt && !sofort && self.neben.wert > 0.0);
        for (r, g) in self.g.iter_mut().zip(g) {
            r.nach(g, anteil, sofort);
        }
        self.k[1].nach(2.0 - d, anteil, sofort);
        self.form.nach(form, anteil, sofort);
    }

    fn raeume(&mut self) -> bool {
        let [a, b] = &mut self.stufen;
        a.raeume() & b.raeume()
    }
}

#[derive(Debug)]
pub(crate) struct Clubfilter {
    rate: f32,
    steil: bool,
    /// Die zweite Art: Der Regler stellt nur die Frequenz.
    geformt: bool,
    /// Wohin die Hand den Griff stellt, und wohin er samt Bewegung gerade soll. Ohne Bewegung ist beides gleich.
    ziel: f32,
    soll: f32,
    lage: [Glaetter; 2],

    // Bewegung
    im_takt: Taktlage,
    schwingt: Glaetter,
    /// Schläge je Umlauf, 0 = steht.
    umlauf: f64,
    folgt: Glaetter,
    spitze: f32,
    huelle: f32,
    huellschritt: [f32; 2],
    erwacht: bool,

    resonanz: Glaetter,
    abstand: Glaetter,
    form: Glaetter,
    /// Der Biss in Dezibel.
    biss: Glaetter,
    mix: Glaetter,

    /// Tiefpass und Hochpass; in der Form nur der erste.
    zweige: [Zweig; 2],
    blende: [f32; 2],
    blendschritt: f32,

    /// Verstärkung und Ausgleich des Bisses.
    verstaerkung: Rampe,
    ausgleich: Rampe,
    /// Eingang und Wurzel des letzten Teilabtastwerts.
    davor: [[f32; 2]; 2],
    auf: Allpasskette<3>,
    ab: Allpasskette<3>,

    takt: u32,
    laut: bool,
    still: u32,
    /// Es klingt nichts.
    leer: bool,
    /// In der Mitte: Der Eingang geht unberührt durch.
    neutral: bool,
}

impl Clubfilter {
    pub(crate) fn neu(rate: u32, bpm: f64, w: &Spurwerte) -> Self {
        let (steil, geformt) = (w.wahl("slope") == 0, w.wahl("mode") == 1);
        Self::bauen(rate as f32, bpm, steil, geformt, |name| match name {
            "mix" => w.mix(),
            _ => w.zahl(name),
        })
    }

    /// Über einen ganzen Mix: steil, voll gemischt, in der Mitte, ohne Bewegung.
    pub(crate) fn fuer_mix(rate: f32) -> Self {
        let [_, resonanz, biss] = &CLUBFILTER_REGLER;
        Self::bauen(rate, 120.0, true, false, |name| match name {
            "resonance" => resonanz.vorgabe,
            "driveDb" => biss.vorgabe,
            "mix" => 1.0,
            _ => 0.0,
        })
    }

    fn bauen(rate: f32, bpm: f64, steil: bool, geformt: bool, wert: impl Fn(&str) -> f32) -> Self {
        let fs = rate.max(8_000.0);
        let takt = fs / KONTROLLTAKT as f32;
        let mut s = Self {
            rate: fs,
            steil,
            geformt,
            ziel: rastet(wert("sweep"), geformt),
            soll: 0.0,
            lage: [0.0; 2].map(|v| Glaetter::neu(takt, TAU_LAGE_MS, v)),
            im_takt: Taktlage::neu(fs, bpm),
            schwingt: Glaetter::neu(takt, TAU_MS, wert("waveDepth")),
            umlauf: f64::from(wert("waveBeats")),
            folgt: Glaetter::neu(takt, TAU_MS, wert("follow")),
            spitze: 0.0,
            huelle: 0.0,
            huellschritt: [HUELLE_AUF_S, HUELLE_AB_S].map(|s| 1.0 - (-1.0 / (s * takt)).exp()),
            erwacht: false,
            resonanz: Glaetter::neu(takt, TAU_MS, wert("resonance")),
            abstand: Glaetter::neu(takt, TAU_MS, wert("spreadOct")),
            form: Glaetter::neu(takt, TAU_MS, wert("morph")),
            biss: Glaetter::neu(takt, TAU_MS, wert("driveDb")),
            mix: Glaetter::neu(fs, TAU_MS, wert("mix")),
            zweige: [Zweig::default(); 2],
            blende: [0.0; 2],
            blendschritt: 1.0 / (BLENDE_S * fs),
            verstaerkung: Rampe::default(),
            ausgleich: Rampe::default(),
            davor: [[0.0; 2], [1.0; 2]],
            auf: Allpasskette::neu(),
            ab: Allpasskette::neu(),
            takt: 0,
            laut: false,
            still: 0,
            leer: true,
            neutral: false,
        };
        s.springe();
        s
    }

    /// Ein Regler aus [`CLUBFILTER_REGLER`]; `false`, wenn er nicht dazugehört.
    pub(crate) fn setze(&mut self, kennung: &str, wert: f32) -> bool {
        let name = match kennung {
            "clubfilter.position" => "sweep",
            "clubfilter.resonanz" => "resonance",
            "clubfilter.bissDb" => "driveDb",
            _ => return false,
        };
        self.parameter(name, f64::from(wert));
        true
    }

    /// In der Mitte und dort angekommen: Der Eingang ist der Ausgang, niemand muss ihn rechnen.
    #[inline]
    pub(crate) fn steht_offen(&self) -> bool {
        self.neutral
    }

    /// Es klingt gerade etwas, auch wenn er es nicht gesehen hat, weil ihn in der Mitte niemand ruft: Der nächste Dreh
    /// fährt los, statt zu springen.
    pub(crate) fn wecke(&mut self) {
        if self.leer {
            self.leer = false;
            self.takt = 0;
            self.still = 0;
        }
    }

    #[inline(always)]
    fn seiten(&self) -> [bool; 2] {
        if self.geformt {
            [true, false]
        } else {
            [self.soll < 0.0, self.soll > 0.0]
        }
    }

    /// Ob sich der Griff von selbst bewegt.
    #[inline]
    fn bewegt(&self) -> bool {
        (self.umlauf > 0.0 && self.schwingt.fest() != Some(0.0)) || self.folgt.fest() != Some(0.0)
    }

    /// Wohin das Filter gerade soll: der Griff, verschoben um Takt und Lautstärke.
    fn wohin(&self) -> f32 {
        if !self.bewegt() {
            return self.ziel;
        }
        let welle = if self.umlauf > 0.0 {
            // sin² des halben Umlaufs: ein Kosinus, also ein Sinus um ein Viertel weiter.
            0.5 - 0.5 * sinus(self.im_takt.umlauf(self.umlauf).wrapping_add(1 << 30))
        } else {
            0.0
        };
        let laut = (self.huelle / EICHPEGEL).min(1.0).sqrt();
        (self.ziel + self.schwingt.wert() * welle + self.folgt.wert() * laut).clamp(-1.0, 1.0)
    }

    /// Die eigene Lautstärke, nur solange der Griff ihr folgt.
    fn hoere_zu(&mut self) {
        let spitze = std::mem::take(&mut self.spitze);
        if self.folgt.fest() == Some(0.0) {
            self.huelle = 0.0;
            return;
        }
        let [auf, ab] = self.huellschritt;
        let weich = if spitze > self.huelle { auf } else { ab };
        self.huelle += weich * (spitze - self.huelle);
        if self.huelle < HUELLE_STILL {
            self.huelle = 0.0;
        }
    }

    /// Alles sofort an seinen Ort (Bau und Ruhe: es klingt nichts).
    fn springe(&mut self) {
        self.soll = self.wohin();
        for g in &mut self.lage {
            g.setze_sofort(self.soll);
        }
        let seiten = self.seiten();
        self.neutral = seiten == [false; 2] && !self.bewegt();
        self.blende = seiten.map(|an| f32::from(u8::from(an)));
        self.stelle(true);
    }

    /// Nach einem Dreh an der Bewegung: In Ruhe steht gleich alles, sonst wacht die Mitte auf.
    fn bewege(&mut self) {
        if self.leer {
            self.springe();
        } else if self.bewegt() {
            self.neutral = false;
        }
    }

    /// Die Koeffizienten zur heutigen Lage.
    fn stelle(&mut self, sofort: bool) {
        let p = self.lage[1].wert();
        let (anlauf, hz, form) = if self.geformt {
            (
                [1.0, 0.0],
                [FORM_MITTE_HZ * (FORM_OKTAVEN * p).exp2(); 2],
                [self.form.wert(); 2],
            )
        } else {
            (
                [
                    (-p / ANLAUF_TIEF).clamp(0.0, 1.0),
                    (p / ANLAUF_HOCH).clamp(0.0, 1.0),
                ],
                [
                    TIEF_OFFEN_HZ * (TIEF_OKTAVEN * p.min(0.0)).exp2(),
                    HOCH_OFFEN_HZ * (HOCH_OKTAVEN * p.max(0.0)).exp2(),
                ],
                [-1.0, 1.0],
            )
        };
        let doppelt = 2.0 * self.rate;
        let teile = 1.0 / (2 * KONTROLLTAKT) as f32;
        let verstummt = self.still as f32 > AUSKLANG_S * self.rate;
        for (((z, hz), an), form) in self.zweige.iter_mut().zip(hz).zip(anlauf).zip(form) {
            let abstand = self.abstand.wert() * an;
            let halb = (0.5 * abstand).exp2();
            let g = [hz / halb, hz * halb]
                .map(|f| (std::f32::consts::PI * (f / doppelt).min(0.45)).tan());
            let mut d = daempfung(self.resonanz.wert() * an, self.steil);
            if verstummt {
                d = d.max(DAEMPFUNG_AUSKLANG);
            }
            z.stelle(self.steil, g, d, abstand, form, (teile, sofort));
        }
        let v = super::db_zu_linear(self.biss.wert() * anlauf[0].max(anlauf[1]));
        let je_frame = 1.0 / KONTROLLTAKT as f32;
        self.verstaerkung.nach(v, je_frame, sofort);
        self.ausgleich.nach(
            (1.0 + (v * v - 1.0) * EICHPEGEL * EICHPEGEL).sqrt() / v,
            je_frame,
            sofort,
        );
    }

    fn kontrolle(&mut self) {
        self.still = if self.laut {
            0
        } else {
            self.still.saturating_add(KONTROLLTAKT)
        };
        // Der Zustand vor diesem Takt.
        let mut leer = !self.laut;
        self.laut = false;
        for z in &mut self.zweige {
            leer &= z.raeume();
        }
        leer &= self.auf.raeume() & self.ab.raeume();
        if leer {
            self.davor = [[0.0; 2], [1.0; 2]];
        }
        self.hoere_zu();
        let bewegt = self.bewegt();
        self.soll = self.wohin();
        self.lage[0].setze_ziel(self.soll);
        if std::mem::take(&mut self.erwacht) && bewegt {
            // In der Ruhe fuhr der Griff nicht mit; niemand hört, wie er jetzt dorthin springt.
            for g in &mut self.lage {
                g.setze_sofort(self.soll);
            }
            self.blende = self.seiten().map(|an| f32::from(u8::from(an)));
            self.stelle(true);
        }
        let steht = (bewegt || self.lage.iter().all(|g| g.fest().is_some()))
            && [
                &self.resonanz,
                &self.abstand,
                &self.form,
                &self.biss,
                &self.schwingt,
                &self.folgt,
            ]
            .iter()
            .all(|g| g.fest().is_some());
        let seiten = self.seiten();
        let mitte = !bewegt && seiten == [false; 2] && steht && self.blende == [0.0; 2];
        if mitte && !leer {
            // Angekommen in der Mitte: Der Rest in den Filtern ist unhörbar weggeblendet.
            for z in &mut self.zweige {
                z.stufen = [Stufe::default(); 2];
            }
            self.auf = Allpasskette::neu();
            self.ab = Allpasskette::neu();
            self.davor = [[0.0; 2], [1.0; 2]];
        }
        self.neutral = mitte;
        let blende_steht = bewegt || self.blende == seiten.map(|an| f32::from(u8::from(an)));
        self.leer =
            leer && steht && blende_steht && self.huelle == 0.0 && self.mix.fest().is_some();
        if self.leer {
            return;
        }
        let naechste = self.lage[0].naechstes();
        self.lage[1].setze_ziel(naechste);
        self.lage[1].naechstes();
        for g in [
            &mut self.resonanz,
            &mut self.abstand,
            &mut self.form,
            &mut self.biss,
            &mut self.schwingt,
            &mut self.folgt,
        ] {
            g.naechstes();
        }
        self.stelle(false);
    }

    /// Biss eines Teilabtastwerts, beide Seiten.
    #[inline(always)]
    #[allow(
        clippy::needless_range_loop,
        reason = "beide Seiten über gleich lange Felder"
    )]
    fn beisse(&mut self, x: [f32; 2]) -> [f32; 2] {
        let v = self.verstaerkung.wert;
        let (rund, laut) = (v * v - 1.0, v * self.ausgleich.wert);
        let mut y = [0.0; 2];
        for c in 0..2 {
            let w = (1.0 + rund * x[c] * x[c]).sqrt();
            y[c] = laut * (x[c] + (x[c] + self.davor[0][c]) * (1.0 / (w + self.davor[1][c]) - 0.5));
            self.davor[0][c] = x[c];
            self.davor[1][c] = w;
        }
        y
    }
}

/// Die Mitte rastet, ausser in der Form: Dort ist sie eine Frequenz wie jede andere.
fn rastet(p: f32, geformt: bool) -> f32 {
    if p.abs() < TOTGANG && !geformt {
        0.0
    } else {
        p.clamp(-1.0, 1.0)
    }
}

impl Spureffekt for Clubfilter {
    fn parameter(&mut self, name: &str, wert: f64) {
        if !wert.is_finite() {
            return;
        }
        let wert = wert as f32;
        // In der Mitte klingen Resonanz, Abstand und Biss nicht: Sie dürfen springen.
        let springt = self.leer || self.neutral;
        let setze = |g: &mut Glaetter, wert: f32| {
            if springt {
                g.setze_sofort(wert);
            } else {
                g.setze_ziel(wert);
            }
        };
        match name {
            "sweep" => {
                let ziel = rastet(wert, self.geformt);
                if ziel == self.ziel {
                    return;
                }
                self.ziel = ziel;
                if self.leer {
                    self.springe();
                } else {
                    if !self.bewegt() {
                        self.soll = ziel;
                    }
                    self.neutral = false;
                }
                return;
            }
            "waveDepth" | "follow" => {
                let g = if name == "follow" {
                    &mut self.folgt
                } else {
                    &mut self.schwingt
                };
                let wert = wert.clamp(-1.0, 1.0);
                if self.leer {
                    g.setze_sofort(wert);
                } else {
                    g.setze_ziel(wert);
                }
                self.bewege();
                return;
            }
            "waveBeats" => {
                self.umlauf = f64::from(wert.clamp(0.0, 16.0));
                self.bewege();
                return;
            }
            "resonance" => setze(&mut self.resonanz, wert.clamp(0.0, 1.0)),
            "spreadOct" => setze(&mut self.abstand, wert.clamp(0.0, 4.0)),
            "morph" => setze(&mut self.form, wert.clamp(-1.0, 1.0)),
            "driveDb" => setze(&mut self.biss, wert.clamp(0.0, 24.0)),
            "mix" => setze(&mut self.mix, wert.clamp(0.0, 1.0)),
            _ => return,
        }
        if springt {
            self.stelle(true);
        }
    }

    #[inline]
    fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let y = self.frame(links, rechts);
        self.im_takt.weiter();
        y
    }

    fn ruht(&self) -> bool {
        self.leer
    }

    fn tempo(&mut self, bpm: f64) {
        self.im_takt.tempo(bpm);
    }

    fn lauf_beginnt(&mut self) {
        self.im_takt.beginne();
    }

    fn schlaglage(&mut self, schlaege: f64) {
        self.im_takt.setze(schlaege);
    }

    /// Wo der Griff gerade steht, solange er sich von selbst bewegt.
    fn jetzt(&self) -> f32 {
        if self.leer || !self.bewegt() {
            f32::NAN
        } else {
            self.lage[1].wert()
        }
    }
}

impl Clubfilter {
    #[inline]
    fn frame(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let x = [
            if links.abs() < GROSS { links } else { 0.0 },
            if rechts.abs() < GROSS { rechts } else { 0.0 },
        ];
        let stille = x == [0.0; 2];
        if self.leer {
            if stille {
                return (0.0, 0.0);
            }
            self.leer = false;
            self.takt = 0;
            self.still = 0;
            self.spitze = 0.0;
            self.erwacht = true;
        }
        if self.neutral {
            self.leer = stille;
            return (x[0], x[1]);
        }
        self.laut |= !stille;
        self.spitze = self.spitze.max(x[0].abs()).max(x[1].abs());
        if self.takt == 0 {
            self.kontrolle();
            if self.leer || self.neutral {
                return (x[0], x[1]);
            }
            self.takt = KONTROLLTAKT;
        }
        self.takt -= 1;

        let seiten = self.seiten();
        for (b, an) in self.blende.iter_mut().zip(seiten) {
            *b = if an {
                (*b + self.blendschritt).min(1.0)
            } else {
                (*b - self.blendschritt).max(0.0)
            };
        }
        let blende = self.blende;
        let mix = self.mix.naechstes();
        self.verstaerkung.wert += self.verstaerkung.schritt;
        self.ausgleich.wert += self.ausgleich.schritt;

        let mut teile = self.auf.hinauf(&HALBBAND_FEIN, x);
        for roh in &mut teile {
            let mut y = self.beisse(*roh);
            for (i, z) in self.zweige.iter_mut().enumerate() {
                if blende[i] >= 1.0 {
                    y = z.schritt(self.steil, y);
                } else if blende[i] > 0.0 {
                    let f = z.schritt(self.steil, y);
                    y = [
                        y[0] + blende[i] * (f[0] - y[0]),
                        y[1] + blende[i] * (f[1] - y[1]),
                    ];
                }
                z.weiter();
            }
            // Trocken und nass bei gleicher Laufzeit gemischt.
            *roh = [
                roh[0] + mix * (y[0] - roh[0]),
                roh[1] + mix * (y[1] - roh[1]),
            ];
        }
        let nass = self.ab.hinunter(&HALBBAND_FEIN, teile);
        let an = (blende[0] + blende[1]).min(1.0);
        if an >= 1.0 {
            (nass[0], nass[1])
        } else {
            (x[0] + an * (nass[0] - x[0]), x[1] + an * (nass[1] - x[1]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::spureffekt::probe::{
        self, RATE, bau, groesster_schritt, haelt_extreme_aus, ruhe_ist_bitgleich,
    };
    use super::*;
    use crate::projekt::EffectKind::ClubFilter;

    /// Die Lage des Reglers für eine Grenzfrequenz des Tiefpasses.
    fn links(hz: f32) -> f64 {
        f64::from(-(TIEF_OFFEN_HZ / hz).log2() / TIEF_OKTAVEN)
    }

    /// Pegel eines Sinus nach dem Filter in Dezibel gegen den Eingang, eingeschwungen.
    fn pegel_db(zahlen: &[(&str, f64)], wahlen: &[(&str, &str)], hz: f32, hoehe: f32) -> f32 {
        let mut e = bau(ClubFilter, 1.0, zahlen, wahlen);
        let mut summe = 0.0f64;
        for n in 0..48_000 {
            let phase = (n as f64 * f64::from(hz) / f64::from(RATE)).fract();
            let x = hoehe * (std::f64::consts::TAU * phase).sin() as f32;
            let y = f64::from(e.schritt(x, x).0);
            if n >= 24_000 {
                summe += y * y;
            }
        }
        (10.0 * (summe / 24_000.0 * 2.0).log10()) as f32 - 20.0 * hoehe.log10()
    }

    #[test]
    fn mitte_ist_bitgleich_auch_nach_einer_fahrt() {
        let mut e = bau(
            ClubFilter,
            1.0,
            &[("driveDb", 24.0), ("resonance", 1.0)],
            &[],
        );
        let mut r = probe::Rauschen(77);
        let mut frame = |e: &mut dyn Spureffekt| {
            let x = (r.wert(), r.wert());
            let y = e.schritt(x.0, x.1);
            y.0.to_bits() == x.0.to_bits() && y.1.to_bits() == x.1.to_bits()
        };
        assert!((0..5_000).all(|_| frame(&mut *e)));
        e.parameter("sweep", -0.6);
        assert!((0..5_000).filter(|_| !frame(&mut *e)).count() > 4_900);
        e.parameter("sweep", 0.0);
        for _ in 0..9_600 {
            frame(&mut *e);
        }
        assert!((0..5_000).all(|_| frame(&mut *e)), "zurück in der Mitte");
    }

    /// Im Takt: auf dem Schlag dort, wo die Hand den Griff liess, dazwischen um den Weg weiter — auch nach einem Sprung im
    /// Stück und bei anderem Tempo. Der Filter kommt höchstens 15 ms später an.
    #[test]
    fn schwingt_im_takt() {
        let mut e = bau(
            ClubFilter,
            1.0,
            &[("sweep", -0.7), ("waveDepth", 0.5), ("waveBeats", 1.0)],
            &[],
        );
        let mut r = probe::Rauschen(9);
        let mut lauf = |e: &mut dyn Spureffekt, frames: usize| {
            for _ in 0..frames {
                let x = 0.3 * r.wert();
                e.schritt(x, x);
            }
            e.jetzt()
        };
        // 128 BPM: ein Schlag sind 22 500 Frames.
        lauf(&mut *e, 720);
        for schlag in 0..3 {
            let halb = lauf(&mut *e, 11_250);
            assert!((halb + 0.2).abs() < 0.02, "Schlag {schlag}, halb: {halb}");
            let ganz = lauf(&mut *e, 11_250);
            assert!((ganz + 0.7).abs() < 0.02, "Schlag {schlag}: {ganz}");
        }
        e.schlaglage(16.4);
        let halb = lauf(&mut *e, 2_880);
        assert!((halb + 0.2).abs() < 0.02, "nach dem Sprung: {halb}");
        // Doppelt so schnell: ein halber Schlag in 5 625 Frames.
        e.tempo(256.0);
        let ganz = lauf(&mut *e, 5_625);
        assert!((ganz + 0.7).abs() < 0.03, "schneller: {ganz}");
        // Der Weg geht auf null: Dann steht der Griff wieder und zeigt nichts mehr.
        e.parameter("waveDepth", 0.0);
        assert!(lauf(&mut *e, 24_000).is_nan());
    }

    /// Der eigenen Lautstärke nach: laut auf, leise zu, und in der Stille kommt er zur Ruhe.
    #[test]
    fn folgt_der_lautstaerke() {
        let mut e = bau(ClubFilter, 1.0, &[("sweep", -0.8), ("follow", 0.6)], &[]);
        let ton = |n: usize| (n as f32 * std::f32::consts::TAU * 110.0 / 48_000.0).sin();
        let lauf = |e: &mut dyn Spureffekt, hoehe: f32, frames: usize| {
            for n in 0..frames {
                let x = hoehe * ton(n);
                e.schritt(x, x);
            }
            e.jetzt()
        };
        let laut = lauf(&mut *e, 0.5, 4_800);
        assert!((laut + 0.2).abs() < 0.03, "laut: {laut}");
        let leise = lauf(&mut *e, 0.001, 48_000);
        assert!((leise + 0.77).abs() < 0.03, "leise: {leise}");
        let mut n = 0;
        while !e.ruht() {
            e.schritt(0.0, 0.0);
            n += 1;
            assert!(n < 4 * RATE, "kommt nicht zur Ruhe");
        }
        assert!(e.jetzt().is_nan());
    }

    #[test]
    fn flanken_resonanz_und_pfeifen_stimmen() {
        let sauber = [("driveDb", 0.0), ("resonance", 0.0)];
        let tief = |hz: f32, wahl: &str| {
            pegel_db(
                &[sauber[0], sauber[1], ("sweep", links(1_000.0))],
                &[("slope", wahl)],
                hz,
                0.05,
            )
        };
        // Eckfrequenz −3 dB, eine Oktave darüber −24 bzw. −12 dB, darunter nichts.
        assert!((tief(1_000.0, "steep") + 3.0).abs() < 0.3);
        assert!((tief(4_000.0, "steep") - tief(2_000.0, "steep") + 24.0).abs() < 1.0);
        assert!((tief(4_000.0, "gentle") - tief(2_000.0, "gentle") + 12.0).abs() < 1.0);
        assert!(tief(100.0, "steep").abs() < 0.1);
        let hoch = |hz: f32| pegel_db(&[sauber[0], sauber[1], ("sweep", 0.6)], &[], hz, 0.05);
        assert!(hoch(100.0) < -60.0, "{}", hoch(100.0));
        assert!(hoch(8_000.0).abs() < 0.1, "{}", hoch(8_000.0));
        // Die Resonanz hebt kräftig, wird bei lautem Eingang aber gefangen.
        let r = |r: f64, hoehe: f32| {
            pegel_db(
                &[
                    ("driveDb", 0.0),
                    ("resonance", r),
                    ("sweep", links(1_000.0)),
                ],
                &[],
                1_000.0,
                hoehe,
            )
        };
        assert!(r(0.9, 0.001) > 20.0, "{}", r(0.9, 0.001));
        assert!(r(0.9, 1.0) < 3.0, "{}", r(0.9, 1.0));
        // Am Anschlag pfeift es von selbst, bei −11 dBFS auf der Grenzfrequenz.
        let mut e = bau(
            ClubFilter,
            1.0,
            &[("resonance", 1.0), ("sweep", links(1_000.0))],
            &[],
        );
        e.schritt(0.5, 0.5);
        let (mut spitze, mut wechsel, mut vor) = (0.0f32, 0, 0.0f32);
        for n in 0..60_000 {
            let y = e.schritt(0.0, 0.0).0;
            if n >= 12_000 {
                spitze = spitze.max(y.abs());
                wechsel += u32::from(vor < 0.0 && y >= 0.0);
            }
            vor = y;
        }
        assert!((0.24..0.32).contains(&spitze), "{spitze}");
        assert!((990..=1_010).contains(&wechsel), "{wechsel} Hz");
        // Und nach 1,5 Sekunden Stille ist Ruhe.
        for _ in 0..96_000 {
            e.schritt(0.0, 0.0);
        }
        assert!(e.ruht());
    }

    /// Abstand 1,2 stellt zwei Spitzen bei `f·2^(∓0,6)`; die Form führt von Tief über Band nach Hoch.
    #[test]
    fn abstand_und_form_stimmen() {
        let mitte = (700.0f64 / f64::from(FORM_MITTE_HZ)).log2() / f64::from(FORM_OKTAVEN);
        let messe = |slope: &str, abstand: f64, morph: f64, hz: f32| {
            pegel_db(
                &[
                    ("driveDb", 0.0),
                    ("resonance", 0.6),
                    ("sweep", mitte),
                    ("spreadOct", abstand),
                    ("morph", morph),
                ],
                &[("mode", "morph"), ("slope", slope)],
                hz,
                0.001,
            )
        };
        for slope in ["steep", "gentle"] {
            for form in [-1.0, 0.0, 1.0] {
                let (unten, oben) = (700.0 * 2f32.powf(-0.6), 700.0 * 2f32.powf(0.6));
                let zwischen = messe(slope, 1.2, form, 700.0);
                for spitze in [unten, oben] {
                    let hoehe = messe(slope, 1.2, form, spitze);
                    assert!(
                        hoehe > zwischen + 2.0,
                        "{slope} {form}: {spitze} Hz {hoehe}, dazwischen {zwischen}"
                    );
                }
                // Ohne Abstand steht genau eine Spitze in der Mitte.
                assert!(messe(slope, 0.0, form, 700.0) > messe(slope, 0.0, form, unten) + 8.0);
            }
            // Tief lässt den Bass stehen, Hoch die Höhen, Band beides nicht.
            assert!(messe(slope, 0.0, -1.0, 60.0).abs() < 0.5);
            assert!(messe(slope, 0.0, 1.0, 8_000.0).abs() < 0.5);
            for hz in [60.0, 8_000.0] {
                assert!(messe(slope, 0.0, 0.0, hz) < -18.0);
            }
            // Auf halbem Weg zum Band ist der Bass halb so laut, je Stufe.
            let halb = if slope == "steep" { -12.0 } else { -6.0 };
            assert!((messe(slope, 0.0, -0.5, 60.0) - halb).abs() < 1.0);
        }
    }

    #[test]
    fn regler_springen_ohne_knack() {
        let ton = |n: usize| 0.4 * (n as f32 * std::f32::consts::TAU * 110.0 / 48_000.0).sin();
        for (von, nach) in [(-0.6, 0.7), (0.7, -1.0), (-0.5, 0.0), (0.0, 0.4)] {
            let mut e = bau(ClubFilter, 1.0, &[("sweep", von), ("resonance", 0.7)], &[]);
            let (_, sprung) = groesster_schritt(&mut *e, &ton, &|e| e.parameter("sweep", nach));
            // Der Ton allein ändert sich um 0,0058 je Frame; ein Knack wäre ein Schritt um seine Höhe.
            assert!(sprung < 0.05, "{von} nach {nach}: {sprung}");
        }
        for slope in ["steep", "gentle"] {
            for mode in ["sweep", "morph"] {
                for (name, von, nach) in [
                    ("resonance", 0.9, 0.0),
                    ("driveDb", 6.0, 24.0),
                    ("spreadOct", 0.0, 4.0),
                    ("spreadOct", 2.0, 0.0),
                    ("morph", -1.0, 1.0),
                    ("waveDepth", 0.0, 1.0),
                    ("follow", 0.0, 0.5),
                ] {
                    let mut e = bau(
                        ClubFilter,
                        1.0,
                        &[("sweep", -0.4), ("resonance", 0.7), (name, von)],
                        &[("slope", slope), ("mode", mode)],
                    );
                    let (ruhig, sprung) =
                        groesster_schritt(&mut *e, &ton, &|e| e.parameter(name, nach));
                    assert!(
                        sprung < 1.2 * ruhig + 0.01,
                        "{slope} {mode} {name}: {ruhig} -> {sprung}"
                    );
                }
            }
        }
        let mut e = bau(ClubFilter, 1.0, &[("sweep", -0.4), ("resonance", 0.9)], &[]);
        let (_, sprung) = groesster_schritt(&mut *e, &ton, &|e| e.parameter("mix", 0.0));
        assert!(sprung < 0.02, "mix: {sprung}");
    }

    #[test]
    fn ruhe_und_extreme() {
        for (slope, mode, abstand) in [
            ("steep", "sweep", 0.0),
            ("gentle", "sweep", 1.2),
            ("steep", "morph", 1.2),
            ("gentle", "morph", 0.0),
        ] {
            let wahlen = [("slope", slope), ("mode", mode)];
            for (sweep, resonance) in [(-0.7, 0.6), (0.5, 1.0), (0.0, 0.5)] {
                let neu = || {
                    bau(
                        ClubFilter,
                        0.9,
                        &[
                            ("sweep", sweep),
                            ("resonance", resonance),
                            ("spreadOct", abstand),
                        ],
                        &wahlen,
                    )
                };
                ruhe_ist_bitgleich(
                    &neu,
                    &[
                        ("sweep", 0.3),
                        ("driveDb", 12.0),
                        ("spreadOct", 2.0),
                        ("morph", 0.2),
                    ],
                    400_000,
                );
            }
            haelt_extreme_aus(ClubFilter, &wahlen, 8.0);
        }
        ruhe_ist_bitgleich(
            &|| {
                bau(
                    ClubFilter,
                    0.9,
                    &[
                        ("sweep", -0.5),
                        ("resonance", 0.9),
                        ("waveDepth", 0.8),
                        ("waveBeats", 0.5),
                        ("follow", 0.3),
                    ],
                    &[],
                )
            },
            &[
                ("waveDepth", -0.4),
                ("waveBeats", 2.0),
                ("follow", -0.5),
                ("sweep", 0.4),
            ],
            400_000,
        );
    }

    #[test]
    #[ignore = "nur Messung, kein Urteil"]
    fn kosten() {
        for (name, abstand, wahlen) in [
            (
                "Clubfilter Griff 24 dB",
                0.0,
                [("slope", "steep"), ("mode", "sweep")],
            ),
            (
                "Clubfilter Griff 12 dB",
                0.0,
                [("slope", "gentle"), ("mode", "sweep")],
            ),
            (
                "Clubfilter Griff Abstand",
                1.2,
                [("slope", "steep"), ("mode", "sweep")],
            ),
            (
                "Clubfilter Form Abstand",
                1.2,
                [("slope", "steep"), ("mode", "morph")],
            ),
        ] {
            let zahlen = [("sweep", -0.5), ("spreadOct", abstand)];
            probe::miss_kosten(name, &mut *bau(ClubFilter, 1.0, &zahlen, &wahlen));
        }
    }
}
