//! Hekate, der große Satz: Ein Ton aus drei Klangbänken zugleich — Chor, Streicher und Blech.
//!
//! Signalweg je Ton: Jeder der drei Chöre hat bis vier Spieler (Haupt, ein zweiter aus der Nachbaraufnahme, eine Oktave
//! darunter, eine darüber); jeder hat aus der Saat des Tons seine eigene Stimmung (acht bis fünfzehn Cent daneben), sein
//! eigenes Schweben und seinen eigenen Einsatz (bis 50 ms später). Jeder Spieler liest eine oder zwei Ebenen (leise/laut),
//! der Chor bis zwei Vokale zugleich →
//! gemeinsame Hülle und der Pegel des Chors in den Lesegewichten → Summe → Körper, Hochpass, Tiefpass, Breite, Pegel
//! (die [`Kette`] des Probenspielers). Alles in Takten zu sechzehn Frames ab dem ersten Frame des Tons, darum
//! unabhängig von der Blockgröße; Loslassen und Regler greifen am nächsten Takt.
//!
//! Die Lesestelle ist eine Rechnung (wie im Probenspieler): `anfang + basis · tempo · (t + D(t))`.

use super::katalog::GERAET_PARAM_MAX;
use super::probenspiel::{
    AUSGANG, CENT, GEDULD, HUELLE_ENDE, Kette, LEISE, Quelle, REST_TAKTE, blende, glatt,
    gruppen_bei, lies_zone, los, misch, ohne_rest, sinus, svf_koeff,
};
use super::{Innen, Takt};
use crate::audio::klangbank::{self, BankKennung, Klangbank, TAKT};

type Werte = [f32; GERAET_PARAM_MAX];

// Die Plätze der Tafel (`hekate_katalog.rs`, `TAFEL`).
const OEFFNEN: usize = 0;
const VOKAL: usize = 1;
const WUCHT: usize = 2;
const AUSKLANG: usize = 3;
const BEWEGUNG: usize = 4;
const WAERME: usize = 5;
const PEGEL: usize = 6;
const PEGEL_CHOR: usize = 7;
const PEGEL_STREICHER: usize = 8;
const PEGEL_BLECH: usize = 9;
const TIEFER: usize = 10;
const HOEHER: usize = 11;
const SPIELART: usize = 12;
const ANSTIEG: usize = 13;
const ABFALL: usize = 14;
const HALTEN: usize = 15;
const STAERKE: usize = 16;
const ANSCHLAG: usize = 17;
const SCHWELLE: usize = 18;
const SCHWELLHUB: usize = 19;
const BESETZUNG: usize = 20;
const BREITE: usize = 21;
const LAGE: usize = 22;
const RESONANZ: usize = 23;
const TIEFSCHNITT: usize = 24;

/// Die drei Chöre in der Reihenfolge der drei Pegel.
pub const BAENKE: [BankKennung; 3] = [
    BankKennung::Chor,
    BankKennung::Streicher,
    BankKennung::Blech,
];
const CHOERE: usize = 3;
const CHOR: usize = 0;
/// Der bequeme Umfang je Chor (MIDI): Ein Ton darüber oder darunter wandert für diesen Chor um Oktaven hinein, und eine
/// zugeschaltete Oktave außerhalb bleibt weg. So singt der Chor keine Töne, die er nicht aufgenommen hat.
const UMFANG: [(f32, f32); CHOERE] = [(40.0, 84.0), (28.0, 98.0), (28.0, 88.0)];
/// Lage im Bild: Der Chor steht in der Mitte, Streicher links, Blech rechts.
const BILD: [f32; CHOERE] = [0.0, -0.16, 0.16];
/// Welche Stelle des Wegs die Spielart bei Streichern und Blech wählt (gehalten, Tremolo, kurz, gezupft).
const SPIELART_WEG: [[usize; 4]; CHOERE] = [[0; 4], [0, 1, 2, 3], [0, 0, 1, 1]];
/// Ab dieser Spielart sind die Töne kurz: Der Chor singt dann einen Stich, der mit verklingt.
const KURZ: u8 = 2;

/// Die Stufen von „Schwellen“ in Takten; 0 heißt aus.
pub const SCHWELLEN: [f32; 7] = [0.0, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0];
/// Ein Anschlag darf um so viel Takt vor seinem Raster liegen (Humanize) und beginnt trotzdem eine neue Schwelle.
const VORSPRUNG: f64 = 0.03;

// Glätterplätze.
const G_OKT: usize = 0;
const G_K: usize = 1;
const G_HP: usize = 2;
const G_WEG: usize = 3;
const G_BEW: usize = 4;
const G_WARM: usize = 5;
const G_PEGEL: usize = 6;
const G_BREITE: usize = 7;
const G_STAERKE: usize = 8;
const G_CHOR: usize = 9; // 9, 10, 11: die drei Pegel
const G_TIEFER: usize = 12;
const G_HOEHER: usize = 13;
const G_ZWEIT: usize = 14;
const G_HUB: usize = 15;
const GLAETTER: usize = 16;

const HAUPT: usize = 0;
const ZWEITER: usize = 1;
const UNTEN: usize = 2;
const SPIELER: usize = 4;
const OKTAVE: [f32; SPIELER] = [0.0, 0.0, -1.0, 1.0];
const LESER_JE_SPIELER: usize = 4;

