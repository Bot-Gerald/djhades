//! Der Renderer des Schnitt-Spielers. Steuerpfad.
//!
//! Ein eigener Thread (`hades-schnitt`) rechnet die Fläche vor dem Abspielkopf her:
//! Er holt leere Blöcke aus dem Pool, füllt sie mit
//! [`crate::schnitt_spieler::rendere_fenster`] und schiebt sie in den Voll-Ring des
//! Callbacks. Er darf allozieren, rechnen und schlafen. In den Voll-Ring gelangen
//! ausschließlich fertige 2048er Blöcke.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::audio::schnitt::{BLOCK_FRAMES, BLOECKE, RendererSeite, SchnittStand, latenz_klasse};
use crate::ressourcen::broker::Laufzeitbroker;
use crate::ressourcen::pcm_stream::{PcmBlock, PcmQuelle, block_anfordern_mit};
use crate::ressourcen::{Jobklasse, Quellschluessel, RessourcenLeihe};
use crate::schnitt_kette::Kette;
use crate::schnitt_spieler::{
    Abspielclip, Abspielliste, Aktivindex, Quelle, rendere_fenster_vorgehalten,
};

/// Regulaer hoechstens so viele Bloecke beim Spieler (Voll-Ring plus Hand).
/// Nur der erste Block einer Uebernahme darf einen freien Poolplatz darueber
/// nutzen; ohne diese Reserve blockierten alte Loopkoepfe die neue Epoche.
pub const MAX_VORAUS: usize = 16;

/// Wie weit hinter der gemeldeten Position eine Änderung frühestens
/// greift — in Blöcken. Vier Blöcke sind rund 170 ms bei 48 kHz.
///
/// Der Renderer bekommt seinen ersten neuen Block erst, wenn der Spieler einen Slot
/// freigibt (bis 43 ms), dazu Poll-Granularität und Last auf dem Rechner; vier
/// Blöcke lassen dafür über 120 ms Luft.
pub const VORLAUF_BLOECKE: u64 = 4;

/// Ab welchem Frame eine laufende Änderung gilt — die eine Zahl, die der
/// Handler dem Spieler (`SchnittEpoche`) und dem Renderer
/// ([`RendererBefehl::Plan`]) nennt.
///
/// - `kopf`: wo der Abspielkopf steht (`SchnittStand::pos`),
/// - `zeiger`: wo der Renderer als Nächstes ansetzt (`plan_fertig_bis`).
pub fn wechselstelle(kopf: u64, zeiger: u64, schleife: Option<(u64, u64)>) -> u64 {
    let vorlauf = VORLAUF_BLOECKE * BLOCK_FRAMES as u64;
    let mut ab = kopf.saturating_add(vorlauf);
    let runde = schleife.filter(|&(von, bis)| bis > von);
    if let Some((_, bis)) = runde
        && ab > bis
    {
        ab = bis;
    }
    let bis_ab = ab.saturating_sub(kopf);
    let gerechnet = match runde {
        // Der Zeiger liegt in der Schleife: sein Abstand vom Kopf, im Kreis.
        Some((von, bis)) if (von..=bis).contains(&zeiger) => {
            let umfang = i128::from(bis - von);
            (i128::from(zeiger) - i128::from(kopf)).rem_euclid(umfang) as u64
        }
        // Ohne Schleife - oder ein Zeiger, der noch nicht in ihr liegt.
        _ => zeiger.saturating_sub(kopf),
    };
    if gerechnet >= bis_ab {
        ab
    } else {
        kopf + gerechnet
    }
}

/// So lange wartet `Renderer::drop` auf das Ende des Threads. Danach geht
/// der Aufrufer weiter (Gerätewechsel, Projektwechsel), und der Thread endet
/// von selbst, sobald er aus seiner Wartezeit aufwacht.
///
/// Dreiviertel einer Sekunde, weil dem Aufrufer eine Sekunde zugesagt ist.
const ENDE_FRIST: Duration = Duration::from_millis(750);

/// Wie oft der auf einen Quellblock wartende Renderer nachsieht, ob im
/// Postfach etwas Neueres liegt.
const WACHPAUSE: Duration = Duration::from_millis(2);

const ANFORDERUNGEN_MAX: usize = 64;

/// Grobe Größe eines Knotens im Aktivindex. Der Knoten ist privat in
/// `schnitt_spieler.rs`; die Zahl ist darum eine Schätzung
/// (vier `usize` plus zwei `Option<usize>`) und heisst im Status so.
const AKTIVKNOTEN_BYTES: usize = 64;

/// Eine spielfertige Fläche: die Liste und zu jedem Clip seine Quelle.
pub struct Plan {
    pub liste: Abspielliste,
    pub quellen: Vec<Quelle>,
    aktiv: Aktivindex,
    /// Die Live-Tafel dieses Plans: je Spur ein fester Platz, beim Bau angelegt. Der Handler schreibt
    /// (`schnittSpurLive`), der Renderer liest je Block (`Ketten::live`). Ein Plan ohne Basis hat eine leere Tafel.
    pub live: crate::schnitt_live::LiveTafel,
}

impl Plan {
    /// Ein Plan ohne Live-Plätze — nur die Tests bauen so; jeder Planbau im Betrieb trägt seine
    /// Tafel.
    #[cfg(test)]
    pub fn neu(liste: Abspielliste, quellen: Vec<Quelle>) -> Self {
        Self::mit_tafel(liste, quellen, crate::schnitt_live::LiveTafel::leer())
    }

    /// Ein Plan mit Live-Tafel: `live` hat je Spur der Liste (`Abspielclip::spur`) einen Platz.
    pub fn mit_tafel(
        liste: Abspielliste,
        quellen: Vec<Quelle>,
        live: crate::schnitt_live::LiveTafel,
    ) -> Self {
        let aktiv = Aktivindex::neu(&liste.clips);
        Self {
            liste,
            quellen,
            aktiv,
            live,
        }
    }

    /// Geschätzte Bytes dieses Plans: die Listen und der Index, nicht
    /// die Quellen selbst (die gehören dem Broker). Genau genug, um eine
    /// Warteschlange aus Plänen *wachsen* zu sehen — nicht für Buchhaltung.
    pub fn geschaetzte_bytes(&self) -> u64 {
        let clips = self.liste.clips.len();
        let pfade: usize = self
            .liste
            .clips
            .iter()
            .map(|c| c.pfad.as_os_str().len())
            .sum();
        let je_clip =
            std::mem::size_of::<Abspielclip>() + std::mem::size_of::<Quelle>() + AKTIVKNOTEN_BYTES;
        (std::mem::size_of::<Self>()
            + clips * je_clip
            + pfade
            + self.liste.ketten.len() * std::mem::size_of::<Kette>()) as u64
    }
}

/// `Handle::block_on` läuft ausschließlich auf `hades-schnitt`, nie auf einem
/// Tokio-Worker und nie im Audiocallback.
#[derive(Clone)]
struct Streamingdienst {
    broker: Laufzeitbroker,
    laufzeit: tokio::runtime::Handle,
}

struct Renderarbeit {
    dienst: Option<Streamingdienst>,
    /// Das Postfach, in dem der Renderer beim Warten nach Neuerem sieht.
    /// `None` in den Tests, die ohne Thread füllen.
    postfach: Option<Arc<Postfach>>,
    /// Die Postfachversion bei der letzten Übernahme: Alles darüber ist neu.
    uebernommen_version: u64,
    /// Solange nicht, unterbricht nichts ausser Beenden und Leeren — jede Übernahme
    /// bekommt ihren ersten Block, sonst verhungerte der Renderer unter einem
    /// Reglerzug, der schneller kommt, als er rechnet.
    fortschritt: bool,
    aktive: Vec<usize>,
    vorhalte: Vec<Vec<RessourcenLeihe<PcmBlock>>>,
    zuletzt_aktiv: Vec<u64>,
    blockstarts: Vec<u64>,
    fensterfolge: u64,
    fehler_gemeldet: bool,
    /// Wie oft das Holen der Quellblöcke in Folge gescheitert ist, und wann der nächste
    /// Versuch frühestens kommt. Ohne Pause wiederholte der Renderer eine nie
    /// lieferbare Quelle im Takt seiner Wartezeit von einer Millisekunde: Jeder Worker
    /// öffnet die Datei, scheitert und belegt einen Platz der Klasse
    /// `HoerbaresVorladen`.
    fehlschlaege: u32,
    ruhe_bis: Option<Instant>,
}

/// Die Pause nach dem ersten gescheiterten Quellblock; sie verdoppelt sich bis
/// [`RENDERER_PAUSE_MAX`].
const RENDERER_PAUSE_ERSTE: Duration = Duration::from_millis(50);
const RENDERER_PAUSE_MAX: Duration = Duration::from_millis(250);

/// Die Wiederholpause nach dem n-ten Fehlschlag in Folge: 50 ms, 100 ms,
/// 200 ms, danach 250 ms.
fn wiederholpause(fehlschlaege: u32) -> Duration {
    let verdopplungen = fehlschlaege.saturating_sub(1).min(8);
    (RENDERER_PAUSE_ERSTE * 2u32.pow(verdopplungen)).min(RENDERER_PAUSE_MAX)
}

impl Renderarbeit {
    fn neu(dienst: Option<Streamingdienst>) -> Self {
        Self {
            dienst,
            postfach: None,
            uebernommen_version: 0,
            fortschritt: true,
            aktive: Vec::new(),
            vorhalte: Vec::new(),
            zuletzt_aktiv: Vec::new(),
            blockstarts: Vec::new(),
            fensterfolge: 0,
            fehler_gemeldet: false,
            fehlschlaege: 0,
            ruhe_bis: None,
        }
    }

    fn planwechsel(&mut self, quellen: usize) {
        self.aktive.clear();
        self.vorhalte.clear();
        self.vorhalte.resize_with(quellen, Vec::new);
        self.zuletzt_aktiv.clear();
        self.zuletzt_aktiv.resize(quellen, 0);
        self.blockstarts.clear();
        self.fehler_gemeldet = false;
        // Andere Quellen, andere Aussichten: Die Pause des alten Fehlschlags
        // gilt ihnen nicht.
        self.quelle_bereit();
    }

    /// Ein Quellblock ist gescheitert: Der nächste Versuch kommt erst nach der
    /// Wiederholpause.
    fn quelle_gescheitert(&mut self) {
        self.fehlschlaege = self.fehlschlaege.saturating_add(1);
        self.ruhe_bis = Some(Instant::now() + wiederholpause(self.fehlschlaege));
    }

    fn quelle_bereit(&mut self) {
        self.fehlschlaege = 0;
        self.ruhe_bis = None;
    }

    /// Wie lange der Renderer noch ruht; `None`, wenn er es versuchen darf.
    fn ruhe_rest(&self) -> Option<Duration> {
        self.ruhe_bis
            .and_then(|bis| bis.checked_duration_since(Instant::now()))
            .filter(|rest| !rest.is_zero())
    }

    /// Übernimmt einen neuen Plan: Die Vorhalte bleiben, wenn dieselben
    /// Quellen dahinterstehen — Clip für Clip derselbe Quellschlüssel —,
    /// sonst fangen sie neu an.
    ///
    /// Das trennt Parameter vom Aufbau. Ein Pegel, ein Panorama, ein Verschieben
    /// oder Teilen ändert die Clips, nicht die Dateien, aus denen sie lesen: Die
    /// geleasten PCM-Blöcke gelten weiter, und der nächste `bereite_quellen` behält
    /// davon genau die, die das neue Fenster braucht (`retain` auf die Blockstarts).
    fn plan_uebernehmen(&mut self, alt: Option<&Plan>, neu: &Plan) {
        let gleiche_quellen = alt.is_some_and(|alt| quellen_gleich(alt, neu))
            && self.vorhalte.len() == neu.quellen.len();
        if gleiche_quellen {
            self.aktive.clear();
            self.fehler_gemeldet = false;
        } else {
            self.planwechsel(neu.quellen.len());
        }
    }

    /// Liegt etwas im Postfach, das den Renderer jetzt von seiner Arbeit abbringen
    /// soll?
    fn neue_post(&self) -> bool {
        let Some(post) = &self.postfach else {
            return false;
        };
        post.hat_neues(self.uebernommen_version) && (self.fortschritt || post.dringend())
    }
}

/// Stehen hinter beiden Plänen dieselben Quellen, Clip für Clip? Blockweise Quellen
/// sind gleich, wenn ihr Quellschlüssel gleich ist; zwei Quellen ohne PCM-Quelle
/// (Warp, Test) haben keine Vorhalte und gelten als gleich.
fn quellen_gleich(alt: &Plan, neu: &Plan) -> bool {
    alt.quellen.len() == neu.quellen.len()
        && alt.quellen.iter().zip(&neu.quellen).all(|(a, b)| {
            a.pcm_quelle().map(PcmQuelle::schluessel) == b.pcm_quelle().map(PcmQuelle::schluessel)
        })
}

/// Ein leerer Kettenzustand — der Anfangswert des Fortschritts.
///
/// Die Rate ist ein Platzhalter. Der erste `Plan` setzt sie zusammen mit den
/// Ketten.
fn leere_ketten() -> crate::schnitt_kette::Ketten {
    crate::schnitt_kette::Ketten::neu(&[], 48_000, BLOCK_FRAMES)
}

pub enum RendererBefehl {
    /// Eine (neue) Fläche, ab Frame `ab` mit Epoche `epoche` gerechnet. Bei
    /// einer laufenden Änderung ist `ab` die [`wechselstelle`], dieselbe, die
    /// der Spieler kennt.
    ///
    /// `sprung`: Der Kopf springt dorthin (Wunsch mit `abTakt`, Stand), statt laufend
    /// zu wechseln.
    Plan {
        plan: Arc<Plan>,
        epoche: u32,
        ab: u64,
        sprung: bool,
    },
    /// Sprung: ab `ab` mit Epoche `epoche` weiterrechnen, dieselbe Fläche.
    Springen { ab: u64, epoche: u32 },
    /// Die Schleife: Ab jetzt wird `von .. bis` im Kreis gerechnet.
    Schleife { von: u64, bis: u64 },
    /// Schleife aus: hinter `bis` linear weiter.
    SchleifeAus,
    /// Keine Fläche mehr: nichts rechnen, Blöcke behalten die Ringe.
    Leeren,
    /// Thread beenden.
    Beenden,
}

/// Die Blöcke, die der Renderer zuletzt in den Ring gestellt hat — in der Reihenfolge, in der der Spieler sie
/// liest.
///
/// Wozu. „Schleife aus“ muss wissen, bis wohin die Blöcke im Ring linear zusammenhängen: Dort setzt der
/// Renderer an.
struct Verlauf {
    eintraege: [(u64, u32, u32); BLOECKE],
    anzahl: usize,
    naechster: usize,
    unterwegs: usize,
}

impl Verlauf {
    fn neu() -> Self {
        Self {
            eintraege: [(0, 0, 0); BLOECKE],
            anzahl: 0,
            naechster: 0,
            unterwegs: 0,
        }
    }

    /// Ein Block ist in den Ring gestellt.
    fn merke(&mut self, ab: u64, len: usize, epoche: u32) {
        self.eintraege[self.naechster] = (ab, u32::try_from(len).unwrap_or(u32::MAX), epoche);
        self.naechster = (self.naechster + 1) % BLOECKE;
        self.anzahl = (self.anzahl + 1).min(BLOECKE);
    }

    /// Wo das lineare Stück endet, das ab dem Kopf im Ring liegt: das Ende des letzten Blocks, der lückenlos an
    /// den Block des Kopfes anschliesst — an der Naht einer Schleife (der nächste Block beginnt wieder an ihrem
    /// Anfang) oder an einem Sprung (ein anderer Plan) endet es. `None`, wenn nichts davon im Ring liegt.
    ///
    /// Es zählen nur Blöcke der laufenden Epoche; was ein früherer Plan hinterlassen hat, weist der Spieler ab.
    fn lineares_ende(&self, kopf: u64, epoche: u32) -> Option<u64> {
        let n = self.unterwegs.min(self.anzahl);
        let im_ring = |j: usize| self.eintraege[(self.naechster + BLOECKE - n + j) % BLOECKE];
        let beginn = (0..n)
            .find(|&j| {
                let (ab, len, e) = im_ring(j);
                e == epoche && ab <= kopf && kopf < ab + u64::from(len)
            })
            .or_else(|| (0..n).find(|&j| im_ring(j).2 == epoche))?;
        let (ab, len, _) = im_ring(beginn);
        let mut ende = ab + u64::from(len);
        for j in beginn + 1..n {
            let (ab, len, e) = im_ring(j);
            if e != epoche || ab != ende {
                break;
            }
            ende = ab + u64::from(len);
        }
        Some(ende)
    }
}

/// Der Fortschritt des Renderers — was er als Nächstes rechnet.
struct Fortschritt {
    plan: Option<Arc<Plan>>,
    epoche: u32,
    naechster_ab: u64,
    /// Die Schleife, dieselben zwei Zahlen, die der Spieler bekommt.
    schleife: Option<(u64, u64)>,
    /// Der Zustand der Spurketten. Gehört zum Plan und wird bei jedem neuen Plan neu
    /// gesetzt; ohne eingestellte Kette ist er leer und kostet nichts.
    ketten: crate::schnitt_kette::Ketten,
    /// Ob vor dem nächsten Block ein Vorlauf gerechnet werden muss.
    ///
    /// Wahr nach `Plan` und nach `Springen`, nicht an der Schleifennaht.
    /// Ein Sprung setzt den Kopf an eine Stelle, an der der Filter kalt
    /// wäre; die Naht dagegen ist laufende Wiedergabe — dort wandert der
    /// Zustand weiter, und genau das klingt richtig.
    vorlauf_noetig: bool,
    /// Der Kratzpuffer des Vorlaufs, einmal angelegt.
    vorlauf_puffer: Vec<f32>,
    /// Ob der erste Block der jüngsten Übernahme noch aussteht. Der erste Block
    /// ist, was die Kausalkette „vorbereitet" nennt.
    melde_erster: Option<bool>,
    /// In den Tests ohne Postfach setzt der Test den Wert selbst.
    kopf: u64,
    verlauf: Verlauf,
}

impl Fortschritt {
    fn nimm(&mut self, b: RendererBefehl) -> bool {
        match b {
            RendererBefehl::Plan {
                plan,
                epoche,
                ab,
                sprung,
            } => {
                // Eine Live-Epoche desselben Plans. Ein anderer Plan oder ein Sprung hat keine solche Lage.
                if !sprung
                    && self
                        .plan
                        .as_ref()
                        .is_some_and(|alt| Arc::ptr_eq(alt, &plan))
                {
                    self.ketten.uebernimm(ab);
                } else {
                    self.ketten.uebernahme_verwerfen();
                }
                self.ketten.setze(&plan.liste.ketten, plan.liste.abtastrate);
                self.plan = Some(plan);
                self.epoche = epoche;
                self.naechster_ab = ab;
                self.vorlauf_noetig = true;
                self.melde_erster = Some(sprung);
            }
            RendererBefehl::Springen { ab, epoche } => {
                self.ketten.uebernahme_verwerfen();
                self.epoche = epoche;
                self.naechster_ab = ab;
                self.vorlauf_noetig = true;
                self.melde_erster = Some(true);
            }
            RendererBefehl::Schleife { von, bis } => {
                if bis > von {
                    self.schleife = Some((von, bis));
                    // Hier geht es zurück an den Anfang der Schleife, damit die nächste Runde
                    // rechtzeitig im Ring liegt.
                    if self.naechster_ab >= bis {
                        self.naechster_ab = von;
                        self.ketten.naht(von);
                    }
                } else {
                    self.schleife = None;
                }
            }
            RendererBefehl::SchleifeAus => {
                // Der Kopf läuft über die Naht hinaus weiter — also muss
                // dort auch etwas liegen. Wo der Renderer dann ansetzt, sagt
                // der Ring: dort, wo das lineare Stück endet, das ab dem Kopf
                // in ihm liegt (`Verlauf::lineares_ende`).
                if self.schleife.take().is_some()
                    && let Some(ende) = self.verlauf.lineares_ende(self.kopf, self.epoche)
                {
                    self.naechster_ab = ende;
                    self.ketten.naht(ende);
                }
            }
            RendererBefehl::Leeren => {
                self.plan = None;
                self.schleife = None;
                // Kein Plan, keine Ketten.
                self.ketten.uebernahme_verwerfen();
                self.ketten.setze(&[], self.ketten.abtastrate());
                self.vorlauf_noetig = false;
                self.melde_erster = None;
            }
            RendererBefehl::Beenden => return false,
        }
        true
    }
}

// ---------------------------------------------------------------------------
// Das Postfach
// ---------------------------------------------------------------------------

/// Die jüngste ersetzende Absicht.
enum Ersatz {
    Plan {
        plan: Arc<Plan>,
        epoche: u32,
        ab: u64,
        sprung: bool,
    },
    Springen {
        ab: u64,
        epoche: u32,
    },
}

#[derive(Clone, Copy)]
enum Schleifenwunsch {
    Setzen { von: u64, bis: u64 },
    Aus,
}

impl Schleifenwunsch {
    fn befehl(self) -> RendererBefehl {
        match self {
            Self::Setzen { von, bis } => RendererBefehl::Schleife { von, bis },
            Self::Aus => RendererBefehl::SchleifeAus,
        }
    }
}

/// Was der Renderer noch nicht übernommen hat — kanonisch: höchstens je
/// eine Absicht, nie eine Liste.
///
/// Der Stand ist exakt die Folge der Befehle, soweit sie etwas bewirkt: Jeder
/// Befehl setzt Felder des Renderers, und ein späterer überschreibt den früheren
/// (`Plan` und `Springen` die Epoche und die Stelle, `Leeren` Plan und Schleife).
/// Was die Anwendung noch von der Stelle des Renderers im Augenblick der
/// Anwendung abhängig macht, ist allein die Anpassung der Stelle durch
/// `Schleife`/`SchleifeAus` — und die überschreibt jeder *spätere* Ersatz ohnehin.
#[derive(Default)]
struct Wartend {
    beenden: bool,
    leeren: bool,
    ersatz: Option<Ersatz>,
    /// Die jüngste Schleifenänderung; `true`.
    schleife: Option<(Schleifenwunsch, bool)>,
}

impl Wartend {
    fn ist_leer(&self) -> bool {
        !self.beenden && !self.leeren && self.ersatz.is_none() && self.schleife.is_none()
    }

    fn anzahl(&self) -> u32 {
        u32::from(self.beenden)
            + u32::from(self.leeren)
            + u32::from(self.ersatz.is_some())
            + u32::from(self.schleife.is_some())
    }

    fn plan_bytes(&self) -> u64 {
        match &self.ersatz {
            Some(Ersatz::Plan { plan, .. }) => plan.geschaetzte_bytes(),
            _ => 0,
        }
    }
}

/// Der Briefkasten zwischen Handlern und Renderer-Thread — und der Ort, an dem
/// die Kausalkette einer Änderung gebucht wird.
struct Postfach {
    inhalt: Mutex<Wartend>,
    signal: Condvar,
    /// Wird mit jeder Änderung des Inhalts erhöht (unter der Sperre). Der
    /// wartende Renderer liest sie ohne Sperre.
    version: AtomicU64,
    /// Der Thread läuft noch. `sende` sagt danach `false`, wie ein
    /// geschlossener Kanal.
    lebt: AtomicBool,
    /// Telemetrie: dieselben Atomics, die der Callback und der Statusbericht
    /// kennen.
    stand: Arc<SchnittStand>,
    /// Offene Änderungen `(Epoche, Zeitpunkt der Anforderung)`, für die
    /// Latenz bis „hörbar wirksam". Nur Änderungen während des Spielens.
    anforderungen: Mutex<VecDeque<(u32, Instant)>>,
    /// Das Ende des Threads: wird von seiner Wache gesetzt.
    ende: Mutex<bool>,
    ende_signal: Condvar,
}

/// `a` ist mindestens so jung wie `b` (Epochen zählen modulo 2^32).
fn epoche_erreicht(gespielt: u32, angefordert: u32) -> bool {
    gespielt.wrapping_sub(angefordert) < u32::MAX / 2
}

impl Postfach {
    fn neu(stand: Arc<SchnittStand>) -> Arc<Self> {
        Arc::new(Self {
            inhalt: Mutex::new(Wartend::default()),
            signal: Condvar::new(),
            version: AtomicU64::new(0),
            lebt: AtomicBool::new(true),
            stand,
            anforderungen: Mutex::new(VecDeque::new()),
            ende: Mutex::new(false),
            ende_signal: Condvar::new(),
        })
    }

    fn sperre(&self) -> MutexGuard<'_, Wartend> {
        self.inhalt.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    fn hat_neues(&self, uebernommen: u64) -> bool {
        self.version() != uebernommen
    }

    /// Wartet etwas, das keinen Aufschub duldet: Beenden oder Leeren.
    fn dringend(&self) -> bool {
        let w = self.sperre();
        w.beenden || w.leeren
    }

