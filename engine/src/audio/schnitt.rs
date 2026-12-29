//! Der Abspielkopf des Schnitts im Callback.
//!
//! Der Callback lernt nichts über den Schnitt. Er bekommt fertige
//! Blöcke über einen lock-freien Ring, liest sie Frame für Frame, rampt an
//! Start, Stopp und Sprung mit einer 5-ms-Hülle, legt den Summenregler der
//! Fläche darüber und gibt jeden Block über einen zweiten Ring zurück.
//! Dekodieren, Takte, Hüllkanten, Mischen — all das liegt beim Renderer im
//! Steuerpfad (`crate::schnitt_spieler`).
//!
//! Kein `Vec`, keine `Box`, kein `Arc` entsteht hier.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};

use rtrb::{Consumer, Producer, RingBuffer};

use super::dsp::{Glaetter, db_zu_linear};

/// Frames je Block. 2048 Frames sind 42,7 ms bei 48 kHz — grob vier
/// Callback-Perioden, klein genug, dass eine Änderung nach spätestens einem
/// Block hörbar wird, gross genug, dass der Ring nicht bei jedem Callback
/// bewegt wird.
pub const BLOCK_FRAMES: usize = 2048;

/// Blöcke im Pool. 24 Blöcke sind rund eine Sekunde Vorlauf bei 48 kHz —
/// der Renderer darf so lange hängen, ohne dass es jemand hört.
pub const BLOECKE: usize = 24;

/// Zeitkonstante der Hülle an Start, Stopp und Sprung.
const TAU_HUELLE_MS: f32 = 5.0;

/// Die oberen Grenzen der Wartezeit nach einem Sprung in Frames (einschliesslich): 0, bis 479 (10 ms bei 48 kHz),
/// bis 2399 (50 ms) — dazu eine offene Klasse darüber. Je ausgeführtem Sprung zählt genau eine Klasse.
pub const ANFANG_KLASSEN_GRENZEN: [u64; 3] = [0, 479, 2_399];

/// Anzahl der Wartezeitklassen: die drei Grenzen und die offene darüber.
pub const ANFANG_KLASSEN: usize = ANFANG_KLASSEN_GRENZEN.len() + 1;

/// Wie lange ein Sprung höchstens auf den ersten Block seiner Stelle wartet, ehe die Hülle trotzdem herunterfährt: drei
/// Blöcke, 6 144 Frames oder 128 ms bei 48 kHz. Solange der Renderer nicht liefert, klingt die alte Stelle weiter — der
/// Weg des Decks —; kommt nichts, geschieht der Sprung trotzdem.
const SPRUNG_WARTE_MAX_FRAMES: u32 = 3 * BLOCK_FRAMES as u32;

/// In welche Klasse eine Wartezeit von `frames` Frames fällt.
#[inline]
fn anfang_klasse(frames: u64) -> usize {
    ANFANG_KLASSEN_GRENZEN
        .iter()
        .position(|&grenze| frames <= grenze)
        .unwrap_or(ANFANG_KLASSEN - 1)
}

/// Zeitkonstante des Flächen-Masters — wie der Master des Mixers.
const TAU_MASTER_MS: f32 = 20.0;

/// Die obere Klemme für Spurfader und Summenregler der Fläche, in Dezibel — dieselbe Zahl wie
/// `DB_MAX` in `ui/js/pegel.js`.
///
/// Sie steht hier, weil der Callback sie liest: Ein Callback, der seine Klemme aus dem
/// Offline-Modul `crate::schnitt` holte, hinge im Echtzeitpfad an einer Datei des Analysepfads.
/// Der Bounce liest sie von hier (`crate::schnitt::DB_HOCH` ist dieselbe Konstante, wieder
/// ausgeführt), es gibt eine Zahl.
pub const DB_HOCH: f32 = 6.0;

/// Ein Block: fester Puffer, absolute Lage, Epoche.
///
/// `daten` ist verschränktes Stereo mit Platz für [`BLOCK_FRAMES`] Frames; `len`
/// sagt, wie viele davon gelten (der letzte Block einer Fläche ist kürzer).
pub struct Block {
    pub daten: Box<[f32]>,
    pub ab: u64,
    pub len: usize,
    pub epoche: u32,
}

impl Block {
    fn leer() -> Self {
        Self {
            daten: vec![0.0; BLOCK_FRAMES * 2].into_boxed_slice(),
            ab: 0,
            len: 0,
            epoche: 0,
        }
    }

    /// Der letzte Frame (ausschliesslich), den dieser Block trägt.
    #[inline]
    fn bis(&self) -> u64 {
        self.ab.saturating_add(self.len as u64)
    }
}

/// Was der Statusbericht über den Spieler wissen darf — Atomics, weil sie
/// aus dem Callback geschrieben und vom Steuerpfad gelesen werden. Keine
/// Steuerung läuft hierüber; die geht über den Befehlsring.
#[derive(Debug, Default)]
pub struct SchnittStand {
    /// Der nächste Frame, den der Spieler ausgibt.
    pub pos: AtomicU64,
    /// Tatsächlich ausgeführtes Schnitt-Ticket, Release nach den Zustands-/PCM-Feldern dieses Blocks.
    pub befehl_angewendet: AtomicU64,
    pub laeuft: AtomicBool,
    pub unterlauf: AtomicU64,
    /// Der kleinste Vorrat an fertigen Blöcken, den der Abspielkopf im Ring
    /// vorfand.
    ///
    /// `u32::MAX` heisst: noch nie nachgesehen. Fällt sie im Betrieb auf 0 oder 1,
    /// kommt der Renderer gerade eben mit.
    pub vorrat_min: AtomicU32,
    /// Die Epoche, in der der Spieler gerade liest.
    pub epoche: AtomicU32,
    /// Bei richtiger Zählung immer 0 — steht sie nicht auf 0, ist der Pool kaputt, und
    /// das soll man sehen, nicht raten.
    pub verloren: AtomicU64,

    // ---- Die Kausalkette einer Änderung ----
    //
    // angefordert → (angenommen = wartet im Postfach) → vorbereitet → hörbar wirksam.
    /// *Moment.* Wartende Absichten im Postfach des Renderers: höchstens
    /// vier (Beenden, Leeren, Ersatz, Schleife) — eine Grenze, keine
    /// Wachstumsfrage. Der Renderer schreibt, der Statusbericht liest.
    pub plan_queue_laenge: AtomicU32,
    /// *Moment.* Geschätzte Bytes der wartenden Pläne (höchstens ein Plan).
    pub plan_queue_bytes: AtomicU64,
    /// *Maximum.* Die größte Zahl wartender Absichten.
    pub plan_queue_spitze: AtomicU32,
    /// *Maximum.* Die größte Menge wartender Plan-Bytes.
    pub plan_queue_bytes_spitze: AtomicU64,
    /// *Kumulativ.*
    pub plaene_ueberholt: AtomicU64,
    /// *Moment.* Die Epoche der jüngsten Änderung, die ein Handler verlangt hat.
    pub epoche_angefordert: AtomicU32,
    /// *Moment.* Die gültige Samplegrenze dieser Änderung: ab diesem Frame
    /// gilt die neue Epoche.
    pub plan_gueltig_ab: AtomicU64,
    /// *Moment.* Die Epoche, von der der Renderer den ersten Block fertig im
    /// Ring hat („vorbereitet").
    pub epoche_vorbereitet: AtomicU32,
    /// *Moment.* Bis zu diesem Frame (ausschliesslich) hat der Renderer
    /// Blöcke seiner aktuellen Epoche fertig gerechnet.
    pub plan_fertig_bis: AtomicU64,
    /// *Moment.* Die Epoche des Blocks, aus dem der Callback zuletzt einen
    /// Frame gelesen hat — „hörbar wirksam". Anders als [`Self::epoche`]
    /// (der Spieler *kennt* die Epoche) sagt diese Zahl, dass sie auch
    /// *klingt*.
    pub epoche_gespielt: AtomicU32,
    /// *Moment.* Wie viele Frames vor der Änderungsstelle der erste Block der neuen
    /// Epoche fertig war (bei einer laufenden Änderung; ein Sprung zählt nicht).
    /// Negativ heisst: zu spät. `i64::MIN`: noch nie gemessen.
    pub vorlauf_frames: AtomicI64,
    /// *Minimum.* Der kleinste dieser Abstände. `i64::MAX`: noch nie.
    pub vorlauf_frames_min: AtomicI64,
    /// *Kumulativ.*
    pub aenderungen: AtomicU64,
    /// *Moment.* Die Latenz der letzten hörbar gewordenen Änderung in Mikrosekunden:
    /// angefordert bis hörbar wirksam, gemessen vom Renderer-Thread mit der Auflösung
    /// seines Takts (rund eine Millisekunde im Leerlauf). Zuzüglich bis zu einer
    /// Callback-Periode: `epoche_gespielt` wird einmal je Block veröffentlicht
    /// (`melde`), die Zahl ist also nie zu klein.
    pub latenz_letzt_us: AtomicU64,
    /// *Maximum.* Die größte dieser Latenzen.
    pub latenz_max_us: AtomicU64,
    /// *Kumulativ.* Frames Stille, während der Spieler auf den ersten
    /// Block einer neuen Epoche nach einem Sprung wartete. Das ist kein Loch
    /// in laufender Wiedergabe (und steht deshalb nicht in `unterlauf`),
    /// aber es ist hörbar — „Anfangsstille".
    pub unterlauf_anfang: AtomicU64,
    /// *Kumulativ.* Frames, die fehlten, weil die Änderungsstelle erreicht, aber noch
    /// kein Block der neuen Epoche da war. Eine Teilmenge von `unterlauf` — wer
    /// „stationär" will, rechnet `unterlauf − unterlaufSpaet`.
    pub unterlauf_spaet: AtomicU64,

    // Jede Änderung während des Spielens ist angenommen; danach ist sie genau eines
    // von dreien: angewendet, mit einer jüngeren zusammengefasst oder verloren. Alle
    // vier Zähler sind kumulativ.
    /// *Kumulativ.*
    pub aenderungen_angenommen: AtomicU64,
    /// *Kumulativ.*
    pub aenderungen_zusammengefasst: AtomicU64,
    /// *Kumulativ.* Ein Verlust macht die Latenzaussage dieses Abschnitts ungültig
    /// — die langsamsten Änderungen sind genau die, die bleiben.
    pub aenderungen_verloren: AtomicU64,
    /// *Kumulativ.* Die Verteilung der Latenz tatsächlich angewendeter
    /// Änderungen: Anzahl je Klasse, obere Grenzen in
    /// [`LATENZ_EIMER_GRENZEN_MS`] (die letzte Klasse ist offen nach oben).
    /// Aus dem Zuwachs über einen Abschnitt rechnet der Auswerter Perzentile —
    /// mit der Klassenobergrenze, nie mit einem Wert, der feiner wäre als die
    /// Klasse.
    pub latenz_eimer: [AtomicU64; LATENZ_EIMER],

    // ---- Der Sprung am Spieler, gezählt ----
    //
    // Alle *kumulativ*, nur vom Callback geschrieben (je Block veröffentlicht, wie `unterlauf_anfang`) und vom
    // Steuerpfad gelesen: Sie stehen nicht im Statusbericht, sondern in der Zeile des Renderers im Laufprotokoll
    // (`schnitt_renderer::Sprungzeile`).
    /// Sprünge, die der Spieler ausgeführt hat (`springe_jetzt`).
    pub sprung_ausgefuehrt: AtomicU64,
    pub sprung_neuer_block_in_hand: AtomicU64,
    /// Teilmenge von `unterlauf`: Frames, die fehlen, weil der Ring an einer Blockgrenze leer ist. Der Rest fehlt, weil ein
    /// Block der Zukunft in der Hand liegt.
    pub unterlauf_ring_leer: AtomicU64,
    /// Teilmenge von `unterlauf`: Frames, die fehlen, während ein Sprung auf sein Ziel wartet: Das alte Material ist aus,
    /// ehe die Hülle unten ist. Die Halte-Blende fängt das ab, und die Zahl bleibt null.
    pub unterlauf_im_sprung: AtomicU64,
    /// Frames der Halte-Blende. Kein Unterlauf, kein neues Material — der Ausgang bleibt stetig.
    pub halte_frames: AtomicU64,
    /// Wie lange der Spieler nach einem ausgeführten Sprung auf den ersten Block der neuen Epoche wartete, je Sprung
    /// klassiert (Grenzen in [`ANFANG_KLASSEN_GRENZEN`], Frames).
    pub anfang_klassen: [AtomicU64; ANFANG_KLASSEN],
}

/// Die oberen Grenzen der Latenzklassen in Millisekunden (einschliesslich).
/// Dazu kommt eine offene Klasse darüber.
///
/// Fein dort, wo die Latenz liegt: Ein Block dauert 42,7 ms, der Vorlauf einer
/// Änderung beträgt vier (rund 170 ms), und die Probe fragt, ob der Median unter
/// 250 ms bleibt.
pub const LATENZ_EIMER_GRENZEN_MS: [u64; 8] = [25, 50, 100, 150, 200, 250, 400, 800];

/// Anzahl der Latenzklassen: die acht Grenzen und die offene darüber.
pub const LATENZ_EIMER: usize = LATENZ_EIMER_GRENZEN_MS.len() + 1;

/// In welche Klasse eine Latenz von `us` Mikrosekunden fällt.
pub fn latenz_klasse(us: u64) -> usize {
    LATENZ_EIMER_GRENZEN_MS
        .iter()
        .position(|&grenze_ms| us <= grenze_ms * 1_000)
        .unwrap_or(LATENZ_EIMER - 1)
}

impl SchnittStand {
    /// Setzt die Höchst- und Tiefstwerte zurück; kumulative Zähler bleiben. Der Befehl
    /// `taktReset` ruft es im Steuerpfad.
    pub fn zuruecksetzen(&self) {
        self.vorrat_min.store(u32::MAX, Ordering::Relaxed);
        self.plan_queue_spitze.store(0, Ordering::Relaxed);
        self.plan_queue_bytes_spitze.store(0, Ordering::Relaxed);
        self.latenz_max_us.store(0, Ordering::Relaxed);
        self.vorlauf_frames_min.store(i64::MAX, Ordering::Relaxed);
    }
}

/// Die Seite des Renderers: leere Blöcke holen, volle abgeben.
#[allow(dead_code)]
pub struct RendererSeite {
    pub voll: Producer<Block>,
    pub leer: Consumer<Block>,
    pub stand: Arc<SchnittStand>,
}

/// Die Seite des Callbacks: volle Blöcke holen, leere zurückgeben.
pub struct SpielerSeite {
    pub voll: Consumer<Block>,
    pub leer: Producer<Block>,
    pub stand: Arc<SchnittStand>,
}

/// Legt den Pool an — die einzige Allokation des ganzen Spielers, beim
/// Aufbau des Streams. Alle Blöcke liegen anfangs im Leer-Ring beim
/// Renderer. Beide Ringe fassen [`BLOECKE`], darum kann kein `push` voll
/// laufen, solange jeder Block genau einmal existiert.
pub fn ringe() -> (RendererSeite, SpielerSeite) {
    let (voll_tx, voll_rx) = RingBuffer::<Block>::new(BLOECKE);
    let (mut leer_tx, leer_rx) = RingBuffer::<Block>::new(BLOECKE);
    for _ in 0..BLOECKE {
        let _ = leer_tx.push(Block::leer());
    }
    let stand = Arc::new(SchnittStand::default());
    // `fetch_min` gegen eine 0 bliebe für immer 0. Der Startwert ist deshalb die
    // Obergrenze und heisst „noch nie nachgesehen".
    stand.vorrat_min.store(u32::MAX, Ordering::Relaxed);
    // Dasselbe für die Kausalkette: „noch nie gemessen" ist keine Null.
    stand.vorlauf_frames.store(i64::MIN, Ordering::Relaxed);
    stand.vorlauf_frames_min.store(i64::MAX, Ordering::Relaxed);
    (
        RendererSeite {
            voll: voll_tx,
            leer: leer_rx,
            stand: Arc::clone(&stand),
        },
        SpielerSeite {
            voll: voll_rx,
            leer: leer_tx,
            stand,
        },
    )
}

/// Der Spieler, wie ihn der Mixer hält.
pub struct Schnittspieler {
    seite: Option<SpielerSeite>,
    /// Der Block, aus dem gerade gelesen wird.
    aktuell: Option<Block>,
    /// Nie fallen gelassen.
    parkplatz: Option<Block>,
    pos: u64,
    laeuft: bool,
    epoche: u32,
    /// Ab hier gelten nur noch Blöcke der aktuellen Epoche.
    epoche_ab: u64,
    huelle: Glaetter,
    master: Glaetter,
    /// Ein Sprung, der wartet, bis die Hülle unten ist (siehe `springe`).
    sprung_ziel: Option<(u64, u32)>,
    /// Die Schleife der Fläche in Frames, `von` einschliesslich, `bis`
    /// ausschliesslich (siehe [`Self::setze_schleife`]).
    schleife: Option<(u64, u64)>,
    unterlauf_lokal: u64,
    /// Anders als `epoche`, die der Spieler nur *kennt*: Diese Zahl rückt erst vor,
    /// wenn ein Frame der neuen Epoche den Spieler wirklich verlässt.
    gespielte_epoche: u32,
    befehl_nummer: u64,
    /// Frames Stille beim Warten auf den ersten Block nach einem Sprung, je Block
    /// veröffentlicht wie `unterlauf_lokal`.
    anfang_lokal: u64,
    /// Teilmenge von `unterlauf_lokal`.
    spaet_lokal: u64,
    /// Wartet der Spieler noch auf den ersten Block dieser Epoche?
    ///
    /// Nach einem Sprung steht `pos` schon auf dem Ziel, der Renderer rechnet aber noch
    /// den Vorlauf. Was in dieser Zeit fehlt, ist kein Loch: Es ist noch nichts fertig,
    /// das da sein muesste.
    wartet_auf_epoche: bool,
    /// Wie lang die Flaeche ist, in Frames — `0` heisst „unbekannt".
    ///
    /// Hinter dem Ende kommt nie wieder ein Block, und das ist richtig so.
    frames: u64,
    /// Der zuletzt gelesene Frame vor Hülle und Master — die Halte-Blende fährt ihn aus, wenn das alte Material
    /// im Auslauf eines Sprungs ausgeht.
    letzter: (f32, f32),
    herkunft_aktiv: bool,
    letzter_ursprung: super::herkunft::FrameHerkunft,
    ausgabe_ursprung: super::herkunft::FrameHerkunft,
    ausgabe_metadaten: Option<super::herkunft::SchnittMetadaten>,
    anfang_lauf: u64,
    ring_leer: bool,
    /// Zähler des Sprungs, je Block veröffentlicht wie `unterlauf_lokal`.
    sprung_lokal: u64,
    neuer_block_lokal: u64,
    ring_leer_lokal: u64,
    im_sprung_lokal: u64,
    halte_lokal: u64,
    klassen_lokal: [u64; ANFANG_KLASSEN],
    /// Ein Block der neuen Epoche in der Hand bleibt dort, wenn der Sprung ausgeführt wird.
    behalte_neuen_block: bool,
    /// Geht das alte Material im Auslauf eines Sprungs aus, klingt der letzte Frame mit derselben Hülle aus
    /// (Halte-Blende), statt dass die Hülle hart auf null fällt.
    halte_blende: bool,
    warte_auf_block: bool,
    /// Ob die Hülle für den wartenden Sprung schon herunterfährt (ihr Ziel steht auf null).
    sprung_faedelt: bool,
    /// Wie viele Frames der wartende Sprung bis jetzt auf den Block seiner Stelle gewartet hat.
    sprung_wartet: u32,

    // ---- Der Wechsel des Stands ohne Positionssprung ist stetig ----
    //
    // Eine Regleränderung an einer Spur (Pegel, Panorama, Stumm, Solo) ist ein neuer Plan ab einer Wechselstelle;
    // ohne Blende wechselte der Spieler dort in einem Sample vom Block des alten Stands auf den des neuen — eine
    // Stufe.
    alt: Option<Block>,
    alt_folge: Option<Block>,
    /// Das Gewicht des Alten: eins beim Wechsel, null am Ende — mit der Zeitkonstante der Hülle.
    blende: Glaetter,
    /// Ob gerade geblendet wird. Ohne Wechsel bleibt es `false`, und kein Sample geht durch eine Rechnung.
    blendet: bool,
    /// Alt minus neu, je Kanal, ungewichtet: solange die zweite Hand die Stelle trägt, in jedem Frame frisch aus
    /// dem alten Material; danach der letzte bekannte Wert, der mit dem Gewicht ausklingt.
    versatz: (f32, f32),
    rest: (f32, f32),
    addiert: (f32, f32),
    fluss: bool,
    // Copy-Felder, keine Aufnahme/Allokation und kein neuer DSP-Zustand im Spieler.
    blendenbeleg_aktiv: bool,
    ausgabe_blendenbeleg: Option<super::blendenbeleg::Frame>,
    blendenbeleg_beginn: u64,
    blendenbeleg_anker: u64,
    blendenbeleg_alt_epoche: u32,
    blendenbeleg_flags: u32,
    #[cfg(test)]
    pub(crate) stufen: [u32; 3],
}

