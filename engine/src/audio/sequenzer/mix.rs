//! Der Mix des Sequenzers: Ducker vom Kick-Anschlag, drei Returns mit eigenem Send je Spur, ein Return-Hochpass
//! und die Summenkette; dazu der Kanalzug je Spur: Zugpegel und Tor.
//!
//! Echtzeit-Zone. Gebaut und vorab beschrieben wird alles in [`Mix::neu`] (Steuerpfad); im Callback laufen nur
//! `schritt`, `naechstes`, Zuweisungen und Klemmen. Ein Regler kommt als Index in eine feste Tafel an, nie als
//! Zeichenkette: Die Kennung holt sich der Callback als `&'static str` aus der Tafel.
//!
//! ## Vorgabe aus, und dann bitgleich
//!
//! Der Ducker hat keine Quelle und jede Tiefe 0: keine Zeile wird gerechnet.

use super::super::dsp::{
    CLUBFILTER_REGLER, Clubfilter, Clubhall, DELAY_REGLER, DUCK_LAENGE, DUCK_REGLER, DUCK_TIEFE,
    DuckZiel, Duckkurve, Glaetter, HALL_REGLER, HP_REGLER, Hochpass, MELINOE_REGLER, Melinoe,
    Regler, SUMME_DICHT, SUMME_HART, SUMME_REGLER, SUMME_SAUBER, Spureffekt, Summenkette,
    Taktdelay, WEICH_REGLER, Weichen, db_zu_linear,
};
use super::fahrten::Fahrten;
use super::{FxStrecke, MAX_STIMMEN, Stimme};
use crate::commands::FahrtAus;

/// Wie schnell ein Send auf- und zufährt: dieselben 12 ms wie Send A (`stimmenfx.rs`).
const TAU_SEND_MS: f32 = 12.0;
/// Ab wann eine Send-Rampe als still gilt (wie in `stimmenfx.rs`).
const STILL: f32 = 1e-6;
/// Der Zugpegel einer Spur in dB: ganz unten ist sie still, oben sechs dB Reserve.
pub const ZUG_MIN_DB: f32 = -60.0;
pub const ZUG_MAX_DB: f32 = 6.0;
/// Die Bausteine, die eine Reglertafel tragen, in der Reihenfolge der Suche und der Grundstellung.
const BAUSTEINE: [MixBaustein; 8] = [
    MixBaustein::Raum,
    MixBaustein::Delay,
    MixBaustein::Duck,
    MixBaustein::ReturnHp,
    MixBaustein::Summe,
    MixBaustein::Glanz,
    MixBaustein::Weichen,
    MixBaustein::Clubfilter,
];
/// Der Release des Duckers folgt dem Tempo: `0,45 · 60000 / bpm` ms, solange niemand ihn selbst
/// gestellt hat.
const RELEASE_ANTEIL_SCHLAG: f64 = 0.45;
/// Die Kennung des Release in [`DUCK_REGLER`].
const RELEASE: &str = "duck.releaseMs";
/// Die Kennung der Stellung in [`CLUBFILTER_REGLER`].
const STELLUNG: &str = "clubfilter.position";

/// Die Regler des Clubfilters, die ein Muster fahren kann. Der Platz hier ist der Platz im Ziel der Bahn.
pub(crate) const CLUBFAHRT: [&str; 2] = [STELLUNG, "clubfilter.resonanz"];
/// Der Platz eines fahrbaren Clubfilterreglers.
pub(crate) fn clubfahrt_platz(kennung: &str) -> Option<u8> {
    CLUBFAHRT
        .iter()
        .position(|k| *k == kennung)
        .map(|i| i as u8)
}
/// Sein Wertebereich aus der Tafel, für die Prüfung eines Projekts.
pub(crate) fn clubfahrt_bereich(kennung: &str) -> Option<(f64, f64)> {
    clubfahrt_platz(kennung)?;
    CLUBFILTER_REGLER
        .iter()
        .find(|r| r.kennung == kennung)
        .map(|r| (f64::from(r.min), f64::from(r.max)))
}

/// Wer den Clubfilter gerade führt: die Fahrt des Musters oder die Hand. Je Regler aus [`CLUBFAHRT`]. Unter der Hand
/// läuft die Fahrt stumm weiter, damit sie beim Loslassen an der richtigen Stelle wieder einblendet.
#[derive(Debug, Clone, Copy)]
struct Clubfahrt {
    bank: Fahrten,
    /// Was ohne Fahrt gilt: der gespeicherte Wert, oder was die Hand ohne Fahrt stehen ließ (die Tat folgt).
    grund: [f32; CLUBFAHRT.len()],
    /// Der Wert der Hand. Solange sie greift, gilt er. Den gespeicherten Wert fasst sie unter einer Fahrt nicht an: Ein
    /// abgebrochener Griff hat ihn nie geändert.
    hand: [f32; CLUBFAHRT.len()],
    halt: [f32; CLUBFAHRT.len()],
    /// Bit je Regler: Die Hand greift, bis sie loslässt, auch über den Schleifenpunkt.
    griff: u8,
    ohne_griff: u8,
    /// Bit je Regler: Stopp oder Sprung beendete die Fahrt.
    wartet: u8,
}

/// Welcher Baustein einen Tafelregler trägt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MixBaustein {
    /// Return B: der Clubhall ([`HALL_REGLER`]).
    Raum,
    /// Return C: das Taktdelay ([`DELAY_REGLER`]).
    Delay,
    /// Die Kurve des Duckers ([`DUCK_REGLER`]).
    Duck,
    /// Der Hochpass hinter den Returns ([`HP_REGLER`]).
    ReturnHp,
    /// Die Summenkette ([`SUMME_REGLER`]).
    Summe,
    Glanz,
    Weichen,
    Clubfilter,
}

/// Welcher der drei Returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MixReturn {
    Raum,
    Delay,
    Glanz,
}

/// Was ein Kanalzug der Mixerseite an einer Spur stellt — für den Befehl an mehrere Spuren zugleich
/// ([`crate::commands::SeqBefehl::MixMaske`]): Ein Gerät mit zwölf Rollen bleibt ein Eintrag im Ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MixSpurwert {
    Send(MixReturn),
    DuckTiefe,
    /// Der Faktor auf Halten und Loslassen ihres Pumpens.
    DuckLaenge,
    Pan,
    Breite,
    /// Die Weite: eine Seite für einen Klang, der auf beiden dasselbe spielt.
    Weite,
    /// Der Zugpegel in dB.
    Zug,
    /// Das Tor: ab 0,5 offen.
    Tor,
    /// Ob die Rückwege dieser Spur weichen: ab 0,5 ja.
    Fuehrt,
    /// Ob diese Spur am Clubfilter vorbeiläuft: ab 0,5 ja.
    Vorbei,
}

impl MixSpurwert {
    /// Der Befehl an eine Spur.
    #[inline]
    pub fn befehl(self, stimme: Stimme, wert: f32) -> MixBefehl {
        match self {
            MixSpurwert::Send(ziel) => MixBefehl::Send(ziel, stimme, wert),
            MixSpurwert::DuckTiefe => MixBefehl::DuckTiefe(Some(stimme), wert),
            MixSpurwert::DuckLaenge => MixBefehl::DuckLaenge(stimme, wert),
            MixSpurwert::Pan => MixBefehl::Pan(stimme, wert),
            MixSpurwert::Breite => MixBefehl::Breite(stimme, wert),
            MixSpurwert::Weite => MixBefehl::Weite(stimme, wert),
            MixSpurwert::Zug => MixBefehl::Zug(stimme, wert),
            MixSpurwert::Tor => MixBefehl::Tor(stimme, wert >= 0.5),
            MixSpurwert::Fuehrt => MixBefehl::Fuehrt(stimme, wert >= 0.5),
            MixSpurwert::Vorbei => MixBefehl::Vorbei(stimme, wert >= 0.5),
        }
    }
}