    /// Stellt eine Absicht ein — und verdrängt, was sie überholt.
    fn einreihen(&self, b: RendererBefehl) {
        let mut verdraengt = 0_u64;
        let mut anforderung = None;
        let (anzahl, bytes) = {
            let mut w = self.sperre();
            match b {
                RendererBefehl::Beenden => w.beenden = true,
                RendererBefehl::Leeren => {
                    // Leeren setzt Plan und Schleife zurück: Was davor wartete,
                    // ist überholt.
                    verdraengt += u64::from(w.ersatz.take().is_some());
                    w.schleife = None;
                    w.leeren = true;
                }
                RendererBefehl::Plan {
                    plan,
                    epoche,
                    ab,
                    sprung,
                } => {
                    verdraengt += u64::from(w.ersatz.is_some());
                    w.ersatz = Some(Ersatz::Plan {
                        plan,
                        epoche,
                        ab,
                        sprung,
                    });
                    if let Some((_, nach)) = w.schleife.as_mut() {
                        *nach = false;
                    }
                    anforderung = Some((epoche, ab));
                }
                RendererBefehl::Springen { ab, epoche } => {
                    // Ein Sprung auf einen wartenden Plan ist dieser Plan mit
                    // der neuen Epoche und Stelle: `Plan` setzt alles, was
                    // `Springen` setzt, und mehr.
                    match w.ersatz.take() {
                        Some(Ersatz::Plan { plan, .. }) => {
                            verdraengt += 1;
                            w.ersatz = Some(Ersatz::Plan {
                                plan,
                                epoche,
                                ab,
                                sprung: true,
                            });
                        }
                        Some(Ersatz::Springen { .. }) => {
                            verdraengt += 1;
                            w.ersatz = Some(Ersatz::Springen { ab, epoche });
                        }
                        None => w.ersatz = Some(Ersatz::Springen { ab, epoche }),
                    }
                    if let Some((_, nach)) = w.schleife.as_mut() {
                        *nach = false;
                    }
                    anforderung = Some((epoche, ab));
                }
                RendererBefehl::Schleife { von, bis } => {
                    let nach = w.ersatz.is_some();
                    w.schleife = Some((Schleifenwunsch::Setzen { von, bis }, nach));
                }
                RendererBefehl::SchleifeAus => {
                    let nach = w.ersatz.is_some();
                    w.schleife = Some((Schleifenwunsch::Aus, nach));
                }
            }
            self.version.fetch_add(1, Ordering::Release);
            (w.anzahl(), w.plan_bytes())
        };
        self.signal.notify_one();

        let s = &self.stand;
        if verdraengt > 0 {
            s.plaene_ueberholt.fetch_add(verdraengt, Ordering::Relaxed);
        }
        s.plan_queue_laenge.store(anzahl, Ordering::Relaxed);
        s.plan_queue_bytes.store(bytes, Ordering::Relaxed);
        s.plan_queue_spitze.fetch_max(anzahl, Ordering::Relaxed);
        s.plan_queue_bytes_spitze
            .fetch_max(bytes, Ordering::Relaxed);
        if let Some((epoche, ab)) = anforderung {
            s.epoche_angefordert.store(epoche, Ordering::Relaxed);
            s.plan_gueltig_ab.store(ab, Ordering::Relaxed);
            // Nur Änderungen im Spiel haben eine Latenz: Im Stand klingt nichts,
            // und eine Anforderung, die auf Play wartet, mässe das Warten.
            if s.laeuft.load(Ordering::Relaxed) {
                let mut offen = self.anforderungen.lock().unwrap_or_else(|e| e.into_inner());
                if offen.len() >= ANFORDERUNGEN_MAX {
                    // Die älteste fällt aus der Buchführung — und das wird gezählt. Ein Verlust
                    // macht die Latenzaussage ungültig (`SchnittStand::aenderungen_verloren`).
                    offen.pop_front();
                    s.aenderungen_verloren.fetch_add(1, Ordering::Release);
                }
                offen.push_back((epoche, Instant::now()));
                // Erst nach dem Eintrag: Wer die Auflösungen zuerst und
                // `angenommen` danach liest (`state.rs`), sieht nie mehr
                // aufgelöst als angenommen.
                s.aenderungen_angenommen.fetch_add(1, Ordering::Release);
            }
        }
    }

    /// Nimmt alles, was wartet — oder nichts. Die Version, die der Renderer
    /// danach als „übernommen" kennt, wird unter derselben Sperre gelesen.
    fn entnehmen(&self) -> Option<(Wartend, u64)> {
        let mut w = self.sperre();
        self.entnehmen_aus(&mut w)
    }

    fn entnehmen_aus(&self, w: &mut Wartend) -> Option<(Wartend, u64)> {
        if w.ist_leer() {
            return None;
        }
        let genommen = std::mem::take(w);
        let version = self.version.load(Ordering::Acquire);
        self.stand.plan_queue_laenge.store(0, Ordering::Relaxed);
        self.stand.plan_queue_bytes.store(0, Ordering::Relaxed);
        Some((genommen, version))
    }

    /// Wartet bis `frist` auf etwas — und nimmt es.
    fn warte(&self, frist: Duration) -> Option<(Wartend, u64)> {
        let mut w = self.sperre();
        if w.ist_leer() {
            w = self
                .signal
                .wait_timeout_while(w, frist, |w| w.ist_leer())
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        self.entnehmen_aus(&mut w)
    }

    /// Soll eine wartende Quellanforderung fallen gelassen werden?
    ///
    /// Beenden und Leeren: immer. Ein Parameterstand derselben Quellen lässt das
    /// Fenster über den Block reichen (der Renderer steht an seinem Ende, die neue
    /// Stelle liegt dahinter), und die Anforderung bleibt — sonst finge ein Reglerzug
    /// den Decode alle 16 ms neu an.
    fn unterbricht(
        &self,
        schluessel: &Quellschluessel,
        von_frame: u64,
        aktueller_plan: &Arc<Plan>,
        schleife: Option<(u64, u64)>,
    ) -> bool {
        let (dringend, ersatz, wunsch) = {
            let w = self.sperre();
            let ersatz = w.ersatz.as_ref().map(|e| match e {
                Ersatz::Plan { plan, ab, .. } => (Some(Arc::clone(plan)), *ab),
                Ersatz::Springen { ab, .. } => (None, *ab),
            });
            (w.beenden || w.leeren, ersatz, w.schleife.map(|(s, _)| s))
        };
        if dringend {
            return true;
        }
        let Some((plan, ab)) = ersatz else {
            return false;
        };
        let schleife = match wunsch {
            Some(Schleifenwunsch::Setzen { von, bis }) if bis > von => Some((von, bis)),
            Some(_) => None,
            None => schleife,
        };
        let plan = plan.as_ref().unwrap_or(aktueller_plan);
        !fenster_braucht_block(plan, ab, schleife, schluessel, von_frame)
    }

    /// Jede offene Änderung, deren Epoche der Callback jetzt spielt, ist angewendet
    /// und bekommt ihre Latenz. Jede ältere offene Änderung ist
    /// zusammengefasst. Zusammenfassen schneller Reglerzüge ist gewollt, aber
    /// sichtbar.
    fn quittiere(&self) {
        let mut offen = self.anforderungen.lock().unwrap_or_else(|e| e.into_inner());
        if offen.is_empty() {
            return;
        }
        let s = &self.stand;
        if !s.laeuft.load(Ordering::Relaxed) {
            // Gestoppt: Es klingt nichts mehr, und die offenen Änderungen werden nie einzeln
            // hörbar.
            let n = offen.len() as u64;
            offen.clear();
            s.aenderungen_verloren.fetch_add(n, Ordering::Release);
            return;
        }
        let gespielt = s.epoche_gespielt.load(Ordering::Relaxed);
        while let Some(&(epoche, zeit)) = offen.front() {
            if !epoche_erreicht(gespielt, epoche) {
                break;
            }
            offen.pop_front();
            if epoche != gespielt {
                s.aenderungen_zusammengefasst
                    .fetch_add(1, Ordering::Release);
                continue;
            }
            let us = u64::try_from(zeit.elapsed().as_micros()).unwrap_or(u64::MAX);
            s.latenz_letzt_us.store(us, Ordering::Relaxed);
            s.latenz_max_us.fetch_max(us, Ordering::Relaxed);
            s.latenz_eimer[latenz_klasse(us)].fetch_add(1, Ordering::Relaxed);
            // Zuletzt, mit Release: Wer die Zahl mit Acquire sieht, sieht auch
            // die Latenz und ihren Eimer.
            s.aenderungen.fetch_add(1, Ordering::Release);
        }
    }

    /// Was beim Ende des Threads noch offen ist, wird nie mehr einzeln hörbar:
    /// verloren, gezählt statt still verworfen.
    fn offene_verwerfen(&self) {
        let mut offen = self.anforderungen.lock().unwrap_or_else(|e| e.into_inner());
        let n = offen.len() as u64;
        offen.clear();
        if n > 0 {
            self.stand
                .aenderungen_verloren
                .fetch_add(n, Ordering::Release);
        }
    }

    /// Wartet bis `frist` darauf, dass der Thread beendet ist.
    fn warte_auf_ende(&self, frist: Duration) -> bool {
        let g = self.ende.lock().unwrap_or_else(|e| e.into_inner());
        let (g, _) = self
            .ende_signal
            .wait_timeout_while(g, frist, |ende| !*ende)
            .unwrap_or_else(|e| e.into_inner());
        *g
    }
}

/// Setzt beim Ende des Threads — auch beim Panic — `lebt` auf falsch und
/// weckt, wer auf das Ende wartet.
struct EndeWache(Arc<Postfach>);

impl Drop for EndeWache {
    fn drop(&mut self) {
        self.0.offene_verwerfen();
        self.0.lebt.store(false, Ordering::Release);
        *self.0.ende.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.0.ende_signal.notify_all();
    }
}

/// Liest `plan` ab `ab` den Block `von_frame` der Quelle `schluessel`?
/// Im Fenster von `MAX_VORAUS` Blöcken, bei aktiver Schleife mit ihrem
/// Rücksprung. Rein: kein I/O.
fn fenster_braucht_block(
    plan: &Plan,
    ab: u64,
    schleife: Option<(u64, u64)>,
    schluessel: &Quellschluessel,
    von_frame: u64,
) -> bool {
    let weite = (MAX_VORAUS * BLOCK_FRAMES) as u64;
    // Die Strecken, die das Fenster überstreicht: linear bis zur Naht, dahinter
    // ab dem Anfang der Schleife weiter.
    let mut strecken: [(u64, u64); 2] = [(ab, weite), (0, 0)];
    if let Some((von, bis)) = schleife
        && ab < bis
        && ab.saturating_add(weite) > bis
    {
        let bis_naht = bis - ab;
        strecken[0].1 = bis_naht;
        strecken[1] = (von, weite - bis_naht);
    }
    let mut aktive = Vec::new();
    let mut starts = Vec::new();
    for (von, laenge) in strecken {
        if laenge == 0 {
            continue;
        }
        plan.aktiv
            .aktive(von as usize, laenge as usize, &mut aktive);
        for &i in &aktive {
            let (Some(clip), Some(quelle)) = (plan.liste.clips.get(i), plan.quellen.get(i)) else {
                continue;
            };
            if quelle.pcm_quelle().map(PcmQuelle::schluessel) != Some(schluessel) {
                continue;
            }
            quelle.benoetigte_bloecke(clip, von as usize, laenge as usize, &mut starts);
            if starts.contains(&von_frame) {
                return true;
            }
        }
    }
    false
}

/// Wendet übernommene Absichten auf den Fortschritt an — in der
/// Reihenfolge, auf die es ankommt: Leeren, eine Schleifenänderung vor dem
/// Ersatz, der Ersatz, eine Schleifenänderung danach. `false`: Beenden.
///
/// Die einzige Stelle, an der das geschieht — der Thread und die Tests rufen
/// dieselbe Funktion.
fn uebernehme(w: Wartend, version: u64, f: &mut Fortschritt, arbeit: &mut Renderarbeit) -> bool {
    arbeit.uebernommen_version = version;
    if w.beenden {
        return false;
    }
    // Wo der Kopf steht, bevor irgendetwas angewendet wird: Nur `SchleifeAus`
    // fragt danach (`Verlauf::lineares_ende`).
    if let Some(post) = &arbeit.postfach {
        f.kopf = post.stand.pos.load(Ordering::Relaxed);
    }
    if w.leeren {
        f.nimm(RendererBefehl::Leeren);
        arbeit.planwechsel(0);
    }
    if let Some((wunsch, false)) = w.schleife {
        f.nimm(wunsch.befehl());
    }
    match w.ersatz {
        Some(Ersatz::Plan {
            plan,
            epoche,
            ab,
            sprung,
        }) => {
            arbeit.plan_uebernehmen(f.plan.as_deref(), &plan);
            f.nimm(RendererBefehl::Plan {
                plan,
                epoche,
                ab,
                sprung,
            });
            arbeit.fortschritt = false;
            // Ein Sprung nennt eine andere Stelle: Die Pause nach einem
            // gescheiterten Block gilt dort nicht. Ein Parameterstand derselben
            // Quellen lässt sie stehen (`plan_uebernehmen` hebt sie auf, wenn
            // die Quellen wechseln).
            if sprung {
                arbeit.quelle_bereit();
            }
        }
        Some(Ersatz::Springen { ab, epoche }) => {
            f.nimm(RendererBefehl::Springen { ab, epoche });
            arbeit.fortschritt = false;
            arbeit.quelle_bereit();
        }
        None => {}
    }
    if let Some((wunsch, true)) = w.schleife {
        match wunsch {
            // Hinter einem Ersatz steht der Zeiger an dessen Stelle. Ihn hinter
            // die Naht zu setzen (`nimm`) liesse zwischen Stelle und Naht ein
            // Loch: Dort hat der neue Plan nichts gerechnet, und alte Blöcke
            // gelten nur bis zur Stelle.
            Schleifenwunsch::Aus => f.schleife = None,
            Schleifenwunsch::Setzen { .. } => {
                f.nimm(wunsch.befehl());
            }
        }
    }
    // Wo der Renderer jetzt ansetzt: Der Handler liest es für die nächste
    // Wechselstelle (`wechselstelle`). Ohne Plan rechnet er nichts.
    if let Some(post) = &arbeit.postfach {
        let zeiger = if f.plan.is_some() { f.naechster_ab } else { 0 };
        post.stand.plan_fertig_bis.store(zeiger, Ordering::Relaxed);
    }
    true
}

// ---------------------------------------------------------------------------
// Rechnen
// ---------------------------------------------------------------------------

/// Rechnet so viele Blöcke voraus, wie der Deckel erlaubt.
///
/// Rein genug für einen Test ohne Thread: Ringe, Plan, Fortschritt rein —
/// Blöcke raus. Hinter dem Ende der Fläche wird nichts mehr gerechnet;
/// der Spieler bleibt dort stehen (Unterlauf zählt), bis ein Sprung oder
/// eine neue Fläche kommt.
#[cfg(test)]
fn fuelle(seite: &mut RendererSeite, f: &mut Fortschritt) -> usize {
    let mut arbeit = Renderarbeit::neu(None);
    if let Some(plan) = &f.plan {
        arbeit.planwechsel(plan.quellen.len());
    }
    fuelle_mit(seite, f, &mut arbeit)
}

fn fuelle_mit(seite: &mut RendererSeite, f: &mut Fortschritt, arbeit: &mut Renderarbeit) -> usize {
    // Ein geklonter `Arc` und keine Ausleihe. Der Vorlauf unten braucht
    // gleichzeitig den Plan (lesend) und die Ketten (schreibend); beides steckt in
    // `f`.
    let Some(plan) = f.plan.clone() else {
        return 0;
    };
    // Nach einem gescheiterten Quellblock ruht der Renderer (50 ms, verdoppelt
    // bis 250 ms), statt im Takt seiner Wartezeit dieselbe Datei erneut zu
    // öffnen. Eine neue Absicht (`uebernehme`) hebt die Pause auf.
    if arbeit.ruhe_rest().is_some() {
        return 0;
    }
    if !vorlauf_mit(&plan, f, arbeit) {
        return 0;
    }
    // Mit Schleife endet ein Durchlauf an der Naht, nicht am Ende der
    // Fläche — und geht dort wieder an ihren Anfang. `bis` ist auf die
    // Fläche geklemmt (der Handler tut das), `von < bis` ist zugesichert.
    let (ende, zurueck_auf) = match f.schleife {
        Some((von, bis)) if bis <= plan.liste.frames as u64 => (bis, Some(von)),
        _ => (plan.liste.frames as u64, None),
    };
    let mut gefuellt = 0;
    loop {
        if f.naechster_ab >= ende {
            // Die Naht: die nächste Runde derselben Fläche, dieselbe
            // Epoche. Der Spieler liest die Blöcke in genau der
            // Reihenfolge, in der sie hier entstehen.
            match zurueck_auf {
                Some(von) => {
                    f.naechster_ab = von;
                    // Die Rampen der Hand laufen über die Naht weiter; ihre Abschnitte zählen ab hier neu.
                    f.ketten.naht(von);
                }
                None => break,
            }
        }
        // Unterwegs = Pool minus das, was noch im Leer-Ring liegt.
        let unterwegs = BLOECKE - seite.leer.slots();
        // Alte Loopkoepfe koennen den regulaeren Deckel noch belegen. Der
        // erste Block der Uebernahme nutzt deshalb die feste Poolreserve;
        // veroeffentliche_block nimmt melde_erster danach genau einmal.
        if unterwegs >= MAX_VORAUS && f.melde_erster.is_none() {
            break;
        }
        if seite.leer.slots() == 0 {
            break;
        }
        let len = ((ende - f.naechster_ab) as usize).min(BLOCK_FRAMES);
        plan.aktiv
            .aktive(f.naechster_ab as usize, len, &mut arbeit.aktive);
        match bereite_quellen(&plan, f.naechster_ab as usize, len, f.schleife, arbeit) {
            Bereit::Ja => arbeit.quelle_bereit(),
            // Eine neuere Absicht hat diese Arbeit überholt: nicht warnen,
            // sondern übernehmen (der Thread tut es als Nächstes).
            Bereit::Unterbrochen => break,
            Bereit::Nein(grund) => {
                // Ein fehlender Quellblock wird nicht als gültige Stille
                // veröffentlicht; dadurch zählt der Spieler einen echten
                // Unterlauf und der Renderer versucht dieselbe Stelle erneut —
                // nach der Wiederholpause, nicht im Takt einer Millisekunde.
                if !arbeit.fehler_gemeldet {
                    tracing::warn!(%grund, "PCM-Fenster des Schnitts noch nicht bereit");
                    arbeit.fehler_gemeldet = true;
                }
                arbeit.quelle_gescheitert();
                break;
            }
        }
        arbeit.fehler_gemeldet = false;
        let Ok(mut block) = seite.leer.pop() else {
            break;
        };
        // Die Hand an den Spurreglern: ohne neue Version ein Vergleich, sonst je Spur ein Ziel.
        f.ketten.live(&plan.live, f.naechster_ab, None);
        rendere_fenster_vorgehalten(
            &plan.liste,
            &plan.quellen,
            &arbeit.aktive,
            &arbeit.vorhalte,
            f.naechster_ab as usize,
            &mut block.daten[..len * 2],
            &mut f.ketten,
        );
        let block_ab = f.naechster_ab;
        block.ab = block_ab;
        block.len = len;
        block.epoche = f.epoche;
        if seite.voll.push(block).is_err() {
            // Kann bei der Zählung oben nicht vorkommen: Der Voll-Ring
            // fasst den ganzen Pool. Falls doch, ist der Block weg - hier
            // im Steuerpfad darf er fallen.
            break;
        }
        f.naechster_ab += len as u64;
        gefuellt += 1;
        f.verlauf.merke(block_ab, len, f.epoche);
        let block_ende = f.naechster_ab;
        veroeffentliche_block(&seite.stand, f, arbeit, block_ab, block_ende);
        // Eine neuere Absicht geht vor. Ein Block je Übernahme ist immer fertig
        // (`Renderarbeit::fortschritt`).
        if arbeit.neue_post() {
            break;
        }
    }
    gefuellt
}

/// Bucht einen fertigen Block in die Kausalkette: bis wohin gerechnet ist
/// und — beim ersten Block einer Übernahme — „vorbereitet", samt dem
/// Abstand zur Änderungsstelle.
fn veroeffentliche_block(
    stand: &SchnittStand,
    f: &mut Fortschritt,
    arbeit: &mut Renderarbeit,
    block_ab: u64,
    block_ende: u64,
) {
    stand.plan_fertig_bis.store(block_ende, Ordering::Relaxed);
    arbeit.fortschritt = true;
    let Some(sprung) = f.melde_erster.take() else {
        return;
    };
    // Release: Der Spieler lässt die Hülle eines Sprungs auf diese Zahl warten (`Schnittspieler::block_ist_da`,
    // Acquire). Der Block liegt schon im Ring (`fuelle_mit` legt ihn vor dem Aufruf ab); wer die Zahl sieht, sieht
    // ihn auch.
    stand.epoche_vorbereitet.store(f.epoche, Ordering::Release);
    if !sprung {
        let kopf = i64::try_from(stand.pos.load(Ordering::Relaxed)).unwrap_or(i64::MAX);
        let reserve = i64::try_from(block_ab).unwrap_or(i64::MAX) - kopf;
        stand.vorlauf_frames.store(reserve, Ordering::Relaxed);
        stand
            .vorlauf_frames_min
            .fetch_min(reserve, Ordering::Relaxed);
    }
}

/// Ob die Quellblöcke eines Fensters da sind.
enum Bereit {
    Ja,
    /// Eine neuere Absicht hat die wartende Anforderung überholt.
    Unterbrochen,
    Nein(String),
}

/// Holt ausschließlich die Blöcke der tatsächlich aktiven Clips. Identische
/// `(Quelle, Blockstart)`-Anfragen treffen denselben globalen Cacheeintrag.
fn bereite_quellen(
    plan: &Arc<Plan>,
    ab: usize,
    len: usize,
    schleife: Option<(u64, u64)>,
    arbeit: &mut Renderarbeit,
) -> Bereit {
    if arbeit.vorhalte.len() != plan.quellen.len() {
        arbeit.planwechsel(plan.quellen.len());
    }
    arbeit.fensterfolge = arbeit.fensterfolge.wrapping_add(1).max(1);
    for &i in &arbeit.aktive {
        if let Some(zuletzt) = arbeit.zuletzt_aktiv.get_mut(i) {
            *zuletzt = arbeit.fensterfolge;
        }
    }
    const WARME_FENSTER: u64 = 8;
    const INAKTIVE_BLOECKE_MAX: usize = 64;
    for (i, vorhalt) in arbeit.vorhalte.iter_mut().enumerate() {
        if arbeit.aktive.binary_search(&i).is_err()
            && arbeit.fensterfolge.saturating_sub(arbeit.zuletzt_aktiv[i]) > WARME_FENSTER
        {
            vorhalt.clear();
        }
    }
    let Some(dienst) = arbeit.dienst.clone() else {
        if arbeit
            .aktive
            .iter()
            .any(|&i| plan.quellen.get(i).is_some_and(Quelle::ist_blockweise))
        {
            return Bereit::Nein("Renderer wurde ohne Ressourcenbroker gestartet".to_string());
        }
        return Bereit::Ja;
    };
    let postfach = arbeit.postfach.clone();
    let version = arbeit.uebernommen_version;
    for &i in &arbeit.aktive {
        let Some(clip) = plan.liste.clips.get(i) else {
            continue;
        };
        let Some(quelle) = plan.quellen.get(i) else {
            continue;
        };
        let Some(pcm_quelle) = quelle.pcm_quelle().cloned() else {
            continue;
        };
        quelle.benoetigte_bloecke(clip, ab, len, &mut arbeit.blockstarts);
        arbeit.vorhalte[i].retain(|block| arbeit.blockstarts.contains(&block.von_frame()));
        for &von_frame in &arbeit.blockstarts {
            if arbeit.vorhalte[i]
                .iter()
                .any(|block| block.von_frame() == von_frame)
            {
                continue;
            }
            match warte_auf_block(
                &dienst,
                postfach.as_deref(),
                version,
                &pcm_quelle,
                von_frame,
                plan,
                schleife,
            ) {
                Ok(ergebnis) => arbeit.vorhalte[i].push(ergebnis),
                Err(anders) => return anders,
            }
        }
    }
    while arbeit
        .vorhalte
        .iter()
        .enumerate()
        .filter(|(i, _)| arbeit.aktive.binary_search(i).is_err())
        .map(|(_, v)| v.len())
        .sum::<usize>()
        > INAKTIVE_BLOECKE_MAX
    {
        let Some((alt, _)) = arbeit
            .zuletzt_aktiv
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                !arbeit.vorhalte[*i].is_empty() && arbeit.aktive.binary_search(i).is_err()
            })
            .min_by_key(|(_, folge)| **folge)
        else {
            break;
        };
        arbeit.vorhalte[alt].clear();
    }
    Bereit::Ja
}