// Aufteilung des Kopfs der Leitung.
const K_FILTER: usize = 0; // wie `Kette`: Hochpass 4, Tiefpass 8, Körper 2, Seite 1
const K_IST: usize = 16;
const K_KOEF: usize = K_IST + GLAETTER; // 9 Koeffizienten, dann letzte Oktave, letztes k, letzter Hochpass
const K_NIVEAU: usize = K_KOEF + 12;
const K_DA: usize = K_NIVEAU + 1; // 3: Einblenden einer Bank, die erst im Ton dazukam
const K_MESS: usize = K_DA + CHOERE; // 3: gemessener Pegel je Chor
const K_SPIELER: usize = 52;
const K_GEWICHT: usize = K_SPIELER + CHOERE * SPIELER * FELDER;
const K_PUFFER: usize = K_GEWICHT + CHOERE * SPIELER * LESER_JE_SPIELER * 2;
/// So viele Werte der Leitung benutzt der Ton.
pub const KOPF: usize = K_PUFFER + 2 * TAKT;
const _: () = assert!(K_MESS + CHOERE <= K_SPIELER && KOPF <= super::faecher::ZUSTAND_WERTE_MAX);

// Felder eines Spielers.
const P_DA: usize = 0;
const P_GRUPPE: usize = 1;
const P_NACHBAR: usize = 2; // −1 tiefere Nachbarzone, 0 Hauptzone, +1 höhere
const P_FEIN: usize = 3;
const P_EINSATZ: usize = 4; // so viele Frames kommt er später
const P_ANTEIL: usize = 5;
const P_L: usize = 6;
const P_R: usize = 7;
const P_TEMPO: usize = 8;
const P_NOTE: usize = 9;
const P_D: usize = 10; // Zeitverschiebung am Taktanfang
const P_PHASE: usize = 11; // 11, 12: Schweben langsam und schnell
const P_RATE: usize = 13; // 13, 14: sein eigenes Tempo dabei, nie das eines anderen
const FELDER: usize = 15;

const RUHE: u8 = 0;
const IM_ANSTIEG: u8 = 1;
const IM_ABFALL: u8 = 2;
const IM_AUSKLANG: u8 = 3;
const IM_REST: u8 = 4;

const T: f32 = TAKT as f32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hekate {
    ziel: [f32; GLAETTER],
    fs: f32,
    c_glatt: f32,
    // Verstärkerhülle, für alle drei Chöre dieselbe
    amp: f32,
    an_x: f32,
    an_dx: f32,
    c_ab: f32,
    c_aus: f32,
    halten: f32,
    // Der Anschlag: Wucht öffnet Schicht und Filter, der Biss verklingt in 70 ms
    biss: f32,
    c_biss: f32,
    v_staerke: f32,
    v_pegel: f32,
    v_okt: f32,
    /// Verklingen des Chors in den kurzen Spielarten.
    kurz: f32,
    c_kurz: f32,
    // Schwellen: 0 am Anfang der Spanne, 1 am Ende
    schwell_x: f32,
    schwell_dx: f32,
    schwell_takte: f32,
    /// Vorlauf vor dem Einsatz in Sekunden.
    vorlauf: f32,
    ton: f32,
    alter: u32,
    los_alter: u32,
    saat: u32,
    stufe: u8,
    /// Nächster Frame im Taktpuffer; 16 heißt: neuer Takt nötig.
    stelle: u8,
    rest: u8,
    spielart: u8,
    wechsel: u8,
    leser: u8,
    /// Bit je Chor: Seine Spieler sind eingerichtet.
    da: u8,
    frisch: bool,
}

/// Was in einem Takt für alle Chöre gleich ist.
struct Lauf {
    /// Laufzeit am Taktanfang und am Taktende in Frames.
    zeit: [f64; 2],
    /// Lage zwischen leiser und lauter Ebene, 0 bis 1.
    ebene: f32,
    amp: f32,
    /// Sparen im Ausklang: 0 gehalten, 1 nach 0,4 s.
    spar: f32,
    /// Die Oktaven gehen erst, wenn der Ton fast verklungen ist.
    spaet: f32,
}

impl Hekate {
    pub fn neu(fs: f32, saat: u32) -> Self {
        let fs = if fs.is_finite() {
            fs.clamp(8_000.0, 384_000.0)
        } else {
            48_000.0
        };
        Self {
            ziel: [0.0; GLAETTER],
            fs,
            c_glatt: 1.0 - (-T / (0.006 * fs)).exp(),
            amp: 0.0,
            an_x: 0.0,
            an_dx: 1.0,
            c_ab: 1.0,
            c_aus: 0.9,
            halten: 1.0,
            biss: 0.0,
            c_biss: (-T / (0.07 * fs)).exp(),
            v_staerke: 0.0,
            v_pegel: 1.0,
            v_okt: 0.0,
            kurz: 1.0,
            c_kurz: 1.0,
            schwell_x: 1.0,
            schwell_dx: 0.0,
            schwell_takte: 0.0,
            vorlauf: 0.0,
            ton: 60.0,
            alter: 0,
            los_alter: 0,
            saat,
            stufe: RUHE,
            stelle: TAKT as u8,
            rest: 0,
            spielart: 0,
            wechsel: 0,
            leser: 6,
            da: 0,
            frisch: false,
        }
    }

