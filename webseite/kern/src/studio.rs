//! Das kleine Studio im Browser: Spuren mit Gerätestimmen, ein Muster oder ein ganzes Stück im Takt, Fahrten, Raum, Echo, Pumpen und die
//! Summenkette.
//!
//! Es spielt die Geräte nach denselben Regeln wie `engine/src/audio/sequenzer/polyphonie.rs` (`starte_geraet`): erst binden,
//! dann übernehmen, sonst ausklingen lassen und neu anschlagen; der Deckel mehrstimmiger Klangarten nimmt den ältesten Ton. Was es
//! nicht kann, sagt der Name: keine Aufnahmen, und je Spur nur Isolator und Verzerrer.
//!
//! Auf demselben Frame enden erst Noten, dann beginnen Fahrten, dann Noten (`ORDER_*` in `engine/src/projekt/planung/compiler.rs`). Takt
//! und Metallphasen zählen wie dort ab dem Anfang, nicht ab dem Öffnen der Seite.

use crate::audio::dsp::{
    Clubfilter, Clubhall, DELAY_REGLER, DUCK_REGLER, DistortionChain, DuckZiel, Duckkurve,
    HALL_REGLER, HP_REGLER, Hochpass, SUMME_SAUBER, Spureffekt, Summenkette, Taktdelay,
    VERZERRER_REGLER,
};
use crate::audio::geraete::{
    GERAET_PARAM_MAX, GeraeteStimme, GeraeteZustand, Innen, Metallquelle, Takt, ThanatosTafeln,
    bausteine::splitmix32, kokytos_gut::Schnipselgut, metallbank::Metalltabellen, thanatos_tafeln,
};
use crate::audio::sequenzer::fahrten::Fahrten;
use crate::bahnen::{Auftrag, Bahn, PEGEL, Ziel};
use crate::projekt::planung::FAHRT_LINEAR;
use crate::spur::{Seiten, Spur, Wege};
use std::ops::Range;
use std::sync::Arc;

pub const SPUREN: usize = 64;
/// So viele Töne klingen zugleich, dazu die, die gerade weich ausgehen.
const STIMMEN: usize = 64;
const ABLOESUNG: usize = 32;
/// Der Speicher eines Stimmenplatzes, wie in der Engine.
const LEITUNG: usize = 16_384;
/// So lange klingt ein abgelöster Ton aus (Sekunden): die Kosinusrampe der Gerätestimmen in der Engine.
const ABLOESE_S: f32 = 0.002;
pub const BLOCK: usize = 128;
/// Platz für die Noten eines Musters; ein ganzes Stück holt sich mehr ([`Studio::platz_fuer`]).
pub const EREIGNISSE: usize = 8_192;
/// So viele Quellen lassen sich zugleich ansehen, und unter dieser Nummer die Summe.
pub const FENSTER: usize = 6;
pub const SUMME: usize = 254;
/// Vor der Summe, wie `SEQ_GRUNDPEGEL`.
const GRUNDPEGEL: f32 = 0.8;
/// Ein Viertel hat 960 Ticks.
const TICKS: f64 = 960.0;
/// So lange (Sekunden) gilt ein Ton als eben erst angeschlagen: Dann gehört er zum selben Akkord wie der nächste und gleitet
/// nicht zu ihm (`AKKORD_RAMPEN` der Engine: zwölf Rampen zu 2 ms).
const AKKORD_S: f32 = 0.024;
/// Ein liegender Ton setzt mitten in ihm ein, wenn noch so viele Ticks kommen; darunter wäre es ein Stummel.
const EINSTIEG: f64 = 240.0;
/// Kürzer (Ticks) ist kein Muster und kein Kreis.
const KUERZESTES: f64 = 240.0;
/// So lange (Sekunden) blendet eine Fahrt ein, der die Hand ihren Regler zurückgibt.
const UEBERGABE_S: f32 = 0.040;
/// So lange (Sekunden) rechnet die Mischung vor dem ersten Ton stumm, bis jeder Regler steht: wie vor einem Render der Engine.
const EINSCHWINGEN_S: f64 = 0.4;
const KEIN_TON: u8 = u8::MAX;

/// Eine Note. Aufsteigend nach `tick` geordnet; auf demselben Tick zählt die Reihenfolge.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Ereignis {
    pub tick: u32,
    /// Länge in Ticks; 0 heißt: Der Klang bestimmt sein Ende selbst (Trommel).
    pub laenge: u32,
    pub spur: u8,
    pub note: u8,
    pub staerke: u8,
    /// Welche Silbe der Aufnahme sie singt, ab 1; 0: Das Gerät entscheidet.
    pub silbe: u8,
}

#[derive(Clone, Copy)]
pub struct Anschlag {
    pub spur: usize,
    pub note: u8,
    pub staerke: u8,
    /// Negativ hält eine Hand, bis [`Studio::note_aus`] kommt.
    pub rest: i64,
    pub silbe: u8,
    /// Die Länge der Note in Ticks; 0, wenn sie schon länger liegt.
    pub laenge: u32,
    pub stelle: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Haltung {
    Frei,
    Gehalten,
    Losgelassen,
    Ablösung,
}

struct Stimme {
    haltung: Haltung,
    spur: u8,
    note: u8,
    staerke: u8,
    vorher: u8,
    /// Ihr Speicher in [`Studio::leitungen`]. Er zieht mit ihr um.
    leitung: u8,
    /// Wie [`Anschlag::rest`].
    rest: i64,
    alter: u64,
    reihe: u64,
    /// Ihre Spitze im letzten Stück: Wenn eine weichen muss, dann die leiseste.
    betrag: f32,
    rampe: usize,
    zustand: GeraeteZustand,
}

impl Stimme {
    fn loslassen(&mut self) {
        self.zustand.loslassen();
        self.haltung = Haltung::Losgelassen;
    }