/// Ein Befehl an den Mix, so klein wie jeder Sequenzer-Befehl: kein Haufen, keine Zeichenkette.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MixBefehl {
    /// Ein Regler einer Tafel: Baustein, Index in seine Tafel, Wert in ihrer Einheit.
    Regler(MixBaustein, u8, f32),
    /// Die Ducktiefe einer Spur (`Some`) oder der Returns (`None`), dB Absenkung 0 bis 30.
    DuckTiefe(Option<Stimme>, f32),
    /// Wie lang diese Spur pumpt: ein Faktor auf Halten und Loslassen, 0,25 bis 4. 1 ist die gemeinsame Kurve.
    DuckLaenge(Stimme, f32),
    /// Die Schlüsselspur des Duckers. `None` schaltet ihn aus; eine laufende Kurve klingt aus.
    DuckQuelle(Option<Stimme>),
    /// Der Send einer Spur in Return B, C oder D, 0 bis 1.
    Send(MixReturn, Stimme, f32),
    /// Die Summenkette an oder aus. Nur in Stille oder unter Blende: Die Latenz springt.
    SummeAktiv(bool),
    /// Ein Preset der Summenkette: 0 sauber, 1 dicht, 2 hart.
    SummePreset(u8),
    /// Die Fassung der Summe: 1 mit Grundpegel 0,8 hinter der Kette und Detektor nach BS.1770, 2 mit Grundpegel
    /// vor der Kette und feinem True-Peak-Detektor. Andere Werte gelten als 1. Gleicher Wert: nichts.
    SummeFassung(u8),
    /// Der Pan einer Spur, −1 bis 1. Gehalten vom Stereobild des Sequenzers, nicht vom Mix: `Sequenzer::mix_befehl`
    /// stellt ihn selbst.
    Pan(Stimme, f32),
    /// Die Breite einer Spur, 0 bis 2. Gehalten wie der Pan.
    Breite(Stimme, f32),
    /// Die Weite einer Spur, 0 bis 1. Gehalten wie der Pan.
    Weite(Stimme, f32),
    /// Der Zugpegel einer Spur in dB, [`ZUG_MIN_DB`] bis [`ZUG_MAX_DB`]: der Fader der Mixerseite, hinter Klang,
    /// Spurpegel und Ducker. Ganz unten ist die Spur still.
    Zug(Stimme, f32),
    /// Das Tor einer Spur: zu ist sie aus Summe und Sends genommen, gerampt. Stumm und Solo der Mixerseite; der
    /// Anschlag der Spur löst den Ducker weiter aus.
    Tor(Stimme, bool),
    /// Ob die Rückwege dieser Spur weichen. Mehrere dürfen führen; ihre Leistung zählt zusammen.
    Fuehrt(Stimme, bool),
    /// Ob diese Spur am Clubfilter vorbeiläuft: die Kick, und wer sonst stehen bleiben soll.
    Vorbei(Stimme, bool),
    /// Die Stellung des Clubfilters, −1 bis 1, ab dem nächsten vollen Raster aus so vielen Schlägen: 1 ist der nächste
    /// Schlag, 4 die nächste Eins. Läuft keine Uhr, gilt sie sofort; jede andere Stellung hebt das Warten auf.
    StellungAb(u8, f32),
    /// Der Release des Duckers folgt wieder dem Tempo.
    ReleaseFolgtTempo,
    /// Die Hand am Clubfilter: der Platz in [`CLUBFAHRT`], der Wert, ob sie greift (`Some(true)`), loslässt
    /// (`Some(false)`) oder nur einen Wert schickt (`None`), und ob die Tat, die folgt, die Bahn ausschaltet. Der
    /// gespeicherte Wert eines Projekts kommt dagegen als [`MixBefehl::Regler`] und überstimmt keine Fahrt.
    Clubgriff(u8, f32, Option<bool>, FahrtAus),
    /// Alle Tafelregler auf ihre Vorgabe, der Release folgt wieder dem Tempo: der Anfang der Busse eines geladenen
    /// Projekts (`projekt::seqmix`), damit ein voriger Mix nicht stehen bleibt.
    Grundstellung,
}

impl MixBefehl {
    /// Ob es ein Regler der Summenkette ist (Steuerpfad: ein Preset setzt sie alle zusammen).
    pub fn ist_summenregler(&self) -> bool {
        matches!(self, MixBefehl::Regler(MixBaustein::Summe, ..))
    }

    /// Derselbe Tafelregler auf seiner Vorgabe — beim Release des Duckers: er folgt wieder dem Tempo (Steuerpfad).
    pub fn auf_vorgabe(&self) -> Option<MixBefehl> {
        let MixBefehl::Regler(baustein, index, _) = *self else {
            return None;
        };
        let regler = tafel(baustein).get(usize::from(index))?;
        Some(if regler.kennung == RELEASE {
            MixBefehl::ReleaseFolgtTempo
        } else {
            MixBefehl::Regler(baustein, index, regler.vorgabe)
        })
    }
}

/// Jeder Regler der Summenkette auf seiner Vorgabe: die Kette ohne Preset (Steuerpfad).
pub fn summe_vorgaben() -> impl Iterator<Item = MixBefehl> {
    SUMME_REGLER
        .iter()
        .enumerate()
        .map(|(i, r)| MixBefehl::Regler(MixBaustein::Summe, i as u8, r.vorgabe))
}

/// Was eine Kennung im Mix bedeutet — für die Prüfung im Server (Steuerpfad).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MixKennung {
    /// Ein Regler einer Tafel.
    Tafel(MixBaustein, u8),
    /// `duck.depthDb`: mit Stimme deren Tiefe, ohne die der Returns.
    DuckTiefe,
    /// `duck.source`: mit Stimme die Schlüsselspur, ohne Stimme aus.
    DuckQuelle,
    /// `send.raum`, `send.delay`, `send.glanz`, `duck.length` und `spur.*` (Pan, Breite, Weite, Zugpegel, Tor, Führung,
    /// am Clubfilter vorbei): ein Wert einer Stimme.
    Spur(MixSpurwert),
}

/// Die Namen der drei Summen-Presets, in der Reihenfolge von [`MixBefehl::SummePreset`].
pub const SUMME_PRESETS: [&str; 3] = ["sauber", "dicht", "hart"];

fn tafel(baustein: MixBaustein) -> &'static [Regler] {
    match baustein {
        MixBaustein::Raum => &HALL_REGLER,
        MixBaustein::Delay => &DELAY_REGLER,
        MixBaustein::Duck => &DUCK_REGLER,
        MixBaustein::ReturnHp => &HP_REGLER,
        MixBaustein::Summe => &SUMME_REGLER,
        MixBaustein::Glanz => &MELINOE_REGLER,
        MixBaustein::Weichen => &WEICH_REGLER,
        MixBaustein::Clubfilter => &CLUBFILTER_REGLER,
    }
}

/// Die Spurwerte der Mixerseite als Kennungen: Name, Bereich, Vorgabe.
const SPURWERTE: [(MixSpurwert, Regler); 11] = [
    (
        MixSpurwert::Send(MixReturn::Raum),
        spurregler("send.raum", 0.0, 1.0, 0.0, ""),
    ),
    (
        MixSpurwert::Send(MixReturn::Delay),
        spurregler("send.delay", 0.0, 1.0, 0.0, ""),
    ),
    (
        MixSpurwert::Send(MixReturn::Glanz),
        spurregler("send.glanz", 0.0, 1.0, 0.0, ""),
    ),
    (MixSpurwert::DuckLaenge, DUCK_LAENGE),
    (MixSpurwert::Pan, spurregler("spur.pan", -1.0, 1.0, 0.0, "")),
    (
        MixSpurwert::Breite,
        spurregler("spur.breite", 0.0, super::BREITE_MAX, 1.0, ""),
    ),
    (
        MixSpurwert::Weite,
        spurregler("spur.weite", 0.0, 1.0, 0.0, ""),
    ),
    (
        MixSpurwert::Zug,
        spurregler("spur.pegelDb", ZUG_MIN_DB, ZUG_MAX_DB, 0.0, "dB"),
    ),
    (MixSpurwert::Tor, spurregler("spur.tor", 0.0, 1.0, 1.0, "")),
    (
        MixSpurwert::Fuehrt,
        spurregler("spur.fuehrt", 0.0, 1.0, 0.0, ""),
    ),
    (
        MixSpurwert::Vorbei,
        spurregler("spur.vorbei", 0.0, 1.0, 0.0, ""),
    ),
];

const fn spurregler(
    kennung: &'static str,
    min: f32,
    max: f32,
    vorgabe: f32,
    einheit: &'static str,
) -> Regler {
    Regler {
        kennung,
        min,
        max,
        vorgabe,
        einheit,
    }
}

/// Löst eine Kennung auf: was sie ist, und ihr erlaubter Bereich mit Einheit (Steuerpfad).
pub fn kennung_aufloesen(kennung: &str) -> Option<(MixKennung, &'static Regler)> {
    const QUELLE: Regler = Regler {
        kennung: "duck.source",
        min: 0.0,
        max: 0.0,
        vorgabe: 0.0,
        einheit: "",
    };
    match kennung {
        "duck.depthDb" => return Some((MixKennung::DuckTiefe, &DUCK_TIEFE)),
        "duck.source" => return Some((MixKennung::DuckQuelle, &QUELLE)),
        _ => {}
    }
    if let Some((wert, regler)) = SPURWERTE.iter().find(|(_, r)| r.kennung == kennung) {
        return Some((MixKennung::Spur(*wert), regler));
    }
    for baustein in BAUSTEINE {
        let regler = tafel(baustein);
        if let Some(i) = regler.iter().position(|r| r.kennung == kennung) {
            return Some((MixKennung::Tafel(baustein, i as u8), &regler[i]));
        }
    }
    None
}

/// Ein Send-Bus: ein gerampter Send je Spur in einen Return, mit Umgehung wie Send A.
#[derive(Debug)]
struct Sendbus {
    send: [Glaetter; MAX_STIMMEN],
    /// Wohin die Rampen laufen (der Glätter gibt sein Ziel nicht heraus; wie `stimmenfx.rs`).
    ziel: [f32; MAX_STIMMEN],
    /// Ob der Return übersprungen wird. Fällt bei jedem Send über null sofort, steht erst wieder,
    /// wenn alle Sends auf null stehen und der Return ausgeklungen ist (`Mix::saeubere`).
    umgangen: bool,
}