    /// Regler, die im klingenden Ton wirken, als Ziele der Glätter; Zeiten ab dem nächsten Takt. Die Werte sind auf die
    /// Tafel begrenzt ([`super::GeraeteZustand::setze_werte`]). Echtzeit-fest, aber nicht je Frame.
    pub fn setze_werte(&mut self, w: &Werte) {
        let je_takt = |sekunden: f32| 10f32.powf(-3.0 * T / (sekunden * self.fs).max(T));
        self.c_ab = je_takt(w[ABFALL]);
        self.c_aus = je_takt(w[AUSKLANG]);
        self.halten = w[HALTEN];
        self.ziel[G_OKT] = w[OEFFNEN].max(20.0).log2();
        self.ziel[G_K] = 0.765_366_9 * 0.18f32.powf(w[RESONANZ]);
        self.ziel[G_HP] = w[TIEFSCHNITT].max(10.0).log2();
        self.ziel[G_WEG] = w[VOKAL];
        self.ziel[G_BEW] = w[BEWEGUNG];
        self.ziel[G_WARM] = w[WAERME];
        self.ziel[G_PEGEL] = 10f32.powf(w[PEGEL] / 20.0) * AUSGANG;
        self.ziel[G_BREITE] = w[BREITE];
        self.ziel[G_STAERKE] = w[STAERKE];
        self.ziel[G_CHOR] = w[PEGEL_CHOR];
        self.ziel[G_CHOR + 1] = w[PEGEL_STREICHER];
        self.ziel[G_CHOR + 2] = w[PEGEL_BLECH];
        self.ziel[G_TIEFER] = w[TIEFER];
        self.ziel[G_HOEHER] = w[HOEHER];
        self.ziel[G_ZWEIT] = w[BESETZUNG];
        self.ziel[G_HUB] = w[SCHWELLHUB];
    }

    /// Schlägt den Ton an. Jede Note bekommt ihren eigenen Platz.
    pub fn starte_mit(&mut self, note: u8, anschlag: u8, w: &Werte, takt: Takt) {
        *self = Self::neu(self.fs, self.saat);
        self.setze_werte(w);
        let v = f32::from(anschlag.clamp(1, 127)) / 127.0;
        let wucht = w[WUCHT];
        let a = w[ANSCHLAG];
        self.v_staerke = wucht * (v - 0.787) * 1.5;
        self.v_okt = wucht * (v - 0.787) * if v < 0.787 { 2.5 } else { 7.0 };
        self.v_pegel = (1.0 - 0.5 * a) + 0.5 * a * (v / 0.787).powf(1.4);
        self.biss = wucht * 0.7 * v * v;
        self.an_dx = (T / (w[ANSTIEG] * self.fs).max(T)).min(1.0);
        self.vorlauf = (0.5 * (w[ANSTIEG] - 0.01)).clamp(0.0, 0.12);
        self.spielart = (w[SPIELART] + 0.5).clamp(0.0, 3.0) as u8;
        if self.spielart >= KURZ {
            // −60 dB nach 0,9 s, so lang wie die kurzen Bogenstriche der Bank.
            self.c_kurz = 10f32.powf(-3.0 * T / (0.9 * self.fs));
        }
        self.ton = (f32::from(note.min(127)) + w[LAGE]).clamp(0.0, 127.0);
        self.wechsel = (misch(self.saat ^ 0x5A17_0001) >> 24) as u8;
        self.schwell_takte = SCHWELLEN
            .get((w[SCHWELLE] + 0.5).max(0.0) as usize)
            .copied()
            .unwrap_or(0.0);
        if self.schwell_takte > 0.0 {
            // Die Spanne liegt im Raster des Laufs: Akkorde, die in dieselbe Spanne fallen, schwellen gemeinsam weiter.
            let n = f64::from(self.schwell_takte);
            let lage = ((takt.lage + VORSPRUNG) / n).fract() - VORSPRUNG / n;
            self.schwell_x = lage.clamp(0.0, 1.0) as f32;
            self.tempo(takt);
        }
        self.stufe = IM_ANSTIEG;
        self.frisch = true;
    }

    /// Ein anderes Tempo: Die Schwelle läuft im neuen Takt weiter.
    pub fn tempo(&mut self, takt: Takt) {
        if self.schwell_takte > 0.0 {
            // Ohne Tempo gelten zwei Sekunden je Takt (120 BPM).
            let frames = if takt.frames > 0.0 {
                takt.frames
            } else {
                2.0 * self.fs
            };
            self.schwell_dx = T / (self.schwell_takte * frames);
        }
    }

    /// Gate zu: Die Hülle geht von ihrem Wert aus in den Ausklang, bei allen drei Chören zugleich.
    pub fn loslassen(&mut self) {
        if matches!(self.stufe, IM_ANSTIEG | IM_ABFALL) {
            self.stufe = IM_AUSKLANG;
            self.los_alter = self.alter;
        }
    }

    #[inline]
    pub fn ruht(&self) -> bool {
        self.stufe == RUHE
    }

    /// Was der Ton gerade im Livebudget wiegt: eine Einheit für die Klangkette, dazu je drei gelesene Aufnahmen eine.
    #[inline]
    pub fn gewicht(&self) -> u8 {
        (1 + self.leser.div_ceil(3)).min(super::katalog::GEWICHT_MAX)
    }

    /// Nur für Tests: wie viele Aufnahmen der letzte Takt gelesen hat.
    #[cfg(test)]
    pub fn leser(&self) -> u8 {
        self.leser
    }