    /// Hält sie eine Note des Laufs, deren Ende feststeht?
    fn haelt_note(&self) -> bool {
        self.haltung == Haltung::Gehalten && self.rest >= 0 && self.rest != i64::MAX
    }
}

pub struct Studio {
    fs: f32,
    pub spuren: Vec<Spur>,
    stimmen: Vec<Stimme>,
    leitungen: Vec<f32>,
    /// Die Kosinusrampe einer Ablösung, von 1 an abwärts.
    rampe: Vec<f32>,
    reihe: u64,
    metall: &'static Metalltabellen,
    thanatos: &'static ThanatosTafeln,
    // Lauf
    bpm: f64,
    laeuft: bool,
    frame: i64,
    /// Dieser Tick, über alle Umläufe gezählt, liegt auf diesem Frame. Nur ein anderes Tempo setzt ihn neu.
    anker: (f64, i64),
    /// Die Ticks aller fertigen Umläufe.
    basis: f64,
    muster_ticks: f64,
    /// Nur diese Ticks laufen rund.
    kreis: Option<(f64, f64)>,
    /// Am Ende des Stücks hält der Lauf an, statt von vorn zu beginnen.
    einmal: bool,
    ereignisse: Vec<Ereignis>,
    zahl: usize,
    zeiger: usize,
    /// Die Länge der längsten Note: So weit zurück kann etwas liegen.
    laengste: f64,
    bahnen: Vec<Bahn>,
    // Wege
    raum: Clubhall,
    echo: Taktdelay,
    /// Hochpass und Pumpen hinter Raum und Echo.
    rueckweg: Hochpass,
    rueckweg_duck: DuckZiel,
    kurve: Duckkurve,
    schluessel: u8,
    /// Der Filter über alles außer der Kick (`clubfilter.*`).
    club: Clubfilter,
    summe: Summenkette,
    laut: f32,
    laut_ziel: f32,
    bus: Seiten,
    vorbei: Seiten,
    raumbus: Seiten,
    echobus: Seiten,
    hoehe: [f32; BLOCK],
    ton: Seiten,
    pub links: [f32; BLOCK],
    pub rechts: [f32; BLOCK],
    // Bilder
    pub fenster: [usize; FENSTER],
    /// Der Ton jeder angesehenen Quelle in diesem Block, links und rechts verschachtelt.
    pub gesehen: [[[f32; 2]; BLOCK]; FENSTER],
    /// Die höchste Spitze jeder Spur, seit jemand hinsah; danach die Summe links und rechts.
    pub gipfel: [f32; SPUREN + 2],
}

fn stille() -> GeraeteZustand {
    GeraeteZustand::neu(GeraeteStimme::DrumKick, 48_000.0)
}

fn neue_summe(fs: f32) -> Summenkette {
    let mut summe = Summenkette::neu(fs);
    summe.setze_fassung(2);
    summe.preset(&SUMME_SAUBER);
    summe.setze_aktiv(true);
    summe
}

impl Studio {
    pub fn neu(fs: f32) -> Self {
        let rampe = ((ABLOESE_S * fs).round() as usize).max(1);
        let mut s = Self {
            fs,
            spuren: (0..SPUREN).map(|i| Spur::neu(i, fs)).collect(),
            stimmen: (0..STIMMEN + ABLOESUNG)
                .map(|i| Stimme {
                    haltung: Haltung::Frei,
                    spur: 0,
                    note: 0,
                    staerke: 0,
                    vorher: KEIN_TON,
                    leitung: i as u8,
                    rest: 0,
                    alter: 0,
                    reihe: 0,
                    betrag: 0.0,
                    rampe: 0,
                    zustand: stille(),
                })
                .collect(),
            leitungen: vec![0.0; LEITUNG * (STIMMEN + ABLOESUNG)],
            rampe: (0..rampe)
                .map(|k| 0.5 * (1.0 + (core::f32::consts::PI * k as f32 / rampe as f32).cos()))
                .collect(),
            reihe: 0,
            metall: Metalltabellen::fuer(fs),
            thanatos: thanatos_tafeln(),
            bpm: 132.0,
            laeuft: false,
            frame: 0,
            anker: (0.0, 0),
            basis: 0.0,
            muster_ticks: 3_840.0,
            kreis: None,
            einmal: false,
            ereignisse: vec![Ereignis::default(); EREIGNISSE],
            zahl: 0,
            zeiger: 0,
            laengste: 0.0,
            bahnen: Vec::new(),
            raum: Clubhall::neu(fs),
            echo: Taktdelay::neu(fs),
            rueckweg: Hochpass::neu(fs),
            rueckweg_duck: DuckZiel::neu(fs),
            kurve: Duckkurve::neu(fs),
            schluessel: u8::MAX,
            club: Clubfilter::fuer_mix(fs),
            summe: neue_summe(fs),
            laut: 1.0,
            laut_ziel: 1.0,
            bus: Seiten::STILL,
            vorbei: Seiten::STILL,
            raumbus: Seiten::STILL,
            echobus: Seiten::STILL,
            hoehe: [0.0; BLOCK],
            ton: Seiten::STILL,
            links: [0.0; BLOCK],
            rechts: [0.0; BLOCK],
            fenster: [usize::MAX; FENSTER],
            gesehen: [[[0.0; 2]; BLOCK]; FENSTER],
            gipfel: [0.0; SPUREN + 2],
        };
        // Die Mischung, mit der die Seite beginnt. Ein Stück bringt seine eigene mit ([`Self::grundstellung`]).
        for (k, w) in [
            ("hall.decaySeconds", 3.0),
            ("hall.predelayMs", 40.0),
            ("hall.lowCutHz", 350.0),
            ("delay.timeBeats", 0.75),
            ("delay.feedback", 0.35),
            ("delay.fbHighPassHz", 320.0),
            ("delay.fbLowPassHz", 6_500.0),
            ("duck.attackMs", 1.0),
            ("duck.holdMs", 15.0),
            ("duck.releaseMs", 112.0),
            ("duck.curve", 0.3),
            ("duck.depthDb", 4.0),
        ] {
            s.setze_effekt(k, w);
        }
        s
    }

    // ── Umstellen (zwischen zwei Blöcken) ──────────────────────────────────

    /// Alles auf Anfang wie ein leeres Projekt im Programm (`Mix::grundstellung`): keine Spuren, keine Töne, kein Nachklang, jeder Regler
    /// der Mischung auf der Vorgabe seiner Tafel, kein Pumpen.
    pub fn grundstellung(&mut self) {
        let fs = self.fs;
        self.laeuft = false;
        for s in &mut self.stimmen {
            s.haltung = Haltung::Frei;
        }
        self.spuren = (0..SPUREN).map(|i| Spur::neu(i, fs)).collect();
        (self.zahl, self.zeiger, self.laengste) = (0, 0, 0.0);
        self.bahnen = Vec::new();
        (self.kreis, self.einmal) = (None, false);
        self.schluessel = u8::MAX;
        self.raum = Clubhall::neu(fs);
        self.echo = Taktdelay::neu(fs);
        self.echo.setze_tempo(self.bpm as f32);
        self.rueckweg = Hochpass::neu(fs);
        self.rueckweg_duck = DuckZiel::neu(fs);
        self.kurve = Duckkurve::neu(fs);
        self.club = Clubfilter::fuer_mix(fs);
        self.summe = neue_summe(fs);
        for tafel in [
            &HALL_REGLER[..],
            &DELAY_REGLER[..],
            &DUCK_REGLER[..],
            &HP_REGLER[..],
        ] {
            for r in tafel {
                self.setze_effekt(r.kennung, r.vorgabe);
            }
        }
    }

    /// Rechnet die Mischung stumm, bis kein Regler mehr gleitet: nach dem Umstellen eines ganzen Stücks, vor seinem ersten Ton.
    pub fn schwinge_ein(&mut self) {
        if self.laeuft || self.klingende() > 0 {
            return;
        }
        let mut offen = (f64::from(self.fs) * EINSCHWINGEN_S).ceil() as usize;
        while offen > 0 {
            let n = offen.min(BLOCK);
            self.rechne(n);
            offen -= n;
        }
        self.gipfel = [0.0; SPUREN + 2];
    }

    /// Belegt eine Spur mit einer Klangart; `None` macht sie frei.
    pub fn setze_art(&mut self, spur: usize, art: Option<GeraeteStimme>) {
        self.loese_spur(spur);
        if let Some(s) = self.spuren.get_mut(spur) {
            s.belege(art);
            self.bahnen.retain(|b| usize::from(b.ziel.spur) != spur);
        }
    }

