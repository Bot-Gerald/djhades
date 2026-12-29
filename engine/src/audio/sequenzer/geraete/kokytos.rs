//! Kokytos, Schnipsel und Schleifen auf Tasten: Ein Ton aus einer Aufnahme.
//!
//! Signalweg je Ton: bis drei Leseköpfe im [`Schnipselgut`] der Spur (einer klingt, die anderen blenden) → Körnung →
//! Hochpass, Tiefpass → Breite → Hülle und Pegel. Gerechnet wird in Takten zu sechzehn Frames ab dem ersten Frame des
//! Tons, darum unabhängig von der Blockgröße. Singen mehrere, stehen sie zwischen Aufnahme und Körnung
//! ([`super::kokytos_chor`]).

use super::katalog::GERAET_PARAM_MAX;
use super::kokytos_chor;
use super::kokytos_gut::{Material, Schnipselgut, Stimmgut};
use super::kokytos_traeger;
use super::probenspiel::{HUELLE_ENDE, REST_TAKTE, glatt, ohne_rest, svf_koeff};
use super::{Innen, Takt};
use crate::analyze::stimme::kern::{self, Stimme, Stimmspur, Werkbank};
use crate::audio::klangbank::{SCHRITT_MAX, TAKT};

type Werte = [f32; GERAET_PARAM_MAX];

// Die Plätze der Tafel (`kokytos_katalog.rs`, `TAFEL`).
const SPIELART: usize = 0;
const WAHL: usize = 1;
const WIEDERGABE: usize = 2;
const BEGINN: usize = 3;
const LAENGE: usize = 4;
const TONHOEHE: usize = 5;
const KEHLE: usize = 6;
const RUECKWAERTS: usize = 7;
const HALTEN: usize = 8;
const ANSTIEG: usize = 9;
const AUSKLANG: usize = 10;
const FILTER: usize = 11;
const RESONANZ: usize = 12;
const TIEFSCHNITT: usize = 13;
const KOERNUNG: usize = 14;
const BREITE: usize = 15;
const STOTTERN: usize = 16;
const TOR: usize = 17;
const ANSCHLAG: usize = 18;
const TAKTE: usize = 19;
const EINSTIMMIG: usize = 20;
const PEGEL: usize = 21;
const SAENGER: usize = 22;
const HAUCH: usize = 23;
const TONFANG: usize = 24;
const GRUNDTON: usize = 25;
const LEITER: usize = 26;
/// Ab hier die fünf Regler des Gesangs ([`Kokytos::gesang`]): Vibrato, sein Tempo, Natur, „S“ und Atem, Rauheit.
const GESANG: usize = 27;
/// So fein liegen sie im Ton. Die Vorgaben 0, 5,5 und 1 stehen darin ohne Rest.
const GESANG_STUFEN: f32 = 256.0;
const HARMONIE: usize = 32;
const HARMONIEPEGEL: usize = 33;
/// Hinter der Tafel: die Länge der Note in Ticks und eins dazu. Nur [`Kokytos::singe_silbe`] füllt den Platz; 0 heißt, die
/// Note nennt keine Silbe.
const NOTENLAENGE: usize = GERAET_PARAM_MAX - 1;
/// Was jede zweite, dritte und vierte Stimme im Livebudget wiegt: Eine weitere Unterstimme des Stimmkerns kostet rund 62
/// ns je Frame, eine Einheit; hier zählt sie doppelt.
const GEWICHT_JE_STIMME: u8 = 2;

/// Die Taste des ersten Schnipsels (C2); jede höhere spielt den nächsten.
pub const ERSTE_TASTE: u8 = 36;
/// Die Stufen von „Stottern“ in Takten (1/4, 1/8, 1/8 Triole, 1/16, 1/16 Triole, 1/32, 1/64); 0 heißt aus.
pub const STOTTERSTUFEN: [f64; 8] = [
    0.0,
    0.25,
    0.125,
    1.0 / 12.0,
    0.0625,
    1.0 / 24.0,
    0.03125,
    0.015625,
];
/// Die Stufen von „Takte“; 0 heißt: Kokytos wählt die Länge, die am wenigsten dehnt.
pub const SCHLEIFENTAKTE: [f64; 8] = [0.0, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];

// Spielarten.
const TON: u8 = 1;
const SCHLEIFE: u8 = 2;
// Wiedergaben.
const BAND: u8 = 0;
const STIMME: u8 = 2;
const SYNTH: u8 = 3;
const CHOR: u8 = 4;
/// So viel leiser spricht „S“ und „T“ der Aufnahme bei „Chor“: Der Chor zischt durch die oberen Bänder selbst mit.
const CHOR_MITLAUT_DB: f32 = -4.0;
// Halten.
const GANZ: u8 = 1;
const WIEDERHOLEN: u8 = 2;

// Glätterplätze.
const G_TON: usize = 0;
const G_OKT: usize = 1;
const G_K: usize = 2;
const G_HP: usize = 3;
const G_KORN: usize = 4;
const G_BREITE: usize = 5;
const G_PEGEL: usize = 6;
const GLAETTER: usize = 7;

// Aufteilung des Kopfs der Leitung.
const K_FILTER: usize = 0; // Hochpass 4, Tiefpass 8
const K_IST: usize = 12;
const K_KOEF: usize = K_IST + GLAETTER; // 9 Koeffizienten, dann letzte Oktave, letztes k, letzter Hochpass
const K_NIVEAU: usize = K_KOEF + 12;
const K_KORN: usize = K_NIVEAU + 1; // Phase, gehaltener Wert links und rechts
const K_SEITE: usize = K_KORN + 3;
const K_LETZT: usize = K_SEITE + 1; // das letzte Frame, falls die Aufnahme unter dem Ton wechselt
const K_PUFFER: usize = K_LETZT + 2;
const KOPF: usize = K_PUFFER + 2 * TAKT;
/// Dahinter singt der Stimmkern.
const K_STIMME: usize = KOPF;
const K_WERKBANK: usize = K_STIMME + Stimme::WORTE;
/// Dahinter stehen die übrigen Sänger.
const K_CHOR: usize = K_WERKBANK + Werkbank::WORTE;
/// Dahinter liest „Chor“ seine Klangbank.
const K_TRAEGER: usize = K_CHOR + kokytos_chor::WERTE;
/// So viele Werte der Leitung benutzt der Ton.
pub const LEITUNG: usize = K_TRAEGER + kokytos_traeger::WERTE;
const _: () = assert!(LEITUNG <= super::faecher::ZUSTAND_WERTE_MAX);

const RUHE: u8 = 0;
const KLINGT: u8 = 1;
const IM_AUSKLANG: u8 = 2;
/// Nur noch die Filter schwingen aus.
const IM_REST: u8 = 3;
/// Die Aufnahme ist weg: Der letzte Wert geht stetig auf null.
const IM_ABRISS: u8 = 4;

/// Um so viel (Sekunden) muss eine Note länger sein als ihre Silbe, damit der Vokal hält.
const HALT_AB_S: f32 = 0.06;
/// Ein Takt Musik sind vier Viertel zu 960 Ticks.
const TICKS_JE_TAKT: f32 = 3_840.0;
const T: f64 = TAKT as f64;
const T32: f32 = TAKT as f32;
/// So lang blendet ein Schnitt (Frames); vier Takte. Höher gelesen kürzer: Der Kopf soll hinter dem Schnitt nicht weiter
/// als so viele Frames der Aufnahme kommen, sonst klänge der nächste Schlag an.
const SCHNITT: f64 = 64.0;
/// So lang blendet ein Sprung (Frames); dreißig Takte.
const SPRUNG: f64 = 480.0;
/// So lang schließt das Tor (Frames).
const TORBLENDE: f64 = 96.0;
/// Takte, die der letzte Wert nach einem Abriss braucht.
const ABRISS_TAKTE: u8 = 16;