    /// Ein Frame. Gerechnet wird alle sechzehn Frames, dazwischen nur aus dem Taktpuffer gegeben.
    #[inline]
    pub fn naechstes_stereo(&mut self, leitung: &mut [f32]) -> (f32, f32) {
        if usize::from(self.stelle) >= TAKT {
            if self.stufe == RUHE {
                return (0.0, 0.0);
            }
            let quellen =
                BAENKE.map(|b| klangbank::bereit(b).map(|(bank, kerne)| Quelle { bank, kerne }));
            if !self.takt_mit(leitung, &quellen) {
                return (0.0, 0.0);
            }
            self.stelle = 0;
        }
        let i = K_PUFFER + 2 * usize::from(self.stelle & (TAKT as u8 - 1));
        self.stelle += 1;
        match leitung.get(i..i + 2) {
            Some(&[l, r]) => (l, r),
            _ => (0.0, 0.0),
        }
    }

    /// Ein Kontrolltakt mit den Bänken, die da sind. `false`: Es ist noch keine da, oder die Leitung ist zu kurz.
    pub(super) fn takt_mit(
        &mut self,
        leitung: &mut [f32],
        quellen: &[Option<Quelle>; CHOERE],
    ) -> bool {
        let Some(k) = leitung
            .get_mut(..KOPF)
            .and_then(|k| <&mut [f32; KOPF]>::try_from(k).ok())
        else {
            return false;
        };
        if quellen.iter().all(Option::is_none) {
            self.warte();
            return false;
        }
        self.takt(k, quellen);
        true
    }

    /// Ein Frame ohne jede Bank: Losgelassen verfällt der Ton sofort, gehalten nach der Geduld des Probenspielers. Ein
    /// frischer Ton hat noch nichts gelesen, darum zählt `alter` so lange die Frames.
    #[cold]
    fn warte(&mut self) {
        if self.frisch {
            self.alter = self.alter.saturating_add(1);
        }
        if self.stufe >= IM_AUSKLANG || (self.frisch && self.alter as f32 > GEDULD * self.fs) {
            self.stufe = RUHE;
        }
    }

    /// In welcher Oktave dieser Chor den Ton spielt.
    fn ton_fuer(&self, c: usize) -> f32 {
        let (tief, hoch) = UMFANG[c];
        let mut ton = self.ton;
        for _ in 0..8 {
            if ton < tief {
                ton += 12.0;
            } else if ton > hoch {
                ton -= 12.0;
            }
        }
        ton
    }

    /// Die vier Spieler eines Chors: Gruppe nach Tonhöhe, Nachbaraufnahme, Stimmung, Einsatz, Schweben, Lage im Bild.
    /// Alles aus der Saat des Tons, darum im Render wie live.
    fn richte_ein(&self, c: usize, k: &mut [f32; KOPF], bank: &Klangbank) {
        let ton = self.ton_fuer(c);
        let (tief, hoch) = UMFANG[c];
        let saat = misch(self.saat ^ (c as u32 + 1).wrapping_mul(0x0100_0193));
        let seite = if los(saat, 1) < 0.5 { -1.0 } else { 1.0 };
        let richtung = if los(saat, 2) < 0.5 { -1.0 } else { 1.0 };
        for (i, oktave) in OKTAVE.into_iter().enumerate() {
            let mut f = [0.0f32; FELDER];
            let hoehe = ton + 12.0 * oktave;
            if i < UNTEN || (tief..=hoch).contains(&hoehe) {
                let stark = gruppen_bei(bank, hoehe, 0.0);
                // Der zweite Spieler kommt an der Übergabe aus der anderen Gruppe (Männer und Frauen), sonst aus der
                // Nachbaraufnahme.
                let (gruppe, nachbar) = if i != ZWEITER {
                    (stark[0].0, 0.0)
                } else if stark[1].1 > 0.25 {
                    (stark[1].0, 0.0)
                } else {
                    (stark[0].0, richtung)
                };
                let p = 16 * i as u32 + 3;
                // Der Haupt-Spieler hält die Stimmung des Stücks. Die anderen liegen daneben wie in einem Ensemble, tief
                // etwas weiter, und von Chor zu Chor abwechselnd darüber und darunter: Im Mittel stimmt der Satz.
                let tiefe = 1.0 + 0.35 * ((60.0 - hoehe) * (1.0 / 24.0)).clamp(0.0, 1.0);
                let cent = tiefe
                    * if i == HAUPT {
                        6.0 * los(saat, p) - 3.0
                    } else if (c + i) as u32 & 1 == self.saat & 1 {
                        8.0 + 7.0 * los(saat, p)
                    } else {
                        -8.0 - 7.0 * los(saat, p)
                    };
                // Kurze Töne setzen enger zusammen ein, sonst verschmiert der Schlag. Der kurze Chor beginnt mitten in
                // seiner Schleife; dort gäbe es vor dem Einsatz keine Stille.
                let (frueh, spanne) = match (i, self.spielart >= KURZ) {
                    (_, true) if c == CHOR => (0.0, 0.0),
                    (HAUPT, true) => (0.0, 4.0),
                    (_, true) => (2.0, 12.0),
                    (HAUPT, false) => (0.0, 10.0),
                    (ZWEITER, false) => (14.0, 36.0),
                    (_, false) => (8.0, 30.0),
                };
                let bild = match i {
                    HAUPT => BILD[c],
                    ZWEITER => BILD[c] + 0.42 * seite,
                    UNTEN => 0.5 * BILD[c],
                    _ => BILD[c] - 0.2 * seite,
                };
                f[P_DA] = 1.0;
                f[P_GRUPPE] = gruppe as f32;
                f[P_NACHBAR] = nachbar;
                f[P_FEIN] = 1.0 + cent * CENT;
                f[P_EINSATZ] = (frueh + spanne * los(saat, p + 1)) * 0.001 * self.fs;
                f[P_ANTEIL] = 0.6 * los(saat, p + 2);
                f[P_L] = 1.0 - bild.max(0.0);
                f[P_R] = 1.0 + bild.min(0.0);
                f[P_TEMPO] = ((hoehe - 60.0) * (1.0 / 12.0)).exp2();
                f[P_NOTE] = hoehe.round().clamp(0.0, 127.0);
                f[P_PHASE] = los(saat, p + 3);
                f[P_PHASE + 1] = los(saat, p + 4);
                f[P_RATE] = 0.8 + 0.4 * los(saat, p + 5);
                f[P_RATE + 1] = 0.8 + 0.4 * los(saat, p + 6);
            }
            let ab = K_SPIELER + (c * SPIELER + i) * FELDER;
            k[ab..ab + FELDER].copy_from_slice(&f);
        }
    }