    pub fn art(&self, spur: usize) -> Option<GeraeteStimme> {
        self.spuren.get(spur)?.art
    }

    pub fn setze_wert(&mut self, spur: usize, platz: usize, wert: f32) {
        if let Some(s) = self.spuren.get_mut(spur) {
            s.setze_wert(platz, wert);
        }
    }

    /// Ein Regler unter der Hand ([`Spur::ziehe`]).
    pub fn ziehe_wert(&mut self, spur: usize, platz: usize, wert: f32) {
        if let Some(s) = self.spuren.get_mut(spur) {
            s.ziehe(platz, wert);
        }
    }

    /// Gibt einen Regler (`platz`), den Pegel ([`PEGEL`]) oder alles (jede andere zu große Zahl) an die Fahrten der Spur zurück.
    pub fn gib_zurueck(&mut self, spur: usize, platz: usize) {
        let dauer = (UEBERGABE_S * self.fs) as u32;
        let Some(s) = self.spuren.get_mut(spur) else {
            return;
        };
        let einer = platz < GERAET_PARAM_MAX;
        if !einer {
            let bahn = self
                .bahnen
                .iter()
                .find(|b| usize::from(b.ziel.spur) == spur && b.ziel.platz == PEGEL)
                .filter(|_| self.laeuft);
            s.gib_pegel_zurueck(bahn.and_then(Bahn::zuletzt));
        }
        let plaetze = match (einer, platz == usize::from(PEGEL)) {
            (true, _) => platz..platz + 1,
            (false, true) => 0..0,
            (false, false) => 0..GERAET_PARAM_MAX,
        };
        for platz in plaetze {
            s.gib_zurueck(platz, dauer);
        }
    }

    /// Siehe [`Spur::setze_zug`].
    pub fn setze_zug(&mut self, spur: usize, zug: [f32; 6]) {
        if let Some(s) = self.spuren.get_mut(spur) {
            s.setze_zug(zug);
        }
    }

    pub fn setze_stumm(&mut self, spur: usize, an: bool) {
        if let Some(s) = self.spuren.get_mut(spur) {
            s.stumm = an;
        }
    }

    /// Zu heißt: Sie spielt weiter, man hört sie nur nicht ([`Spur::setze_tor`]).
    pub fn setze_tor(&mut self, spur: usize, offen: bool) {
        if let Some(s) = self.spuren.get_mut(spur) {
            s.setze_tor(offen);
        }
    }

    /// Spuren derselben Gruppe schneiden einander ab (offene und geschlossene Hat). 0: keine.
    pub fn setze_gruppe(&mut self, spur: usize, gruppe: u8) {
        if let Some(s) = self.spuren.get_mut(spur) {
            s.gruppe = gruppe;
        }
    }

    /// Der Anfang ihres Zufalls: Jeder Start und jeder Umlauf stellt ihn so, als wäre das Stück bis dorthin gelaufen. Dann klingt jeder
    /// Schlag wie im Programm.
    pub fn setze_saat(&mut self, spur: usize, saat: u32) {
        if let Some(s) = self.spuren.get_mut(spur) {
            (s.saat_anfang, s.saat) = (saat, saat.max(1));
        }
    }

    pub fn setze_eq(&mut self, spur: usize, faktoren: [f32; 3]) {
        let fs = self.fs;
        if let Some(s) = self.spuren.get_mut(spur) {
            s.setze_eq(faktoren, fs);
        }
    }

    /// Der Verzerrer der Spur mit allen Reglern seiner Tafel; `None` nimmt ihn weg.
    pub fn setze_kette(&mut self, spur: usize, werte: Option<&[f32; VERZERRER_REGLER]>) {
        let rate = self.fs as u32;
        if let Some(s) = self.spuren.get_mut(spur) {
            s.setze_kette(werte.map(|w| DistortionChain::neu(rate, w)));
        }
    }

    pub fn setze_kettenwert(&mut self, spur: usize, platz: usize, wert: f32) {
        if let Some(s) = self.spuren.get_mut(spur) {
            s.setze_kettenwert(platz, wert);
        }
    }

    pub fn setze_gut(&mut self, spur: usize, gut: Arc<Schnipselgut>) {
        self.loese_spur(spur);
        if let Some(s) = self.spuren.get_mut(spur) {
            s.gut = Some(gut);
        }
    }

    /// Wessen Schlag das Pumpen auslöst; 255: niemand. Diese Spur läuft auch am Clubfilter vorbei.
    pub fn setze_schluessel(&mut self, spur: u8) {
        self.schluessel = spur;
    }

    pub fn setze_lautstaerke(&mut self, wert: f32) {
        self.laut_ziel = wert.clamp(0.0, 1.0);
    }

    /// Ein Regler von Raum, Echo, ihrem Hochpass, Pumpen, Clubfilter oder Summe, mit den Namen des Programms. `duck.depthDb` ist die Tiefe,
    /// um die Raum und Echo der Kick weichen. `summe.an` schaltet die ganze Summenkette: Zum Messen einer Mischung muss sie aus sein.
    pub fn setze_effekt(&mut self, kennung: &str, wert: f32) -> bool {
        if kennung == "summe.an" {
            self.summe.setze_aktiv(wert > 0.5);
            return true;
        }
        if kennung == "duck.depthDb" {
            self.rueckweg_duck.setze_tiefe_db(wert);
            return wert.is_finite();
        }
        if kennung.starts_with("clubfilter.") {
            // Klingt gerade etwas, fährt der Filter aus der Mitte los, statt zu springen.
            if self.klingende() > 0 {
                self.club.wecke();
            }
            return self.club.setze(kennung, wert);
        }
        self.raum.setze(kennung, wert)
            || self.echo.setze(kennung, wert)
            || self.kurve.setze(kennung, wert)
            || self.rueckweg.setze(kennung, wert)
            || self.summe.setze(kennung, wert)
    }

    pub fn setze_tempo(&mut self, bpm: f64) {
        if bpm.is_finite() {
            let vorher = self.bpm;
            // Bis hierher zählte der Lauf im alten Tempo, ab hier zählt er im neuen weiter.
            self.anker = (self.tick_im_lauf(), self.frame);
            self.bpm = bpm.clamp(40.0, 240.0);
            // Liegende Noten enden an derselben Stelle im Takt, nicht nach derselben Zeit.
            for s in self.stimmen.iter_mut().filter(|s| s.haelt_note()) {
                s.rest = (s.rest as f64 * vorher / self.bpm) as i64;
            }
            self.echo.setze_tempo(self.bpm as f32);
            let takt = self.takt(self.stelle());
            for s in self
                .stimmen
                .iter_mut()
                .filter(|s| s.haltung != Haltung::Frei)
            {
                s.zustand.setze_tempo(takt);
            }
            if self.laeuft {
                self.stelle_bahnen(u64::MAX);
            }
        }
    }

    pub fn ereignisse_mut(&mut self) -> &mut [Ereignis] {
        &mut self.ereignisse
    }

    /// Platz für `zahl` Noten. Was schon dort liegt, bleibt.
    pub fn platz_fuer(&mut self, zahl: usize) -> &mut [Ereignis] {
        if self.ereignisse.len() < zahl {
            self.ereignisse.resize(zahl, Ereignis::default());
        }
        &mut self.ereignisse
    }