/// Wartet auf einen PCM-Block — und lässt die Anforderung fallen, wenn
/// im Postfach etwas liegt, das sie überholt.
///
/// `Err(Bereit::Unterbrochen)` heisst: fallen gelassen. Das Fallenlassen der
/// Zukunft meldet den Verbraucher beim Broker ab; ob der Job abbricht,
/// entscheidet der Broker (er bricht nur ab, wenn kein anderer Verbraucher
/// den Block braucht), und das Workerende ist ein eigener Zeitpunkt.
fn warte_auf_block(
    dienst: &Streamingdienst,
    postfach: Option<&Postfach>,
    version: u64,
    pcm_quelle: &PcmQuelle,
    von_frame: u64,
    plan: &Arc<Plan>,
    schleife: Option<(u64, u64)>,
) -> Result<RessourcenLeihe<PcmBlock>, Bereit> {
    let fehler = |e: &dyn std::fmt::Display| {
        Bereit::Nein(format!(
            "{} ab Frame {von_frame}: {e}",
            pcm_quelle.pfad().display()
        ))
    };
    let anfrage = block_anfordern_mit(
        &dienst.broker,
        pcm_quelle.clone(),
        von_frame,
        Jobklasse::HoerbaresVorladen,
        None,
    );
    let Some(postfach) = postfach else {
        return dienst.laufzeit.block_on(anfrage).map_err(|e| fehler(&e));
    };
    let schluessel = pcm_quelle.schluessel();
    let ergebnis = dienst.laufzeit.block_on(async {
        let mut anfrage = std::pin::pin!(anfrage);
        let mut bewertet = version;
        loop {
            tokio::select! {
                biased;
                r = &mut anfrage => return Some(r),
                () = tokio::time::sleep(WACHPAUSE) => {
                    let jetzt = postfach.version();
                    if jetzt != bewertet {
                        bewertet = jetzt;
                        if postfach.unterbricht(schluessel, von_frame, plan, schleife) {
                            return None;
                        }
                    }
                }
            }
        }
    });
    match ergebnis {
        Some(Ok(block)) => Ok(block),
        Some(Err(e)) => Err(fehler(&e)),
        None => Err(Bereit::Unterbrochen),
    }
}

/// Rechnet den Vorlauf vor `naechster_ab` und wirft ihn weg.
///
/// Wozu. Ein Isolator und ein Filter tragen Zustand.
fn vorlauf_mit(plan: &Arc<Plan>, f: &mut Fortschritt, arbeit: &mut Renderarbeit) -> bool {
    if !f.vorlauf_noetig {
        return true;
    }
    f.ketten.setze_zurueck();
    let weite = crate::schnitt_kette::vorlauf_frames(plan.liste.abtastrate) as u64;
    let mut ab = f.naechster_ab.saturating_sub(weite);
    // Live-Werte gehören in den Vorlauf: Ein Filter, den die Hand hält, schwingt hier mit ihrem Wert ein. Eine an
    // der Wechselstelle übernommene Lage steht dort genau so lange, wie der Vorlauf dauert, und gleitet erst ab der
    // Stelle.
    let vorlauf = u32::try_from(f.naechster_ab - ab).unwrap_or(u32::MAX);
    f.ketten.live(&plan.live, f.naechster_ab, Some(vorlauf));
    if f.ketten.leer() {
        f.ketten.uebernahme_verwerfen();
        f.vorlauf_noetig = false;
        return true;
    }
    while ab < f.naechster_ab {
        if arbeit.postfach.as_ref().is_some_and(|p| p.dringend()) {
            f.ketten.setze_zurueck();
            return false;
        }
        let len = ((f.naechster_ab - ab) as usize).min(BLOCK_FRAMES);
        plan.aktiv.aktive(ab as usize, len, &mut arbeit.aktive);
        match bereite_quellen(plan, ab as usize, len, f.schleife, arbeit) {
            Bereit::Ja => {}
            Bereit::Unterbrochen => {
                f.ketten.setze_zurueck();
                return false;
            }
            Bereit::Nein(grund) => {
                if !arbeit.fehler_gemeldet {
                    tracing::warn!(%grund, "PCM-Vorlauf des Schnitts noch nicht bereit");
                    arbeit.fehler_gemeldet = true;
                }
                arbeit.quelle_gescheitert();
                // Der Kettenzustand ist teilweise fortgeschrieben. Ein neuer
                // Versuch beginnt wieder am definierten kalten Zustand.
                f.ketten.setze_zurueck();
                return false;
            }
        }
        rendere_fenster_vorgehalten(
            &plan.liste,
            &plan.quellen,
            &arbeit.aktive,
            &arbeit.vorhalte,
            ab as usize,
            &mut f.vorlauf_puffer[..len * 2],
            &mut f.ketten,
        );
        ab += len as u64;
    }
    // Die übernommene Lage ist angelegt; ein späterer Neubau ohne neue Live-Epoche darf sie nicht noch einmal nehmen.
    f.ketten.uebernahme_verwerfen();
    f.vorlauf_noetig = false;
    arbeit.fehler_gemeldet = false;
    true
}

/// Der Griff auf den laufenden Renderer-Thread.
pub struct Renderer {
    post: Arc<Postfach>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Renderer {
    /// Startet den Thread mit der Renderer-Seite der Ringe.
    ///
    /// `#[cfg(test)]`: Im Betrieb geht jeder Start über
    /// [`Renderer::starte_mit_broker`] — ein Renderer ohne Broker kann keine Blöcke
    /// leihen und käme über den ersten Streamclip nicht hinaus. Die Thread-Tests wollen
    /// ihn trotzdem: Sie prüfen Start, Befehl und Ende, nicht das Streaming.
    #[cfg(test)]
    pub fn starte(seite: RendererSeite) -> std::io::Result<Self> {
        Self::starte_inner(seite, None)
    }

    /// Der Runtime-Griff wird im asynchronen Handler gewonnen und nur auf dem eigenen
    /// Renderer-Thread benutzt.
    pub fn starte_mit_broker(
        seite: RendererSeite,
        broker: Laufzeitbroker,
        laufzeit: tokio::runtime::Handle,
    ) -> std::io::Result<Self> {
        Self::starte_inner(seite, Some(Streamingdienst { broker, laufzeit }))
    }

    fn starte_inner(
        seite: RendererSeite,
        dienst: Option<Streamingdienst>,
    ) -> std::io::Result<Self> {
        let post = Postfach::neu(Arc::clone(&seite.stand));
        let fuer_thread = Arc::clone(&post);
        let thread = std::thread::Builder::new()
            .name("hades-schnitt".into())
            .spawn(move || {
                let _wache = EndeWache(Arc::clone(&fuer_thread));
                schleife(seite, &fuer_thread, dienst);
            })?;
        Ok(Self {
            post,
            thread: Some(thread),
        })
    }

    /// Schickt einen Befehl.
    ///
    /// Der Befehl landet im [`Postfach`]: Er verdrängt, was er überholt,
    /// und wartet nie in einer Schlange.
    pub fn sende(&self, b: RendererBefehl) -> bool {
        if !self.post.lebt.load(Ordering::Acquire) {
            return false;
        }
        self.post.einreihen(b);
        true
    }
}

impl Drop for Renderer {
    /// Beendet den Thread — mit Frist.
    fn drop(&mut self) {
        self.post.einreihen(RendererBefehl::Beenden);
        let thread = self.thread.take();
        if self.post.warte_auf_ende(ENDE_FRIST) {
            if let Some(thread) = thread {
                let _ = thread.join();
            }
        } else {
            tracing::warn!(
                frist_ms = ENDE_FRIST.as_millis() as u64,
                "Schnitt-Renderer endet nicht rechtzeitig; der Steuerpfad geht weiter, der Thread endet von selbst"
            );
            // Der Griff fällt hier: Der Thread läuft abgekoppelt aus.
        }
    }
}

/// Die Schleife des Threads: Übernehmen, füllen, sonst kurz warten. Das Laufprotokoll des Spielers
/// schreibt der Renderer-Thread, nie der Callback: Er liest nur die Atomics, die der Callback je Block
/// veröffentlicht.
struct Sprungzeile {
    gemeldet: u64,
    letzte: Option<std::time::Instant>,
}

impl Sprungzeile {
    fn neu() -> Self {
        Self {
            gemeldet: 0,
            letzte: None,
        }
    }