    /// Glätter einen Takt weiter; den Vokal führt [`Self::fahre_vokal`].
    fn gleite(&mut self, k: &mut [f32; KOPF]) {
        for i in 0..GLAETTER {
            if i != G_WEG {
                let z = &mut k[K_IST + i];
                let d = self.ziel[i] - *z;
                *z = if d.abs() <= 1.0e-6 * self.ziel[i].abs().max(1.0e-3) {
                    self.ziel[i]
                } else {
                    *z + self.c_glatt * d
                };
            }
        }
    }

    /// Der Vokal nach dem Regler; eine Schwelle öffnet ihn mit.
    fn vokal_ziel(&self, bank: &Klangbank, tief: f32) -> f32 {
        self.ziel[G_WEG] * (1.0 - 0.7 * tief) * (bank.weg_laenge - 1) as f32
    }

    /// Der Vokal einen Takt weiter: die untere Aufnahme und wie weit er zur nächsten steht. An einer Aufnahme hält er
    /// einen Takt an: Erst wenn der andere Leser genau null trägt, wechselt dessen Aufnahme.
    fn fahre_vokal(&self, k: &mut [f32; KOPF], ziel: f32) -> (usize, f32) {
        let alt = k[K_IST + G_WEG];
        let d = ziel - alt;
        let mut neu = alt + (self.c_glatt * d).clamp(-0.06, 0.06);
        if d.abs() < 1.0e-5 {
            neu = ziel;
        }
        let unten = alt.floor();
        if neu > unten + 1.0 {
            neu = unten + 1.0;
        } else if alt > unten && neu < unten {
            neu = unten;
        }
        k[K_IST + G_WEG] = neu;
        let u = alt.min(neu).floor().max(0.0);
        (u as usize, neu - u)
    }

    /// Die Verstärkerhülle einen Takt weiter; der Wert am Taktende.
    fn huelle(&mut self) -> f32 {
        match self.stufe {
            IM_ANSTIEG => {
                self.an_x = (self.an_x + self.an_dx).min(1.0);
                self.amp = glatt(self.an_x);
                if self.an_x >= 1.0 {
                    self.stufe = IM_ABFALL;
                }
            }
            IM_ABFALL => {
                self.amp = self.halten + (self.amp - self.halten) * self.c_ab;
                if self.amp < HUELLE_ENDE {
                    self.amp = 0.0;
                    self.beginne_rest();
                }
            }
            IM_AUSKLANG => {
                self.amp *= self.c_aus;
                if self.amp < HUELLE_ENDE {
                    self.amp = 0.0;
                }
            }
            _ => self.amp = 0.0,
        }
        self.amp
    }

    /// Nur noch die Filter ausschwingen lassen.
    fn beginne_rest(&mut self) {
        self.stufe = IM_REST;
        self.rest = REST_TAKTE;
    }

    /// Zeitverschiebung eines Spielers aus dem Schweben am Ende des Takts `t`, in Ausgabeframes: ±4 Cent um 0,29 Hz und
    /// ±3 Cent um 0,83 Hz als Zeitweg, jeder in seinem Tempo.
    #[inline]
    fn schweben(&self, bew: f32, t: f64, phasen: [f32; 2], raten: [f32; 2]) -> f32 {
        if bew <= 0.0 {
            return 0.0;
        }
        let je = f64::from(T / self.fs);
        let teil = |cent: f32, hz: f32, ab: f32| {
            cent / hz * sinus((t * je * f64::from(hz)).fract() as f32 + ab)
        };
        let weg = self.fs * CENT * std::f32::consts::FRAC_1_PI * 0.5;
        bew * glatt((t * je) as f32 * 2.0)
            * weg
            * (teil(4.0, 0.29 * raten[0], phasen[0]) + teil(3.0, 0.83 * raten[1], phasen[1]))
    }