/// Ein Lesekopf: Stelle in der Aufnahme, Lage und Schritt seiner Blende.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Kopf {
    p: f64,
    x: f32,
    dx: f32,
}

const KEIN_KOPF: Kopf = Kopf {
    p: 0.0,
    x: 0.0,
    dx: 0.0,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kokytos {
    ziel: [f32; GLAETTER],
    fs: f32,
    c_glatt: f32,
    // Hülle
    amp: f32,
    an_x: f32,
    an_dx: f32,
    c_aus: f32,
    v_pegel: f32,
    // Zeit
    frames_je_takt: f32,
    anker_alter: u32,
    alter: u32,
    anker_lage: f64,
    /// Länge der Schleife in Takten, und wo sie beginnt (Anteil).
    takte: f32,
    anfang: f32,
    /// Weg im Schnipsel, den die Zeit verlangt (Frames der Aufnahme, in Leserichtung).
    soll: f64,
    /// Derselbe Weg, als wäre nie gestottert worden; „wiederholen“ zählt er durch.
    ohne: f64,
    /// Stottern: Zellenlänge in Takten, und wo die Zeit eingefroren ist (Schleife: Takte, sonst Weg); unter null: aus.
    stottern: f32,
    fest: f64,
    zelle: u32,
    tor: f32,
    kehle: f32,
    /// Anteil Rauschen im Träger von „Synth“.
    hauch: f32,
    /// Wie hart „Stimme“ den gesungenen Ton zieht; 0 lässt ihn, wie er gesungen ist.
    fang: f32,
    /// Halbtöne von der Lage der Aufnahme zur Taste (Spielart „Ton“ am Lesekopf). Singt der Stimmkern eine genannte Silbe:
    /// von ihrer Mitte zu der, die er annimmt ([`Self::schief`]).
    tastenweg: f32,
    // Das klingende Stück der Aufnahme
    von: u32,
    bis: u32,
    /// Welches Stück das ist: Umlauf mal 64 plus Schnipsel.
    nummer: u32,
    koepfe: [Kopf; 3],
    kennung: u32,
    saat: u32,
    /// So viele Takte springt niemand.
    schutz: u16,
    note: u8,
    spielart: u8,
    wahl: u8,
    wiedergabe: u8,
    /// Grundton (0 = C) und Leiter des Tonfangs, in der Reihenfolge des Stimmkerns.
    grundton: u8,
    leiter: u8,
    /// Vibrato (Cent), sein Tempo (Hz), Natur, „S“ und Atem (dB) und Rauheit, mal [`GESANG_STUFEN`].
    gesang: [i16; 5],
    /// Welche Stimmen „Stimme“ dazusingt (Reihenfolge des Stimmkerns, 0: keine), und wie laut sie sind (0 bis 255).
    harmonie: u8,
    harmoniepegel: u8,
    halten: u8,
    stufe: u8,
    /// Nächster Frame im Taktpuffer; 16 heißt: neuer Takt nötig.
    stelle: u8,
    rest: u8,
    /// Der klingende Kopf; 3 heißt: keiner.
    vorn: u8,
    /// Bit je Kopf: liest rückwärts.
    rueck: u8,
    leser: u8,
    rueckwaerts: bool,
    frisch: bool,
    /// Womit der Stimmkern diesen Ton singt: `STIMME`, `SYNTH` oder `CHOR`; 0: Er singt nicht. Steht ab dem ersten Takt fest,
    /// Umschalten gilt dem nächsten Ton.
    stimmart: u8,
    /// Alles gelesen: Es klingen nur noch die Blenden.
    vorbei: bool,
    /// Wie viele singen sollen (1 bis 8), ob es mehr als einer tut, und wie viele Takte die Letzten noch nachkommen.
    saenger: u8,
    chor: bool,
    nachlauf: u8,
    /// 0: Der Vokal hält, bis jemand loslässt.
    auslaut: u16,
}

const _: () = assert!(size_of::<Kokytos>() <= 240);

struct Zeit {
    /// Frames der Aufnahme je Ausgabeframe: der Lesekopf und die Zeit.
    r: f64,
    s: f64,
    /// Frames eines Takts Musik.
    frames: f64,
    lage: f64,
    /// Länge einer Schnittblende (Frames).
    schnitt: f64,
}

impl Kokytos {
    pub fn neu(fs: f32, saat: u32) -> Self {
        let fs = if fs.is_finite() {
            fs.clamp(8_000.0, 384_000.0)
        } else {
            48_000.0
        };
        Self {
            ziel: [0.0; GLAETTER],
            fs,
            c_glatt: 1.0 - (-T32 / (0.006 * fs)).exp(),
            amp: 1.0,
            an_x: 1.0,
            an_dx: 1.0,
            c_aus: 0.9,
            v_pegel: 1.0,
            frames_je_takt: 2.0 * fs,
            anker_alter: 0,
            alter: 0,
            anker_lage: 0.0,
            takte: 1.0,
            anfang: 0.0,
            soll: 0.0,
            ohne: 0.0,
            stottern: 0.0,
            fest: -1.0,
            zelle: 0,
            tor: 1.0,
            kehle: 0.0,
            hauch: 0.0,
            fang: 0.0,
            tastenweg: 0.0,
            von: 0,
            bis: 1,
            nummer: u32::MAX,
            koepfe: [KEIN_KOPF; 3],
            kennung: 0,
            saat,
            schutz: 0,
            note: 60,
            spielart: 0,
            wahl: 0,
            wiedergabe: 0,
            grundton: 0,
            leiter: 0,
            gesang: [0; 5],
            harmonie: 0,
            harmoniepegel: 0,
            halten: 0,
            stufe: RUHE,
            stelle: TAKT as u8,
            rest: 0,
            vorn: 3,
            rueck: 0,
            leser: 1,
            rueckwaerts: false,
            frisch: false,
            stimmart: 0,
            vorbei: false,
            saenger: 1,
            chor: false,
            nachlauf: 0,
            auslaut: 0,
        }
    }

    /// Ob ein neuer Ton den vorigen der Spur ablöst (Regler „Stimmen“).
    #[inline]
    pub fn einstimmig(w: &Werte) -> bool {
        w[EINSTIMMIG] >= 0.5
    }

    /// Eine Note, die ihre Silbe nennt, singt genau diese auf ihrer Tonhöhe, auch wenn die Tasten Schnipsel spielen. In der
    /// Schleife läuft die Aufnahme als Ganzes: Dort bleibt alles, wie es ist.
    #[inline]
    pub fn singe_silbe(w: &mut Werte, silbe: u8, ticks: u32) {
        if (w[SPIELART] + 0.5) as u8 != SCHLEIFE {
            w[SPIELART] = f32::from(TON);
            w[WAHL] = f32::from(silbe);
            w[NOTENLAENGE] = 1.0 + ticks as f32;
        }
    }

    /// Ob der Stimmkern singt (Wiedergabe „Stimme“ oder „Synth“): Dann braucht die Aufnahme ihre Stimmspur.
    /// „Chor“ singt mit demselben Kern.
    #[inline]
    pub fn braucht_stimme(w: &Werte) -> bool {
        w[WIEDERGABE] >= 1.5
    }

    /// Regler, die im klingenden Ton wirken. Die Werte sind auf die Tafel begrenzt. Echtzeit-fest, aber nicht je Frame.
    pub fn setze_werte(&mut self, w: &Werte) {
        self.c_aus = 10f32.powf(-3.0 * T32 / (w[AUSKLANG] * self.fs).max(T32));
        self.ziel[G_TON] = w[TONHOEHE];
        self.ziel[G_OKT] = w[FILTER].max(20.0).log2();
        self.ziel[G_K] = std::f32::consts::SQRT_2 * 0.06f32.powf(w[RESONANZ]);
        self.ziel[G_HP] = w[TIEFSCHNITT].max(10.0).log2();
        self.ziel[G_KORN] = w[KOERNUNG];
        self.ziel[G_BREITE] = w[BREITE];
        self.ziel[G_PEGEL] = 10f32.powf(w[PEGEL] / 20.0);
        self.kehle = w[KEHLE];
        self.hauch = w[HAUCH];
        self.fang = w[TONFANG].clamp(0.0, 1.0);
        self.grundton = (w[GRUNDTON] + 0.5).clamp(0.0, 11.0) as u8;
        self.leiter = (w[LEITER] + 0.5).clamp(0.0, 6.0) as u8;
        for (platz, wert) in self.gesang.iter_mut().zip(&w[GESANG..]) {
            *platz = (wert * GESANG_STUFEN).round() as i16;
        }
        self.harmonie = (w[HARMONIE] + 0.5).clamp(0.0, 7.0) as u8;
        self.harmoniepegel = (w[HARMONIEPEGEL].clamp(0.0, 1.0) * 255.0).round() as u8;
        self.tor = w[TOR];
        self.rueckwaerts = w[RUECKWAERTS] >= 0.5;
        self.saenger = (w[SAENGER] + 0.5).clamp(1.0, 8.0) as u8;
        self.wiedergabe = (w[WIEDERGABE] + 0.5).clamp(0.0, f32::from(CHOR)) as u8;
        self.stottern = STOTTERSTUFEN
            .get((w[STOTTERN] + 0.5).max(0.0) as usize)
            .copied()
            .unwrap_or(0.0) as f32;
        // Die Länge gilt am Anschlag; „von selbst“ rechnet der erste Takt aus der Aufnahme.
        if self.stufe == RUHE {
            self.takte = SCHLEIFENTAKTE
                .get((w[TAKTE] + 0.5).max(0.0) as usize)
                .copied()
                .unwrap_or(0.0) as f32;
        }
    }

    /// Schlägt den Ton an. Welche Stelle der Aufnahme er liest, entscheidet der erste Takt: Erst dort liegt sie vor.
    pub fn starte_mit(&mut self, note: u8, anschlag: u8, w: &Werte, takt: Takt) {
        *self = Self::neu(self.fs, self.saat);
        self.setze_werte(w);
        let v = f32::from(anschlag.clamp(1, 127)) / 127.0;
        self.v_pegel = (1.0 - w[ANSCHLAG]) + w[ANSCHLAG] * (v / 0.787).powf(1.4);
        // Ohne Anstieg gilt nur die Blende des Schnitts: Der Schlag bleibt, wie er aufgenommen ist.
        if w[ANSTIEG] > 0.0015 {
            self.amp = 0.0;
            self.an_x = 0.0;
            self.an_dx = (T32 / (w[ANSTIEG] * self.fs).max(T32)).min(1.0);
        }
        self.note = note.min(127);
        self.spielart = (w[SPIELART] + 0.5).clamp(0.0, 2.0) as u8;
        self.wahl = (w[WAHL] - 0.5).clamp(0.0, 63.0) as u8;
        self.halten = (w[HALTEN] + 0.5).clamp(0.0, 2.0) as u8;
        // Der gewählte Ausschnitt des Schnipsels, bis der erste Takt ihn in Frames kennt.
        self.anfang = w[BEGINN].clamp(0.0, 0.98);
        self.soll = f64::from(w[LAENGE].clamp(0.01, 1.0));
        self.nimm_tempo(takt);
        // Die Länge der Note in Takten zu sechzehn Frames; der erste Takt zieht den Rest der Silbe davon ab.
        if w[NOTENLAENGE] >= 1.0 {
            let haelt = self.halten != GANZ && self.halten != WIEDERHOLEN;
            let ticks = if haelt { w[NOTENLAENGE] - 1.0 } else { 0.0 };
            let laenge = (ticks / TICKS_JE_TAKT * self.frames_je_takt / T32) as u16;
            self.auslaut = laenge.saturating_add(1);
        }
        self.stufe = KLINGT;
        self.frisch = true;
    }

    fn nimm_tempo(&mut self, takt: Takt) {
        // Ohne Tempo gelten zwei Sekunden je Takt (120 BPM).
        self.frames_je_takt = if takt.frames > 0.0 {
            takt.frames
        } else {
            2.0 * self.fs
        };
    }

    /// Ein anderes Tempo: Die Schleife läuft von derselben Stelle im neuen Takt weiter.
    pub fn tempo(&mut self, takt: Takt) {
        self.anker_lage = self.lage(self.alter);
        self.anker_alter = self.alter;
        self.nimm_tempo(takt);
    }

    #[inline]
    fn lage(&self, alter: u32) -> f64 {
        self.anker_lage
            + f64::from(alter.wrapping_sub(self.anker_alter)) * T / f64::from(self.frames_je_takt)
    }

    /// Gate zu: Der Ton geht in den Ausklang; ein Schuss („ganz“) spielt zu Ende.
    pub fn loslassen(&mut self) {
        if self.stufe == KLINGT && self.halten != GANZ {
            self.stufe = IM_AUSKLANG;
        }
    }

    #[inline]
    pub fn ruht(&self) -> bool {
        self.stufe == RUHE
    }

    #[inline]
    pub fn gewicht(&self) -> u8 {
        let quelle = if self.stimmart > 0 {
            let stimmen = kern::harmoniestimmen(self.besetzung());
            4 + GEWICHT_JE_STIMME * (stimmen - 1) + u8::from(self.stimmart == CHOR)
        } else {
            1 + self.leser.clamp(1, 3).div_ceil(2)
        };
        quelle + u8::from(self.chor)
    }

    /// Was gerade klingt: Stelle in der Aufnahme (0 bis 1) und Schnipsel. Für die Anzeige.
    pub fn klingende_stelle(&self, gut: &Schnipselgut) -> Option<(f32, u8)> {
        let m = gut.material();
        if self.stufe == RUHE || self.frisch || self.kennung != m.kennung {
            return None;
        }
        let stelle = match self.koepfe.get(usize::from(self.vorn)) {
            Some(k) if self.stimmart == 0 => k.p,
            _ => f64::from(self.von) + self.soll,
        };
        let stelle = stelle.clamp(0.0, f64::from(m.frames));
        Some((
            (stelle / f64::from(m.frames)) as f32,
            m.schnipsel_bei(f64::from(self.von)) as u8,
        ))
    }

    /// Was der Ton gerade rechnet: Filter, Hülle, und wo er die Aufnahme liest.
    pub fn innen(&self, leitung: &[f32], gut: Option<&Schnipselgut>) -> Innen {
        let okt = leitung.get(K_KOEF + 9).copied().unwrap_or(-1.0);
        let stelle = gut.and_then(|g| self.klingende_stelle(g));
        Innen {
            filter_hz: if okt > 0.0 { okt.exp2() } else { f32::NAN },
            huelle: self.amp,
            // Die gespielte Taste; wo die Aufnahme erkannt ist, klingt sie in „Ton“ genau so hoch.
            ton_hz: 440.0 * ((f32::from(self.note) - 69.0) / 12.0).exp2(),
            // Zuletzt, ob der Stimmkern singt; 2: mit Sägen, weil der gewählte Chor noch lädt.
            eigen: stelle.map_or([f32::NAN; 3], |(wo, schnipsel)| {
                let vertreten = self.wiedergabe == CHOR && self.stimmart == SYNTH;
                let singt = u8::from(self.stimmart > 0) + u8::from(vertreten);
                [wo, f32::from(schnipsel), f32::from(singt)]
            }),
            ..Innen::NICHTS
        }
    }

    /// Ein Frame. Gerechnet wird alle sechzehn Frames, dazwischen nur aus dem Taktpuffer gegeben.
    #[inline]
    pub fn naechstes_stereo(
        &mut self,
        leitung: &mut [f32],
        gut: Option<&Schnipselgut>,
    ) -> (f32, f32) {
        if usize::from(self.stelle) >= TAKT {
            if self.stufe == RUHE {
                return (0.0, 0.0);
            }
            if !self.takt(leitung, gut) {
                self.stufe = RUHE;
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

    /// Ein Kontrolltakt. `false`: Es liegt keine Aufnahme auf der Spur, oder die Leitung ist zu kurz.
    fn takt(&mut self, leitung: &mut [f32], gut: Option<&Schnipselgut>) -> bool {
        let Some((k, rest)) = leitung
            .split_at_mut_checked(KOPF)
            .and_then(|(k, s)| Some((<&mut [f32; KOPF]>::try_from(k).ok()?, s)))
        else {
            return false;
        };
        let Some((singplatz, rest)) = rest.split_at_mut_checked(K_CHOR - KOPF) else {
            return false;
        };
        let Some((chorplatz, leser)) = rest
            .split_at_mut_checked(K_TRAEGER - K_CHOR)
            .and_then(|(c, l)| Some((c, l.first_chunk_mut::<{ kokytos_traeger::WERTE }>()?)))
        else {
            return false;
        };
        let gut = gut.filter(|g| self.frisch || g.material().kennung == self.kennung);
        let Some(gut) = gut else {
            return !self.frisch && self.reisse_ab(k);
        };
        if self.stufe == IM_ABRISS {
            return self.reisse_ab(k);
        }
        let m = gut.material();
        if self.frisch {
            *k = [0.0; KOPF];
            k[K_IST..K_IST + GLAETTER].copy_from_slice(&self.ziel);
            k[K_KOEF + 9] = -1.0; // noch keine Koeffizienten
            k[K_KORN] = 1.0;
            self.richte_ein(gut, singplatz);
        }
        self.gleite(k);
        let mut ein = [[0.0f32; 2]; TAKT];
        match gut.stimme() {
            Some(stimme) if self.stimmart > 0 => {
                self.singe(k, singplatz, leser, m, stimme, &mut ein);
            }
            _ => self.lies(k, m, &mut ein),
        }
        if self.saenger > 1 || self.chor {
            self.besetze(chorplatz, &mut ein);
        }
        self.frisch = false;
        if self.vorbei && self.stufe < IM_REST && self.leser == 0 {
            if self.chor && self.nachlauf > 0 {
                self.nachlauf -= 1; // die Letzten im Chor singen noch zu Ende
            } else {
                self.stufe = IM_REST;
                self.rest = REST_TAKTE;
            }
        }
        self.forme(k, m.pegel, ein);
        self.alter = self.alter.wrapping_add(1);
        if self.stufe == IM_REST {
            self.rest = self.rest.saturating_sub(1);
            if self.rest == 0 {
                // Der letzte Puffer endet bei null; der Platz ist danach frei.
                self.stufe = RUHE;
            }
        }
        true
    }

    /// Die Aufnahme ist gewechselt oder weg: Der letzte Wert geht in fünf Millisekunden auf null.
    #[cold]
    fn reisse_ab(&mut self, k: &mut [f32; KOPF]) -> bool {
        if self.stufe != IM_ABRISS {
            self.stufe = IM_ABRISS;
            self.rest = ABRISS_TAKTE;
        }
        let letzt = [k[K_LETZT], k[K_LETZT + 1]];
        let dauer = f32::from(ABRISS_TAKTE) * T32;
        for i in 0..TAKT {
            let g = glatt((f32::from(self.rest) * T32 - 1.0 - i as f32) / dauer);
            k[K_PUFFER + 2 * i] = letzt[0] * g;
            k[K_PUFFER + 2 * i + 1] = letzt[1] * g;
        }
        self.rest = self.rest.saturating_sub(1);
        if self.rest == 0 {
            self.stufe = RUHE;
        }
        true
    }

    /// Der erste Takt kennt die Aufnahme: Welches Stück liest der Ton, und in welcher Tonhöhe.
    fn richte_ein(&mut self, gut: &Schnipselgut, singplatz: &mut [f32]) {
        let m = gut.material();
        self.kennung = m.kennung;
        let alle = m.schnipsel();
        let anzahl = alle.len().max(1);
        let taste = (i32::from(self.note) - i32::from(ERSTE_TASTE)).rem_euclid(anzahl as i32);
        let nr = if self.spielart == TON {
            usize::from(self.wahl).min(anzahl - 1)
        } else {
            taste as usize
        };
        let Some(s) = alle.get(nr) else {
            self.vorbei = true;
            return;
        };
        if self.spielart == SCHLEIFE {
            self.anfang = (f64::from(s.anfang) / f64::from(m.frames.max(1))) as f32;
            if self.takte <= 0.0 {
                self.takte = von_selbst(
                    f64::from(m.frames) / m.rate * f64::from(self.fs),
                    f64::from(self.frames_je_takt),
                ) as f32;
            }
        } else {
            if self.spielart == TON {
                self.v_pegel *= s.ausgleich;
            }
            let lang = f64::from(s.ende - s.anfang);
            let ab = f64::from(self.anfang) * lang;
            let bis = ab + self.soll * (lang - ab);
            self.von = s.anfang + ab as u32;
            self.bis = (s.anfang + bis.ceil() as u32).clamp(self.von + 1, s.ende.max(self.von + 1));
        }
        (self.soll, self.ohne) = (0.0, 0.0);
        // Ohne erkannten Ton gilt das eingestrichene C als Lage der Aufnahme.
        let ursprung = if s.ton > 0.0 { s.ton } else { 60.0 };
        let schleife = self.spielart == SCHLEIFE;
        let singt = self.wiedergabe >= STIMME && !schleife && !self.rueckwaerts;
        let gesang = gut.stimme().filter(|_| singt);
        let singt = gesang.is_some();
        if self.spielart == TON && !singt {
            self.tastenweg = f32::from(self.note) - ursprung;
        }
        if !schleife {
            // An den Rändern der Aufnahme blendet der Ton noch innerhalb aus; dahinter beginnt sie im Kreis von vorn.
            let r = self.zeit(m, self.ziel[G_TON] + self.tastenweg).r;
            let rand = (SCHNITT + T * r).min(0.25 * f64::from(self.bis - self.von)) as u32;
            self.bis = self
                .bis
                .min(m.frames.saturating_sub(rand))
                .max(self.von + 1);
            if self.rueckwaerts {
                self.von = self.von.max(rand).min(self.bis - 1);
            }
        }
        if let Some(gesang) = gesang {
            // „Ton“ singt die Taste. Schnipsel singen, wie sie aufgenommen sind; der Synth hält ihren erkannten Ton.
            let note = if self.spielart == TON {
                self.note
            } else if self.wiedergabe >= SYNTH {
                // Der Chor genauso.
                ursprung.round().clamp(0.0, 127.0) as u8
            } else {
                60
            };
            self.beginne_gesang(m.rate, note, &gesang.spur, singplatz);
        }
    }

    /// Die Sänger neben dem ersten, solange einer davon klingt.
    fn besetze(&mut self, platz: &mut [f32], x: &mut [[f32; 2]; TAKT]) {
        let Some(platz) = platz.first_chunk_mut::<{ kokytos_chor::WERTE }>() else {
            return;
        };
        if !self.chor {
            self.nachlauf = kokytos_chor::beginne(platz, self.fs, self.saat, self.alter == 0);
        }
        self.chor = kokytos_chor::takt(platz, self.alter, self.saenger, self.c_glatt, x);
    }

    /// Glätter einen Takt weiter.
    fn gleite(&mut self, k: &mut [f32; KOPF]) {
        for i in 0..GLAETTER {
            let z = &mut k[K_IST + i];
            let d = self.ziel[i] - *z;
            *z = if d.abs() <= 1.0e-6 * self.ziel[i].abs().max(1.0e-3) {
                self.ziel[i]
            } else {
                *z + self.c_glatt * d
            };
        }
    }

    /// Die Leseköpfe einen Takt weiter.
    fn lies(&mut self, k: &[f32; KOPF], m: &Material, ein: &mut [[f32; 2]; TAKT]) {
        let zeit = self.zeit(m, k[K_IST + G_TON] + self.tastenweg);
        if !self.vorbei {
            self.fuehre(m, &zeit);
        }
        self.leser = 0;
        for i in 0..self.koepfe.len() {
            let kopf = &mut self.koepfe[i];
            if kopf.x <= 0.0 && kopf.dx <= 0.0 {
                continue;
            }
            let g0 = glatt(kopf.x);
            kopf.x += kopf.dx;
            let g1 = glatt(kopf.x);
            let schritt = if self.rueck & (1 << i) != 0 {
                -zeit.r
            } else {
                zeit.r
            };
            m.lies(kopf.p, schritt, [g0, g1], ein);
            kopf.p += schritt * T;
            if kopf.dx > 0.0 && kopf.x >= 1.0 {
                (kopf.x, kopf.dx) = (1.0, 0.0);
            } else if kopf.x <= 0.0 {
                (kopf.x, kopf.dx) = (0.0, 0.0);
            }
            self.leser += 1;
        }
        self.schutz = self.schutz.saturating_sub(1);
    }

    /// Wie schnell der Lesekopf und wie schnell die Zeit in diesem Takt laufen.
    fn zeit(&self, m: &Material, ton: f32) -> Zeit {
        let frames = f64::from(self.frames_je_takt);
        let grund = m.rate / f64::from(self.fs);
        let faktor = f64::from((ton * (1.0 / 12.0)).exp2());
        let schleife = self.spielart == SCHLEIFE;
        let zeit = if schleife {
            f64::from(m.frames) / (f64::from(self.takte) * frames).max(1.0)
        } else {
            grund
        };
        let r = if self.wiedergabe == BAND { zeit } else { grund } * faktor;
        let r = r.clamp(1.0e-3, SCHRITT_MAX);
        Zeit {
            r,
            // Wie auf Band: Mit der Tonhöhe läuft auch die Zeit.
            s: if self.wiedergabe == BAND && !schleife {
                r
            } else {
                zeit
            },
            frames,
            lage: self.lage(self.alter.wrapping_add(1)),
            schnitt: (SCHNITT / r.max(1.0)).max(T),
        }
    }

    /// Zeit, Schnitte, Stottern, Tor und Sprünge eines Takts.
    fn fuehre(&mut self, m: &Material, z: &Zeit) {
        let schleife = self.spielart == SCHLEIFE;
        let zellen = f64::from(self.stottern);
        let mut in_zelle = f64::INFINITY;
        let mut zelle = 0u32;
        if zellen > 0.0 {
            let c = (z.lage / zellen + 1.0e-9).floor();
            in_zelle = ((z.lage - c * zellen) * z.frames).max(0.0);
            zelle = c as u32 + 1;
            if self.fest < 0.0 {
                // Eben eingeschaltet: Die laufende Zelle spielt zu Ende, die nächste beginnt wieder an ihrem Anfang.
                self.fest = if schleife {
                    c * zellen
                } else {
                    (self.soll + z.s * T - z.s * in_zelle).max(0.0)
                };
                self.zelle = zelle;
            }
        } else if self.fest >= 0.0 {
            self.fest = -1.0;
        }
        let zelle_neu = zelle != self.zelle;
        self.zelle = zelle;

        // Wo die Zeit am Taktende steht, und wie lange (Frames) dieses Stück schon läuft.
        let (weg, seit, nummer, einmal_um);
        if schleife {
            let takte = f64::from(self.takte);
            let lage = if zellen > 0.0 {
                self.fest + in_zelle / z.frames
            } else {
                z.lage
            };
            let lauf = f64::from(self.anfang) + lage / takte;
            let q = lauf.fract() * f64::from(m.frames);
            let nr = m.schnipsel_bei(q);
            let Some(s) = m.schnipsel().get(nr) else {
                self.vorbei = true;
                return;
            };
            (self.von, self.bis) = (s.anfang, s.ende);
            weg = q - f64::from(s.anfang);
            seit = weg / z.s;
            nummer = (lauf as u32).wrapping_mul(64).wrapping_add(nr as u32);
            einmal_um = z.lage >= takte;
        } else {
            let lang = f64::from(self.bis - self.von);
            // Takt für Takt gezählt: So stimmt der Weg auch nach einem Tempowechsel und einer Fahrt an der Tonhöhe.
            self.ohne += z.s * T;
            self.soll = if zelle_neu && zellen > 0.0 {
                self.fest + z.s * in_zelle
            } else if zelle_neu && self.halten == WIEDERHOLEN {
                // Wieder aus: weiter an der Stelle, an der die Zeit ohne Stottern stünde.
                self.ohne % lang
            } else if zelle_neu {
                self.ohne.min(lang)
            } else {
                self.soll + z.s * T
            };
            let mut umlauf = self.nummer.wrapping_add(u32::from(self.frisch));
            if self.halten == WIEDERHOLEN && self.soll >= lang {
                self.soll = (self.soll - lang) % lang;
                umlauf = umlauf.wrapping_add(1);
            }
            weg = self.soll;
            seit = weg / z.s;
            nummer = umlauf;
            einmal_um = self.ohne >= lang;
        }
        let lang = f64::from(self.bis - self.von);
        let neu = zelle_neu || nummer != self.nummer || self.frisch;
        self.nummer = nummer;

        // Ende: ein Schuss nach einem Durchlauf, sonst jeder Schnipsel, der nicht wiederholt wird.
        let endet = if schleife || zellen > 0.0 {
            self.halten == GANZ && einmal_um
        } else {
            weg >= lang
        };
        if endet {
            // Ausgeblendet wird genau hinter dem Ende, auch wenn es mitten im Takt liegt.
            let vorbei = if schleife {
                (z.lage - f64::from(self.takte)) * z.frames
            } else {
                (weg - lang) / z.s
            };
            self.blende_aus(z.schnitt, vorbei.clamp(0.0, T));
            self.vorbei = true;
            return;
        }
        if neu {
            // Der neue Kopf steht am Taktanfang so weit vor dem Schnitt, dass er ihn auf den Punkt trifft.
            let seit = seit.min(in_zelle).min(T);
            self.blende_aus(z.schnitt, T);
            // Am Anfang der Aufnahme sitzt der Schlag oft auf dem ersten Frame: Dort blendet der Ton in einem Takt ein.
            let ein = if self.frisch && self.von == 0 && !self.rueckwaerts {
                T
            } else {
                z.schnitt
            };
            self.beginne(weg - z.s * seit + z.r * (seit - T), ein);
            // Die ersten 45 ms der Aufnahme spielt der Kopf am Stück.
            let schneller = (z.r * f64::from(self.fs) / m.rate).max(1.0);
            self.schutz = (0.045 * f64::from(self.fs) / (T * schneller)) as u16;
            return;
        }
        // Das Tor schließt nach einem Teil der Zelle, in der Schleife sonst nach einem Teil des Schnipsels.
        if self.tor < 0.995 {
            let anteil = if zellen > 0.0 {
                in_zelle / (zellen * z.frames)
            } else if schleife {
                weg / lang
            } else {
                0.0
            };
            if anteil >= f64::from(self.tor) {
                self.blende_aus(TORBLENDE, T);
                self.vorn = 3;
                return;
            }
        }
        if zellen > 0.0 && weg >= lang {
            self.blende_aus(z.schnitt, T); // der Schnipsel ist kürzer als die Zelle
            self.vorn = 3;
            return;
        }
        self.springe(m, z, weg - z.s * T, lang);
    }

    /// Läuft der Lesekopf der Zeit davon oder hinterher, springt er um eine Welle zurück oder vor.
    fn springe(&mut self, m: &Material, z: &Zeit, soll: f64, lang: f64) {
        let i = usize::from(self.vorn);
        let Some(kopf) = self.koepfe.get(i).copied() else {
            return;
        };
        if self.schutz > 0 || kopf.x < 1.0 || (z.r - z.s).abs() < 1.0e-9 {
            return;
        }
        let rueck = self.rueck & (1 << i) != 0;
        let weg = if rueck {
            f64::from(self.bis) - kopf.p
        } else {
            kopf.p - f64::from(self.von)
        };
        let richtung = if rueck { -1.0 } else { 1.0 };
        let voraus = weg - soll;
        let bleibt = (lang - soll) / z.s;
        let weite = |halb: f64| {
            let [links, rechts] = m.marke(kopf.p + richtung * halb * z.r);
            if (voraus > 0.0) == rueck {
                rechts
            } else {
                links
            }
        };
        // Je weiter Kopf und Zeit auseinanderlaufen, desto kürzer die Blende: Sonst käme der Kopf nie nach.
        let v = weite(0.5 * SPRUNG);
        let dauer = (0.8 * v / (z.r - z.s).abs() / T).floor() * T;
        let dauer = dauer.clamp(SCHNITT, SPRUNG);
        let v = weite(0.5 * dauer);
        let ziel = if voraus > 0.0 {
            // Am Ende des Schnipsels darf der Kopf nicht in den nächsten Schlag laufen.
            let am_ende = weg + z.r * (dauer + T) >= lang;
            let faellig = voraus >= 0.5 * v && weg - v >= 0.02 * m.rate;
            (bleibt > dauer + SCHNITT && (faellig || (am_ende && weg >= v))).then_some(weg - v)
        } else {
            (-voraus >= 0.5 * v && weg + v + dauer * z.r <= lang).then_some(weg + v)
        };
        match ziel {
            Some(ziel) if v > 0.0 => {
                self.blende_aus(dauer, T);
                self.beginne(ziel, dauer);
                self.schutz = (dauer / T) as u16;
            }
            _ if voraus > 0.0 && weg + z.r * (SCHNITT + T) >= lang && bleibt > SCHNITT + T => {
                self.blende_aus(SCHNITT, T);
                self.vorn = 3;
            }
            _ => {}
        }
    }

    /// Alle klingenden Köpfe blenden über `dauer` Frames aus; am Ende dieses Takts sind `davon` Frames vergangen.
    fn blende_aus(&mut self, dauer: f64, davon: f64) {
        let dx = (T / dauer) as f32;
        for kopf in &mut self.koepfe {
            if kopf.x > 0.0 || kopf.dx > 0.0 {
                kopf.x = kopf.x.min(1.0) + dx - (davon / dauer) as f32;
                kopf.dx = -dx;
            }
        }
    }

    /// Ein neuer Kopf setzt `weg` Frames hinter dem Anfang des Stücks an (rückwärts: vor seinem Ende) und blendet ein.
    fn beginne(&mut self, weg: f64, dauer: f64) {
        let leer = |k: &Kopf| k.x <= 0.0 && k.dx <= 0.0;
        // Ein freier Platz ist immer da; sonst weicht der leiseste.
        let i = self
            .koepfe
            .iter()
            .position(leer)
            .or_else(|| (0..3).min_by(|a, b| self.koepfe[*a].x.total_cmp(&self.koepfe[*b].x)))
            .unwrap_or(0);
        let bit = 1u8 << i;
        let p = if self.rueckwaerts {
            self.rueck |= bit;
            f64::from(self.bis) - weg
        } else {
            self.rueck &= !bit;
            f64::from(self.von) + weg
        };
        self.koepfe[i] = Kopf {
            p,
            x: 0.0,
            dx: (T / dauer) as f32,
        };
        self.vorn = i as u8;
    }

    /// Ziel, Härte, Grundton und Leiter des Tonfangs für den Stimmkern. „Ton“ singt immer die Taste, ein Schnipsel
    /// geht erst mit „Tonfang“ über null auf die Leiter; auf null rechnet der Kern wie ohne den Regler.
    #[inline]
    fn tonfang(&self) -> [f32; 4] {
        let fang = if self.stimmart >= SYNTH {
            0.0
        } else {
            self.fang
        };
        let (ziel, hart) = if self.spielart == TON {
            (1.0, 0.4 + 0.6 * fang)
        } else if fang > 0.0 {
            (0.0, fang)
        } else {
            (3.0, 0.4)
        };
        // Der Kern verschiebt nach dem Tonfang um „Tonhöhe“. Der Grundton geht denselben Weg zurück: Dann liegt, was
        // klingt, in der gewählten Leiter.
        let grund = (f32::from(self.grundton) - self.ziel[G_TON].round()).rem_euclid(12.0);
        [ziel, hart, grund, f32::from(self.leiter)]
    }

    /// Was die eigene Mitte einer genannten Silbe auf ihre Taste rückt (Halbtöne): so viel, wie der Kern bei der Härte `fang` vom
    /// Wandern des Tons stehen lässt. Ohne genannte Silbe 0, und bei „Synth“ und „Chor“ auch: Dort singt die Taste selbst, von der
    /// Aufnahme kommt nur der Mund. Mit der Korrektur läge der Ton bis zu 0,3 Halbtöne daneben.
    #[inline]
    fn schief(&self, fang: f32) -> f32 {
        if self.stimmart >= SYNTH {
            return 0.0;
        }
        let [_, _, natur, _, _] = self.gesang;
        self.tastenweg * (1.0 - fang * fang) * f32::from(natur) / GESANG_STUFEN
    }

    /// Welche Harmonie der Stimmkern singt. Bei „Synth“ keine: Dort rechnet er Körner nur für die Leitstimme. „Chor“
    /// ebenso.
    #[inline]
    fn besetzung(&self) -> u8 {
        if self.stimmart >= SYNTH {
            0
        } else {
            self.harmonie
        }
    }

    /// „Natur“ nimmt beides, was die Stimme von selbst schwankt, das langsame Wandern und das Vibrato der Aufnahme.
    #[inline]
    fn gesang(&self) -> [(usize, f32); 8] {
        let [vibrato, tempo, natur, atem, rau] = self.gesang.map(|x| f32::from(x) / GESANG_STUFEN);
        let atem = if self.stimmart == CHOR {
            atem + CHOR_MITLAUT_DB
        } else {
            atem
        };
        [
            (kern::VIBRATO, vibrato),
            (kern::VIBRATO_HZ, tempo),
            (kern::DRIFT, natur),
            (kern::VIBRATO_ALT, natur),
            (kern::ATEM, atem),
            (kern::RAUHEIT, rau),
            (kern::HARMONIE, f32::from(self.besetzung())),
            (kern::HARMONIEPEGEL, f32::from(self.harmoniepegel) / 255.0),
        ]
    }

    /// Der Stimmkern übernimmt den Ton.
    fn beginne_gesang(&mut self, rate: f64, note: u8, spur: &Stimmspur, platz: &mut [f32]) {
        let Some((kopf, werkbank)) = platz.split_at_mut_checked(Stimme::WORTE) else {
            return;
        };
        let (Ok(kopf), Some(werkbank)) = (
            <&mut [f32; Stimme::WORTE]>::try_from(kopf),
            Werkbank::in_leitung(werkbank),
        ) else {
            return;
        };
        *werkbank = Werkbank::LEER;
        // Fehlt die Bank noch, spricht dieser Ton bis zu seinem Ende mit den Sägen des Synths.
        self.stimmart = if self.wiedergabe == CHOR && !kokytos_traeger::bereit() {
            SYNTH
        } else {
            self.wiedergabe
        };
        let je = f64::from(self.fs) / rate;
        let mut werte = kern::vorgaben();
        let [ziel, fang, grund, leiter] = self.tonfang();
        werte[kern::ZIEL] = ziel;
        werte[kern::TONFANG] = fang;
        werte[kern::GRUNDTON] = grund;
        werte[kern::TONLEITER] = leiter;
        for (platz, wert) in self.gesang() {
            werte[platz] = wert;
        }
        if self.stimmart >= SYNTH {
            werte[kern::ART] = 1.0;
            werte[kern::TRAEGER] = self.hauch;
        }
        werte[kern::KOPF] = self.kehle;
        werte[kern::HALTEN] = match self.halten {
            GANZ => 0.0,
            WIEDERHOLEN => 2.0,
            _ => 1.0,
        };
        werte[kern::STREUUNG] = 0.0;
        werte[kern::ANSTIEG] = 0.001;
        werte[kern::NACHLAUF] = 4.0;
        let mut stimme = Stimme::neu(self.fs, self.saat);
        let (von, bis) = (
            (f64::from(self.von) * je) as i32,
            (f64::from(self.bis) * je) as i32,
        );
        stimme.setze_bereich(von, bis);
        // Eine Note, die ihre Silbe nennt, trägt hier ihre Länge.
        let genannt = self.auslaut > 0;
        if genannt {
            let (davor, danach) = spur.haltestelle(von, bis);
            let laenge = i32::from(self.auslaut - 1) * TAKT as i32;
            // Kaum länger als gesungen, hielte er nur für einen Augenblick an: Dann singt er durch.
            let haelt = laenge - davor - danach >= (HALT_AB_S * self.fs) as i32;
            self.auslaut = match laenge {
                0 => 0,
                // Länger, als er zählt (gut zwanzig Sekunden): Der Vokal hält, bis die Taste losgelassen wird.
                _ if haelt && self.auslaut == u16::MAX => 0,
                _ if haelt => u16::try_from((laenge - danach) / TAKT as i32).unwrap_or(u16::MAX),
                _ => 1,
            };
            // Endet die Note vor ihrer Silbe, zählt nur, was von ihr klingt.
            let klingt_bis = if haelt || laenge == 0 {
                bis
            } else {
                bis.min(von + laenge)
            };
            self.tastenweg = -spur.schieflage(von, klingt_bis, haelt);
        }
        werte[kern::TONHOEHE] = self.ziel[G_TON] + self.schief(fang);
        stimme.starte_mit(note, 100, &werte);
        // Der Chor endet mit seiner Silbe, auch wenn für diesen Ton noch der Synth einspringt, und jede Note mit der, die sie
        // nennt. Sonst spricht „Synth“ weiter bis ans Ende der Aufnahme: So klingen alte Stücke.
        if self.wiedergabe == CHOR || genannt {
            stimme.begrenze_vocoder();
        }
        stimme.lege_ab(kopf);
    }

    /// Der Stimmkern einen Takt weiter; er rechnet zwei Takte auf einmal.
    fn singe(
        &mut self,
        k: &[f32; KOPF],
        platz: &mut [f32],
        leser: &mut [f32; kokytos_traeger::WERTE],
        m: &Material,
        gut: &Stimmgut,
        ein: &mut [[f32; 2]; TAKT],
    ) {
        self.leser = 0;
        if self.vorbei {
            return;
        }
        let Some((kopf, werkbank)) = platz.split_at_mut_checked(Stimme::WORTE) else {
            self.vorbei = true;
            return;
        };
        let (Ok(kopf), Some(werkbank)) = (
            <&mut [f32; Stimme::WORTE]>::try_from(kopf),
            Werkbank::in_leitung(werkbank),
        ) else {
            self.vorbei = true;
            return;
        };
        let zweite = (self.alter & 1) as usize;
        if zweite == 0 {
            let mut stimme = Stimme::hole(kopf);
            if stimme.ruht() {
                self.vorbei = true;
                return;
            }
            let [ziel, fang, grund, leiter] = self.tonfang();
            stimme.setze_regler(kern::ZIEL, ziel);
            stimme.setze_regler(kern::TONFANG, fang);
            stimme.setze_regler(kern::GRUNDTON, grund);
            stimme.setze_regler(kern::TONLEITER, leiter);
            for (platz, wert) in self.gesang() {
                stimme.setze_regler(platz, wert);
            }
            stimme.setze_regler(kern::KOPF, self.kehle);
            stimme.setze_regler(kern::TRAEGER, self.hauch);
            stimme.setze_regler(kern::TONHOEHE, k[K_IST + G_TON] + self.schief(fang));
            // Der Kern stottert in Sechzehnteln seines Viertels: Ein passend gewähltes Viertel gibt jede Zelle.
            let zelle = self.stottern * self.frames_je_takt;
            stimme.setze_regler(kern::STOTTERN, if zelle > 0.0 { 3.0 } else { 0.0 });
            stimme.setze_viertel(4.0 * zelle);
            stimme.setze_regler(kern::TORLAENGE, self.tor);
            if self.stimmart == CHOR {
                let ton = stimme.traegerton(werkbank);
                if self.frisch {
                    kokytos_traeger::beginne(leser, ton, self.saat);
                }
                kokytos_traeger::schritt(leser, ton, self.fs, &mut werkbank.traeger);
            }
            if self.stufe == IM_AUSKLANG {
                stimme.loslassen();
            }
            if self.auslaut > 0 && self.alter >= u32::from(self.auslaut) {
                stimme.setze_regler(kern::HALTEN, 0.0);
            }
            let _ = stimme.naechster_block(werkbank, &gut.spur, &gut.tafeln);
            stimme.lege_ab(kopf);
        }
        // Zurück auf die Skala der 16-Bit-Aufnahme, die `forme` erwartet.
        let skala = 1.0 / m.pegel.max(1.0e-12);
        let (l, r) = werkbank.block();
        for (i, x) in ein.iter_mut().enumerate() {
            *x = [l[zweite * TAKT + i] * skala, r[zweite * TAKT + i] * skala];
        }
        self.leser = 1;
        self.soll += m.rate / f64::from(self.fs) * T;
    }

    /// Körnung, Filter, Breite, Hülle und Pegel; schreibt den Taktpuffer.
    fn forme(&mut self, k: &mut [f32; KOPF], skala: f32, mut x: [[f32; 2]; TAKT]) {
        self.koerne(k, &mut x);
        self.filtere(k, &mut x);
        // Breite: unter eins schmaler, darüber wachsen nur die Seiten über 130 Hz, der Bass bleibt in der Mitte.
        let breite = k[K_IST + G_BREITE];
        if breite != 1.0 {
            let w = std::f32::consts::TAU * 130.0 / self.fs;
            let c = w / (1.0 + 0.5 * w);
            let (schmal, mehr) = (breite.min(1.0), (breite - 1.0).max(0.0));
            let mut tief = k[K_SEITE];
            for f in &mut x {
                let (m, s) = (0.5 * (f[0] + f[1]), 0.5 * (f[0] - f[1]));
                tief += c * (s - tief);
                let s = s * schmal + mehr * (s - tief);
                *f = [m + s, m - s];
            }
            k[K_SEITE] = ohne_rest(tief);
        }
        let hoehe = self.huelle();
        let rest = if self.stufe == IM_REST {
            f32::from(self.rest.saturating_sub(1)) / f32::from(REST_TAKTE)
        } else {
            1.0
        };
        let niveau = skala * k[K_IST + G_PEGEL] * self.v_pegel * hoehe * rest;
        // Ohne Anstieg steht der Pegel vom ersten Frame an.
        let mut g = if self.alter == 0 && hoehe >= 1.0 {
            niveau
        } else {
            k[K_NIVEAU]
        };
        let dg = (niveau - g) * (1.0 / T32);
        k[K_NIVEAU] = niveau;
        let mut summe = 0.0f32;
        for (p, f) in k[K_PUFFER..KOPF].as_chunks_mut::<2>().0.iter_mut().zip(&x) {
            g += dg;
            *p = [f[0] * g, f[1] * g];
            summe += p[0] + p[1];
        }
        k[K_LETZT] = k[KOPF - 2];
        k[K_LETZT + 1] = k[KOPF - 1];
        // Ein ungültiger Zustand endet still, statt weiterzuwandern.
        if !summe.is_finite() {
            *k = [0.0; KOPF];
            self.stufe = RUHE;
        }
    }

    /// Die Hülle einen Takt weiter; der Wert am Taktende.
    fn huelle(&mut self) -> f32 {
        if self.an_x < 1.0 {
            self.an_x = (self.an_x + self.an_dx).min(1.0);
        }
        if self.stufe == IM_AUSKLANG {
            self.amp *= self.c_aus;
            if self.amp < HUELLE_ENDE {
                self.amp = 0.0;
                self.stufe = IM_REST;
                self.rest = REST_TAKTE;
            }
        } else if self.stufe == KLINGT {
            self.amp = glatt(self.an_x);
        }
        self.amp
    }

    /// Körnung: weniger Stützstellen und gröbere Stufen, von null an stetig dazugemischt.
    fn koerne(&self, k: &mut [f32; KOPF], x: &mut [[f32; 2]; TAKT]) {
        let staerke = k[K_IST + G_KORN];
        if staerke <= 0.0005 {
            k[K_KORN] = 1.0;
            return;
        }
        let je = 1.0 / (1.0 + 15.0 * staerke * staerke * (self.fs * (1.0 / 48_000.0)));
        let stufe = (staerke * 10.0).exp2();
        let misch = (staerke * 10.0).min(1.0);
        let (mut phase, mut halt) = (k[K_KORN], [k[K_KORN + 1], k[K_KORN + 2]]);
        for f in x {
            phase += je;
            if phase >= 1.0 {
                phase -= 1.0;
                halt = f.map(|v| (v / stufe).round() * stufe);
            }
            for i in 0..2 {
                f[i] += misch * (halt[i] - f[i]);
            }
        }
        (k[K_KORN], k[K_KORN + 1], k[K_KORN + 2]) = (phase, halt[0], halt[1]);
    }

    /// Hochpass (zwei Pole) und Tiefpass (vier Pole, zwei davon mit Resonanz). Ganz offen sind beide draußen: Dann ist
    /// das Ergebnis die Aufnahme selbst.
    fn filtere(&self, k: &mut [f32; KOPF], x: &mut [[f32; 2]; TAKT]) {
        let (okt, res, hp) = (k[K_IST + G_OKT], k[K_IST + G_K], k[K_IST + G_HP]);
        // Von 20 kHz auf 17 kHz blendet der Tiefpass ein, von 20 Hz auf 28 Hz der Hochpass.
        let tief = ((14.285 - okt) * 4.0).clamp(0.0, 1.0);
        let hoch = ((hp - 4.33) * 2.0).clamp(0.0, 1.0);
        if tief <= 0.0 && hoch <= 0.0 {
            k[K_FILTER..K_FILTER + 12].fill(0.0);
            k[K_KOEF + 9] = -1.0;
            return;
        }
        let frisch = k[K_KOEF + 9] < 0.0;
        let fs = self.fs;
        let grenze = |okt: f32| {
            (std::f32::consts::PI * okt.clamp(4.0, 14.3).exp2().min(0.45 * fs) / fs).tan()
        };
        let mut a = [0.0f32; 9];
        a.copy_from_slice(&k[K_KOEF..K_KOEF + 9]);
        let mut ziel = a;
        if frisch || okt != k[K_KOEF + 9] || res != k[K_KOEF + 10] {
            let g = grenze(okt);
            ziel[..3].copy_from_slice(&svf_koeff(g, res));
            ziel[3..6].copy_from_slice(&svf_koeff(g, std::f32::consts::SQRT_2));
            k[K_KOEF + 9] = okt.max(0.0);
            k[K_KOEF + 10] = res;
        }
        if frisch || hp != k[K_KOEF + 11] {
            ziel[6..].copy_from_slice(&svf_koeff(grenze(hp), std::f32::consts::SQRT_2));
            k[K_KOEF + 11] = hp;
        }
        if frisch {
            a = ziel;
        }
        k[K_KOEF..K_KOEF + 9].copy_from_slice(&ziel);
        let d: [f32; 9] = std::array::from_fn(|i| (ziel[i] - a[i]) * (1.0 / T32));
        let mut z = [0.0f32; 12];
        z.copy_from_slice(&k[K_FILTER..K_FILTER + 12]);
        // Mehr Resonanz macht die Mitte leiser, damit die Spitze nicht davonläuft.
        let zahm = 1.0 / (1.0 + 0.25 * (std::f32::consts::SQRT_2 / res.max(0.05) - 1.0)).sqrt();
        for f in x {
            for (a, d) in a.iter_mut().zip(&d) {
                *a += d;
            }
            for (s, f) in f.iter_mut().enumerate() {
                let trocken = *f;
                let (b, l) = svf(&mut z, s, trocken, [a[6], a[7], a[8]]);
                let y = trocken - hoch * (std::f32::consts::SQRT_2 * b + l);
                let (_, l) = svf(&mut z, 4 + s, y, [a[0], a[1], a[2]]);
                let (_, l) = svf(&mut z, 8 + s, l, [a[3], a[4], a[5]]);
                *f = y + tief * (zahm * l - y);
            }
        }
        for v in &mut z {
            if v.abs() < 1.0e-12 {
                *v = 0.0;
            }
        }
        k[K_FILTER..K_FILTER + 12].copy_from_slice(&z);
    }
}

/// Ein Schritt des Zustandsfilters (Trapezregel) einer Seite; `ab` ist der Platz seines ersten Zustands, der zweite liegt
/// zwei dahinter. Gibt Bandpass und Tiefpass.
#[inline(always)]
fn svf(z: &mut [f32; 12], ab: usize, x: f32, a: [f32; 3]) -> (f32, f32) {
    let (z1, z2) = (z[ab], z[ab + 2]);
    let v3 = x - z2;
    let v1 = a[0] * z1 + a[1] * v3;
    let v2 = z2 + a[1] * z1 + a[2] * v3;
    z[ab] = 2.0 * v1 - z1;
    z[ab + 2] = 2.0 * v2 - z2;
    (v1, v2)
}

/// „Takte: von selbst“: die Länge, bei der eine Aufnahme von `frames` Ausgabeframes am wenigsten gedehnt wird.
pub fn von_selbst(frames: f64, frames_je_takt: f64) -> f64 {
    let takte = (frames / frames_je_takt.max(1.0)).max(1.0e-6);
    let mut beste = SCHLEIFENTAKTE[1];
    for t in &SCHLEIFENTAKTE[1..] {
        if (takte / t).log2().abs() < (takte / beste).log2().abs() {
            beste = *t;
        }
    }
    beste
}