    /// Ein neues Muster, auch mitten im Lauf: Der Kopf bleibt, wo er ist.
    pub fn setze_muster(&mut self, zahl: usize, ticks: f64) {
        self.zahl = zahl.min(self.ereignisse.len());
        self.laengste = self.ereignisse[..self.zahl]
            .iter()
            .map(|e| f64::from(e.laenge))
            .fold(0.0, f64::max);
        self.muster_ticks = ticks.max(KUERZESTES);
        self.basis += (self.lage() / self.muster_ticks).floor().max(0.0) * self.muster_ticks;
        self.zeiger = self.erste_ab_hier();
        if self.laeuft {
            self.gleiche_liegende_ab(self.kreis.is_none());
        }
    }

    /// Neue Fahrten für die Spuren, von denen hier Bahnen kommen, auch mitten im Lauf: Dort gelten nur noch diese, und Regler, die eine Hand
    /// hält, bekommen sie zurück. Alle anderen Spuren behalten ihre.
    pub fn setze_bahnen(&mut self, bahnen: Vec<Bahn>) {
        let mut neue = 0u64;
        for b in &bahnen {
            neue |= spurbit(b.ziel.spur);
        }
        self.bahnen.retain(|b| neue & spurbit(b.ziel.spur) == 0);
        self.bahnen.extend(bahnen);
        for (i, s) in self.spuren.iter_mut().enumerate() {
            if neue >> i & 1 == 0 {
                continue;
            }
            let faehrt = |b: &Bahn| usize::from(b.ziel.spur) == i && b.ziel.platz != PEGEL;
            s.fahrten = self
                .bahnen
                .iter()
                .any(faehrt)
                .then(|| Box::new(Fahrten::neu()));
            s.hand = 0;
            s.loese_pegelfahrt();
            s.neu = true;
        }
        if self.laeuft {
            self.stelle_bahnen(neue);
        }
    }

    /// Nur die Ticks von `von` bis `bis` laufen rund; ohne Länge läuft wieder alles. Steht der Kopf dahinter, springt er gleich hinein, auf
    /// denselben Schlag; davor läuft er hinein.
    pub fn setze_kreis(&mut self, von: f64, bis: f64) {
        let bis = bis.min(self.muster_ticks);
        self.kreis = (von >= 0.0 && bis - von >= KUERZESTES).then_some((von, bis));
    }

    /// Am Ende des Stücks anhalten, statt von vorn zu beginnen. Im Kreis gilt das nicht.
    pub fn setze_einmal(&mut self, an: bool) {
        self.einmal = an;
    }

    // ── Lauf ───────────────────────────────────────────────────────────────

    /// Ab dieser Stelle (Ticks): Fahrten stehen richtig, liegende Töne setzen ein, und der Zufall steht, wo er nach allem davor stünde. Läuft
    /// schon etwas, geht es dabei weich aus.
    pub fn starte(&mut self, tick: f64) {
        if self.laeuft {
            for i in 0..STIMMEN {
                if self.stimmen[i].haltung != Haltung::Frei && self.stimmen[i].rest >= 0 {
                    self.loese(i);
                }
            }
        }
        (self.anker, self.basis) = ((0.0, 0), 0.0);
        self.frame = self.frame_von(if tick.is_finite() {
            tick.clamp(0.0, self.muster_ticks - 1.0)
        } else {
            0.0
        });
        self.zeiger = self.erste_ab_hier();
        self.stelle_zufall();
        self.laeuft = true;
        self.stelle_bahnen(u64::MAX);
        if self.frame > 0 {
            self.gleiche_liegende_ab(false);
        }
    }

    pub fn halte(&mut self) {
        self.laeuft = false;
        for s in &mut self.stimmen {
            if s.haltung == Haltung::Gehalten {
                s.loslassen();
            }
        }
    }

    pub fn rate(&self) -> f32 {
        self.fs
    }

    pub fn laeuft(&self) -> bool {
        self.laeuft
    }

    /// Ticks je Frame.
    fn je_frame(&self) -> f64 {
        self.bpm * TICKS / (60.0 * f64::from(self.fs))
    }

    /// Wo der Lauf steht, in Ticks über alle Umläufe.
    fn tick_im_lauf(&self) -> f64 {
        self.anker.0 + (self.frame - self.anker.1) as f64 * self.je_frame()
    }

    /// Wo der Kopf im Stück steht, in Ticks.
    pub fn lage(&self) -> f64 {
        self.tick_im_lauf() - self.basis
    }

    /// Der Frame, auf dem ein Tick des laufenden Umlaufs liegt.
    fn frame_von(&self, tick: f64) -> i64 {
        self.anker.1 + ((self.basis + tick - self.anker.0) / self.je_frame()).round() as i64
    }

    /// Von wo bis wo der Lauf rundläuft, in Ticks.
    fn umlauf(&self) -> (f64, f64) {
        self.kreis.unwrap_or((0.0, self.muster_ticks))
    }

    /// Die erste Note, die nicht vor der Stelle liegt.
    fn erste_ab_hier(&self) -> usize {
        self.ereignisse[..self.zahl]
            .partition_point(|e| self.frame_von(f64::from(e.tick)) < self.frame)
    }

    /// Stellt den Zufall so, als wäre das Stück bis hierher gelaufen: Jeder Anschlag davor hat an dem seiner Spur einmal gezogen. Darum
    /// klingt auch jede Runde gleich.
    fn stelle_zufall(&mut self) {
        for s in &mut self.spuren {
            if s.saat_anfang != 0 {
                s.saat = s.saat_anfang;
            }
        }
        for e in &self.ereignisse[..self.zeiger] {
            if let Some(s) = self.spuren.get_mut(usize::from(e.spur))
                && s.saat_anfang != 0
                && e.staerke > 0
            {
                s.saat = splitmix32(s.saat);
            }
        }
    }

    /// Wo im Lauf ein Tick des Stücks liegt, für alles, was mit dem Takt schwingt: Umläufe zählen weiter, im Kreis klingt jede Runde wie die
    /// Stelle im Stück.
    fn stelle_von(&self, tick: f64) -> f64 {
        tick + if self.kreis.is_none() {
            self.basis
        } else {
            0.0
        }
    }

    /// Die Stelle des Kopfs ([`Self::stelle_von`]). Ohne Lauf gibt es kein Raster: Eine Taste zählt ab sich selbst.
    pub fn stelle(&self) -> f64 {
        if self.laeuft {
            self.stelle_von(self.lage())
        } else {
            0.0
        }
    }

    /// Der Frame im Lauf an einer Stelle (`frame_im_lauf` der Engine): nach einem Tempowechsel dieselbe musikalische Stelle im
    /// neuen Tempo.
    fn frame_im_lauf(&self, stelle: f64) -> u64 {
        (stelle / self.je_frame()).round() as u64
    }

    fn takt(&self, stelle: f64) -> Takt {
        Takt::neu(self.bpm, f64::from(self.fs), self.frame_im_lauf(stelle))
    }