impl std::fmt::Debug for Schnittspieler {
    /// Von Hand, weil der Mixer `Debug` verlangt und die Ringenden von
    /// `rtrb` nichts Lesbares zu sagen haetten: Position, Lauf, Epoche.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Schnittspieler")
            .field("pos", &self.pos)
            .field("laeuft", &self.laeuft)
            .field("epoche", &self.epoche)
            .field("verbunden", &self.seite.is_some())
            .finish()
    }
}

impl Schnittspieler {
    /// Ein Spieler ohne Ringe: ruht, gibt Stille. Der Mixer entsteht so,
    /// damit die vielen Tests, die ihn bauen, keine Ringe brauchen; der
    /// Callback verbindet ihn beim Aufbau ([`Schnittspieler::verbinde`]).
    pub fn stumm(abtastrate: f32) -> Self {
        Self {
            seite: None,
            aktuell: None,
            parkplatz: None,
            pos: 0,
            laeuft: false,
            epoche: 0,
            epoche_ab: 0,
            huelle: Glaetter::neu(abtastrate, TAU_HUELLE_MS, 0.0),
            master: Glaetter::neu(abtastrate, TAU_MASTER_MS, 1.0),
            sprung_ziel: None,
            schleife: None,
            unterlauf_lokal: 0,
            gespielte_epoche: 0,
            befehl_nummer: 0,
            anfang_lokal: 0,
            spaet_lokal: 0,
            wartet_auf_epoche: false,
            frames: 0,
            letzter: (0.0, 0.0),
            herkunft_aktiv: false,
            letzter_ursprung: super::herkunft::FrameHerkunft::Unbekannt,
            ausgabe_ursprung: super::herkunft::FrameHerkunft::Unbekannt,
            ausgabe_metadaten: None,
            anfang_lauf: 0,
            ring_leer: false,
            sprung_lokal: 0,
            neuer_block_lokal: 0,
            ring_leer_lokal: 0,
            im_sprung_lokal: 0,
            halte_lokal: 0,
            klassen_lokal: [0; ANFANG_KLASSEN],
            behalte_neuen_block: true,
            halte_blende: true,
            warte_auf_block: true,
            sprung_faedelt: false,
            sprung_wartet: 0,
            alt: None,
            alt_folge: None,
            blende: Glaetter::neu(abtastrate, TAU_HUELLE_MS, 0.0),
            blendet: false,
            versatz: (0.0, 0.0),
            rest: (0.0, 0.0),
            addiert: (0.0, 0.0),
            fluss: false,
            blendenbeleg_aktiv: false,
            ausgabe_blendenbeleg: None,
            blendenbeleg_beginn: 0,
            blendenbeleg_anker: 0,
            blendenbeleg_alt_epoche: 0,
            blendenbeleg_flags: 0,
            #[cfg(test)]
            stufen: [0; 3],
        }
    }

    /// Ein Spieler mit verbundenen Ringen — für die Tests anderer Module,
    /// die einen Renderer und einen echten Spieler zusammenspannen
    /// (`schnitt_renderer`). Im Betrieb verbindet nur das Audio-Modul, und
    /// nur einmal ([`Self::verbinde`]).
    #[cfg(test)]
    pub(crate) fn mit_seite(abtastrate: f32, seite: SpielerSeite) -> Self {
        let mut spieler = Self::stumm(abtastrate);
        spieler.verbinde(seite);
        spieler
    }

    /// Nur aus dem Audio-Modul und nur einmal: Ein zweiter Aufruf liesse
    /// die alte Seite samt ihren Blöcken fallen.
    pub(super) fn verbinde(&mut self, seite: SpielerSeite) {
        debug_assert!(self.seite.is_none(), "Schnitt-Ringe zweimal verbunden");
        if self.seite.is_none() {
            self.seite = Some(seite);
        }
        self.waehle_sprungweg();
    }

    /// Welche der drei Regeln am Sprung gelten: im Betrieb alle. Nur im stummen Prüfbetrieb schaltet
    /// `HADES_PRUEF_SPRUNG_ALT` sie ab. Einmal beim Aufbau des Streams gelesen, nie im Callback.
    fn waehle_sprungweg(&mut self) {
        if crate::ressourcen::pruefschalter::wert("HADES_PRUEF_SPRUNG_ALT").is_some() {
            self.behalte_neuen_block = false;
            self.halte_blende = false;
            self.warte_auf_block = false;
        }
    }

    /// Ob gerade nichts zu tun ist — wie `Testton::ruht`: nicht am Laufen,
    /// die Hülle bei null, und kein Block in der Hand. Ein Block in der
    /// Hand hiesse, dass die Abkürzung `alles_ruht` ihn nie zurückgäbe.
    pub fn ruht(&self) -> bool {
        !self.laeuft
            && self.huelle.ruht()
            && self.huelle.wert() == 0.0
            && self.aktuell.is_none()
            && self.alt.is_none()
            && self.alt_folge.is_none()
            && self.parkplatz.is_none()
            && self.sprung_ziel.is_none()
    }

    pub fn play(&mut self, an: bool) {
        self.laeuft = an;
        // Ein Play beim Scrubben darf einen bereits ausblendenden Sprung nicht aufhalten.
        // Vor seiner Bereitschaft spielt die alte Stelle weiter; nach Beginn der Ausblendung
        // bleibt deren Ziel null, bis springe_jetzt den neuen Abschnitt einblendet.
        let ausblendender_sprung = self.sprung_ziel.is_some() && self.sprung_faedelt;
        self.huelle.setze_ziel(if an && !ausblendender_sprung {
            1.0
        } else {
            0.0
        });
        if let Some(s) = &self.seite {
            s.stand.laeuft.store(an, Ordering::Relaxed);
        }
    }

    pub fn setze_master_db(&mut self, db: f32) {
        self.master.setze_ziel(db_zu_linear(db));
    }

    /// Setzt die Schleife: `von` einschliesslich, `bis` ausschliesslich, in
    /// Frames. `bis <= von` schaltet sie ab — ein Bereich ohne Länge hiesse
    /// im Callback eine Naht je Frame.
    ///
    /// Der Spieler wartet nicht auf den Steuerpfad.
    pub fn setze_schleife(&mut self, von: u64, bis: u64) {
        if bis <= von {
            self.schleife = None;
            return;
        }
        self.schleife = Some((von, bis));
        if self.pos >= bis {
            // Ein Sprung des Steuerpfads, der gleich danach kommt, überschreibt dieses Ziel
            // samt seiner neuen Epoche.
            self.springe(von, self.epoche);
        }
    }

    pub fn schleife_aus(&mut self) {
        self.schleife = None;
    }

    /// Sagt dem Spieler, wie lang die Flaeche ist.
    ///
    /// Nur fuer die Zaehlung, nicht fuer die Wiedergabe. Der Spieler hoert ohnehin
    /// auf, wenn keine Bloecke mehr kommen; diese Zahl unterscheidet nur „hinter dem
    /// Ende" von „der Renderer haengt".
    pub fn setze_frames(&mut self, frames: u64) {
        self.frames = frames;
    }

    /// Springt: neue Position, neue Epoche — aber nicht mitten im Ton.
    ///
    /// Läuft gerade etwas, wird erst die Hülle heruntergefahren (5 ms) und der Sprung
    /// ausgeführt, sobald sie unten ist ([`Self::naechstes`]); dann fährt sie wieder
    /// hoch. Ein Sprung in einem Sample wäre eine Vollausschlag-Stufe — genau der
    /// Knack, den die Hülle verhindern soll.
    pub fn springe(&mut self, ziel: u64, epoche: u32) {
        if self.huelle.wert() == 0.0 {
            self.springe_jetzt(ziel, epoche);
            return;
        }
        // Der erste Sprung eines Auslaufs fängt an zu zählen; einer, der einen wartenden ersetzt, zählt weiter — ein
        // Sturm von Sprüngen schiebt die Hülle nicht beliebig lange hinaus.
        if self.sprung_ziel.is_none() {
            self.sprung_faedelt = false;
            self.sprung_wartet = 0;
        }
        self.sprung_ziel = Some((ziel, epoche));
        // Der Weg des Decks: Die Hülle fährt nicht beim Befehl, sondern wenn der Block der neuen Stelle da ist
        // (`naechstes`); fährt sie schon, fährt sie weiter.
        if !self.warte_auf_block || self.sprung_faedelt {
            self.sprung_faedelt = true;
            self.huelle.setze_ziel(0.0);
        }
    }

    #[inline]
    fn springe_jetzt(&mut self, ziel: u64, epoche: u32) {
        // Ein Sprung, der ausgeführt wird, während der vorige noch auf seinen ersten Block wartete (die Hülle steht
        // auf null, also springt `springe` sofort), schliesst dessen Wartezeit ab: Jeder Sprung zählt eine Klasse.
        if self.wartet_auf_epoche {
            self.schliesse_wartezeit();
        }
        // Ein Sprung hat seine eigene Blende, die Hülle: Eine Blende des Stands endet hier — die Hülle steht auf
        // null, es klingt nichts, was abreissen könnte —, und der Wechsel der Epoche am Ziel ist keiner an
        // laufendem Ton.
        self.stufe_abbrechen();
        let alte_epoche = self.epoche;
        self.pos = ziel;
        self.epoche = epoche;
        self.epoche_ab = ziel;
        self.sprung_ziel = None;
        self.sprung_faedelt = false;
        self.sprung_wartet = 0;
        // Ab hier wartet er auf den ersten Block der neuen Epoche.
        self.wartet_auf_epoche = true;
        self.anfang_lauf = 0;
        self.sprung_lokal += 1;
        // Hält die Hand schon einen Block der neuen Epoche, bleibt er liegen: Der Renderer
        // legt ihn nicht noch einmal ab.
        let neuer_in_hand = self
            .aktuell
            .as_ref()
            .is_some_and(|b| b.epoche >= epoche && b.epoche > alte_epoche);
        if neuer_in_hand {
            self.neuer_block_lokal += 1;
        }
        if !neuer_in_hand || !self.behalte_neuen_block {
            self.gib_aktuellen_zurueck();
        }
        if self.laeuft {
            self.huelle.setze_ziel(1.0);
        }
        self.melde();
    }

    /// Hat der Renderer den ersten Block der Epoche `epoche` (oder einer neueren) schon in den Ring gelegt? Er
    /// veröffentlicht `epoche_vorbereitet` nach dem Ablegen, mit Release (`schnitt_renderer::veroeffentliche_block`);
    /// hier Acquire — wer die Zahl sieht, sieht den Block. Ohne Ringe (ein Spieler ohne Renderer): nein.
    #[inline]
    fn block_ist_da(&self, epoche: u32) -> bool {
        self.seite
            .as_ref()
            .is_some_and(|s| s.stand.epoche_vorbereitet.load(Ordering::Acquire) >= epoche)
    }

    /// Schliesst die Wartezeit des letzten Sprungs ab: eine Klasse je Sprung ([`ANFANG_KLASSEN_GRENZEN`]).
    #[inline]
    fn schliesse_wartezeit(&mut self) {
        let klasse = anfang_klasse(self.anfang_lauf);
        if let Some(zaehler) = self.klassen_lokal.get_mut(klasse) {
            *zaehler += 1;
        }
        self.anfang_lauf = 0;
    }

    /// Eine Änderung ohne Sprung: Ab `ab` gilt nur noch die neue Epoche.
    /// Blöcke der alten Epoche vor `ab` spielen zu Ende — sie sind
    /// noch richtig.
    ///
    /// Ein wartender Sprung fällt dabei.
    pub fn epoche(&mut self, epoche: u32, ab: u64) {
        if self.sprung_ziel.take().is_some() && self.laeuft {
            self.huelle.setze_ziel(1.0);
        }
        self.sprung_faedelt = false;
        self.epoche = epoche;
        self.epoche_ab = ab;
        // Hier nicht warten. Eine Aenderung ohne Sprung laesst die
        // Bloecke vor `ab` zu Ende spielen - es liegt also etwas im Ring,
        // und ein Loch waere hier ein echtes.
    }

    pub(crate) fn aktiviere_herkunft(&mut self) {
        self.herkunft_aktiv = true;
    }

    pub(crate) fn aktiviere_blendenbeleg(&mut self) {
        self.blendenbeleg_aktiv = true;
    }

    #[inline]
    pub(super) fn ausgabe_blendenbeleg(&self) -> Option<super::blendenbeleg::Frame> {
        if !self.blendenbeleg_aktiv {
            return None;
        }
        if self.ausgabe_ursprung == super::herkunft::FrameHerkunft::Stille {
            return Some(super::blendenbeleg::Frame::stille());
        }
        self.ausgabe_blendenbeleg
    }

    // Nur der wirklich zurueckgegebene normale Frame. Retry/Halt/fehlende
    // Informationen bleiben bewusst None; die Zusatzspur zaehlt Unknown.
    fn merke_blendenbeleg(&mut self, versuch: usize) {
        use super::blendenbeleg::{Art, BlendMetadaten, Frame};
        if !self.blendenbeleg_aktiv || versuch != 0 {
            return;
        }
        let Some(schnitt) = self.ausgabe_metadaten else {
            return;
        };
        let Some(frame) = self.pos.checked_sub(1) else {
            return;
        };
        let alt = self.alt.as_ref().and_then(|b| {
            let offset = frame.checked_sub(b.ab)?.checked_mul(2)?;
            let i = usize::try_from(offset).ok()?;
            b.daten.get(i..i.checked_add(2)?)?;
            Some((b.epoche, frame))
        });
        let art = if !self.blendet {
            Art::Rein
        } else if alt.is_some() {
            Art::Material
        } else {
            Art::Versatz
        };
        let (alt_epoche, alt_frame) = if art == Art::Material {
            alt.unwrap_or((0, 0))
        } else if art == Art::Versatz {
            (self.blendenbeleg_alt_epoche, 0)
        } else {
            (0, 0)
        };
        let mit_blende = matches!(art, Art::Material | Art::Versatz);
        self.ausgabe_blendenbeleg = Some(Frame {
            schnitt: Some(schnitt),
            blende: BlendMetadaten {
                neu_frame: frame,
                alt_frame,
                beginn_frame: self.blendenbeleg_beginn,
                anker_neu_frame: self.blendenbeleg_anker,
                neu_epoche: self.gespielte_epoche,
                alt_epoche,
                art,
                flags: self.blendenbeleg_flags,
                glaetter: if mit_blende {
                    self.blende.beleg_bits()
                } else {
                    [0; 3]
                },
                rest: if mit_blende {
                    [self.rest.0.to_bits(), self.rest.1.to_bits()]
                } else {
                    [0; 2]
                },
                // Material wird unabhaengig aus beiden Renderreferenzen berechnet;
                // nur der gehaltene Versatz braucht seine tatsaechlichen Bits.
                versatz: if art == Art::Versatz {
                    [self.versatz.0.to_bits(), self.versatz.1.to_bits()]
                } else {
                    [0; 2]
                },
            },
        });
    }

    pub(crate) fn ausgabe_herkunft(&self) -> super::herkunft::FrameHerkunft {
        self.ausgabe_ursprung
    }

    pub(crate) fn ausgabe_metadaten(&self) -> Option<super::herkunft::SchnittMetadaten> {
        self.ausgabe_metadaten
    }

    fn merke_ausgabe_metadaten(&mut self) {
        let (sprung_frame, sprung_epoche) = self.sprung_ziel.unwrap_or((0, 0));
        self.ausgabe_metadaten = Some(super::herkunft::SchnittMetadaten {
            befehl_nummer: self.befehl_nummer,
            wechsel_ab: self.epoche_ab,
            sprung_frame,
            soll_epoche: self.epoche,
            sprung_epoche,
            huelle: self.huelle.beleg_bits(),
            master: self.master.beleg_bits(),
            sprung_aktiv: self.sprung_ziel.is_some(),
            sprung_faedelt: self.sprung_faedelt,
            wartet_auf_epoche: self.wartet_auf_epoche,
            laeuft: self.laeuft,
        });
    }

    /// Ein Frame Stereo. Wird je Frame vom Mixer gerufen; Ringzugriffe
    /// passieren nur an Blockgrenzen.
    ///
    /// Im Unterlauf fällt die Hülle auf null, damit der erste Ton danach wieder
    /// hochgefahren wird statt mit vollem Pegel in eine Wellenform zu treten — und
    /// damit eine Aufblendung nach einem Sprung nicht über der Stille des Unterlaufs
    /// verpufft.
    #[inline]
    pub fn naechstes(&mut self) -> (f32, f32) {
        if self.blendenbeleg_aktiv {
            self.ausgabe_blendenbeleg = None;
            self.blendenbeleg_flags = 0;
        }
        if self.herkunft_aktiv {
            self.ausgabe_ursprung = super::herkunft::FrameHerkunft::Unbekannt;
            self.ausgabe_metadaten = None;
        }
        self.parkplatz_leeren();
        // Das Einrasten auf null geschieht erst in huelle.naechstes(). Ist das Ziel-PCM
        // schon veröffentlicht, wird es im selben Ausgabe-Frame nach dem Sprung gelesen.
        for versuch in 0..2 {
            // Ein wartender Sprung geht, sobald die Hülle unten ist.
            if let Some((ziel, epoche)) = self.sprung_ziel
                && self.huelle.wert() == 0.0
            {
                self.springe_jetzt(ziel, epoche);
            }
            // Der Weg des Decks: Der wartende Sprung lässt die Hülle erst fahren, wenn der Renderer den ersten Block
            // der neuen Stelle veröffentlicht hat. Höchstens `SPRUNG_WARTE_MAX_FRAMES`; hinter dem Ende der Fläche kommt
            // nie ein Block, dort fährt sie sofort.
            if let Some((ziel, epoche)) = self.sprung_ziel
                && !self.sprung_faedelt
            {
                self.sprung_wartet = self.sprung_wartet.saturating_add(1);
                if self.sprung_wartet >= SPRUNG_WARTE_MAX_FRAMES
                    || (self.frames > 0 && ziel >= self.frames)
                    || self.block_ist_da(epoche)
                {
                    self.sprung_faedelt = true;
                    self.huelle.setze_ziel(0.0);
                }
            }
            // Angehalten und ausgeklungen: nichts holen, nichts bewegen.
            if !self.laeuft && self.huelle.wert() == 0.0 && self.sprung_ziel.is_none() {
                self.gib_aktuellen_zurueck();
                self.stufe_abbrechen();
                self.raeume_veraltete();
                if self.herkunft_aktiv {
                    self.ausgabe_ursprung = super::herkunft::FrameHerkunft::Stille;
                }
                return (0.0, 0.0);
            }
            // Die Naht der Schleife — ohne Hülle und ohne neue Epoche. Der Renderer legt
            // hinter dem Block, der bei `bis` endet, schon die Blöcke ab `von` in den Ring;
            // der Kopf setzt nur seine Position zurück und liest weiter.
            if let Some((von, bis)) = self.schleife
                && self.sprung_ziel.is_none()
                && self.pos >= bis
            {
                self.wickle(von);
            }
            let epoche_vor = self.gespielte_epoche;
            let Some((l, r)) = self.lies_frame() else {
                // Kein Frame: Eine Blende des Stands endet hier, und die zweite Hand geht zurück. Was folgt, ist die
                // Halte-Blende.
                self.stufe_abbrechen();
                // Stille, die Position bleibt stehen — aber nicht jede
                // Stille ist ein Loch.
                //
                // Ein Unterlauf heisst: Der Renderer ist waehrend der Wiedergabe nicht hinterhergekommen, zwischen zwei
                // Bloecken, die es beide geben muesste.
                if self.sprung_ziel.is_some() && self.halte_blende {
                    self.sprung_faedelt = true;
                    self.huelle.setze_ziel(0.0);
                    let h = self.huelle.naechstes();
                    if versuch == 0
                        && h == 0.0
                        && self.laeuft
                        && self
                            .sprung_ziel
                            .is_some_and(|(_, epoche)| self.block_ist_da(epoche))
                    {
                        continue;
                    }
                    let m = self.master.naechstes();
                    self.halte_lokal += 1;
                    if self.herkunft_aktiv {
                        self.ausgabe_ursprung = self.letzter_ursprung.als_halt();
                        self.merke_ausgabe_metadaten();
                    }
                    return (self.letzter.0 * h * m, self.letzter.1 * h * m);
                }
                let hinter_dem_ende = self.frames > 0 && self.pos >= self.frames;
                // Drei Sorten Stille, getrennt gezählt. Eine Null im Unterlauf-Zähler belegt
                // keine lückenlose Benutzeraktion.
                if !hinter_dem_ende {
                    if self.wartet_auf_epoche {
                        self.anfang_lokal += 1;
                        self.anfang_lauf += 1;
                    } else {
                        self.unterlauf_lokal += 1;
                        // Woher das Loch kommt: Teilmengen von `unterlauf`, siehe `SchnittStand`.
                        if self.ring_leer {
                            self.ring_leer_lokal += 1;
                        }
                        if self.sprung_ziel.is_some() {
                            self.im_sprung_lokal += 1;
                        }
                        if self.pos >= self.epoche_ab && self.gespielte_epoche != self.epoche {
                            self.spaet_lokal += 1;
                        }
                    }
                }
                self.huelle.setze_sofort(0.0);
                if self.laeuft && self.sprung_ziel.is_none() {
                    self.huelle.setze_ziel(1.0);
                }
                if self.herkunft_aktiv && hinter_dem_ende {
                    self.ausgabe_ursprung = super::herkunft::FrameHerkunft::Stille;
                }
                return (0.0, 0.0);
            };
            // Der erste Frame der Epoche ist da: Ab jetzt waere ein Loch eines.
            if self.wartet_auf_epoche {
                self.wartet_auf_epoche = false;
                self.schliesse_wartezeit();
            }
            // Der Wechsel des Stands ohne Positionssprung. Ohne Wechsel sind es zwei Vergleiche, und `l` und `r`
            // bleiben, wie der Block sie trägt — kein Bit geht durch eine Rechnung.
            if self.fluss && self.gespielte_epoche != epoche_vor {
                self.beginne_blende(epoche_vor);
            }
            let (l, r, gemischt) = if self.blendet {
                self.blende_frame(l, r)
            } else {
                (l, r, false)
            };
            // Für die Halte-Blende: der Frame vor Hülle und Master (zwei Stores, nur hier) — so, wie er ausgegeben
            // wird, also samt dem, was eine Blende des Stands gerade trägt.
            self.letzter = (l, r);
            if self.herkunft_aktiv {
                // Ein Frame, auf dem altes Material liegt, ist kein reiner Quellframe mehr: Seine Herkunft ist
                // unbekannt, und der Beleg rechnet ihn nicht aus Hülle und Master nach.
                self.letzter_ursprung = if gemischt {
                    super::herkunft::FrameHerkunft::Unbekannt
                } else {
                    super::herkunft::FrameHerkunft::Schnitt {
                        epoche: self.gespielte_epoche,
                        frame: self.pos,
                    }
                };
            }
            let h = self.huelle.naechstes();
            if versuch == 0
                && h == 0.0
                && self.laeuft
                && self
                    .sprung_ziel
                    .is_some_and(|(_, epoche)| self.block_ist_da(epoche))
            {
                continue;
            }
            let m = self.master.naechstes();
            self.pos += 1;
            self.fluss = true;
            if self.herkunft_aktiv {
                self.ausgabe_ursprung = self.letzter_ursprung;
                self.merke_ausgabe_metadaten();
                if self.blendenbeleg_aktiv {
                    self.merke_blendenbeleg(versuch);
                }
            }
            return (l * h * m, r * h * m);
        }
        (0.0, 0.0)
    }