impl Sendbus {
    fn neu(abtastrate: f32) -> Self {
        Self {
            send: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_SEND_MS, 0.0)),
            ziel: [0.0; MAX_STIMMEN],
            umgangen: true,
        }
    }

    fn setze(&mut self, spur: usize, send: f32) {
        if spur >= MAX_STIMMEN || !send.is_finite() {
            return;
        }
        let s = send.clamp(0.0, 1.0);
        self.ziel[spur] = s;
        self.send[spur].setze_ziel(s);
        if s > 0.0 {
            self.umgangen = false;
        }
    }

    /// Eine Spur ist weggenommen: Send sofort zu, weil ihre Rampe ab hier niemand mehr zieht.
    fn weg(&mut self, spur: usize) {
        if spur < MAX_STIMMEN {
            self.ziel[spur] = 0.0;
            self.send[spur].setze_sofort(0.0);
        }
    }

    /// Alle Ziele null und alle Rampen still: Der Return darf umgangen werden.
    fn still(&self) -> bool {
        self.ziel.iter().all(|z| *z <= 0.0) && self.send.iter().all(|g| g.wert() <= STILL)
    }

    /// Keine Rampe der ersten `n` Spuren läuft mehr. Ein offener Send zählt als ruhend: In der Stille schickt er nichts.
    fn rampen_ruhen(&self, n: usize) -> bool {
        self.send.iter().take(n).all(Glaetter::ruht)
    }
}

/// Zugpegel und Tor je Spur: ein gerampter Faktor hinter Fader und Ducker, vor Summe und Sends.
///
/// Steht eine Spur auf 0 dB und offen, trägt sie kein Bit, und die Mischschleife ruft für sie nichts — keine Eins
/// wird multipliziert. Dasselbe Verfahren wie das Stereobild (`stereobild.rs`).
#[derive(Debug)]
struct Kanalzuege {
    faktor: [Glaetter; MAX_STIMMEN],
    /// Der Zugpegel als linearer Faktor, unabhängig vom Tor gemerkt: Ein Fader, der bei zuem Tor bewegt wird, gilt beim
    /// Öffnen.
    pegel: [f32; MAX_STIMMEN],
    /// Bit je Spur, deren Tor zu ist.
    zu: u64,
    /// Bit je Spur, die von „0 dB, offen“ abweicht oder dorthin zurückfährt.
    gestellt: u64,
}