    fn quelle(&self, stelle: f64) -> Metallquelle {
        Metallquelle {
            frame: self.frame_im_lauf(stelle),
            takt: self.takt(stelle),
            tabellen: Some(self.metall),
            thanatos: Some(self.thanatos),
        }
    }

    /// Wo in der Notenliste etwas stehen kann, das hier noch klingt: die längste Note weit zurück. `naht`: dazu dasselbe vom Ende des Musters
    /// her, denn eine Note darf über die Naht reichen. Je Bereich, um wie viele Ticks seine Noten zurückliegen.
    fn nahe_noten(&self, naht: bool) -> [(Range<usize>, f64); 2] {
        let frueheste = |stelle: f64| {
            self.ereignisse[..self.zahl]
                .partition_point(|e| f64::from(e.tick) + 1.0 < stelle - self.laengste)
        };
        let lage = self.lage();
        let hinten = if naht {
            frueheste(lage + self.muster_ticks)..self.zahl
        } else {
            0..0
        };
        [
            (hinten, self.muster_ticks),
            (frueheste(lage)..self.zeiger, 0.0),
        ]
    }

    /// Eine Note genau an der Stelle kommt gleich erst.
    fn bleibt(&self, e: &Ereignis, zurueck: f64) -> Option<i64> {
        let ab = f64::from(e.tick) - zurueck;
        let bis = self.frame_von(ab + f64::from(e.laenge));
        (self.frame_von(ab) < self.frame && self.frame < bis).then_some(bis - self.frame)
    }

    /// Vergleicht die liegenden Noten der Stelle mit dem, was klingt: Was hier nicht liegt, wird losgelassen; was fehlt, setzt ein. Echtzeit.
    fn gleiche_liegende_ab(&mut self, naht: bool) {
        let bereiche = self.nahe_noten(naht);
        for i in 0..STIMMEN {
            if !self.stimmen[i].haelt_note() {
                continue;
            }
            let (spur, note) = (self.stimmen[i].spur, self.stimmen[i].note);
            let bleibt = bereiche.iter().find_map(|(bereich, zurueck)| {
                self.ereignisse[bereich.clone()]
                    .iter()
                    .filter(|e| e.spur == spur && e.note == note)
                    .find_map(|e| self.bleibt(e, *zurueck))
            });
            match bleibt {
                Some(rest) => self.stimmen[i].rest = rest,
                None => self.stimmen[i].loslassen(),
            }
        }
        let mindestens = (EINSTIEG / self.je_frame()) as i64;
        for (bereich, zurueck) in bereiche {
            for k in bereich {
                let e = self.ereignisse[k];
                let spur = usize::from(e.spur);
                if !self.art(spur).is_some_and(GeraeteStimme::haelt_ton) {
                    continue;
                }
                let Some(rest) = self.bleibt(&e, zurueck).filter(|r| *r >= mindestens) else {
                    continue;
                };
                let klingt = self.stimmen[..STIMMEN]
                    .iter()
                    .any(|s| s.haelt_note() && usize::from(s.spur) == spur && s.note == e.note);
                if klingt {
                    continue;
                }
                // Ihr Zufall ist schon gezählt: Sie klingt wie von vorn gespielt, und der nächste Schlag auch.
                let s = &mut self.spuren[spur];
                let weiter = s.saat;
                if s.saat_anfang != 0 {
                    s.saat = zufall_nach(s.saat_anfang, spur, &self.ereignisse[..k]);
                }
                self.note_an(Anschlag {
                    spur,
                    note: e.note,
                    staerke: e.staerke,
                    rest,
                    silbe: e.silbe,
                    laenge: 0,
                    stelle: self.stelle(),
                });
                let s = &mut self.spuren[spur];
                if s.saat_anfang != 0 {
                    s.saat = weiter;
                }
            }
        }
    }

    /// Stellt die Fahrten dieser Spuren (ein Bit je Spur) an die Stelle, an der der Lauf steht.
    fn stelle_bahnen(&mut self, spuren: u64) {
        let (tick, je_frame) = (self.lage(), self.je_frame());
        for k in 0..self.bahnen.len() {
            let ziel = self.bahnen[k].ziel;
            if spuren & spurbit(ziel.spur) == 0 {
                continue;
            }
            if let Some(auftrag) = self.bahnen[k].stelle(tick, je_frame) {
                self.fahre(ziel, auftrag);
            }
        }
    }

    /// Eine Bahn sagt, was ab hier gilt.
    fn fahre(&mut self, ziel: Ziel, auftrag: Auftrag) {
        let spur = usize::from(ziel.spur);
        let (von, bis, t0, ende) = match auftrag {
            Auftrag::Steht(wert) => (wert, wert, 1.0, self.frame),
            Auftrag::Faehrt { von, bis, t0, ende } => {
                (von, bis, t0, self.frame_von(f64::from(ende)))
            }
            Auftrag::Frei => {
                if let Some(s) = self.spuren.get_mut(spur) {
                    s.pegel_auf_grund();
                }
                return;
            }
        };
        let Some(s) = self.spuren.get_mut(spur) else {
            return;
        };
        if ziel.platz == PEGEL {
            s.fahre_pegel(bis);
        } else if let Some(f) = &mut s.fahrten {
            let frames = u32::try_from(ende - self.frame).unwrap_or(0);
            f.starte(
                0,
                ziel.platz,
                ziel.log,
                ziel.stufen,
                FAHRT_LINEAR,
                frames,
                von,
                bis,
                t0,
                1.0,
            );
            self.gib_werte(spur, false);
        }
    }

    // ── Töne ───────────────────────────────────────────────────────────────

    /// Gibt die Regler einer Spur an ihre klingenden Töne. Nur die Hand erreicht auch Trommeln und Styx im Klingen: Eine Fahrt hören sie am
    /// nächsten Schlag (`gib_zeile_an_instanzen` der Engine).
    fn gib_werte(&mut self, spur: usize, von_hand: bool) {
        let s = &self.spuren[spur];
        let Some(art) = s.art else { return };
        if !von_hand && (!art.hat_tonhoehe() || art.ist_fahrt()) {
            return;
        }
        let (zeile, hand) = s.zeile();
        for st in &mut self.stimmen[..STIMMEN] {
            if st.haltung != Haltung::Frei
                && usize::from(st.spur) == spur
                && st.zustand.stimme() == art
            {
                st.zustand.setze_werte_mit_hand(&zeile, hand);
            }
        }
    }

    /// Ein Platz in der Ablösung für einen Ton, der weichen muss. Ist keiner frei, geht der, der am weitesten ausgeblendet ist.
    fn loese(&mut self, i: usize) {
        if self.stimmen[i].zustand.ruht() {
            self.stimmen[i].haltung = Haltung::Frei;
            return;
        }
        let ziel = (STIMMEN..STIMMEN + ABLOESUNG)
            .find(|&j| self.stimmen[j].haltung == Haltung::Frei)
            .or_else(|| (STIMMEN..STIMMEN + ABLOESUNG).max_by_key(|&j| self.stimmen[j].rampe));
        let Some(j) = ziel else { return };
        // Der ganze Platz tauscht, auch sein Speicher: Dort liegt der Zustand eines großen Modells.
        self.stimmen.swap(i, j);
        (self.stimmen[j].haltung, self.stimmen[j].rampe) = (Haltung::Ablösung, 0);
        self.stimmen[i].haltung = Haltung::Frei;
    }

