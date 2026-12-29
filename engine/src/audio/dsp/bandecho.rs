//! Bandecho: eine Bandschleife mit einem Lesekopf, der sich bewegt. Im Projekt `tapeEcho`.
//!
//! Zeit: Dreht jemand an der Zeit, fährt der Kopf zur neuen Stelle, statt zu springen — der Ton gleitet dabei. Er
//! ist kritisch gedämpft (Annäherung 120 ms, Trägheit 30 ms) und höchstens so schnell, dass der Ton eine Oktave steigt
//! oder gut eine fällt. Die Zeit steht in Taktteilen (`timeBeats`, folgt dem Tempo) oder frei in Millisekunden.

use super::allpasspaar::{Allpasskette, HALBBAND_KURZ};
use super::bewegung::{GROSS, Zweipol, raeume, rein, sinus};
use super::leitung::{Leitung, Lesekopf};
use super::spureffekt::{Rampe, Spureffekt, mischung};
use super::{Glaetter, db_zu_linear};
use crate::projekt::spureffekte::Spurwerte;

const KONTROLLTAKT: u32 = 16;
/// So lang ist das Band.
const BAND_S: f64 = 4.0;
const KUERZESTE_S: f64 = 0.010;
/// Laufzeit von Halbband und Sättigung; der Kopf steht um so viel näher.
const LAUFZEIT: f64 = 2.0;
/// Leiern (die ersten drei) und Flattern: Frequenz und Anteil am Hub.
const SCHWANKUNG: [(f64, f32); 6] = [
    (0.55, 0.5),
    (0.89, 0.3),
    (1.43, 0.2),
    (6.1, 0.4),
    (9.7, 0.35),
    (15.3, 0.25),
];
/// Grösste Abweichung der Tonhöhe am Anschlag.
const LEIERN_MAX: f32 = 0.02;
const FLATTERN_MAX: f32 = 0.006;
/// Bei diesem Pegel (−12 dBFS) ist das Band laut wie der Eingang.
const EICHPEGEL: f32 = 0.25;
const BLENDE_S: f32 = 0.010;
/// Eimer der Kette; der Takt ist `Eimer / (2 · Zeit)`, durchgelassen wird bis zu einem Drittel davon.
const EIMER: f64 = 4_096.0;
const DUNKELSTE_HZ: f64 = 900.0;
/// Mittlerer Betrag eines Sinus beim Eichpegel: Darüber ruht der Kompander.
const RUHEPUNKT: f32 = EICHPEGEL * std::f32::consts::FRAC_2_PI;
/// So weit hebt und senkt er höchstens (12 dB).
const HUB_MAX: f32 = 4.0;
const TAU_KOMPANDER_S: f32 = 0.010;
const TAU_MS: f32 = 12.0;
const TAU_SCHWANKUNG_MS: f32 = 45.0;
/// So lange ohne Eingang hält die Schleife, danach klingt sie aus.
const LOSLASSEN_S: f32 = 40.0;
const AUSKLANG: f32 = 0.8;

/// Kompressor vor und Expander hinter der Eimerkette, im Kontrolltakt gestellt. Gemessen wird der mittlere Betrag beider
/// Seiten in der Kette, beim Kompressor also hinter seinem Gewinn: So sind die Gewinne genau Kehrwerte voneinander.
struct Kompander {
    summe: [f32; 2],
    mittel: [f32; 2],
    weich: f32,
    druck: Rampe,
    zug: Rampe,
    /// Kopf 1 und 2 hören die Kette an ihrer Stelle, also mit eigenem Mittel und eigenem Gewinn.
    neben: [Nebenzug; 2],
}

#[derive(Clone, Copy, Default)]
struct Nebenzug {
    summe: f32,
    mittel: f32,
    zug: Rampe,
}

impl Kompander {
    fn neu(rate: f32) -> Self {
        let mut s = Self {
            summe: [0.0; 2],
            mittel: [0.0; 2],
            weich: 1.0 - (-(KONTROLLTAKT as f32) / (TAU_KOMPANDER_S * rate)).exp(),
            druck: Rampe::default(),
            zug: Rampe::default(),
            neben: [Nebenzug::default(); 2],
        };
        s.leere();
        s
    }

    fn leere(&mut self) {
        self.summe = [0.0; 2];
        self.mittel = [0.0; 2];
        self.druck.nach(HUB_MAX, 1.0, true);
        self.zug.nach(1.0 / HUB_MAX, 1.0, true);
        self.neben = [Nebenzug::default(); 2];
        for n in &mut self.neben {
            n.zug.nach(1.0 / HUB_MAX, 1.0, true);
        }
    }

    fn stelle(&mut self) {
        for (mittel, summe) in self.mittel.iter_mut().zip(&mut self.summe) {
            *mittel += self.weich * (*summe / (2 * KONTROLLTAKT) as f32 - *mittel);
            if *mittel < 1.0e-9 {
                *mittel = 0.0;
            }
            *summe = 0.0;
        }
        let teile = 1.0 / KONTROLLTAKT as f32;
        let druck = (RUHEPUNKT / self.mittel[0].max(1.0e-9)).clamp(1.0, HUB_MAX);
        let zug = (self.mittel[1] / RUHEPUNKT).clamp(1.0 / HUB_MAX, 1.0);
        self.druck.nach(druck, teile, false);
        self.zug.nach(zug, teile, false);
        for n in &mut self.neben {
            n.mittel += self.weich * (n.summe / (2 * KONTROLLTAKT) as f32 - n.mittel);
            if n.mittel < 1.0e-9 {
                n.mittel = 0.0;
            }
            n.summe = 0.0;
            let zug = (n.mittel / RUHEPUNKT).clamp(1.0 / HUB_MAX, 1.0);
            n.zug.nach(zug, teile, false);
        }
    }

    #[inline(always)]
    fn vorn(&mut self, x: [f32; 2]) -> [f32; 2] {
        self.druck.wert += self.druck.schritt;
        let x = x.map(|v| v * self.druck.wert);
        self.summe[0] += x[0].abs() + x[1].abs();
        x
    }