    /// Beginnt die Blende an einem Wechsel des Stands. Drei Fälle, in dieser Reihenfolge:
    ///
    /// 1. Die zweite Hand trägt die Stelle: Der Versatz wird in jedem Frame frisch aus dem alten Material
    ///    genommen ([`Self::blende_frame`]).
    /// 2. Der neue Block trägt den Frame davor: Der Versatz ist der letzte ausgegebene Frame minus dem
    ///    neuen an derselben Stelle und klingt aus.
    /// 3. Weder noch: Der Wechsel bleibt hart.
    #[inline]
    fn beginne_blende(&mut self, epoche_vor: u32) {
        let rest = if self.blendet {
            self.addiert
        } else {
            (0.0, 0.0)
        };
        let pos = self.pos;
        if self
            .alt
            .as_ref()
            .is_some_and(|b| b.epoche == epoche_vor && b.ab <= pos && pos < b.bis())
        {
            self.rest = rest;
            #[cfg(test)]
            {
                self.stufen[0] += 1;
            }
        } else {
            // Die zweite Hand trägt die Stelle nicht (sie hielte den Block einer früheren Blende): zurück damit.
            self.gib_alt_zurueck();
            let davor = self.aktuell.as_ref().and_then(|b| {
                if b.ab < pos {
                    let i = (pos - 1 - b.ab) as usize * 2;
                    Some((*b.daten.get(i)?, *b.daten.get(i + 1)?))
                } else {
                    None
                }
            });
            let Some((nl, nr)) = davor else {
                if self.blendenbeleg_aktiv {
                    self.blendenbeleg_flags |= super::blendenbeleg::HARTER_ANLASS;
                }
                // Fall 3: Der Wechsel bleibt hart; eine laufende Blende klingt weiter aus.
                #[cfg(test)]
                {
                    self.stufen[2] += 1;
                }
                return;
            };
            // `letzter` ist der zuletzt ausgegebene Frame.
            self.versatz = (self.letzter.0 - nl, self.letzter.1 - nr);
            self.rest = (0.0, 0.0);
            #[cfg(test)]
            {
                self.stufen[1] += 1;
            }
        }
        self.blende.setze_sofort(1.0);
        self.blende.setze_ziel(0.0);
        self.blendet = true;
        if self.blendenbeleg_aktiv {
            self.blendenbeleg_beginn = pos;
            self.blendenbeleg_anker = pos.saturating_sub(1);
            self.blendenbeleg_alt_epoche = epoche_vor;
            self.blendenbeleg_flags |= super::blendenbeleg::NEUSTART;
        }
    }

    /// Ein Frame der Blende: legt den ausklingenden Versatz auf das neue Material.
    ///
    /// Wo alt und neu gleich sind, wird nicht gerechnet: Ist der Versatz eines Kanals null, bleibt dessen Sample
    /// das des Blocks, Bit für Bit. Ein Versatz, der nicht endlich ist (ein Block mit `NaN`), zählt als null.
    #[inline]
    fn blende_frame(&mut self, l: f32, r: f32) -> (f32, f32, bool) {
        let pos = self.pos;
        // Trägt die zweite Hand die Stelle nicht mehr, rückt der Folgeblock des alten
        // Stands nach. Gibt es keinen, bleibt die Hand leer.
        if self
            .alt
            .as_ref()
            .is_some_and(|b| !(b.ab <= pos && pos < b.bis()))
        {
            let folge = self.alt_folge.take();
            if let Some(ausgedient) = std::mem::replace(&mut self.alt, folge) {
                self.gib_zurueck(ausgedient);
            }
        }
        // Altes Material, solange die zweite Hand die Stelle trägt.
        if let Some(b) = &self.alt
            && b.ab <= pos
            && pos < b.bis()
        {
            let i = (pos - b.ab) as usize * 2;
            if let (Some(&al), Some(&ar)) = (b.daten.get(i), b.daten.get(i + 1)) {
                self.versatz = ((al - l) + self.rest.0, (ar - r) + self.rest.1);
            }
        }
        let g = self.blende.naechstes();
        if g == 0.0 {
            // Eingerastet: Die Blende ist zu Ende, das neue Material steht allein.
            self.beende_blende();
            return (l, r, false);
        }
        let dl = self.versatz.0 * g;
        let dr = self.versatz.1 * g;
        let dl = if dl.is_finite() { dl } else { 0.0 };
        let dr = if dr.is_finite() { dr } else { 0.0 };
        self.addiert = (dl, dr);
        (
            if dl != 0.0 { l + dl } else { l },
            if dr != 0.0 { r + dr } else { r },
            dl != 0.0 || dr != 0.0,
        )
    }

    /// Der Ton reisst ab (Stand, Unterlauf, Sprung): Eine Blende des Stands endet, und was als Nächstes klingt, hat
    /// kein „bis eben“ mehr.
    #[inline]
    fn stufe_abbrechen(&mut self) {
        self.fluss = false;
        self.beende_blende();
    }

    /// Beendet eine Blende des Stands und gibt die zweite Hand zurück. Ohne Blende und ohne Block in der zweiten
    /// Hand zwei Vergleiche.
    #[inline]
    fn beende_blende(&mut self) {
        if self.blendet {
            self.blendet = false;
            self.versatz = (0.0, 0.0);
            self.rest = (0.0, 0.0);
            self.addiert = (0.0, 0.0);
        }
        self.gib_alt_zurueck();
    }

    /// Gibt den Block der zweiten Hand und seinen Folgeblock zurück — derselbe Weg wie der der ersten, nie ein `drop`.
    #[inline]
    fn gib_alt_zurueck(&mut self) {
        if let Some(b) = self.alt.take() {
            self.gib_zurueck(b);
        }
        if let Some(b) = self.alt_folge.take() {
            self.gib_zurueck(b);
        }
    }

    // Vergleichsfassung des Spielers, nur zur PCM-Kontrolle.
    #[cfg(test)]
    #[inline]
    fn naechstes_alt_huellende(&mut self) -> (f32, f32) {
        self.parkplatz_leeren();
        // Ein wartender Sprung geht, sobald die Hülle unten ist.
        if let Some((ziel, epoche)) = self.sprung_ziel
            && self.huelle.wert() == 0.0
        {
            self.springe_jetzt(ziel, epoche);
        }
        // Der Weg des Decks: Der wartende Sprung lässt die Hülle erst fahren, wenn der Renderer den ersten Block
        // der neuen Stelle veröffentlicht hat. Höchstens `SPRUNG_WARTE_MAX_FRAMES`; hinter dem Ende der Fläche kommt
        // nie ein Block, dort fährt sie sofort.
        if let Some((ziel, epoche)) = self.sprung_ziel
            && !self.sprung_faedelt
        {
            self.sprung_wartet = self.sprung_wartet.saturating_add(1);
            if self.sprung_wartet >= SPRUNG_WARTE_MAX_FRAMES
                || (self.frames > 0 && ziel >= self.frames)
                || self.block_ist_da(epoche)
            {
                self.sprung_faedelt = true;
                self.huelle.setze_ziel(0.0);
            }
        }
        // Angehalten und ausgeklungen: nichts holen, nichts bewegen.
        if !self.laeuft && self.huelle.wert() == 0.0 && self.sprung_ziel.is_none() {
            self.gib_aktuellen_zurueck();
            self.raeume_veraltete();
            return (0.0, 0.0);
        }
        // Die Naht der Schleife — ohne Hülle und ohne neue Epoche. Der Renderer legt
        // hinter dem Block, der bei `bis` endet, schon die Blöcke ab `von` in den Ring;
        // der Kopf setzt nur seine Position zurück und liest weiter.
        if let Some((von, bis)) = self.schleife
            && self.sprung_ziel.is_none()
            && self.pos >= bis
        {
            self.wickle(von);
        }
        let Some((l, r)) = self.lies_frame() else {
            // Stille, die Position bleibt stehen — aber nicht jede
            // Stille ist ein Loch.
            //
            // Ein Unterlauf heisst: Der Renderer ist waehrend der Wiedergabe nicht hinterhergekommen, zwischen zwei
            // Bloecken, die es beide geben muesste.
            if self.sprung_ziel.is_some() && self.halte_blende {
                self.sprung_faedelt = true;
                self.huelle.setze_ziel(0.0);
                let h = self.huelle.naechstes();
                let m = self.master.naechstes();
                self.halte_lokal += 1;
                return (self.letzter.0 * h * m, self.letzter.1 * h * m);
            }
            let hinter_dem_ende = self.frames > 0 && self.pos >= self.frames;
            // Drei Sorten Stille, getrennt gezählt. Eine Null im Unterlauf-Zähler belegt
            // keine lückenlose Benutzeraktion.
            if !hinter_dem_ende {
                if self.wartet_auf_epoche {
                    self.anfang_lokal += 1;
                    self.anfang_lauf += 1;
                } else {
                    self.unterlauf_lokal += 1;
                    // Woher das Loch kommt: Teilmengen von `unterlauf`, siehe `SchnittStand`.
                    if self.ring_leer {
                        self.ring_leer_lokal += 1;
                    }
                    if self.sprung_ziel.is_some() {
                        self.im_sprung_lokal += 1;
                    }
                    if self.pos >= self.epoche_ab && self.gespielte_epoche != self.epoche {
                        self.spaet_lokal += 1;
                    }
                }
            }
            self.huelle.setze_sofort(0.0);
            if self.laeuft && self.sprung_ziel.is_none() {
                self.huelle.setze_ziel(1.0);
            }
            return (0.0, 0.0);
        };
        // Der erste Frame der Epoche ist da: Ab jetzt waere ein Loch eines.
        if self.wartet_auf_epoche {
            self.wartet_auf_epoche = false;
            self.schliesse_wartezeit();
        }
        // Für die Halte-Blende: der Frame vor Hülle und Master (zwei Stores, nur hier).
        self.letzter = (l, r);
        let h = self.huelle.naechstes();
        let m = self.master.naechstes();
        self.pos += 1;
        (l * h * m, r * h * m)
    }

    #[cfg(test)]
    #[inline]
    fn naechstes_vor_0574(&mut self) -> (f32, f32) {
        if self.herkunft_aktiv {
            self.ausgabe_ursprung = super::herkunft::FrameHerkunft::Unbekannt;
            self.ausgabe_metadaten = None;
        }
        self.parkplatz_leeren();
        for versuch in 0..2 {
            if let Some((ziel, epoche)) = self.sprung_ziel
                && self.huelle.wert() == 0.0
            {
                self.springe_jetzt(ziel, epoche);
            }
            if let Some((ziel, epoche)) = self.sprung_ziel
                && !self.sprung_faedelt
            {
                self.sprung_wartet = self.sprung_wartet.saturating_add(1);
                if self.sprung_wartet >= SPRUNG_WARTE_MAX_FRAMES
                    || (self.frames > 0 && ziel >= self.frames)
                    || self.block_ist_da(epoche)
                {
                    self.sprung_faedelt = true;
                    self.huelle.setze_ziel(0.0);
                }
            }
            if !self.laeuft && self.huelle.wert() == 0.0 && self.sprung_ziel.is_none() {
                self.gib_aktuellen_zurueck();
                self.raeume_veraltete();
                if self.herkunft_aktiv {
                    self.ausgabe_ursprung = super::herkunft::FrameHerkunft::Stille;
                }
                return (0.0, 0.0);
            }
            if let Some((von, bis)) = self.schleife
                && self.sprung_ziel.is_none()
                && self.pos >= bis
            {
                self.wickle(von);
            }
            let Some((l, r)) = self.lies_frame() else {
                if self.sprung_ziel.is_some() && self.halte_blende {
                    self.sprung_faedelt = true;
                    self.huelle.setze_ziel(0.0);
                    let h = self.huelle.naechstes();
                    if versuch == 0
                        && h == 0.0
                        && self.laeuft
                        && self
                            .sprung_ziel
                            .is_some_and(|(_, epoche)| self.block_ist_da(epoche))
                    {
                        continue;
                    }
                    let m = self.master.naechstes();
                    self.halte_lokal += 1;
                    if self.herkunft_aktiv {
                        self.ausgabe_ursprung = self.letzter_ursprung.als_halt();
                        self.merke_ausgabe_metadaten();
                    }
                    return (self.letzter.0 * h * m, self.letzter.1 * h * m);
                }
                let hinter_dem_ende = self.frames > 0 && self.pos >= self.frames;
                if !hinter_dem_ende {
                    if self.wartet_auf_epoche {
                        self.anfang_lokal += 1;
                        self.anfang_lauf += 1;
                    } else {
                        self.unterlauf_lokal += 1;
                        if self.ring_leer {
                            self.ring_leer_lokal += 1;
                        }
                        if self.sprung_ziel.is_some() {
                            self.im_sprung_lokal += 1;
                        }
                        if self.pos >= self.epoche_ab && self.gespielte_epoche != self.epoche {
                            self.spaet_lokal += 1;
                        }
                    }
                }
                self.huelle.setze_sofort(0.0);
                if self.laeuft && self.sprung_ziel.is_none() {
                    self.huelle.setze_ziel(1.0);
                }
                if self.herkunft_aktiv && hinter_dem_ende {
                    self.ausgabe_ursprung = super::herkunft::FrameHerkunft::Stille;
                }
                return (0.0, 0.0);
            };
            if self.wartet_auf_epoche {
                self.wartet_auf_epoche = false;
                self.schliesse_wartezeit();
            }
            self.letzter = (l, r);
            if self.herkunft_aktiv {
                self.letzter_ursprung = super::herkunft::FrameHerkunft::Schnitt {
                    epoche: self.gespielte_epoche,
                    frame: self.pos,
                };
            }
            let h = self.huelle.naechstes();
            if versuch == 0
                && h == 0.0
                && self.laeuft
                && self
                    .sprung_ziel
                    .is_some_and(|(_, epoche)| self.block_ist_da(epoche))
            {
                continue;
            }
            let m = self.master.naechstes();
            self.pos += 1;
            if self.herkunft_aktiv {
                self.ausgabe_ursprung = self.letzter_ursprung;
                self.merke_ausgabe_metadaten();
            }
            return (l * h * m, r * h * m);
        }
        (0.0, 0.0)
    }

    /// Der Rücksprung an der Naht: Position auf `von`, der Block in der Hand
    /// zurück, und `epoche_ab` mit.
    ///
    /// Ohne die letzte Zeile lebten alte Blöcke wieder auf: `passt()` lässt eine ältere
    /// Epoche gelten, solange `pos < epoche_ab` — und nach einem Rücksprung ist die
    /// Position wieder klein. Der Kopf läse dann Material aus einem Plan, den der
    /// Renderer längst verlassen hat.
    #[inline]
    fn wickle(&mut self, von: u64) {
        self.pos = von;
        self.epoche_ab = von;
        self.gib_aktuellen_zurueck();
        // Die Naht ist ein Positionssprung ohne Hülle: Der Ton hinter ihr schliesst nicht an den davor an.
        self.fluss = false;
    }

    /// Callback-lokal; keine Freigabe, Allokation oder Steuerung über Telemetrie.
    pub(super) fn markiere_befehl(&mut self, nummer: u64) {
        self.befehl_nummer = self.befehl_nummer.max(nummer);
    }

    /// Schreibt die Meldewerte — einmal je Callback-Block reicht.
    pub fn melde(&mut self) {
        if let Some(s) = &self.seite {
            s.stand.pos.store(self.pos, Ordering::Relaxed);
            s.stand.epoche.store(self.epoche, Ordering::Relaxed);
            // Ein `slots()` ist ein Atomic-Load — im Callback erlaubt, und einmal je Block,
            // nicht je Frame.
            let vorrat = s.voll.slots().min(u32::MAX as usize) as u32;
            s.stand.vorrat_min.fetch_min(vorrat, Ordering::Relaxed);
            if self.unterlauf_lokal > 0 {
                s.stand
                    .unterlauf
                    .fetch_add(self.unterlauf_lokal, Ordering::Relaxed);
                self.unterlauf_lokal = 0;
            }
            // Die Kausalkette: Atomics, nur hier und nur je Block.
            s.stand
                .epoche_gespielt
                .store(self.gespielte_epoche, Ordering::Relaxed);
            if self.anfang_lokal > 0 {
                s.stand
                    .unterlauf_anfang
                    .fetch_add(self.anfang_lokal, Ordering::Relaxed);
                self.anfang_lokal = 0;
            }
            if self.spaet_lokal > 0 {
                // Release, und das ist der Vertrag mit dem Statusbericht: `spaet` ist eine
                // Teilmenge von `unterlauf`, und der Bericht lädt es mit Acquire vor `unterlauf`.
                // Wer die neue Zahl sieht, sieht dann auch den Unterlauf, der ihr vorausging.
                s.stand
                    .unterlauf_spaet
                    .fetch_add(self.spaet_lokal, Ordering::Release);
                self.spaet_lokal = 0;
            }
            // Der Sprung am Spieler: Atomics nur hier und nur je Block, jeder nur bei Bedarf.
            if self.sprung_lokal > 0 {
                s.stand
                    .sprung_ausgefuehrt
                    .fetch_add(self.sprung_lokal, Ordering::Relaxed);
                self.sprung_lokal = 0;
            }
            if self.neuer_block_lokal > 0 {
                s.stand
                    .sprung_neuer_block_in_hand
                    .fetch_add(self.neuer_block_lokal, Ordering::Relaxed);
                self.neuer_block_lokal = 0;
            }
            if self.ring_leer_lokal > 0 {
                s.stand
                    .unterlauf_ring_leer
                    .fetch_add(self.ring_leer_lokal, Ordering::Relaxed);
                self.ring_leer_lokal = 0;
            }
            if self.im_sprung_lokal > 0 {
                s.stand
                    .unterlauf_im_sprung
                    .fetch_add(self.im_sprung_lokal, Ordering::Relaxed);
                self.im_sprung_lokal = 0;
            }
            if self.halte_lokal > 0 {
                s.stand
                    .halte_frames
                    .fetch_add(self.halte_lokal, Ordering::Relaxed);
                self.halte_lokal = 0;
            }
            for (lokal, zaehler) in self.klassen_lokal.iter_mut().zip(&s.stand.anfang_klassen) {
                if *lokal > 0 {
                    zaehler.fetch_add(*lokal, Ordering::Relaxed);
                    *lokal = 0;
                }
            }
            s.stand
                .befehl_angewendet
                .store(self.befehl_nummer, Ordering::Release);
        }
    }