    fn loese_spur(&mut self, spur: usize) {
        for i in 0..STIMMEN {
            if self.stimmen[i].haltung != Haltung::Frei && usize::from(self.stimmen[i].spur) == spur
            {
                self.loese(i);
            }
        }
    }

    pub fn alles_aus(&mut self) {
        for i in 0..STIMMEN {
            if self.stimmen[i].haltung != Haltung::Frei {
                self.loese(i);
            }
        }
    }

    /// Die Stimme, die am ehesten weichen kann (`waehle_opfer` der Engine): erst losgelassene, dann die leiseste, dann die
    /// älteste. Mit `spur` nur unter deren Tönen.
    fn opfer(&self, spur: Option<usize>) -> Option<usize> {
        (0..STIMMEN)
            .filter(|&i| {
                let s = &self.stimmen[i];
                s.haltung != Haltung::Frei && spur.is_none_or(|k| usize::from(s.spur) == k)
            })
            .min_by(|&a, &b| {
                let (a, b) = (&self.stimmen[a], &self.stimmen[b]);
                (a.haltung == Haltung::Gehalten)
                    .cmp(&(b.haltung == Haltung::Gehalten))
                    .then(a.betrag.total_cmp(&b.betrag))
                    .then(a.reihe.cmp(&b.reihe))
            })
    }

    /// Schlägt eine Note an.
    pub fn note_an(&mut self, was: Anschlag) {
        let Anschlag { spur, staerke, .. } = was;
        let Some(s) = self.spuren.get_mut(spur) else {
            return;
        };
        let Some(art) = s.art else { return };
        if staerke == 0 {
            return;
        }
        s.saat = splitmix32(s.saat);
        if s.stumm {
            return;
        }
        s.anschlaege = s.anschlaege.wrapping_add(1);
        let (saat, (mut werte, _), gruppe) = (s.saat, s.zeile(), s.gruppe);
        art.singe_silbe(&mut werte, was.silbe, was.laenge);
        let quelle = self.quelle(was.stelle);
        if gruppe != 0 {
            for andere in 0..SPUREN {
                if andere != spur && self.spuren[andere].gruppe == gruppe {
                    self.loese_spur(andere);
                }
            }
        }
        if self.schlage_an(was, art, &werte, saat, quelle) && usize::from(self.schluessel) == spur {
            let _ = self.kurve.anschlag(staerke);
        }
    }

    /// Der Weg einer Note zu ihrer Stimme (`starte_geraet` der Engine). Wahr, wenn sie danach klingt.
    fn schlage_an(
        &mut self,
        was: Anschlag,
        art: GeraeteStimme,
        werte: &[f32; GERAET_PARAM_MAX],
        saat: u32,
        quelle: Metallquelle,
    ) -> bool {
        let Anschlag {
            spur,
            note,
            staerke,
            rest,
            ..
        } = was;
        let vorlage = GeraeteZustand::neu(art, self.fs);
        if vorlage.bindet_je_ton()
            && let Some(weicht) = self.gib_ton_zurueck(was, werte, saat, quelle)
        {
            // Der Nachbar sucht weiter, als käme er erst jetzt. Jede Rückgabe löscht das `vorher` ihrer Stimme, also endet das.
            let _ = self.schlage_an(weicht, art, werte, saat, quelle);
            return true;
        }
        // Wer klingt auf dieser Spur? Je Ton bindende Klangarten nehmen den nächstgelegenen, alle anderen den jüngsten.
        let lebt = |s: &Stimme| {
            matches!(s.haltung, Haltung::Gehalten | Haltung::Losgelassen)
                && usize::from(s.spur) == spur
                && !s.zustand.ruht()
        };
        let laufende = if vorlage.bindet_je_ton() {
            self.naechster_gleitender(spur, note)
        } else {
            (0..STIMMEN)
                .filter(|&i| lebt(&self.stimmen[i]))
                .max_by_key(|&i| self.stimmen[i].reihe)
        };
        if let Some(i) = laufende {
            let st = &mut self.stimmen[i];
            let bindet = st.zustand.bindet(st.haltung == Haltung::Gehalten);
            if st.zustand.stimme() == art && (bindet || st.zustand.uebernimmt()) {
                if bindet {
                    st.zustand.binde(note, staerke, werte, saat, quelle);
                } else {
                    st.zustand.anschlag(note, staerke, werte, saat, quelle);
                }
                let vorher = st.note;
                self.uebernimm(i, note, staerke, rest);
                self.stimmen[i].vorher = vorher;
                return true;
            }
        }
        let merkmale = art.merkmale();
        let poly = merkmale.poly_deckel > 1 && !art.einstimmig(werte);
        if !poly {
            self.loese_spur(spur);
        }
        let mut zustand = vorlage;
        zustand.anschlag(note, staerke, werte, saat, quelle);
        if zustand.ruht() {
            return false;
        }
        if zustand.daempft() {
            for s in self.stimmen[..STIMMEN].iter_mut().filter(|s| lebt(s)) {
                s.zustand.daempfe();
            }
        }
        if poly {
            let klingende = self.stimmen[..STIMMEN].iter().filter(|s| lebt(s)).count();
            if klingende >= usize::from(merkmale.poly_deckel)
                && let Some(i) = self.opfer(Some(spur))
            {
                self.loese(i);
            }
        }
        let platz = (0..STIMMEN)
            .find(|&i| self.stimmen[i].haltung == Haltung::Frei)
            .or_else(|| self.opfer(None));
        let Some(i) = platz else { return false };
        if self.stimmen[i].haltung != Haltung::Frei {
            self.loese(i);
        }
        self.stimmen[i].spur = spur as u8;
        self.stimmen[i].zustand = zustand;
        self.uebernimm(i, note, staerke, rest);
        true
    }

    /// Die Stimme `i` gehört ab jetzt dieser Note.
    fn uebernimm(&mut self, i: usize, note: u8, staerke: u8, rest: i64) {
        self.reihe += 1;
        let s = &mut self.stimmen[i];
        (s.note, s.staerke, s.vorher, s.rest) = (note, staerke, KEIN_TON, rest);
        (s.alter, s.reihe, s.haltung) = (0, self.reihe, Haltung::Gehalten);
        // Ein frischer Ton hat noch keine Spitze: Er soll nicht als leisester gelten.
        s.betrag = f32::MAX;
        self.spuren[usize::from(s.spur)].letzte = i;
    }

    fn akkord_frames(&self) -> u64 {
        (AKKORD_S * self.fs) as u64
    }

    /// Der gehaltene Ton, an den `note` bindet: der nächstgelegene, bei gleichem Abstand der älteste.
    fn naechster_gleitender(&self, spur: usize, note: u8) -> Option<usize> {
        let eben = self.akkord_frames();
        (0..STIMMEN)
            .filter(|&i| {
                let s = &self.stimmen[i];
                s.haltung == Haltung::Gehalten
                    && usize::from(s.spur) == spur
                    && s.alter >= eben
                    && s.zustand.bindet(true)
            })
            .min_by_key(|&i| (self.stimmen[i].note.abs_diff(note), self.stimmen[i].reihe))
    }