    #[inline(always)]
    fn hinten(&mut self, y: [f32; 2]) -> [f32; 2] {
        self.summe[1] += y[0].abs() + y[1].abs();
        self.zug.wert += self.zug.schritt;
        y.map(|v| v * self.zug.wert)
    }
}

impl Nebenzug {
    #[inline(always)]
    fn hinten(&mut self, y: [f32; 2]) -> [f32; 2] {
        self.summe += y[0].abs() + y[1].abs();
        self.zug.wert += self.zug.schritt;
        y.map(|v| v * self.zug.wert)
    }
}

pub(crate) struct Bandecho {
    rate: f32,
    bpm: f64,
    band: Leitung,
    /// Nur bei der Eimerkette.
    eimer: Option<Kompander>,

    // Zeit
    schlaege: f32,
    ms: f32,
    kopf: Lesekopf,
    /// Der Abstand samt Schwankung, geradlinig von Takt zu Takt.
    ort: f64,
    ort_schritt: f64,
    ort_ziel: f64,
    /// Derselbe Weg ohne Schwankung: Hier liest, wer unter „Halten“ aufs Band schreibt.
    weg: f64,
    weg_schritt: f64,
    weg_ziel: f64,

    // Schwankung
    phase: [u32; 6],
    phasenschritt: [u32; 6],
    /// Hub in Frames je Einheit Tonhöhe.
    hub: [f32; 6],
    schwankung: f32,
    /// Was nach einem Neuanfang der Schwingungen noch auszugleichen ist.
    versatz: f32,
    leiern: Glaetter,
    flattern: Glaetter,

    // Schleife
    rueck_soll: f32,
    rueck: Glaetter,
    seiten: Glaetter,
    /// Die Grenzen in Oktaven (`log2` Hz) und für welche Werte die Filter stehen.
    grenzen: [Glaetter; 2],
    gestellt: [f32; 2],
    hochpass: Zweipol,
    tiefpass: Zweipol,
    filter_z: [[[f32; 2]; 2]; 2],
    drive: Glaetter,
    /// `G²` der Kennlinie und der Ausgleich hinter dem Band.
    knick: Rampe,
    pegel: Rampe,
    auf: Allpasskette<2>,
    ab: Allpasskette<2>,
    davor: [[f32; 2]; 2],

    // Halten
    halten: bool,
    halteanteil: f32,
    blendschritt: f32,
    periode: usize,
    /// Ob die Seiten je Umlauf tauschen, beim Eintritt entschieden: Dem Regler zu folgen, knackte.
    tauscht: bool,
    /// Wie weit der fahrende Kopf schreibt statt der festen Umlaufzeit.
    nachzug: f32,

    // Kopf 1 und 2
    koepfe: [Glaetter; 2],
    kopfbreite: Glaetter,
    /// Je Kopf: die eigene Seite aus sich, die eigene aus der anderen, die andere aus sich.
    kopfwege: [[Rampe; 3]; 2],
    hauptkopf: Rampe,
    /// Ob einer offen ist, und ob in diesem Kontrolltakt noch einer klingt.
    koepfe_offen: bool,
    mehrkoepfig: bool,

    trocken: Glaetter,
    nass: Glaetter,

    takt: u32,
    /// Frames in Folge, in denen nichts hereinkam.
    stumm: usize,
    loslassen: usize,
    leer: bool,
}

impl Bandecho {
    pub(crate) fn neu(rate: u32, bpm: f64, w: &Spurwerte) -> Self {
        let fs = (rate as f32).max(8_000.0);
        let takt = fs / KONTROLLTAKT as f32;
        let je_takt =
            |hz: f64| (hz * f64::from(KONTROLLTAKT) / f64::from(fs) * 4_294_967_296.0) as u32;
        let [trocken, nass] = mischung(w.mix());
        let grenzen = [w.zahl("lowCutHz").log2(), w.zahl("highCutHz").log2()];
        let mut s = Self {
            rate: fs,
            bpm: bpm.clamp(20.0, 300.0),
            // Etwas mehr als das Band: Das Leiern reicht darüber hinaus.
            band: Leitung::neu((f64::from(fs) * (BAND_S + 0.02)) as usize),
            eimer: (w.wahl("medium") == 1).then(|| Kompander::neu(fs)),
            schlaege: w.zahl("timeBeats"),
            ms: w.zahl("timeMs"),
            kopf: Lesekopf::neu(fs, KONTROLLTAKT),
            ort: 0.0,
            ort_schritt: 0.0,
            ort_ziel: 0.0,
            weg: 0.0,
            weg_schritt: 0.0,
            weg_ziel: 0.0,
            phase: [0; 6],
            phasenschritt: SCHWANKUNG.map(|(hz, _)| je_takt(hz)),
            hub: SCHWANKUNG.map(|(hz, anteil)| anteil * fs / (std::f32::consts::TAU * hz as f32)),
            schwankung: 0.0,
            versatz: 0.0,
            leiern: Glaetter::neu(takt, TAU_SCHWANKUNG_MS, w.zahl("wow")),
            flattern: Glaetter::neu(takt, TAU_SCHWANKUNG_MS, w.zahl("flutter")),
            rueck_soll: w.zahl("feedback"),
            rueck: Glaetter::neu(fs, TAU_MS, w.zahl("feedback")),
            seiten: Glaetter::neu(fs, TAU_MS, w.zahl("pingPong")),
            grenzen: grenzen.map(|v| Glaetter::neu(takt, TAU_MS, v)),
            gestellt: grenzen,
            hochpass: Zweipol::neu(fs, grenzen[0].exp2()),
            tiefpass: Zweipol::neu(fs, grenzen[1].exp2()),
            filter_z: [[[0.0; 2]; 2]; 2],
            drive: Glaetter::neu(takt, TAU_MS, w.zahl("driveDb")),
            knick: Rampe::default(),
            pegel: Rampe::default(),
            auf: Allpasskette::neu(),
            ab: Allpasskette::neu(),
            davor: [[0.0; 2], [1.0; 2]],
            halten: w.zahl("hold") >= 0.5,
            halteanteil: 0.0,
            blendschritt: 1.0 / (BLENDE_S * fs),
            periode: 0,
            tauscht: false,
            nachzug: 0.0,
            koepfe: ["headOne", "headTwo"].map(|n| Glaetter::neu(takt, TAU_MS, w.zahl(n))),
            kopfbreite: Glaetter::neu(takt, TAU_MS, w.zahl("headWidth")),
            kopfwege: [[Rampe::default(); 3]; 2],
            hauptkopf: Rampe::default(),
            koepfe_offen: false,
            mehrkoepfig: false,
            trocken: Glaetter::neu(fs, TAU_MS, trocken),
            nass: Glaetter::neu(fs, TAU_MS, nass),
            takt: 0,
            stumm: 0,
            loslassen: (LOSLASSEN_S * fs) as usize,
            leer: true,
        };
        s.stelle_zeit();
        s.stelle_drive(true);
        s.stelle_koepfe(true);
        s
    }