impl Kanalzuege {
    fn neu(abtastrate: f32) -> Self {
        Self {
            faktor: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_SEND_MS, 1.0)),
            pegel: [1.0; MAX_STIMMEN],
            zu: 0,
            gestellt: 0,
        }
    }

    /// Das Ziel einer Spur aus Pegel und Tor. `sofort`: Die Spur schweigt, eine Rampe hörte niemand — und ein Render
    /// begänne sonst mit einer stummen Spur, die noch ausblendet.
    fn ziel(&mut self, spur: usize, sofort: bool) {
        let bit = 1u64 << (spur as u32 & 63);
        let (Some(faktor), Some(pegel)) = (self.faktor.get_mut(spur), self.pegel.get(spur)) else {
            return;
        };
        let ziel = if self.zu & bit != 0 { 0.0 } else { *pegel };
        if sofort {
            faktor.setze_sofort(ziel);
        } else {
            faktor.setze_ziel(ziel);
        }
        self.gestellt |= bit;
    }

    fn setze_pegel(&mut self, spur: usize, db: f32, sofort: bool) {
        if !db.is_finite() {
            return;
        }
        let Some(pegel) = self.pegel.get_mut(spur) else {
            return;
        };
        *pegel = if db <= ZUG_MIN_DB {
            0.0
        } else {
            db_zu_linear(db.min(ZUG_MAX_DB))
        };
        self.ziel(spur, sofort);
    }

    fn setze_tor(&mut self, spur: usize, offen: bool, sofort: bool) {
        if spur >= MAX_STIMMEN {
            return;
        }
        let bit = 1u64 << spur;
        if offen {
            self.zu &= !bit;
        } else {
            self.zu |= bit;
        }
        self.ziel(spur, sofort);
    }

    #[inline]
    fn ist_gestellt(&self, spur: usize) -> bool {
        self.gestellt & (1u64 << (spur as u32 & 63)) != 0
    }

    /// Der Faktor dieses Frames; einmal je Frame, auch wenn die Spur schweigt (wie ihr Fader). Steht er wieder exakt
    /// auf eins, fällt das Bit.
    #[inline]
    fn naechstes(&mut self, spur: usize) -> f32 {
        let Some(faktor) = self.faktor.get_mut(spur) else {
            return 1.0;
        };
        let g = faktor.naechstes();
        if g == 1.0 && faktor.ruht() {
            self.gestellt &= !(1u64 << (spur as u32 & 63));
        }
        g
    }

    #[inline]
    fn ruht(&self, spur: usize) -> bool {
        self.faktor.get(spur).is_none_or(Glaetter::ruht)
    }

    /// Eine Spur ist weggenommen: Ihr Platz steht wieder auf 0 dB und offen.
    fn weg(&mut self, spur: usize) {
        if spur >= MAX_STIMMEN {
            return;
        }
        let bit = 1u64 << spur;
        self.zu &= !bit;
        self.gestellt &= !bit;
        self.pegel[spur] = 1.0;
        self.faktor[spur].setze_sofort(1.0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Filterweg {
    /// In der Mitte: Es gibt nur die eine Summe.
    Aus,
    /// In der Mitte, und eine Live-Ansicht zeigt die Musik ohne die Kick: Sie wird daneben gesammelt, die Summe bleibt
    /// Bit für Bit.
    Nebenher,
    /// Er läuft. Was an ihm vorbeigeht und was hindurchgeht, sind zwei Summen.
    An,
}

/// Eine Stellung des Clubfilters, die auf den Takt wartet.
///
/// Jeder Blockanfang rechnet neu aus, wie viele Frames es noch sind; gezählt wird im Frame. Schläft der Sequenzer über
/// den Schlag hinweg, zählt niemand: Dann sieht der nächste Blockanfang, dass ein neuer Abschnitt begonnen hat.
#[derive(Debug, Clone, Copy)]
struct Wartend {
    wert: f32,
    /// Das Raster in Schlägen.
    raster: f64,
    abschnitt: Option<f64>,
    /// So viele Frames noch.
    rest: u32,
    /// Ob dieser Block eine Uhr hat.
    uhr: bool,
}

/// Die Rückwege eines Sequenzers in der Reihenfolge ihrer Dateien: Effektpaar, Raum, Delay, Glanz.
pub const RUECKWEGE: usize = 4;

/// Die Rückwege einzeln, für die Stems „Wie im Mixer“. Raum, Delay und Glanz teilen sich am Pult einen Hochpass;
/// er ist linear, darum ergeben drei gleiche hintereinander addiert den einen. Am Pult ist das Feld leer.
#[derive(Debug)]
struct Einzelwege {
    hochpass: [Hochpass; RUECKWEGE - 1],
    ton: [(f32, f32); RUECKWEGE],
}

/// Der Mix eines Sequenzers. Liegt geboxt im [`super::Sequenzer`]: Summenkette und Sendbusse sind
/// feste Felder von rund 16 KB, die Returns tragen ihre Leitungen auf dem Haufen (Clubhall ≈ 0,9 MB,
/// Taktdelay ≈ 1 MB, Melinoe ≈ 1,3 MB bei 48 kHz), alle in `neu` angelegt und beschrieben.
#[derive(Debug)]
pub(super) struct Mix {
    kurve: Duckkurve,
    ziel: [DuckZiel; MAX_STIMMEN],
    ziel_return: DuckZiel,
    /// Ein Bit je Spur, die in eigener Länge pumpt, und je Spur, deren Durchgang gerade läuft. Ohne eine kostet es je
    /// Frame einen Vergleich.
    eigene: u64,
    eigene_laufen: u64,
    /// Die Spur, deren Anschlag die Kurve startet; `None` = Ducker aus.
    quelle: Option<usize>,
    release_von_hand: bool,
    bpm: f64,
    raum: Clubhall,
    delay: Taktdelay,
    glanz: Melinoe,
    send_raum: Sendbus,
    send_delay: Sendbus,
    send_glanz: Sendbus,
    zuege: Kanalzuege,
    weichen: Weichen,
    clubfilter: Clubfilter,
    /// Welcher Teil einer Spur am Clubfilter vorbeiläuft, 0 oder 1. Gezogen nur, wenn jemand die zwei Summen braucht.
    vorbei: [Glaetter; MAX_STIMMEN],
    wartend: Option<Wartend>,
    clubfahrt: Clubfahrt,
    return_hp: Hochpass,
    /// Nur im Stemexport da ([`Self::trenne_rueckwege`]).
    einzeln: Option<Box<Einzelwege>>,
    summe: Summenkette,
    messung: Messung,
}

impl Mix {
    /// Alles aus, im Tempo `bpm` (Steuerpfad: hier wird allokiert und vorab beschrieben). Das Tempo
    /// geht gleich mit, damit live und offline derselbe Release gilt, auch wenn niemand
    /// `setze_bpm` ruft.
    pub(super) fn neu(abtastrate: f32, bpm: f64) -> Self {
        let mut mix = Self {
            kurve: Duckkurve::neu(abtastrate),
            ziel: std::array::from_fn(|_| DuckZiel::neu(abtastrate)),
            ziel_return: DuckZiel::neu(abtastrate),
            eigene: 0,
            eigene_laufen: 0,
            quelle: None,
            release_von_hand: false,
            bpm: 0.0,
            raum: Clubhall::neu(abtastrate),
            delay: Taktdelay::neu(abtastrate),
            glanz: Melinoe::neu(abtastrate),
            send_raum: Sendbus::neu(abtastrate),
            send_delay: Sendbus::neu(abtastrate),
            send_glanz: Sendbus::neu(abtastrate),
            zuege: Kanalzuege::neu(abtastrate),
            weichen: Weichen::neu(abtastrate),
            clubfilter: Clubfilter::fuer_mix(abtastrate),
            // Ohne Projekt ist die erste Stimme die Kick; ein Projekt stellt jede Spur ausdrücklich.
            vorbei: std::array::from_fn(|i| {
                let anteil = if i == Stimme::Kick.index() { 1.0 } else { 0.0 };
                Glaetter::neu(abtastrate, TAU_SEND_MS, anteil)
            }),
            wartend: None,
            clubfahrt: {
                let grund = CLUBFAHRT.map(|kennung| {
                    CLUBFILTER_REGLER
                        .iter()
                        .find(|r| r.kennung == kennung)
                        .map_or(0.0, |r| r.vorgabe)
                });
                Clubfahrt {
                    bank: Fahrten::neu(),
                    grund,
                    hand: grund,
                    halt: grund,
                    griff: 0,
                    ohne_griff: 0,
                    wartet: 0,
                }
            },
            return_hp: Hochpass::neu(abtastrate),
            einzeln: None,
            summe: Summenkette::neu(abtastrate),
            messung: Messung {
                an: false,
                live: 0,
                live_werte: [(0.0, 0.0); MAX_STIMMEN],
                ohne_kick: false,
                ohne_kick_wert: (0.0, 0.0),
                hoert: false,
                stimmen: [0.0; MAX_STIMMEN],
                wege: [0.0; MESSWEGE],
            },
        };
        mix.tempo(bpm);
        mix
    }

    // ── Mischschleife (je Frame) ──────────────────────────────────────────

    /// Die Kurvenhöhe dieses Frames, 0 offen bis 1 geduckt. Einmal je Frame, vor der Spurschleife. Die Spuren mit
    /// eigener Länge gehen hier mit, auch die schweigenden.
    #[inline]
    pub(super) fn kurve_naechstes(&mut self) -> f32 {
        let hoehe = self.kurve.naechstes();
        let mut offen = self.eigene_laufen;
        while offen != 0 {
            let i = offen.trailing_zeros() as usize;
            offen &= offen - 1;
            if let Some(ziel) = self.ziel.get_mut(i)
                && !ziel.eigene_naechstes(&self.kurve)
            {
                self.eigene_laufen &= !(1u64 << i);
            }
        }
        hoehe
    }

    /// Ob Return B (Raum) gerechnet wird.
    #[inline]
    pub(super) fn raum_an(&self) -> bool {
        !self.send_raum.umgangen
    }

    /// Ob Return C (Delay) gerechnet wird.
    #[inline]
    pub(super) fn delay_an(&self) -> bool {
        !self.send_delay.umgangen
    }

    /// Ob Return D (Glanz) gerechnet wird.
    #[inline]
    pub(super) fn glanz_an(&self) -> bool {
        !self.send_glanz.umgangen
    }

    /// Zieht die Send-Rampe einer Spur in den Glanz. Nur rufen, solange er nicht umgangen ist.
    #[inline]
    pub(super) fn send_glanz_naechstes(&mut self, spur: usize) -> f32 {
        self.send_glanz.send[spur].naechstes()
    }

    /// Bit je Spur, deren Tor zu ist (Stumm, oder ein Solo woanders): Ihre Töne gibt das Livebudget zuerst ab.
    #[inline]
    pub(super) fn stumme_spuren(&self) -> u64 {
        self.zuege.zu
    }

    /// Der Faktor aus Zugpegel und Tor einer Spur in diesem Frame; `None` auf 0 dB und offen (dann ein Bit-Test).
    /// Einmal je Frame und Spur, auch wenn sie schweigt.
    #[inline]
    pub(super) fn zug_naechstes(&mut self, spur: usize) -> Option<f32> {
        if self.zuege.ist_gestellt(spur) {
            Some(self.zuege.naechstes(spur))
        } else {
            None
        }
    }

    /// Zieht die Send-Rampe einer Spur in den Raum. Nur rufen, solange er nicht umgangen ist.
    #[inline]
    pub(super) fn send_raum_naechstes(&mut self, spur: usize) -> f32 {
        self.send_raum.send[spur].naechstes()
    }

    /// Zieht die Send-Rampe einer Spur in das Delay. Nur rufen, solange es nicht umgangen ist.
    #[inline]
    pub(super) fn send_delay_naechstes(&mut self, spur: usize) -> f32 {
        self.send_delay.send[spur].naechstes()
    }

    /// Ob die Send-Rampen und der Zug dieser Spur am Ziel stehen (für das Bit der Mischmaske).
    #[inline]
    pub(super) fn sends_ruhen(&self, spur: usize) -> bool {
        self.send_raum.send[spur].ruht()
            && self.send_delay.send[spur].ruht()
            && self.send_glanz.send[spur].ruht()
            && self.zuege.ruht(spur)
    }

    /// Der Gewinn einer Spur nach dem Fader. Ein Ziel mit Tiefe 0 rechnet nichts.
    #[inline]
    pub(super) fn duck(&mut self, spur: usize, hoehe: f32, links: f32, rechts: f32) -> (f32, f32) {
        let ziel = &mut self.ziel[spur];
        if ziel.aktiv() {
            let hoehe = if self.eigene & (1u64 << (spur as u32 & 63)) != 0 {
                ziel.eigene_hoehe()
            } else {
                hoehe
            };
            let g = ziel.gewinn(hoehe);
            (links * g, rechts * g)
        } else {
            (links, rechts)
        }
    }

    /// Die drei Returns, nach der Spurschleife: nur nass, durch Return-Hochpass und Ducktiefe der
    /// Returns. Nur rufen, wenn mindestens einer läuft; ein umgangener wird nicht gerechnet und nicht
    /// addiert. `trocken` ist die Summe der Spuren vor den Returns: der Schlüssel für das eigene Ducking des Glanzes.
    #[inline]
    pub(super) fn returns(
        &mut self,
        raum_ein: (f32, f32),
        delay_ein: (f32, f32),
        glanz_ein: (f32, f32),
        trocken: (f32, f32),
        hoehe: f32,
    ) -> (f32, f32) {
        let (raum_an, delay_an) = (self.raum_an(), self.delay_an());
        let (l, r) = match (raum_an, delay_an) {
            (true, true) => {
                let (hl, hr) = self.raum.schritt(raum_ein.0, raum_ein.1);
                let (dl, dr) = self.delay.schritt(delay_ein.0, delay_ein.1);
                let (hl, hr) = self.weichen.weiche(MixReturn::Raum as usize, hl, hr);
                let (dl, dr) = self.weichen.weiche(MixReturn::Delay as usize, dl, dr);
                self.rueckweg(MixReturn::Raum, Messweg::Raum, hl, hr);
                self.rueckweg(MixReturn::Delay, Messweg::Delay, dl, dr);
                (hl + dl, hr + dr)
            }
            (true, false) => {
                let (l, r) = self.raum.schritt(raum_ein.0, raum_ein.1);
                let (l, r) = self.weichen.weiche(MixReturn::Raum as usize, l, r);
                self.rueckweg(MixReturn::Raum, Messweg::Raum, l, r);
                (l, r)
            }
            (false, true) => {
                let (l, r) = self.delay.schritt(delay_ein.0, delay_ein.1);
                let (l, r) = self.weichen.weiche(MixReturn::Delay as usize, l, r);
                self.rueckweg(MixReturn::Delay, Messweg::Delay, l, r);
                (l, r)
            }
            (false, false) => (0.0, 0.0),
        };
        let (l, r) = if self.glanz_an() {
            let (gl, gr) = self
                .glanz
                .schritt(glanz_ein.0, glanz_ein.1, trocken.0, trocken.1);
            let (gl, gr) = self.weichen.weiche(MixReturn::Glanz as usize, gl, gr);
            self.rueckweg(MixReturn::Glanz, Messweg::Glanz, gl, gr);
            // Allein trägt der Glanz den Bus selbst; keine Addition mit einer Null, die niemand gerechnet hat.
            if raum_an || delay_an {
                (l + gl, r + gr)
            } else {
                (gl, gr)
            }
        } else {
            (l, r)
        };
        let (l, r) = self.return_hp.schritt(l, r);
        let gewinn = if self.ziel_return.aktiv() {
            Some(self.ziel_return.gewinn(hoehe))
        } else {
            None
        };
        if let Some(einzeln) = self.einzeln.as_deref_mut() {
            for (ton, hp) in einzeln.ton[1..].iter_mut().zip(&mut einzeln.hochpass) {
                let (l, r) = hp.schritt(ton.0, ton.1);
                let g = gewinn.unwrap_or(1.0);
                *ton = (l * g, r * g);
            }
        }
        match gewinn {
            Some(g) => (l * g, r * g),
            None => (l, r),
        }
    }

    /// Der Ton eines Rückwegs hinter dem Weichen: für die Anzeige und, im Stemexport, für seine Datei.
    #[inline]
    fn rueckweg(&mut self, weg: MixReturn, mess: Messweg, l: f32, r: f32) {
        self.messung.weg(mess, l, r);
        if let Some(einzeln) = self.einzeln.as_deref_mut() {
            einzeln.ton[1 + weg as usize] = (l, r);
        }
    }

    /// Dasselbe für das Effektpaar (Send A): Gerechnet wird es im Sequenzer, zu den Rückwegen gehört es auch.
    #[inline]
    pub(super) fn effektpaar_kam(&mut self, l: f32, r: f32) {
        if let Some(einzeln) = self.einzeln.as_deref_mut() {
            einzeln.ton[0] = (l, r);
        }
    }

    /// Stemexport: Ab jetzt hält der Mix seine Rückwege auch einzeln. Nur im Worker, hinter den Befehlen des Projekts
    /// und vor dem ersten Frame; der Live-Sequenzer ruft es nie.
    pub(super) fn trenne_rueckwege(&mut self) {
        self.einzeln = Some(Box::new(Einzelwege {
            hochpass: [self.return_hp; RUECKWEGE - 1],
            ton: [(0.0, 0.0); RUECKWEGE],
        }));
    }

    /// Nimmt die Rückwege dieses Frames heraus.
    pub(super) fn nimm_rueckwege(&mut self) -> [(f32, f32); RUECKWEGE] {
        self.einzeln
            .as_deref_mut()
            .map_or([(0.0, 0.0); RUECKWEGE], |e| std::mem::take(&mut e.ton))
    }

    /// Der Ausgang einer Spur, wie er in Summe und Sends geht, für das Weichen. Führt sie nicht: ein Bit-Test.
    /// Live und offline je Spur gerufen; eine schlafende Spur überspringt die Mischschleife, und das ist dasselbe
    /// wie eine Null.
    #[inline]
    pub(super) fn hoere_fuehrung(&mut self, spur: usize, links: f32, rechts: f32) {
        self.weichen.hoere(spur, links, rechts);
    }

    /// Die Höhe des Weichens in diesem Frame. Genau einmal je Frame, nach der Spurschleife und vor
    /// [`Self::returns`]; ohne führende Spur ein Vergleich.
    #[inline]
    pub(super) fn weichen_schritt(&mut self) {
        self.weichen.schritt();
    }

    #[inline]
    pub(super) fn filterweg(&self) -> Filterweg {
        if !self.clubfilter.steht_offen() {
            Filterweg::An
        } else if self.messung.ohne_kick {
            Filterweg::Nebenher
        } else {
            Filterweg::Aus
        }
    }

    /// Welcher Teil dieser Spur am Clubfilter vorbeiläuft. Nur rufen, wenn der Weg nicht [`Filterweg::Aus`] ist.
    #[inline]
    pub(super) fn vorbei_naechstes(&mut self, spur: usize) -> f32 {
        self.vorbei.get_mut(spur).map_or(0.0, Glaetter::naechstes)
    }

    /// Der Clubfilter über alles, was nicht an ihm vorbeiläuft, samt Raum, Echo und Glanz.
    #[inline]
    pub(super) fn filtere(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let (l, r) = self.clubfilter.schritt(links, rechts);
        self.miss_ohne_kick(l, r);
        (l, r)
    }

    #[inline]
    pub(super) fn miss_ohne_kick(&mut self, links: f32, rechts: f32) {
        if self.messung.ohne_kick {
            self.messung.ohne_kick_wert = (links, rechts);
        }
    }

    /// Fassung 2 der Summe: Der Sequenzer setzt seinen Grundpegel vor die Kette statt dahinter.
    #[inline]
    pub(super) fn grundpegel_vor_summe(&self) -> bool {
        self.summe.fassung() == 2
    }

    /// Um so viele Frames klingt die Summe hinter der Zeitlinie.
    #[inline]
    pub(super) fn verzug_frames(&self) -> u32 {
        self.summe.latenz_frames() as u32
    }

    /// Die Summenkette. Aus reicht sie bitgleich und ohne Verzögerung durch.
    #[inline]
    pub(super) fn summe(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        self.summe.schritt(links, rechts)
    }

    /// Der Anschlag einer Spur mit seiner Stärke (1 bis 127): Ist sie die Schlüsselspur, startet die Kurve und mit ihr
    /// jede Spur, die in eigener Länge pumpt. Vor dem [`Self::kurve_naechstes`] desselben Frames rufen, wie die
    /// Klangauslösung.
    #[inline]
    pub(super) fn anschlag(&mut self, spur: usize, staerke: u8) {
        if self.quelle != Some(spur) {
            return;
        }
        let gipfel = self.kurve.anschlag(staerke);
        if self.eigene == 0 {
            return;
        }
        let schlag_ms = (60_000.0 / self.bpm.max(1.0)) as f32;
        let mut offen = self.eigene;
        while offen != 0 {
            let i = offen.trailing_zeros() as usize;
            offen &= offen - 1;
            if let Some(ziel) = self.ziel.get_mut(i) {
                ziel.anschlag(&self.kurve, gipfel, schlag_ms);
            }
        }
        self.eigene_laufen |= self.eigene;
    }

    // ── je Block ──────────────────────────────────────────────────────────

    /// Einmal je Block: Denormals säubern und die Umgehung der Returns nachziehen.
    pub(super) fn saeubere(&mut self) {
        self.kurve.saeubere();
        self.eigene_wieder_gemeinsam();
        self.return_hp.saeubere();
        if let Some(einzeln) = self.einzeln.as_deref_mut() {
            for hp in &mut einzeln.hochpass {
                hp.saeubere();
            }
        }
        self.summe.saeubere();
        if !self.send_raum.umgangen {
            self.raum.saeubere();
            if self.send_raum.still() && self.raum.ruht() {
                self.send_raum.umgangen = true;
            }
        }
        if !self.send_delay.umgangen {
            self.delay.saeubere();
            if self.send_delay.still() && self.delay.ruht() {
                self.send_delay.umgangen = true;
            }
        }
        if !self.send_glanz.umgangen {
            self.glanz.saeubere();
            if self.send_glanz.still() && self.glanz.ruht() {
                self.send_glanz.umgangen = true;
            }
        }
    }

    /// Wer wieder auf Länge 1 steht, nimmt die gemeinsame Kurve, sobald beide offen stehen: Dann ist es derselbe Wert.
    fn eigene_wieder_gemeinsam(&mut self) {
        let mut offen = self.eigene & !self.eigene_laufen;
        if offen == 0 || !self.kurve.ruht() {
            return;
        }
        while offen != 0 {
            let i = offen.trailing_zeros() as usize;
            offen &= offen - 1;
            if self.ziel.get(i).is_some_and(|z| !z.eigene_laenge()) {
                self.eigene &= !(1u64 << i);
            }
        }
    }

    /// Eine neue Länge übernimmt den laufenden Durchgang und gilt ab dem nächsten Anschlag; so springt nichts, auch
    /// nicht unter der Hand am Regler.
    fn duck_laenge(&mut self, spur: usize, faktor: f32) {
        let Some(ziel) = self.ziel.get_mut(spur) else {
            return;
        };
        if !ziel.setze_laenge(faktor) {
            return;
        }
        let bit = 1u64 << (spur as u32 & 63);
        if ziel.eigene_laenge() && self.eigene & bit == 0 {
            ziel.uebernimm(&self.kurve);
            self.eigene |= bit;
            if !self.kurve.ruht() {
                self.eigene_laufen |= bit;
            }
        }
    }

    /// Nichts mehr zu rechnen.
    ///
    /// Ein offener Send hält niemanden wach: Schweigen die Spuren und ist die Fahne aus, kommt aus ihm nichts, und
    /// der nächste Anschlag weckt den Sequenzer selbst.
    pub(super) fn ruht_bis(&self, n: usize) -> bool {
        let raum = self.send_raum.umgangen || (self.send_raum.rampen_ruhen(n) && self.raum.ruht());
        let delay =
            self.send_delay.umgangen || (self.send_delay.rampen_ruhen(n) && self.delay.ruht());
        let glanz =
            self.send_glanz.umgangen || (self.send_glanz.rampen_ruhen(n) && self.glanz.ruht());
        let hp = (self.send_raum.umgangen && self.send_delay.umgangen && self.send_glanz.umgangen)
            || self.return_hp.ruht();
        self.kurve.ruht()
            && self.eigene_laufen == 0
            && raum
            && delay
            && glanz
            && hp
            && self.weichen.ruht()
            // In der Mitte ruft ihn niemand; dann zählt er nicht.
            && (self.clubfilter.steht_offen() || self.clubfilter.ruht())
            && self.summe.ruht()
    }

    // ── Steuerweg (im Callback, einmal je Befehl) ─────────────────────────

    /// Das Tempo des Sequenzers: Taktdelay und, solange niemand ihn gestellt hat, der Release.
    pub(super) fn tempo(&mut self, bpm: f64) {
        if !bpm.is_finite() || bpm <= 0.0 || bpm == self.bpm {
            return;
        }
        self.bpm = bpm;
        self.delay.setze_tempo(bpm as f32);
        if !self.release_von_hand {
            let ms = RELEASE_ANTEIL_SCHLAG * 60_000.0 / bpm;
            self.kurve.setze(RELEASE, ms as f32);
        }
    }

    /// Eine Spur ist weggenommen: ihre Sends sofort zu, ihr Zug offen auf 0 dB, ihre Ducktiefe am Ziel und ihre Pumplänge
    /// wieder die gemeinsame.
    pub(super) fn stimme_weg(&mut self, spur: usize) {
        self.send_raum.weg(spur);
        self.send_delay.weg(spur);
        self.send_glanz.weg(spur);
        self.zuege.weg(spur);
        self.weichen.setze_fuehrung(spur, false);
        self.setze_vorbei(spur, false, true);
        if let Some(ziel) = self.ziel.get_mut(spur) {
            ziel.leeren();
            ziel.setze_laenge(DUCK_LAENGE.vorgabe);
            let bit = 1u64 << (spur as u32 & 63);
            self.eigene &= !bit;
            self.eigene_laufen &= !bit;
        }
        if self.quelle == Some(spur) {
            self.quelle = None;
        }
    }

    /// Zugpegel und Tor einer Spur. `still`: Die Spur schweigt gerade (ihr Klang, ihre Instanzen, ihre Effekte) —
    /// dann gilt der Wert ohne Rampe.
    pub(super) fn zug(&mut self, befehl: MixBefehl, still: bool) {
        match befehl {
            MixBefehl::Zug(stimme, db) => self.zuege.setze_pegel(stimme.index(), db, still),
            MixBefehl::Tor(stimme, offen) => self.zuege.setze_tor(stimme.index(), offen, still),
            _ => {}
        }
    }

    /// Ob eine Spur am Clubfilter vorbeiläuft. Gerampt nur, wenn man es hörte: Er läuft, und die Spur klingt.
    pub(super) fn setze_vorbei(&mut self, spur: usize, an: bool, still: bool) {
        let laeuft = self.filterweg() == Filterweg::An;
        let Some(anteil) = self.vorbei.get_mut(spur) else {
            return;
        };
        let ziel = if an { 1.0 } else { 0.0 };
        if laeuft && !still {
            anteil.setze_ziel(ziel);
        } else {
            anteil.setze_sofort(ziel);
        }
    }

    /// Einmal je Block, am Anfang: Die Uhr steht bei `schlaege`, ein Schlag dauert `schlag` Frames. Wahr, wenn die
    /// wartende Stellung jetzt gilt. Ohne Wartendes ein Vergleich.
    pub(super) fn stellung_faellig(&mut self, schlaege: f64, schlag: f64) -> bool {
        let Some(w) = &mut self.wartend else {
            return false;
        };
        w.uhr = true;
        let abschnitt = (schlaege / w.raster).floor();
        let vorbei = (schlaege - abschnitt * w.raster) * schlag;
        // Weniger als ein Frame hinter der Eins: Dieser Frame ist sie.
        if vorbei < 1.0 || w.abschnitt.is_some_and(|a| a != abschnitt) {
            return true;
        }
        w.abschnitt = Some(abschnitt);
        w.rest = (w.raster * schlag - vorbei).ceil() as u32;
        false
    }

    pub(super) fn stellung_ohne_uhr(&mut self) -> bool {
        self.wartend
            .as_mut()
            .is_some_and(|w| !std::mem::take(&mut w.uhr))
    }

    /// Ein neuer Lauf beginnt: Was noch wartet, gilt mit ihm.
    pub(super) fn stellung_mit_dem_lauf(&mut self) {
        if let Some(w) = &mut self.wartend {
            w.abschnitt = Some(f64::NEG_INFINITY);
        }
    }

    /// Einmal je Frame, vor [`Self::filterweg`]. Ohne Wartendes ein Vergleich.
    #[inline]
    pub(super) fn stellung_schritt(&mut self) {
        if let Some(w) = &mut self.wartend {
            if w.rest == 0 {
                self.stellung_gilt(true);
            } else {
                w.rest -= 1;
            }
        }
    }

    /// Die wartende Stellung gilt ab jetzt. `klingt`: wie bei [`Self::wecke_clubfilter`].
    pub(super) fn stellung_gilt(&mut self, klingt: bool) {
        // Fährt das Muster den Filter, gilt sie erst im ersten Frame des Blocks.
        if klingt
            && !self.clubfahrt.bank.leer()
            && let Some(w) = &mut self.wartend
            && w.rest != 0
        {
            w.rest = 0;
            return;
        }
        if let Some(w) = self.wartend.take() {
            self.clubgriff(0, w.wert, None, klingt, 0);
        }
    }

    // ── Die Fahrt des Musters auf dem Clubfilter

    /// Der gespeicherte Wert eines fahrbaren Reglers (Laden, Folger einer Tat). Wahr, wenn es einer ist. Führt eine Fahrt,
    /// gilt er erst nach ihr; hält die Hand den Regler, bleibt ihr Wert.
    fn clubfahrt_grund(&mut self, kennung: &str, wert: f32) -> bool {
        let Some(platz) = clubfahrt_platz(kennung) else {
            return false;
        };
        if let Some(grund) = self.clubfahrt.grund.get_mut(usize::from(platz)) {
            *grund = wert;
        }
        self.stelle_clubregler(platz);
        true
    }

    /// Was an diesem Regler gerade gilt: die Hand, ein Wert ohne Griff, der Halt nach einem Stopp, die Fahrt (während
    /// der Übergabe die Mischung von der Hand zu ihr), sonst der Grundwert.
    pub(super) fn clubwert(&self, platz: u8) -> Option<f32> {
        let (i, f) = (usize::from(platz), &self.clubfahrt);
        let (grund, hand, halt) = (*f.grund.get(i)?, *f.hand.get(i)?, *f.halt.get(i)?);
        let bit = 1u8 << i;
        Some(if f.griff & bit != 0 {
            hand
        } else if f.ohne_griff & bit != 0 {
            grund
        } else if f.wartet & bit != 0 {
            halt
        } else {
            f.bank.wert_ueber(0, platz, hand).unwrap_or(grund)
        })
    }

    /// Stellt den Regler auf das, was gerade gilt ([`Self::clubwert`]).
    fn stelle_clubregler(&mut self, platz: u8) {
        if let (Some(&kennung), Some(wert)) =
            (CLUBFAHRT.get(usize::from(platz)), self.clubwert(platz))
        {
            self.clubfilter.setze(kennung, wert);
        }
    }

    /// Die Hand am Clubfilter ([`MixBefehl::Clubgriff`]). `klingt`: wie bei [`Self::wecke_clubfilter`]; `dauer`: die
    /// Übergabe an die Fahrt beim Loslassen. Echtzeit-Zone: höchstens 32 Vergleiche der Bank.
    pub(super) fn clubgriff(
        &mut self,
        platz: u8,
        wert: f32,
        griff: Option<bool>,
        klingt: bool,
        dauer: u32,
    ) {
        let i = usize::from(platz);
        if i >= CLUBFAHRT.len() {
            return;
        }
        let bit = 1u8 << platz;
        if platz == 0 {
            self.wartend = None;
        }
        if klingt {
            self.clubfilter.wecke();
        }
        let f = &mut self.clubfahrt;
        f.wartet &= !bit;
        let fuehrt = f.bank.muster_von(0, platz).is_some();
        // Das Loslassen nennt den gespeicherten Wert. Von ihm aus eingeblendet, ginge das Filter kurz auf.
        if griff.is_some_and(|greift| greift || f.griff & bit == 0)
            && let Some(hand) = f.hand.get_mut(i)
        {
            *hand = wert;
        }
        // Unter einer Fahrt, die weiterführt, bleibt der gespeicherte Wert der des Projekts.
        if (griff.is_none() || (griff == Some(false) && !fuehrt))
            && let Some(grund) = f.grund.get_mut(i)
        {
            *grund = wert;
        }
        match griff {
            Some(true) => {
                f.griff |= bit;
                f.bank.beende_blende(0, platz);
            }
            Some(false) => {
                f.griff &= !bit;
                f.ohne_griff &= !bit;
                let _ = f.bank.blende_ein(0, platz, dauer);
            }
            None if fuehrt => f.ohne_griff |= bit,
            None => {}
        }
        self.stelle_clubregler(platz);
    }

    /// Der Musterplatz der Fahrt, die diesen Regler führt oder unter der Hand weiterläuft.
    pub(super) fn clubfahrt_muster(&self, platz: u8) -> Option<u16> {
        self.clubfahrt.bank.muster_von(0, platz)
    }

    /// Nimmt die Fahrt aus der Bank: Beim Loslassen gilt der Wert der Hand.
    pub(super) fn nimm_clubfahrt(&mut self, platz: u8) {
        let _ = self.clubfahrt.bank.gib_frei(0, platz);
    }

    /// Jede Hand lässt los. Mit `dauer` (Verbindungsende) blenden die Fahrten wieder ein. Ohne (Stopp) enden sie ohnehin,
    /// und ihr letzter Wert bleibt stehen: Ihr Loslassen mit der Tat kommt noch.
    pub(super) fn loese_clubgriffe(&mut self, dauer: Option<u32>) {
        let griff = std::mem::take(&mut self.clubfahrt.griff);
        for platz in 0..CLUBFAHRT.len() as u8 {
            if griff & (1 << platz) == 0 {
                continue;
            }
            let (i, f) = (usize::from(platz), &mut self.clubfahrt);
            let blendet = dauer.is_some_and(|dauer| f.bank.blende_ein(0, platz, dauer) != 0);
            if !blendet && let (Some(grund), Some(&hand)) = (f.grund.get_mut(i), f.hand.get(i)) {
                *grund = hand;
                let _ = f.bank.gib_frei(0, platz);
            }
            self.stelle_clubregler(platz);
        }
    }

    /// Startet eine Strecke. `klingt`: wie bei [`Self::wecke_clubfilter`]; `blende`: Nach einer Ruhe setzt die Fahrt
    /// nicht hart ein, sondern vom Wert der Hand aus.
    pub(super) fn starte_clubfahrt(
        &mut self,
        platz: u8,
        s: FxStrecke,
        muster: u16,
        blende: Option<u32>,
        klingt: bool,
    ) {
        if usize::from(platz) >= CLUBFAHRT.len() {
            return;
        }
        let bank = &mut self.clubfahrt.bank;
        let war_frei = bank.muster_von(0, platz).is_none();
        let maske = bank.starte_von(
            0, platz, s.log, false, s.kurve, s.frames, s.von, s.bis, s.t0, s.t1, muster,
        );
        if maske == 0 {
            return;
        }
        let (i, f) = (usize::from(platz), &mut self.clubfahrt);
        f.wartet &= !(1 << platz);
        if war_frei && let Some(dauer) = blende {
            if f.griff & (1 << platz) == 0
                && let (Some(hand), Some(&grund)) = (f.hand.get_mut(i), f.grund.get(i))
            {
                *hand = grund;
            }
            let _ = f.bank.blende_ein(0, platz, dauer);
        }
        if klingt {
            self.clubfilter.wecke();
        }
        self.stelle_clubregler(platz);
    }

    /// Das Fenster endet: Der Grundwert gilt wieder. Eine Hand, die greift, hält weiter.
    pub(super) fn gib_clubfahrt_frei(&mut self, platz: u8, klingt: bool) {
        if usize::from(platz) >= CLUBFAHRT.len() {
            return;
        }
        self.clubfahrt.ohne_griff &= !(1 << platz);
        if self.clubfahrt.bank.gib_frei(0, platz) == 0 {
            return;
        }
        if klingt {
            self.clubfilter.wecke();
        }
        self.stelle_clubregler(platz);
    }

    /// Der Schleifenpunkt räumt auch diese Fahrten: Der neue Umlauf beginnt wie der erste.
    pub(super) fn raeume_clubfahrt(&mut self, klingt: bool) {
        for platz in 0..CLUBFAHRT.len() as u8 {
            self.gib_clubfahrt_frei(platz, klingt);
        }
    }

    /// Stopp und Sprung beenden die Fahrten, der Filter bleibt aber stehen, bis wieder etwas anschlägt oder alles schweigt
    /// ([`Self::clubfahrt_zum_grund`]). Echtzeit-Zone.
    pub(super) fn halte_clubfahrt(&mut self) {
        for platz in 0..CLUBFAHRT.len() as u8 {
            let wert = self.clubwert(platz);
            let f = &mut self.clubfahrt;
            f.ohne_griff &= !(1 << platz);
            if f.bank.gib_frei(0, platz) != 0
                && let (Some(halt), Some(wert)) = (f.halt.get_mut(usize::from(platz)), wert)
            {
                *halt = wert;
                f.wartet |= 1 << platz;
            }
        }
    }

    #[inline]
    pub(super) fn clubfahrt_wartet(&self) -> bool {
        self.clubfahrt.wartet != 0
    }

    /// Der gespeicherte Wert gilt wieder: beim ersten Anschlag oder in der Stille. `klingt`: wie bei
    /// [`Self::wecke_clubfilter`].
    pub(super) fn clubfahrt_zum_grund(&mut self, klingt: bool) {
        if std::mem::take(&mut self.clubfahrt.wartet) == 0 {
            return;
        }
        if klingt {
            self.clubfilter.wecke();
        }
        for platz in 0..CLUBFAHRT.len() as u8 {
            self.stelle_clubregler(platz);
        }
    }

    #[inline]
    pub(super) fn clubfahrt_laeuft(&self) -> bool {
        self.clubfahrt.bank.laeuft()
    }

    /// Einmal je Frame neben [`Self::stellung_schritt`]; ohne Fahrt ein Vergleich.
    #[inline]
    pub(super) fn clubfahrt_schritt(&mut self) {
        if !self.clubfahrt.bank.laeuft() || self.clubfahrt.bank.schritt() == 0 {
            return;
        }
        for platz in 0..CLUBFAHRT.len() as u8 {
            self.stelle_clubregler(platz);
        }
    }

    /// Vor einem Reglerbefehl an den Clubfilter, solange der Sequenzer klingt: In der Mitte sieht er davon nichts.
    pub(super) fn wecke_clubfilter(&mut self) {
        self.clubfilter.wecke();
    }

    /// Führt einen Befehl aus. Die Stimme ist vom Aufrufer geprüft (`Sequenzer::gibt_es`).
    pub(super) fn befehl(&mut self, befehl: MixBefehl) {
        match befehl {
            MixBefehl::Regler(baustein, index, wert) => self.regler(baustein, index, wert),
            MixBefehl::DuckTiefe(Some(stimme), db) => {
                if let Some(ziel) = self.ziel.get_mut(stimme.index()) {
                    ziel.setze_tiefe_db(db);
                }
            }
            MixBefehl::DuckTiefe(None, db) => self.ziel_return.setze_tiefe_db(db),
            MixBefehl::DuckLaenge(stimme, faktor) => self.duck_laenge(stimme.index(), faktor),
            MixBefehl::DuckQuelle(stimme) => self.quelle = stimme.map(Stimme::index),
            MixBefehl::Send(MixReturn::Raum, stimme, wert) => {
                self.send_raum.setze(stimme.index(), wert);
            }
            MixBefehl::Send(MixReturn::Delay, stimme, wert) => {
                self.send_delay.setze(stimme.index(), wert);
            }
            MixBefehl::Send(MixReturn::Glanz, stimme, wert) => {
                self.send_glanz.setze(stimme.index(), wert);
            }
            MixBefehl::Fuehrt(stimme, an) => self.weichen.setze_fuehrung(stimme.index(), an),
            MixBefehl::StellungAb(raster, wert) => {
                self.wartend = Some(Wartend {
                    wert,
                    raster: f64::from(raster.max(1)),
                    abschnitt: None,
                    rest: u32::MAX,
                    uhr: false,
                });
            }
            MixBefehl::SummeAktiv(an) => self.summe.setze_aktiv(an),
            MixBefehl::SummeFassung(fassung) => self.summe.setze_fassung(fassung),
            MixBefehl::SummePreset(nummer) => {
                let werte: &[(&str, f32)] = match nummer {
                    0 => &SUMME_SAUBER,
                    1 => &SUMME_DICHT,
                    2 => &SUMME_HART,
                    _ => return,
                };
                self.summe.preset(werte);
            }
            MixBefehl::Grundstellung => self.grundstellung(),
            MixBefehl::ReleaseFolgtTempo => self.release_ans_tempo(),
            // Pan, Breite und Weite gehören dem Stereobild; Zugpegel und Tor stellt [`Self::zug`], den Weg am Clubfilter vorbei
            // [`Self::setze_vorbei`], die Hand am Clubfilter [`Self::clubgriff`], alle mit dem Wissen, ob es klingt. Der Sequenzer verteilt sie, bevor ein
            // Befehl hier ankäme.
            MixBefehl::Pan(..)
            | MixBefehl::Breite(..)
            | MixBefehl::Weite(..)
            | MixBefehl::Zug(..)
            | MixBefehl::Tor(..)
            | MixBefehl::Vorbei(..)
            | MixBefehl::Clubgriff(..) => {}
        }
    }

    /// Spurwerte (Sends, Ducktiefen), Duckquelle, Returntiefe und die Summenkette an oder aus stellt das Laden
    /// danach einzeln und ausdrücklich.
    ///
    /// Callback-fest: 65 Reglerzuweisungen über die festen Tafeln, keine Allokation, kein Lock.
    fn grundstellung(&mut self) {
        for baustein in BAUSTEINE {
            for (index, regler) in tafel(baustein).iter().enumerate() {
                self.regler(baustein, index as u8, regler.vorgabe);
            }
        }
        // Der Release-Regler eben auf seine Vorgabe zu stellen hat ihn als „von Hand“ markiert; er folgt aber dem
        // Tempo, bis jemand ihn wirklich stellt.
        self.release_ans_tempo();
    }

    /// Der Release folgt wieder dem Tempo, und das Tempo gilt sofort.
    fn release_ans_tempo(&mut self) {
        self.release_von_hand = false;
        let bpm = self.bpm;
        self.bpm = 0.0;
        self.tempo(bpm);
    }

    fn regler(&mut self, baustein: MixBaustein, index: u8, wert: f32) {
        let Some(regler) = tafel(baustein).get(usize::from(index)) else {
            return;
        };
        let kennung = regler.kennung;
        match baustein {
            MixBaustein::Raum => {
                self.raum.setze(kennung, wert);
            }
            MixBaustein::Delay => {
                self.delay.setze(kennung, wert);
            }
            MixBaustein::Duck => {
                if self.kurve.setze(kennung, wert) && kennung == RELEASE {
                    self.release_von_hand = true;
                }
            }
            MixBaustein::ReturnHp => {
                self.return_hp.setze(kennung, wert);
                if let Some(einzeln) = self.einzeln.as_deref_mut() {
                    for hp in &mut einzeln.hochpass {
                        hp.setze(kennung, wert);
                    }
                }
            }
            MixBaustein::Summe => {
                self.summe.setze(kennung, wert);
            }
            MixBaustein::Glanz => {
                self.glanz.setze(kennung, wert);
            }
            MixBaustein::Weichen => {
                self.weichen.setze(kennung, wert);
            }
            MixBaustein::Clubfilter => {
                if kennung == STELLUNG {
                    self.wartend = None;
                }
                if !self.clubfahrt_grund(kennung, wert) {
                    self.clubfilter.setze(kennung, wert);
                }
            }
        }
    }

    // ── Messung der Mixerseite

    /// Der Ausgang einer Spur, wie er in Summe und Sends geht. Aus ist es ein Vergleich.
    #[inline]
    pub(super) fn messe_spur(&mut self, spur: usize, links: f32, rechts: f32) {
        if !self.messung.hoert {
            return;
        }
        if self.messung.live & (1u64 << (spur & 63)) != 0
            && let Some(wert) = self.messung.live_werte.get_mut(spur)
        {
            *wert = (links, rechts);
        }
        if self.messung.an
            && let Some(halt) = self.messung.stimmen.get_mut(spur)
        {
            *halt = halt.max(links.abs()).max(rechts.abs());
        }
    }

    /// Die fertige Summe des Sequenzers, die Kurvenhöhe des Duckers und die Höhe des Weichens in diesem Frame.
    #[inline]
    pub(super) fn messe_summe(&mut self, links: f32, rechts: f32, hoehe: f32) {
        self.messung.weg(Messweg::Summe, links, rechts);
        self.messung.weg(Messweg::Duck, hoehe, hoehe);
        let weich = self.weichen.hoehe();
        self.messung.weg(Messweg::Weich, weich, weich);
    }

    /// Je Block: ob jemand die Mixerseite offen hat. Beim Einschalten beginnt die Messung bei null.
    pub(super) fn messung_an(&mut self, an: bool) {
        if an && !self.messung.an {
            self.messung.stimmen = [0.0; MAX_STIMMEN];
            self.messung.wege = [0.0; MESSWEGE];
        }
        self.messung.an = an;
        self.messung.hoert = an || self.messung.live != 0;
    }

    /// Je Block: die Spuren, denen eine Live-Ansicht zusieht, ein Bit je Spur. Zurück kommen die, bei denen sich das eben
    /// änderte.
    pub(super) fn live_spuren(&mut self, spuren: u64) -> u64 {
        let anders = self.messung.live ^ spuren;
        self.messung.live = spuren;
        self.messung.hoert = self.messung.an || spuren != 0;
        anders
    }

    /// Je Block: ob eine Live-Ansicht die Musik ohne die Kick zeigt.
    pub(super) fn live_ohne_kick(&mut self, an: bool) {
        self.messung.ohne_kick = an;
        if !an {
            self.messung.ohne_kick_wert = (0.0, 0.0);
        }
    }

    /// Ihr Wert in diesem Frame; danach steht er auf null wie der einer Spur ([`Self::live_wert`]).
    #[inline]
    pub(super) fn live_wert_ohne_kick(&mut self) -> (f32, f32) {
        std::mem::take(&mut self.messung.ohne_kick_wert)
    }

    #[cfg(test)]
    pub(super) fn live_ohne_kick_fuer_test(&self) -> bool {
        self.messung.ohne_kick
    }

    #[cfg(test)]
    pub(super) fn live_spuren_fuer_test(&self) -> u64 {
        self.messung.live
    }

    /// Je Frame: der Wert einer von ihnen. Danach steht er auf null, eine schlafende Spur gibt also Stille statt ihres
    /// letzten Werts.
    #[inline]
    pub(super) fn live_wert(&mut self, spur: usize) -> (f32, f32) {
        self.messung
            .live_werte
            .get_mut(spur)
            .map_or((0.0, 0.0), std::mem::take)
    }

    /// Je Block: die gehaltenen Spitzen, und danach fällt jede um `rest` (0 bis 1). Pumpen und Weichen sind Kurvenhöhen,
    /// keine Pegel: Sie fallen 4,5-mal so schnell, in rund 31 statt 140 ms. Sonst stünde die Anzeige noch unten, wenn der Ton
    /// längst wieder offen ist; eine Spitze zwischen zwei Abfragen der Seite (38 ms) geht trotzdem nicht verloren.
    pub(super) fn messung_ablesen(&mut self, rest: f32, mut melde: impl FnMut(Messplatz, f32)) {
        let kurz = (1.0 - 4.5 * (1.0 - rest)).max(0.0);
        for (i, halt) in self.messung.stimmen.iter_mut().enumerate() {
            melde(Messplatz::Spur(i), *halt);
            *halt = if *halt < 1.0e-6 { 0.0 } else { *halt * rest };
        }
        for (i, halt) in self.messung.wege.iter_mut().enumerate() {
            melde(Messplatz::Weg(i), *halt);
            let hoehe = i == Messweg::Duck as usize || i == Messweg::Weich as usize;
            let folge = if hoehe { kurz } else { rest };
            *halt = if *halt < 1.0e-6 { 0.0 } else { *halt * folge };
        }
    }
}

/// Was die Mixerseite neben den Spuren misst, in der Reihenfolge des Drahts.
#[derive(Debug, Clone, Copy)]
enum Messweg {
    Raum,
    Delay,
    Glanz,
    Summe,
    Duck,
    /// Die Höhe des Weichens.
    Weich,
}
pub const MESSWEGE: usize = 6;

/// Ein Platz der Messung beim Ablesen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Messplatz {
    Spur(usize),
    Weg(usize),
}

impl Messplatz {
    /// Die fertige Summe des Sequenzers.
    pub const SUMME: Self = Self::Weg(Messweg::Summe as usize);
}

/// Spitzen je Spur und je Weg, mit Rückfall gehalten. Nur gerechnet, solange eine Mixerseite sie abfragt.
#[derive(Debug)]
struct Messung {
    an: bool,
    /// Die Spuren mit einer Live-Ansicht, ein Bit je Spur, und ihre Werte im laufenden Frame.
    live: u64,
    live_werte: [(f32, f32); MAX_STIMMEN],
    /// Ob eine Live-Ansicht die Musik ohne die Kick zeigt, und ihr Wert im laufenden Frame.
    ohne_kick: bool,
    ohne_kick_wert: (f32, f32),
    /// `an` oder `live`: der eine Vergleich, den eine Spur kostet, solange niemand zusieht.
    hoert: bool,
    stimmen: [f32; MAX_STIMMEN],
    wege: [f32; MESSWEGE],
}

impl Messung {
    #[inline]
    fn weg(&mut self, weg: Messweg, links: f32, rechts: f32) {
        if self.an
            && let Some(halt) = self.wege.get_mut(weg as usize)
        {
            *halt = halt.max(links.abs()).max(rechts.abs());
        }
    }
}