    /// Ein gemeinsamer Ton zweier Akkorde, der nach seinem Nachbarn kommt. Sie kommt zurück und bleibt liegen.
    fn gib_ton_zurueck(
        &mut self,
        was: Anschlag,
        werte: &[f32; GERAET_PARAM_MAX],
        saat: u32,
        quelle: Metallquelle,
    ) -> Option<Anschlag> {
        let eben = self.akkord_frames();
        let i = self.stimmen[..STIMMEN].iter().position(|s| {
            s.haltung == Haltung::Gehalten
                && usize::from(s.spur) == was.spur
                && s.alter < eben
                && s.vorher == was.note
                && s.note != was.note
        })?;
        let s = &mut self.stimmen[i];
        let weicht = Anschlag {
            note: s.note,
            staerke: s.staerke,
            rest: s.rest,
            ..was
        };
        s.zustand.binde(was.note, was.staerke, werte, saat, quelle);
        self.uebernimm(i, was.note, was.staerke, was.rest);
        Some(weicht)
    }

    pub fn note_aus(&mut self, spur: usize, note: u8) {
        self.lasse_hand_los(spur, |s| s.note == note);
    }

    /// Lässt alle Töne einer Spur los, die eine Hand hält.
    pub fn hand_weg(&mut self, spur: usize) {
        self.lasse_hand_los(spur, |_| true);
    }

    fn lasse_hand_los(&mut self, spur: usize, welche: impl Fn(&Stimme) -> bool) {
        for s in self.stimmen.iter_mut().take(STIMMEN) {
            if s.haltung == Haltung::Gehalten
                && usize::from(s.spur) == spur
                && s.rest < 0
                && welche(s)
            {
                s.loslassen();
            }
        }
    }

    // ── Rechnen ────────────────────────────────────────────────────────────

    /// Echtzeit: `n` Frames nach [`Self::links`] und [`Self::rechts`].
    pub fn rechne(&mut self, n: usize) {
        let n = n.min(BLOCK);
        for b in [
            &mut self.bus,
            &mut self.vorbei,
            &mut self.raumbus,
            &mut self.echobus,
        ] {
            b.leere(0, n);
        }
        for f in &mut self.gesehen {
            f[..n].fill([0.0; 2]);
        }
        let weit = 1.0 - (-(n as f32) / (0.010 * self.fs)).exp();
        for i in 0..SPUREN {
            if self.spuren[i].gleitet != 0 {
                self.spuren[i].gleite(weit);
            }
            if std::mem::take(&mut self.spuren[i].neu) {
                self.gib_werte(i, true);
            }
        }
        let mut da = 0;
        while da < n {
            let bis = if self.laeuft {
                da + self.spiele_faelliges(n - da)
            } else {
                n
            };
            self.stueck(da, bis);
            if self.laeuft {
                self.frame += (bis - da) as i64;
            }
            da = bis;
        }
        self.schliesse(n);
        for s in self
            .stimmen
            .iter_mut()
            .filter(|s| s.haltung != Haltung::Frei)
        {
            s.zustand.saeubere();
        }
        self.spuren.iter_mut().for_each(Spur::saeubere);
        self.raum.saeubere();
        self.echo.saeubere();
        self.rueckweg.saeubere();
        self.summe.saeubere();
        self.kurve.saeubere();
    }

    /// Spielt, was auf diesem Frame liegt, und sagt, wie viele Frames danach nichts kommt (höchstens `hoechstens`).
    fn spiele_faelliges(&mut self, hoechstens: usize) -> usize {
        let mut beendet = false;
        loop {
            let (_, bis) = self.umlauf();
            let ende = self.frame_von(bis);
            let vor_dem_ende = |tick: u32| f64::from(tick) < bis;
            let note = self.ereignisse[..self.zahl]
                .get(self.zeiger)
                .copied()
                .filter(|e| vor_dem_ende(e.tick));
            let note_ab = note.map_or(i64::MAX, |e| self.frame_von(f64::from(e.tick)));
            let bahn = (0..self.bahnen.len())
                .filter_map(|k| Some((self.bahnen[k].naechster_tick()?, k)))
                .filter(|(tick, _)| vor_dem_ende(*tick))
                .min();
            let bahn_ab = bahn.map_or(i64::MAX, |(tick, _)| self.frame_von(f64::from(tick)));
            let naechste = ende.min(note_ab).min(bahn_ab);
            if naechste > self.frame {
                return ((naechste - self.frame) as usize).min(hoechstens);
            }
            if !std::mem::replace(&mut beendet, true) {
                self.beende_faellige();
            }
            if self.frame >= ende {
                if self.einmal && self.kreis.is_none() {
                    self.halte();
                    return hoechstens;
                }
                self.springe();
            } else if let Some((_, k)) = bahn.filter(|_| bahn_ab <= self.frame) {
                let ziel = self.bahnen[k].ziel;
                if let Some(auftrag) = self.bahnen[k].weiter() {
                    self.fahre(ziel, auftrag);
                }
            } else if let Some(e) = note {
                self.zeiger += 1;
                let rest = if e.laenge == 0 {
                    i64::MAX
                } else {
                    let bis = self.frame_von(f64::from(e.tick) + f64::from(e.laenge));
                    (bis - self.frame).max(1)
                };
                self.note_an(Anschlag {
                    spur: usize::from(e.spur),
                    note: e.note,
                    staerke: e.staerke,
                    rest,
                    silbe: e.silbe,
                    laenge: e.laenge,
                    stelle: self.stelle_von(f64::from(e.tick)),
                });
            }
        }
    }

    /// Noten, die genau hier enden, enden vor allem, was hier beginnt: Sonst bände der nächste Ton an sie.
    fn beende_faellige(&mut self) {
        for s in &mut self.stimmen[..STIMMEN] {
            if s.haltung == Haltung::Gehalten && s.rest == 0 {
                s.loslassen();
            }
        }
    }

    /// Der Umlauf ist zu Ende: zurück an seinen Anfang. Was klingt, klingt weiter; im Kreis wird losgelassen, was dort nicht liegt.
    fn springe(&mut self) {
        let (von, bis) = self.umlauf();
        let runden = ((self.lage() - bis) / (bis - von)).floor().max(0.0) + 1.0;
        self.basis += runden * (bis - von);
        self.zeiger = self.erste_ab_hier();
        self.stelle_zufall();
        self.stelle_bahnen(u64::MAX);
        if self.kreis.is_some() {
            self.gleiche_liegende_ab(false);
        }
    }