    /// Die Wege von Kopf 1 und 2. Zu ist zu: Dann klingt nur der letzte, Bit für Bit wie ohne sie.
    fn stelle_koepfe(&mut self, sofort: bool) {
        let [eins, zwei] = [self.koepfe[0].wert(), self.koepfe[1].wert()];
        let offen = eins != 0.0 || zwei != 0.0;
        self.mehrkoepfig = offen || (self.koepfe_offen && !sofort);
        self.koepfe_offen = offen;
        if !self.mehrkoepfig && !sofort {
            return;
        }
        let teile = 1.0 / KONTROLLTAKT as f32;
        let laut = 1.0 / (1.0 + eins * eins + zwei * zwei).sqrt();
        let breit = self.kopfbreite.wert();
        let mitte = std::f32::consts::FRAC_1_SQRT_2 * breit;
        self.hauptkopf.nach(laut, teile, sofort);
        for (wege, h) in self.kopfwege.iter_mut().zip([eins, zwei]) {
            for (weg, anteil) in wege
                .iter_mut()
                .zip([1.0 - breit + mitte, mitte, 1.0 - breit])
            {
                weg.nach(laut * h * anteil, teile, sofort);
            }
        }
    }

    /// Wohin der Kopf soll; in Ruhe steht er sofort dort.
    fn stelle_zeit(&mut self) {
        let sekunden = if self.schlaege > 0.0 {
            f64::from(self.schlaege) * 60.0 / self.bpm
        } else {
            f64::from(self.ms) / 1_000.0
        };
        let ziel = sekunden.clamp(KUERZESTE_S, BAND_S) * f64::from(self.rate);
        self.kopf.stelle(ziel, self.leer);
        if self.leer {
            self.ort_ziel = ziel + f64::from(self.schwankung);
            self.weg_ziel = ziel;
        }
    }

    fn stelle_drive(&mut self, sofort: bool) {
        let g = db_zu_linear(self.drive.wert());
        let teile = 1.0 / KONTROLLTAKT as f32;
        let mut pegel = (1.0 + (EICHPEGEL * g).powi(2)).sqrt();
        if self.eimer.is_some() {
            // Was die Sättigung nimmt, nimmt der Expander noch einmal; im Mittel über laut und leise gleicht dies es aus.
            pegel *= pegel.sqrt();
        }
        self.knick.nach(g * g, teile, sofort);
        self.pegel.nach(pegel, teile, sofort);
    }