    #[cfg(test)]
    pub fn pos(&self) -> u64 {
        self.pos
    }

    /// Liest den Frame an `pos` aus dem passenden Block. Höchstens `BLOECKE + 1`
    /// Durchläufe: mehr Blöcke gibt es nicht.
    #[inline]
    fn lies_frame(&mut self) -> Option<(f32, f32)> {
        for _ in 0..=BLOECKE {
            if let Some(b) = &self.aktuell {
                if self.passt(b) && b.ab <= self.pos && self.pos < b.bis() {
                    let i = (self.pos - b.ab) as usize * 2;
                    let (links, rechts, epoche) = (b.daten[i], b.daten[i + 1], b.epoche);
                    // Ab hier klingt diese Epoche — der Wert, den `melde` als „hörbar wirksam"
                    // veröffentlicht. Ein Feld, ein Schreibzugriff je Frame: kein Atomic, keine
                    // Sperre.
                    self.gespielte_epoche = epoche;
                    return Some((links, rechts));
                }
                if b.epoche > self.epoche || (self.passt(b) && b.ab > self.pos) {
                    // Der Block liegt in der Zukunft - eine Epoche, die der Spieler noch nicht kennt
                    // (der Sprung wartet auf die Huelle), oder ein Renderer, der weiter ist als der
                    // Spieler. Ein Loch, kein Grund, ihn wegzuwerfen.
                    self.ring_leer = false;
                    return None;
                }
                // Die Form wird wie in `passt` geprüft: Aus einem Block, dessen `len` über seinen Puffer weist, liest
                // auch die Blende nicht.
                let veraltet = b.len <= BLOCK_FRAMES
                    && b.daten.len() >= b.len * 2
                    && b.epoche < self.epoche
                    && self.pos >= self.epoche_ab;
                let altes_material = veraltet
                    && self.fluss
                    && b.epoche == self.gespielte_epoche
                    && b.ab <= self.pos
                    && self.pos < b.bis();
                let folgt = veraltet
                    && !altes_material
                    && self.alt_folge.is_none()
                    && self
                        .alt
                        .as_ref()
                        .is_some_and(|a| a.epoche == b.epoche && a.bis() == b.ab);
                // Nie eine Zuweisung auf ein belegtes Feld — sie liesse den Block darin fallen, eine Freigabe im
                // Callback.
                if altes_material {
                    self.gib_alt_zurueck();
                    if let Some(neu) = self.aktuell.take()
                        && let Some(frueher) = self.alt.replace(neu)
                    {
                        self.gib_zurueck(frueher);
                    }
                } else if folgt {
                    if let Some(neu) = self.aktuell.take()
                        && let Some(frueher) = self.alt_folge.replace(neu)
                    {
                        self.gib_zurueck(frueher);
                    }
                } else {
                    // Abgespielt, veraltet oder kaputt: zurück damit.
                    self.gib_aktuellen_zurueck();
                }
            }
            let Some(seite) = self.seite.as_mut() else {
                self.ring_leer = false;
                return None;
            };
            let Ok(b) = seite.voll.pop() else {
                self.ring_leer = true;
                return None;
            };
            self.aktuell = Some(b);
        }
        self.ring_leer = false;
        None
    }

    /// Ob ein Block zum jetzigen Stand gehört: aktuelle Epoche — oder eine
    /// ältere, solange der Kopf noch vor der Stelle steht, ab der die
    /// neue gilt.
    ///
    /// Der alte Block darf über die Stelle hinausragen. Gelesen wird aus dem alten
    /// Block ohnehin nur bis zur Stelle.
    #[inline]
    fn passt(&self, b: &Block) -> bool {
        // Erst die Form, dann die Zeit: Ein Block, dessen `len` über seinen Puffer
        // hinausweist, wäre ein Indexfehler im Callback - also ein Panic im Audio-Thread.
        // Der Callback traut niemandem, der Blöcke beschreibt; so ein Block geht zurück
        // wie ein veralteter, und es gibt Stille statt Absturz.
        if b.len > BLOCK_FRAMES || b.daten.len() < b.len * 2 {
            return false;
        }
        // Hinter der Naht gilt nichts mehr — solange der Kopf davor steht. Ein Block,
        // den der Renderer gerechnet hat, bevor er von der Schleife wusste, liegt sonst
        // als gültiger Block der Zukunft im Ring, und `lies_frame` bliebe an ihm für immer
        // stehen: Ein Block der Zukunft ist ein Loch und kein Grund, ihn wegzuwerfen.
        if let Some((_, bis)) = self.schleife
            && self.pos < bis
            && b.ab >= bis
        {
            return false;
        }
        // `<` statt Wrap-Arithmetik: Die Epoche zählt je Plan und Sprung —
        // 2^32 davon sind in einer Sitzung nicht zu erreichen.
        b.epoche == self.epoche || (b.epoche < self.epoche && self.pos < self.epoche_ab)
    }

    /// Im Stand: veraltete Blöcke vom Ringkopf zurückgeben, damit der
    /// Renderer die neue Stelle vorfüllen kann. Gespäht wird mit
    /// `peek`; ein gültiger Block bleibt liegen. Gerufen je Frame im Stand
    /// (`naechstes`) und je Callback vom Ruhe-Pfad des Mixers — dort
    /// kommt `naechstes` nie an, wenn sonst nichts klingt.
    #[inline]
    pub(super) fn raeume_veraltete(&mut self) {
        for _ in 0..BLOECKE {
            // Spähen, nicht holen: Ein gültiger Block bleibt im Ring liegen —
            // ein pausierter Spieler hält nichts, sonst ruht der Callback nie.
            let veraltet = {
                let Some(seite) = self.seite.as_ref() else {
                    return;
                };
                match seite.voll.peek() {
                    Ok(b) => !(self.passt(b) && b.bis() > self.pos),
                    Err(_) => return,
                }
            };
            if !veraltet {
                return;
            }
            let geholt = self.seite.as_mut().and_then(|s| s.voll.pop().ok());
            let Some(b) = geholt else {
                return;
            };
            self.gib_zurueck(b);
        }
    }

    #[inline]
    fn gib_aktuellen_zurueck(&mut self) {
        if let Some(b) = self.aktuell.take() {
            self.gib_zurueck(b);
        }
    }

    /// Gibt einen Block zurück — und lässt ihn nie fallen. Rückring voll:
    /// Parkplatz. Parkplatz belegt: Der Block wird vergessen (`mem::forget`, ein Leck,
    /// keine Freigabe) und gezählt.
    #[inline]
    fn gib_zurueck(&mut self, b: Block) {
        let seite = match self.seite.as_mut() {
            Some(s) => s,
            None => {
                self.parke(b);
                return;
            }
        };
        if let Err(rtrb::PushError::Full(zurueck)) = seite.leer.push(b) {
            self.parke(zurueck);
        }
    }

    #[inline]
    fn parke(&mut self, b: Block) {
        if self.parkplatz.is_none() {
            self.parkplatz = Some(b);
        } else {
            if let Some(s) = &self.seite {
                s.stand.verloren.fetch_add(1, Ordering::Relaxed);
            }
            std::mem::forget(b);
        }
    }

    #[inline]
    fn parkplatz_leeren(&mut self) {
        if self.parkplatz.is_some()
            && let Some(s) = self.seite.as_mut()
            && s.leer.slots() > 0
            && let Some(b) = self.parkplatz.take()
            && let Err(rtrb::PushError::Full(zurueck)) = s.leer.push(b)
        {
            // Der Ring nahm den Block nicht an - zurück auf den Platz.
            self.parkplatz = Some(zurueck);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Füllt einen leeren Block aus dem Pool mit einer Rampe ab `ab`.
    fn fuelle(r: &mut RendererSeite, ab: u64, len: usize, epoche: u32, wert: f32) {
        let mut b = r.leer.pop().expect("ein leerer Block");
        for n in 0..len {
            b.daten[n * 2] = wert;
            b.daten[n * 2 + 1] = -wert;
        }
        b.ab = ab;
        b.len = len;
        b.epoche = epoche;
        assert!(r.voll.push(b).is_ok(), "Platz im Voll-Ring");
        // Der Renderer veröffentlicht den ersten Block einer Epoche nach dem Ablegen (`veroeffentliche_block`, Release):
        // Der Test spielt jeden Block so — der Spieler wartet mit der Hülle eines Sprungs auf diese Zahl.
        r.stand
            .epoche_vorbereitet
            .fetch_max(epoche, Ordering::Release);
    }

    fn spieler() -> (Schnittspieler, RendererSeite) {
        let (r, s) = ringe();
        let mut sp = Schnittspieler::stumm(SR);
        sp.verbinde(s);
        (sp, r)
    }

    /// Ohne Play: Stille, ruht, nichts geholt. Mit Play: Der Block kommt
    /// durch die Hülle, der Wert erreicht den Blockwert, die Position
    /// läuft mit.
    #[test]
    fn spielt_bloecke_durch_die_huelle() {
        let (mut sp, mut r) = spieler();
        assert!(sp.ruht());
        fuelle(&mut r, 0, BLOCK_FRAMES, 0, 0.5);
        for _ in 0..100 {
            assert_eq!(sp.naechstes(), (0.0, 0.0), "ohne Play bleibt es still");
        }
        assert!(sp.ruht(), "und ruht - der Block liegt noch im Ring");
        // `slots()` am Consumer zaehlt, was zu holen ist: einer weniger.
        assert_eq!(
            r.leer.slots(),
            BLOECKE - 1,
            "ein Block ist beim Renderer weg"
        );

        sp.play(true);
        assert!(!sp.ruht());
        let mut letzter = 0.0f32;
        for _ in 0..2_000 {
            letzter = sp.naechstes().0;
        }
        assert!(
            (letzter - 0.5).abs() < 1e-3,
            "nach 2000 Frames muss die Hülle oben sein: {letzter}"
        );
        assert_eq!(sp.pos(), 2_000);
        assert_eq!(sp.naechstes().1, -0.5 * sp.huelle.wert() * sp.master.wert());
    }

    /// Kein Block: Stille, Zähler, die Position bleibt stehen. Kommt der
    /// Block nach, geht es an derselben Stelle weiter.
    #[test]
    fn unterlauf_ist_stille_und_zaehlt() {
        let (mut sp, mut r) = spieler();
        sp.play(true);
        for _ in 0..500 {
            assert_eq!(sp.naechstes(), (0.0, 0.0));
        }
        assert_eq!(sp.pos(), 0, "die Position rückt im Unterlauf nicht vor");
        sp.melde();
        assert_eq!(r.stand.unterlauf.load(Ordering::Relaxed), 500);
        fuelle(&mut r, 0, 64, 0, 0.25);
        for _ in 0..64 {
            sp.naechstes();
        }
        assert_eq!(sp.pos(), 64);
        // Der abgespielte Block ist zurück beim Renderer.
        assert_eq!(sp.naechstes(), (0.0, 0.0), "danach wieder Unterlauf");
        assert_eq!(r.leer.slots(), BLOECKE, "Ring-Zählung: alle wieder da");
        assert!(r.leer.pop().is_ok(), "und der Block ist wieder da");
    }

    /// Stopp: Die Hülle geht auf null, danach ruht der Spieler und hat
    /// keinen Block mehr in der Hand.
    #[test]
    fn stopp_klingt_aus_und_gibt_den_block_zurueck() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, BLOCK_FRAMES, 0, 0.5);
        sp.play(true);
        for _ in 0..1_000 {
            sp.naechstes();
        }
        sp.play(false);
        let mut n = 0;
        while !sp.ruht() {
            sp.naechstes();
            n += 1;
            // tau = 5 ms: bis 1e-4 sind es rund 9 tau = 2213 Frames bei 48 kHz.
            assert!(
                n < 2 * BLOCK_FRAMES,
                "muss innerhalb zweier Blöcke ausklingen ({n})"
            );
        }
        assert!(n > 10, "aber nicht sofort - sonst knackt es ({n})");
        assert!(sp.aktuell.is_none());
        let mut zurueck = 0;
        while r.leer.pop().is_ok() {
            zurueck += 1;
        }
        assert_eq!(zurueck, BLOECKE, "alle Blöcke sind wieder beim Renderer");
    }