    /// Alle Stimmen von Frame `ab` bis `bis`, Spur für Spur durch ihren Kanal.
    fn stueck(&mut self, ab: usize, bis: usize) {
        for i in ab..bis {
            self.hoehe[i] = self.kurve.naechstes();
        }
        // Je Spur ein Bit: Wer schweigt, kostet keinen Gang durch die Stimmen.
        let klingende = self
            .stimmen
            .iter()
            .filter(|s| s.haltung != Haltung::Frei)
            .fold(0u64, |m, s| m | 1 << s.spur);
        for spur in 0..SPUREN {
            let klingt = klingende >> spur & 1 != 0;
            let nachklang = !self.spuren[spur].kanal_ruht();
            if klingt || nachklang {
                self.ton.leere(ab, bis);
            }
            if klingt || self.spuren[spur].fahrten.is_some() {
                self.toene(spur, ab, bis, klingt);
            }
            let s = &mut self.spuren[spur];
            if !klingt && !nachklang {
                s.ruhe(bis - ab);
                continue;
            }
            let summe = if spur == usize::from(self.schluessel) {
                &mut self.vorbei
            } else {
                &mut self.bus
            };
            let wege = Wege {
                summe,
                raum: &mut self.raumbus,
                echo: &mut self.echobus,
            };
            let spitze = s.kanal(&mut self.ton, &self.hoehe, ab, bis, wege);
            self.gipfel[spur] = self.gipfel[spur].max(spitze);
            for (f, ziel) in self.fenster.iter().zip(self.gesehen.iter_mut()) {
                if *f == spur {
                    for (i, z) in ziel.iter_mut().enumerate().take(bis).skip(ab) {
                        *z = [self.ton.l[i], self.ton.r[i]];
                    }
                }
            }
        }
    }

    /// Die Töne einer Spur nach [`Self::ton`]. Bewegt eine Fahrt auf einem Frame einen Regler, hören ihn die Töne ab diesem Frame.
    fn toene(&mut self, spur: usize, ab: usize, bis: usize, klingt: bool) {
        let mut von = ab;
        for f in ab..bis {
            let bewegt = self.spuren[spur]
                .fahrten
                .as_deref_mut()
                .is_some_and(|b| b.laeuft() && b.schritt() != 0);
            if bewegt && klingt {
                self.stimmen_der_spur(spur, von, f);
                self.gib_werte(spur, false);
                von = f;
            }
        }
        if klingt {
            self.stimmen_der_spur(spur, von, bis);
        }
    }

    fn stimmen_der_spur(&mut self, spur: usize, ab: usize, bis: usize) {
        if ab >= bis {
            return;
        }
        for i in 0..STIMMEN + ABLOESUNG {
            if self.stimmen[i].haltung != Haltung::Frei && usize::from(self.stimmen[i].spur) == spur
            {
                self.stimme(i, ab, bis);
            }
        }
    }

    fn stimme(&mut self, i: usize, ab: usize, bis: usize) {
        let s = &mut self.stimmen[i];
        let gut = self.spuren[usize::from(s.spur)].gut.as_deref();
        let platz = usize::from(s.leitung) * LEITUNG;
        let leitung = &mut self.leitungen[platz..platz + LEITUNG];
        if s.haltung == Haltung::Ablösung {
            let rampe = &self.rampe[s.rampe..];
            let frames = (bis - ab).min(rampe.len());
            for (f, w) in (ab..).zip(&rampe[..frames]) {
                let (l, r) = s.zustand.naechstes_stereo_aus(leitung, gut);
                self.ton.l[f] += l * w;
                self.ton.r[f] += r * w;
            }
            s.rampe += frames;
            if s.rampe >= self.rampe.len() || s.zustand.ruht() {
                s.haltung = Haltung::Frei;
            }
            return;
        }
        // Bis hierher hält sie jemand, dahinter ist sie los.
        let mut los = bis;
        if s.haelt_note() {
            let gehalten = s.rest.min((bis - ab) as i64);
            s.rest -= gehalten;
            los = ab + gehalten as usize;
        }
        let mut spitze = 0.0f32;
        for (von, zu) in [(ab, los), (los, bis)] {
            for f in von..zu {
                let (l, r) = s.zustand.naechstes_stereo_aus(leitung, gut);
                self.ton.l[f] += l;
                self.ton.r[f] += r;
                spitze = spitze.max(l.abs()).max(r.abs());
            }
            if zu == los && los < bis {
                s.loslassen();
            }
        }
        s.betrag = spitze;
        s.alter += (bis - ab) as u64;
        if s.zustand.ruht() {
            s.haltung = Haltung::Frei;
        }
    }

    /// Raum und Echo dazu, dann Clubfilter und Summenkette.
    fn schliesse(&mut self, n: usize) {
        let glatt = 1.0 - (-1.0 / (0.02 * self.fs)).exp();
        for i in 0..n {
            let (mut l, mut r) = (self.bus.l[i], self.bus.r[i]);
            let (a, b) = self.raum.schritt(self.raumbus.l[i], self.raumbus.r[i]);
            let (c, d) = self.echo.schritt(self.echobus.l[i], self.echobus.r[i]);
            let (a, b) = self.rueckweg.schritt(a + c, b + d);
            let g = self.rueckweg_duck.gewinn(self.hoehe[i]);
            l += a * g;
            r += b * g;
            if !self.club.steht_offen() {
                (l, r) = self.club.schritt(l, r);
            }
            let (l, r) = self.summe.schritt(
                (l + self.vorbei.l[i]) * GRUNDPEGEL,
                (r + self.vorbei.r[i]) * GRUNDPEGEL,
            );
            self.laut += (self.laut_ziel - self.laut) * glatt;
            let (l, r) = (l * self.laut, r * self.laut);
            self.links[i] = if l.is_finite() { l } else { 0.0 };
            self.rechts[i] = if r.is_finite() { r } else { 0.0 };
            self.gipfel[SPUREN] = self.gipfel[SPUREN].max(l.abs());
            self.gipfel[SPUREN + 1] = self.gipfel[SPUREN + 1].max(r.abs());
        }
        for (f, ziel) in self.fenster.iter().zip(self.gesehen.iter_mut()) {
            if *f == SUMME {
                for (i, z) in ziel.iter_mut().enumerate().take(n) {
                    *z = [self.links[i], self.rechts[i]];
                }
            }
        }
    }

    // ── Ansehen ────────────────────────────────────────────────────────────

    /// Was das Gerät dieser Spur gerade rechnet (für die Bilder in seinem Fenster).
    pub fn innen(&self, spur: usize) -> Innen {
        let Some(s) = self.spuren.get(spur) else {
            return Innen::NICHTS;
        };
        let mut innen = Innen::NICHTS;
        if let Some(st) = self.stimmen.get(s.letzte)
            && st.haltung != Haltung::Frei
            && usize::from(st.spur) == spur
        {
            let platz = usize::from(st.leitung) * LEITUNG;
            innen = st
                .zustand
                .innen_aus(&self.leitungen[platz..platz + LEITUNG], s.gut.as_deref());
            if !st.zustand.ruht() {
                innen.seit_s = st.alter as f32 / self.fs;
            }
        }
        innen.anschlaege = s.anschlaege;
        innen
    }

    pub fn klingende(&self) -> usize {
        self.stimmen
            .iter()
            .filter(|s| s.haltung != Haltung::Frei)
            .count()
    }
}

fn spurbit(spur: u8) -> u64 {
    1u64.checked_shl(spur.into()).unwrap_or(0)
}

/// Der Zufall einer Spur, nachdem `davor` gespielt ist: Jeder ihrer Anschläge zieht einmal.
fn zufall_nach(saat: u32, spur: usize, davor: &[Ereignis]) -> u32 {
    davor
        .iter()
        .filter(|e| usize::from(e.spur) == spur && e.staerke > 0)
        .fold(saat, |s, _| splitmix32(s))
}