    /// Wahr, wenn nichts mehr klingt.
    #[allow(
        clippy::needless_range_loop,
        reason = "sechs Schwingungen über gleich lange Felder"
    )]
    fn kontrolle(&mut self) -> bool {
        let abstand = self.kopf.naechstes();

        // Leiern und Flattern. Nie mehr als zwei Fünftel des Abstands: Der Kopf überholt das Band nicht.
        let leiern = self.leiern.naechstes();
        let flattern = self.flattern.naechstes();
        let tiefe = [
            LEIERN_MAX * leiern * leiern,
            FLATTERN_MAX * flattern * flattern,
        ];
        let (mut summe, mut weite) = (0.0, 0.0);
        for i in 0..6 {
            self.phase[i] = self.phase[i].wrapping_add(self.phasenschritt[i]);
            let a = tiefe[i / 3] * self.hub[i];
            summe += a * sinus(self.phase[i]);
            weite += a;
        }
        let platz = 0.4 * abstand as f32;
        if weite > platz {
            summe *= platz / weite;
            weite = platz;
        }
        self.schwankung = summe;
        self.versatz *= 0.998;
        if self.versatz.abs() < 1.0e-3 {
            self.versatz = 0.0;
        }
        self.ort = self.ort_ziel;
        self.ort_ziel = abstand + f64::from(summe + self.versatz);
        self.ort_schritt = (self.ort_ziel - self.ort) / f64::from(KONTROLLTAKT);
        self.weg = self.weg_ziel;
        self.weg_ziel = abstand;
        self.weg_schritt = (self.weg_ziel - self.weg) / f64::from(KONTROLLTAKT);

        // Filter, Kompander und Kennlinie.
        let decke = if let Some(kompander) = &mut self.eimer {
            kompander.stelle();
            let takt = EIMER * f64::from(self.rate) / (2.0 * abstand.max(1.0));
            (takt / 3.0).max(DUNKELSTE_HZ).log2() as f32
        } else {
            f32::INFINITY
        };
        for (i, g) in self.grenzen.iter_mut().enumerate() {
            let mut v = g.naechstes();
            if i == 1 {
                v = v.min(decke);
            }
            if v != self.gestellt[i] {
                self.gestellt[i] = v;
                let filter = Zweipol::neu(self.rate, v.exp2());
                if i == 0 {
                    self.hochpass = filter;
                } else {
                    self.tiefpass = filter;
                }
            }
        }
        self.drive.naechstes();
        self.stelle_drive(false);
        for g in self.koepfe.iter_mut().chain([&mut self.kopfbreite]) {
            g.naechstes();
        }
        self.stelle_koepfe(false);
        self.rueck.setze_ziel(if self.stumm > self.loslassen {
            self.rueck_soll.min(AUSKLANG)
        } else {
            self.rueck_soll
        });

        let mut leer = true;
        for z in &mut self.filter_z {
            leer &= raeume(z);
        }
        leer &= self.auf.raeume() & self.ab.raeume();
        let reichweite =
            (abstand + f64::from(weite + self.versatz.abs())) as usize + 2 * KONTROLLTAKT as usize;
        leer && self.band.still() > reichweite
            && self.kopf.steht()
            && self.versatz == 0.0
            && (self.halteanteil == 0.0 || self.halteanteil == 1.0)
            && self.nachzug == 0.0
            && [
                &self.leiern,
                &self.flattern,
                &self.rueck,
                &self.seiten,
                &self.grenzen[0],
                &self.grenzen[1],
                &self.drive,
                &self.trocken,
                &self.nass,
                &self.koepfe[0],
                &self.koepfe[1],
                &self.kopfbreite,
            ]
            .iter()
            .all(|g| g.fest().is_some())
    }

    /// Alle drei Köpfe zusammen; `y` ist, was der letzte liest.
    #[inline]
    fn mische_koepfe(&mut self, y: [f32; 2]) -> [f32; 2] {
        self.hauptkopf.wert += self.hauptkopf.schritt;
        let mut aus = y.map(|v| v * self.hauptkopf.wert);
        for (i, wege) in self.kopfwege.iter_mut().enumerate() {
            for weg in wege.iter_mut() {
                weg.wert += weg.schritt;
            }
            let ort = self.ort * (i + 1) as f64 / 3.0;
            let mut k = self.band.lies(ort - 1.0 - LAUFZEIT);
            if let Some(zug) = self.eimer.as_mut().and_then(|e| e.neben.get_mut(i)) {
                k = zug.hinten(k);
            }
            let [eigen, fremd, drueben] = *wege;
            let [hier, dort] = if i == 0 { [k[0], k[1]] } else { [k[1], k[0]] };
            let (hier, dort) = (eigen.wert * hier + fremd.wert * dort, drueben.wert * dort);
            let [l, r] = if i == 0 { [hier, dort] } else { [dort, hier] };
            aus[0] += l;
            aus[1] += r;
        }
        aus
    }

    /// Hochpass, Tiefpass, Sättigung: was aufs Band kommt.
    #[inline(always)]
    #[allow(
        clippy::needless_range_loop,
        reason = "beide Seiten über gleich lange Felder"
    )]
    fn bespiele(&mut self, x: [f32; 2]) -> [f32; 2] {
        let (band, tief) = self.hochpass.schritt(&mut self.filter_z[0], x);
        let hoch = [0, 1].map(|c| x[c] - std::f32::consts::SQRT_2 * band[c] - tief[c]);
        let (_, x) = self.tiefpass.schritt(&mut self.filter_z[1], hoch);
        let mut teile = self.auf.hinauf(&HALBBAND_KURZ, x);
        let knick = self.knick.wert;
        for u in &mut teile {
            for c in 0..2 {
                let v = u[c];
                let w = (1.0 + knick * v * v).sqrt();
                u[c] = (v + self.davor[0][c]) / (w + self.davor[1][c]);
                self.davor[0][c] = v;
                self.davor[1][c] = w;
            }
        }
        self.ab.hinunter(&HALBBAND_KURZ, teile)
    }

    /// Führt das Halten nach und nennt seinen Anteil.
    #[inline]
    fn haltegrad(&mut self) -> f32 {
        let will = self.halten && self.stumm <= self.loslassen;
        if will && self.periode == 0 {
            // Erst wenn eine ganze Umlaufzeit auf dem Band steht und darin etwas klingt.
            let p = self.kopf.abstand().round() as usize;
            if self.band.gueltig() > p && self.band.still() < p {
                self.periode = p;
                self.tauscht = self.seiten.wert() >= 0.5;
                self.nachzug = if self.kopf.steht() { 0.0 } else { 1.0 };
            }
        }
        if will && self.periode > 0 {
            self.halteanteil = (self.halteanteil + self.blendschritt).min(1.0);
        } else if self.halteanteil > 0.0 {
            self.halteanteil = (self.halteanteil - self.blendschritt).max(0.0);
        } else {
            self.periode = 0;
            self.nachzug = 0.0;
        }
        self.halteanteil
    }

    /// Was unter „Halten“ aufs Band kommt: genau der Frame vor einer Umlaufzeit, mit Ping-Pong von der anderen Seite.
    /// Fährt der Kopf, ist es, was er gerade liest. Auf dem Band läuft er dabei nie rückwärts (höchstens 0,6 Frames je
    /// Frame weg): Was zwischen ihm und der Schreibstelle steht, geht genau einmal hindurch.
    #[inline]
    fn gehalten(&mut self) -> [f32; 2] {
        if !self.kopf.steht() {
            self.nachzug = (self.nachzug + self.blendschritt).min(1.0);
        } else if self.nachzug > 0.0 {
            self.periode = self.kopf.abstand().round() as usize;
            self.nachzug = (self.nachzug - self.blendschritt).max(0.0);
        }
        let mut alt = self.band.vor(self.periode);
        if self.nachzug > 0.0 {
            // `lies` zählt ab dem zuletzt geschriebenen Frame, `vor` ab dem nächsten.
            let faehrt = self.band.lies(self.weg - 1.0).map(rein);
            for (alt, faehrt) in alt.iter_mut().zip(faehrt) {
                *alt += self.nachzug * (faehrt - *alt);
            }
        }
        if self.tauscht {
            alt.swap(0, 1);
        }
        alt
    }
}