    /// Sprung: Blöcke der alten Epoche fliegen raus, der neue Block an
    /// der Zielstelle spielt.
    #[test]
    fn sprung_verwirft_die_alte_epoche() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, BLOCK_FRAMES, 0, 0.5);
        fuelle(&mut r, BLOCK_FRAMES as u64, BLOCK_FRAMES, 0, 0.5);
        sp.play(true);
        for _ in 0..100 {
            sp.naechstes();
        }
        sp.springe(10_000, 1);
        // Der Sprung wartet, bis die Hülle unten ist - dann steht die Position am Ziel und
        // bleibt dort (kein Block: Unterlauf). Kein Block der neuen Stelle ist da: Das
        // alte Material (3 996 Frames) klingt aus, dann fährt die Hülle — der Sprung löst
        // nach rund 6 200 Frames.
        for _ in 0..8_000 {
            sp.naechstes();
        }
        assert_eq!(sp.pos(), 10_000);
        assert_eq!(sp.naechstes(), (0.0, 0.0));
        fuelle(&mut r, 10_000, 512, 1, 0.75);
        let mut letzter = 0.0;
        for _ in 0..400 {
            letzter = sp.naechstes().0;
        }
        assert!(letzter > 0.5, "der neue Block klingt: {letzter}");
        assert_eq!(sp.pos(), 10_400);
    }

    /// Änderung ohne Sprung: Alte Blöcke vor der Änderungsstelle spielen
    /// zu Ende, alte Blöcke dahinter werden verworfen, neue übernehmen.
    #[test]
    fn epoche_schneidet_hinter_der_aenderungsstelle() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5); // alt, vor der Stelle
        fuelle(&mut r, 1_000, 1_000, 0, 0.5); // alt, hinter der Stelle
        fuelle(&mut r, 1_000, 1_000, 1, 0.9); // neu, ab der Stelle
        sp.play(true);
        sp.epoche(1, 1_000);
        let mut werte = Vec::new();
        for _ in 0..1_500 {
            werte.push(sp.naechstes().0);
        }
        assert!(
            // Die Hülle ist bei Frame 900 zu 97,6 % oben, bei 1400 zu 99,7 %.
            werte[900] > 0.45 && werte[900] <= 0.5,
            "vor der Stelle: alt ({})",
            werte[900]
        );
        assert!(
            werte[1_400] > 0.80 && werte[1_400] < 0.85,
            "dahinter: neu, das Alte klingt noch aus ({})",
            werte[1_400]
        );
        assert!(
            groesster_schritt(&werte[900..]) < 0.005,
            "und der Wechsel ist stetig: Stufe {}",
            groesster_schritt(&werte[900..])
        );
        assert_eq!(sp.stufen, [1, 0, 0], "eine Überblendung aus altem Material");
        assert_eq!(sp.pos(), 1_500);
    }

    /// Die Änderungsstelle liegt mitten in einem alten Block: `ab` ist `pos + 2
    /// Blöcke`, nie eine Blockgrenze. Der alte Block gilt bis zur Stelle, der neue ab
    /// dort, und der Kopf bleibt nicht stehen.
    #[test]
    fn epoche_wechselt_mitten_im_block() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5); // alt
        fuelle(&mut r, 1_000, 1_000, 0, 0.5); // alt, überspannt die Stelle 1500
        fuelle(&mut r, 2_000, 1_000, 0, 0.5); // alt, ganz dahinter (veraltet)
        fuelle(&mut r, 1_500, 1_000, 1, 0.9); // neu, ab der Stelle
        fuelle(&mut r, 2_500, 1_000, 1, 0.9);
        fuelle(&mut r, 3_500, 1_000, 1, 0.9);
        sp.play(true);
        sp.epoche(1, 1_500);
        let mut werte = Vec::new();
        // 4 000 Frames: Die Blende des Wechsels rastet rund 2 200 Frames hinter der Stelle ein; erst dann sind die
        // beiden alten Blöcke aus der zweiten Hand zurück.
        for _ in 0..4_000 {
            werte.push(sp.naechstes().0);
        }
        assert!(
            werte[1_400] > 0.45 && werte[1_400] <= 0.5,
            "vor der Stelle, im überspannenden Block: alt ({})",
            werte[1_400]
        );
        assert!(
            werte[1_600] > 0.55 && werte[1_600] < 0.75,
            "kurz hinter der Stelle: zwischen alt und neu ({})",
            werte[1_600]
        );
        assert!(
            groesster_schritt(&werte[1_400..]) < 0.005,
            "der Wechsel ist stetig: Stufe {}",
            groesster_schritt(&werte[1_400..])
        );
        assert!(
            werte[2_900] > 0.85 && werte[2_900] <= 0.9,
            "weit dahinter: neu ({})",
            werte[2_900]
        );
        assert_eq!(sp.stufen, [1, 0, 0], "eine Überblendung aus altem Material");
        assert!(
            sp.alt.is_none() && sp.alt_folge.is_none() && !sp.blendet,
            "die Blende ist zu Ende, die zweite Hand wieder leer"
        );
        assert_eq!(sp.pos(), 4_000, "der Kopf blieb nicht stehen");
        assert_eq!(
            r.leer.slots(),
            BLOECKE - 1,
            "alle Blöcke bis auf den aktuellen sind wieder beim Renderer"
        );
    }

    /// Ein Sprung zaehlt keinen Unterlauf, solange der Renderer rechnet.
    #[test]
    fn sprung_zaehlt_keinen_unterlauf_bis_der_erste_block_da_ist() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5);
        sp.play(true);
        for _ in 0..900 {
            sp.naechstes();
        }
        // Springen: die Huelle faehrt herunter, dann steht `pos` auf 5_000 - und dort
        // liegt noch nichts. Das alte Material (100 Frames) geht aus, ehe die Hülle unten
        // ist (rund 2 200 Frames).
        sp.springe(5_000, 1);
        for _ in 0..3_000 {
            sp.naechstes();
        }
        assert_eq!(sp.pos(), 5_000, "der Sprung ist ausgefuehrt");
        assert_eq!(
            sp.unterlauf_lokal, 0,
            "warten auf den ersten Block der Epoche ist kein Loch"
        );
        // Auch nicht im Atomic. Der Sprung veröffentlicht die lokalen Zähler (`melde`): Ein Loch vor dem Sprung
        // stünde dort.
        sp.melde();
        assert_eq!(
            r.stand.unterlauf.load(Ordering::Relaxed),
            0,
            "das Ende des alten Materials im Auslauf ist kein Loch"
        );

        // Jetzt liefert der Renderer - und der Spieler laeuft.
        fuelle(&mut r, 5_000, 1_000, 1, 0.7);
        for _ in 0..1_000 {
            sp.naechstes();
        }
        assert_eq!(sp.pos(), 6_000, "der Block wurde gespielt");
        assert_eq!(sp.unterlauf_lokal, 0, "kein Loch, solange etwas dalag");

        // Kontrolle: Jetzt ist die Epoche angelaufen, und der naechste Block fehlt
        // wirklich. Das muss zaehlen.
        for _ in 0..500 {
            sp.naechstes();
        }
        assert_eq!(
            sp.unterlauf_lokal, 500,
            "ein echtes Loch mitten in der Wiedergabe zaehlt weiter"
        );
    }

    /// Hinter dem Ende der Flaeche zaehlt nichts mehr.
    #[test]
    fn hinter_dem_ende_zaehlt_kein_unterlauf() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5);
        sp.setze_frames(1_000);
        sp.play(true);
        for _ in 0..1_000 {
            sp.naechstes();
        }
        assert_eq!(sp.pos(), 1_000, "die Flaeche ist zu Ende gespielt");
        for _ in 0..3_000 {
            sp.naechstes();
        }
        assert_eq!(
            sp.unterlauf_lokal, 0,
            "hinter dem Ende fehlt nichts, also zaehlt nichts"
        );
        // Auch keine der beiden anderen Sorten Stille: Wer die Verschachtelung umdreht,
        // liesse hinter dem Ende die Anfangsstille hochzaehlen.
        assert_eq!(sp.anfang_lokal, 0, "hinter dem Ende wartet niemand");
        assert_eq!(
            sp.spaet_lokal, 0,
            "hinter dem Ende kommt kein Plan zu spaet"
        );

        // Kontrolle: Ohne die Laenge zaehlt derselbe Spieler weiter - der
        // Melder misst also wirklich diese Zahl und nicht die Stille.
        let (mut sp2, mut r2) = spieler();
        fuelle(&mut r2, 0, 1_000, 0, 0.5);
        sp2.play(true);
        for _ in 0..1_000 {
            sp2.naechstes();
        }
        for _ in 0..3_000 {
            sp2.naechstes();
        }
        assert_eq!(sp2.unterlauf_lokal, 3_000, "ohne bekannte Laenge zaehlt er");
    }

    #[test]
    fn ein_sprung_hinter_das_ende_zaehlt_keine_anfangsstille() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5);
        sp.setze_frames(1_000);
        sp.play(true);
        for _ in 0..900 {
            sp.naechstes();
        }
        sp.springe(2_000, 1);
        // Die Hülle braucht rund 2 200 Frames, bis der Sprung sich auslöst.
        for _ in 0..3_000 {
            sp.naechstes();
        }
        assert_eq!(sp.pos(), 2_000, "der Sprung ist ausgeführt");
        assert_eq!(sp.unterlauf_lokal, 0);
        assert_eq!(sp.anfang_lokal, 0, "hinter dem Ende wartet niemand");
        assert_eq!(sp.spaet_lokal, 0);

        let (mut sp2, mut r2) = spieler();
        fuelle(&mut r2, 0, 1_000, 0, 0.5);
        sp2.play(true);
        for _ in 0..900 {
            sp2.naechstes();
        }
        sp2.springe(2_000, 1);
        for _ in 0..4_000 {
            sp2.naechstes();
        }
        assert!(
            sp2.anfang_lokal >= 1_500,
            "ohne bekannte Länge zählt die Wartezeit als Anfangsstille: {}",
            sp2.anfang_lokal
        );
    }

    #[test]
    fn die_wartezeit_nach_einem_sprung_zaehlt_als_anfangsstille() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5);
        sp.play(true);
        for _ in 0..900 {
            sp.naechstes();
        }
        sp.springe(5_000, 1);
        // Das alte Material (100 Frames) geht im Auslauf aus; die Halte-Blende trägt die Hülle, und der Sprung löst
        // sich nach rund 2 200 Frames — danach beginnt die Wartezeit.
        for _ in 0..4_000 {
            sp.naechstes();
        }
        assert_eq!(sp.pos(), 5_000, "der Sprung ist ausgeführt");
        sp.melde();
        let anfang = r.stand.unterlauf_anfang.load(Ordering::Relaxed);
        assert!(
            anfang >= 1_500,
            "fast zweitausend Frames Wartezeit stehen als Anfangsstille da: {anfang}"
        );
        assert_eq!(
            r.stand.unterlauf_spaet.load(Ordering::Relaxed),
            0,
            "ein Sprung ist kein verspäteter Plan"
        );

        // Kontrolle: Mit dem ersten Block der neuen Epoche hört die
        // Anfangsstille auf — danach wäre ein Loch wieder ein Loch.
        fuelle(&mut r, 5_000, 1_000, 1, 0.7);
        for _ in 0..1_000 {
            sp.naechstes();
        }
        sp.melde();
        assert_eq!(
            r.stand.unterlauf_anfang.load(Ordering::Relaxed),
            anfang,
            "mit dem ersten Block zählt die Anfangsstille nicht weiter"
        );
        assert_eq!(r.stand.epoche_gespielt.load(Ordering::Relaxed), 1);
    }

    /// Die Änderungsstelle ist erreicht, der erste Block der neuen Epoche fehlt noch:
    /// Das ist ein Loch und zählt im Unterlauf, dazu als „spät", damit man es vom
    /// stationären Loch trennen kann. Kontrolle im selben Test.
    #[test]
    fn ein_zu_spaeter_plan_zaehlt_als_spaet_und_bleibt_im_unterlauf() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5); // alt, bis 1000
        sp.play(true);
        sp.epoche(1, 600); // neue Epoche ab 600 - und kein Block dafür da
        for _ in 0..1_000 {
            sp.naechstes();
        }
        sp.melde();
        assert_eq!(
            r.stand.unterlauf.load(Ordering::Relaxed),
            400,
            "ab der Stelle fehlt alles"
        );
        assert_eq!(
            r.stand.unterlauf_spaet.load(Ordering::Relaxed),
            400,
            "und es fehlt, weil der Plan zu spät kam"
        );

        // Jetzt kommt der Plan, deckt aber nur 500 Frames: danach fehlt wieder etwas.
        fuelle(&mut r, 600, 500, 1, 0.9);
        for _ in 0..800 {
            sp.naechstes();
        }
        sp.melde();
        assert_eq!(
            r.stand.unterlauf.load(Ordering::Relaxed),
            400 + 300,
            "das zweite Loch zählt im Unterlauf"
        );
        assert_eq!(
            r.stand.unterlauf_spaet.load(Ordering::Relaxed),
            400,
            "ist aber stationär, nicht spät"
        );
        assert_eq!(r.stand.epoche_gespielt.load(Ordering::Relaxed), 1);
    }

    /// Der Spieler kennt die Epoche, sobald der Befehl angewendet ist (`epoche`);
    /// `epocheGespielt` rückt erst vor, wenn ein Frame dieser Epoche den Spieler
    /// verlässt.
    #[test]
    fn epoche_gespielt_ruecke_erst_vor_wenn_ein_frame_der_neuen_epoche_klingt() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5);
        fuelle(&mut r, 1_000, 1_000, 1, 0.9);
        sp.play(true);
        sp.epoche(1, 1_000);
        for _ in 0..500 {
            sp.naechstes();
        }
        sp.melde();
        assert_eq!(
            r.stand.epoche.load(Ordering::Relaxed),
            1,
            "der Spieler hat die Änderung angenommen"
        );
        assert_eq!(
            r.stand.epoche_gespielt.load(Ordering::Relaxed),
            0,
            "gehört wird noch die alte Epoche"
        );
        for _ in 0..600 {
            sp.naechstes();
        }
        sp.melde();
        assert_eq!(
            r.stand.epoche_gespielt.load(Ordering::Relaxed),
            1,
            "hinter der Stelle klingt die neue"
        );
    }

    /// `taktReset` setzt Maxima und Minima zurück, nicht die kumulativen Zähler.
    #[test]
    fn zuruecksetzen_stellt_maxima_zurueck_und_laesst_die_zaehler_stehen() {
        let (_sp, r) = spieler();
        let s = &r.stand;
        s.vorrat_min.store(2, Ordering::Relaxed);
        s.plan_queue_spitze.store(5, Ordering::Relaxed);
        s.plan_queue_bytes_spitze.store(9_000, Ordering::Relaxed);
        s.latenz_max_us.store(42_000, Ordering::Relaxed);
        s.vorlauf_frames_min.store(-100, Ordering::Relaxed);
        s.plaene_ueberholt.store(11, Ordering::Relaxed);
        s.aenderungen.store(6, Ordering::Relaxed);
        s.unterlauf_spaet.store(3, Ordering::Relaxed);
        s.unterlauf_anfang.store(4, Ordering::Relaxed);

        s.zuruecksetzen();

        assert_eq!(s.vorrat_min.load(Ordering::Relaxed), u32::MAX);
        assert_eq!(s.plan_queue_spitze.load(Ordering::Relaxed), 0);
        assert_eq!(s.plan_queue_bytes_spitze.load(Ordering::Relaxed), 0);
        assert_eq!(s.latenz_max_us.load(Ordering::Relaxed), 0);
        assert_eq!(s.vorlauf_frames_min.load(Ordering::Relaxed), i64::MAX);
        assert_eq!(s.plaene_ueberholt.load(Ordering::Relaxed), 11);
        assert_eq!(s.aenderungen.load(Ordering::Relaxed), 6);
        assert_eq!(s.unterlauf_spaet.load(Ordering::Relaxed), 3);
        assert_eq!(s.unterlauf_anfang.load(Ordering::Relaxed), 4);
        // Und ein frischer Pool meldet „noch nie gemessen", nicht null.
        let (frisch, _) = ringe();
        assert_eq!(
            frisch.stand.vorlauf_frames.load(Ordering::Relaxed),
            i64::MIN
        );
        assert_eq!(
            frisch.stand.vorlauf_frames_min.load(Ordering::Relaxed),
            i64::MAX
        );
    }

    #[test]
    fn sprung_wartet_und_neuer_plan_kommt_dazwischen() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5);
        fuelle(&mut r, 1_000, 1_000, 0, 0.5);
        fuelle(&mut r, 2_000, 1_000, 0, 0.5);
        sp.play(true);
        for _ in 0..500 {
            sp.naechstes();
        }
        // Der Sprung wartet: die Hülle steht oben, also nicht sofort.
        sp.springe(5_000, 1);
        assert_eq!(sp.pos(), 500, "noch nicht gesprungen");
        // Dazwischen ein neuer Plan ab 1_500, Epoche 2, mit Blöcken.
        sp.epoche(2, 1_500);
        fuelle(&mut r, 1_500, 1_000, 2, 0.9);
        fuelle(&mut r, 2_500, 1_000, 2, 0.9);
        let mut werte = Vec::new();
        for _ in 0..2_500 {
            werte.push(sp.naechstes().0);
        }
        assert_eq!(sp.pos(), 3_000, "kein Sprung, kein Stillstand");
        assert!(
            werte[2_400] > 0.85 && werte[2_400] <= 0.9,
            "hinter der Stelle: neu ({})",
            werte[2_400]
        );
    }

    /// Im Stand ein Sprung, der Ring voller alter Blöcke: Der Spieler räumt sie im
    /// Stand zurück, der Renderer füllt die neue Stelle vor, und der erste Callback
    /// nach Play liest ohne Loch.
    #[test]
    fn im_stand_raeumt_der_spieler_veraltete_bloecke() {
        let (mut sp, mut r) = spieler();
        for k in 0..8u64 {
            fuelle(&mut r, k * 1_000, 1_000, 0, 0.5);
        }
        assert_eq!(r.leer.slots(), BLOECKE - 8);
        // Gestoppt (Hülle unten): der Sprung geschieht sofort.
        sp.springe(20_000, 1);
        for _ in 0..3 {
            assert_eq!(sp.naechstes(), (0.0, 0.0));
        }
        assert_eq!(
            r.leer.slots(),
            BLOECKE,
            "alle veralteten Blöcke sind zurück"
        );
        // Der Renderer füllt die neue Stelle vor, dann Play.
        fuelle(&mut r, 20_000, 1_000, 1, 0.9);
        fuelle(&mut r, 21_000, 1_000, 1, 0.9);
        assert_eq!(sp.naechstes(), (0.0, 0.0), "im Stand weiter Stille");
        assert!(sp.ruht(), "pausiert hält er nichts");
        assert_eq!(r.leer.slots(), BLOECKE - 2, "die gültigen bleiben im Ring");
        sp.play(true);
        for _ in 0..1_000 {
            sp.naechstes();
        }
        assert_eq!(sp.unterlauf_lokal, 0, "kein Loch beim Anlaufen");
        assert_eq!(sp.pos(), 21_000);
    }

    /// Ein Block mit `len` über der Puffergrösse darf im Callback nie
    /// indiziert werden: Er geht zurück, es gibt Stille - keinen Panic.
    #[test]
    fn kaputter_block_gibt_stille_statt_panic() {
        let (mut sp, mut r) = spieler();
        let mut b = r.leer.pop().unwrap();
        b.ab = 0;
        b.len = BLOCK_FRAMES + 1;
        b.epoche = 0;
        assert!(r.voll.push(b).is_ok());
        sp.play(true);
        for _ in 0..10 {
            assert_eq!(sp.naechstes(), (0.0, 0.0));
        }
        assert_eq!(sp.pos(), 0, "nichts gespielt");
        assert_eq!(
            r.leer.slots(),
            BLOECKE,
            "der Block ist wieder beim Renderer"
        );
        assert_eq!(r.stand.verloren.load(Ordering::Relaxed), 0);
    }

    /// Der grösste Sprung zwischen zwei Ausgabewerten — die Stetigkeit.
    fn groesster_schritt(werte: &[f32]) -> f32 {
        werte
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max)
    }

    /// Ein Sprung mitten im Ton knackt nicht: Die Hülle geht erst runter,
    /// dann wird gesprungen, dann geht sie wieder hoch. Kontrolle: Ein
    /// harter Sprung hätte eine Stufe von 0,5 in einem Sample.
    #[test]
    fn sprung_im_ton_ist_stetig() {
        let (mut sp, mut r) = spieler();
        // Zwei alte Blöcke: Die Ausblende (rund 2200 Frames) muss in altem
        // Material zu Ende gehen - ein Unterlauf mittendrin wäre ein
        // anderer Fall (und der ist hart, siehe `naechstes`).
        fuelle(&mut r, 0, BLOCK_FRAMES, 0, 0.5);
        fuelle(&mut r, BLOCK_FRAMES as u64, BLOCK_FRAMES, 0, 0.5);
        fuelle(&mut r, 10_000, 2_048, 1, -0.5);
        sp.play(true);
        for _ in 0..1_500 {
            sp.naechstes();
        }
        let mut werte = Vec::new();
        sp.springe(10_000, 1);
        for _ in 0..4_000 {
            werte.push(sp.naechstes().0);
        }
        let schritt = groesster_schritt(&werte);
        assert!(schritt < 0.02, "Stufe von {schritt} beim Sprung");
        assert!(werte[0] > 0.45, "vor dem Sprung noch der alte Ton");
        assert!(
            *werte.last().unwrap() < -0.45,
            "danach der neue: {}",
            werte.last().unwrap()
        );
        assert!(
            sp.pos() > 10_000 && sp.pos() < 14_000,
            "Position nach dem Sprung: {}",
            sp.pos()
        );
    }

    /// Nach einem Unterlauf wird wieder aufgeblendet - der erste Ton tritt
    /// nicht mit vollem Pegel ein.
    #[test]
    fn nach_unterlauf_wird_aufgeblendet() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 512, 0, 0.5);
        sp.play(true);
        for _ in 0..512 {
            sp.naechstes();
        }
        // Unterlauf: kein Block da.
        for _ in 0..300 {
            assert_eq!(sp.naechstes(), (0.0, 0.0));
        }
        sp.melde();
        assert_eq!(r.stand.unterlauf.load(Ordering::Relaxed), 300);
        fuelle(&mut r, 512, BLOCK_FRAMES, 0, 0.5);
        let erster = sp.naechstes().0;
        assert!(
            erster < 0.05,
            "der erste Ton nach dem Loch ist leise: {erster}"
        );
        let mut letzter = 0.0;
        for _ in 0..2_000 {
            letzter = sp.naechstes().0;
        }
        assert!(letzter > 0.45, "und dann wieder voll: {letzter}");
    }

    /// Der Parkplatz lässt nie einen Block fallen: Mit einem Block zu viel
    /// im Umlauf wird gezählt und geleakt, nicht freigegeben - und es gibt
    /// keinen Panic.
    #[test]
    fn parkplatz_laesst_nichts_fallen() {
        let (mut sp, mut r) = spieler();
        // Zwei Blöcke zu viel: mehr, als der Rückring je fassen kann.
        for _ in 0..2 {
            let mut extra = Block::leer();
            extra.len = 16;
            assert!(r.voll.push(extra).is_ok());
        }
        sp.play(true);
        for _ in 0..64 {
            sp.naechstes();
        }
        sp.play(false);
        for _ in 0..4_096 {
            sp.naechstes();
        }
        assert_eq!(r.leer.slots(), BLOECKE, "der Rückring ist voll");
        assert!(sp.parkplatz.is_some());
        assert_eq!(r.stand.verloren.load(Ordering::Relaxed), 1);
    }

    /// Die Naht: Bei `bis` wickelt der Kopf auf `von` zurück, ohne Hülle
    /// und ohne neue Epoche — der Renderer hat die nächste Runde schon
    /// im Ring. Gemessen wird beides: die Position und die Stetigkeit
    /// (bei gleichem Material darf an der Naht keine Stufe entstehen; eine
    /// Hülle wie beim Sprung ergäbe hier eine von rund 0,5).
    #[test]
    fn schleife_wickelt_nahtlos_an_der_naht() {
        let (mut sp, mut r) = spieler();
        // Zwei Runden derselben Schleife 0 .. 2000, alles gleich laut.
        for _ in 0..2 {
            fuelle(&mut r, 0, 1_000, 0, 0.5);
            fuelle(&mut r, 1_000, 1_000, 0, 0.5);
        }
        sp.play(true);
        sp.setze_schleife(0, 2_000);
        let mut werte = Vec::new();
        for _ in 0..2_500 {
            werte.push(sp.naechstes().0);
        }
        assert_eq!(
            sp.pos(),
            500,
            "gewickelt: 2500 Frames in einer 2000er-Schleife"
        );
        assert_eq!(sp.unterlauf_lokal, 0, "kein Loch an der Naht");
        // Ab Frame 1500 ist die Hülle sicher oben; die Naht liegt bei 2000.
        assert!(
            groesster_schritt(&werte[1_500..]) < 0.01,
            "Stufe an der Naht: {}",
            groesster_schritt(&werte[1_500..])
        );
        assert!(
            werte[2_100] > 0.45,
            "und es klingt weiter: {}",
            werte[2_100]
        );
    }

    /// Ein Block, den der Renderer gerechnet hat, bevor er von der Schleife
    /// wusste, liegt hinter der Naht im Ring. Er darf den Kopf nicht
    /// aufhalten. Kontrolle: Ohne den Filter in `passt` wäre er ein
    /// gültiger Block der Zukunft — `lies_frame` gäbe für immer `None`,
    /// der Kopf bliebe bei 0 stehen.
    #[test]
    fn schleife_wirft_bloecke_hinter_der_naht_weg() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5);
        fuelle(&mut r, 1_000, 1_000, 0, 0.5);
        fuelle(&mut r, 2_000, 1_000, 0, 0.9); // hinter der Naht, veraltet
        fuelle(&mut r, 0, 1_000, 0, 0.5); // die nächste Runde
        fuelle(&mut r, 1_000, 1_000, 0, 0.5);
        sp.play(true);
        sp.setze_schleife(0, 2_000);
        let mut werte = Vec::new();
        for _ in 0..2_500 {
            werte.push(sp.naechstes().0);
        }
        assert_eq!(sp.pos(), 500);
        assert_eq!(sp.unterlauf_lokal, 0);
        assert!(
            werte.iter().all(|v| *v <= 0.55),
            "der Block hinter der Naht wurde nie gespielt (max {})",
            werte.iter().fold(0.0f32, |a, b| a.max(*b))
        );
    }

    /// Schleife aus: Der Kopf läuft über die Naht hinaus weiter, und die
    /// Blöcke der nächsten Runde gehen als abgespielt zurück.
    #[test]
    fn schleife_aus_laeuft_ueber_die_naht_hinaus() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5);
        fuelle(&mut r, 1_000, 1_000, 0, 0.5);
        fuelle(&mut r, 0, 1_000, 0, 0.5);
        fuelle(&mut r, 2_000, 1_000, 0, 0.9); // was der Renderer nachlegt
        sp.play(true);
        sp.setze_schleife(0, 2_000);
        for _ in 0..1_500 {
            sp.naechstes();
        }
        sp.schleife_aus();
        let mut letzter = 0.0;
        for _ in 0..1_000 {
            letzter = sp.naechstes().0;
        }
        assert_eq!(sp.pos(), 2_500, "nicht gewickelt");
        assert_eq!(sp.unterlauf_lokal, 0, "kein Loch beim Weiterlaufen");
        assert!(
            letzter > 0.85,
            "hinter der Naht das neue Material: {letzter}"
        );
    }

    /// Eine Schleife, die gesetzt wird, während der Kopf schon hinter
    /// ihrer Naht steht, ist ein Sprung und keine Naht: mit Hülle, stetig.
    ///
    /// Kontrolle: Ohne den Sprung in `setze_schleife` wickelte der Kopf im nächsten
    /// Frame ungerampt zurück — eine Stufe von rund 0,5 mitten im Ton. Der Steuerpfad
    /// allein kann das nicht abfangen; er liest eine Position, die eine Blockperiode
    /// alt ist.
    #[test]
    fn schleife_hinter_dem_kopf_gesetzt_springt_mit_huelle() {
        let (mut sp, mut r) = spieler();
        for k in 0..3u64 {
            fuelle(&mut r, k * BLOCK_FRAMES as u64, BLOCK_FRAMES, 0, 0.5);
        }
        sp.play(true);
        for _ in 0..2_500 {
            sp.naechstes();
        }
        // Der Kopf steht bei 2500, die Naht liegt bei 1000 — dahinter.
        sp.setze_schleife(0, 1_000);
        // Der Renderer legt die Runden ab `von` nach (er wickelt genauso). Vier davon
        // decken die Ausblende samt den Runden danach ab.
        for _ in 0..4 {
            fuelle(&mut r, 0, 1_000, 0, 0.5);
        }
        let mut werte = Vec::new();
        for _ in 0..4_000 {
            werte.push(sp.naechstes().0);
        }
        let schritt = groesster_schritt(&werte);
        let i = werte
            .windows(2)
            .position(|w| (w[1] - w[0]).abs() > 0.02)
            .unwrap_or(0);
        assert!(
            schritt < 0.02,
            "Stufe beim Einschalten der Schleife: {schritt} bei {i} {:?}",
            &werte[i.saturating_sub(3)..(i + 4).min(werte.len())]
        );
        assert!(werte[0] > 0.45, "vorher noch der alte Ton");
        assert!(
            sp.pos() < 1_000,
            "der Kopf steht in der Schleife: {}",
            sp.pos()
        );
    }

    /// Ein Bereich ohne Länge wäre eine Naht je Frame — er schaltet ab.
    #[test]
    fn schleife_ohne_laenge_ist_keine() {
        let (mut sp, mut r) = spieler();
        fuelle(&mut r, 0, 1_000, 0, 0.5);
        sp.play(true);
        sp.setze_schleife(500, 500);
        for _ in 0..800 {
            sp.naechstes();
        }
        assert_eq!(sp.pos(), 800, "keine Schleife, kein Wickeln");
    }

    /// Der Pool ist die einzige Allokation: Nach dem Aufbau liegen genau
    /// Bloecke Blöcke im Leer-Ring, jeder mit Platz für einen ganzen Block.
    #[test]
    fn der_pool_hat_die_zugesagte_groesse() {
        let (mut r, _s) = ringe();
        let mut n = 0;
        while let Ok(b) = r.leer.pop() {
            assert_eq!(b.daten.len(), BLOCK_FRAMES * 2);
            n += 1;
        }
        assert_eq!(n, BLOECKE);
    }

    // -----------------------------------------------------------------------
    // Der Sprung, dessen altes Material im Auslauf ausgeht
    // -----------------------------------------------------------------------

    /// Ein Sprung bei flachem Ring: Das alte Material (700 Frames, 600 sind gespielt) geht aus, ehe die Hülle unten ist
    /// (rund 2 200 Frames), und der erste Block der neuen Stelle liegt schon im Ring. Der Renderer hat die alte Epoche
    /// beim Befehl verlassen — das ist der Zustand unter hundert Sprüngen je Sekunde. `alt` schaltet beide Vorkehrungen
    /// ab.
    fn sprung_bei_flachem_ring(alt: bool) -> (Schnittspieler, RendererSeite, Vec<f32>) {
        let (mut sp, mut r) = spieler();
        if alt {
            sp.behalte_neuen_block = false;
            sp.halte_blende = false;
            sp.warte_auf_block = false;
        }
        fuelle(&mut r, 0, 700, 0, 0.5);
        sp.play(true);
        for _ in 0..600 {
            sp.naechstes();
        }
        sp.springe(10_000, 1);
        fuelle(&mut r, 10_000, 1_000, 1, -0.5);
        fuelle(&mut r, 11_000, 1_000, 1, -0.5);
        let mut werte = Vec::new();
        for _ in 0..4_000 {
            werte.push(sp.naechstes().0);
        }
        sp.melde();
        (sp, r, werte)
    }

    /// Der Renderer legt ihn nicht noch einmal ab.
    #[test]
    fn ein_sprung_dessen_altes_material_ausgeht_hat_kein_loch_und_verliert_den_neuen_block_nicht() {
        let (sp, r, werte) = sprung_bei_flachem_ring(false);
        let schritt = groesster_schritt(&werte);
        assert!(
            schritt < 0.02,
            "der Ausgang bleibt stetig, auch wo das alte Material ausgeht: Stufe {schritt}"
        );
        assert!(
            *werte.last().unwrap() < -0.45,
            "der neue Ton klingt: {}",
            werte.last().unwrap()
        );
        assert!(
            sp.pos() > 11_000 && sp.pos() < 12_000,
            "und er spielt aus dem ersten Block der neuen Stelle: {}",
            sp.pos()
        );
        let stand = &r.stand;
        assert_eq!(
            stand.unterlauf.load(Ordering::Relaxed),
            0,
            "kein Loch im laufenden Strom"
        );
        assert_eq!(stand.unterlauf_im_sprung.load(Ordering::Relaxed), 0);
        assert_eq!(
            stand.unterlauf_anfang.load(Ordering::Relaxed),
            0,
            "und keine Anfangsstille: Der Block der neuen Stelle war da"
        );
        assert!(
            stand.halte_frames.load(Ordering::Relaxed) > 1_500,
            "die Halte-Blende trug die Hülle: {}",
            stand.halte_frames.load(Ordering::Relaxed)
        );
        assert_eq!(stand.sprung_ausgefuehrt.load(Ordering::Relaxed), 1);
        assert_eq!(stand.sprung_neuer_block_in_hand.load(Ordering::Relaxed), 1);
        assert_eq!(
            stand.anfang_klassen[0].load(Ordering::Relaxed),
            1,
            "der Sprung wartete null Frames auf seinen ersten Block"
        );

        let (sp, r, werte) = sprung_bei_flachem_ring(true);
        assert!(
            groesster_schritt(&werte) > 0.2,
            "ohne Halte-Blende fällt der Ton hart: Stufe {}",
            groesster_schritt(&werte)
        );
        assert_eq!(
            r.stand.unterlauf.load(Ordering::Relaxed),
            1,
            "ohne sie steht das Loch im Zähler, ein Frame"
        );
        assert_eq!(r.stand.unterlauf_im_sprung.load(Ordering::Relaxed), 1);
        assert_eq!(r.stand.unterlauf_ring_leer.load(Ordering::Relaxed), 0);
        assert_eq!(
            sp.pos(),
            10_000,
            "ohne den behaltenen Block steht der Spieler an der neuen Stelle still"
        );
        assert_eq!(*werte.last().unwrap(), 0.0);
        assert_eq!(
            r.stand.sprung_neuer_block_in_hand.load(Ordering::Relaxed),
            1
        );
    }

    /// Kontrollfall: Ohne Sprung ändert keine der beiden Vorkehrungen ein Bit. Ein Lauf über Blockgrenzen, einen
    /// Stopp und einen Neustart mitten im Lauf und das Ende des Materials (ein echter Unterlauf, hart), einmal mit
    /// ihnen und einmal ohne sie: Frame für Frame dieselben Bits.
    #[test]
    fn ohne_sprung_aendert_keine_reparatur_ein_bit() {
        let lauf = |alt: bool| {
            let (mut sp, mut r) = spieler();
            if alt {
                sp.behalte_neuen_block = false;
                sp.halte_blende = false;
                sp.warte_auf_block = false;
            }
            for k in 0..4u64 {
                fuelle(&mut r, k * 1_000, 1_000, 0, 0.1 * (k as f32 + 1.0));
            }
            sp.play(true);
            let mut werte = Vec::new();
            for n in 0..5_000 {
                if n == 2_500 {
                    sp.play(false);
                }
                if n == 3_500 {
                    sp.play(true);
                }
                let (l, rechts) = sp.naechstes();
                werte.push((l.to_bits(), rechts.to_bits()));
            }
            sp.melde();
            (werte, r.stand.unterlauf.load(Ordering::Relaxed))
        };
        let (neu, unterlauf_neu) = lauf(false);
        let (alt, unterlauf_alt) = lauf(true);
        assert_eq!(neu, alt, "Frame für Frame dieselben Bits");
        assert_eq!(unterlauf_neu, unterlauf_alt);
        assert!(
            unterlauf_neu > 0 && neu.iter().any(|w| f32::from_bits(w.0) != 0.0),
            "der Kontrollfall spielt etwas und hat sein hartes Ende (ein Unterlauf ohne Sprung bleibt ein Loch): {unterlauf_neu}"
        );
    }

    /// Was der Test-Renderer in den Frame an `pos` einer Epoche schreibt: links die Stelle (modulo 4096, exakt in `f32`),
    /// rechts die Epoche (modulo 50). Beides ist an jedem gelesenen Frame wieder abzulesen.
    fn kodiert(pos: u64, epoche: u32) -> (f32, f32) {
        (
            0.25 + (pos % 4_096) as f32 / 16_384.0,
            -0.01 * ((epoche % 50) + 1) as f32,
        )
    }

    fn fuelle_kodiert(r: &mut RendererSeite, ab: u64, len: usize, epoche: u32) {
        let mut b = r.leer.pop().expect("ein leerer Block");
        for n in 0..len {
            let (links, rechts) = kodiert(ab + n as u64, epoche);
            b.daten[n * 2] = links;
            b.daten[n * 2 + 1] = rechts;
        }
        b.ab = ab;
        b.len = len;
        b.epoche = epoche;
        assert!(r.voll.push(b).is_ok(), "Platz im Voll-Ring");
        r.stand
            .epoche_vorbereitet
            .fetch_max(epoche, Ordering::Release);
    }

    /// Rechnet einen Frame und prüft ihn: Wurde einer gelesen (die Position rückte vor, oder ein Sprung hat sich
    /// gelöst und gleich gelesen), dann stimmt sein Inhalt mit Stelle und Epoche des Spielers überein — kein Frame
    /// einer alten Epoche klingt, keiner kommt zweimal, keiner fehlt in der Reihe.
    fn pruefe_frame(sp: &mut Schnittspieler) -> Result<(), String> {
        let pos_vor = sp.pos();
        let epoche_vor = sp.epoche;
        let letzter_vor = sp.letzter;
        sp.naechstes();
        let gelesen = if sp.epoche != epoche_vor {
            !sp.wartet_auf_epoche
        } else {
            sp.pos() != pos_vor
        };
        if !gelesen {
            return if sp.letzter == letzter_vor {
                Ok(())
            } else {
                Err("ohne Lesen hat sich der letzte Frame geändert".to_string())
            };
        }
        let gelesene_stelle = (sp.pos() - 1) % 4_096;
        let stelle = ((sp.letzter.0 - 0.25) * 16_384.0).round() as u64;
        let epoche = (((-sp.letzter.1) / 0.01).round() as u32).saturating_sub(1);
        if stelle != gelesene_stelle || epoche != sp.epoche % 50 {
            return Err(format!(
                "gelesen an Stelle {} (Epoche {}), aber der Frame trägt Stelle {stelle} und Epoche {epoche}",
                sp.pos() - 1,
                sp.epoche
            ));
        }
        Ok(())
    }

    /// 60 Sprünge hintereinander, abwechselnd mit dem Block der neuen Stelle sofort im Ring (gerade Nummern) und
    /// erst nach 1 000 Frames (ungerade) — beides bei flachem Ring: Vor jedem Sprung bleiben von der alten Epoche 99
    /// Frames, kürzer als der Auslauf der Hülle. Jeder Frame wird geprüft ([`pruefe_frame`]); nach jedem Sprung muss die
    /// neue Epoche innerhalb von 3 500 Frames klingen.
    fn spruengefolge(alt: bool) -> Result<(), String> {
        let (mut sp, mut r) = spieler();
        if alt {
            sp.behalte_neuen_block = false;
            sp.halte_blende = false;
            sp.warte_auf_block = false;
        }
        fuelle_kodiert(&mut r, 0, 700, 0);
        sp.play(true);
        for k in 1..=60u32 {
            for _ in 0..600 {
                pruefe_frame(&mut sp)?;
            }
            let ziel = 7_000 + 13_001 * u64::from(k);
            sp.springe(ziel, k);
            let sofort = k % 2 == 0;
            if sofort {
                fuelle_kodiert(&mut r, ziel, 700, k);
            }
            for _ in 0..1_000 {
                pruefe_frame(&mut sp)?;
            }
            if !sofort {
                fuelle_kodiert(&mut r, ziel, 700, k);
            }
            let mut n = 0;
            while sp.gespielte_epoche != k {
                pruefe_frame(&mut sp)?;
                n += 1;
                if n > 3_500 {
                    return Err(format!(
                        "Sprung {k}: Die Epoche klingt nach 3 500 Frames noch nicht (Position {}, wartet: {})",
                        sp.pos(),
                        sp.wartet_auf_epoche
                    ));
                }
            }
        }
        Ok(())
    }

    /// Die Referenz ist der Frame selbst: Er trägt seine Stelle und seine Epoche (`kodiert`). Die Halte-Blende liest
    /// nichts.
    #[test]
    fn eine_folge_von_spruengen_gibt_keinen_frame_zweimal_und_keine_alte_epoche_aus() {
        assert_eq!(spruengefolge(false), Ok(()));
        let alt = spruengefolge(true);
        assert!(
            alt.as_ref().is_err_and(|grund| grund.contains("Sprung 2")),
            "die Kontrolle verliert den Block des zweiten Sprungs: {alt:?}"
        );
    }

    /// Ein Sprung, dessen Block spät kommt: tiefes altes Material (sechs Blöcke), der Block der neuen Stelle erst nach
    /// 3 000 Frames — wie ein Renderer, der unter dichten Sprüngen mit dem ersten Block hinterherkommt. `alt` schaltet
    /// alle drei Vorkehrungen ab.
    fn sprung_mit_spaetem_block(alt: bool) -> (Schnittspieler, RendererSeite, Vec<f32>) {
        let (mut sp, mut r) = spieler();
        if alt {
            sp.behalte_neuen_block = false;
            sp.halte_blende = false;
            sp.warte_auf_block = false;
        }
        for k in 0..6u64 {
            fuelle(&mut r, k * BLOCK_FRAMES as u64, BLOCK_FRAMES, 0, 0.5);
        }
        sp.play(true);
        for _ in 0..600 {
            sp.naechstes();
        }
        sp.springe(100_000, 1);
        let mut werte = Vec::new();
        for n in 0..8_000 {
            if n == 3_000 {
                fuelle(&mut r, 100_000, BLOCK_FRAMES, 1, -0.5);
                fuelle(&mut r, 100_000 + BLOCK_FRAMES as u64, BLOCK_FRAMES, 1, -0.5);
            }
            werte.push(sp.naechstes().0);
        }
        sp.melde();
        (sp, r, werte)
    }

    #[test]
    fn ein_sprung_wartet_mit_der_huelle_auf_den_block_der_neuen_stelle_und_hat_keine_anfangsstille()
    {
        let (sp, r, werte) = sprung_mit_spaetem_block(false);
        assert!(
            werte[2_900] > 0.49,
            "bis der Block da ist, klingt die alte Stelle weiter: {}",
            werte[2_900]
        );
        assert!(
            groesster_schritt(&werte) < 0.02,
            "kein Einbruch, auch nicht beim Wechsel: Stufe {}",
            groesster_schritt(&werte)
        );
        let stand = &r.stand;
        assert_eq!(
            stand.unterlauf_anfang.load(Ordering::Relaxed),
            0,
            "keine Anfangsstille: Der Block war da, als der Sprung auslöste"
        );
        assert_eq!(stand.unterlauf.load(Ordering::Relaxed), 0);
        assert_eq!(
            stand.halte_frames.load(Ordering::Relaxed),
            0,
            "das alte Material ging nicht aus"
        );
        assert_eq!(stand.anfang_klassen[0].load(Ordering::Relaxed), 1);
        assert!(
            *werte.last().unwrap() < -0.45,
            "der neue Ton klingt: {}",
            werte.last().unwrap()
        );
        assert!(
            sp.pos() > 100_000 && sp.pos() < 100_000 + 2 * BLOCK_FRAMES as u64,
            "aus dem ersten Block der neuen Stelle: {}",
            sp.pos()
        );

        let (_sp, r, werte) = sprung_mit_spaetem_block(true);
        assert_eq!(
            werte[2_900], 0.0,
            "die Kontrolle ist schon gesprungen und wartet"
        );
        let anfang = r.stand.unterlauf_anfang.load(Ordering::Relaxed);
        assert!(
            anfang > 500,
            "und wartet auf den Block: {anfang} Frames Anfangsstille"
        );
        assert_eq!(r.stand.anfang_klassen[2].load(Ordering::Relaxed), 1);
    }

    /// Die Schranke: Kommt der Block nie, fährt die Hülle nach drei Blöcken trotzdem, und der Sprung löst aus —
    /// der Weg des Decks hält den Spieler nicht an einem Renderer fest, der nicht liefert.
    #[test]
    fn ein_sprung_wartet_hoechstens_drei_bloecke_auf_seinen_block() {
        let (mut sp, mut r) = spieler();
        for k in 0..6u64 {
            fuelle(&mut r, k * BLOCK_FRAMES as u64, BLOCK_FRAMES, 0, 0.5);
        }
        sp.play(true);
        for _ in 0..600 {
            sp.naechstes();
        }
        sp.springe(100_000, 1);
        let mut werte = Vec::new();
        for _ in 0..9_500 {
            werte.push(sp.naechstes().0);
        }
        assert!(
            werte[6_000] > 0.49,
            "bis zur Schranke klingt die alte Stelle weiter: {}",
            werte[6_000]
        );
        assert!(
            werte[6_600] < 0.3,
            "danach fährt die Hülle: {}",
            werte[6_600]
        );
        assert_eq!(sp.pos(), 100_000, "der Sprung ist ausgelöst und wartet");
        sp.melde();
        assert!(r.stand.unterlauf_anfang.load(Ordering::Relaxed) > 0);
    }

    /// Hielte der Spieler ihn, stünde er an `von` für immer still.
    #[test]
    fn der_ruecksprung_der_schleife_behaelt_den_block_hinter_dem_ziel_nicht() {
        let (mut sp, mut r) = spieler();
        for k in 0..3u64 {
            fuelle(&mut r, k * BLOCK_FRAMES as u64, BLOCK_FRAMES, 0, 0.5);
        }
        sp.play(true);
        for _ in 0..2_500 {
            sp.naechstes();
        }
        // Der Kopf steht bei 2 500, die Naht bei 1 000 — dahinter: ein Sprung nach `von`, dieselbe Epoche.
        sp.setze_schleife(0, 1_000);
        for _ in 0..4 {
            fuelle(&mut r, 0, 1_000, 0, 0.5);
        }
        for _ in 0..4_000 {
            sp.naechstes();
        }
        assert!(
            sp.pos() < 1_000,
            "der Kopf steht in der Schleife und bleibt nicht an einem Block hinter dem Ziel hängen: {}",
            sp.pos()
        );
        sp.melde();
        assert_eq!(
            r.stand.sprung_neuer_block_in_hand.load(Ordering::Relaxed),
            0
        );
    }
    /// Scrubben schickt Sprung und Play wiederholt. Die alte Stelle hat genug Material:
    /// Nur die Transporthülle darf den Sprung auslösen, kein Unterlauf als Rettungsweg.
    #[test]
    fn play_haelt_einen_ausblendenden_sprung_nicht_an_altem_material_fest() {
        let (mut sp, mut r) = spieler();
        for k in 0..6u64 {
            fuelle(&mut r, k * BLOCK_FRAMES as u64, BLOCK_FRAMES, 0, 0.5);
        }
        sp.play(true);
        for _ in 0..600 {
            sp.naechstes();
        }
        sp.springe(100_000, 1);
        fuelle(&mut r, 100_000, BLOCK_FRAMES, 1, -0.5);
        fuelle(&mut r, 100_000 + BLOCK_FRAMES as u64, BLOCK_FRAMES, 1, -0.5);
        let mut werte = Vec::new();
        for n in 0..4_000 {
            if n % 10 == 0 {
                sp.play(true);
            }
            werte.push(sp.naechstes().0);
        }
        sp.melde();
        assert!(
            sp.pos() >= 100_000,
            "der Sprung bleibt nicht in der alten Epoche"
        );
        assert!(
            werte.last().is_some_and(|x| *x < -0.45),
            "die neue Stelle klingt"
        );
        assert_eq!(r.stand.sprung_ausgefuehrt.load(Ordering::Relaxed), 1);
        assert_eq!(r.stand.unterlauf_anfang.load(Ordering::Relaxed), 0);
        assert_eq!(
            r.stand.halte_frames.load(Ordering::Relaxed),
            0,
            "kein Unterlauf rettete den Sprung"
        );
    }

    #[test]
    fn play_vor_der_sprungbereitschaft_spielt_die_alte_stelle_weiter() {
        let (mut sp, mut r) = spieler();
        for k in 0..3u64 {
            fuelle(&mut r, k * BLOCK_FRAMES as u64, BLOCK_FRAMES, 0, 0.5);
        }
        sp.play(true);
        for _ in 0..600 {
            sp.naechstes();
        }
        sp.springe(100_000, 1);
        for _ in 0..100 {
            sp.play(true);
            assert!(
                sp.naechstes().0 > 0.45,
                "ohne neuen Block bleibt die alte Stelle hörbar"
            );
        }
        assert_eq!(sp.pos(), 700);
        assert!(!sp.sprung_faedelt);
    }

    #[test]
    fn pause_waehrend_der_sprungblende_startet_die_neue_stelle_nicht() {
        let (mut sp, mut r) = spieler();
        for k in 0..6u64 {
            fuelle(&mut r, k * BLOCK_FRAMES as u64, BLOCK_FRAMES, 0, 0.5);
        }
        sp.play(true);
        for _ in 0..600 {
            sp.naechstes();
        }
        sp.springe(100_000, 1);
        fuelle(&mut r, 100_000, BLOCK_FRAMES, 1, -0.5);
        for _ in 0..100 {
            sp.naechstes();
        }
        sp.play(false);
        let mut letzter = (0.0, 0.0);
        for _ in 0..3_000 {
            letzter = sp.naechstes();
        }
        assert_eq!(
            sp.pos(),
            100_000,
            "die gewählte neue Position bleibt stehen"
        );
        assert_eq!(letzter, (0.0, 0.0));
        assert!(!sp.laeuft);
        sp.play(true);
        for _ in 0..600 {
            letzter = sp.naechstes();
        }
        assert!(
            letzter.0 < -0.45,
            "ein neues Play startet die gewählte Stelle"
        );
    }
    fn positiver_pilot(frame: u64) -> (f32, f32) {
        (
            (2200 + frame % 521) as f32 / 32768.0,
            (3300 + frame % 997) as f32 / 32768.0,
        )
    }

    fn pilotblock(r: &mut RendererSeite, ab: u64, len: usize, epoche: u32) {
        let mut b = r.leer.pop().expect("eigener leerer Pilotblock");
        for n in 0..len {
            let (l, rechts) = positiver_pilot(ab + n as u64);
            b.daten[2 * n] = l;
            b.daten[2 * n + 1] = rechts;
        }
        b.ab = ab;
        b.len = len;
        b.epoche = epoche;
        assert!(r.voll.push(b).is_ok());
        r.stand
            .epoche_vorbereitet
            .fetch_max(epoche, Ordering::Release);
    }

    #[test]
    fn herkunft_veroeffentlicht_nur_den_wirklich_zurueckgegebenen_retryframe() {
        let (mut sp, mut r) = spieler();
        sp.aktiviere_herkunft();
        for ab in (0..6 * BLOCK_FRAMES).step_by(BLOCK_FRAMES) {
            pilotblock(&mut r, ab as u64, BLOCK_FRAMES, 0);
        }
        sp.play(true);
        for _ in 0..600 {
            sp.naechstes();
        }
        let ziel = 20_000;
        sp.springe(ziel, 1);
        for k in 0..2 {
            pilotblock(&mut r, ziel + (k * BLOCK_FRAMES) as u64, BLOCK_FRAMES, 1);
        }
        let mut gefunden = false;
        for _ in 0..3000 {
            let vor_frame = sp.pos;
            let vor_huelle = sp.huelle.wert();
            let pcm = sp.naechstes();
            if sp.ausgabe_herkunft()
                == (super::super::herkunft::FrameHerkunft::Schnitt {
                    epoche: 1,
                    frame: ziel,
                })
            {
                assert_ne!(vor_frame, ziel);
                assert!(vor_huelle > 0.0, "Sprung geschieht erst im inneren Retry");
                assert_eq!(sp.pos, ziel + 1);
                assert_eq!(sp.letzter, positiver_pilot(ziel));
                assert!(
                    pcm.0 > 0.0 && pcm.1 > 0.0,
                    "kein verworfener Nullframe als Epochframe"
                );
                assert_ne!(
                    sp.ausgabe_herkunft(),
                    super::super::herkunft::FrameHerkunft::Schnitt {
                        epoche: 0,
                        frame: vor_frame,
                    }
                );
                gefunden = true;
                break;
            }
        }
        assert!(gefunden, "echter Hüllnull-Retry wurde erreicht");
    }

    fn huellende_pilot(alt: bool, flach: bool, ziel: u64) -> (Vec<(f32, f32)>, usize) {
        let (mut sp, mut r) = spieler();
        let alte_frames = if flach { 700 } else { 6 * BLOCK_FRAMES };
        for ab in (0..alte_frames).step_by(BLOCK_FRAMES) {
            pilotblock(&mut r, ab as u64, (alte_frames - ab).min(BLOCK_FRAMES), 0);
        }
        sp.play(true);
        for _ in 0..600 {
            sp.naechstes();
        }
        sp.springe(ziel, 1);
        for k in 0..2 {
            pilotblock(&mut r, ziel + (k * BLOCK_FRAMES) as u64, BLOCK_FRAMES, 1);
        }
        let mut pcm = Vec::new();
        let mut erster_neuer = None;
        for i in 0..3000 {
            pcm.push(if alt {
                sp.naechstes_alt_huellende()
            } else {
                sp.naechstes()
            });
            if sp.gespielte_epoche == 1 {
                if let Some(erster) = erster_neuer {
                    assert_eq!(sp.pos(), ziel + 1 + (i - erster) as u64);
                    assert_eq!(sp.letzter, positiver_pilot(sp.pos() - 1));
                } else {
                    erster_neuer = Some(i);
                    assert_eq!(sp.pos(), ziel + 1, "erster wirklich gelesener Zielframe");
                    assert_eq!(sp.letzter, positiver_pilot(ziel));
                }
            }
        }
        sp.melde();
        assert_eq!(r.stand.unterlauf.load(Ordering::Relaxed), 0);
        assert_eq!(r.stand.unterlauf_anfang.load(Ordering::Relaxed), 0);
        assert_eq!(r.stand.verloren.load(Ordering::Relaxed), 0);
        assert_eq!(r.stand.sprung_ausgefuehrt.load(Ordering::Relaxed), 1);
        assert_eq!(r.stand.anfang_klassen[0].load(Ordering::Relaxed), 1);
        if flach {
            assert!(r.stand.halte_frames.load(Ordering::Relaxed) > 1500);
        } else {
            assert_eq!(r.stand.halte_frames.load(Ordering::Relaxed), 0);
        }
        (pcm, erster_neuer.expect("echter Zielframe wurde gelesen"))
    }

    #[test]
    fn beide_native_seekziele_haben_keinen_huellen_nullframe() {
        for (wav_frame, ziel) in [(917_162u64, 36_000u64), (923_882, 0)] {
            for flach in [false, true] {
                let (alt, alt_neu) = huellende_pilot(true, flach, ziel);
                let (fix, fix_neu) = huellende_pilot(false, flach, ziel);
                let nullen = alt
                    .iter()
                    .enumerate()
                    .filter(|(_, (l, r))| *l == 0.0 && *r == 0.0)
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>();
                assert_eq!(
                    nullen,
                    vec![alt_neu - 1],
                    "echter alter Spieler: WAV-Bezug {wav_frame}"
                );
                assert_eq!(fix_neu + 1, alt_neu, "Zielframe im selben Einrastframe");
                assert!(
                    fix.iter().all(|(l, r)| l.is_finite()
                        && r.is_finite()
                        && *l > 0.0
                        && *r > 0.00000001)
                );
                for i in 0..fix_neu {
                    assert_eq!(fix[i].0.to_bits(), alt[i].0.to_bits());
                    assert_eq!(fix[i].1.to_bits(), alt[i].1.to_bits());
                }
                for i in fix_neu..fix.len() - 1 {
                    assert_eq!(fix[i].0.to_bits(), alt[i + 1].0.to_bits());
                    assert_eq!(fix[i].1.to_bits(), alt[i + 1].1.to_bits());
                }
            }
        }
    }

    #[test]
    fn huellende_ohne_sprung_pause_und_echter_unterlauf_bleiben_bitgleich() {
        let (mut alt, mut ra) = spieler();
        let (mut fix, mut rf) = spieler();
        for k in 0..3 {
            pilotblock(&mut ra, (k * BLOCK_FRAMES) as u64, BLOCK_FRAMES, 0);
            pilotblock(&mut rf, (k * BLOCK_FRAMES) as u64, BLOCK_FRAMES, 0);
        }
        for i in 0..10_000 {
            if i == 100 || i == 1600 {
                alt.play(true);
                fix.play(true);
            } else if i == 600 {
                alt.play(false);
                fix.play(false);
            }
            let a = alt.naechstes_alt_huellende();
            let f = fix.naechstes();
            assert_eq!(a.0.to_bits(), f.0.to_bits());
            assert_eq!(a.1.to_bits(), f.1.to_bits());
            assert_eq!(alt.pos(), fix.pos());
        }
        alt.melde();
        fix.melde();
        let loch = rf.stand.unterlauf.load(Ordering::Relaxed);
        assert!(loch > 0, "echter fehlender Block wird weiterhin gezählt");
        assert_eq!(ra.stand.unterlauf.load(Ordering::Relaxed), loch);
    }

    #[test]
    fn huellende_ohne_neuen_block_bleibt_echte_anfangsstille_bitgleich() {
        let (mut alt, mut ra) = spieler();
        let (mut fix, mut rf) = spieler();
        for k in 0..6 {
            pilotblock(&mut ra, (k * BLOCK_FRAMES) as u64, BLOCK_FRAMES, 0);
            pilotblock(&mut rf, (k * BLOCK_FRAMES) as u64, BLOCK_FRAMES, 0);
        }
        alt.play(true);
        fix.play(true);
        for _ in 0..600 {
            alt.naechstes_alt_huellende();
            fix.naechstes();
        }
        alt.springe(100_000, 1);
        fix.springe(100_000, 1);
        for _ in 0..10_000 {
            let a = alt.naechstes_alt_huellende();
            let f = fix.naechstes();
            assert_eq!(a.0.to_bits(), f.0.to_bits());
            assert_eq!(a.1.to_bits(), f.1.to_bits());
            assert_eq!(alt.pos(), fix.pos());
        }
        alt.melde();
        fix.melde();
        let warten = rf.stand.unterlauf_anfang.load(Ordering::Relaxed);
        assert!(
            warten > 0,
            "fehlendes neues PCM bleibt tatsächliche Anfangsstille"
        );
        assert_eq!(ra.stand.unterlauf_anfang.load(Ordering::Relaxed), warten);
    }

    #[test]
    fn huellende_bewegt_den_laufenden_master_nur_einmal_pro_ausgabeframe() {
        let (mut alt, mut ra) = spieler();
        let (mut fix, mut rf) = spieler();
        for k in 0..6 {
            pilotblock(&mut ra, (k * BLOCK_FRAMES) as u64, BLOCK_FRAMES, 0);
            pilotblock(&mut rf, (k * BLOCK_FRAMES) as u64, BLOCK_FRAMES, 0);
        }
        alt.play(true);
        fix.play(true);
        for _ in 0..600 {
            alt.naechstes_alt_huellende();
            fix.naechstes();
        }
        let ziel = 36_000;
        alt.setze_master_db(-9.0);
        fix.setze_master_db(-9.0);
        alt.springe(ziel, 1);
        fix.springe(ziel, 1);
        pilotblock(&mut ra, ziel, BLOCK_FRAMES, 1);
        pilotblock(&mut rf, ziel, BLOCK_FRAMES, 1);
        let mut wechsel = None;
        let mut alte_erstprobe = false;
        for i in 0..3000 {
            let mut erwarteter_master = fix.master.clone();
            let m = erwarteter_master.naechstes();
            let f = fix.naechstes();
            let a = alt.naechstes_alt_huellende();
            assert_eq!(
                fix.master.wert().to_bits(),
                m.to_bits(),
                "Master läuft genau einmal"
            );
            assert_eq!(
                alt.master.wert().to_bits(),
                m.to_bits(),
                "gleiche Ausgabeuhr auch im ALT"
            );
            if fix.gespielte_epoche == 1 && alt.gespielte_epoche == 0 {
                assert!(wechsel.is_none());
                assert_eq!(a, (0.0, 0.0));
                let mut erwartete_huelle = Glaetter::neu(SR, TAU_HUELLE_MS, 0.0);
                erwartete_huelle.setze_ziel(1.0);
                let h = erwartete_huelle.naechstes();
                assert_eq!(fix.huelle.wert().to_bits(), h.to_bits());
                let (l, r) = positiver_pilot(ziel);
                assert_eq!(f.0.to_bits(), (l * h * m).to_bits());
                assert_eq!(f.1.to_bits(), (r * h * m).to_bits());
                assert_eq!(fix.pos(), ziel + 1);
                let naechster_master = erwarteter_master.naechstes();
                wechsel = Some((i, h, m, naechster_master, f));
            } else if let Some((frame, h, m_vor, m_nach, erstes_fix)) = wechsel
                && i == frame + 1
            {
                let (l, r) = positiver_pilot(ziel);
                assert_eq!(
                    alt.pos(),
                    ziel + 1,
                    "ALT liest sein erstes Ziel einen Frame später"
                );
                assert_eq!(a.0.to_bits(), (l * h * m_nach).to_bits());
                assert_eq!(a.1.to_bits(), (r * h * m_nach).to_bits());
                assert_ne!(
                    m_vor.to_bits(),
                    m_nach.to_bits(),
                    "Masterrampe ist tatsächlich aktiv"
                );
                assert_ne!(
                    a.1.to_bits(),
                    erstes_fix.1.to_bits(),
                    "Frameverschiebung braucht ihre eigene Masterzeit"
                );
                alte_erstprobe = true;
            }
        }
        assert!(wechsel.is_some() && alte_erstprobe);
    }

    #[test]
    fn huellende_erfindet_bei_falschem_zielblock_keine_pcm_anwendung() {
        // Bereitschaft ist nur eine Epoche; tatsächliche Blocklage und Epoche prüft
        // weiterhin der reale lies_frame-Pfad.
        for (block_epoche, versatz) in [(1u32, 512u64), (2, 0)] {
            let (mut sp, mut r) = spieler();
            for k in 0..6 {
                pilotblock(&mut r, (k * BLOCK_FRAMES) as u64, BLOCK_FRAMES, 0);
            }
            sp.play(true);
            for _ in 0..600 {
                sp.naechstes();
            }
            let ziel = 36_000;
            sp.springe(ziel, 1);
            pilotblock(&mut r, ziel + versatz, BLOCK_FRAMES, block_epoche);
            assert!(sp.block_ist_da(1), "wirklich veröffentlichte Bereitschaft");
            let mut erste_stille = false;
            for _ in 0..3000 {
                let out = sp.naechstes();
                if sp.epoche == 1 {
                    assert_eq!(out, (0.0, 0.0), "kein gültiges Ziel-PCM vorhanden");
                    assert_eq!(sp.pos(), ziel, "kein erfundener Quellenadvance");
                    assert_eq!(sp.gespielte_epoche, 0, "keine neue PCM-Epoche gespielt");
                    assert!(sp.wartet_auf_epoche);
                    assert_eq!(
                        sp.anfang_lokal, 1,
                        "echte Stille schon im Terminalframe erfasst"
                    );
                    erste_stille = true;
                    break;
                }
                assert!(out.0 > 0.0 && out.1 > 0.0);
            }
            assert!(
                erste_stille,
                "Sprung ist am Hüllenende tatsächlich ausgeführt"
            );
            assert_eq!(sp.naechstes(), (0.0, 0.0));
            sp.melde();
            assert_eq!(r.stand.unterlauf_anfang.load(Ordering::Relaxed), 2);
            assert_eq!(r.stand.epoche_gespielt.load(Ordering::Relaxed), 0);
            assert_eq!(r.stand.pos.load(Ordering::Relaxed), ziel);
            assert_eq!(r.stand.unterlauf.load(Ordering::Relaxed), 0);
            assert_eq!(r.stand.verloren.load(Ordering::Relaxed), 0);
        }
    }

    /// Der Dauerton der Stufenmessung (`schnitt_renderer::tests::stufe_quelle`): 110 Hz, Spitze 0,5, links Sinus und
    /// rechts Kosinus. Der natürliche Schritt von Sample zu Sample ist 0,007 199.
    fn ton(pos: u64) -> (f32, f32) {
        let phase = 2.0 * std::f64::consts::PI * 110.0 / 48_000.0 * pos as f64;
        ((0.5 * phase.sin()) as f32, (0.5 * phase.cos()) as f32)
    }

    const TON_SCHRITT: f32 = 0.007_199;

    /// Ein Block des Dauertons mit einem Faktor je Kanal — der Stand einer Spur (Pegel, Panorama, Stumm).
    fn fuelle_ton(r: &mut RendererSeite, ab: u64, len: usize, epoche: u32, faktor: (f32, f32)) {
        let mut b = r.leer.pop().expect("ein leerer Block");
        for n in 0..len {
            let (l, rechts) = ton(ab + n as u64);
            b.daten[n * 2] = l * faktor.0;
            b.daten[n * 2 + 1] = rechts * faktor.1;
        }
        b.ab = ab;
        b.len = len;
        b.epoche = epoche;
        assert!(r.voll.push(b).is_ok(), "Platz im Voll-Ring");
        r.stand
            .epoche_vorbereitet
            .fetch_max(epoche, Ordering::Release);
    }

    /// Der grösste Schritt je Kanal über eine Folge von Frames.
    fn groesster_schritt_stereo(frames: &[(f32, f32)]) -> (f32, f32) {
        frames.windows(2).fold((0.0f32, 0.0f32), |(l, r), w| {
            (
                l.max((w[1].0 - w[0].0).abs()),
                r.max((w[1].1 - w[0].1).abs()),
            )
        })
    }

    fn schritt(sp: &mut Schnittspieler, vorher: bool) -> (f32, f32) {
        if vorher {
            sp.naechstes_vor_0574()
        } else {
            sp.naechstes()
        }
    }

    /// Ein Wechsel des Stands am Dauerton: 3 000 Frames Anlauf (die Hülle steht danach eingerastet auf eins), dann
    /// gilt ab `stelle` der neue Stand `neu`; der alte ist `(1, 1)`. Gibt die Frames ab 3 000 zurück.
    fn stand_wechsel(
        vorher: bool,
        stelle: u64,
        alt_bis: u64,
        neu_ab: u64,
        neu: (f32, f32),
    ) -> (Schnittspieler, RendererSeite, Vec<(f32, f32)>) {
        let (mut sp, mut r) = spieler();
        let mut ab = 0;
        while ab < alt_bis {
            let len = ((alt_bis - ab) as usize).min(BLOCK_FRAMES);
            fuelle_ton(&mut r, ab, len, 0, (1.0, 1.0));
            ab += len as u64;
        }
        sp.play(true);
        for _ in 0..3_000 {
            schritt(&mut sp, vorher);
        }
        sp.epoche(1, stelle);
        for k in 0..3u64 {
            fuelle_ton(
                &mut r,
                neu_ab + k * BLOCK_FRAMES as u64,
                BLOCK_FRAMES,
                1,
                neu,
            );
        }
        let mut frames = Vec::new();
        for _ in 3_000..(stelle + 4_000) {
            frames.push(schritt(&mut sp, vorher));
        }
        (sp, r, frames)
    }

    // Die Haufenmessung umfasst die Frames, nicht Aufbau/Ergebnisallokation.
    struct DiagnoseLauf {
        frames: Vec<(u32, u32, u64)>,
        arten: [u32; 6],
        stufen: [u32; 3],
        heap: (u64, u64),
    }
    fn diagnose_wechsel(
        aktiv: u8,
        stelle: u64,
        alt_bis: u64,
        neu_ab: u64,
        abloesen: bool,
    ) -> DiagnoseLauf {
        use super::super::blendenbeleg::Art;
        let (mut sp, mut r) = spieler();
        if aktiv > 0 {
            sp.aktiviere_herkunft();
        }
        if aktiv > 1 {
            sp.aktiviere_blendenbeleg();
        }
        let mut ab = 0;
        while ab < alt_bis {
            let len = ((alt_bis - ab) as usize).min(BLOCK_FRAMES);
            fuelle_ton(&mut r, ab, len, 0, (1.0, 1.0));
            ab += len as u64;
        }
        sp.play(true);
        for _ in 0..3000 {
            sp.naechstes();
        }
        sp.epoche(1, stelle);
        for k in 0..3u64 {
            fuelle_ton(
                &mut r,
                neu_ab + k * BLOCK_FRAMES as u64,
                BLOCK_FRAMES,
                1,
                (0.25, 0.5),
            );
        }
        let mut aus = Vec::with_capacity(6000);
        let mut arten = [0u32; 6];
        crate::haufenzaehler::nullen();
        for n in 3000..stelle + 4000 {
            if abloesen && n == 3600 {
                sp.epoche(2, 3677);
                for k in 0..3u64 {
                    fuelle_ton(
                        &mut r,
                        3677 + k * BLOCK_FRAMES as u64,
                        BLOCK_FRAMES,
                        2,
                        (0.75, 0.0),
                    );
                }
            }
            let (l, rechts) = sp.naechstes();
            aus.push((l.to_bits(), rechts.to_bits(), sp.pos()));
            if aktiv > 1 {
                if let Some(f) = sp.ausgabe_blendenbeleg() {
                    let i = match f.blende.art {
                        Art::Rein => 0,
                        Art::Material => 1,
                        Art::Versatz => 2,
                        Art::Stille => 3,
                    };
                    arten[i] += 1;
                    if f.blende.flags & super::super::blendenbeleg::HARTER_ANLASS != 0 {
                        arten[5] += 1;
                    }
                } else {
                    arten[4] += 1;
                }
            }
        }
        let heap = (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben(),
        );
        DiagnoseLauf {
            frames: aus,
            arten,
            stufen: sp.stufen,
            heap,
        }
    }

    #[test]
    fn zusatzbeleg_aendert_keine_bits_ueber_material_versatz_harten_wechsel_und_abloesung() {
        for (stelle, alt_bis, neu_ab, abloesen, fall) in [
            (3477, 6144, 3477, false, 1),
            (3477, 4096, 3477, false, 1),
            (4096, 4096, 3600, false, 2),
            (4096, 4096, 4096, false, 5),
            (3477, 6144, 3477, true, 1),
        ] {
            let ohne = diagnose_wechsel(0, stelle, alt_bis, neu_ab, abloesen);
            let r03 = diagnose_wechsel(1, stelle, alt_bis, neu_ab, abloesen);
            let mit = diagnose_wechsel(2, stelle, alt_bis, neu_ab, abloesen);
            assert_eq!(ohne.frames, r03.frames);
            assert_eq!(ohne.frames, mit.frames);
            assert_eq!(ohne.stufen, mit.stufen);
            assert_eq!(mit.heap, (0, 0));
            assert!(mit.arten[fall] > 0);
            assert_eq!(mit.arten[4], 0);
            assert!(mit.frames.iter().any(|x| f32::from_bits(x.0).abs() > 0.01));
            if alt_bis == 4096 && stelle == 3477 {
                assert!(
                    mit.arten[2] > 0,
                    "Material geht in gehaltenen Versatz ueber"
                );
            }
            if abloesen {
                assert_eq!(mit.stufen[0], 2);
            }
        }
    }

    /// Fall 1, die Überblendung: Der alte Block trägt die Stelle — sie liegt mitten in ihm, wie im Lauf (die
    /// Wechselstelle ist `Kopf + vier Blöcke`, nie eine Blockgrenze). Stumm (der härteste Faktor) und ein Panorama von
    /// der Mitte ganz nach rechts: Der grösste Schritt bleibt unter dem Dreifachen des natürlichen, die Position rückt
    /// in jedem Frame vor, und am Ende der Blende steht Bit für Bit der neue Block — die zweite Hand ist zurück.
    #[test]
    fn ein_wechsel_des_stands_mitten_im_block_blendet_aus_dem_alten_material() {
        for neu in [(0.0, 0.0), (0.0, 1.0), (0.25, 1.0)] {
            // Die Stelle 3 477 liegt links nahe am Scheitel des Tons (Periode 436,4 Frames).
            let (sp, r, frames) = stand_wechsel(false, 3_477, 6_144, 3_477, neu);
            let (l, rechts) = groesster_schritt_stereo(&frames);
            assert!(
                l <= 3.0 * TON_SCHRITT && rechts <= 3.0 * TON_SCHRITT,
                "{neu:?}: ein Knack, grösster Schritt links {l}, rechts {rechts}"
            );
            assert_eq!(
                sp.stufen,
                [1, 0, 0],
                "{neu:?}: eine Überblendung aus der zweiten Hand"
            );
            assert_eq!(
                sp.pos(),
                3_477 + 4_000,
                "{neu:?}: kein Frame ohne Vorrücken"
            );
            assert!(
                !sp.blendet && sp.alt.is_none(),
                "{neu:?}: die Blende ist zu Ende"
            );
            for (i, &(l, rechts)) in frames.iter().enumerate().skip(477 + 2_300) {
                let (tl, tr) = ton(3_000 + i as u64);
                assert_eq!(
                    (l.to_bits(), rechts.to_bits()),
                    ((tl * neu.0).to_bits(), (tr * neu.1).to_bits()),
                    "{neu:?}: Frame {i} ist nicht Bit für Bit der neue Stand"
                );
            }
            // `voll.slots()` am Producer zählt die freien Plätze: Was nicht im Voll-Ring liegt, ist zurück beim
            // Renderer — bis auf den einen Block in der Hand. Die zweite Hand hält nichts mehr.
            assert_eq!(
                r.leer.slots() + 1,
                r.voll.slots(),
                "{neu:?}: alle Blöcke bis auf den in der Hand sind im Umlauf"
            );
            assert_eq!(r.stand.verloren.load(Ordering::Relaxed), 0);

            let (_, _, hart) = stand_wechsel(true, 3_477, 6_144, 3_477, neu);
            let (l, rechts) = groesster_schritt_stereo(&hart);
            assert!(
                l.max(rechts) > 10.0 * TON_SCHRITT,
                "{neu:?}: die Kontrolle misst die Stufe nicht ({l}, {rechts})"
            );
        }
    }

    /// Altes Material hinter der Stelle gibt es nicht; der Versatz kommt aus dem einen Frame, den beide tragen, und
    /// klingt aus. Stetig, und am Ende steht der neue Block.
    #[test]
    fn ein_wechsel_des_stands_an_der_blockgrenze_des_alten_klingt_aus_dem_letzten_frame_aus() {
        let neu = (0.0, 1.0);
        // Die Stelle 4 096 (zwei Blöcke) ist das Ende des alten Materials; der neue Block beginnt bei 3 600.
        let (sp, _r, frames) = stand_wechsel(false, 4_096, 4_096, 3_600, neu);
        let (l, rechts) = groesster_schritt_stereo(&frames);
        assert!(
            l <= 3.0 * TON_SCHRITT && rechts <= 3.0 * TON_SCHRITT,
            "ein Knack, grösster Schritt links {l}, rechts {rechts}"
        );
        assert_eq!(sp.stufen, [0, 1, 0], "der Versatz aus dem Frame davor");
        assert_eq!(sp.pos(), 4_096 + 4_000);
        assert!(!sp.blendet && sp.alt.is_none());
        let (l, rechts) = *frames.last().unwrap();
        let (tl, tr) = ton(sp.pos() - 1);
        assert_eq!(
            (l.to_bits(), rechts.to_bits()),
            ((tl * neu.0).to_bits(), (tr * neu.1).to_bits()),
            "am Ende steht Bit für Bit der neue Stand"
        );

        let (_, _, hart) = stand_wechsel(true, 4_096, 4_096, 3_600, neu);
        let (l, rechts) = groesster_schritt_stereo(&hart);
        assert!(
            l.max(rechts) > 10.0 * TON_SCHRITT,
            "die Kontrolle misst die Stufe nicht ({l}, {rechts})"
        );
    }

    /// Fall 3: Das alte Material endet genau dort, wo das neue beginnt. Kein Frame, den beide tragen. Der Test hält
    /// fest, dass der Spieler dort nichts erfindet (eine Vorhersage legte auch auf einen Wechsel ohne Wertänderung
    /// einen Versatz).
    #[test]
    fn ein_wechsel_des_stands_ohne_gemeinsamen_frame_bleibt_wie_er_war() {
        let neu = (0.0, 1.0);
        let (sp, _r, jetzt) = stand_wechsel(false, 4_096, 4_096, 4_096, neu);
        let (_, _, vorher) = stand_wechsel(true, 4_096, 4_096, 4_096, neu);
        assert_eq!(sp.stufen, [0, 0, 1]);
        assert!(!sp.blendet);
        assert_eq!(jetzt.len(), vorher.len());
        for (i, (a, b)) in jetzt.iter().zip(&vorher).enumerate() {
            assert_eq!(
                (a.0.to_bits(), a.1.to_bits()),
                (b.0.to_bits(), b.1.to_bits()),
                "Frame {i}"
            );
        }
    }

    /// Eine Blende löst die andere ab: zwei Wechsel im Abstand von 200 Frames — weit vor dem Ende der ersten
    /// Blende (rund 2 200 Frames). Keine Blende bleibt hängen, kein Block in der zweiten Hand.
    #[test]
    fn eine_blende_die_eine_laufende_abloest_bleibt_stetig_und_endet_auf_dem_letzten_stand() {
        let (mut sp, mut r) = spieler();
        for k in 0..3u64 {
            fuelle_ton(&mut r, k * BLOCK_FRAMES as u64, BLOCK_FRAMES, 0, (1.0, 1.0));
        }
        sp.play(true);
        for _ in 0..3_000 {
            sp.naechstes();
        }
        // Erst der Stand 1 ab 3 477, dann — der Renderer hat ihn bis 5 525 gerechnet — der Stand 2 ab 3 677.
        sp.epoche(1, 3_477);
        fuelle_ton(&mut r, 3_477, BLOCK_FRAMES, 1, (0.0, 1.0));
        let mut frames = Vec::new();
        for _ in 3_000..3_600 {
            frames.push(sp.naechstes());
        }
        sp.epoche(2, 3_677);
        for k in 0..3u64 {
            fuelle_ton(
                &mut r,
                3_677 + k * BLOCK_FRAMES as u64,
                BLOCK_FRAMES,
                2,
                (1.0, 0.0),
            );
        }
        for _ in 3_600..8_000 {
            frames.push(sp.naechstes());
        }
        let (l, rechts) = groesster_schritt_stereo(&frames);
        assert!(
            l <= 3.0 * TON_SCHRITT && rechts <= 3.0 * TON_SCHRITT,
            "ein Knack, grösster Schritt links {l}, rechts {rechts}"
        );
        assert_eq!(sp.stufen, [2, 0, 0], "zwei Überblendungen");
        assert_eq!(sp.pos(), 8_000, "kein Frame ohne Vorrücken");
        assert!(!sp.blendet && sp.alt.is_none());
        for (i, &(l, rechts)) in frames.iter().enumerate().skip(677 + 2_300) {
            let (tl, tr) = ton(3_000 + i as u64);
            assert_eq!(
                (l.to_bits(), rechts.to_bits()),
                ((tl * 1.0).to_bits(), (tr * 0.0).to_bits()),
                "Frame {i} ist nicht Bit für Bit der letzte Stand"
            );
        }
        sp.melde();
        assert_eq!(r.stand.unterlauf.load(Ordering::Relaxed), 0);
        assert_eq!(r.stand.verloren.load(Ordering::Relaxed), 0);
    }

    /// Ein Lauf ohne Wechsel des Stands, mit allem, was der Spieler sonst tut: Blockgrenzen, eine Fahrt des
    /// Flächen-Masters, Pause und Play, ein Sprung mit neuer Epoche, eine Schleife samt Naht, ein Unterlauf am Ende.
    /// Gibt je Frame die Bits beider Kanäle und die Position zurück.
    fn lauf_ohne_wechsel(vorher: bool) -> (Vec<(u32, u32, u64)>, u64, [u32; 3]) {
        let (mut sp, mut r) = spieler();
        for k in 0..5u64 {
            pilotblock(&mut r, k * BLOCK_FRAMES as u64, BLOCK_FRAMES, 0);
        }
        let mut aus = Vec::new();
        for n in 0..24_000u32 {
            match n {
                0 => sp.play(true),
                1_500 => sp.setze_master_db(-9.0),
                3_000 => sp.play(false),
                3_700 => sp.play(true),
                6_000 => {
                    sp.springe(50_000, 1);
                    for k in 0..3u64 {
                        pilotblock(&mut r, 50_000 + k * BLOCK_FRAMES as u64, BLOCK_FRAMES, 1);
                    }
                }
                // Die Schleife 50 000 .. 53 000 in der Epoche des Sprungs; der Renderer legt die Runden nach.
                9_000 => {
                    sp.setze_schleife(50_000, 53_000);
                    for _ in 0..4 {
                        pilotblock(&mut r, 50_000, BLOCK_FRAMES, 1);
                        pilotblock(&mut r, 50_000 + BLOCK_FRAMES as u64, 952, 1);
                    }
                }
                _ => {}
            }
            let (l, rechts) = schritt(&mut sp, vorher);
            aus.push((l.to_bits(), rechts.to_bits(), sp.pos()));
        }
        sp.melde();
        (aus, r.stand.unterlauf.load(Ordering::Relaxed), sp.stufen)
    }

    /// Ohne Wechsel des Stands kein Bit anders.
    ///
    /// Kontrolle im selben Test: Der Lauf klingt, springt, wickelt und läuft leer (sonst vergliche er Stille mit
    /// Stille) — und die Blende hat in ihm nie begonnen.
    #[test]
    fn ohne_wechsel_des_stands_bleibt_jedes_bit_wie_vor_der_blende() {
        let (jetzt, unterlauf_jetzt, stufen) = lauf_ohne_wechsel(false);
        let (vorher, unterlauf_vorher, _) = lauf_ohne_wechsel(true);
        assert_eq!(jetzt.len(), 24_000);
        assert_eq!(
            stufen,
            [0, 0, 0],
            "ohne Wechsel des Stands beginnt keine Blende"
        );
        for (i, (a, b)) in jetzt.iter().zip(&vorher).enumerate() {
            assert_eq!(a, b, "Frame {i}: (links, rechts, Position)");
        }
        assert_eq!(unterlauf_jetzt, unterlauf_vorher);
        assert!(unterlauf_jetzt > 0, "der Lauf hat sein hartes Ende");
        assert!(
            jetzt.iter().filter(|f| f32::from_bits(f.0) != 0.0).count() > 15_000,
            "der Lauf klingt"
        );
        assert!(
            jetzt.iter().any(|f| f.2 > 50_000) && jetzt.windows(2).any(|w| w[1].2 < w[0].2),
            "er springt und wickelt an der Naht"
        );
    }

    /// Ein Lauf mit drei Wechseln des Stands — je einer für jeden Fall der Blende —, dessen Material von der Epoche
    /// nicht abhängt (`gleich`) oder in jeder Epoche um ein Tausendstel anders ist. Mit Herkunftsbeleg.
    fn lauf_mit_wechseln(vorher: bool, gleich: bool) -> (Vec<(u32, u32, bool)>, [u32; 3]) {
        let (mut sp, mut r) = spieler();
        sp.aktiviere_herkunft();
        let block = |r: &mut RendererSeite, ab: u64, len: usize, epoche: u32| {
            let mut b = r.leer.pop().expect("ein leerer Block");
            let faktor = if gleich {
                1.0
            } else {
                1.0 - 0.001 * epoche as f32
            };
            for n in 0..len {
                let (l, rechts) = positiver_pilot(ab + n as u64);
                b.daten[2 * n] = l * faktor;
                b.daten[2 * n + 1] = rechts * faktor;
            }
            b.ab = ab;
            b.len = len;
            b.epoche = epoche;
            assert!(r.voll.push(b).is_ok());
            r.stand
                .epoche_vorbereitet
                .fetch_max(epoche, Ordering::Release);
        };
        // Epoche 0 bis 6 144; Epoche 1 ab 3 477 (mitten im Block: Fall 1) bis 5 525; Epoche 2 ab 5 000 (ihr Block
        // beginnt vor dem Ende des alten bei 5 525, die Stelle ist dieses Ende: Fall 2) bis 7 048; Epoche 3 ab 7 048
        // (kein gemeinsamer Frame: Fall 3).
        for k in 0..3u64 {
            block(&mut r, k * BLOCK_FRAMES as u64, BLOCK_FRAMES, 0);
        }
        block(&mut r, 3_477, BLOCK_FRAMES, 1);
        block(&mut r, 5_000, BLOCK_FRAMES, 2);
        block(&mut r, 7_048, BLOCK_FRAMES, 3);
        sp.play(true);
        let mut aus = Vec::new();
        for n in 0..9_000u32 {
            match n {
                3_000 => sp.epoche(1, 3_477),
                5_200 => sp.epoche(2, 5_525),
                6_500 => sp.epoche(3, 7_048),
                _ => {}
            }
            let (l, rechts) = schritt(&mut sp, vorher);
            let unbekannt =
                sp.ausgabe_herkunft() == super::super::herkunft::FrameHerkunft::Unbekannt;
            aus.push((l.to_bits(), rechts.to_bits(), unbekannt));
        }
        assert_eq!(sp.pos(), 9_000, "kein Frame ohne Vorrücken");
        (aus, sp.stufen)
    }

    /// Ein Wechsel des Stands, bei dem das Material gleich ist, ändert kein Bit. Wo alt und neu Sample für Sample
    /// gleich sind, wird nicht gemischt.
    #[test]
    fn ein_wechsel_des_stands_mit_gleichem_material_aendert_kein_bit_und_keine_herkunft() {
        let (jetzt, stufen) = lauf_mit_wechseln(false, true);
        let (vorher, _) = lauf_mit_wechseln(true, true);
        assert_eq!(stufen, [1, 1, 1], "jeder Fall der Blende kam einmal vor");
        assert_eq!(jetzt.len(), 9_000);
        for (i, (a, b)) in jetzt.iter().zip(&vorher).enumerate() {
            assert_eq!(a, b, "Frame {i}: (links, rechts, Herkunft unbekannt)");
            assert!(!a.2, "Frame {i} hat seine Herkunft verloren");
        }

        let (jetzt, stufen) = lauf_mit_wechseln(false, false);
        let (vorher, _) = lauf_mit_wechseln(true, false);
        assert_eq!(stufen, [1, 1, 1]);
        let mut anders = 0;
        for (i, (a, b)) in jetzt.iter().zip(&vorher).enumerate() {
            assert!(
                !b.2,
                "Frame {i}: der Weg ohne Blende kennt jede Quellstelle"
            );
            if (a.0, a.1) != (b.0, b.1) {
                anders += 1;
                assert!(
                    a.2,
                    "Frame {i} ist gemischt und behauptet trotzdem eine Quellstelle"
                );
            }
        }
        assert!(
            anders > 1_000,
            "mit anderem Material mischt die Blende: nur {anders} Frames weichen ab"
        );
    }

    /// Die Kosten: Rechenzeit des Spielers je Frame. Gemessen wird die schnellste von 396 Runden zu 1 024 Frames.
    ///
    /// Die Schranken sind grob und gelten dem Budget, nicht der Uhr.
    #[test]
    #[ignore = "Zeitmessung, läuft im Messfenster: cargo test --release --bin hades-engine -- --ignored --nocapture --test-threads=1 die_blende_des_stands"]
    fn die_blende_des_stands_kostet_je_frame_wenige_nanosekunden() {
        use std::time::Instant;
        const RUNDE: usize = 1_024;
        let messe = |art: u8| -> f64 {
            let (mut sp, mut r) = spieler();
            fuelle_ton(&mut r, 0, BLOCK_FRAMES, 0, (1.0, 1.0));
            sp.play(true);
            let mut beste_ns = f64::MAX;
            let mut summe = 0.0f32;
            for runde in 0..400u32 {
                let kopf = u64::from(runde) * RUNDE as u64;
                if art == 2 {
                    // Ein Wechsel des Stands 16 Frames hinter dem Kopf, mitten im laufenden Block.
                    let epoche = runde + 1;
                    sp.epoche(epoche, kopf + 16);
                    let faktor = if epoche % 2 == 0 {
                        (1.0, 1.0)
                    } else {
                        (0.0, 1.0)
                    };
                    fuelle_ton(&mut r, kopf + 16, BLOCK_FRAMES, epoche, faktor);
                } else if runde > 0 && runde % 2 == 0 {
                    fuelle_ton(&mut r, kopf, BLOCK_FRAMES, 0, (1.0, 1.0));
                }
                let start = Instant::now();
                for _ in 0..RUNDE {
                    let (l, rechts) = if art == 0 {
                        sp.naechstes_vor_0574()
                    } else {
                        sp.naechstes()
                    };
                    summe += l + rechts;
                }
                let ns = start.elapsed().as_secs_f64() * 1e9 / RUNDE as f64;
                if runde >= 4 {
                    beste_ns = beste_ns.min(ns);
                }
            }
            assert!(summe.is_finite());
            assert_eq!(
                sp.pos(),
                400 * RUNDE as u64,
                "Art {art}: der Lauf hat ein Loch"
            );
            if art == 2 {
                assert!(
                    sp.blendet && sp.stufen[0] >= 399 && sp.stufen[2] == 0,
                    "die Überblendung lief nicht in jeder Runde: {:?}",
                    sp.stufen
                );
            } else {
                assert_eq!(sp.stufen, [0, 0, 0]);
            }
            beste_ns
        };
        // Das Beste aus mehreren Durchgängen, die drei Arten im Wechsel. Eine Messreihe dauert nur wenige
        // Millisekunden; unter Fremdlast fällt sie leicht ganz in eine gestörte Zeitscheibe, und dann ist auch ihre
        // schnellste Runde langsam.
        const DURCHGAENGE: usize = 7;
        let (mut alt, mut ohne, mut mit) = (f64::MAX, f64::MAX, f64::MAX);
        for _ in 0..DURCHGAENGE {
            alt = alt.min(messe(0));
            ohne = ohne.min(messe(1));
            mit = mit.min(messe(2));
        }
        let je_block = |ns: f64| ns * BLOCK_FRAMES as f64 / 1_000.0;
        println!(
            "KOSTEN je Frame (schnellste von 396 Runden zu {RUNDE} Frames, {DURCHGAENGE} Durchgaenge): Vergleichsweg {alt:.2} ns | ohne Blende {ohne:.2} ns | mit laufender Ueberblendung {mit:.2} ns || je Block von {BLOCK_FRAMES} Frames (42,7 ms): {:.2} us | {:.2} us | {:.2} us",
            je_block(alt),
            je_block(ohne),
            je_block(mit),
        );
        assert!(
            ohne <= alt * 1.5 + 2.0,
            "ohne Blende kostet der Weg mehr als das Anderthalbfache des Vergleichswegs: {ohne:.2} ns gegen {alt:.2} ns je Frame"
        );
        assert!(
            mit <= 104.0,
            "mit laufender Blende kostet ein Frame mehr als ein halbes Prozent der Echtzeit: {mit:.2} ns"
        );
    }
}