    fn schreibe(&mut self, stand: &SchnittStand) {
        let spruenge = stand.sprung_ausgefuehrt.load(Ordering::Relaxed);
        if spruenge == self.gemeldet
            || self
                .letzte
                .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        let klasse = |i: usize| {
            stand
                .anfang_klassen
                .get(i)
                .map_or(0, |z| z.load(Ordering::Relaxed))
        };
        tracing::info!(
            spruenge,
            neuer_block_in_hand = stand.sprung_neuer_block_in_hand.load(Ordering::Relaxed),
            unterlauf = stand.unterlauf.load(Ordering::Relaxed),
            unterlauf_ring_leer = stand.unterlauf_ring_leer.load(Ordering::Relaxed),
            unterlauf_im_sprung = stand.unterlauf_im_sprung.load(Ordering::Relaxed),
            halte_frames = stand.halte_frames.load(Ordering::Relaxed),
            unterlauf_anfang = stand.unterlauf_anfang.load(Ordering::Relaxed),
            wartezeit_null = klasse(0),
            wartezeit_bis_10ms = klasse(1),
            wartezeit_bis_50ms = klasse(2),
            wartezeit_ueber_50ms = klasse(3),
            "Schnitt-Spieler: Spruenge ausgefuehrt (kumulativ) — Loch, Halte-Blende und Wartezeit je Sprung"
        );
        self.gemeldet = spruenge;
        self.letzte = Some(std::time::Instant::now());
    }
}

fn schleife(mut seite: RendererSeite, post: &Arc<Postfach>, dienst: Option<Streamingdienst>) {
    let mut f = Fortschritt {
        plan: None,
        epoche: 0,
        naechster_ab: 0,
        schleife: None,
        ketten: leere_ketten(),
        vorlauf_noetig: false,
        vorlauf_puffer: vec![0.0; BLOCK_FRAMES * 2],
        melde_erster: None,
        kopf: 0,
        verlauf: Verlauf::neu(),
    };
    let mut arbeit = Renderarbeit::neu(dienst);
    arbeit.postfach = Some(Arc::clone(post));
    let mut sprungzeile = Sprungzeile::neu();
    loop {
        sprungzeile.schreibe(&seite.stand);
        // Alles, was wartet, in einem Griff: der kanonische Stand. Wie viele Blöcke jetzt im Ring liegen,
        // steht unmittelbar vor der Übernahme fest.
        if let Some((wartend, version)) = post.entnehmen() {
            f.verlauf.unterwegs = BLOECKE - seite.leer.slots();
            if !uebernehme(wartend, version, &mut f, &mut arbeit) {
                return;
            }
        }
        let gefuellt = fuelle_mit(&mut seite, &mut f, &mut arbeit);
        post.quittiere();
        if gefuellt == 0 {
            // Nichts zu tun: Deckel erreicht, Ende der Fläche oder kein Plan. Ein Block sind
            // 42 ms - eine Millisekunde Schlaf reicht, um rechtzeitig wieder nachzulegen.
            let schlaf = arbeit.ruhe_rest().map_or(Duration::from_millis(1), |rest| {
                rest.max(Duration::from_millis(1))
            });
            if let Some((wartend, version)) = post.warte(schlaf) {
                f.verlauf.unterwegs = BLOECKE - seite.leer.slots();
                if !uebernehme(wartend, version, &mut f, &mut arbeit) {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
fn uebernehme_alt_leeren(
    w: Wartend,
    version: u64,
    f: &mut Fortschritt,
    arbeit: &mut Renderarbeit,
) -> bool {
    arbeit.uebernommen_version = version;
    if w.beenden {
        return false;
    }
    // Wo der Kopf steht, bevor irgendetwas angewendet wird: Nur `SchleifeAus`
    // fragt danach (`Verlauf::lineares_ende`).
    if let Some(post) = &arbeit.postfach {
        f.kopf = post.stand.pos.load(Ordering::Relaxed);
    }
    if w.leeren {
        f.nimm(RendererBefehl::Leeren);
        arbeit.quelle_bereit();
    }
    if let Some((wunsch, false)) = w.schleife {
        f.nimm(wunsch.befehl());
    }
    match w.ersatz {
        Some(Ersatz::Plan {
            plan,
            epoche,
            ab,
            sprung,
        }) => {
            arbeit.plan_uebernehmen(f.plan.as_deref(), &plan);
            f.nimm(RendererBefehl::Plan {
                plan,
                epoche,
                ab,
                sprung,
            });
            arbeit.fortschritt = false;
            // Ein Sprung nennt eine andere Stelle: Die Pause nach einem
            // gescheiterten Block gilt dort nicht. Ein Parameterstand derselben
            // Quellen lässt sie stehen (`plan_uebernehmen` hebt sie auf, wenn
            // die Quellen wechseln).
            if sprung {
                arbeit.quelle_bereit();
            }
        }
        Some(Ersatz::Springen { ab, epoche }) => {
            f.nimm(RendererBefehl::Springen { ab, epoche });
            arbeit.fortschritt = false;
            arbeit.quelle_bereit();
        }
        None => {}
    }
    if let Some((wunsch, true)) = w.schleife {
        match wunsch {
            // Hinter einem Ersatz steht der Zeiger an dessen Stelle. Ihn hinter
            // die Naht zu setzen (`nimm`) liesse zwischen Stelle und Naht ein
            // Loch: Dort hat der neue Plan nichts gerechnet, und alte Blöcke
            // gelten nur bis zur Stelle.
            Schleifenwunsch::Aus => f.schleife = None,
            Schleifenwunsch::Setzen { .. } => {
                f.nimm(wunsch.befehl());
            }
        }
    }
    // Wo der Renderer jetzt ansetzt: Der Handler liest es für die nächste
    // Wechselstelle (`wechselstelle`). Ohne Plan rechnet er nichts.
    if let Some(post) = &arbeit.postfach {
        let zeiger = if f.plan.is_some() { f.naechster_ab } else { 0 };
        post.stand.plan_fertig_bis.store(zeiger, Ordering::Relaxed);
    }
    true
}

/// Der Produktionspfad im Gleichschritt: echter Renderer und echter Spieler, Callback für Callback.
#[cfg(test)]
pub(crate) mod gleichschritt;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::schnitt::ringe;
    use crate::decode::TrackPuffer;
    use crate::schnitt::pan_gains;
    use crate::schnitt::{Auftrag, Clip, Spur};
    use crate::schnitt_spieler::{baue, rendere_fenster};
    use std::path::PathBuf;

    /// Eine Fläche: ein Clip über zwei Takte bei 120 bpm, 48 kHz, aus
    /// einer konstanten Quelle - Ende bei 192 000 Frames.
    fn plan() -> Arc<Plan> {
        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: vec![Clip {
                pfad: PathBuf::from("C:/x/a.wav"),
                start_takt: 0.0,
                laenge_takte: 2.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
            spuren: vec![Spur::default()],
            master_db: 0.0,
        };
        let liste = baue(&auftrag).unwrap();
        let puffer = Arc::new(TrackPuffer::fuer_test(
            vec![0.5; 48_000 * 5 * 2].into_boxed_slice(),
            2,
            48_000,
            48_000 * 5,
        ));
        let quellen = vec![Quelle::binde(&liste.clips[0], puffer, 48_000)];
        Arc::new(Plan::neu(liste, quellen))
    }

    /// Ohne Plan passiert nichts.
    #[test]
    fn fuellt_bis_zum_deckel() {
        let (mut r, s) = ringe();
        let mut f = Fortschritt {
            plan: None,
            epoche: 0,
            naechster_ab: 0,
            schleife: None,
            ketten: leere_ketten(),
            vorlauf_noetig: false,
            vorlauf_puffer: vec![0.0; BLOCK_FRAMES * 2],
            melde_erster: None,
            kopf: 0,
            verlauf: Verlauf::neu(),
        };
        assert_eq!(fuelle(&mut r, &mut f), 0);
        f.plan = Some(plan());
        let n = fuelle(&mut r, &mut f);
        assert_eq!(n, MAX_VORAUS);
        assert_eq!(r.leer.slots(), BLOECKE - MAX_VORAUS, "der Rest bleibt frei");
        assert_eq!(f.naechster_ab, (MAX_VORAUS * BLOCK_FRAMES) as u64);
        // Die Blöcke liegen lückenlos und in Ordnung im Voll-Ring.
        let mut s = s;
        let mut erwartet = 0u64;
        while let Ok(b) = s.voll.pop() {
            assert_eq!(b.ab, erwartet);
            assert_eq!(b.len, BLOCK_FRAMES);
            assert_eq!(b.epoche, 0);
            // Inhalt: die 5-ms-Hülle am Anfang, sonst 0,5 mal Pan-Mitte
            // (Gleichleistung, also Wurzel aus einhalb - nicht 1,0).
            if b.ab > 0 {
                assert_eq!(b.daten[0], 0.5 * pan_gains(0.0).0, "Block ab {}", b.ab);
            }
            erwartet += b.len as u64;
            let _ = s.leer.push(b);
        }
        assert_eq!(erwartet, (MAX_VORAUS * BLOCK_FRAMES) as u64);
    }

    /// Am Ende der Fläche ist der letzte Block kürzer, und danach kommt
    /// nichts mehr - auch wenn Blöcke frei wären.
    #[test]
    fn das_ende_ist_ein_kurzer_block() {
        let (mut r, mut s) = ringe();
        let p = plan();
        let ende = p.liste.frames as u64;
        let mut f = Fortschritt {
            plan: Some(p),
            epoche: 3,
            // 1000 Frames vor dem Ende: der Block beginnt vor der 5-ms-Ausblende
            // (240 Frames), sein erster Frame ist also noch voll.
            naechster_ab: ende - 1_000,
            schleife: None,
            ketten: leere_ketten(),
            vorlauf_noetig: false,
            vorlauf_puffer: vec![0.0; BLOCK_FRAMES * 2],
            melde_erster: None,
            kopf: 0,
            verlauf: Verlauf::neu(),
        };
        assert_eq!(fuelle(&mut r, &mut f), 1);
        let b = s.voll.pop().unwrap();
        assert_eq!((b.ab, b.len, b.epoche), (ende - 1_000, 1_000, 3));
        assert_eq!(
            b.daten[0],
            0.5 * pan_gains(0.0).0,
            "vor der Ausblende noch voll"
        );
        let _ = s.leer.push(b);
        assert_eq!(fuelle(&mut r, &mut f), 0, "hinter dem Ende nichts mehr");
        assert_eq!(f.naechster_ab, ende);
    }

    /// Mit Schleife endet ein Durchlauf an der Naht und beginnt wieder bei
    /// `von` — dieselbe Epoche, lückenlos in der Reihenfolge, in der der
    /// Spieler liest. Kontrolle: Ohne die Schleife stünde hinter dem Ende
    /// der Fläche nichts mehr im Ring (`das_ende_ist_ein_kurzer_block`).
    #[test]
    fn die_schleife_wird_im_kreis_gerechnet() {
        let (mut r, mut s) = ringe();
        let mut f = Fortschritt {
            plan: Some(plan()),
            epoche: 5,
            naechster_ab: 0,
            schleife: None,
            ketten: leere_ketten(),
            vorlauf_noetig: false,
            vorlauf_puffer: vec![0.0; BLOCK_FRAMES * 2],
            melde_erster: None,
            kopf: 0,
            verlauf: Verlauf::neu(),
        };
        // Eine Schleife von drei Blöcken Länge: 0 .. 6144.
        let bis = 3 * BLOCK_FRAMES as u64;
        assert!(f.nimm(RendererBefehl::Schleife { von: 0, bis }));
        assert_eq!(fuelle(&mut r, &mut f), MAX_VORAUS);
        let mut erwartet = 0u64;
        let mut n = 0;
        while let Ok(b) = s.voll.pop() {
            assert_eq!(b.ab, erwartet, "Block {n} liegt falsch");
            assert_eq!(b.epoche, 5, "die Naht ist keine neue Epoche");
            erwartet += b.len as u64;
            if erwartet >= bis {
                erwartet = 0;
            }
            n += 1;
            let _ = s.leer.push(b);
        }
        assert_eq!(n, MAX_VORAUS, "der Deckel gilt auch im Kreis");
    }

    #[test]
    fn die_naht_holt_den_renderer_zurueck() {
        let mut f = Fortschritt {
            plan: Some(plan()),
            epoche: 0,
            naechster_ab: 50_000,
            schleife: None,
            ketten: leere_ketten(),
            vorlauf_noetig: false,
            vorlauf_puffer: vec![0.0; BLOCK_FRAMES * 2],
            melde_erster: None,
            kopf: 0,
            verlauf: Verlauf::neu(),
        };
        assert!(f.nimm(RendererBefehl::Schleife {
            von: 1_000,
            bis: 40_000
        }));
        assert_eq!(
            f.naechster_ab, 1_000,
            "hinter der Naht: zurueck an den Anfang"
        );
        f.kopf = 38_000;
        // Der Ring: der Block des Kopfes, das Stueck bis zur Naht, dahinter schon die naechste Runde.
        assert!(ring_gefuellt(&mut f, 1_000, 40_000, 37_000, 4));
        assert!(f.nimm(RendererBefehl::SchleifeAus));
        assert_eq!(
            f.naechster_ab, 40_000,
            "ohne Schleife geht es hinter der Naht weiter"
        );
        assert!(f.schleife.is_none());
        // Ein Bereich ohne Länge ist keine Schleife.
        assert!(f.nimm(RendererBefehl::Schleife { von: 7, bis: 7 }));
        assert!(f.schleife.is_none());
    }

    /// Der Zeiger, den ein Renderer ohne Audio nach `n` Blöcken ab `erster` hätte, und ob er dabei umgebrochen
    /// ist. Die Blöcke gehen in den Verlauf wie in `fuelle_mit`: Die Naht schneidet den Block, und dahinter geht
    /// es an `von` zurück — erst beim nächsten Block, wie im Renderer. Ob der Zeiger umgebrochen ist, rechnet das
    /// Modell aus den entrollten Stellen, nicht aus dem Verlauf, den der Renderer befragt.
    fn ring_gefuellt(f: &mut Fortschritt, von: u64, bis: u64, erster: u64, n: usize) -> bool {
        let mut stelle = erster;
        let mut umgebrochen = false;
        for _ in 0..n {
            if stelle >= bis {
                stelle = von;
                umgebrochen = true;
            }
            let len = (bis - stelle).min(BLOCK_FRAMES as u64);
            f.verlauf.merke(stelle, len as usize, f.epoche);
            stelle += len;
        }
        f.naechster_ab = stelle;
        f.verlauf.unterwegs = n;
        umgebrochen
    }

    fn alter_zeiger_nach_schleife_aus(von: u64, bis: u64, zeiger: u64, kopf: u64) -> u64 {
        let vorrat = (MAX_VORAUS * BLOCK_FRAMES) as u64;
        let gewickelt = bis.saturating_sub(von) <= vorrat || zeiger < kopf;
        if zeiger < bis && gewickelt {
            bis
        } else {
            zeiger
        }
    }

    #[test]
    fn schleife_aus_setzt_den_zeiger_nur_dann_hinter_die_naht_wenn_der_ring_sie_ueberschreitet() {
        let block = BLOCK_FRAMES as u64;
        let lang = 3 * MAX_VORAUS as u64 * block; // laenger als der Vorrat des Renderers
        let mut f = Fortschritt {
            plan: Some(plan()),
            epoche: 0,
            naechster_ab: 0,
            schleife: None,
            ketten: leere_ketten(),
            vorlauf_noetig: false,
            vorlauf_puffer: vec![0.0; BLOCK_FRAMES * 2],
            melde_erster: None,
            kopf: 0,
            verlauf: Verlauf::neu(),
        };
        // Dieselbe Runde: Der Ring reicht acht Bloecke ab dem Kopf, weit vor der Naht. Der
        // Zeiger bleibt, wo er ist.
        assert!(f.nimm(RendererBefehl::Schleife { von: 0, bis: lang }));
        f.kopf = 10_000;
        assert!(!ring_gefuellt(&mut f, 0, lang, 10_000, 8));
        assert!(f.nimm(RendererBefehl::SchleifeAus));
        assert_eq!(
            f.naechster_ab,
            10_000 + 8 * block,
            "in derselben Runde bleibt der Zeiger: Der Ring ist bis dorthin linear gerechnet"
        );
        assert!(f.schleife.is_none());

        // Die naechste Runde: Der Kopf steht kurz vor der Naht, der Ring reicht ueber sie, der
        // Zeiger ist an den Anfang gewickelt. Er geht an die Naht.
        assert!(f.nimm(RendererBefehl::Schleife { von: 0, bis: lang }));
        f.kopf = lang - 3 * block;
        assert!(ring_gefuellt(&mut f, 0, lang, lang - 3 * block, 8));
        assert_eq!(
            f.naechster_ab,
            5 * block,
            "Vorbedingung: der Zeiger ist an den Anfang gewickelt"
        );
        assert!(f.nimm(RendererBefehl::SchleifeAus));
        assert_eq!(
            f.naechster_ab, lang,
            "gewickelt: Was hinter der Naht im Ring liegt, ist fuer den linearen Lauf wertlos"
        );

        // Eine Schleife, die nicht laenger ist als der Vorrat, bei teilgefuelltem Ring: Der
        // Zeiger steht drei Bloecke hinter dem Kopf, in derselben Runde, sieben Bloecke vor der
        // Naht.
        let kurz = 10 * block;
        assert!(f.nimm(RendererBefehl::Schleife {
            von: 1_000,
            bis: 1_000 + kurz
        }));
        f.kopf = 1_500;
        assert!(!ring_gefuellt(&mut f, 1_000, 1_000 + kurz, 1_500, 3));
        assert!(f.nimm(RendererBefehl::SchleifeAus));
        assert_eq!(
            f.naechster_ab,
            1_500 + 3 * block,
            "teilgefuellter Ring: Der Zeiger bleibt"
        );

        // Dieselbe kurze Schleife bei vollem Ring: Er enthaelt immer einen Umbruch, und der
        // Zeiger geht an die Naht.
        assert!(f.nimm(RendererBefehl::Schleife {
            von: 1_000,
            bis: 1_000 + kurz
        }));
        f.kopf = 1_500;
        assert!(ring_gefuellt(
            &mut f,
            1_000,
            1_000 + kurz,
            1_500,
            MAX_VORAUS
        ));
        assert!(f.nimm(RendererBefehl::SchleifeAus));
        assert_eq!(f.naechster_ab, 1_000 + kurz, "voller Ring: an die Naht");
    }

    /// Die Erwartung kommt aus dem Modell — ist der Zeiger umgebrochen, aus den entrollten Stellen gerechnet, geht er
    /// an die Naht, sonst bleibt er —, nicht aus der geprüften Funktion. Ohne einen umgebrochenen Zeiger unter den
    /// Fällen bewiese die Probe nichts.
    #[test]
    fn schleife_aus_folgt_jedem_zustand_des_rings() {
        let block = BLOCK_FRAMES as u64;
        let plan = plan();
        let mut verglichen = 0_usize;
        let mut alt_daneben = 0_usize;
        let mut beispiel: Option<String> = None;
        for bloecke in [1_u64, 2, 3, 5, 10, 16, 17, 24] {
            for ueberstand in [0_u64, 500, block - 1] {
                let von = 1_000;
                let bis = von + bloecke * block + ueberstand;
                for anfang in [0_u64, 700, (bis - von) / 2, bis - von - 1] {
                    let erster = von + anfang;
                    let erste_len = (bis - erster).min(block);
                    for n in 0..=BLOECKE {
                        for versatz in [0_u64, 1, erste_len - 1] {
                            let mut f = startzustand(Arc::clone(&plan), Some((von, bis)));
                            f.epoche = 3;
                            let umgebrochen = ring_gefuellt(&mut f, von, bis, erster, n);
                            f.kopf = erster + versatz;
                            let zeiger = f.naechster_ab;
                            let erwartet = if umgebrochen { bis } else { zeiger };
                            let alt = alter_zeiger_nach_schleife_aus(von, bis, zeiger, f.kopf);
                            assert!(f.nimm(RendererBefehl::SchleifeAus));
                            assert_eq!(
                                f.naechster_ab, erwartet,
                                "Schleife [{von}, {bis}), Ring ab {erster} mit {n} Blöcken, Kopf {}, \
                                 Zeiger vorher {zeiger}, umgebrochen: {umgebrochen}",
                                f.kopf
                            );
                            if n > 0 && alt != erwartet {
                                alt_daneben += 1;
                                beispiel.get_or_insert_with(|| {
                                    format!(
                                        "Schleife [{von}, {bis}), {n} Blöcke ab {erster}: die Vergleichsregel setzt den Zeiger auf {alt}, richtig ist {erwartet}"
                                    )
                                });
                            }
                            verglichen += 1;
                        }
                    }
                }
            }
        }
        assert!(verglichen > 4_000, "nur {verglichen} Vergleiche");
        assert!(
            alt_daneben > 0,
            "die Vergleichsregel lag in keinem Fall daneben — die Probe sähe den Fehler nicht"
        );
        // Zum Nachlesen im Lauf (`--nocapture`): wie viele und welcher.
        eprintln!(
            "Schleife aus: {verglichen} Zustände verglichen, die Vergleichsregel lag in {alt_daneben} daneben, z. B. {}",
            beispiel.unwrap_or_default()
        );
    }

    /// Welche Regel „Schleife aus“ für den Zeiger benutzt.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum AusRegel {
        /// Der Ring entscheidet (`Verlauf::lineares_ende`).
        Neu,
        Alt,
    }

    impl Feld {
        /// „Schleife aus“, wie `schnitt_schleife` es schickt — erst der Spieler, dann der Renderer.
        fn schleife_aus(&mut self, regel: AusRegel) {
            let Some((von, bis)) = self.schleife.take() else {
                return;
            };
            self.spieler.schleife_aus();
            match regel {
                AusRegel::Neu => self.post.einreihen(RendererBefehl::SchleifeAus),
                AusRegel::Alt => {
                    self.f.kopf = self.seite.stand.pos.load(Ordering::Relaxed);
                    self.f.schleife = None;
                    self.f.naechster_ab =
                        alter_zeiger_nach_schleife_aus(von, bis, self.f.naechster_ab, self.f.kopf);
                }
            }
        }
    }

    #[derive(Debug)]
    struct Durchlauf {
        /// Frames, in denen der Kopf nicht vorrückte.
        stumm: usize,
        /// Frames Stille, die der Spieler als Unterlauf zählte.
        unterlauf: u64,
        falsch: usize,
        kopf: u64,
        zeiger_vor_der_naht: bool,
    }

    /// Ein Ring mit nur `kappe` Blöcken: Den Rest des Pools hält die Probe zurück, und der Renderer hört auf, sobald
    /// sechzehn Blöcke ausserhalb des Leer-Rings liegen. Das ist der Zustand einer eben gesetzten Schleife oder eines
    /// Renderers, der auf einen Quellblock wartet. Der Kopf steht bei `kopf_ziel`, dann geht „Schleife aus“ nach `regel`,
    /// und es wird weitergespielt, bis der Kopf 5 000 Frames hinter der alten Naht sein müsste.
    fn schleife_aus_bei_ring_mit(regel: AusRegel, kappe: usize, kopf_ziel: u64) -> Durchlauf {
        let puffer = quelle_puffer(12);
        let plan = flaeche(&puffer, &[(0.0, 5.0, 0.0)], 0.0); // 5 Takte = 10 s
        let referenz = ganze_flaeche(&plan);
        let bis = 10 * BLOCK_FRAMES as u64; // zehn Bloecke: kuerzer als der Vorrat von sechzehn
        let mut feld = Feld::neu(vec![plan], Stelle::Neu);
        let gehalten: Vec<crate::audio::schnitt::Block> = (0..MAX_VORAUS - kappe)
            .map(|_| feld.seite.leer.pop().expect("der Pool ist voll"))
            .collect();
        feld.starte(0);
        feld.schleife_setzen(0, bis);
        let mut runden = 0;
        while feld.spieler.pos() < kopf_ziel {
            feld.spiele(1, true);
            runden += 1;
            assert!(runden < 400, "der Kopf erreicht {kopf_ziel} nie");
        }
        // Die Vorbedingung, am Modell: Der Ring reicht `kappe` Bloecke ab dem Block des Kopfes.
        let kopf_block = feld.spieler.pos() / BLOCK_FRAMES as u64;
        let zeiger_vor_der_naht = (kopf_block + kappe as u64) * (BLOCK_FRAMES as u64) < bis;
        feld.schleife_aus(regel);
        let ab = feld.ausgabe.len();
        let unterlauf_vorher = feld.seite.stand.unterlauf.load(Ordering::Relaxed);
        feld.spiele(120, true);
        let mut stumm = 0;
        let mut falsch = 0;
        for &(vor, nach, links, _rechts) in &feld.ausgabe[ab..] {
            if nach == vor {
                stumm += 1;
            } else if nach == vor + 1 && vor >= bis {
                let soll = referenz[2 * vor as usize];
                if (links - soll).abs() > 2e-3 {
                    falsch += 1;
                }
            }
        }
        let ergebnis = Durchlauf {
            stumm,
            unterlauf: feld.seite.stand.unterlauf.load(Ordering::Relaxed) - unterlauf_vorher,
            falsch,
            kopf: feld.spieler.pos(),
            zeiger_vor_der_naht,
        };
        drop(gehalten);
        ergebnis
    }

    /// „Schleife aus“ auf einem kalten oder teilgefüllten Ring lässt den Kopf nicht stehen — am Signal des echten
    /// Spielers, im Gleichschritt mit dem echten Renderer. Die Schleife ist zehn Blöcke lang, also kürzer als der Vorrat;
    /// im Ring liegen nur zwei bis neun Blöcke, der Zeiger hat die Naht nicht erreicht.
    ///
    /// Grün mit dem Ring: kein Frame ohne Vorrücken, keine Stille, jeder Frame hinter der Naht ist der der Quelle, und der
    /// Kopf läuft über die ehemalige Naht hinaus.
    #[test]
    fn schleife_aus_auf_kaltem_ring_laeuft_ueber_die_ehemalige_naht() {
        // (Plätze im Ring, Stelle des Kopfes): Der Zeiger steht danach zwei bis neun Blöcke hinter dem Block des Kopfes.
        let faelle: [(usize, u64); 6] = [
            (2, 100),
            (2, 3_000),
            (3, 5_000),
            (5, 2_100),
            (7, 4_200),
            (9, 100),
        ];
        let mut alt_kaputt = 0;
        for (kappe, kopf_ziel) in faelle {
            let alt = schleife_aus_bei_ring_mit(AusRegel::Alt, kappe, kopf_ziel);
            let neu = schleife_aus_bei_ring_mit(AusRegel::Neu, kappe, kopf_ziel);
            // Zum Nachlesen im Lauf (`--nocapture`): was am Signal geschah, mit beiden Regeln.
            eprintln!(
                "Ring {kappe}, Kopf {kopf_ziel}: Vergleichsregel {} Frames ohne Vorrücken (Kopf bleibt bei {}), geltende Regel {} (Kopf bei {})",
                alt.stumm, alt.kopf, neu.stumm, neu.kopf
            );
            assert!(
                alt.zeiger_vor_der_naht && neu.zeiger_vor_der_naht,
                "Vorbedingung: Der Zeiger steht noch vor der Naht (Ring {kappe}, Kopf {kopf_ziel})"
            );
            // Die Kontrolle des Melders. Sähe die Probe einen stehenden Kopf nicht, bewiese
            // ihr Grün nichts.
            assert!(
                alt.stumm > 1_000,
                "die Vergleichsregel liess den Kopf nicht stehen (Ring {kappe}, Kopf {kopf_ziel}): {alt:?}"
            );
            alt_kaputt += 1;
            assert_eq!(
                (neu.stumm, neu.unterlauf, neu.falsch),
                (0, 0, 0),
                "Ring {kappe}, Kopf {kopf_ziel}: {neu:?}"
            );
            assert!(
                neu.kopf > 10 * BLOCK_FRAMES as u64 + 5_000,
                "Ring {kappe}, Kopf {kopf_ziel}: Der Kopf kam nicht über die ehemalige Naht: {neu:?}"
            );
        }
        assert_eq!(alt_kaputt, faelle.len());
    }

    /// Die Kontrolle: Ein Ring, der die Naht erreicht oder überschreitet — der Zeiger genau an der Naht, schon
    /// umgebrochen, der volle Ring —, läuft mit beiden Regeln ohne Stille über die Naht hinaus.
    #[test]
    fn schleife_aus_auf_dem_ring_der_die_naht_erreicht_bleibt_lueckenlos() {
        // (Plätze im Ring, Stelle des Kopfes): Block des Kopfes + Plätze = 10 (genau an der Naht), 12 und 16.
        let faelle: [(usize, u64); 3] = [(8, 4_200), (10, 4_200), (16, 4_200)];
        for (kappe, kopf_ziel) in faelle {
            for regel in [AusRegel::Neu, AusRegel::Alt] {
                let d = schleife_aus_bei_ring_mit(regel, kappe, kopf_ziel);
                assert!(
                    !d.zeiger_vor_der_naht,
                    "Vorbedingung: Der Ring erreicht die Naht (Ring {kappe}, Kopf {kopf_ziel})"
                );
                assert_eq!(
                    (d.stumm, d.unterlauf, d.falsch),
                    (0, 0, 0),
                    "{regel:?}, Ring {kappe}, Kopf {kopf_ziel}: {d:?}"
                );
                assert!(
                    d.kopf > 10 * BLOCK_FRAMES as u64 + 5_000,
                    "{regel:?}, Ring {kappe}, Kopf {kopf_ziel}: Der Kopf kam nicht über die Naht: {d:?}"
                );
            }
        }
    }

    /// Ein Sprung setzt den nächsten Block und die Epoche; ein Plan-
    /// Wechsel ebenso; Beenden beendet.
    #[test]
    fn befehle_setzen_den_fortschritt() {
        let mut f = Fortschritt {
            plan: None,
            epoche: 0,
            naechster_ab: 0,
            schleife: None,
            ketten: leere_ketten(),
            vorlauf_noetig: false,
            vorlauf_puffer: vec![0.0; BLOCK_FRAMES * 2],
            melde_erster: None,
            kopf: 0,
            verlauf: Verlauf::neu(),
        };
        assert!(f.nimm(RendererBefehl::Plan {
            plan: plan(),
            epoche: 1,
            ab: 500,
            sprung: false,
        }));
        assert_eq!((f.epoche, f.naechster_ab), (1, 500));
        assert!(f.nimm(RendererBefehl::Springen { ab: 7, epoche: 2 }));
        assert_eq!((f.epoche, f.naechster_ab), (2, 7));
        assert!(f.plan.is_some());
        assert!(f.nimm(RendererBefehl::Leeren));
        assert!(f.plan.is_none());
        assert!(!f.nimm(RendererBefehl::Beenden));
    }

    /// Der Thread läuft, füllt von allein und lässt sich beenden.
    #[test]
    fn der_thread_fuellt_von_allein() {
        let (r, s) = ringe();
        let renderer = Renderer::starte(r).unwrap();
        assert!(renderer.sende(RendererBefehl::Plan {
            plan: plan(),
            epoche: 0,
            ab: 0,
            sprung: true,
        }));
        let start = std::time::Instant::now();
        while s.voll.slots() < MAX_VORAUS {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "nach 5 s erst {} Blöcke",
                s.voll.slots()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        drop(renderer);
        assert_eq!(
            s.voll.slots(),
            MAX_VORAUS,
            "nach dem Ende kommt nichts mehr"
        );
    }

    /// Der Produktionsrenderer liest eine normale Quelle über feste Brokerblöcke. Zwei
    /// überlagerte Clips derselben Datei teilen dabei die Decodearbeit; das fertige
    /// 2048er Ergebnis ist bitgleich zum Vollpufferweg.
    #[test]
    fn renderer_streamt_und_teilt_identische_pcm_bloecke() {
        let ordner = crate::testordner::Testordner::neu("schnitt-stream");
        let pfad = ordner.join("quelle.wav");
        let frames = 48_000usize;
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let wert = n as f32 / frames as f32 * 0.2;
            pcm.extend_from_slice(&[wert, -wert]);
        }
        let mut schreiber = crate::aufnahme::WavSchreiber::neu(&pfad, 48_000, 2).unwrap();
        schreiber.schreibe(&pcm).unwrap();
        schreiber.sichere().unwrap();

        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: vec![
                Clip {
                    pfad: pfad.clone(),
                    start_takt: 0.0,
                    laenge_takte: 0.25,
                    quelle_start_s: 0.0,
                    gain: 0.5,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
                Clip {
                    pfad: pfad.clone(),
                    start_takt: 0.0,
                    laenge_takte: 0.25,
                    quelle_start_s: 0.0,
                    gain: 0.25,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
            ],
            spuren: vec![Spur::default()],
            master_db: 0.0,
        };
        let liste = baue(&auftrag).unwrap();
        let voll = Arc::new(crate::decode::lade(&pfad).unwrap());
        let volle_quellen: Vec<_> = liste
            .clips
            .iter()
            .map(|c| Quelle::binde(c, voll.clone(), 48_000))
            .collect();
        let mut erwartet = vec![0.0; BLOCK_FRAMES * 2];
        rendere_fenster(
            &liste,
            &volle_quellen,
            0,
            &mut erwartet,
            &mut leere_ketten(),
        );

        let laufzeit = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()
            .unwrap();
        let pcm_quelle = laufzeit
            .block_on(crate::ressourcen::pcm_stream::PcmQuelle::dateifassung(
                pfad.clone(),
            ))
            .unwrap();
        let quellen: Vec<_> = liste
            .clips
            .iter()
            .map(|c| {
                Quelle::binde_basis(
                    c,
                    crate::schnitt_spieler::Quellbasis::Blockweise(pcm_quelle.clone()),
                    48_000,
                )
            })
            .collect();
        let broker = Laufzeitbroker::speicherschonend();
        let (r, mut s) = ringe();
        let renderer =
            Renderer::starte_mit_broker(r, broker.clone(), laufzeit.handle().clone()).unwrap();
        assert!(renderer.sende(RendererBefehl::Plan {
            plan: Arc::new(Plan::neu(liste, quellen)),
            epoche: 9,
            ab: 0,
            sprung: true,
        }));
        let start = std::time::Instant::now();
        while s.voll.slots() == 0 {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "Streamingrenderer liefert nach fünf Sekunden keinen Block"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        let block = s.voll.pop().unwrap();
        assert_eq!((block.ab, block.len, block.epoche), (0, BLOCK_FRAMES, 9));
        assert_eq!(
            block.daten[..BLOCK_FRAMES * 2]
                .iter()
                .map(|x| x.to_bits())
                .collect::<Vec<_>>(),
            erwartet.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
        );
        let bilanz = broker.bilanz();
        assert!(bilanz.worker_gestartet >= 1);
        assert!(
            bilanz.cachetreffer >= 1,
            "zweiter Clip muss denselben PCM-Block treffen: {bilanz:?}"
        );
        assert!(
            broker.cachebilanz().bytes <= 2 * crate::ressourcen::pcm_stream::PCM_BLOCK_BYTES_MAX
        );
        drop(renderer);
        drop(laufzeit);
    }

    // -----------------------------------------------------------------------
    // Stau, Abbruch und Ende — gegen den echten Renderer-Thread und den echten Broker.
    // Die Fehlerlage wird mit einer verzögerten Quellanforderung nachgestellt:
    // Vier Blockierer belegen alle Plätze der Klasse `HoerbaresVorladen`; die
    // Anforderung des Renderers wartet dann im Broker, und der Renderer-Thread steht
    // in seinem `block_on`.

    use crate::ressourcen::pcm_stream::PcmQuelle;
    use crate::ressourcen::{Bedarf, Jobklasse};
    use crate::schnitt_spieler::Quellbasis;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// Laufzeit, Broker und eine echte Quelldatei (konstant 0,25, Stereo, 3 s).
    struct Werkstatt {
        laufzeit: tokio::runtime::Runtime,
        broker: Laufzeitbroker,
        pfad: PathBuf,
        pcm_quelle: PcmQuelle,
        _ordner: crate::testordner::Testordner,
    }

    impl Werkstatt {
        fn neu(name: &str) -> Self {
            let ordner = crate::testordner::Testordner::neu(name);
            let pfad = ordner.join("quelle.wav");
            {
                let mut pcm = Vec::with_capacity(48_000 * 6 * 2);
                for _ in 0..48_000 * 6 {
                    pcm.extend_from_slice(&[0.25_f32, 0.25]);
                }
                let mut schreiber = crate::aufnahme::WavSchreiber::neu(&pfad, 48_000, 2).unwrap();
                schreiber.schreibe(&pcm).unwrap();
                schreiber.sichere().unwrap();
                // Der Schreiber muss fallen, bevor die Dateifassung genommen wird. Beim Fallen
                // schreibt er den Kopf noch einmal (`Drop`), und damit wandert die Änderungszeit.
            }
            let laufzeit = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(4)
                .build()
                .unwrap();
            let pcm_quelle = laufzeit
                .block_on(PcmQuelle::dateifassung(pfad.clone()))
                .unwrap();
            Self {
                laufzeit,
                broker: Laufzeitbroker::speicherschonend(),
                pfad,
                pcm_quelle,
                _ordner: ordner,
            }
        }

        /// Eine Fläche aus `anzahl` Clips hintereinander (je 0,04 Takt = 3 840
        /// Frames) derselben Datei, Spurpegel `db`. Je mehr Clips, desto schwerer
        /// der Plan.
        fn plan(&self, anzahl: usize, db: f32) -> Arc<Plan> {
            let clips: Vec<Clip> = (0..anzahl)
                .map(|i| Clip {
                    pfad: self.pfad.clone(),
                    start_takt: i as f64 * 0.04,
                    laenge_takte: 0.04,
                    // Hundert Clips je Quellabschnitt: Das Fenster am Anfang liest
                    // einen anderen Quellblock als das Fenster weit hinten.
                    quelle_start_s: (i / 100) as f64 * 2.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                })
                .collect();
            let auftrag = Auftrag {
                tempo: 120.0,
                abtastrate: 48_000,
                clips,
                spuren: vec![Spur {
                    db,
                    ..Spur::default()
                }],
                master_db: 0.0,
            };
            let liste = baue(&auftrag).unwrap();
            let quellen: Vec<_> = liste
                .clips
                .iter()
                .map(|c| {
                    Quelle::binde_basis(c, Quellbasis::Blockweise(self.pcm_quelle.clone()), 48_000)
                })
                .collect();
            Arc::new(Plan::neu(liste, quellen))
        }

        /// Belegt alle vier Plätze der Klasse `HoerbaresVorladen`, bis das
        /// Tor geöffnet wird (oder der Wächter fällt).
        fn sperre_vorladen(&self) -> Tor {
            let frei = Arc::new(AtomicBool::new(false));
            let laufen = Arc::new(AtomicUsize::new(0));
            for _ in 0..4 {
                let broker = self.broker.clone();
                let frei = Arc::clone(&frei);
                let laufen = Arc::clone(&laufen);
                self.laufzeit.spawn(async move {
                    let _ = broker
                        .ausfuehren(
                            Bedarf {
                                klasse: Jobklasse::HoerbaresVorladen,
                                cpu_einheiten: 1,
                                io_einheiten: 1,
                                bytes_spitze: 1024,
                                bytes_ergebnis_max: 0,
                                ergebnis: None,
                                absicht: None,
                            },
                            move |schein| {
                                laufen.fetch_add(1, Ordering::SeqCst);
                                while !frei.load(Ordering::Acquire) && !schein.soll_abbrechen() {
                                    std::thread::sleep(Duration::from_millis(1));
                                }
                                Ok::<_, String>(())
                            },
                        )
                        .await;
                });
            }
            let start = std::time::Instant::now();
            while laufen.load(Ordering::SeqCst) < 4 {
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "die vier Blockierer laufen nicht"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            Tor { frei }
        }

        /// Wartet, bis die Anforderung des Renderers im Broker steht — dann
        /// wartet sein Thread auf den Block.
        ///
        /// Die vier Blockierer zählen selbst als offene Anfragen; die des Renderers ist
        /// die fünfte.
        fn warte_bis_der_renderer_wartet(&self) {
            let start = std::time::Instant::now();
            while self.broker.bilanz().offene_anfragen < 5 {
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "der Renderer hat nie einen Quellblock angefordert: {:?}",
                    self.broker.bilanz()
                );
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        fn warte_bis(&self, was: &str, frist: Duration, mut bedingung: impl FnMut() -> bool) {
            let start = std::time::Instant::now();
            while !bedingung() {
                assert!(
                    start.elapsed() < frist,
                    "nicht erreicht: {was} (Broker: {:?})",
                    self.broker.bilanz()
                );
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// Das Tor der Blockierer — und ihr Wächter: Fällt der Test, öffnet es sich.
    struct Tor {
        frei: Arc<AtomicBool>,
    }

    impl Tor {
        fn oeffnen(&self) {
            self.frei.store(true, Ordering::Release);
        }
    }

    impl Drop for Tor {
        fn drop(&mut self) {
            self.oeffnen();
        }
    }

    /// Hängt ein Decode, stellt ein 60-Hz-Reglerzug keine Pläne in eine Warteschlange:
    /// Zehn Sekunden mit 60 Plänen sind 600 Pläne — und von ihnen darf höchstens einer
    /// warten, ersetzt durch den jeweils jüngeren. Der Endwert klingt danach, und der
    /// Spieler sieht ihn als angewendet.
    #[test]
    fn ein_haengender_decode_staut_keine_plaene_auf() {
        let w = Werkstatt::neu("stau");
        let (r, mut s) = ringe();
        let stand = Arc::clone(&r.stand);
        let renderer =
            Renderer::starte_mit_broker(r, w.broker.clone(), w.laufzeit.handle().clone()).unwrap();
        // Erst der Renderer, dann das Tor: Fällt der Test, öffnet sich das Tor
        // vor dem Ende des Renderers (Rust gibt in umgekehrter Reihenfolge frei).
        let tor = w.sperre_vorladen();

        // Der erste Plan: Der Renderer fordert Block 0 an und wartet darauf.
        assert!(renderer.sende(RendererBefehl::Plan {
            plan: w.plan(300, -6.0),
            epoche: 1,
            ab: 0,
            sprung: true,
        }));
        w.warte_bis_der_renderer_wartet();

        // 600 Pläne, jeder ein anderer Pegel, der letzte −6 dB. Die Plan-Größe
        // ist die Schwere: 300 Clips je Plan.
        let mut schwach = Vec::new();
        for k in 0..600_u32 {
            let db = if k == 599 {
                -6.0
            } else {
                -20.0 + k as f32 * 0.02
            };
            let plan = w.plan(300, db);
            schwach.push(Arc::downgrade(&plan));
            assert!(renderer.sende(RendererBefehl::Plan {
                plan,
                epoche: 2 + k,
                ab: 8_192,
                sprung: false,
            }));
        }
        let wartend = schwach.iter().filter(|p| p.strong_count() > 0).count();
        assert!(
            wartend <= 2,
            "{wartend} von 600 Plänen warten, obwohl nur der jüngste gilt \
             (je Plan 300 Clips): die Warteschlange wächst mit jedem Zug"
        );

        // Der Decode kommt: Der Endwert klingt. Plan 599 hat −6 dB, Epoche 601.
        let ein_plan = w.plan(300, -6.0).geschaetzte_bytes();
        eprintln!(
            "Zahlen: Spitze {} Absichten, {} Byte; {} verdraengt; ein Plan {} Byte (geschaetzt); lebend {}",
            stand.plan_queue_spitze.load(Ordering::Relaxed),
            stand.plan_queue_bytes_spitze.load(Ordering::Relaxed),
            stand.plaene_ueberholt.load(Ordering::Relaxed),
            ein_plan,
            wartend
        );
        assert!(
            stand.plan_queue_spitze.load(Ordering::Relaxed) <= 4,
            "Spitze {} Absichten",
            stand.plan_queue_spitze.load(Ordering::Relaxed)
        );
        assert!(
            stand.plan_queue_bytes_spitze.load(Ordering::Relaxed) <= 2 * ein_plan,
            "Spitze {} Byte bei {} Byte je Plan",
            stand.plan_queue_bytes_spitze.load(Ordering::Relaxed),
            ein_plan
        );
        assert!(
            stand.plaene_ueberholt.load(Ordering::Relaxed) >= 590,
            "nur {} Plaene verdraengt",
            stand.plaene_ueberholt.load(Ordering::Relaxed)
        );

        tor.oeffnen();
        let erwartet = 0.25 * 10.0_f32.powf(-6.0 / 20.0) * pan_gains(0.0).0;
        let mut gefunden = None;
        let beginn = std::time::Instant::now();
        while gefunden.is_none() {
            while let Ok(b) = s.voll.pop() {
                if b.epoche == 601 {
                    gefunden = Some(b.daten[0]);
                    break;
                }
                let _ = s.leer.push(b);
            }
            if gefunden.is_none() {
                assert!(
                    beginn.elapsed() < Duration::from_secs(10),
                    "kein Block der letzten Epoche: Thread lebt {}, vorbereitet {}, \
                     fertig bis {}, angefordert {}, Broker {:?}",
                    renderer.post.lebt.load(Ordering::Acquire),
                    stand.epoche_vorbereitet.load(Ordering::Relaxed),
                    stand.plan_fertig_bis.load(Ordering::Relaxed),
                    stand.epoche_angefordert.load(Ordering::Relaxed),
                    w.broker.bilanz()
                );
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let wert = gefunden.unwrap();
        assert!(
            (wert - erwartet).abs() < 1e-3,
            "der Endwert klingt nicht: {wert} statt {erwartet}"
        );
        drop(renderer);
    }

    /// `Renderer::drop` hängt nicht an einem blockierten Worker.
    #[test]
    fn drop_haengt_nicht_an_einem_blockierten_decode() {
        let w = Werkstatt::neu("drop");
        let (r, _s) = ringe();
        let renderer =
            Renderer::starte_mit_broker(r, w.broker.clone(), w.laufzeit.handle().clone()).unwrap();
        let tor = w.sperre_vorladen();
        assert!(renderer.sende(RendererBefehl::Plan {
            plan: w.plan(10, -6.0),
            epoche: 1,
            ab: 0,
            sprung: true,
        }));
        w.warte_bis_der_renderer_wartet();

        let (fertig_tx, fertig_rx) = std::sync::mpsc::channel();
        let beginn = std::time::Instant::now();
        std::thread::spawn(move || {
            drop(renderer);
            let _ = fertig_tx.send(());
        });
        let quittiert = fertig_rx.recv_timeout(Duration::from_millis(1_000)).is_ok();
        let dauer = beginn.elapsed();
        tor.oeffnen();
        assert!(
            quittiert,
            "drop quittierte nicht binnen einer Sekunde (Steuerpfad blockiert, {dauer:?})"
        );
    }

    /// Ein Sprung an eine ganz andere Stelle macht den wartenden Decode wertlos: Der
    /// Renderer lässt die Anforderung fallen, statt erst den alten Block abzuwarten.
    #[test]
    fn ein_sprung_laesst_die_alte_quellanforderung_fallen() {
        let w = Werkstatt::neu("sprung");
        let (r, _s) = ringe();
        let renderer =
            Renderer::starte_mit_broker(r, w.broker.clone(), w.laufzeit.handle().clone()).unwrap();
        let tor = w.sperre_vorladen();
        assert!(renderer.sende(RendererBefehl::Plan {
            plan: w.plan(300, -6.0),
            epoche: 1,
            ab: 0,
            sprung: true,
        }));
        w.warte_bis_der_renderer_wartet();
        assert_eq!(w.broker.bilanz().anfragen_abgebrochen, 0);

        // Weit hinter dem ersten Fenster (16 Blöcke = 32 768 Frames).
        assert!(renderer.sende(RendererBefehl::Springen {
            ab: 600_000,
            epoche: 2,
        }));
        w.warte_bis(
            "die alte Anforderung ist abgemeldet",
            Duration::from_secs(1),
            || w.broker.bilanz().anfragen_abgebrochen >= 1,
        );
        tor.oeffnen();
        drop(renderer);
    }

    /// Wird die Fläche entladen, fällt die wartende Anforderung — nicht erst der
    /// Decode, der niemanden mehr interessiert.
    #[test]
    fn leeren_laesst_die_wartende_quellanforderung_fallen() {
        let w = Werkstatt::neu("leeren");
        let (r, _s) = ringe();
        let renderer =
            Renderer::starte_mit_broker(r, w.broker.clone(), w.laufzeit.handle().clone()).unwrap();
        let tor = w.sperre_vorladen();
        assert!(renderer.sende(RendererBefehl::Plan {
            plan: w.plan(10, -6.0),
            epoche: 1,
            ab: 0,
            sprung: true,
        }));
        w.warte_bis_der_renderer_wartet();
        assert!(renderer.sende(RendererBefehl::Leeren));
        w.warte_bis(
            "die Anforderung ist abgemeldet",
            Duration::from_secs(1),
            || w.broker.bilanz().anfragen_abgebrochen >= 1,
        );
        tor.oeffnen();
        drop(renderer);
    }

    /// Ein reiner Parameterstand derselben Quellen lässt den wartenden Decode in Ruhe —
    /// sonst finge ein Reglerzug ihn alle 16 ms neu an, und er käme nie ans Ende. 50
    /// Pläne, null abgemeldete Anforderungen.
    #[test]
    fn ein_parameterzug_bricht_den_wartenden_decode_nicht_ab() {
        let w = Werkstatt::neu("parameter");
        let (r, _s) = ringe();
        let renderer =
            Renderer::starte_mit_broker(r, w.broker.clone(), w.laufzeit.handle().clone()).unwrap();
        let tor = w.sperre_vorladen();
        assert!(renderer.sende(RendererBefehl::Plan {
            plan: w.plan(300, -6.0),
            epoche: 1,
            ab: 0,
            sprung: true,
        }));
        w.warte_bis_der_renderer_wartet();
        for k in 0..50_u32 {
            assert!(renderer.sende(RendererBefehl::Plan {
                plan: w.plan(300, -7.0 - k as f32 * 0.1),
                epoche: 2 + k,
                ab: 8_192,
                sprung: false,
            }));
            std::thread::sleep(Duration::from_millis(6));
        }
        std::thread::sleep(Duration::from_millis(100));
        let abgemeldet = w.broker.bilanz().anfragen_abgebrochen;
        tor.oeffnen();
        drop(renderer);
        assert_eq!(
            abgemeldet, 0,
            "ein Parameterzug hat den wartenden Decode abgebrochen"
        );
    }

    // -----------------------------------------------------------------------
    // Das Postfach
    // -----------------------------------------------------------------------

    /// Jeder Befehl, der in einer Folge vorkommen darf.
    #[derive(Clone, Copy, Debug)]
    enum Kommando {
        PlanA,
        PlanB,
        Springen,
        Schleife1,
        Schleife2,
        SchleifeAus,
        Leeren,
    }

    const ALLE_KOMMANDOS: [Kommando; 7] = [
        Kommando::PlanA,
        Kommando::PlanB,
        Kommando::Springen,
        Kommando::Schleife1,
        Kommando::Schleife2,
        Kommando::SchleifeAus,
        Kommando::Leeren,
    ];

    fn befehl(k: Kommando, nr: u32, plaene: &[Arc<Plan>; 2]) -> RendererBefehl {
        let nr64 = u64::from(nr);
        match k {
            Kommando::PlanA => RendererBefehl::Plan {
                plan: Arc::clone(&plaene[0]),
                epoche: nr,
                ab: 1_000 * nr64,
                sprung: false,
            },
            Kommando::PlanB => RendererBefehl::Plan {
                plan: Arc::clone(&plaene[1]),
                epoche: nr,
                ab: 1_000 * nr64,
                sprung: true,
            },
            Kommando::Springen => RendererBefehl::Springen {
                ab: 500 * nr64,
                epoche: nr,
            },
            Kommando::Schleife1 => RendererBefehl::Schleife { von: 100, bis: 700 },
            Kommando::Schleife2 => RendererBefehl::Schleife { von: 0, bis: 4_000 },
            Kommando::SchleifeAus => RendererBefehl::SchleifeAus,
            Kommando::Leeren => RendererBefehl::Leeren,
        }
    }

    fn startzustand(plan: Arc<Plan>, schleife: Option<(u64, u64)>) -> Fortschritt {
        Fortschritt {
            plan: Some(plan),
            epoche: 0,
            naechster_ab: 2_500,
            schleife,
            ketten: leere_ketten(),
            vorlauf_noetig: false,
            vorlauf_puffer: vec![0.0; BLOCK_FRAMES * 2],
            melde_erster: None,
            kopf: 0,
            verlauf: Verlauf::neu(),
        }
    }

    /// Das, worauf es ankommt. Ohne Plan rechnet der Renderer nichts; dann sind
    /// Epoche und Stelle tot (der nächste Plan oder Sprung setzt beide), und nur
    /// die Schleife zählt.
    type Kern = (
        Option<*const Plan>,
        u32,
        u64,
        Option<(u64, u64)>,
        bool,
        Option<bool>,
    );

    fn kern(f: &Fortschritt) -> Kern {
        match &f.plan {
            None => (None, 0, 0, f.schleife, false, None),
            Some(p) => (
                Some(Arc::as_ptr(p)),
                f.epoche,
                f.naechster_ab,
                f.schleife,
                f.vorlauf_noetig,
                f.melde_erster,
            ),
        }
    }

    /// Mehrere Schleifenänderungen hinter dem letzten Ersatz — die eine
    /// bekannte Abweichung: Das Postfach führt nur die letzte aus.
    fn schleifenkaskade(folge: &[Kommando]) -> bool {
        let letzte_barriere = folge.iter().rposition(|k| {
            matches!(
                k,
                Kommando::PlanA | Kommando::PlanB | Kommando::Springen | Kommando::Leeren
            )
        });
        let ab = letzte_barriere.map_or(0, |i| i + 1);
        folge[ab..]
            .iter()
            .filter(|k| {
                matches!(
                    k,
                    Kommando::Schleife1 | Kommando::Schleife2 | Kommando::SchleifeAus
                )
            })
            .count()
            >= 2
    }

    /// Die Folge Befehl für Befehl, mit einer Ausnahme: Hinter einem Ersatz bleibt der
    /// Zeiger an dessen Stelle, denn ein Satz über die Naht liesse zwischen Stelle und
    /// Naht ein Loch.
    fn einzeln_angewendet(
        folge: &[Kommando],
        plaene: &[Arc<Plan>; 2],
        schleife: Option<(u64, u64)>,
    ) -> Fortschritt {
        let mut f = startzustand(Arc::clone(&plaene[0]), schleife);
        let mut nach_ersatz = false;
        for (nr, k) in folge.iter().enumerate() {
            match k {
                Kommando::PlanA | Kommando::PlanB | Kommando::Springen => nach_ersatz = true,
                Kommando::Leeren => nach_ersatz = false,
                _ => {}
            }
            if matches!(k, Kommando::SchleifeAus) && nach_ersatz {
                f.schleife = None;
            } else {
                f.nimm(befehl(*k, nr as u32 + 1, plaene));
            }
        }
        f
    }

    /// Das Postfach wirkt hörbar gleich wie die Befehle einzeln der Reihe nach. Jede
    /// Folge von bis zu vier Befehlen (7 + 49 + 343 + 2 401), einmal einzeln durch
    /// `Fortschritt::nimm` und einmal durch Postfach und `uebernehme`: dasselbe
    /// Ergebnis — Plan, Epoche, Stelle, Schleife, Vorlauf, erster Block. Ausgenommen
    /// ist allein die Kaskade mehrerer Schleifenänderungen ohne Ersatz dazwischen
    /// (siehe `Wartend`); sie hat ihre eigene Prüfung unten.
    #[test]
    fn postfach_ist_der_einzelnen_uebernahme_gleichwertig() {
        let plaene = [plan(), plan()];
        let mut folgen: Vec<Vec<Kommando>> = Vec::new();
        let mut vorige: Vec<Vec<Kommando>> = vec![Vec::new()];
        for _ in 0..4 {
            let mut naechste = Vec::new();
            for f in &vorige {
                for k in ALLE_KOMMANDOS {
                    let mut g = f.clone();
                    g.push(k);
                    naechste.push(g);
                }
            }
            folgen.extend(naechste.iter().cloned());
            vorige = naechste;
        }
        assert_eq!(folgen.len(), 7 + 49 + 343 + 2_401);

        let mut verglichen = 0;
        for folge in &folgen {
            if schleifenkaskade(folge) {
                continue;
            }
            for schleife in [None, Some((100, 700))] {
                let einzeln = einzeln_angewendet(folge, &plaene, schleife);

                let post = Postfach::neu(Arc::new(SchnittStand::default()));
                for (nr, k) in folge.iter().enumerate() {
                    post.einreihen(befehl(*k, nr as u32 + 1, &plaene));
                }
                let mut gesammelt = startzustand(Arc::clone(&plaene[0]), schleife);
                let mut arbeit = Renderarbeit::neu(None);
                if let Some((wartend, version)) = post.entnehmen() {
                    assert!(uebernehme(wartend, version, &mut gesammelt, &mut arbeit));
                }
                assert_eq!(
                    kern(&einzeln),
                    kern(&gesammelt),
                    "Folge {folge:?} ab Schleife {schleife:?}"
                );
                verglichen += 1;
            }
        }
        assert!(verglichen > 3_000, "nur {verglichen} Vergleiche");
    }

    /// Die Kontrolle zum Vergleich oben: Ein Postfach, das einen Sprung
    /// verschluckt, wird gesehen.
    #[test]
    fn der_vergleich_sieht_eine_verlorene_absicht() {
        let plaene = [plan(), plan()];
        let einzeln = einzeln_angewendet(&[Kommando::PlanA, Kommando::Springen], &plaene, None);
        let post = Postfach::neu(Arc::new(SchnittStand::default()));
        post.einreihen(befehl(Kommando::PlanA, 1, &plaene));
        // der Sprung fehlt
        let mut gesammelt = startzustand(Arc::clone(&plaene[0]), None);
        let mut arbeit = Renderarbeit::neu(None);
        let (wartend, version) = post.entnehmen().unwrap();
        assert!(uebernehme(wartend, version, &mut gesammelt, &mut arbeit));
        assert_ne!(kern(&einzeln), kern(&gesammelt));
    }

    /// Die Kaskade zweier Schleifenänderungen ohne Ersatz dazwischen: Das
    /// Postfach führt die letzte aus. Die Schleife ist die der letzten; der
    /// Renderer steht danach an einer Stelle, die zu ihr passt (vor der
    /// Naht oder an `von`) — nie an der Zwischenstellung einer Schleife, die
    /// nie jemand gesehen hat.
    #[test]
    fn eine_schleifenkaskade_fuehrt_die_letzte_aus() {
        let plaene = [plan(), plan()];
        let post = Postfach::neu(Arc::new(SchnittStand::default()));
        post.einreihen(RendererBefehl::Schleife { von: 300, bis: 500 });
        post.einreihen(RendererBefehl::Schleife { von: 0, bis: 200 });
        let mut f = startzustand(Arc::clone(&plaene[0]), None);
        let mut arbeit = Renderarbeit::neu(None);
        let (w, v) = post.entnehmen().unwrap();
        assert!(uebernehme(w, v, &mut f, &mut arbeit));
        assert_eq!(f.schleife, Some((0, 200)));
        assert_eq!(
            f.naechster_ab, 0,
            "hinter der Naht: zurück an den Anfang der JETZT gültigen Schleife"
        );
    }

    /// Schleife aus hinter einem Plan lässt kein Loch.
    #[test]
    fn schleife_aus_hinter_einem_plan_laesst_den_zeiger_an_der_stelle_des_plans() {
        let plaene = [plan(), plan()];
        let post = Postfach::neu(Arc::new(SchnittStand::default()));
        post.einreihen(RendererBefehl::Plan {
            plan: Arc::clone(&plaene[0]),
            epoche: 7,
            ab: 2_000,
            sprung: false,
        });
        post.einreihen(RendererBefehl::SchleifeAus);
        let mut f = startzustand(Arc::clone(&plaene[0]), Some((0, 40_000)));
        let mut arbeit = Renderarbeit::neu(None);
        let (w, v) = post.entnehmen().unwrap();
        assert!(uebernehme(w, v, &mut f, &mut arbeit));
        assert_eq!(f.schleife, None, "die Schleife ist aus");
        assert_eq!(f.naechster_ab, 2_000, "kein Satz über die Naht (40 000)");
        assert_eq!(f.epoche, 7);
    }

    /// Das Postfach hält höchstens vier Absichten, wie viele auch kommen — und gibt
    /// jeden verdrängten Plan frei.
    #[test]
    fn das_postfach_waechst_nicht() {
        let stand = Arc::new(SchnittStand::default());
        let post = Postfach::neu(Arc::clone(&stand));
        let p0 = plan();
        let schwach: Vec<_> = (0..600_u32)
            .map(|k| {
                let p = plan();
                let w = Arc::downgrade(&p);
                post.einreihen(RendererBefehl::Plan {
                    plan: p,
                    epoche: k + 1,
                    ab: 8_192,
                    sprung: false,
                });
                if k.is_multiple_of(7) {
                    post.einreihen(RendererBefehl::Schleife { von: 0, bis: 4_000 });
                }
                w
            })
            .collect();
        let lebend = schwach.iter().filter(|w| w.strong_count() > 0).count();
        assert_eq!(lebend, 1, "von 600 Plänen wartet genau der jüngste");
        assert!(stand.plan_queue_spitze.load(Ordering::Relaxed) <= 4);
        assert_eq!(
            stand.plan_queue_laenge.load(Ordering::Relaxed),
            2,
            "Plan und Schleife"
        );
        assert!(
            stand.plaene_ueberholt.load(Ordering::Relaxed) >= 599,
            "jede verdrängte Absicht ist gezählt: {}",
            stand.plaene_ueberholt.load(Ordering::Relaxed)
        );
        assert_eq!(
            stand.plan_queue_bytes.load(Ordering::Relaxed),
            p0.geschaetzte_bytes(),
            "die Bytes sind die EINES Plans"
        );
        assert!(post.sperre().anzahl() <= 4);
    }

    /// Wer entnimmt, leert den Briefkasten und sagt es im Status; die Spitzen
    /// bleiben, bis `zuruecksetzen` sie holt.
    #[test]
    fn entnehmen_leert_das_postfach_und_laesst_die_spitze_stehen() {
        let stand = Arc::new(SchnittStand::default());
        let post = Postfach::neu(Arc::clone(&stand));
        assert!(post.entnehmen().is_none(), "leer: nichts zu holen");
        post.einreihen(RendererBefehl::Plan {
            plan: plan(),
            epoche: 3,
            ab: 8_192,
            sprung: false,
        });
        assert_eq!(stand.epoche_angefordert.load(Ordering::Relaxed), 3);
        assert_eq!(stand.plan_gueltig_ab.load(Ordering::Relaxed), 8_192);
        let v0 = post.version();
        let (w, v) = post.entnehmen().unwrap();
        assert!(w.ersatz.is_some());
        assert_eq!(v, v0, "die Version, die der Renderer als übernommen kennt");
        assert!(!post.hat_neues(v));
        assert_eq!(stand.plan_queue_laenge.load(Ordering::Relaxed), 0);
        assert_eq!(stand.plan_queue_bytes.load(Ordering::Relaxed), 0);
        assert_eq!(stand.plan_queue_spitze.load(Ordering::Relaxed), 1);
        post.einreihen(RendererBefehl::Leeren);
        assert!(post.hat_neues(v), "etwas Neues liegt da");
        assert!(post.dringend());
        stand.zuruecksetzen();
        assert_eq!(stand.plan_queue_spitze.load(Ordering::Relaxed), 0);
    }

    /// Latenz: Eine Änderung ist erst gebucht, wenn der Callback ihre Epoche
    /// spielt — nicht, wenn er sie kennt. Und nur im Spiel: Im Stand klingt
    /// nichts.
    #[test]
    fn die_latenz_wird_gebucht_wenn_die_epoche_klingt() {
        let stand = Arc::new(SchnittStand::default());
        stand.laeuft.store(true, Ordering::Relaxed);
        let post = Postfach::neu(Arc::clone(&stand));
        post.einreihen(RendererBefehl::Plan {
            plan: plan(),
            epoche: 5,
            ab: 8_192,
            sprung: false,
        });
        std::thread::sleep(Duration::from_millis(30));
        stand.epoche_gespielt.store(4, Ordering::Relaxed);
        post.quittiere();
        assert_eq!(
            stand.aenderungen.load(Ordering::Relaxed),
            0,
            "Epoche 4 ist nicht 5"
        );
        stand.epoche_gespielt.store(5, Ordering::Relaxed);
        post.quittiere();
        assert_eq!(stand.aenderungen.load(Ordering::Relaxed), 1);
        let us = stand.latenz_letzt_us.load(Ordering::Relaxed);
        assert!(us >= 30_000, "mindestens die 30 ms Wartezeit: {us}");
        assert_eq!(stand.latenz_max_us.load(Ordering::Relaxed), us);

        // Eine übersprungene Epoche (der Renderer hat 6 verdrängt und 7 gerechnet): Wer 7
        // spielt, hat 7 gehört — nicht auch 6.
        post.einreihen(RendererBefehl::Plan {
            plan: plan(),
            epoche: 6,
            ab: 9_000,
            sprung: false,
        });
        post.einreihen(RendererBefehl::Plan {
            plan: plan(),
            epoche: 7,
            ab: 9_800,
            sprung: false,
        });
        stand.epoche_gespielt.store(7, Ordering::Relaxed);
        post.quittiere();
        assert_eq!(
            stand.aenderungen.load(Ordering::Relaxed),
            2,
            "angewendet sind 5 und 7 - die Epoche 6 klang nie einzeln"
        );
        assert_eq!(
            stand.aenderungen_zusammengefasst.load(Ordering::Relaxed),
            1,
            "6 ist zusammengefasst"
        );
        assert_eq!(stand.aenderungen_angenommen.load(Ordering::Relaxed), 3);
        assert_eq!(stand.aenderungen_verloren.load(Ordering::Relaxed), 0);
        let eimer: u64 = stand
            .latenz_eimer
            .iter()
            .map(|e| e.load(Ordering::Relaxed))
            .sum();
        assert_eq!(
            eimer, 2,
            "die Verteilung enthält nur tatsächlich angewendete Änderungen"
        );

        // Im Stand wird keine Anforderung gebucht.
        stand.laeuft.store(false, Ordering::Relaxed);
        post.einreihen(RendererBefehl::Plan {
            plan: plan(),
            epoche: 8,
            ab: 10_000,
            sprung: false,
        });
        stand.epoche_gespielt.store(8, Ordering::Relaxed);
        post.quittiere();
        assert_eq!(
            stand.aenderungen.load(Ordering::Relaxed),
            2,
            "im Stand gibt es keine Latenz"
        );
        assert_eq!(
            stand.aenderungen_angenommen.load(Ordering::Relaxed),
            3,
            "und im Stand wird nichts angenommen"
        );
        // Epochen zählen im Kreis: 0 ist jünger als u32::MAX.
        assert!(epoche_erreicht(0, u32::MAX));
        assert!(!epoche_erreicht(u32::MAX, 0));
    }

    /// Mehr als 64 offene Anforderungen. Die herausgefallenen sind gezählt
    /// (`verloren`), und die Bilanz geht auf: angenommen = angewendet + zusammengefasst +
    /// verloren (+ offen).
    #[test]
    fn ein_ueberlauf_der_buchfuehrung_wird_als_verloren_gezaehlt() {
        let stand = Arc::new(SchnittStand::default());
        stand.laeuft.store(true, Ordering::Relaxed);
        let post = Postfach::neu(Arc::clone(&stand));
        for epoche in 1..=70_u32 {
            post.einreihen(RendererBefehl::Plan {
                plan: plan(),
                epoche,
                ab: 1_000 + u64::from(epoche),
                sprung: false,
            });
        }
        assert_eq!(stand.aenderungen_angenommen.load(Ordering::Relaxed), 70);
        assert_eq!(
            stand.aenderungen_verloren.load(Ordering::Relaxed),
            (70 - ANFORDERUNGEN_MAX) as u64,
            "die ältesten fielen aus der Buchführung - und der Zähler nennt sie"
        );

        // Nur die letzte klingt: Sie ist angewendet, die offenen davor sind
        // zusammengefasst, die herausgefallenen bleiben verloren.
        stand.epoche_gespielt.store(70, Ordering::Relaxed);
        post.quittiere();
        let angewendet = stand.aenderungen.load(Ordering::Relaxed);
        let zusammengefasst = stand.aenderungen_zusammengefasst.load(Ordering::Relaxed);
        let verloren = stand.aenderungen_verloren.load(Ordering::Relaxed);
        assert_eq!(angewendet, 1, "nur die jüngste klang einzeln");
        assert_eq!(zusammengefasst, (ANFORDERUNGEN_MAX - 1) as u64);
        assert_eq!(
            angewendet + zusammengefasst + verloren,
            stand.aenderungen_angenommen.load(Ordering::Relaxed),
            "die Bilanz geht auf: nichts ist verschwunden"
        );
    }

    #[test]
    fn ein_stop_mit_offenen_aenderungen_zaehlt_sie_als_verloren() {
        let stand = Arc::new(SchnittStand::default());
        stand.laeuft.store(true, Ordering::Relaxed);
        let post = Postfach::neu(Arc::clone(&stand));
        for epoche in 1..=3_u32 {
            post.einreihen(RendererBefehl::Plan {
                plan: plan(),
                epoche,
                ab: 1_000,
                sprung: false,
            });
        }
        stand.laeuft.store(false, Ordering::Relaxed);
        post.quittiere();
        assert_eq!(stand.aenderungen_angenommen.load(Ordering::Relaxed), 3);
        assert_eq!(stand.aenderungen_verloren.load(Ordering::Relaxed), 3);
        assert_eq!(stand.aenderungen.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn die_latenzverteilung_zaehlt_nur_angewendete_aenderungen_je_klasse() {
        assert_eq!(crate::audio::schnitt::latenz_klasse(0), 0);
        assert_eq!(
            crate::audio::schnitt::latenz_klasse(25_000),
            0,
            "obere Grenze einschliesslich"
        );
        assert_eq!(crate::audio::schnitt::latenz_klasse(25_001), 1);
        assert_eq!(crate::audio::schnitt::latenz_klasse(100_000), 2);
        assert_eq!(
            crate::audio::schnitt::latenz_klasse(171_000),
            4,
            "vier Blöcke (rund 171 ms) liegen in der Klasse bis 200 ms, nicht in einer bis 320"
        );
        assert_eq!(crate::audio::schnitt::latenz_klasse(250_000), 5);
        assert_eq!(crate::audio::schnitt::latenz_klasse(800_000), 7);
        assert_eq!(
            crate::audio::schnitt::latenz_klasse(800_001),
            crate::audio::schnitt::LATENZ_EIMER - 1,
            "darüber: die offene Klasse"
        );

        let stand = Arc::new(SchnittStand::default());
        stand.laeuft.store(true, Ordering::Relaxed);
        let post = Postfach::neu(Arc::clone(&stand));
        post.einreihen(RendererBefehl::Plan {
            plan: plan(),
            epoche: 1,
            ab: 1_000,
            sprung: false,
        });
        std::thread::sleep(Duration::from_millis(30));
        stand.epoche_gespielt.store(1, Ordering::Relaxed);
        post.quittiere();
        let us = stand.latenz_letzt_us.load(Ordering::Relaxed);
        let klasse = crate::audio::schnitt::latenz_klasse(us);
        assert!(
            klasse >= 1,
            "30 ms oder mehr liegen mindestens in der Klasse bis 50 ms: {us} us"
        );
        for (i, eimer) in stand.latenz_eimer.iter().enumerate() {
            assert_eq!(
                eimer.load(Ordering::Relaxed),
                u64::from(i == klasse),
                "Klasse {i}"
            );
        }
    }

    /// Zugesagt ist eine Sekunde.
    #[test]
    fn drop_quittiert_auch_bei_einem_haengenden_thread_binnen_einer_sekunde() {
        let stand = Arc::new(SchnittStand::default());
        let post = Postfach::neu(stand);
        // Ein Thread, der Beenden nie beachtet: Er schläft drei Sekunden und meldet
        // sein Ende erst dann.
        let fuer_thread = Arc::clone(&post);
        let thread = std::thread::spawn(move || {
            let _wache = EndeWache(fuer_thread);
            std::thread::sleep(Duration::from_secs(3));
        });
        let renderer = Renderer {
            post,
            thread: Some(thread),
        };
        let beginn = std::time::Instant::now();
        drop(renderer);
        let dauer = beginn.elapsed();
        assert!(
            dauer < Duration::from_millis(1_000),
            "drop quittierte erst nach {dauer:?}: zugesagt ist eine Sekunde"
        );
    }

    /// Die Planhülle bleibt, wenn dieselben Quellen dahinterstehen: Ein Pegel, ein
    /// Verschieben, ein Teilen holen keinen Block neu.
    #[test]
    fn vorhalte_bleiben_nur_bei_denselben_quellen() {
        let w = Werkstatt::neu("vorhalte");
        let a = w.plan(4, -6.0);
        let b = w.plan(4, -12.0);
        assert!(
            quellen_gleich(&a, &b),
            "derselbe Quellschlüssel, Clip für Clip"
        );
        assert!(
            !quellen_gleich(&a, &w.plan(5, -6.0)),
            "eine Quelle mehr ist ein anderer Aufbau"
        );
        // Eine zweite Datei, anderer Pfad → anderer Schlüssel.
        let ordner = crate::testordner::Testordner::neu("vorhalte-b");
        let pfad = ordner.join("andere.wav");
        let mut pcm = Vec::new();
        for _ in 0..48_000 {
            pcm.extend_from_slice(&[0.1_f32, 0.1]);
        }
        let mut schreiber = crate::aufnahme::WavSchreiber::neu(&pfad, 48_000, 2).unwrap();
        schreiber.schreibe(&pcm).unwrap();
        schreiber.sichere().unwrap();
        let q = w.laufzeit.block_on(PcmQuelle::dateifassung(pfad)).unwrap();
        let mut anderer = w.plan(4, -6.0);
        for quelle in &mut Arc::get_mut(&mut anderer).unwrap().quellen {
            quelle.basis = Quellbasis::Blockweise(q.clone());
        }
        assert!(
            !quellen_gleich(&a, &anderer),
            "andere Datei, andere Vorhalte"
        );

        // Und die Übernahme tut, was die Prüfung sagt.
        let mut arbeit = Renderarbeit::neu(None);
        arbeit.planwechsel(4);
        arbeit.zuletzt_aktiv[2] = 77;
        arbeit.plan_uebernehmen(Some(&*a), &b);
        assert_eq!(
            arbeit.zuletzt_aktiv[2], 77,
            "gleiche Quellen: der Vorhalt bleibt"
        );
        arbeit.plan_uebernehmen(Some(&*a), &anderer);
        assert_eq!(arbeit.zuletzt_aktiv[2], 0, "andere Quellen: neu angefangen");
    }

    /// Das Fenster, das über „noch nötig“ entscheidet: `MAX_VORAUS` Blöcke ab
    /// der Stelle der neuen Absicht, mit dem Rücksprung der Schleife.
    #[test]
    fn das_vorlauffenster_kennt_seine_bloecke_und_den_ruecksprung() {
        let w = Werkstatt::neu("fenster");
        // Ein einziger Clip über einen ganzen Takt: 96 000 Frames.
        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: vec![Clip {
                pfad: w.pfad.clone(),
                start_takt: 0.0,
                laenge_takte: 1.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
            spuren: vec![Spur::default()],
            master_db: 0.0,
        };
        let liste = baue(&auftrag).unwrap();
        let quellen = vec![Quelle::binde_basis(
            &liste.clips[0],
            Quellbasis::Blockweise(w.pcm_quelle.clone()),
            48_000,
        )];
        let plan = Plan::neu(liste, quellen);
        let schluessel = w.pcm_quelle.schluessel().clone();
        let block = u64::from(crate::ressourcen::pcm_stream::PCM_BLOCK_FRAMES);

        // Vom Anfang: Block 0 (und der Nachbar), nicht der vierte.
        assert!(fenster_braucht_block(&plan, 0, None, &schluessel, 0));
        assert!(fenster_braucht_block(&plan, 0, None, &schluessel, block));
        assert!(!fenster_braucht_block(
            &plan,
            0,
            None,
            &schluessel,
            3 * block
        ));
        // Eine Stelle weiter hinten.
        assert!(!fenster_braucht_block(
            &plan,
            2 * block,
            None,
            &schluessel,
            0
        ));
        assert!(fenster_braucht_block(
            &plan,
            2 * block,
            None,
            &schluessel,
            2 * block
        ));
        // ... es sei denn, eine Schleife führt vor dem Fenster zurück an den Anfang.
        assert!(
            fenster_braucht_block(
                &plan,
                2 * block,
                Some((0, 2 * block + 1_000)),
                &schluessel,
                0
            ),
            "der Rücksprung der Schleife liegt im Fenster"
        );
        // Eine andere Quelle kommt nie vor.
        let fremd = Quellschluessel {
            algorithmus: "fremd".into(),
            fingerprint: "x".into(),
            decoder_revision: 1,
        };
        assert!(!fenster_braucht_block(&plan, 0, None, &fremd, 0));
    }

    // -----------------------------------------------------------------------
    // Die Wechselstelle
    // -----------------------------------------------------------------------

    #[test]
    fn die_wechselstelle_ist_vier_bloecke_voraus_wenn_der_vorrat_reicht() {
        let vier = VORLAUF_BLOECKE * BLOCK_FRAMES as u64;
        assert_eq!(wechselstelle(10_000, 10_000 + 32_768, None), 10_000 + vier);
        assert_eq!(
            wechselstelle(10_000, 10_000 + vier, None),
            10_000 + vier,
            "genau bis dorthin gerechnet: noch dieselbe Regel"
        );
    }

    /// Ist der Vorrat kürzer, setzt die neue Kette beim Zeiger an.
    #[test]
    fn die_wechselstelle_schliesst_an_den_zeiger_an_wenn_der_vorrat_kurz_ist() {
        assert_eq!(wechselstelle(10_000, 13_000, None), 13_000);
        assert_eq!(
            wechselstelle(10_000, 10_000, None),
            10_000,
            "nichts voraus gerechnet: sofort"
        );
        assert_eq!(
            wechselstelle(10_000, 4_000, None),
            10_000,
            "ein Zeiger hinter dem Kopf: Der Kopf wartet auf ihn, die Kette setzt dort an"
        );
        // Kein Überlauf am Ende des Zahlenraums.
        assert_eq!(wechselstelle(u64::MAX - 5, u64::MAX, None), u64::MAX);
    }

    /// In einer Schleife zählt der Abstand im Kreis, und nichts liegt hinter der
    /// Naht.
    #[test]
    fn die_wechselstelle_rechnet_in_einer_schleife_im_kreis() {
        let runde = Some((0, 100_000));
        let vier = VORLAUF_BLOECKE * BLOCK_FRAMES as u64;
        // Mitten in der Runde, viel Vorrat.
        assert_eq!(wechselstelle(50_000, 82_768, runde), 50_000 + vier);
        // Wenig Vorrat: der Zeiger.
        assert_eq!(wechselstelle(50_000, 53_000, runde), 53_000);
        // Nahe der Naht: nie dahinter ...
        assert_eq!(wechselstelle(98_000, 99_000, runde), 99_000);
        // ... und ein Zeiger, der schon in der nächsten Runde steht (18 000, vom
        // Kopf aus 20 000 voraus im Kreis), reicht über die Naht: die Naht gilt.
        assert_eq!(wechselstelle(98_000, 18_000, runde), 100_000);
        // Der Kopf hinter einer frisch gesetzten Naht: Es gilt die Naht.
        assert_eq!(wechselstelle(110_000, 5_000, runde), 100_000);
        // Ein linearer Zeiger hinter der Naht gilt als weit voraus.
        assert_eq!(wechselstelle(50_000, 120_000, runde), 50_000 + vier);
    }

    // -----------------------------------------------------------------------
    // Spieler und Renderer im Gleichschritt — ohne Thread, in Schritten zu 48 Frames
    // (eine Millisekunde des Renderer-Takts), Callback für Callback zu 480. Hier zeigt
    // sich, was ein einzelner Test am Spieler oder am Renderer nicht sieht: ob eine
    // Folge von Änderungen ohne alte Epoche, ohne Lücke und ohne doppelte Frames
    // klingt.

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Stelle {
        /// [`wechselstelle`].
        Neu,
        Alt,
    }

    /// Eine Quelle, die sich nie wiederholt: Jeder Frame ein eigener Wert, ein
    /// doppelter oder fehlender fiele auf. `sekunden` Länge, 48 kHz, Stereo.
    fn quelle_puffer(sekunden: usize) -> Arc<TrackPuffer> {
        let frames = 48_000 * sekunden;
        let mut daten = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let v = 0.1 + (n % 997) as f32 * 0.0008;
            daten.extend_from_slice(&[v, -v]);
        }
        Arc::new(TrackPuffer::fuer_test(
            daten.into_boxed_slice(),
            2,
            48_000,
            frames,
        ))
    }

    /// Eine Fläche aus Clips `(Start in Takten, Länge in Takten, Quellstart in
    /// Sekunden)`, alle aus `puffer`, auf einer Spur mit `db`.
    fn flaeche(puffer: &Arc<TrackPuffer>, clips: &[(f64, f64, f64)], db: f32) -> Arc<Plan> {
        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: clips
                .iter()
                .map(|&(start, laenge, quelle)| Clip {
                    pfad: PathBuf::from("C:/x/a.wav"),
                    start_takt: start,
                    laenge_takte: laenge,
                    quelle_start_s: quelle,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                })
                .collect(),
            spuren: vec![Spur {
                db,
                ..Spur::default()
            }],
            master_db: 0.0,
        };
        let liste = baue(&auftrag).unwrap();
        let quellen = liste
            .clips
            .iter()
            .map(|c| Quelle::binde(c, Arc::clone(puffer), 48_000))
            .collect();
        Arc::new(Plan::neu(liste, quellen))
    }

    /// Die ganze Fläche eines Plans, Block für Block gerechnet — wie der
    /// Renderer, nur ohne Ring.
    fn ganze_flaeche(p: &Plan) -> Vec<f32> {
        let mut puffer = vec![0.0; p.liste.frames * 2];
        let mut ketten = leere_ketten();
        let mut ab = 0;
        while ab < p.liste.frames {
            let len = (p.liste.frames - ab).min(BLOCK_FRAMES);
            rendere_fenster(
                &p.liste,
                &p.quellen,
                ab,
                &mut puffer[ab * 2..(ab + len) * 2],
                &mut ketten,
            );
            ab += len;
        }
        puffer
    }

    /// Der Isolator bleibt bei einem reinen Pegelzug aus (sonst verschöbe er die Phase).
    #[test]
    fn die_live_tafel_stellt_den_spurpegel_ohne_neuen_plan() {
        let puffer = quelle_puffer(1);
        let basis = flaeche(&puffer, &[(0.0, 0.25, 0.0)], 0.0);
        let ziel = flaeche(&puffer, &[(0.0, 0.25, 0.0)], -6.0);
        let tafel = crate::schnitt_live::LiveTafel::neu(
            vec![crate::schnitt_live::SpurBasis::altweg(0, &Spur::default())],
            None,
        );
        let plan = Plan::mit_tafel(basis.liste.clone(), basis.quellen.clone(), tafel);
        let len = BLOCK_FRAMES.min(plan.liste.frames);
        let rechne = |plan: &Plan| {
            let mut ketten = leere_ketten();
            ketten.setze(&plan.liste.ketten, 48_000);
            ketten.live(&plan.live, 0, None);
            let mut out = vec![0.0f32; len * 2];
            rendere_fenster(&plan.liste, &plan.quellen, 0, &mut out, &mut ketten);
            out
        };
        let erwartet = ganze_flaeche(&ziel);
        let vorher = ganze_flaeche(&basis);
        assert_eq!(rechne(&plan), vorher[..len * 2].to_vec());
        assert!(
            plan.live
                .schreibe(
                    0,
                    &crate::schnitt_live::LiveWerte {
                        gain: Some(crate::schnitt::db_zu_linear_bounce(-6.0)),
                        ..Default::default()
                    },
                )
                .unwrap()
        );
        let live = rechne(&plan);
        let abweichung = live
            .iter()
            .zip(&erwartet[..len * 2])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            abweichung < 1e-6,
            "Live −6 dB weicht um {abweichung} vom gebauten Plan ab"
        );
        let unterschied = live
            .iter()
            .zip(&vorher[..len * 2])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(unterschied > 1e-3, "der Live-Wert hat nichts bewirkt");
    }

    struct Feld {
        seite: RendererSeite,
        spieler: crate::audio::schnitt::Schnittspieler,
        f: Fortschritt,
        arbeit: Renderarbeit,
        post: Arc<Postfach>,
        stelle: Stelle,
        schleife: Option<(u64, u64)>,
        epoche: u32,
        /// `(Zeitpunkt in Ausgabe-Frames, Wechselstelle, Index)`. Der Zeitpunkt gehört
        /// dazu, weil ein Sprung dieselben Stellen ein zweites Mal durchläuft.
        gilt: Vec<(usize, u64, usize)>,
        plaene: Vec<Arc<Plan>>,
        /// `(Position vor dem Frame, danach, links, rechts)`.
        ausgabe: Vec<(u64, u64, f32, f32)>,
        /// Ausgabebereiche, die die Hülle verfälscht (Anlauf, Sprung).
        ausnahmen: Vec<(usize, usize)>,
        /// Was dort klingt, liegt zwischen zwei Plänen und ist mit keinem von beiden zu vergleichen. Abgelesen am
        /// Spieler selbst, nicht geschätzt.
        blenden: Vec<(usize, usize)>,
    }

    impl Feld {
        fn neu(plaene: Vec<Arc<Plan>>, stelle: Stelle) -> Self {
            let (seite, spielerseite) = ringe();
            let mut spieler =
                crate::audio::schnitt::Schnittspieler::mit_seite(48_000.0, spielerseite);
            spieler.setze_frames(plaene[0].liste.frames as u64);
            let post = Postfach::neu(Arc::clone(&seite.stand));
            let mut arbeit = Renderarbeit::neu(None);
            arbeit.postfach = Some(Arc::clone(&post));
            Self {
                seite,
                spieler,
                f: Fortschritt {
                    plan: None,
                    epoche: 0,
                    naechster_ab: 0,
                    schleife: None,
                    ketten: leere_ketten(),
                    vorlauf_noetig: false,
                    vorlauf_puffer: vec![0.0; BLOCK_FRAMES * 2],
                    melde_erster: None,
                    kopf: 0,
                    verlauf: Verlauf::neu(),
                },
                arbeit,
                post,
                stelle,
                schleife: None,
                epoche: 0,
                gilt: Vec::new(),
                plaene,
                ausgabe: Vec::new(),
                ausnahmen: vec![(0, 3_000)],
                blenden: Vec::new(),
            }
        }

        /// Die Schleife, wie `schnitt_schleife` sie setzt: erst der Spieler,
        /// dann der Renderer.
        fn schleife_setzen(&mut self, von: u64, bis: u64) {
            self.schleife = Some((von, bis));
            self.spieler.setze_schleife(von, bis);
            self.post.einreihen(RendererBefehl::Schleife { von, bis });
        }

        /// Der erste Plan: ein Sprung an den Anfang, dann Play.
        fn starte(&mut self, idx: usize) {
            self.springe(idx, 0);
            self.spieler.play(true);
        }

        /// Wie `plan_einsetzen` für eine laufende Änderung: Epoche zählen, die
        /// Wechselstelle wählen, erst der Spieler, dann der Renderer.
        fn aendere(&mut self, idx: usize) {
            self.epoche += 1;
            let kopf = self.seite.stand.pos.load(Ordering::Relaxed);
            let zeiger = self.seite.stand.plan_fertig_bis.load(Ordering::Relaxed);
            let ab = match self.stelle {
                Stelle::Neu => wechselstelle(kopf, zeiger, self.schleife),
                Stelle::Alt => {
                    let ab = kopf + VORLAUF_BLOECKE * BLOCK_FRAMES as u64;
                    match self.schleife {
                        Some((_, bis)) if ab > bis => bis,
                        _ => ab,
                    }
                }
            };
            self.spieler.epoche(self.epoche, ab);
            self.post.einreihen(RendererBefehl::Plan {
                plan: Arc::clone(&self.plaene[idx]),
                epoche: self.epoche,
                ab,
                sprung: false,
            });
            self.gilt.push((self.ausgabe.len(), ab, idx));
        }

        fn springe(&mut self, idx: usize, ziel: u64) {
            self.epoche += 1;
            self.spieler.springe(ziel, self.epoche);
            self.post.einreihen(RendererBefehl::Plan {
                plan: Arc::clone(&self.plaene[idx]),
                epoche: self.epoche,
                ab: ziel,
                sprung: true,
            });
            // Die Hülle fährt herunter (der Sprung geschieht erst, wenn sie bei null
            // steht: rund 2 200 Frames), dann wieder hoch (5 ms Zeitkonstante, nach
            // 1 500 Frames unter 0,2 %).
            let hier = self.ausgabe.len();
            self.gilt.push((hier, ziel, idx));
            self.ausnahmen.push((hier, hier + 5_000));
        }

        /// Ein Rundgang des Renderer-Threads: übernehmen, füllen.
        fn rechne(&mut self) {
            self.f.verlauf.unterwegs = BLOECKE - self.seite.leer.slots();
            if let Some((w, v)) = self.post.entnehmen() {
                assert!(uebernehme(w, v, &mut self.f, &mut self.arbeit));
            }
            fuelle_mit(&mut self.seite, &mut self.f, &mut self.arbeit);
        }

        /// `callbacks` Perioden zu 480 Frames. `mit_renderer`: ob der Renderer
        /// zwischen den Schritten zu 48 Frames rechnet.
        fn spiele(&mut self, callbacks: usize, mit_renderer: bool) {
            for _ in 0..callbacks {
                for _ in 0..10 {
                    if mit_renderer {
                        self.rechne();
                    }
                    for _ in 0..48 {
                        let vor = self.spieler.pos();
                        let stufen = self.spieler.stufen;
                        let (l, r) = self.spieler.naechstes();
                        let nach = self.spieler.pos();
                        if self.spieler.stufen[..2] != stufen[..2] {
                            let hier = self.ausgabe.len();
                            self.blenden.push((hier, hier + 2_300));
                        }
                        self.ausgabe.push((vor, nach, l, r));
                    }
                }
                self.spieler.melde();
            }
        }

        /// Was im Frame `i` an der Stelle `pos` klingen muss, wenn jede
        /// Änderung ab ihrer Wechselstelle gilt: der zuletzt verlangte Plan,
        /// dessen Stelle erreicht ist.
        fn erwartet_index(&self, i: usize, pos: u64) -> Option<usize> {
            self.gilt
                .iter()
                .filter(|&&(zeit, ab, _)| zeit <= i && ab <= pos)
                .max_by_key(|&&(zeit, _, _)| zeit)
                .map(|&(_, _, idx)| idx)
        }

        fn in_ausnahme(&self, i: usize) -> bool {
            self.ausnahmen
                .iter()
                .any(|&(von, bis)| (von..bis).contains(&i))
        }

        /// Ob der Frame `i` in einer Blende des Stands liegt.
        fn in_blende(&self, i: usize) -> bool {
            self.blenden
                .iter()
                .any(|&(von, bis)| (von..bis).contains(&i))
        }
    }

    /// Der erste neue Loopkopf darf den fuer Epochenwechsel freien Pool nutzen.
    /// 16 alte Bloecke stehen noch im Ring: zuletzt vor der Naht, danach die alte Runde.
    /// Die Callbackfolge muss ohne Renderer dazwischen ueber die Naht laufen.
    #[test]
    fn loopnaht_mit_16_alten_bloecken_hat_den_neuen_kopf_vor_dem_callback() {
        let puffer = quelle_puffer(10);
        let alt = flaeche(&puffer, &[(0.0, 4.0, 0.0)], 0.0);
        let neu = flaeche(&puffer, &[(0.0, 4.0, 0.0)], -6.0);
        let referenzen = [ganze_flaeche(&alt), ganze_flaeche(&neu)];
        let mut feld = Feld::neu(vec![alt, neu], Stelle::Neu);
        let bis = 192_000;
        feld.schleife_setzen(0, bis);
        feld.starte(0);
        feld.spiele(399, true);
        feld.rechne();
        assert_eq!(feld.spieler.pos(), bis - 480);
        assert_eq!(BLOECKE - feld.seite.leer.slots(), MAX_VORAUS);
        let alte_epoche = feld.epoche;
        feld.aendere(1);
        assert_eq!(feld.gilt.last().unwrap().1, bis);
        feld.rechne();
        assert_eq!(
            feld.seite.stand.epoche_vorbereitet.load(Ordering::Acquire),
            alte_epoche + 1,
            "der freie Reserveblock muss vor dem Loopcallback veroeffentlicht sein"
        );
        assert_eq!(BLOECKE - feld.seite.leer.slots(), MAX_VORAUS + 1);
        // Nur der erste Block nutzt die Reserve; regulaeres Nachfuellen bleibt gedeckelt.
        feld.rechne();
        assert_eq!(BLOECKE - feld.seite.leer.slots(), MAX_VORAUS + 1);
        let start = feld.ausgabe.len();
        feld.spiele(2, false);
        for (i, &(vor, nach, links, rechts)) in feld.ausgabe[start..].iter().enumerate() {
            let pos = if i < 480 {
                bis - 480 + i as u64
            } else {
                (i - 480) as u64
            };
            let referenz = &referenzen[usize::from(i >= 480)];
            assert_eq!(
                nach,
                pos + 1,
                "Frame {i}: kein Loch und kein doppelter Frame"
            );
            assert_eq!(vor, if i == 480 { bis } else { pos });
            assert_eq!(
                (links, rechts),
                (referenz[pos as usize * 2], referenz[pos as usize * 2 + 1])
            );
        }
        assert_eq!(feld.seite.stand.unterlauf.load(Ordering::Relaxed), 0);
        assert_eq!(feld.seite.stand.unterlauf_spaet.load(Ordering::Relaxed), 0);
        assert_eq!(
            feld.seite.stand.epoche_gespielt.load(Ordering::Relaxed),
            alte_epoche + 1
        );
        // Nach dem Auslesen nur normale Reserve nachlegen: keine neue Poolallokation.
        feld.rechne();
        assert_eq!(BLOECKE - feld.seite.leer.slots(), MAX_VORAUS);
    }

    /// Split, Verschieben, Undo, Undo und Seek — hintereinander, im Spiel.
    /// Jeder gespielte Frame ist der, den der Plan an seiner Stelle verlangt
    /// (bis auf 1e-3): keine alte Epoche hinter ihrer Gültigkeitsgrenze, kein
    /// doppelter und kein fehlender Frame — die Position rückt in jedem Frame
    /// um genau eins vor —, und weder Unterlauf noch „spät“ noch Anfangsstille.
    #[test]
    fn die_folge_aus_split_move_undo_und_seek_klingt_ohne_alte_epoche_und_luecke() {
        let puffer = quelle_puffer(4);
        let a = flaeche(&puffer, &[(0.0, 1.0, 0.0)], 0.0);
        let geteilt = flaeche(&puffer, &[(0.0, 0.5, 0.0), (0.5, 0.5, 1.0)], -3.0);
        let verschoben = flaeche(&puffer, &[(0.0, 0.5, 0.0), (0.6, 0.4, 1.0)], -6.0);
        let plaene = vec![a, geteilt, verschoben];
        let referenzen: Vec<Vec<f32>> = plaene.iter().map(|p| ganze_flaeche(p)).collect();
        let mut feld = Feld::neu(plaene, Stelle::Neu);
        feld.starte(0);
        feld.spiele(10, true);
        feld.aendere(1); // Split
        feld.spiele(22, true);
        feld.aendere(2); // Move
        feld.spiele(22, true);
        feld.aendere(1); // Undo des Move
        feld.spiele(22, true);
        feld.aendere(0); // Undo des Split
        feld.spiele(24, true);
        feld.springe(0, 5_000); // Seek
        feld.spiele(40, true);

        let mut verglichen = 0;
        let mut geblendet = 0;
        let mut stumm = 0;
        for (i, &(vor, nach, l, r)) in feld.ausgabe.iter().enumerate() {
            if feld.in_ausnahme(i) {
                continue;
            }
            if nach != vor + 1 {
                stumm += 1;
                continue;
            }
            let idx = feld
                .erwartet_index(i, vor)
                .expect("ein Plan gilt an jeder Stelle");
            let p = vor as usize * 2;
            let (el, er) = (referenzen[idx][p], referenzen[idx][p + 1]);
            if feld.in_blende(i) {
                // (Alle Clips liegen bis dorthin an derselben Quellstelle; die Plaene unterscheiden sich im Pegel.)
                let (unten, oben) = referenzen
                    .iter()
                    .map(|plan| plan[p])
                    .fold((f32::MAX, f32::MIN), |(u, o), v| (u.min(v), o.max(v)));
                assert!(
                    l >= unten - 1e-3 && l <= oben + 1e-3,
                    "Frame {i} an Stelle {vor}: {l} liegt in der Blende ausserhalb aller Plaene ({unten} .. {oben})"
                );
                geblendet += 1;
                continue;
            }
            assert!(
                (l - el).abs() < 1e-3 && (r - er).abs() < 1e-3,
                "Frame {i} an Stelle {vor}: ({l}, {r}) statt ({el}, {er}) von Plan {idx} - \
                 eine alte Epoche klingt, oder ein Frame fehlt oder ist doppelt"
            );
            verglichen += 1;
        }
        assert_eq!(stumm, 0, "ein Frame ohne Vorrücken heisst: ein Loch");
        assert!(verglichen > 20_000, "nur {verglichen} Frames verglichen");
        assert_eq!(
            feld.blenden.len(),
            4,
            "jede der vier Aenderungen blendet einmal: {:?}",
            feld.spieler.stufen
        );
        assert!(geblendet > 6_000, "nur {geblendet} Frames in den Blenden");
        let s = &feld.seite.stand;
        assert_eq!(s.unterlauf.load(Ordering::Relaxed), 0);
        assert_eq!(s.unterlauf_spaet.load(Ordering::Relaxed), 0);
        // Die letzte Epoche klingt und ist als angewendet bestätigt.
        assert_eq!(s.epoche_gespielt.load(Ordering::Relaxed), feld.epoche);
    }

    /// Der Plan kommt zu spät. Der Renderer rechnet nicht, und der Spieler
    /// erreicht die Änderungsstelle: Er gibt Stille aus — nie die alte
    /// Epoche hinter ihrer Gültigkeitsgrenze — und zählt den Frame als „spät“.
    /// Die Position steht, bis der Renderer nachkommt, und läuft dann genau von
    /// der Stelle weiter: kein Frame fehlt, keiner ist doppelt.
    #[test]
    fn ein_zu_spaeter_plan_laesst_stille_statt_der_alten_epoche_klingen() {
        let puffer = quelle_puffer(4);
        let alt = flaeche(&puffer, &[(0.0, 1.0, 0.0)], 0.0);
        let neu = flaeche(&puffer, &[(0.0, 1.0, 0.0)], -6.0);
        let referenzen = [ganze_flaeche(&alt), ganze_flaeche(&neu)];
        let mut feld = Feld::neu(vec![alt, neu], Stelle::Neu);
        feld.starte(0);
        feld.spiele(10, true);
        feld.aendere(1);
        let ab = feld.gilt.last().unwrap().1;
        // Der Renderer schläft: 40 Perioden = 19 200 Frames, weit über die Stelle.
        feld.spiele(40, false);

        // Eine eigene Hand am Status: Das Feld wird gleich wieder verändert.
        let s = Arc::clone(&feld.seite.stand);
        assert!(
            s.unterlauf_spaet.load(Ordering::Relaxed) > 5_000,
            "der Plan kam zu spät, und es steht als „spät“: {}",
            s.unterlauf_spaet.load(Ordering::Relaxed)
        );
        assert_eq!(
            s.unterlauf.load(Ordering::Relaxed),
            s.unterlauf_spaet.load(Ordering::Relaxed),
            "es gab nur dieses eine Loch"
        );
        assert_eq!(
            s.epoche_gespielt.load(Ordering::Relaxed),
            feld.epoche - 1,
            "die neue Epoche hat noch keinen Ton gegeben"
        );
        let hinter_der_stelle: Vec<_> = feld
            .ausgabe
            .iter()
            .filter(|&&(vor, _, _, _)| vor >= ab)
            .collect();
        assert!(!hinter_der_stelle.is_empty());
        assert!(
            hinter_der_stelle
                .iter()
                .all(|&&(_, _, l, r)| l == 0.0 && r == 0.0),
            "hinter der Gültigkeitsgrenze klingt die alte Epoche nicht erneut"
        );
        assert_eq!(feld.spieler.pos(), ab, "die Position steht an der Stelle");

        // Jetzt kommt der Renderer: Es geht an der Stelle weiter, mit der neuen Epoche.
        let bis_hier = feld.ausgabe.len();
        feld.spiele(15, true);
        feld.ausnahmen.push((bis_hier, bis_hier + 2_600)); // Hülle fährt hoch
        let mut erwartet_pos = ab;
        for (i, &(vor, nach, l, r)) in feld.ausgabe.iter().enumerate().skip(bis_hier) {
            assert_eq!(
                vor, erwartet_pos,
                "Frame {i}: die Position springt oder bleibt stehen"
            );
            assert_eq!(nach, vor + 1);
            erwartet_pos = nach;
            if feld.in_ausnahme(i) {
                continue;
            }
            let p = vor as usize * 2;
            let (el, er) = (referenzen[1][p], referenzen[1][p + 1]);
            assert!(
                (l - el).abs() < 1e-3 && (r - er).abs() < 1e-3,
                "Frame {i} an Stelle {vor}: ({l}, {r}) statt ({el}, {er})"
            );
        }
        assert_eq!(
            s.epoche_gespielt.load(Ordering::Relaxed),
            feld.epoche,
            "und jetzt klingt die neue"
        );
    }

    /// Wie viele Pläne der Zug hat und wie weit sie auseinanderliegen.
    const ZUG_PLAENE: usize = 600;
    const ZUG_DB_VON: f32 = -30.0;
    const ZUG_DB_BIS: f32 = -6.0;

    fn zug_db(k: usize) -> f32 {
        ZUG_DB_VON + (ZUG_DB_BIS - ZUG_DB_VON) * k as f32 / (ZUG_PLAENE - 1) as f32
    }

    /// Ein Reglerzug im Gleichschritt: `hz` Pläne je Sekunde über `sekunden`,
    /// jeder mit einem anderen Pegel (`zug_db`), dann `ruhe` Perioden ohne
    /// Befehle. Gibt das Feld und, je Frame der Ausgabe, den Index des Plans
    /// zurück, dessen Pegel klingt (`None`: Stille).
    fn reglerzug(
        stelle: Stelle,
        schleife: Option<(u64, u64)>,
        hz: usize,
        sekunden: usize,
        ruhe: usize,
    ) -> (Feld, Vec<Option<usize>>) {
        let anzahl = hz * sekunden;
        assert!(anzahl <= ZUG_PLAENE, "mehr Pläne als Pegel");
        let puffer = quelle_puffer(sekunden + 5);
        let takte = (sekunden + 4) as f64 / 2.0;
        // Die Bezugsfläche (0 dB) und die Pläne des Zugs: derselbe Clip, andere Pegel.
        let basis = flaeche(&puffer, &[(0.0, takte, 0.0)], 0.0);
        let referenz = ganze_flaeche(&basis);
        let plaene: Vec<Arc<Plan>> = (0..anzahl.max(2))
            .map(|k| {
                flaeche(
                    &puffer,
                    &[(0.0, takte, 0.0)],
                    zug_db(k * (ZUG_PLAENE - 1) / (anzahl.max(2) - 1)),
                )
            })
            .collect();
        let mut feld = Feld::neu(plaene, stelle);
        feld.starte(0);
        feld.spiele(10, true);
        if let Some((von, bis)) = schleife {
            feld.schleife_setzen(von, bis);
        }
        // Alle `je` Frames ein Plan; Befehle gehen nur an Callback-Grenzen hinaus.
        let je = 48_000 / hz;
        let beginn = feld.ausgabe.len();
        let mut naechster = 1;
        while naechster < feld.plaene.len() {
            let jetzt = feld.ausgabe.len();
            while naechster < feld.plaene.len() && beginn + (naechster - 1) * je <= jetzt {
                feld.aendere(naechster);
                naechster += 1;
            }
            feld.spiele(1, true);
        }
        feld.spiele(ruhe, true);

        // Welcher Plan klingt in jedem Frame? Das Verhältnis zur Bezugsfläche ist der Pegel.
        let db0 = zug_db(0);
        let schritt = (ZUG_DB_BIS - ZUG_DB_VON) / (ZUG_PLAENE - 1) as f32;
        let n = feld.plaene.len();
        // Nach jeder Stille (ein Frame ohne Vorrücken, auch der Umbruch an der
        // Naht einer Schleife) fährt die Hülle des Spielers wieder hoch: 5 ms
        // Zeitkonstante, nach 1 500 Frames unter 0,2 %. Was in dieser Zeit klingt,
        // sagt nichts über den Pegel des Plans.
        let mut hochlauf_bis = 0_usize;
        let klang = feld
            .ausgabe
            .iter()
            .enumerate()
            .map(|(i, &(vor, nach, l, _))| {
                if nach != vor + 1 {
                    hochlauf_bis = i + 1_500;
                }
                if nach != vor + 1 || i < hochlauf_bis || feld.in_ausnahme(i) || feld.in_blende(i) {
                    return None;
                }
                let bezug = referenz[vor as usize * 2];
                if bezug.abs() < 1e-6 {
                    return None;
                }
                let db = 20.0 * (l / bezug).abs().log10();
                let k_roh = ((db - db0) / schritt).round();
                // Auf die Zahl der Pläne des Zugs umgerechnet.
                let k = (k_roh * (n.max(2) - 1) as f32 / (ZUG_PLAENE - 1) as f32).round();
                (k >= 0.0 && (k as usize) < n).then_some(k as usize)
            })
            .collect();
        (feld, klang)
    }

    /// Ein 60-Hz-Reglerzug über zehn Sekunden im Gleichschritt. 600 Pläne mit je
    /// anderem Pegel, einer alle 800 Frames. Der Spieler läuft durch — kein Stillstand,
    /// kein Loch —, die Pegel klingen nie in falscher Reihenfolge, und der Endwert
    /// klingt und steht als angewendet im Status.
    #[test]
    fn ein_reglerzug_mit_sechzig_hertz_klingt_durch_und_endet_beim_endwert() {
        let (feld, klang) = reglerzug(Stelle::Neu, None, 60, 10, 60);
        pruefe_reglerzug(&feld, &klang);
    }

    /// Dasselbe mit zehn Befehlen je Sekunde.
    #[test]
    fn ein_reglerzug_mit_zehn_hertz_klingt_durch_und_endet_beim_endwert() {
        let (feld, klang) = reglerzug(Stelle::Neu, None, 10, 10, 60);
        pruefe_reglerzug(&feld, &klang);
    }

    /// Und in einer Schleife über rund zwei Sekunden: Der Kopf läuft durch, der
    /// Endwert klingt. An der Naht darf ein Plan um ein paar Frames zu spät
    /// kommen (Renderer-Takt zu einer Millisekunde); ein Stillstand ist es nie.
    #[test]
    fn ein_reglerzug_in_einer_schleife_klingt_durch_und_endet_beim_endwert() {
        let (feld, klang) = reglerzug(Stelle::Neu, Some((0, 100_000)), 60, 10, 60);
        pruefe_reglerzug(&feld, &klang);
    }

    fn pruefe_reglerzug(feld: &Feld, klang: &[Option<usize>]) {
        let s = &feld.seite.stand;
        let letzter = feld.plaene.len() - 1;
        // 1. Der Kopf läuft durch: Er steht nie länger als ein Block, und er steht
        //    am Ende nicht.
        let mut still = 0_u32;
        let mut still_max = 0_u32;
        for (i, &(vor, nach, _, _)) in feld.ausgabe.iter().enumerate() {
            if feld.in_ausnahme(i) {
                continue;
            }
            if nach == vor {
                still += 1;
                still_max = still_max.max(still);
            } else {
                still = 0;
            }
        }
        assert!(
            still_max < BLOCK_FRAMES as u32,
            "der Kopf stand {still_max} Frames lang still"
        );
        assert_eq!(still, 0, "der Kopf steht am Ende");
        assert!(
            s.unterlauf.load(Ordering::Relaxed) < 4_800,
            "mehr als 100 ms Stille im Zug: {}",
            s.unterlauf.load(Ordering::Relaxed)
        );
        // 2. Nie ein älterer Pegel nach einem jüngeren.
        let mut bisher = 0;
        for (i, k) in klang.iter().enumerate() {
            if let Some(k) = k {
                assert!(
                    *k >= bisher,
                    "Frame {i}: Plan {k} klingt, nachdem Plan {bisher} schon klang"
                );
                bisher = *k;
            }
        }
        // 3. Der Endwert klingt, und der Status bestätigt ihn.
        // (Frames an der Naht einer Schleife und ihr Hochlauf haben keinen Pegel zu
        // erkennen: Es zählen die letzten 2000 auswertbaren.)
        let letzte_klaenge: Vec<usize> =
            klang.iter().rev().filter_map(|k| *k).take(2_000).collect();
        assert_eq!(
            letzte_klaenge.len(),
            2_000,
            "am Ende sind keine 2000 Frames auswertbar"
        );
        assert!(
            letzte_klaenge.iter().all(|&k| k == letzter),
            "die letzten Frames klingen nicht alle nach dem Endwert (Plan {letzter}): {:?}",
            letzte_klaenge.iter().take(5).collect::<Vec<_>>()
        );
        assert_eq!(s.epoche_angefordert.load(Ordering::Relaxed), feld.epoche);
        assert_eq!(
            s.epoche_gespielt.load(Ordering::Relaxed),
            feld.epoche,
            "der Endwert ist angewendet"
        );
        assert!(s.plan_queue_spitze.load(Ordering::Relaxed) <= 4);
        assert_eq!(s.plan_queue_laenge.load(Ordering::Relaxed), 0);
    }

    /// Die Kontrolle. Dieselbe Folge mit einer festen Wechselstelle (immer vier Blöcke
    /// voraus) lässt den Kopf stehen — für immer: Der Test misst den Fehler, den
    /// `wechselstelle` vermeidet.
    #[test]
    fn die_gegenprobe_die_alte_wechselstelle_laesst_den_kopf_stehen() {
        let (feld, _klang) = reglerzug(Stelle::Alt, None, 60, 10, 60);
        let s = &feld.seite.stand;
        let letzte: Vec<_> = feld.ausgabe.iter().rev().take(4_800).collect();
        assert!(
            letzte.iter().all(|&&(vor, nach, _, _)| nach == vor),
            "der Kopf bewegt sich am Ende noch - die Kontrolle misst den Fehler nicht"
        );
        assert!(
            s.unterlauf.load(Ordering::Relaxed) > 100_000,
            "Unterlauf nur {}",
            s.unterlauf.load(Ordering::Relaxed)
        );
    }

    // -----------------------------------------------------------------------
    // Die Stufe einer Spur im Lauf. Renderer und echter Spieler am selben Ring, ein
    // Dauerton; gemessen wird am Ausgang des Spielers der grösste Schritt zwischen
    // zwei aufeinanderfolgenden Samples.

    /// Frequenz und Spitze des Dauertons.
    ///
    /// 110 Hz, weil der natürliche Schritt dann klein und genau bekannt ist: Ein Sinus der Spitze `A` ändert sich
    /// von Sample zu Sample höchstens um `2·A·sin(π·f/fs)` — bei 0,5, 110 Hz und 48 kHz sind das 0,007 199.
    const STUFE_HZ: f64 = 110.0;
    const STUFE_SPITZE: f64 = 0.5;

    /// Ab dem Wievielfachen des natürlichen Schritts ein Schritt ein Knack ist.
    ///
    /// Drei, und so begründet: Eine saubere Blende des Faktors mit der Zeitkonstante der Hülle des Spielers (5 ms,
    /// `Glaetter`) legt auf den natürlichen Schritt höchstens `A·(1 − e^(−1/240))` = 0,002 08. Ein in einem Sample
    /// umgeschalteter Faktor ergibt dort, wo der Ton auf 0,354 steht — dem kleinsten Betrag, den der lautere der
    /// beiden Kanäle dieser Quelle je hat —, das 49-Fache.
    const STUFE_SCHWELLE: f32 = 3.0;

    fn stufe_natuerlicher_schritt() -> f32 {
        (2.0 * STUFE_SPITZE * (std::f64::consts::PI * STUFE_HZ / 48_000.0).sin()) as f32
    }

    /// Der Dauerton: links Sinus, rechts Kosinus derselben Frequenz. Zwei Phasen, damit die Messung nicht an der
    /// Phase hängt: An jeder Stelle steht mindestens ein Kanal auf 0,354 oder darüber — eine Wechselstelle, die
    /// zufällig im Nulldurchgang des einen liegt, trifft den anderen am Scheitel. (Die beiden Wechselstellen eines
    /// Laufs liegen 14 400 Frames auseinander, genau 33 Perioden: Sie treffen dieselbe Phase, links nahe am Scheitel.)
    fn stufe_quelle(sekunden: usize) -> Arc<TrackPuffer> {
        let frames = 48_000 * sekunden;
        let w = 2.0 * std::f64::consts::PI * STUFE_HZ / 48_000.0;
        let mut daten = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let phase = w * n as f64;
            daten.push((STUFE_SPITZE * phase.sin()) as f32);
            daten.push((STUFE_SPITZE * phase.cos()) as f32);
        }
        Arc::new(TrackPuffer::fuer_test(
            daten.into_boxed_slice(),
            2,
            48_000,
            frames,
        ))
    }

    /// Eine Fläche mit dem Dauerton als einem Clip (vier Takte, acht Sekunden) auf Spur 0 und den genannten Spuren.
    fn stufe_flaeche(puffer: &Arc<TrackPuffer>, spuren: Vec<Spur>) -> Arc<Plan> {
        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: vec![Clip {
                pfad: PathBuf::from("C:/x/ton.wav"),
                start_takt: 0.0,
                laenge_takte: 4.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
            spuren,
            master_db: 0.0,
        };
        let liste = baue(&auftrag).unwrap();
        let quellen = liste
            .clips
            .iter()
            .map(|c| Quelle::binde(c, Arc::clone(puffer), 48_000))
            .collect();
        Arc::new(Plan::neu(liste, quellen))
    }

    /// Der Melder: der grösste Schritt zwischen zwei aufeinanderfolgenden Samples und der Index des späteren.
    fn stufe_groesster_schritt(werte: &[f32]) -> (f32, usize) {
        let mut groesster = (0.0_f32, 0);
        for (i, paar) in werte.windows(2).enumerate() {
            let schritt = (paar[1] - paar[0]).abs();
            if schritt > groesster.0 {
                groesster = (schritt, i + 1);
            }
        }
        groesster
    }

    struct Stufenmessung {
        /// Je Kanal der grösste Schritt über den ganzen Lauf nach dem Anlauf.
        groesster: [f32; 2],
        /// Je Änderung: die Wechselstelle und der Schritt je Kanal genau dort.
        naehte: Vec<(u64, f32, f32)>,
        /// Frames, in denen der Kopf nicht vorrückte.
        loecher: usize,
    }

    /// Spielt `plaene[0]` an, schickt dann jede Änderung der `folge` so, wie `schnitt_werte` sie schickt
    /// (`Feld::aendere`: Wechselstelle, erst der Spieler, dann der Renderer), und misst den Ausgang des Spielers.
    fn stufe_im_lauf(name: &str, plaene: Vec<Arc<Plan>>, folge: &[usize]) -> Stufenmessung {
        let mut feld = Feld::neu(plaene, Stelle::Neu);
        feld.starte(0);
        // 9 600 Frames Anlauf: Die Hülle des Spielers steht danach auf eins.
        feld.spiele(20, true);
        let beginn = feld.ausgabe.len();
        for &idx in folge {
            feld.aendere(idx);
            // 14 400 Frames: Die Wechselstelle (höchstens vier Blöcke voraus) ist sicher durchlaufen.
            feld.spiele(30, true);
        }
        let links: Vec<f32> = feld.ausgabe[beginn..].iter().map(|a| a.2).collect();
        let rechts: Vec<f32> = feld.ausgabe[beginn..].iter().map(|a| a.3).collect();
        let (schritt_l, wo_l) = stufe_groesster_schritt(&links);
        let (schritt_r, wo_r) = stufe_groesster_schritt(&rechts);
        let loecher = feld.ausgabe[beginn..]
            .iter()
            .filter(|a| a.1 != a.0 + 1)
            .count();
        let naehte: Vec<(u64, f32, f32)> = feld
            .gilt
            .iter()
            .skip(1)
            .map(|&(zeit, ab, _)| {
                let i = (zeit.max(1)..feld.ausgabe.len())
                    .find(|&i| feld.ausgabe[i].0 == ab && feld.ausgabe[i].1 == ab + 1)
                    .expect("die Wechselstelle wird gespielt");
                let (vor, hier) = (feld.ausgabe[i - 1], feld.ausgabe[i]);
                (ab, (hier.2 - vor.2).abs(), (hier.3 - vor.3).abs())
            })
            .collect();
        let nat = stufe_natuerlicher_schritt();
        println!(
            "STUFE {name}: natuerlicher Schritt {nat:.6}, Schwelle {:.6} | groesster Schritt links {schritt_l:.6} \
             ({:.1}x, Stelle {}), rechts {schritt_r:.6} ({:.1}x, Stelle {}) | Loecher {loecher}",
            STUFE_SCHWELLE * nat,
            schritt_l / nat,
            feld.ausgabe[beginn + wo_l].0,
            schritt_r / nat,
            feld.ausgabe[beginn + wo_r].0,
        );
        for &(ab, l, r) in &naehte {
            println!(
                "STUFE {name}:   Wechselstelle {ab}: Schritt links {l:.6} ({:.1}x), rechts {r:.6} ({:.1}x)",
                l / nat,
                r / nat
            );
        }
        Stufenmessung {
            groesster: [schritt_l, schritt_r],
            naehte,
            loecher,
        }
    }

    fn pruefe_stufe_stetig(m: &Stufenmessung) {
        let nat = stufe_natuerlicher_schritt();
        let schwelle = STUFE_SCHWELLE * nat;
        assert_eq!(m.loecher, 0, "der Kopf stand - ein Loch ist kein Regler");
        assert!(
            m.groesster[0] <= schwelle && m.groesster[1] <= schwelle,
            "ein Knack: groesster Schritt links {:.6}, rechts {:.6} bei einem natuerlichen Schritt von {nat:.6} \
             (Schwelle {schwelle:.6}); an den Wechselstellen {:?}",
            m.groesster[0],
            m.groesster[1],
            m.naehte
        );
    }

    /// Am Ton allein misst er genau den natürlichen Schritt; an einem Faktor, der in einem Sample umschaltet,
    /// schlägt er an der richtigen Stelle an; eine Blende mit 5 ms lässt er durch (sonst wäre das Soll
    /// unerreichbar); und durch Renderer und Spieler bleibt ein Planwechsel ohne Wertänderung stetig — die
    /// Naht allein ist kein Knack.
    #[test]
    fn stufe_der_melder_findet_den_harten_sprung_und_laesst_ton_blende_und_naht_durch() {
        let nat = stufe_natuerlicher_schritt();
        let schwelle = STUFE_SCHWELLE * nat;
        let w = 2.0 * std::f64::consts::PI * STUFE_HZ / 48_000.0;
        let ton: Vec<f32> = (0..48_000)
            .map(|n| (STUFE_SPITZE * (w * f64::from(n)).sin()) as f32)
            .collect();

        // 1. Der gute Fall: der Ton allein.
        let (glatt, _) = stufe_groesster_schritt(&ton);
        assert!(
            (glatt - nat).abs() < nat * 1e-3,
            "am reinen Ton misst der Melder {glatt}, der natuerliche Schritt ist {nat}"
        );

        // 2. Der schlechte Fall: der Faktor in einem Sample von eins auf null, an einer Stelle mit Ton.
        let stelle = (1_000..ton.len())
            .find(|&n| ton[n].abs() >= 0.354 && ton[n - 1].abs() >= 0.354)
            .unwrap();
        let hart: Vec<f32> = ton
            .iter()
            .enumerate()
            .map(|(n, &x)| if n < stelle { x } else { 0.0 })
            .collect();
        let (sprung, wo) = stufe_groesster_schritt(&hart);
        println!(
            "STUFE Kontrolle: reiner Ton {glatt:.6} ({:.2}x), harter Sprung {sprung:.6} ({:.1}x) an Stelle {wo}",
            glatt / nat,
            sprung / nat
        );
        assert_eq!(wo, stelle, "der Melder zeigt auf die falsche Stelle");
        assert!(
            sprung > schwelle,
            "der Melder uebersieht einen harten Sprung: {sprung} gegen die Schwelle {schwelle}"
        );

        // 3. Eine Blende desselben Faktors mit 5 ms, an derselben Stelle: unter der Schwelle.
        let mut faktor = crate::audio::dsp::Glaetter::neu(48_000.0, 5.0, 1.0);
        let weich: Vec<f32> = ton
            .iter()
            .enumerate()
            .map(|(n, &x)| {
                if n == stelle {
                    faktor.setze_ziel(0.0);
                }
                x * faktor.naechstes()
            })
            .collect();
        let (blende, _) = stufe_groesster_schritt(&weich);
        println!(
            "STUFE Kontrolle: Blende 5 ms {blende:.6} ({:.2}x)",
            blende / nat
        );
        assert!(
            blende <= schwelle,
            "die Schwelle weist eine saubere Blende ab: {blende} gegen {schwelle}"
        );

        // 4. Durch Renderer und Spieler: ein Planwechsel mit denselben Werten.
        let puffer = stufe_quelle(10);
        let gleich = || stufe_flaeche(&puffer, vec![Spur::default()]);
        let m = stufe_im_lauf(
            "Planwechsel ohne Wertaenderung",
            vec![gleich(), gleich()],
            &[1, 0],
        );
        pruefe_stufe_stetig(&m);
        assert!(
            m.groesster[0] > nat * 0.99 && m.groesster[1] > nat * 0.99,
            "am Ausgang des Spielers klingt kein Ton: {:?}",
            m.groesster
        );
    }

    /// Panorama im Lauf von ganz links nach ganz rechts und zurück — der härteste Fall: Links geht von 0,5 auf
    /// null, rechts von null auf 0,5.
    #[test]
    fn stufe_panorama_im_lauf_ist_stetig() {
        let puffer = stufe_quelle(10);
        let pan = |pan: f32| {
            stufe_flaeche(
                &puffer,
                vec![Spur {
                    pan,
                    ..Spur::default()
                }],
            )
        };
        let m = stufe_im_lauf(
            "Panorama -1 -> +1 -> -1",
            vec![pan(-1.0), pan(1.0)],
            &[1, 0],
        );
        pruefe_stufe_stetig(&m);
    }

    /// Spurpegel im Lauf von 0 dB auf −60 dB (den Faderfuss, exakte Stille) und zurück.
    #[test]
    fn stufe_spurpegel_im_lauf_ist_stetig() {
        let puffer = stufe_quelle(10);
        let pegel = |db: f32| {
            stufe_flaeche(
                &puffer,
                vec![Spur {
                    db,
                    ..Spur::default()
                }],
            )
        };
        let m = stufe_im_lauf(
            "Spurpegel 0 dB -> -60 dB -> 0 dB",
            vec![pegel(0.0), pegel(-60.0)],
            &[1, 0],
        );
        pruefe_stufe_stetig(&m);
    }

    /// Stumm an, Stumm aus.
    #[test]
    fn stufe_stumm_im_lauf_ist_stetig() {
        let puffer = stufe_quelle(10);
        let spur = |stumm: bool| {
            stufe_flaeche(
                &puffer,
                vec![Spur {
                    stumm,
                    ..Spur::default()
                }],
            )
        };
        let m = stufe_im_lauf("Stumm an -> aus", vec![spur(false), spur(true)], &[1, 0]);
        pruefe_stufe_stetig(&m);
    }

    /// Solo einer anderen Spur an, aus. Der Ton liegt auf Spur 0; Spur 1 ist leer und geht ins Solo.
    #[test]
    fn stufe_solo_einer_anderen_spur_im_lauf_ist_stetig() {
        let puffer = stufe_quelle(10);
        let spuren = |solo: bool| {
            stufe_flaeche(
                &puffer,
                vec![
                    Spur::default(),
                    Spur {
                        solo,
                        ..Spur::default()
                    },
                ],
            )
        };
        let m = stufe_im_lauf(
            "Solo der anderen Spur an -> aus",
            vec![spuren(false), spuren(true)],
            &[1, 0],
        );
        pruefe_stufe_stetig(&m);
    }

    /// Ein dichter Zug am Panorama: `pans[0]` spielt an, dann folgt jede weitere Stellung im Abstand von
    /// `abstand` Callback-Perioden (480 Frames), danach 60 Perioden Ruhe. Gemessen wird wie in [`stufe_im_lauf`] —
    /// derselbe Melder, dieselbe Schwelle —, dazu das Ende: Die letzten 4 800 Frames müssen Bit für Bit die des
    /// letzten Plans sein (Hülle und Master des Spielers stehen dort eingerastet auf eins).
    fn stufe_dichter_zug(name: &str, abstand: usize, pans: &[f32]) -> Stufenmessung {
        let puffer = stufe_quelle(10);
        let plaene: Vec<Arc<Plan>> = pans
            .iter()
            .map(|&pan| {
                stufe_flaeche(
                    &puffer,
                    vec![Spur {
                        pan,
                        ..Spur::default()
                    }],
                )
            })
            .collect();
        let letzter_plan = ganze_flaeche(plaene.last().unwrap());
        let mut feld = Feld::neu(plaene, Stelle::Neu);
        feld.starte(0);
        feld.spiele(20, true);
        let beginn = feld.ausgabe.len();
        for idx in 1..pans.len() {
            feld.aendere(idx);
            feld.spiele(abstand, true);
        }
        feld.spiele(60, true);
        let links: Vec<f32> = feld.ausgabe[beginn..].iter().map(|a| a.2).collect();
        let rechts: Vec<f32> = feld.ausgabe[beginn..].iter().map(|a| a.3).collect();
        let (schritt_l, wo_l) = stufe_groesster_schritt(&links);
        let (schritt_r, wo_r) = stufe_groesster_schritt(&rechts);
        let loecher = feld.ausgabe[beginn..]
            .iter()
            .filter(|a| a.1 != a.0 + 1)
            .count();
        let nat = stufe_natuerlicher_schritt();
        println!(
            "STUFE {name}: {} Aenderungen im Abstand von {} Frames | groesster Schritt links {schritt_l:.6} ({:.1}x, \
             Stelle {}), rechts {schritt_r:.6} ({:.1}x, Stelle {}) | Loecher {loecher} | Wechsel am Spieler: {} aus \
             altem Material, {} aus dem Frame davor, {} ohne gemeinsamen Frame (hart)",
            pans.len() - 1,
            abstand * 480,
            schritt_l / nat,
            feld.ausgabe[beginn + wo_l].0,
            schritt_r / nat,
            feld.ausgabe[beginn + wo_r].0,
            feld.spieler.stufen[0],
            feld.spieler.stufen[1],
            feld.spieler.stufen[2],
        );
        let ende = feld.ausgabe.len() - 4_800;
        let abweichend = feld.ausgabe[ende..]
            .iter()
            .filter(|&&(vor, _, l, r)| {
                let p = vor as usize * 2;
                l.to_bits() != letzter_plan[p].to_bits()
                    || r.to_bits() != letzter_plan[p + 1].to_bits()
            })
            .count();
        assert_eq!(
            abweichend, 0,
            "{name}: am Ende steht der Ton nicht Bit fuer Bit auf dem letzten Wert - eine Blende blieb haengen \
             oder ein aelterer Stand klingt ({abweichend} von 4800 Frames weichen ab)"
        );
        assert_eq!(
            feld.seite.stand.epoche_gespielt.load(Ordering::Relaxed),
            feld.epoche,
            "{name}: die letzte Aenderung klingt nicht"
        );
        Stufenmessung {
            groesster: [schritt_l, schritt_r],
            naehte: Vec::new(),
            loecher,
        }
    }

    /// Am selben Dauerton, mit demselben Melder und derselben Schwelle wie die vier Fälle oben: Der grösste Schritt
    /// bleibt unter dem Dreifachen des natürlichen, der Kopf rückt in jedem Frame vor, und am Ende steht der Ton Bit
    /// für Bit auf dem letzten Wert.
    ///
    /// Vier Züge: der Regler von ganz links nach ganz rechts in zwanzig gleichen Schritten und der härteste Fall,
    /// zwanzigmal hin und her — je im Abstand von einer Periode (480 Frames; die Wechselstelle wandert mit dem Kopf)
    /// und von drei (1 440 Frames; der Kopf holt Wechselstellen ein, die keine des Renderers mehr sind, weil eine
    /// jüngere Änderung `epoche_ab` verschoben hat).
    #[test]
    fn stufe_dichter_reglerzug_am_panorama_ist_stetig_und_endet_auf_dem_letzten_wert() {
        let zug: Vec<f32> = (0..=20).map(|k| -1.0 + k as f32 / 10.0).collect();
        let zickzack: Vec<f32> = (0..=20)
            .map(|k| if k % 2 == 0 { -1.0 } else { 1.0 })
            .collect();
        let messungen = [
            stufe_dichter_zug("Zug -1 -> +1, 480er Abstand", 1, &zug),
            stufe_dichter_zug("Zug -1 -> +1, 1440er Abstand", 3, &zug),
            stufe_dichter_zug("Zickzack, 480er Abstand", 1, &zickzack),
            stufe_dichter_zug("Zickzack, 1440er Abstand", 3, &zickzack),
        ];
        for m in &messungen {
            pruefe_stufe_stetig(m);
        }
    }

    /// Workerende ist ein eigener Zeitpunkt. `drop` quittiert im Steuerpfad
    /// binnen einer Sekunde; der Thread endet danach von selbst — hier sofort,
    /// weil er in seinem Warten nach dem Postfach sieht —, und die Anforderung
    /// ist beim Broker abgemeldet, obwohl der Decode selbst (das Tor ist zu)
    /// noch hängt.
    #[test]
    fn das_workerende_ist_ein_eigener_zeitpunkt() {
        let w = Werkstatt::neu("workerende");
        let (r, _s) = ringe();
        let renderer =
            Renderer::starte_mit_broker(r, w.broker.clone(), w.laufzeit.handle().clone()).unwrap();
        let tor = w.sperre_vorladen();
        let post = Arc::clone(&renderer.post);
        assert!(renderer.sende(RendererBefehl::Plan {
            plan: w.plan(10, -6.0),
            epoche: 1,
            ab: 0,
            sprung: true,
        }));
        w.warte_bis_der_renderer_wartet();
        assert!(
            !post.warte_auf_ende(Duration::from_millis(20)),
            "der Thread läuft noch, er wartet auf den Decode"
        );

        let beginn = std::time::Instant::now();
        drop(renderer);
        let steuerpfad = beginn.elapsed();
        assert!(
            steuerpfad < Duration::from_millis(1_000),
            "der Steuerpfad quittierte erst nach {steuerpfad:?}: zugesagt ist eine Sekunde"
        );
        assert!(
            post.warte_auf_ende(Duration::from_secs(5)),
            "der Renderer-Thread endet nicht"
        );
        w.warte_bis(
            "die Anforderung ist abgemeldet",
            Duration::from_secs(1),
            || w.broker.bilanz().anfragen_abgebrochen >= 1,
        );
        tor.oeffnen();
    }

    /// Die Wechselstelle am Draht des Handlers, am echten Thread: Ein Plan mit
    /// einer Stelle vor dem Zeiger bekommt seine Blöcke ab dieser Stelle, und
    /// der Zeiger steht danach in `plan_fertig_bis` — dem Wert, den der nächste
    /// Handler liest.
    #[test]
    fn der_thread_sagt_seinen_zeiger_an() {
        let (r, s) = ringe();
        let stand = Arc::clone(&r.stand);
        let renderer = Renderer::starte(r).unwrap();
        assert!(renderer.sende(RendererBefehl::Plan {
            plan: plan(),
            epoche: 4,
            ab: 6_000,
            sprung: true,
        }));
        let start = std::time::Instant::now();
        while s.voll.slots() < MAX_VORAUS {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "der Renderer füllt nicht"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        // 16 Blöcke ab 6 000: Der Zeiger steht an ihrem Ende.
        assert_eq!(
            stand.plan_fertig_bis.load(Ordering::Relaxed),
            6_000 + (MAX_VORAUS * BLOCK_FRAMES) as u64
        );
        assert_eq!(stand.epoche_vorbereitet.load(Ordering::Relaxed), 4);
        drop(renderer);
    }

    /// Von hier an gespielt: kein Frame ohne Vorrücken, die Position läuft
    /// über `ziel` hinaus, und es entsteht kein Unterlauf.
    fn pruefe_durchlauf(feld: &Feld, ab: usize, ziel: u64, was: &str) {
        let still = feld.ausgabe[ab..]
            .iter()
            .filter(|&&(vor, nach, _, _)| nach == vor)
            .count();
        assert_eq!(
            still,
            0,
            "{was}: {still} Frames ohne Vorrücken - der Kopf steht an der Position {} \
             (Unterlauf {})",
            feld.spieler.pos(),
            feld.seite.stand.unterlauf.load(Ordering::Relaxed)
        );
        assert!(
            feld.spieler.pos() > ziel,
            "{was}: der Kopf steht bei {}, er müsste über {ziel} hinaus sein",
            feld.spieler.pos()
        );
        assert_eq!(
            feld.seite.stand.unterlauf.load(Ordering::Relaxed),
            0,
            "{was}: Frames Stille mitten im Spiel"
        );
    }

    /// „Schleife aus" mitten im Spiel lässt den Kopf nicht stehen.
    ///
    /// Die kritische Lage ist eine lange Schleife. Der Zeiger des Renderers steht bis
    /// zu sechzehn Blöcke vor dem Kopf — noch in derselben Runde, weit vor der Naht.
    #[test]
    fn schleife_aus_mitten_im_spiel_laesst_den_kopf_nicht_stehen() {
        let puffer = quelle_puffer(12);
        let plan = flaeche(&puffer, &[(0.0, 5.0, 0.0)], 0.0); // 5 Takte = 10 s
        let bis = 144_000_u64; // drei Sekunden: weit ueber den Vorrat des Renderers
        let mut feld = Feld::neu(vec![plan], Stelle::Neu);
        feld.starte(0);
        feld.spiele(10, true);
        feld.schleife_setzen(0, bis);
        feld.spiele(30, true);
        let kopf = feld.spieler.pos();
        let zeiger = feld.seite.stand.plan_fertig_bis.load(Ordering::Relaxed);
        assert!(
            kopf < zeiger && zeiger < bis,
            "Ausgangslage: der Zeiger ({zeiger}) steht vor dem Kopf ({kopf}) und weit vor der Naht ({bis})"
        );

        // Schleife aus, wie `schnitt_schleife` es schickt: erst der Spieler,
        // dann der Renderer.
        feld.schleife = None;
        feld.spieler.schleife_aus();
        feld.post.einreihen(RendererBefehl::SchleifeAus);
        let ab = feld.ausgabe.len();
        // Bis weit hinter die Naht: 125 000 Frames bis dorthin, dann Luft.
        feld.spiele(300, true);
        pruefe_durchlauf(&feld, ab, bis + 5_000, "Schleife aus vor der Naht");
    }

    /// Die Kontrolle: Steht der Zeiger schon in der nächsten Runde (hinter dem
    /// Kopf, weil die Schleife kürzer ist als der Vorrat), muss er hinter die Naht —
    /// die Blöcke der nächsten Runde sind für den linearen Lauf wertlos.
    #[test]
    fn schleife_aus_nach_dem_umbruch_des_zeigers_laeuft_hinter_der_naht_weiter() {
        let puffer = quelle_puffer(12);
        let plan = flaeche(&puffer, &[(0.0, 5.0, 0.0)], 0.0);
        let bis = 10 * BLOCK_FRAMES as u64; // zehn Bloecke: kuerzer als der Vorrat von sechzehn
        let mut feld = Feld::neu(vec![plan], Stelle::Neu);
        feld.starte(0);
        feld.spiele(10, true);
        feld.schleife_setzen(0, bis);
        let mut runden = 0;
        loop {
            feld.spiele(1, true);
            let kopf = feld.spieler.pos();
            let zeiger = feld.seite.stand.plan_fertig_bis.load(Ordering::Relaxed);
            if zeiger < kopf {
                break;
            }
            runden += 1;
            assert!(runden < 400, "der Zeiger bricht nie hinter den Kopf um");
        }
        feld.schleife = None;
        feld.spieler.schleife_aus();
        feld.post.einreihen(RendererBefehl::SchleifeAus);
        let ab = feld.ausgabe.len();
        feld.spiele(120, true);
        pruefe_durchlauf(&feld, ab, bis + 5_000, "Schleife aus nach dem Umbruch");
    }

    /// Ein dauerhaft scheiternder Decode wird nicht im Takt einer Millisekunde
    /// wiederholt.
    ///
    /// Die Datei bleibt hier unveraendert, nur nicht lesbar.
    #[cfg(windows)]
    #[test]
    fn ein_dauerhaft_scheiternder_decode_wird_nicht_im_takt_einer_millisekunde_wiederholt() {
        use std::os::windows::fs::OpenOptionsExt;
        let w = Werkstatt::neu("fehlschlag");
        let (r, mut s) = ringe();
        let renderer =
            Renderer::starte_mit_broker(r, w.broker.clone(), w.laufzeit.handle().clone()).unwrap();

        // Die Quelle ist nicht lesbar, nachdem ihre Fassung genommen ist: Jeder
        // Decode scheitert am Sharing-Fehler, die Datei bleibt dieselbe.
        let halter = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&w.pfad)
            .unwrap();
        let vorher = w.broker.bilanz().worker_gestartet;
        assert!(renderer.sende(RendererBefehl::Plan {
            plan: w.plan(1, 0.0),
            epoche: 1,
            ab: 0,
            sprung: true,
        }));
        std::thread::sleep(Duration::from_secs(2));
        let versuche = w.broker.bilanz().worker_gestartet - vorher;
        assert!(
            versuche >= 2,
            "der Renderer hat es gar nicht erst versucht ({versuche})"
        );
        assert!(
            versuche <= 20,
            "{versuche} Decodeversuche in zwei Sekunden: der Renderer wiederholt im Takt seines Schlafs statt mit Pause"
        );
        assert_eq!(s.voll.slots(), 0, "ohne Quelle liegt kein Block im Ring");

        // Das andere Programm laesst die Datei los (dieselbe Datei, dieselbe
        // Fassung). Nach hoechstens einer Pause des Rueckstaus kommen Bloecke.
        drop(halter);
        let beginn = std::time::Instant::now();
        while s.voll.slots() == 0 {
            assert!(
                beginn.elapsed() < Duration::from_millis(1_000),
                "die wieder lesbare Quelle kommt auch nach einer Sekunde nicht an"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let b = s.voll.pop().unwrap();
        assert_eq!((b.ab, b.epoche), (0, 1));
        drop(renderer);
    }
    /// Echte PCM-Leihe aus dem eigenen Broker; weder Modell noch globaler Haushalt.
    fn leeren_pcm_leihe_gegenfall(alt: bool, geteilt: bool) -> (usize, usize, usize) {
        // Ein Ordner je Variante: `Testordner::neu` leert `hades-<name>-<pid>` beim
        // Anlegen, und die drei Tests laufen im selben Prozess parallel.
        let w = Werkstatt::neu(&format!(
            "leeren-pcm-leihe-{}-{}",
            u8::from(alt),
            u8::from(geteilt)
        ));
        let leihe = w
            .laufzeit
            .block_on(block_anfordern_mit(
                &w.broker,
                w.pcm_quelle.clone(),
                0,
                Jobklasse::HoerbaresVorladen,
                None,
            ))
            .unwrap();
        assert_eq!(leihe.frame(0), Some((0.25, 0.25)));
        let weiterer = if geteilt { Some(leihe.clone()) } else { None };
        let mut arbeit = Renderarbeit::neu(None);
        arbeit.planwechsel(1);
        arbeit.vorhalte[0].push(leihe);
        let mut f = startzustand(w.plan(1, -6.0), None);
        assert_eq!(
            w.broker.haushaltsdiagnose().cache_gepinnt,
            1,
            "isolierter eigener Cache vor Leeren"
        );
        let wartend = Wartend {
            leeren: true,
            ..Wartend::default()
        };
        assert!(if alt {
            uebernehme_alt_leeren(wartend, 1, &mut f, &mut arbeit)
        } else {
            uebernehme(wartend, 1, &mut f, &mut arbeit)
        });
        assert!(f.plan.is_none(), "die Fläche ist tatsächlich entladen");
        let eigene = arbeit.vorhalte.iter().map(Vec::len).sum::<usize>();
        // Die kurzlebige originale Broker-Antwort darf ihre Leihe noch fallen lassen.
        if !alt && !geteilt {
            w.warte_bis(
                "eigene Leihe und Antwort freigegeben",
                Duration::from_secs(1),
                || w.broker.haushaltsdiagnose().cache_gepinnt == 0,
            );
        }
        let nach = w.broker.haushaltsdiagnose().cache_gepinnt;
        if let Some(weiterer) = weiterer {
            assert_eq!(
                weiterer.frame(0),
                Some((0.25, 0.25)),
                "anderer Verbraucher bleibt lesbar"
            );
            drop(weiterer);
        }
        if !alt {
            w.warte_bis(
                "kein weiterer Verbraucher hält den Block",
                Duration::from_secs(1),
                || w.broker.haushaltsdiagnose().cache_gepinnt == 0,
            );
        }
        let ohne_weiteren = w.broker.haushaltsdiagnose().cache_gepinnt;
        (eigene, nach, ohne_weiteren)
    }

    #[test]
    fn leeren_gibt_eigene_pcmleihen_frei_ohne_threadende() {
        assert_eq!(leeren_pcm_leihe_gegenfall(false, false), (0, 0, 0));
    }
    #[test]
    fn leeren_erhaelt_den_pcmblock_des_anderen_verbrauchers() {
        assert_eq!(leeren_pcm_leihe_gegenfall(false, true), (0, 1, 0));
    }
    #[test]
    fn alt_leeren_laesst_echte_pcmleihen_stehen() {
        assert_eq!(leeren_pcm_leihe_gegenfall(true, false), (1, 1, 1));
    }
    #[test]
    fn parameterwechsel_behaelt_echte_pcmleihen() {
        let w = Werkstatt::neu("parameter-pcm-leihe");
        let leihe = w
            .laufzeit
            .block_on(block_anfordern_mit(
                &w.broker,
                w.pcm_quelle.clone(),
                0,
                Jobklasse::HoerbaresVorladen,
                None,
            ))
            .unwrap();
        let mut arbeit = Renderarbeit::neu(None);
        arbeit.planwechsel(1);
        arbeit.vorhalte[0].push(leihe);
        let a = w.plan(1, -6.0);
        let b = w.plan(1, -12.0);
        arbeit.plan_uebernehmen(Some(&a), &b);
        assert_eq!(arbeit.vorhalte[0].len(), 1);
        assert_eq!(arbeit.vorhalte[0][0].frame(0), Some((0.25, 0.25)));
        assert_eq!(w.broker.haushaltsdiagnose().cache_gepinnt, 1);
        arbeit.planwechsel(0);
        w.warte_bis(
            "Parameterprobe gibt die echte Leihe frei",
            Duration::from_secs(1),
            || w.broker.haushaltsdiagnose().cache_gepinnt == 0,
        );
        assert_eq!(w.broker.haushaltsdiagnose().cache_gepinnt, 0);
    }
}