impl Spureffekt for Bandecho {
    fn parameter(&mut self, name: &str, wert: f64) {
        if !wert.is_finite() {
            return;
        }
        let wert = wert as f32;
        let leer = self.leer;
        let setze = |g: &mut Glaetter, wert: f32| {
            if leer {
                g.setze_sofort(wert);
            } else {
                g.setze_ziel(wert);
            }
        };
        match name {
            "mix" => {
                let [trocken, nass] = mischung(wert);
                setze(&mut self.trocken, trocken);
                setze(&mut self.nass, nass);
            }
            "timeBeats" => {
                self.schlaege = wert.clamp(0.0, 4.0);
                self.stelle_zeit();
            }
            "timeMs" => {
                self.ms = wert.clamp(10.0, 2_000.0);
                self.stelle_zeit();
            }
            "feedback" => {
                self.rueck_soll = wert.clamp(0.0, 1.2);
                setze(&mut self.rueck, self.rueck_soll);
            }
            "wow" => setze(&mut self.leiern, wert.clamp(0.0, 1.0)),
            "flutter" => setze(&mut self.flattern, wert.clamp(0.0, 1.0)),
            "driveDb" => {
                setze(&mut self.drive, wert.clamp(0.0, 24.0));
                if leer {
                    self.stelle_drive(true);
                }
            }
            "lowCutHz" => setze(&mut self.grenzen[0], wert.clamp(20.0, 1_000.0).log2()),
            "highCutHz" => setze(&mut self.grenzen[1], wert.clamp(800.0, 16_000.0).log2()),
            "pingPong" => setze(&mut self.seiten, wert.clamp(0.0, 1.0)),
            "hold" => self.halten = wert >= 0.5,
            "headOne" | "headTwo" | "headWidth" => {
                let g = match name {
                    "headOne" => &mut self.koepfe[0],
                    "headTwo" => &mut self.koepfe[1],
                    _ => &mut self.kopfbreite,
                };
                setze(g, wert.clamp(0.0, 1.0));
                if leer {
                    self.stelle_koepfe(true);
                }
            }
            _ => {}
        }
    }