    /// Alle klingenden Leser eines Chors auf `aus` addieren.
    #[allow(clippy::too_many_arguments)]
    fn lies_chor(
        &self,
        c: usize,
        k: &mut [f32; KOPF],
        q: Quelle,
        pegel: f32,
        weg: (usize, f32),
        lauf: &Lauf,
        aus: &mut [[f32; 2]; TAKT],
    ) -> (u8, u8) {
        let bank = q.bank;
        let rate = bank.rate;
        let t = f64::from(self.alter) + 1.0;
        let bew = k[K_IST + G_BEW];
        let farben = blende(weg.1.clamp(0.0, 1.0));
        let oberste = (bank.ebenen - 1) as f32;
        let e = lauf.ebene * oberste;
        let e_unten = e.floor().min((oberste - 1.0).max(0.0));
        let ebenen = |steil: bool| {
            if oberste <= 0.0 {
                return (1.0, 0.0);
            }
            // Zweiter Spieler und Oktaven lesen fast immer nur eine Ebene: Die Blende zwischen beiden ist dort steil.
            let x = if steil {
                ((e - e_unten - 0.5) * 6.0 + 0.5).clamp(0.0, 1.0)
            } else {
                e - e_unten
            };
            let (a, b) = blende(x);
            if lauf.spar <= 0.0 {
                (a, b)
            } else if a >= b {
                (a + lauf.spar * (1.0 - a), b * (1.0 - lauf.spar))
            } else {
                (a * (1.0 - lauf.spar), b + lauf.spar * (1.0 - b))
            }
        };
        let (haupt_ebenen, neben_ebenen) = (ebenen(false), ebenen(true));
        // Haupt und zweiter Spieler sind zusammen immer gleich laut; Oktaven kommen dazu.
        let zweit = 0.75 * glatt(k[K_IST + G_ZWEIT]);
        let zweiter = zweit / (1.0 + zweit * zweit).sqrt() * (1.0 - lauf.spar);
        let anteile: [f32; SPIELER] = [
            (1.0 - zweiter * zweiter).sqrt(),
            zweiter,
            0.85 * k[K_IST + G_TIEFER] * lauf.spaet,
            0.6 * k[K_IST + G_HOEHER] * lauf.spaet,
        ];
        let kurz = if c == CHOR { self.kurz } else { 1.0 };
        let grund = pegel * lauf.amp * kurz;
        let e_unten = e_unten as usize;
        let (mut leser, mut lebend) = (0u8, 0u8);
        for (i, anteil) in anteile.into_iter().enumerate() {
            let nr = c * SPIELER + i;
            let ab = K_SPIELER + nr * FELDER;
            let gw = K_GEWICHT + nr * 2 * LESER_JE_SPIELER;
            let mut f = [0.0f32; FELDER];
            f.copy_from_slice(&k[ab..ab + FELDER]);
            if f[P_DA] == 0.0 {
                continue;
            }
            // Die Zeitverschiebung läuft auch still weiter, damit ein später dazukommender Leser ohne Sprung ansetzt.
            let d1 = self.schweben(
                bew,
                t,
                [f[P_PHASE], f[P_PHASE + 1]],
                [f[P_RATE], f[P_RATE + 1]],
            );
            k[ab + P_D] = d1;
            let g_spieler = grund * anteil;
            if g_spieler < LEISE && k[gw..gw + 2 * LESER_JE_SPIELER].iter().all(|g| *g == 0.0) {
                continue;
            }
            // Wer später einsetzt, liest um so viel dahinter: Vor seiner Aufnahme wartet er still ([`lies_zone`]).
            let tempo = f64::from(f[P_TEMPO]);
            let spaeter = f64::from(f[P_EINSATZ]);
            let x = [
                tempo * (lauf.zeit[0] - spaeter + f64::from(f[P_D])),
                tempo * (lauf.zeit[1] - spaeter + f64::from(d1)),
            ];
            let atem = f64::from(0.17 * f[P_RATE] * T / self.fs);
            let wogen = 1.0 + 0.28 * bew * sinus((t * atem).fract() as f32 + f[P_PHASE]);
            let staerken = if i == HAUPT {
                haupt_ebenen
            } else {
                neben_ebenen
            };
            for n in 0..LESER_JE_SPIELER {
                // Platz n: Bit 0 Ebene, Bit 1 Vokal; gerade Nummern liegen immer auf dem geraden Platz.
                let p = weg.0 + (((n >> 1) + weg.0) & 1);
                let en = e_unten + (((n & 1) + e_unten) & 1);
                let g = g_spieler
                    * wogen
                    * if p == weg.0 { farben.0 } else { farben.1 }
                    * if en == e_unten {
                        staerken.0
                    } else {
                        staerken.1
                    };
                let g = if g < LEISE { 0.0 } else { g };
                let vorher = [k[gw + 2 * n], k[gw + 2 * n + 1]];
                if g == 0.0 && vorher == [0.0, 0.0] {
                    continue;
                }
                let nummer = bank.zonennummer(
                    f[P_GRUPPE] as usize,
                    bank.art_am_weg(p),
                    en,
                    usize::from(self.wechsel) % bank.wechsel,
                    f[P_NOTE] as usize,
                );
                let Some(mut zone) = bank.zone(nummer) else {
                    continue;
                };
                if f[P_NACHBAR] != 0.0 {
                    let n = if f[P_NACHBAR] > 0.0 {
                        zone.hoch
                    } else {
                        zone.tief
                    };
                    zone = bank.zone(n).unwrap_or(zone);
                }
                let (a, b) = (f64::from(zone.schleife_a), f64::from(zone.schleife_b));
                let anfang = if c == CHOR && self.spielart >= KURZ && b > 0.0 {
                    a + f64::from(f[P_ANTEIL]) * (b - a)
                } else {
                    (f64::from(zone.einsatz) - f64::from(self.vorlauf) * rate)
                        .max(f64::from(zone.start))
                };
                let schritt = zone.basis * f64::from(f[P_FEIN]) * (rate / f64::from(self.fs));
                let nachher = [g * f[P_L] * zone.pegel, g * f[P_R] * zone.pegel];
                leser += 1;
                let lebt = lies_zone(q, zone, anfang, schritt, x, tempo, [vorher, nachher], aus);
                lebend += u8::from(lebt);
                let halt = if lebt { nachher } else { [0.0, 0.0] };
                k[gw + 2 * n] = halt[0];
                k[gw + 2 * n + 1] = halt[1];
            }
        }
        (leser, lebend)
    }

    /// Sechzehn Frames in den Puffer.
    fn takt(&mut self, k: &mut [f32; KOPF], quellen: &[Option<Quelle>; CHOERE]) {
        if self.frisch {
            *k = [0.0; KOPF];
            k[K_IST..K_IST + GLAETTER].copy_from_slice(&self.ziel);
            k[K_KOEF + 9] = -1.0; // noch keine Koeffizienten
            for (c, q) in quellen.iter().enumerate() {
                k[K_DA + c] = if q.is_some() { 1.0 } else { 0.0 };
            }
            self.alter = 0; // hat beim Warten Frames gezählt
        }
        self.gleite(k);
        self.schwell_x = (self.schwell_x + self.schwell_dx).min(1.0);
        // Wie tief der Ton noch in der Schwelle steckt: 1 am Anfang bei vollem Hub, 0 am Ende.
        let tief = if self.schwell_takte > 0.0 {
            // Leicht gebogen: Der größte Zuwachs liegt am Ende der Spanne.
            k[K_IST + G_HUB] * (1.0 - self.schwell_x * self.schwell_x.sqrt())
        } else {
            0.0
        };
        let amp = self.huelle();
        self.biss = ohne_rest(self.biss * self.c_biss);
        self.kurz = ohne_rest(self.kurz * self.c_kurz);
        let staerke =
            (k[K_IST + G_STAERKE] + self.v_staerke + 0.45 * self.biss - 0.7 * tief).clamp(0.0, 1.0);
        let (spar, spaet) = if self.stufe >= IM_AUSKLANG {
            let s = self.alter.saturating_sub(self.los_alter) as f32 * T / self.fs;
            (glatt(s * 2.5), glatt((amp - 0.02) * 25.0))
        } else {
            (0.0, 1.0)
        };
        let anfang = f64::from(self.alter) * TAKT as f64;
        let lauf = Lauf {
            zeit: [anfang, anfang + TAKT as f64],
            ebene: staerke,
            amp,
            spar,
            spaet,
        };
        let c_mess = (-T / (0.12 * self.fs)).exp();
        let mut summe = [[0.0f32; 2]; TAKT];
        let (mut leser, mut lebend) = (0u8, 0u8);
        for (c, q) in quellen.iter().enumerate() {
            let Some(q) = *q else {
                k[K_MESS + c] = 0.0;
                continue;
            };
            let weg = if q.bank.fahrbar {
                let ziel = self.vokal_ziel(q.bank, tief);
                if self.da & (1 << c) == 0 {
                    k[K_IST + G_WEG] = ziel;
                }
                self.fahre_vokal(k, ziel)
            } else {
                (SPIELART_WEG[c][usize::from(self.spielart & 3)], 0.0)
            };
            if self.da & (1 << c) == 0 {
                self.richte_ein(c, k, q.bank);
                self.da |= 1 << c;
            }
            // Eine Bank, die erst im Ton fertig lud, blendet in 0,15 s ein.
            k[K_DA + c] = (k[K_DA + c] + T / (0.15 * self.fs)).min(1.0);
            let pegel = k[K_IST + G_CHOR + c] * glatt(k[K_DA + c]);
            let mut chor = [[0.0f32; 2]; TAKT];
            let (n, m) = self.lies_chor(c, k, q, pegel, weg, &lauf, &mut chor);
            leser += n;
            lebend += m;
            let mut leistung = 0.0f32;
            for (s, x) in summe.iter_mut().zip(&chor) {
                s[0] += x[0];
                s[1] += x[1];
                leistung += x[0] * x[0] + x[1] * x[1];
            }
            let effektiv = (leistung * (0.5 / T)).sqrt() * k[K_NIVEAU];
            k[K_MESS + c] = ohne_rest(effektiv.max(k[K_MESS + c] * c_mess));
        }
        self.leser = leser;
        self.frisch = false;
        // Kurze Töne haben keine Schleife: Sind alle Aufnahmen zu Ende, gibt der Ton seinen Platz frei.
        let verklungen = self.stufe == IM_AUSKLANG && self.amp == 0.0;
        if self.stufe < IM_REST && (verklungen || (leser > 0 && lebend == 0)) {
            self.beginne_rest();
        }
        self.forme(k, &summe, staerke, tief);
        self.alter = self.alter.wrapping_add(1);
        if self.stufe == IM_REST {
            self.rest = self.rest.saturating_sub(1);
            if self.rest == 0 {
                // Der letzte Puffer endet bei null; der Platz ist danach frei.
                k[..K_PUFFER].fill(0.0);
                self.stufe = RUHE;
                self.amp = 0.0;
            }
        }
    }