    #[inline]
    fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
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
            self.stumm = 0;
        }
        if self.takt == 0 {
            if self.kontrolle() && stille {
                // Das Band ist leer; gelöscht wird es, ohne es anzufassen.
                self.leer = true;
                self.band.leere();
                self.halteanteil = 0.0;
                self.periode = 0;
                self.nachzug = 0.0;
                self.davor = [[0.0; 2], [1.0; 2]];
                if let Some(kompander) = &mut self.eimer {
                    kompander.leere();
                }
                return (0.0, 0.0);
            }
            self.takt = KONTROLLTAKT;
        }
        self.takt -= 1;
        self.stumm = if stille {
            self.stumm.saturating_add(1)
        } else {
            0
        };

        self.ort += self.ort_schritt;
        self.weg += self.weg_schritt;
        self.knick.wert += self.knick.schritt;
        self.pegel.wert += self.pegel.schritt;
        let mut y = self.band.lies(self.ort - 1.0 - LAUFZEIT);
        if let Some(kompander) = &mut self.eimer {
            y = kompander.hinten(y);
        }
        let rueck = self.rueck.naechstes();
        let s = self.seiten.naechstes();
        let g = 1.0 - s;
        let mitte = std::f32::consts::FRAC_1_SQRT_2 * s * (x[0] + x[1]);
        let mut ein = [
            g * x[0] + mitte + rueck * (g * y[0] + s * y[1]),
            g * x[1] + rueck * (s * y[0] + g * y[1]),
        ];
        if let Some(kompander) = &mut self.eimer {
            ein = kompander.vorn(ein);
        }
        let neu = self.bespiele(ein);
        let halten = self.haltegrad();
        let mut w = [rein(neu[0]), rein(neu[1])];
        if halten > 0.0 {
            for (w, alt) in w.iter_mut().zip(self.gehalten()) {
                *w = if halten >= 1.0 {
                    alt
                } else {
                    *w + halten * (alt - *w)
                };
            }
        }
        // Vor dem Schreiben: Alle Köpfe lesen dasselbe Band.
        if self.mehrkoepfig {
            y = self.mische_koepfe(y);
        }
        self.band.schreibe(w);
        let trocken = self.trocken.naechstes();
        let nass = self.nass.naechstes() * self.pegel.wert;
        (trocken * x[0] + nass * y[0], trocken * x[1] + nass * y[1])
    }

    fn steht(&self) -> bool {
        self.halten
    }

    fn ruht(&self) -> bool {
        self.leer
    }

    fn tempo(&mut self, bpm: f64) {
        if bpm.is_finite() && bpm > 0.0 {
            self.bpm = bpm.clamp(20.0, 300.0);
            self.stelle_zeit();
        }
    }

    fn lauf_beginnt(&mut self) {
        self.phase = [0; 6];
        self.versatz = if self.leer {
            0.0
        } else {
            self.versatz + self.schwankung
        };
        self.schwankung = 0.0;
        if self.leer {
            self.ort_ziel = self.kopf.abstand();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::spureffekt::probe::{
        RATE, bau, groesster_schritt, haelt_extreme_aus, miss_kosten, ruhe_ist_bitgleich,
    };
    use super::*;
    use crate::projekt::EffectKind::TapeEcho;

    /// Ohne Schwankung und Drive, ganz nass, frei in Millisekunden.
    const NACKT: [(&str, f64); 7] = [
        ("wow", 0.0),
        ("flutter", 0.0),
        ("driveDb", 0.0),
        ("lowCutHz", 20.0),
        ("highCutHz", 16_000.0),
        ("timeBeats", 0.0),
        ("feedback", 0.0),
    ];

    fn mit(zahlen: &[(&'static str, f64)]) -> Vec<(&'static str, f64)> {
        let mut alle: Vec<_> = NACKT
            .into_iter()
            .filter(|(n, _)| zahlen.iter().all(|(z, _)| z != n))
            .collect();
        alle.extend_from_slice(zahlen);
        alle
    }

    /// Ein kurzer Ton: seine Wiederholungen je Seite (Frame des Scheitels, Höhe) um `k · zeit`.
    fn wiederholungen(
        e: &mut dyn Spureffekt,
        zeit: usize,
        wie_viele: usize,
    ) -> Vec<[(usize, f32); 2]> {
        let mut aus = vec![[(0usize, 0.0f32); 2]; wie_viele];
        for n in 0..zeit * (wie_viele + 1) - zeit / 2 {
            let x = if n < 48 {
                0.1 * (n as f32 * std::f32::consts::TAU / 48.0).sin()
            } else {
                0.0
            };
            let y = e.schritt(x, x);
            let k = (n + zeit / 2) / zeit;
            if k >= 1 {
                for (platz, y) in aus[k - 1].iter_mut().zip([y.0, y.1]) {
                    if y > platz.1 {
                        *platz = (n, y);
                    }
                }
            }
        }
        aus
    }

    #[test]
    fn zeit_im_takt_punktiert_triolisch_und_frei_auf_den_frame() {
        // 128 BPM: ein Schlag sind 22 500 Frames; der Scheitel des Tons liegt 12 Frames nach seinem Anfang.
        for (schlaege, ms, soll) in [
            (0.75, 100.0, 16_875usize),
            (1.0 / 3.0, 100.0, 7_500),
            (0.0, 250.0, 12_000),
        ] {
            let zahlen = mit(&[("timeBeats", schlaege), ("timeMs", ms), ("feedback", 0.8)]);
            let mut e = bau(TapeEcho, 1.0, &zahlen, &[]);
            for (k, [links, _]) in wiederholungen(&mut *e, soll, 4).into_iter().enumerate() {
                let ort = links.0 as i64 - ((k + 1) * soll) as i64 - 12;
                assert!(
                    ort.abs() <= 4,
                    "{schlaege} Schläge, Wiederholung {}: {ort}",
                    k + 1
                );
                let hoehe = links.1 / 0.1;
                let erwartet = 0.8f32.powi(k as i32);
                assert!(
                    (hoehe / erwartet - 1.0).abs() < 0.1,
                    "{hoehe} statt {erwartet}"
                );
            }
        }
    }

    #[test]
    fn ping_pong_wechselt_die_seite() {
        let zahlen = mit(&[("timeMs", 100.0), ("feedback", 0.7), ("pingPong", 1.0)]);
        let mut e = bau(TapeEcho, 1.0, &zahlen, &[]);
        for (k, seiten) in wiederholungen(&mut *e, 4_800, 4).into_iter().enumerate() {
            let (an, aus) = (seiten[k % 2].1, seiten[1 - k % 2].1);
            assert!(
                an > 0.02 && aus < 0.001,
                "Wiederholung {}: {an} {aus}",
                k + 1
            );
        }
    }

    /// Drei Köpfe: je einer bei einem Drittel links, bei zwei Dritteln rechts und bei der vollen Zeit in der Mitte, alle
    /// gleich laut; zurück aufs Band geht nur der letzte. Zu sind sie nicht da, gleich wie breit sie stünden.
    #[test]
    fn drei_koepfe_teilen_die_zeit() {
        for medium in ["tape", "bucket"] {
            let zahlen = mit(&[
                ("timeMs", 300.0),
                ("feedback", 0.5),
                ("headOne", 1.0),
                ("headTwo", 1.0),
                ("headWidth", 1.0),
            ]);
            let mut e = bau(TapeEcho, 1.0, &zahlen, &[("medium", medium)]);
            // Alle 100 ms ein Kopf: 1 links, 2 rechts, 3 beide; der zweite Umlauf ist halb so laut.
            let koepfe = wiederholungen(&mut *e, 4_800, 6);
            for (k, [l, r]) in koepfe.iter().enumerate() {
                let (links, rechts) = (l.1, r.1);
                let stimmt = match k % 3 {
                    0 => links > 0.01 && rechts < 0.001,
                    1 => rechts > 0.01 && links < 0.001,
                    _ => links > 0.01 && (links - rechts).abs() < 0.001,
                };
                assert!(stimmt, "{medium}, Kopf {}: {links} {rechts}", k + 1);
                // Die Eimerkette ist bei dieser Zeit dunkler und kommt ein paar Frames später.
                let ort = if links > rechts { l.0 } else { r.0 };
                let ort = ort as i64 - ((k + 1) * 4_800) as i64 - 12;
                assert!((-4..=16).contains(&ort), "{medium}, Kopf {}: {ort}", k + 1);
            }
            if medium == "tape" {
                // Als Mitte auf eine Seite gelegt ist ein Kopf um √2 höher als der letzte auf beiden.
                assert!((koepfe[0][0].1 / koepfe[2][0].1 - std::f32::consts::SQRT_2).abs() < 0.15);
            }
        }
        let mut r = super::super::spureffekt::probe::Rauschen(5);
        let [mut ohne, mut breit] =
            [0.0, 1.0].map(|b| bau(TapeEcho, 0.5, &[("headWidth", b)], &[]));
        for _ in 0..60_000 {
            let x = 0.3 * r.wert();
            let (a, b) = (ohne.schritt(x, -x), breit.schritt(x, -x));
            assert_eq!([a.0, a.1].map(f32::to_bits), [b.0, b.1].map(f32::to_bits));
        }
    }

    /// Gehalten wechselt jeder Umlauf weiter die Seite, und keiner wird leiser.
    #[test]
    fn ping_pong_wechselt_auch_gehalten_die_seite() {
        let zahlen = mit(&[("timeMs", 100.0), ("feedback", 0.7), ("pingPong", 1.0)]);
        let mut e = bau(TapeEcho, 1.0, &zahlen, &[]);
        let mut spitzen = [[0.0f32; 2]; 25];
        for n in 0..24 * 4_800usize {
            if n == 7_200 {
                e.parameter("hold", 1.0);
            }
            let x = if n < 48 {
                0.1 * (n as f32 * std::f32::consts::TAU / 48.0).sin()
            } else {
                0.0
            };
            let y = e.schritt(x, x);
            for (s, y) in spitzen[(n + 2_400) / 4_800].iter_mut().zip([y.0, y.1]) {
                *s = s.max(y.abs());
            }
        }
        for (k, seiten) in spitzen.iter().enumerate().take(24).skip(1) {
            let (an, aus) = (seiten[(k - 1) % 2], seiten[k % 2]);
            assert!(an > 0.05 && aus < 0.001, "Umlauf {k}: {an} {aus}");
        }
        assert_eq!(spitzen[3][0].to_bits(), spitzen[23][0].to_bits());
    }

    /// Gehalten und an der Zeit gedreht: Ein Schlag je Umlauf bleibt ein Schlag je Umlauf, nun im neuen Abstand. Ebenso,
    /// wenn das Stück schneller wird.
    #[test]
    fn neue_zeit_gilt_auch_gehalten() {
        for (schlaege, bpm, soll) in [
            (0.5, 128.0, 11_250usize),
            (2.0, 128.0, 45_000),
            (1.0, 150.0, 19_200),
        ] {
            let zahlen = mit(&[("timeBeats", 1.0), ("feedback", 0.8)]);
            let mut e = bau(TapeEcho, 1.0, &zahlen, &[]);
            let mut y = Vec::new();
            for n in 0..450_000usize {
                match n {
                    40_000 => e.parameter("hold", 1.0),
                    100_000 => {
                        e.parameter("timeBeats", schlaege);
                        e.tempo(bpm);
                    }
                    _ => {}
                }
                let x = if n < 480 {
                    0.3 * (n as f32 * 0.05).sin()
                } else {
                    0.0
                };
                y.push(e.schritt(x, x).0);
            }
            let ende = &y[y.len() - 3 * soll..];
            for n in soll..3 * soll {
                assert_eq!(ende[n].to_bits(), ende[n - soll].to_bits(), "Frame {n}");
            }
            let laut: Vec<usize> = (0..2 * soll).filter(|n| ende[*n].abs() > 0.05).collect();
            let pausen = laut.windows(2).filter(|w| w[1] - w[0] > 3_000).count();
            assert!(
                (1..=2).contains(&pausen),
                "{schlaege} Schläge, {bpm} BPM: {pausen} Pausen, {} laute Frames",
                laut.len()
            );
        }
    }

    /// Die Zeit halbieren hebt den Ton, verdoppeln senkt ihn, und angekommen stimmt er wieder; kein Knack.
    #[test]
    fn der_ton_gleitet_beim_drehen() {
        let mut e = bau(TapeEcho, 1.0, &mit(&[("timeMs", 500.0)]), &[]);
        let mut vor = 0.0f32;
        let mut wechsel = Vec::new();
        let mut schritt = 0.0f32;
        for n in 0..240_000usize {
            match n {
                72_000 => e.parameter("timeMs", 250.0),
                144_000 => e.parameter("timeMs", 750.0),
                _ => {}
            }
            let phase = (n as f64 * 440.0 / 48_000.0).fract();
            let x = 0.3 * (std::f64::consts::TAU * phase).sin() as f32;
            let y = e.schritt(x, x).0;
            if vor < 0.0 && y >= 0.0 {
                wechsel.push(n as f64 - f64::from(y / (y - vor)));
            }
            if n > 48_000 {
                schritt = schritt.max((y - vor).abs());
            }
            vor = y;
        }
        let ton = |von: f64, bis: f64| {
            let w: Vec<f64> = wechsel
                .iter()
                .copied()
                .filter(|w| (von * 48_000.0..bis * 48_000.0).contains(w))
                .collect();
            (w.len() - 1) as f64 * 48_000.0 / (w[w.len() - 1] - w[0])
        };
        assert!((ton(1.2, 1.45) - 440.0).abs() < 0.5);
        assert!(ton(1.55, 1.65) > 800.0, "steigt: {}", ton(1.55, 1.65));
        assert!((ton(2.6, 2.95) - 440.0).abs() < 0.5, "{}", ton(2.6, 2.95));
        assert!(ton(3.2, 3.5) < 200.0, "fällt: {}", ton(3.2, 3.5));
        assert!((ton(4.7, 4.98) - 440.0).abs() < 0.5, "{}", ton(4.7, 4.98));
        // Bei doppelter Tonhöhe ändert sich der Sinus um höchstens 0,0346 je Frame.
        assert!(schritt < 0.04, "{schritt}");
    }

    /// Die Eimerkette: je länger die Zeit, desto dunkler; leise und mittlere Töne kommen so laut zurück wie vom Band, ein
    /// Anschlag weicher.
    #[test]
    fn eimer_werden_mit_der_zeit_dunkler_und_halten_den_pegel() {
        let lauf = |medium: &str, ms: f64, hz: f32, hoehe: f32| {
            let mut e = bau(
                TapeEcho,
                1.0,
                &mit(&[("timeMs", ms)]),
                &[("medium", medium)],
            );
            (0..72_000usize)
                .map(|n| {
                    let x = hoehe * (n as f32 * std::f32::consts::TAU * hz / 48_000.0).sin();
                    e.schritt(x, x).0
                })
                .collect::<Vec<f32>>()
        };
        let pegel = |y: &[f32], hoehe: f32| {
            let summe: f64 = y[48_000..].iter().map(|y| f64::from(*y).powi(2)).sum();
            10.0 * (summe / 12_000.0 / f64::from(hoehe * hoehe)).log10()
        };
        for (medium, unterschied) in [("tape", -0.1), ("bucket", -12.0)] {
            let [kurz, lang] = [50.0, 500.0].map(|ms| pegel(&lauf(medium, ms, 3_000.0, 0.1), 0.1));
            assert!(kurz.abs() < 1.0, "{medium}: {kurz} dB");
            let tiefer = lang - kurz;
            if medium == "tape" {
                assert!(tiefer.abs() < -unterschied, "{medium}: {tiefer} dB");
            } else {
                assert!(tiefer < unterschied, "{medium}: {tiefer} dB");
            }
        }
        for hoehe in [0.0158, 0.063, 0.25] {
            let [band, eimer] =
                ["tape", "bucket"].map(|m| pegel(&lauf(m, 100.0, 440.0, hoehe), hoehe));
            assert!((band - eimer).abs() < 0.7, "{hoehe}: {band} und {eimer} dB");
        }
        let [band, eimer] = ["tape", "bucket"].map(|m| {
            lauf(m, 100.0, 1_000.0, 0.25)[4_800..4_896]
                .iter()
                .fold(0.0f32, |s, y| s.max(y.abs()))
        });
        assert!(eimer < 0.85 * band, "Anschlag: {eimer} gegen {band}");
    }

    /// Rückkopplung 1,2 schwingt an, bleibt aber gefangen; ohne Eingang lässt sie nach 40 Sekunden los.
    #[test]
    fn selbstschwingung_ist_gefangen_und_laesst_los() {
        for medium in ["tape", "bucket"] {
            schwingt_gefangen(medium);
        }
    }

    fn schwingt_gefangen(medium: &str) {
        let mut e = bau(
            TapeEcho,
            1.0,
            &[("feedback", 1.2), ("timeBeats", 0.5), ("driveDb", 0.0)],
            &[("medium", medium)],
        );
        let mut je_zehn = [0.0f32; 5];
        for n in 0..50 * RATE as usize {
            let x = if n < 480 {
                0.2 * (n as f32 * 0.05).sin()
            } else {
                0.0
            };
            let y = e.schritt(x, x).0;
            je_zehn[n / (10 * RATE as usize)] = je_zehn[n / (10 * RATE as usize)].max(y.abs());
        }
        assert!(je_zehn[2] > 0.2, "schwingt: {je_zehn:?}");
        assert!(je_zehn.iter().all(|s| *s < 1.2), "{je_zehn:?}");
        for _ in 0..80 * RATE as usize {
            if e.ruht() {
                break;
            }
            e.schritt(0.0, 0.0);
        }
        assert!(e.ruht(), "klingt aus");
    }

    #[test]
    fn halten_friert_verlustfrei_ein_und_gibt_frei() {
        let mut e = bau(
            TapeEcho,
            1.0,
            &[("timeBeats", 1.0), ("wow", 0.0), ("flutter", 0.0)],
            &[],
        );
        let mut umlauf = Vec::new();
        for n in 0..12 * 22_500usize {
            let x = if n < 60_000 {
                0.3 * (n as f32 * 0.03).sin()
            } else {
                0.0
            };
            if n == 60_000 {
                e.parameter("hold", 1.0);
            }
            let y = e.schritt(x, x).0;
            if n >= 90_000 {
                umlauf.push(y);
            }
        }
        for n in 0..5 * 22_500 {
            assert_eq!(
                umlauf[n].to_bits(),
                umlauf[n + 22_500].to_bits(),
                "Frame {n}"
            );
        }
        assert!(umlauf.iter().any(|y| y.abs() > 0.2));
        e.parameter("hold", 0.0);
        let mut n = 0;
        while !e.ruht() {
            e.schritt(0.0, 0.0);
            n += 1;
            assert!(n < 40 * RATE, "klingt nach dem Loslassen aus");
        }
        // Mit leerem Band gehalten: Erst wird aufgenommen, dann steht die Schleife.
        e.parameter("hold", 1.0);
        let mut spitze = 0.0f32;
        for n in 0..120_000 {
            let x = if n < 24_000 {
                0.3 * (n as f32 * 0.03).sin()
            } else {
                0.0
            };
            let y = e.schritt(x, x).0;
            if n > 100_000 {
                spitze = spitze.max(y.abs());
            }
        }
        assert!(spitze > 0.2, "{spitze}");
    }

    #[test]
    fn regler_springen_ohne_knack() {
        let ton = |n: usize| 0.3 * (n as f32 * std::f32::consts::TAU * 220.0 / 48_000.0).sin();
        for (name, wert) in [
            ("feedback", 0.0),
            ("mix", 1.0),
            ("driveDb", 24.0),
            ("pingPong", 1.0),
            ("lowCutHz", 1_000.0),
            ("highCutHz", 800.0),
            ("wow", 1.0),
            ("hold", 1.0),
            ("timeBeats", 0.25),
            ("headOne", 1.0),
            ("headTwo", 1.0),
        ] {
            let mut e = bau(TapeEcho, 0.4, &[("feedback", 0.6), ("driveDb", 0.0)], &[]);
            let (ruhig, sprung) = groesster_schritt(&mut *e, &ton, &|e| e.parameter(name, wert));
            // Eine Oktave höher und bis doppelt so laut darf es werden, mehr nicht.
            assert!(sprung < 4.0 * ruhig + 0.005, "{name}: {ruhig} -> {sprung}");
        }
    }

    #[test]
    fn ruhe_und_extreme() {
        for (hold, medium) in [
            (0.0, "tape"),
            (1.0, "tape"),
            (0.0, "bucket"),
            (1.0, "bucket"),
        ] {
            let neu = || {
                bau(
                    TapeEcho,
                    0.4,
                    &[
                        ("feedback", 0.3),
                        ("wow", 0.8),
                        ("flutter", 0.5),
                        ("hold", hold),
                        ("headTwo", 0.7),
                    ],
                    &[("medium", medium)],
                )
            };
            ruhe_ist_bitgleich(
                &neu,
                &[
                    ("timeBeats", 0.5),
                    ("feedback", 0.5),
                    ("lowCutHz", 300.0),
                    ("headOne", 0.5),
                    ("headTwo", 0.0),
                ],
                60 * RATE as usize,
            );
        }
        haelt_extreme_aus(TapeEcho, &[], 6.0);
        haelt_extreme_aus(TapeEcho, &[("medium", "bucket")], 6.0);
    }

    #[test]
    #[ignore = "nur Messung, kein Urteil"]
    fn kosten() {
        miss_kosten("Bandecho", &mut *bau(TapeEcho, 0.3, &[], &[]));
        miss_kosten(
            "Bandecho Eimer",
            &mut *bau(TapeEcho, 0.3, &[], &[("medium", "bucket")]),
        );
        miss_kosten(
            "Bandecho gehalten",
            &mut *bau(TapeEcho, 0.3, &[("hold", 1.0)], &[]),
        );
        miss_kosten(
            "Bandecho drei Köpfe",
            &mut *bau(TapeEcho, 0.3, &[("headOne", 1.0), ("headTwo", 1.0)], &[]),
        );
    }
}