    /// Körper, Hochpass, Tiefpass, Breite, Pegel; schreibt den Taktpuffer.
    fn forme(&mut self, k: &mut [f32; KOPF], ein: &[[f32; 2]; TAKT], staerke: f32, tief: f32) {
        let fs = self.fs;
        let frisch = k[K_KOEF + 9] < 0.0;
        let grenze = |okt: f32| {
            (std::f32::consts::PI * okt.clamp(4.0, 14.3).exp2().min(0.45 * fs) / fs).tan()
        };
        let okt = k[K_IST + G_OKT] + self.v_okt + 1.2 * self.biss - 3.2 * tief;
        let res = k[K_IST + G_K];
        let mut koef = [0.0f32; 9];
        koef.copy_from_slice(&k[K_KOEF..K_KOEF + 9]);
        let mut ziel = koef;
        if frisch || okt != k[K_KOEF + 9] || res != k[K_KOEF + 10] {
            let g = grenze(okt);
            ziel[..3].copy_from_slice(&svf_koeff(g, res));
            ziel[3..6].copy_from_slice(&svf_koeff(g, 1.847_759));
            k[K_KOEF + 9] = okt.max(0.0);
            k[K_KOEF + 10] = res;
        }
        if frisch || k[K_IST + G_HP] != k[K_KOEF + 11] {
            let g = grenze(k[K_IST + G_HP]);
            ziel[6..].copy_from_slice(&svf_koeff(g, std::f32::consts::SQRT_2));
            k[K_KOEF + 11] = k[K_IST + G_HP];
        }
        if frisch {
            koef = ziel;
        }
        // Lauter gespielt ist lauter: 9 dB zwischen leise und laut; eine Schwelle beginnt bis 14 dB darunter.
        let rest = if self.stufe == IM_REST {
            f32::from(self.rest.saturating_sub(1)) / f32::from(REST_TAKTE)
        } else {
            1.0
        };
        let niveau = k[K_IST + G_PEGEL]
            * self.v_pegel
            * ((staerke - 1.0) * 1.495 - 2.33 * tief).exp2()
            * (1.0 + 0.5 * self.biss)
            * rest;
        let pegel = if frisch { niveau } else { k[K_NIVEAU] };
        k[K_NIVEAU] = niveau;
        let warm = k[K_IST + G_WARM];
        let pol = |hz: f32| {
            let x = std::f32::consts::TAU * hz / fs;
            x / (1.0 + 0.5 * x)
        };
        let kette = Kette {
            c_warm: pol(280.0),
            warm: 0.9 * warm,
            norm: 1.0 - 0.17 * warm,
            c_seite: pol(130.0),
            breite: k[K_IST + G_BREITE],
            pegel,
            dpegel: (niveau - pegel) * (1.0 / T),
        };
        let mut z = [0.0f32; 16];
        z.copy_from_slice(&k[K_FILTER..K_FILTER + 16]);
        let mut aus = [[0.0f32; 2]; TAKT];
        if koef == ziel {
            kette.rechne::<false>(ein, &mut aus, &mut z, koef, [0.0; 9]);
        } else {
            let mut d = [0.0f32; 9];
            for i in 0..9 {
                d[i] = (ziel[i] - koef[i]) * (1.0 / T);
            }
            kette.rechne::<true>(ein, &mut aus, &mut z, koef, d);
        }
        let mut summe = 0.0f32;
        for (p, x) in k[K_PUFFER..K_PUFFER + 2 * TAKT]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(&aus)
        {
            *p = *x;
            summe += x[0] + x[1];
        }
        for z in &mut z {
            if z.abs() < 1.0e-15 {
                *z = 0.0;
            }
        }
        k[K_KOEF..K_KOEF + 9].copy_from_slice(&ziel);
        k[K_FILTER..K_FILTER + 16].copy_from_slice(&z);
        // Ein ungültiger Zustand endet still, statt weiterzuwandern.
        if !summe.is_finite() {
            *k = [0.0; KOPF];
            self.stufe = RUHE;
            self.amp = 0.0;
        }
    }
}

/// Nur für Tests: Stimmung in Cent, Einsatz in Millisekunden und die zwei Schweberaten eines Spielers.
#[cfg(test)]
pub fn spieler(leitung: &[f32], fs: f32, c: usize, i: usize) -> Option<[f32; 4]> {
    let ab = K_SPIELER + (c * SPIELER + i) * FELDER;
    let f = &leitung[ab..ab + FELDER];
    (f[P_DA] != 0.0).then(|| {
        [
            (f[P_FEIN] - 1.0) / CENT,
            f[P_EINSATZ] / fs * 1000.0,
            f[P_RATE],
            f[P_RATE + 1],
        ]
    })
}

impl Hekate {
    /// Was der Ton gerade rechnet: die Ecke des Filters nach Anschlag und Schwelle, die Hülle, seine Höhe und die gemessenen
    /// Pegel der drei Chöre.
    pub fn innen(&self, leitung: &[f32]) -> Innen {
        let okt = leitung.get(K_KOEF + 9).copied().unwrap_or(-1.0);
        Innen {
            filter_hz: if okt > 0.0 { okt.exp2() } else { f32::NAN },
            huelle: self.amp,
            ton_hz: 440.0 * ((self.ton - 69.0) / 12.0).exp2(),
            eigen: chorpegel(leitung),
            ..Innen::NICHTS
        }
    }
}

/// Die gemessenen Pegel der drei Chöre eines klingenden Tons (Effektivwert hinter dem Pegel, vor dem gemeinsamen Filter),
/// aus dem Kopf seiner Leitung.
#[inline]
pub fn chorpegel(leitung: &[f32]) -> [f32; 3] {
    match leitung.get(K_MESS..K_MESS + CHOERE) {
        Some(&[a, b, c]) => [a, b, c],
        _ => [0.0; 3],
    }
}
