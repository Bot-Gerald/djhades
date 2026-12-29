//! Ein Deck: der Lesezeiger über einem geladenen Track.
//!
//! Echtzeit-Zone.
//!
//! Der Lesezeiger ist bewusst i64-Frame-Index plus f64-Bruchteil und nicht ein
//! einzelner `f32`. Ein `f32` hat 24 Bit Mantisse; ab etwa 16,7 Mio Frames — 6 min
//! 20 s bei 44,1 kHz — ist der Abstand zwischen zwei darstellbaren Zahlen grösser
//! als der Fortschritt pro Sample. Das Deck würde dann einfrieren.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::audio::dsp::{
    BANK_SKALA_MIN, Bank, Glaetter, HOERBAND_HZ, Lesekopf, Stufe, TOLERANZ_RATE,
    TOLERANZ_VARISPEED, Wsola, bank_tabelle, bank_tabelle_falls_gebaut, bedarf_je_block_max,
    kern_fuer, schwelle, skala_fest,
};
use crate::decode::GeteilterTrack;
use crate::ressourcen::pcm_stream::{BEREIT_VORLAUF_FRAMES, StreamMomentaufnahme, StreamZaehler};

/// Die kleinste Skala des Wandlerkerns im Deck: höchstens `⌈60 / 0,25⌉ = 240` Frames nach jeder Seite,
/// 480 Taps je Ausgabeframe — vier zu eins (192 kHz auf 48 kHz) ist die Grenze, bis zu der der
/// Sperrbereich ab der Nyquistfrequenz des Geräts reicht. Der Ring beider Leseköpfe ist darauf
/// bemessen.
const DECK_SKALA_MIN: f64 = 0.25;

/// Ring und Koeffizientenpuffer beider Leseköpfe sind für [`DECK_SKALA_MIN`] bemessen (`Lesekopf::mit_kern`);
/// eine Bank mit kleinerer Skala hat mehr Taps (`⌈60 / skala⌉` je Seite), und `Lesekopf::lies_bank` gibt
/// für sie `None` — das Deck hört es als Lücke und hielte nach [`STREAM_WARTE_MAX_MS`] an, auch bei einem
/// residenten Track. Die kleinste Bank der Tabelle ist [`BANK_SKALA_MIN`]; solange sie nicht unter der Skala
/// des Kopfs liegt, kann `lies_bank` nie an der Breite scheitern. Die Zusicherung steht zur Bauzeit (beide
/// sind heute 0,25): Wer eine der beiden Zahlen ändert, bekommt einen Fehler beim Übersetzen statt eines
/// stillen Decks nach drei Sekunden.
const _: () = assert!(
    BANK_SKALA_MIN >= DECK_SKALA_MIN,
    "BANK_SKALA_MIN darf nicht unter DECK_SKALA_MIN liegen: Eine breitere Bank passt nicht in den Lesekopf des Decks"
);

/// Wie viele Frames der Dehner (Key-Lock) je Ausgabeframe höchstens aus der Quelle holt.
///
/// Die Grenze greift nie, und sie ist trotzdem eng gesetzt. Der Dehner verlangt seinen Vorlauf auf einmal, wenn
/// ein Block zu Ende ist ([`Wsola::braucht`]): den Fensteranfang beim Anlauf (1024) und danach einen Analysesprung
/// `512 / s` (bei Tempo 2,0 = `MAX_PITCH`: 1024) plus die Suchtoleranz (512) — höchstens 1536 Lesungen in einem
/// Frame (`die_lesungen_je_frame_bleiben_unter_der_grenze_und_die_grenze_ist_nicht_lose`).
const KEYLOCK_LESEN_MAX: usize = 2_048;

/// Zeitkonstante der Hüllkurve bei Play und Pause. Ohne sie knackt jeder Start.
const TAU_HUELLE_MS: f32 = 8.0;

/// Zeitkonstante fuer das Aus- und Einblenden bei einem fehlenden Streamblock.
///
/// Ein Loch im Vorhaltefenster darf weder den Lesekopf weiterlaufen lassen noch das
/// letzte Sample hart auf null setzen.
const TAU_STREAM_LUECKE_MS: f32 = 2.0;

/// Über wie viele Frames ein Positionssprung übergeblendet wird.
///
/// Jeder Sprung — Seek, Cue, Loop-Wrap — reisst das Signal mittendrin ab. Ohne
/// Überblendung ist das ein deutlicher Klick.
const BLENDE_FRAMES: u32 = 128;

/// Der freiwillige Nahtmodus strebt zehn Millisekunden an, höchstens ein
/// Loopviertel und nie weniger als die normale Blende. Die Quell-/Beat-Uhr läuft
/// unverändert; kurze Schleifen behalten die normale Blende.
const LOOP_NAHT_MS: f32 = 10.0;

#[cfg(test)]
#[path = "rest_proben.rs"]
mod rest_proben;

#[cfg(test)]
#[path = "loop_naht_proben.rs"]
mod loop_naht_proben;

/// Wie lange ein Sprung höchstens auf seinen Streamblock wartet.
///
/// Der Sprung-Vorhalt: Der Sprung schaltet erst um, wenn der Zielblock lesbar ist.
const SPRUNG_WARTE_MS: f32 = 250.0;

/// Wie lange ein Deck höchstens auf lesbares Material wartet — beim Start,
/// nach einem Sprung und in einer Lücke —, bevor es anhält.
///
/// Das Ende des Wartens. Nach dieser Frist hält das Deck an (`laeuft` wird
/// falsch, der Abbruch wird gezählt), und eine neue Play- oder Sprung-Absicht
/// beginnt eine neue Frist.
const STREAM_WARTE_MAX_MS: f32 = 3_000.0;

/// Kürzeste zulässige Loop-Länge in Frames.
///
/// Darunter fällt der Wrap häufiger als die Überblendung lang ist, und der Übergang
/// wird selbst zum Ton. Zu kurze Wünsche werden aufgeblasen statt abgelehnt — ein
/// stummer Loop wäre die schlechtere Antwort.
pub const MIN_LOOP_FRAMES: u64 = 512;

/// Grenzen des Tempofaktors.
///
/// Nicht der Reglerbereich — der ist mit 8, 16 oder 50 % enger. Das hier ist die
/// harte Plausibilitätsgrenze, damit ein Fehler im Steuer-Pfad das Deck nicht in
/// Zeitlupe oder Zeitraffer schickt.
pub const MIN_PITCH: f64 = 0.5;
pub const MAX_PITCH: f64 = 2.0;

// Wer `MAX_PITCH` hebt, ohne den Deckel mitzunehmen, bekommt hier einen Fehler beim Übersetzen und keinen
// stillen Frame im Callback. Dass die Formel das Verlangte trifft, belegt
// `wsola::tests::der_bedarf_folgt_der_formel_*`, dass der Deckel im Lauf nie greift,
// `die_lesungen_je_frame_bleiben_unter_der_grenze_*`.
const _: () = assert!(
    bedarf_je_block_max(MAX_PITCH) < KEYLOCK_LESEN_MAX,
    "KEYLOCK_LESEN_MAX liegt nicht über dem Bedarf des Dehners bei MAX_PITCH: Deckel mitheben"
);

/// Ein vom Steuerpfad vollstaendig vorbereitetes Streamfenster.
///
/// Der Kasten wird ausserhalb des Callbacks gebaut. Im Callback werden nur Zahlen
/// und die unveraenderliche [`StreamMomentaufnahme`] gelesen.
pub struct DeckStreamQuelle {
    generation: u64,
    abtastrate: u32,
    frames: u64,
    fenster: StreamMomentaufnahme,
    /// Die geteilten Zähler dieses Decks: Der Callback schreibt über diesen Verweis,
    /// der Steuerpfad liest sie. Der Kasten fährt beim Austausch über den Müllring
    /// zurück — der letzte Verweis fällt dort, nie im Callback.
    zaehler: Arc<StreamZaehler>,
}

impl std::fmt::Debug for DeckStreamQuelle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeckStreamQuelle")
            .field("generation", &self.generation)
            .field("abtastrate", &self.abtastrate)
            .field("frames", &self.frames)
            .field("epoche", &self.fenster.epoche)
            .finish_non_exhaustive()
    }
}

impl DeckStreamQuelle {
    /// Verpackt Metadaten und ein bereits gepinntes Fenster fuer den Callback.
    pub(crate) fn neu(
        generation: u64,
        abtastrate: u32,
        frames: u64,
        fenster: StreamMomentaufnahme,
    ) -> Self {
        Self {
            generation,
            abtastrate,
            frames,
            fenster,
            zaehler: Arc::new(StreamZaehler::default()),
        }
    }

    /// Hängt die Zähler an, die der Steuerpfad für dieses Deck führt. Ohne
    /// diesen Aufruf hat die Quelle eigene, die niemand liest — so bleiben
    /// die Proben ohne Steuerpfad lauffähig.
    pub(crate) fn mit_zaehler(mut self, zaehler: Arc<StreamZaehler>) -> Self {
        self.zaehler = zaehler;
        self
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn epoche(&self) -> u64 {
        self.fenster.epoche
    }

    /// Die Blöcke dieses Fensters (Beginn in Frames).
    #[cfg(test)]
    pub(crate) fn bloecke(&self) -> Vec<u64> {
        self.fenster.belegung().into_iter().flatten().collect()
    }
}

/// Die zwei residenten Quellarten eines Decks.
///
/// Sichtbar innerhalb der Engine, weil [`crate::audio::Abfall`] den
/// verdraengten Besitz typgerecht zum Steuerpfad zuruecktragen muss.
#[derive(Debug)]
pub(crate) enum DeckQuelle {
    Resident(GeteilterTrack),
    Stream(Box<DeckStreamQuelle>),
}

impl DeckQuelle {
    #[inline]
    fn frame(&self, index: i64) -> Option<(f32, f32)> {
        if index < 0 {
            return Some((0.0, 0.0));
        }
        let index = index as u64;
        if index >= self.frames_u64() {
            // Stuetzstellen hinter dem regulaeren Dateiende sind echte
            // Randstille und kein Streamunterlauf.
            return Some((0.0, 0.0));
        }
        match self {
            Self::Resident(track) => Some(track.frame(index as usize)),
            Self::Stream(stream) => stream.fenster.frame(index),
        }
    }

    fn frames_u64(&self) -> u64 {
        match self {
            Self::Resident(track) => track.frames() as u64,
            Self::Stream(stream) => stream.frames,
        }
    }

    fn abtastrate(&self) -> u32 {
        match self {
            Self::Resident(track) => track.abtastrate(),
            Self::Stream(stream) => stream.abtastrate,
        }
    }
}

/// Nur im Test: wie der Wrap einer Schleife unter Key-Lock behandelt wird — der Weg des Betriebs und zwei
/// Gegenentwürfe, die zeigen, warum es der Eingang des Dehners ist.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum WrapModus {
    /// Der Weg des Betriebs: Der Eingang des Dehners blendet vom letzten Eingangswert in den
    /// Schleifenanfang.
    #[default]
    Kleben,
    WieRunde13,
    /// Gegenentwurf A: eine Halte-Blende am Ausgang (wie nach einem Sprung), der Dehner läuft weiter.
    HalteAusgang,
    /// Gegenentwurf B: wie ein Sprung — der Dehner wird geleert, und der Ausgang hält.
    LeerenUndHalten,
}

/// Der Rücksatz einer Schleife, der noch im Zeitdehner liegt. Nur damit lässt sich sagen, ob man noch das
/// Schleifenende hört, während der Lesekopf schon wieder vorn liest.
#[derive(Debug, Clone, Copy, Default)]
struct Ruecksatz {
    von: i64,
    laenge: i64,
    summe: i64,
}

/// Ein Plattenspieler.
#[derive(Debug)]
pub struct Deck {
    track: Option<DeckQuelle>,
    /// Ganzzahliger Frame-Index in der Datei. Darf negativ werden (Vorlauf).
    pos: i64,
    /// Bruchteil zwischen zwei Frames, im Bereich 0 bis unter 1.
    frac: f64,
    /// Fortschritt pro Ausgabe-Frame: `pitch · fs_datei / fs_geraet`.
    ///
    /// Abtastraten-Umrechnung und Tempo stecken in einer Zahl. Zwei getrennte
    /// Resampling-Stufen hintereinander würden Höhenverluste, Aliasing-Produkte und
    /// Rechenzeit verdoppeln — und klängen matt.
    step: f64,
    /// 1,0 ist Originalgeschwindigkeit.
    pitch: f64,
    /// Der Tempofaktor, der klingt: ohne Key-Lock höchstens [`pitch_grenze`] der Quelle, sonst der
    /// gewünschte. Gesetzt mit dem Schritt in [`Deck::aktualisiere_schritt`] — an dieser einen Stelle, für
    /// jeden Eingang —, nie im Samplepfad.
    pitch_wirksam: f64,
    /// Der wahlfreie Leser über dem Wandlerkern für die Hauptstelle (`pos` und `frac`). Er hält
    /// einen Ring mit den zuletzt gelesenen Frames, der mitwandert; sein Ergebnis hängt nie davon
    /// ab, ob der Ring warm ist. Beide Leseköpfe entstehen beim Bau des Decks (Steuerpfad), samt
    /// Ring und Kern — im Callback wird nichts angelegt.
    kopf: Lesekopf,
    /// Der Lesekopf der alten Stelle während einer Blende (`alt_pos`, `alt_frac`). Ein Sprung
    /// tauscht beide ([`Deck::springe_sofort`]): Der Ring, der um die alte Stelle liegt, bleibt warm.
    kopf_alt: Lesekopf,
    /// Die Skala des Kerns zum jetzigen Schritt (siehe [`Deck::berechne_skala`]): 1 ungedehnt,
    /// darunter gedehnt. Wird mit dem Schritt gesetzt, nie im Samplepfad gerechnet.
    skala: f64,
    /// Die Bank zur jetzigen Skala: die vorgerechneten Koeffizienten des gedehnten Kerns, wenn die
    /// Tabelle eine Stufe innerhalb der Toleranz hat — sonst `None`, und das Deck rechnet über den
    /// Gather-Pfad (`Lesekopf::lies`). Gewählt mit der Skala ([`Deck::waehle_bank`]), nie im
    /// Samplepfad. Die Tabelle ist `'static` und entsteht im Steuerpfad (`Deck::neu`): Im Callback wird
    /// nichts gebaut, nichts übergeben und nichts freigegeben.
    bank: Option<&'static Bank>,
    laeuft: bool,
    /// Ob das Ende erreicht ist. Die Oberfläche erfährt es über die Telemetrie.
    am_ende: bool,
    /// Nur tatsächlich angewendetes Laden/Entladen zählt, nie ein PCM-Fenster.
    quellen_epoche: u64,
    /// Die Ausklinghülle bei Play, Pause und Stop.
    huelle: Glaetter,
    geraete_rate: f32,

    /// Klickschutz und letzter gueltiger Quellframe fuer Streamluecken.
    stream_huelle: Glaetter,
    letzter_stream_frame: (f32, f32),
    stream_unterlaeufe: u64,
    /// Frames ohne Quelle, die noch nicht an die geteilten Zähler gemeldet sind: Der Samplepfad
    /// zählt nur hier, lokal und ohne Atomic; der Block meldet das Delta
    /// (`zaehler_veroeffentlichen`).
    fehl_neu: u64,
    /// Lebensdauer des Decks, lokal und ohne Atomic im Samplepfad; der Callback speichert den Stand je
    /// Hostblock in die Telemetrie (`DeckTelemetrie::keylock_deckel`). Im Betrieb bleibt er null (der
    /// Bau sichert es zu).
    keylock_deckel: u64,
    /// Bleibt auch nach Entladen oder residentem Laden erhalten. So kann ein
    /// verspaeteter asynchroner Ladeabschluss keinen neueren Zustand ersetzen.
    letzte_stream_generation: Option<u64>,

    /// Der auslaufende Lesezeiger nach einem Sprung.
    ///
    /// Er liest von der alten Stelle weiter, während der neue schon an der
    /// Zielstelle spielt. Beide werden überblendet — so hat der Übergang keine Kante,
    /// an der es klicken könnte.
    alt_pos: i64,
    alt_frac: f64,
    /// Verbleibende Frames der Überblendung. Null heisst: kein Übergang.
    blende_rest: u32,
    /// Beim Armieren eingefrorene Ausgabedauer: normale Sprünge 128 Frames; ein
    /// langsamer No-Keylock-Wrap bis 256, freiwillig sanft bis 10 ms. Nicht vom
    /// späteren Pitch oder Hostblock abhängig.
    blende_laenge: u32,
    /// Dauer und Kurve werden je Wrap eingefroren, auch beim Umschalten.
    blende_sanft: bool,
    /// Der letzte gültige Ausgabewert vor einem Sprung, als Halteton für die
    /// Überblendung.
    blende_halt: (f32, f32),
    /// Die Blende liest keinen alten Kopf, sondern hält den letzten Ausgabewert: Das ist die Blende am
    /// Schleifenwrap. Der Wrap geschieht, wenn der Lesezeiger `loop_out` erreicht hat — ein alter Kopf an dieser
    /// Stelle läse die 128 Frames der Blende hinter der Schleife, und der erste Frame nach dem Wrap käme zu 100 %
    /// von dort. Bei allen anderen Sprüngen (Seek, Cue) ohne Key-Lock bleibt der alte Kopf das, was die Blende
    /// ausblendet: Dort hörte man die alte Stelle wirklich.
    blende_nur_halt: bool,
    /// Eine Zuweisung je Wrap, kein Zustand im Samplepfad ausser dem Zähler daneben.
    wrap_halt: (f32, f32),
    /// Verbleibende Eingangsframes dieser Blende. Null heisst: keine. [`Deck::dehner_leeren`] beendet sie mit dem Dehner.
    wrap_rest: u32,
    wrap_laenge: u32,
    wrap_sanft: bool,
    #[cfg(test)]
    wrap_wie_vor: bool,
    #[cfg(test)]
    wrap_blende_wie_vorher: bool,
    #[cfg(test)]
    haltewert_vorletzter: bool,
    #[cfg(test)]
    keylock_blende_wie_vorher: bool,
    #[cfg(test)]
    pitch_ohne_grenze: bool,
    #[cfg(test)]
    stuetzstellen_ausserhalb: bool,
    #[cfg(test)]
    laden_laesst_blende_stehen: bool,
    /// Nur im Test: Der Ring der Leseköpfe vergisst, sobald die Stelle die Schleifenkante überquert. Der
    /// Gegenentwurf, an dem die Probe zeigt, was der warme Ring am natürlichen Einlauf von außen leistet.
    #[cfg(test)]
    ring_vergisst_an_der_kante: bool,
    #[cfg(test)]
    regime_haupt: bool,
    #[cfg(test)]
    regime_alt: bool,
    /// Nur im Test, Hälfte 1 fehlt: Im Stand unter Key-Lock stellt ein Sprung keine Blende scharf.
    #[cfg(test)]
    h4_stand_ohne_blende: bool,
    /// Nur im Test: `setze_loop` lässt beide Ringe vergessen. Der Gegenentwurf zur Naht beim Einschalten einer
    /// Schleife.
    #[cfg(test)]
    schleife_vergisst_beide_ringe: bool,
    /// Nur im Test, die Halte-Blende fehlt: Pause, Play im Ausklang, Key-Lock-Umschalten und ein Sprung im Lauf
    /// blenden nicht vom letzten Ausgabewert.
    #[cfg(test)]
    pfad_ohne_halte_blende: bool,
    /// Nur im Test, der Dehner bleibt bei einem Sprung ungeleert: Er spielt den Block der alten Stelle zu Ende.
    #[cfg(test)]
    pfad_ohne_leeren: bool,
    #[cfg(test)]
    pfad_play_beendet_blende: bool,
    /// Nur im Test, ein Sprung in eine laufende Blende blendet ohne Key-Lock vom alten Kopf.
    #[cfg(test)]
    pfad_doppelsprung_wie_vorher: bool,
    /// Nur im Test: wie der Wrap einer Schleife unter Key-Lock behandelt wird.
    #[cfg(test)]
    wrap_modus: WrapModus,

    /// Ein angemeldeter Sprung, der auf seinen Streamblock wartet.
    ///
    /// Solange er offen ist, meldet [`Deck::position`] das Ziel: Der
    /// Steuerpfad plant seinen Vorhalt aus dem Positionsspiegel (`server/
    /// deck_stream.rs`), und nur so fordert er überhaupt den Block an, auf den
    /// hier gewartet wird.
    sprung_ziel: Option<i64>,
    /// Ob das wartende Ziel mitläuft, und dann sein Bruchteil: Ein Sprung um Schläge und die Rückkehr aus Slip
    /// meinen eine Stelle, die mit der Musik weiterwandert. Je wartendem Ausgabeframe rückt das Ziel darum um
    /// `slip_schritt` vor ([`Deck::pruefe_sprung`]). `None`: ein absolutes Ziel, es bleibt stehen.
    sprung_bruch: Option<f64>,
    sprung_warte: u32,
    /// [`SPRUNG_WARTE_MS`] in Frames dieses Geräts.
    sprung_warte_max: u32,

    /// Die offene Messung „Wartezeit bis hörbar": die Ausgabeframes seit einem
    /// Transportereignis. Sie schliesst mit dem ersten Frame, der wirklich aus der
    /// Quelle kommt, und wird dann gezählt. `None`: keine Messung offen.
    bereit_offen: Option<u32>,
    luecke_frames: u32,
    /// Wie lange das Deck in diesem Warten schon still ist — bis zur Frist
    /// [`STREAM_WARTE_MAX_MS`]. Ein neues Transportereignis beginnt von vorn.
    warte_frames: u32,
    /// [`STREAM_WARTE_MAX_MS`] in Frames dieses Geräts.
    warte_max: u32,

    /// Zeitdehnung für Key-Lock. Immer da, arbeitet aber nur, wenn er an ist.
    ///
    /// Der Puffer entsteht beim Aufbau des Decks, nicht beim Einschalten: Ein `Vec`
    /// anzulegen ist Allokation, und die hat im Callback nichts zu suchen.
    wsola: Wsola,
    /// Der letzte Rücksatz einer Schleife am Eingang des Dehners, für [`Deck::hoerstelle`].
    ruecksatz: Ruecksatz,
    /// Quellende in der Eingangszeit dieses Dehnerlaufs. Vorauslesen ist keine Ausgabe.
    keylock_quellende: Option<f64>,
    #[cfg(test)]
    keylock_ende_wie_vorher: bool,
    /// Ob Key-Lock eingeschaltet ist.
    keylock: bool,

    /// Ob gerade eine Schleife läuft.
    loop_an: bool,
    /// Freiwillige Behandlung dieser geladenen Quelle, kein Beat-/Zeitversatz.
    loop_naht_sanft: bool,
    /// Anfang und Ende der Schleife, in Frames der Datei.
    loop_in: i64,
    loop_out: i64,
    /// Ungewickelte Datei-Uhr fuer voruebergehende Schleifen/Spruenge.
    slip_an: bool,
    slip_position: f64,
    slip_schritt: f64,
}

impl Deck {
    /// Ein leeres Deck ohne Track.
    pub fn neu(geraete_rate: f32) -> Self {
        // Der Kern der Echtzeitstufe, einmal je Prozess gebaut (`kern_fuer`); beide Leseköpfe teilen
        // ihn. Hier — im Steuerpfad — entsteht alles, was der Callback später nur liest.
        let kern = kern_fuer(Stufe::Echtzeit);
        // Die Bänke des gedehnten Pfads, einmal je Prozess gebaut — hier, im Steuerpfad: Das erste Deck
        // zahlt dafür, alle weiteren nichts. Der Callback liest die Tabelle nur
        // (`bank_tabelle_falls_gebaut`) und wählt seine Bank mit der Skala.
        let _ = bank_tabelle();
        Self {
            track: None,
            pos: 0,
            frac: 0.0,
            step: 1.0,
            pitch: 1.0,
            pitch_wirksam: 1.0,
            kopf: Lesekopf::mit_kern(Arc::clone(&kern), DECK_SKALA_MIN),
            kopf_alt: Lesekopf::mit_kern(kern, DECK_SKALA_MIN),
            skala: 1.0,
            bank: None,
            laeuft: false,
            am_ende: false,
            quellen_epoche: 0,
            huelle: Glaetter::neu(geraete_rate, TAU_HUELLE_MS, 0.0),
            geraete_rate,
            stream_huelle: Glaetter::neu(geraete_rate, TAU_STREAM_LUECKE_MS, 1.0),
            letzter_stream_frame: (0.0, 0.0),
            stream_unterlaeufe: 0,
            fehl_neu: 0,
            keylock_deckel: 0,
            letzte_stream_generation: None,
            wsola: Wsola::neu(),
            ruecksatz: Ruecksatz::default(),
            keylock_quellende: None,
            #[cfg(test)]
            keylock_ende_wie_vorher: false,
            keylock: false,
            alt_pos: 0,
            alt_frac: 0.0,
            blende_rest: 0,
            blende_laenge: BLENDE_FRAMES,
            blende_sanft: false,
            blende_halt: (0.0, 0.0),
            blende_nur_halt: false,
            wrap_halt: (0.0, 0.0),
            wrap_rest: 0,
            wrap_laenge: BLENDE_FRAMES,
            wrap_sanft: false,
            #[cfg(test)]
            wrap_wie_vor: false,
            #[cfg(test)]
            wrap_blende_wie_vorher: false,
            #[cfg(test)]
            haltewert_vorletzter: false,
            #[cfg(test)]
            keylock_blende_wie_vorher: false,
            #[cfg(test)]
            pitch_ohne_grenze: false,
            #[cfg(test)]
            stuetzstellen_ausserhalb: false,
            #[cfg(test)]
            laden_laesst_blende_stehen: false,
            #[cfg(test)]
            ring_vergisst_an_der_kante: false,
            #[cfg(test)]
            regime_haupt: false,
            #[cfg(test)]
            regime_alt: false,
            #[cfg(test)]
            h4_stand_ohne_blende: false,
            #[cfg(test)]
            schleife_vergisst_beide_ringe: false,
            #[cfg(test)]
            pfad_ohne_halte_blende: false,
            #[cfg(test)]
            pfad_ohne_leeren: false,
            #[cfg(test)]
            pfad_play_beendet_blende: false,
            #[cfg(test)]
            pfad_doppelsprung_wie_vorher: false,
            #[cfg(test)]
            wrap_modus: WrapModus::Kleben,
            sprung_ziel: None,
            sprung_bruch: None,
            sprung_warte: 0,
            // Mindestens ein Frame: Eine Geräterate von null gibt es nicht,
            // aber eine Null hier hiesse „warte gar nicht" und wäre still ein
            // anderes Verhalten.
            sprung_warte_max: ((geraete_rate * SPRUNG_WARTE_MS / 1000.0) as u32).max(1),
            bereit_offen: None,
            luecke_frames: 0,
            warte_frames: 0,
            warte_max: ((geraete_rate * STREAM_WARTE_MAX_MS / 1000.0) as u32).max(1),
            loop_an: false,
            loop_naht_sanft: false,
            loop_in: 0,
            loop_out: 0,
            slip_an: false,
            slip_position: 0.0,
            slip_schritt: 1.0,
        }
    }

    /// Legt einen vollstaendig residenten Track auf und gibt die vorherige
    /// Quelle zurueck.
    ///
    /// Der Rückgabewert muss weitergereicht werden. Wird er hier fallen gelassen,
    /// ruft `Arc::drop` bei Zählerstand 0 den Allokator — im Audio-Callback verboten.
    #[must_use = "der alte Track darf im Callback nicht fallen gelassen werden"]
    pub(crate) fn lade(&mut self, neu: GeteilterTrack) -> Option<DeckQuelle> {
        self.lade_quelle(DeckQuelle::Resident(neu))
    }

    /// Legt eine neue Streamquelle auf, sofern ihre Generation neuer ist.
    ///
    /// Auch eine verworfene, verspaetete Quelle kommt als Rueckgabewert
    /// heraus. Der Callback darf den Kasten mit seinen PCM-Leihen nicht selbst
    /// fallen lassen.
    #[must_use = "jede verdraengte oder verworfene Quelle gehoert auf den Muellring"]
    pub(crate) fn lade_stream(&mut self, neu: Box<DeckStreamQuelle>) -> Option<DeckQuelle> {
        if self
            .letzte_stream_generation
            .is_some_and(|generation| neu.generation() <= generation)
        {
            return Some(DeckQuelle::Stream(neu));
        }
        self.letzte_stream_generation = Some(neu.generation());
        let alt = self.lade_quelle(DeckQuelle::Stream(neu));
        // Die Wartezeiten gelten je Quelle: Sie beginnen mit dem Laden von
        // vorn. Die Lebensdauerzähler daneben bleiben stehen — sie gehören
        // dem Deck, nicht der Quelle.
        if let Some(z) = self.zaehler() {
            z.bereit_anzahl.store(0, Ordering::Relaxed);
            z.bereit_frames.store(0, Ordering::Relaxed);
            z.wartet.store(false, Ordering::Relaxed);
        }
        alt
    }

    /// Ersetzt nur das Vorhaltefenster derselben Streamgeneration.
    ///
    /// Fenster einer fremden Generation und aeltere Epochen werden unveraendert
    /// zurueckgegeben. Bei Annahme wird stattdessen das alte Fenster zurueckgegeben.
    #[must_use = "das alte oder verworfene Streamfenster gehoert auf den Muellring"]
    pub(crate) fn aktualisiere_stream(&mut self, mut neu: Box<DeckStreamQuelle>) -> DeckQuelle {
        let Some(DeckQuelle::Stream(aktuell)) = self.track.as_mut() else {
            return DeckQuelle::Stream(neu);
        };
        if neu.generation() != aktuell.generation() || neu.epoche() < aktuell.epoche() {
            return DeckQuelle::Stream(neu);
        }
        std::mem::swap(aktuell, &mut neu);
        DeckQuelle::Stream(neu)
    }

    #[must_use = "die verdrängte Quelle darf im Callback nicht fallen gelassen werden"]
    fn lade_quelle(&mut self, neu: DeckQuelle) -> Option<DeckQuelle> {
        self.quellen_epoche = self.quellen_epoche.wrapping_add(1).max(1);
        // Der Tempofaktor bleibt beim Trackwechsel stehen: Wer den Fader
        // gezogen hat, will ihn nicht bei jedem neuen Track neu einstellen.
        // Ein offenes Warten gehoert der Quelle, die geht: Ihre Zaehler
        // bekommen das Ende der Luecke noch, bevor sie ausgetauscht wird —
        // und das noch nicht gemeldete Delta der Fehlframes ebenso.
        self.warte_beenden();
        self.zaehler_veroeffentlichen();
        // Erst den Track einsetzen, dann rechnen: `aktualisiere_schritt` holt die
        // Abtastrate aus `self.track`.
        let alt = self.track.replace(neu);
        self.aktualisiere_schritt();
        self.dehner_leeren();
        // Die Ringe der Leseköpfe gehören der alten Quelle — dieselben Frameindizes, andere Daten.
        self.kopf.vergessen();
        self.kopf_alt.vergessen();
        // Und eine laufende Blende auch: Ihr alter Zeiger (`alt_pos`) und ihr Haltewert gehören der Quelle, die geht.
        // Nach einem Sprung kurz vor dem Wechsel bliebe sie sonst stehen, und nach dem nächsten Play mischten bis zu
        // 128 Frames die neue Quelle an der alten Stelle in deren Anfang.
        self.blende_beim_wechsel_beenden();
        self.pos = 0;
        self.frac = 0.0;
        self.laeuft = false;
        self.am_ende = false;
        self.loop_an = false;
        self.loop_naht_sanft = false;
        self.slip_an = false;
        self.slip_position = 0.0;
        self.huelle.setze_ziel(0.0);
        self.stream_huelle.setze_sofort(1.0);
        self.letzter_stream_frame = (0.0, 0.0);
        self.stream_unterlaeufe = 0;
        self.sprung_ziel = None;
        self.sprung_bruch = None;
        self.sprung_warte = 0;
        alt
    }

    /// Nimmt die Quelle herunter und gibt sie zurück. Gleiche Regel wie bei [`Deck::lade`].
    #[must_use = "die alte Quelle darf im Callback nicht fallen gelassen werden"]
    pub(crate) fn entlade(&mut self) -> Option<DeckQuelle> {
        if self.track.is_some() {
            self.quellen_epoche = self.quellen_epoche.wrapping_add(1).max(1);
        }
        self.slip_an = false;
        self.slip_position = 0.0;
        self.keylock_quellende = None;
        self.warte_beenden();
        self.zaehler_veroeffentlichen();
        self.laeuft = false;
        self.loop_an = false;
        self.loop_naht_sanft = false;
        self.huelle.setze_ziel(0.0);
        self.pos = 0;
        self.frac = 0.0;
        self.stream_huelle.setze_sofort(1.0);
        self.letzter_stream_frame = (0.0, 0.0);
        self.stream_unterlaeufe = 0;
        self.sprung_ziel = None;
        self.sprung_bruch = None;
        self.sprung_warte = 0;
        self.kopf.vergessen();
        self.kopf_alt.vergessen();
        // Wie beim Laden: Eine Blende der Quelle, die geht, endet mit ihr.
        self.blende_beim_wechsel_beenden();
        self.track.take()
    }

    /// Startet die Wiedergabe. Am Ende angekommen wird zuerst zurückgespult.
    ///
    /// Ein Start auf einer Streamquelle öffnet eine Wartezeitmessung: Liegt das
    /// Fenster um den Kopf schon da, ist sie null; sonst wartet das Deck — der Kopf
    /// steht, der Ausgang schweigt, `laeuft` bleibt wahr — und zählt, bis der erste
    /// Frame von der gewünschten Stelle klingt.
    pub fn play(&mut self) {
        if self.track.is_none() {
            return;
        }
        if self.am_ende {
            self.suche(0);
        }
        let startet = !self.laeuft;
        // Ein Start aus der Ruhe hält keinen Wert von vor der Pause. Wartet der Anlauf auf sein
        // Material, gäbe `stream_luecke` sonst den zuletzt gespielten Wert aus — gegen die steigende
        // Hülle ein „Pochen“.
        if startet && self.huelle.wert() <= 0.0 {
            #[cfg(test)]
            let vorher = self.letzter_stream_frame;
            self.letzter_stream_frame = (0.0, 0.0);
            #[cfg(test)]
            if ANLAUF_ALTER_STAND.with(std::cell::Cell::get) {
                self.letzter_stream_frame = vorher;
            }
        }
        self.laeuft = true;
        self.huelle.setze_ziel(1.0);
        // Unter Key-Lock übernimmt jetzt der Dehner — und der liegt dem Lesezeiger um seinen Vorlauf hinterher. Aus der
        // Ruhe (Hülle null) ist nichts zu überblenden: Dort endet eine stehende Blende.
        if self.keylock {
            if startet && self.huelle.wert() > 0.0 && self.pfad_haelt() {
                self.halte_blende_scharf();
            } else if startet || !self.pfad_play_laesst_stehen() {
                self.blende_beim_play_beenden();
            }
        }
        if startet {
            self.starte_messung();
        }
    }

    /// Hält an, ohne die Position zu verlieren.
    pub fn pause(&mut self) {
        // Hier endet der Dehner-Pfad: Der Ausklang liest roh an `pos`, und die Stelle liegt dem Gehörten um den Vorlauf
        // des Dehners voraus (1 000 bis 1 600 Frames). Ohne Blende knackte jede Pause unter Key-Lock.
        if self.dehner_aktiv() && self.huelle.wert() > 0.0 && self.pfad_haelt() {
            self.halte_blende_scharf();
        }
        self.laeuft = false;
        self.huelle.setze_ziel(0.0);
        self.warte_beenden();
    }

    /// Eröffnet die Messung „Wartezeit bis hörbar" für ein Transportereignis
    /// (Play, Sprung auf einem hörbaren Deck) und beginnt die Frist von vorn.
    /// Eine noch offene Messung wird ersetzt, nicht gezählt: Wer dreimal
    /// springt, hat nach dem letzten Sprung gewartet, nicht dreimal.
    fn starte_messung(&mut self) {
        if !matches!(self.track, Some(DeckQuelle::Stream(_))) {
            return;
        }
        self.bereit_offen = Some(0);
        self.warte_frames = 0;
    }

    /// Beendet Messung und Lücke, ohne zu zählen. Die längste Lücke bekommt ihren
    /// endgültigen Wert, und `wartetAufQuelle` wird falsch.
    fn warte_beenden(&mut self) {
        let laenge = std::mem::take(&mut self.luecke_frames);
        self.bereit_offen = None;
        self.warte_frames = 0;
        if let Some(z) = self.zaehler() {
            if laenge != 0 {
                z.laengste_luecke
                    .fetch_max(u64::from(laenge), Ordering::Relaxed);
            }
            z.wartet.store(false, Ordering::Relaxed);
        }
    }

    /// Die geteilten Zähler der Streamquelle, oder `None` bei einem
    /// residenten Track.
    #[inline]
    fn zaehler(&self) -> Option<&StreamZaehler> {
        match self.track.as_ref()? {
            DeckQuelle::Stream(stream) => Some(stream.zaehler.as_ref()),
            DeckQuelle::Resident(_) => None,
        }
    }

    /// Hält an und spult an den Anfang zurück.
    pub fn stop(&mut self) {
        self.stop_bei(0);
    }

    /// Hält an und springt an `frame` — der Rücksprung des Cue-Knopfs. `stop_bei(0)` ist [`Deck::stop`] Zeile für
    /// Zeile; ein Ziel hinter dem Ende klemmt [`Deck::suche`] wie bei jedem Sprung.
    ///
    /// Callbackpfad: Felder setzen, [`Deck::pause`] und [`Deck::suche`] — kein Heap, kein Schloss, keine Panik.
    pub fn stop_bei(&mut self, frame: u64) {
        self.slip_an = false;
        self.slip_position = 0.0;
        self.pause();
        self.suche(frame);
    }

    /// Springt an eine Frame-Position in der Datei.
    ///
    /// Der Sprung wird über [`BLENDE_FRAMES`] überblendet: Der alte Lesezeiger
    /// läuft weiter und blendet aus, der neue blendet ein. Ohne das klickt
    /// jeder Sprung hörbar.
    pub fn suche(&mut self, frame: u64) {
        let ziel = i64::try_from(frame.min(self.frames_u64())).unwrap_or(i64::MAX);
        self.springe_an(ziel, None);
    }

    /// Der Sprung hinter [`Deck::suche`] (absolut, `bruch` = `None`) und den Sprüngen im Takt (relativ, Rückkehr aus
    /// Slip): Deren Ziel trägt seinen Bruchteil und läuft mit, solange es warten muss.
    fn springe_an(&mut self, ziel: i64, bruch: Option<f64>) {
        // Ein ausdrücklicher Sprung ersetzt einen noch offenen. Sonst bliebe ein
        // angemeldeter Sprung stehen, den ein Stop oder ein zweiter Seek längst überholt
        // hat.
        self.sprung_ziel = None;
        self.sprung_bruch = None;
        self.sprung_warte = 0;
        let hoerbar = self.laeuft && self.huelle.wert() > 0.0;
        let springt = ziel != self.pos || self.frac != 0.0;
        if hoerbar && ziel != self.pos && self.lesbar(self.pos) && !self.lesbar_bereit(ziel) {
            self.melde_sprung_an(ziel, bruch);
            return;
        }
        self.springe_sofort(ziel);
        // Ein hörbarer Sprung ist ein Transportereignis, auch wenn sein Ziel
        // schon dasteht: Die Wartezeit ist dann null — und zählt trotzdem,
        // sonst bestünde die Statistik nur aus den langsamen Fällen.
        if hoerbar && springt {
            self.starte_messung();
        }
    }

    /// Meldet einen Sprung an, dessen Ziel noch nicht dasteht: Die alte Stelle spielt weiter.
    fn melde_sprung_an(&mut self, ziel: i64, bruch: Option<f64>) {
        self.sprung_ziel = Some(ziel);
        self.sprung_bruch = bruch;
        self.sprung_warte = 0;
        self.am_ende = false;
        // Die Übergangssemantik ist sichtbar: Solange der Sprung offen ist,
        // meldet das Deck `wartetAufQuelle` und die Position des Ziels.
        self.starte_messung();
        if let Some(z) = self.zaehler() {
            z.wartet.store(true, Ordering::Relaxed);
        }
    }

    /// Der Sprung selbst — ohne Vorhalt, ohne Warten.
    ///
    /// Der Schleifen-Wrap in [`Deck::weiter`] geht über dieselbe Funktion ([`Deck::springe_mit`], mit der
    /// Blende des Wraps) und nicht über [`Deck::suche`]. Die Blöcke der Schleife liegen ohnehin im
    /// Vorhalt.
    fn springe_sofort(&mut self, ziel: i64) {
        self.springe_mit(ziel, false);
    }

    /// Der Sprung selbst, mit der Art seiner Blende.
    ///
    /// `schleife` ist der Wrap einer Schleife: Dann steht der Zeiger schon auf `loop_out` (Überhang
    /// eingerechnet), und die Blende darf nichts von dort hörbar machen — Material hinter der Schleife
    /// ist nicht in ihr. Der auslaufende „Kopf“ ist dann der letzte Ausgabewert des Schleifenendes
    /// (`blende_halt`, derselbe Mechanismus, den die Blende nach einem weiten Stream-Sprung und
    /// [`Deck::stream_luecke`] kennen).
    fn springe_mit(&mut self, ziel: i64, schleife: bool) {
        if ziel == self.pos && self.frac == 0.0 && (schleife || self.wsola.eingangsframes() == 0) {
            // Kein Sprung, nichts zu überblenden. Hält der Dehner noch Material, ist es doch einer: Gehört wird dann eine
            // Stelle vor dem Lesekopf.
            self.am_ende = false;
            return;
        }
        // Nur überblenden, wenn überhaupt etwas zu hören ist. Bei stummem
        // Deck wäre die Blende Rechenzeit ohne Wirkung.
        let dehner = self.dehner_aktiv();
        #[cfg(test)]
        let unter_keylock = if self.keylock_blende_wie_vorher {
            false
        } else if self.h4_stand_ohne_blende {
            self.keylock
        } else {
            dehner
        };
        #[cfg(not(test))]
        let unter_keylock = dehner;
        if self.track.is_some() && self.huelle.wert() > 0.0 && !unter_keylock {
            let blende_lief = self.blende_rest > 0;
            self.alt_pos = self.pos;
            self.alt_frac = self.frac;
            self.blende_laenge = self.blendenlaenge(schleife);
            self.blende_sanft = schleife
                && self.loop_naht_sanft
                && self.blende_laenge > self.basis_blendenlaenge(schleife);
            self.blende_rest = self.blende_laenge;
            self.blende_halt = self.letzter_stream_frame;
            #[cfg(test)]
            let schleife = schleife && !self.wrap_wie_vor;
            self.blende_nur_halt =
                schleife || (blende_lief && self.pfad_haelt() && self.doppelsprung_vom_halt());
            // Der Ring, der um die alte Stelle liegt, wird der des alten Kopfes: Die Blende liest
            // sie weiter, ohne ein ganzes Fenster neu zu holen. Der bisherige alte Kopf wird der
            // der neuen Stelle — sein Ring ist ein Fenster derselben Quelle, `lies` erkennt von
            // selbst, ob es die neue Stelle deckt, und beginnt sonst neu (ein Allokieren ist das nie).
            std::mem::swap(&mut self.kopf, &mut self.kopf_alt);
        }
        // Der Dehner vergisst die alte Stelle, außer am Wrap einer Schleife (dort läuft er weiter und klebt den
        // Sprung im Eingang). Ein `leere` füllt rund 56 KiB mit Nullen — einmal je Sprung, nie je Frame.
        if self.keylock && !schleife && self.pfad_leert() {
            self.dehner_leeren();
            if dehner && self.huelle.wert() > 0.0 && self.pfad_haelt() {
                self.halte_blende_scharf();
            }
        }
        self.pos = ziel;
        self.frac = 0.0;
        self.am_ende = false;
    }

    /// Normale Blende plus freiwillige Verlängerung ausschließlich am Wrap. Dauer und
    /// Kurve gelten für diese ganze Blende unverändert.
    #[inline]
    fn blendenlaenge(&self, schleife: bool) -> u32 {
        let basis = self.basis_blendenlaenge(schleife);
        if schleife && self.loop_naht_sanft {
            self.sanfte_nahtlaenge(basis)
        } else {
            basis
        }
    }

    #[inline]
    fn basis_blendenlaenge(&self, schleife: bool) -> u32 {
        #[cfg(test)]
        if self.wrap_blende_wie_vorher {
            return BLENDE_FRAMES;
        }
        if !schleife || self.keylock || self.pitch_wirksam >= 1.0 {
            return BLENDE_FRAMES;
        }
        let tempo = self.pitch_wirksam.clamp(MIN_PITCH, 1.0);
        let gedehnt = (f64::from(BLENDE_FRAMES) / tempo).ceil() as u32;
        let viertel = (self.loop_out.saturating_sub(self.loop_in) as f64 / self.step / 4.0) as u32;
        gedehnt.min(viertel.max(BLENDE_FRAMES))
    }

    /// Einmal je Wrap: WSOLA-Eingangsframes und normale Ausgabeframes
    /// liegen beide auf der Geräterate. Das Loopviertel wird mit dem echten
    /// Leseschritt umgerechnet. Unter dem vorhandenen Boden wird nie gedehnt.
    #[inline]
    fn sanfte_nahtlaenge(&self, basis: u32) -> u32 {
        let wunsch = (self.geraete_rate * LOOP_NAHT_MS / 1000.0).ceil() as u32;
        let viertel = (self.loop_out.saturating_sub(self.loop_in) as f64 / self.step / 4.0) as u32;
        wunsch
            .clamp(BLENDE_FRAMES, 65_535)
            .max(basis)
            .min(viertel.max(basis))
    }

    /// Wirkt ab der nächsten Naht; eine laufende kurze Blende endet mit
    /// ihrer eingefrorenen Kurve. Kein Sprung, kein Neuaufbau des Dehners.
    pub fn setze_loop_naht(&mut self, sanft: bool) {
        self.loop_naht_sanft = sanft && self.track.is_some();
    }

    pub fn loop_naht_sanft(&self) -> bool {
        self.loop_naht_sanft
    }

    /// Die halbe Fensterbreite der Lesbarkeitsprüfung — so weit liest der Lesekopf um eine Stelle.
    #[inline]
    fn fenster_halb(&self) -> i64 {
        if self.step == 1.0 && self.frac == 0.0 {
            2
        } else if let Some(bank) = self.bank {
            i64::try_from(bank.hd()).unwrap_or(2)
        } else {
            i64::try_from(self.kopf.halb(self.skala)).unwrap_or(2)
        }
    }

    /// Ob an dieser Stelle das ganze Fenster des Lesekopfs dasteht (`pos − hd + 1 ..= pos + hd`).
    ///
    /// Reine Indexrechnung über die gepinnten Blöcke — dieselbe Frage, die der Lesekopf stellt, nur ohne
    /// die Rechnung. Zwei Enden genügen: Ein Block ist 32 768 Frames lang, das Fenster höchstens 480;
    /// liegen sein erster und sein letzter Frame da, liegt alles dazwischen in denselben (höchstens zwei,
    /// aneinander grenzenden) Blöcken.
    #[inline]
    fn lesbar(&self, pos: i64) -> bool {
        let Some(quelle) = self.track.as_ref() else {
            return false;
        };
        let hd = self.fenster_halb();
        quelle.frame(pos.saturating_sub(hd - 1)).is_some()
            && quelle.frame(pos.saturating_add(hd)).is_some()
    }

    /// Bereit: das Fenster des Lesekopfs und [`BEREIT_VORLAUF_FRAMES`] dahinter
    /// sind lesbar. Das ist die Frage, bevor ein Start oder Sprung ausgeführt wird: Mit
    /// nur dem Fenster stünde ein Ziel kurz vor einer Blockgrenze „bereit" da und liefe
    /// nach zwei Millisekunden in ein Loch. Gerufen wird sie nur bei Start und Sprung,
    /// nie je Frame im Fluss.
    #[inline]
    fn lesbar_bereit(&self, pos: i64) -> bool {
        if !self.lesbar(pos) {
            return false;
        }
        let Some(quelle) = self.track.as_ref() else {
            return false;
        };
        let vor = pos.saturating_add(i64::try_from(BEREIT_VORLAUF_FRAMES).unwrap_or(i64::MAX));
        if self.loop_an && pos < self.loop_out && vor >= self.loop_out {
            let laenge = (self.loop_out - self.loop_in).max(1);
            let gewickelt = self.loop_in + (vor - self.loop_out).rem_euclid(laenge);
            return quelle.frame(self.loop_out - 1).is_some() && quelle.frame(gewickelt).is_some();
        }
        quelle.frame(vor).is_some()
    }

    /// Schaltet einen angemeldeten Sprung um, sobald sein Ziel lesbar ist.
    ///
    /// Gesprungen wird auch, wenn die Wartezeit um ist oder das Deck nicht mehr läuft.
    /// Alles davon ist Zählen und Vergleichen.
    #[inline]
    fn pruefe_sprung(&mut self) {
        let Some(ziel) = self.sprung_ziel else {
            return;
        };
        self.sprung_warte = self.sprung_warte.saturating_add(1);
        if self.lesbar_bereit(ziel) || self.sprung_warte >= self.sprung_warte_max || !self.laeuft {
            // Ein mitlaufendes Ziel landet auf dem nächsten ganzen Frame, damit viele Sprünge nicht alle in dieselbe
            // Richtung runden.
            let rundet = self.sprung_bruch.is_some_and(|b| b >= 0.5);
            let ziel = if rundet {
                self.begrenze_auf_ende(ziel.saturating_add(1))
            } else {
                ziel
            };
            self.sprung_ziel = None;
            self.sprung_bruch = None;
            self.sprung_warte = 0;
            self.springe_sofort(ziel);
            return;
        }
        // Das Ziel läuft mit der Musik mit: Dieser Frame spielt noch die alte Stelle, also ist auch die gemeinte einen
        // Schritt weiter. Gerechnet wird am Ziel selbst, nicht aus `pos`.
        if let Some(bruch) = self.sprung_bruch {
            let weiter = bruch + self.slip_schritt;
            let ganze = boden(weiter);
            let neu = ziel.saturating_add(ganze as i64);
            // In einer Schleife läuft das Ziel mit um, wie es das Deck dort täte.
            let neu = if self.loop_an && ziel < self.loop_out && neu >= self.loop_out {
                self.loop_in
                    + (neu - self.loop_out).rem_euclid((self.loop_out - self.loop_in).max(1))
            } else {
                neu
            };
            self.sprung_ziel = Some(self.begrenze_auf_ende(neu));
            self.sprung_bruch = Some(weiter - ganze);
        }
        if let Some(offen) = self.bereit_offen.as_mut() {
            // Dieser Frame spielte noch die alte Stelle: Er zählt zur Wartezeit
            // auf das Ziel. Der Frame, an dem das Ziel anklingt, nicht.
            *offen = offen.saturating_add(1);
        }
    }

    /// Klemmt eine Stelle auf das Ende der Quelle.
    #[inline]
    fn begrenze_auf_ende(&self, stelle: i64) -> i64 {
        stelle.min(i64::try_from(self.frames_u64()).unwrap_or(i64::MAX))
    }

    /// Wie viele Ausgabeframes ein offener Sprung schon wartet — 0, wenn
    /// keiner offen ist. Nur für die Proben; im Betrieb liest das niemand.
    #[cfg(test)]
    pub(crate) fn sprung_wartet(&self) -> u32 {
        if self.sprung_ziel.is_some() {
            self.sprung_warte
        } else {
            0
        }
    }

    /// Springt um eine Zahl von Datei-Frames von der Stelle, die man jetzt hört ([`Deck::hoerstelle`]).
    ///
    /// Der Sprung hält die Phase, auch wenn er warten muss. Wartet schon ein absoluter Sprung (ein Hotcue), bleibt
    /// das Ziel stehen wie dessen Ziel.
    pub fn springe_relativ(&mut self, frames: i64) {
        let grenze = self.frames_u64();
        let laeuft_mit = self.sprung_ziel.is_none() || self.sprung_bruch.is_some();
        let stelle = self.hoerstelle();
        let ziel = self.hoerframe().saturating_add_signed(frames).min(grenze);
        self.springe_an(
            i64::try_from(ziel).unwrap_or(i64::MAX),
            laeuft_mit.then(|| stelle - boden(stelle)),
        );
    }

    /// Setzt den Tempofaktor. 1,0 ist Originalgeschwindigkeit.
    ///
    /// Die Tonhöhe wandert mit — das ist Varispeed, wie bei einem echten
    /// Plattenspieler, und beim Auflegen gewollt.
    pub fn setze_pitch(&mut self, faktor: f64) {
        let f = if faktor.is_finite() {
            faktor.clamp(MIN_PITCH, MAX_PITCH)
        } else {
            1.0
        };
        self.pitch = f;
        self.aktualisiere_schritt();
    }

    /// Schaltet Key-Lock ein oder aus.
    ///
    /// Beim Umschalten wird der Dehner geleert: Sein Puffer hält Frames von
    /// vorhin, und die klängen nach dem Wechsel als kurzer Rückfall.
    pub fn setze_keylock(&mut self, an: bool) {
        if self.keylock == an {
            return;
        }
        // Weitergespielt wird, wo man gerade ist: Der Lesekopf liegt dem Gehörten um den Vorlauf des Dehners voraus.
        // Beim Einschalten ist der Dehner leer, dort zieht nichts um.
        let umzug = (self.zieht_um()
            && self.vorlauf() > 0.0
            && self.sprung_ziel.is_none()
            && !self.am_ende)
            .then(|| self.hoerstelle());
        self.keylock = an;
        self.dehner_leeren();
        // Im Stand wechselt kein Pfad: Dort endet eine Blende, die beim Einschalten noch läuft und im Key-Lock-Pfad nie
        // abgebaut würde. Zieht der Kopf im Ausklang einer Pause um, liest der Ausklang plötzlich eine andere Stelle:
        // Auch dort blendet der Halt (nur beim Ausschalten, also im Pfad, der ihn abbaut).
        if (self.laeuft || umzug.is_some()) && self.huelle.wert() > 0.0 && self.pfad_haelt() {
            self.halte_blende_scharf();
        } else {
            self.blende_beenden();
        }
        self.aktualisiere_schritt();
        if let Some(stelle) = umzug {
            self.ziehe_um(stelle);
        }
    }

    /// Setzt den Lesekopf auf die gehörte Stelle, ohne Sprungblende: Der Ton geht dort weiter, wo er ist.
    fn ziehe_um(&mut self, stelle: f64) {
        let ganze = boden(stelle);
        let (ziel, bruch) = (ganze as i64, stelle - ganze);
        if self.laeuft && self.lesbar(self.pos) && !self.lesbar(ziel) {
            self.melde_sprung_an(ziel, Some(bruch));
            return;
        }
        self.pos = ziel;
        self.frac = bruch;
        self.kopf.vergessen();
    }

    /// Setzt Leseschritt und Dehnung passend zu Pitch und Key-Lock.
    ///
    /// Ohne Key-Lock steckt beides in einer Zahl: schneller lesen heisst höher klingen.
    ///
    /// Mit Key-Lock wird die Kopplung aufgelöst. Gelesen wird nur noch mit der Abtastraten-Umrechnung — dabei
    /// bleibt die Tonhöhe richtig —, und die Zeit macht der Dehner: `s = 1/pitch`.
    fn aktualisiere_schritt(&mut self) {
        let rate = self.track.as_ref().map_or(0, DeckQuelle::abtastrate);
        let basis = if rate == 0 {
            1.0
        } else {
            f64::from(rate) / f64::from(self.geraete_rate)
        };
        if self.keylock {
            self.pitch_wirksam = self.pitch;
            self.step = basis.clamp(0.05, 20.0);
            self.wsola.setze_dehnung(1.0 / self.pitch);
        } else {
            let grenze = pitch_grenze(rate, self.geraete_rate, false);
            #[cfg(test)]
            let grenze = if self.pitch_ohne_grenze { None } else { grenze };
            self.pitch_wirksam = grenze.map_or(self.pitch, |g| self.pitch.min(g));
            self.step = (basis * self.pitch_wirksam).clamp(0.05, 20.0);
        }
        self.slip_schritt = if self.keylock {
            self.step * self.pitch_wirksam
        } else {
            self.step
        };
        self.skala = self.berechne_skala();
        self.bank = self.waehle_bank();
    }

    /// Die Bank zur jetzigen Skala — wie die Skala einmal je Änderung von Schritt, Pitch oder Key-Lock
    /// gewählt (eine Bisektion über die Tabelle), nie im Samplepfad.
    ///
    /// Die Tabelle entsteht in [`Deck::neu`]; hier wird sie nur gelesen (`bank_tabelle_falls_gebaut`
    /// baut nie). Eine Skala unter [`DECK_SKALA_MIN`] gilt als diese — so klemmt auch der Lesekopf.
    fn waehle_bank(&self) -> Option<&'static Bank> {
        if self.skala >= 1.0 {
            return None;
        }
        let ratenwandler = self.keylock || self.pitch_wirksam == 1.0;
        let toleranz = if ratenwandler {
            TOLERANZ_RATE
        } else {
            TOLERANZ_VARISPEED
        };
        bank_tabelle_falls_gebaut()?.waehle(self.skala, toleranz)
    }

    /// Wie oft die Nachschub-Schleife des Dehners ihre Obergrenze erreichte ([`KEYLOCK_LESEN_MAX`]).
    /// Lebensdauer des Decks; im Betrieb null. Der Callback meldet den Stand je Hostblock an die
    /// Telemetrie.
    pub fn keylock_deckel(&self) -> u64 {
        self.keylock_deckel
    }

    /// Die Skala des Wandlerkerns zum jetzigen Schritt — einmal je Änderung von Schritt, Pitch oder
    /// Key-Lock gerechnet, nie im Samplepfad.
    ///
    /// * `step ≤ 1` (aufwärts, gleiche Rate, Zeitlupe): 1 — der Zeilenpfad, zwei Skalarprodukte,
    ///   ungedehnt. Der Kern liegt relativ zur Quelle, sein Sperrbereich ab deren Nyquistfrequenz.
    fn berechne_skala(&self) -> f64 {
        if self.step <= 1.0 {
            return 1.0;
        }
        if self.keylock || self.pitch_wirksam == 1.0 {
            return skala_fest(self.step);
        }
        let grenze = schwelle(self.geraete_rate as u32, HOERBAND_HZ);
        if self.step > grenze {
            grenze / self.step
        } else {
            1.0
        }
    }

    /// Der gewünschte Tempofaktor; der klingende steht in [`Deck::pitch_wirksam`].
    pub fn pitch(&self) -> f64 {
        self.pitch
    }

    /// Der Tempofaktor, der klingt: der gewünschte, ohne Key-Lock höchstens [`pitch_grenze`] der Quelle. Nur
    /// für Tests — im Betrieb rechnet der Statusbericht dieselbe [`pitch_grenze`] selbst aus Quellrate,
    /// Geräterate und Key-Lock; ein Getter ohne Aufrufer wäre toter Code.
    #[cfg(test)]
    pub fn pitch_wirksam(&self) -> f64 {
        self.pitch_wirksam
    }

    /// Legt eine Schleife und schaltet sie ein.
    ///
    /// Zu kurze Schleifen werden auf [`MIN_LOOP_FRAMES`] aufgeblasen. Liegt der
    /// Lesezeiger ausserhalb, springt er an den Anfang der Schleife — sonst
    /// liefe der Track weiter und die Schleife griffe nie.
    pub fn setze_loop(&mut self, von: u64, bis: u64) {
        self.lege_loop(von, bis, false);
    }

    /// Legt eine Schleife über Schläge (`setBeatloop`) und hält den Track dabei im Takt.
    ///
    /// Ihr Anfang liegt auf dem nächsten Schlag, in der zweiten Hälfte eines Schlags also vor dem Zeiger.
    /// [`Self::setze_loop`] spränge dorthin; das Deck läge danach bis zu einem halben Schlag (234 ms bei 128 BPM) neben
    /// dem anderen, auch nach dem Ausschalten.
    pub fn setze_beatloop(&mut self, von: u64, bis: u64) {
        self.lege_loop(von, bis, true);
    }

    fn lege_loop(&mut self, von: u64, bis: u64, im_takt: bool) {
        let grenze = self.frames_u64();
        if grenze == 0 {
            return;
        }
        // Die Wunschlänge, mindestens [`MIN_LOOP_FRAMES`], höchstens die ganze Datei —
        // eine Datei unter [`MIN_LOOP_FRAMES`] Frames hat darum eine kürzere Schleife.
        let laenge = bis.saturating_sub(von).max(MIN_LOOP_FRAMES).min(grenze);
        let von = von.min(grenze - laenge);
        let bis = von + laenge;
        if bis <= von {
            return;
        }
        let war_an = self.loop_an;
        let alte_kante = self.loop_out;
        self.loop_in = von as i64;
        self.loop_out = bis as i64;
        self.loop_an = true;
        // Ein offener Sprung (`sprung_ziel`) steht noch nicht an seiner Stelle.
        let im_takt = im_takt && self.sprung_ziel.is_none();
        let laenge = self.loop_out - self.loop_in;
        // Ohne Key-Lock ist die gehörte Stelle der Lesekopf selbst.
        let stelle = if im_takt && self.vorlauf() > 0.0 {
            i64::try_from(self.hoerframe()).unwrap_or(i64::MAX)
        } else {
            self.pos
        };
        let bleibt = if im_takt {
            self.loop_in - stelle <= laenge && stelle <= self.pos && self.pos < self.loop_out
        } else {
            self.pos >= self.loop_in && self.pos < self.loop_out
        };
        let springt = !bleibt;
        // Der Ring der alten Stelle einer Blende gehört der Blende; sie fängt neu an.
        self.kopf_alt.vergessen();
        // Der Ring der Hauptstelle bleibt über das Einschalten warm: Er ist die Geschichte des Ausgangs, und sie hält
        // den Ausgang stetig — wie beim Einlauf von draußen. Ein `vergessen()` ließe die Stützstellen vor `loop_in`
        // aus dem Schleifenende lesen (periodische Fortsetzung), wenn die Schleife an der Stelle des Zeigers beginnt:
        // ein Sprung im Ausgang, den keine Blende deckt, weil der Zeiger nicht springt.
        #[cfg(test)]
        let wie_vorher = self.schleife_vergisst_beide_ringe;
        #[cfg(not(test))]
        let wie_vorher = false;
        if springt || wie_vorher {
            self.kopf.vergessen();
        } else {
            self.kopf.vergessen_ab(if war_an {
                alte_kante.min(self.loop_out)
            } else {
                self.loop_out
            });
        }
        if springt {
            let ziel = if !im_takt {
                self.loop_in
            } else if stelle < self.loop_out && self.loop_in - stelle <= laenge {
                stelle
            } else {
                // Weit davor oder dahinter: um ganze Längen hinein.
                self.loop_in + (stelle - self.loop_in).rem_euclid(laenge)
            };
            self.suche(ziel.max(0) as u64);
        }
    }

    /// Schaltet die Schleife ab. Der Track läuft an Ort und Stelle weiter.
    pub fn loop_aus(&mut self) {
        self.loop_an = false;
        // Die Ringe tragen Frames aus der Schleife über ihre Kanten hinaus: Der Track läuft gleich über
        // `loop_out` weiter und muss dort das lesen, was dort liegt.
        self.kopf.vergessen();
        self.kopf_alt.vergessen();
        if self.slip_an {
            self.slip_rueckkehr();
        }
    }

    /// Einschalten bindet die virtuelle Uhr im Callback an die wirkliche
    /// Datei-Position. Ausschalten benutzt den vorhandenen weichen Seek.
    pub fn setze_slip(&mut self, an: bool) {
        if an == self.slip_an || self.track.is_none() {
            return;
        }
        self.slip_an = an;
        if an {
            // Die Uhr beginnt bei dem, was man hört, nicht beim Lesekopf davor.
            self.slip_position = self.hoerstelle();
        } else {
            self.loop_aus();
            self.slip_rueckkehr();
        }
    }

    fn slip_rueckkehr(&mut self) {
        let frames = self.frames_u64();
        if self.slip_position >= frames as f64 {
            self.sprung_ziel = None;
            self.sprung_bruch = None;
            self.quellende_beenden(i64::try_from(frames).unwrap_or(i64::MAX));
        } else {
            // Muss die Rückkehr auf ihren Block warten, läuft das Ziel im selben Schritt mit wie die Slip-Uhr, auch wenn Slip
            // dabei ausgeht.
            let stelle = self.slip_position.max(0.0);
            let ganze = boden(stelle);
            self.springe_an(ganze as i64, Some(stelle - ganze));
        }
    }

    pub fn slip_position(&self) -> Option<f64> {
        self.slip_an.then_some(self.slip_position)
    }

    /// Nur fuer den Geraetewiederaufbau; kein zweiter oeffentlicher Seekweg.
    pub(crate) fn stelle_slip_position_wieder_her(&mut self, frame: f64) {
        if self.slip_an && frame.is_finite() {
            self.slip_position = frame.clamp(0.0, self.frames_u64() as f64);
        }
    }

    pub fn loop_laeuft(&self) -> bool {
        self.loop_an
    }

    /// Anfang und Ende der Schleife in Frames, oder `None`.
    pub fn loop_grenzen(&self) -> Option<(u64, u64)> {
        if self.loop_an {
            Some((self.loop_in.max(0) as u64, self.loop_out.max(0) as u64))
        } else {
            None
        }
    }

    pub fn laeuft(&self) -> bool {
        self.laeuft
    }

    pub fn am_ende(&self) -> bool {
        self.am_ende
    }

    pub fn hat_track(&self) -> bool {
        self.track.is_some()
    }

    /// Hinter dem Dateiende ist es Randstille und zählt als lesbar, wie in `DeckQuelle::frame`.
    ///
    /// Callbackpfad: eine Indexrechnung über die vorgehaltenen Leihen, ohne Allokation, ohne Schloss, ohne Panik.
    pub(crate) fn lesbar_ab(&self, frame: u64) -> bool {
        self.track.as_ref().is_some_and(|quelle| {
            quelle
                .frame(i64::try_from(frame).unwrap_or(i64::MAX))
                .is_some()
        })
    }

    /// Ob dieses Deck steht: [`Deck::naechster_frame`] gibt Stille und ändert nichts — das Deck läuft nicht, die
    /// Hülle steht auf null und am Ziel, keine Blende läuft, kein Sprung wartet. Ein Mixer darf den Kanal dann überspringen,
    /// solange der Kanalzug hinter ihm auch ruht. Es ist die Bedingung, unter der die ersten Zeilen von `naechster_frame`
    /// (Hülle, Sprungprüfung, Ruheabkürzung) zu einer Konstanten werden: Eine Hülle, die am Ziel steht, rechnet sich nicht
    /// weiter (`Glaetter::naechstes` ist dort ein Fixpunkt).
    #[inline]
    pub(crate) fn steht(&self) -> bool {
        !self.laeuft
            && self.huelle.wert() == 0.0
            && self.huelle.ruht()
            && self.blende_rest == 0
            && self.sprung_ziel.is_none()
    }

    /// Wo der Lesekopf steht, in Frames der Datei. Danach plant die Streamquelle ihren Vorhalt. Unter Key-Lock ist er
    /// dem Gehörten voraus: Wer meint, was klingt, nimmt [`Deck::hoerstelle`].
    pub fn position(&self) -> u64 {
        // Ein angemeldeter Sprung meldet sein Ziel. Er ist beschlossen — gehört wird
        // er nur noch nicht.
        if let Some(ziel) = self.sprung_ziel {
            return ziel.max(0) as u64;
        }
        // Am Ende steht der Lesezeiger auf dem letzten Frame, nicht dahinter
        // — sonst läse er Stille und das Ausblenden käme zu spät. Gemeldet wird
        // trotzdem die volle Länge: für die Anzeige ist der Track durch.
        if self.am_ende || self.keylock_quellende.is_some() {
            self.frames_u64()
        } else {
            self.pos.max(0) as u64
        }
    }

    /// Wie viele Quellframes der Lesekopf dem Gehörten voraus ist: das, was im Zeitdehner liegt und noch nicht
    /// ausgegeben ist, bei 48 kHz 21 bis 32 ms. Ohne Key-Lock null, denn dort ist der Dehner leer.
    #[inline]
    fn vorlauf(&self) -> f64 {
        let hinein = self.wsola.eingangsframes();
        if hinein == 0 {
            return 0.0;
        }
        let heraus = self.wsola.ausgegebene_quellzeit().unwrap_or(0.0);
        (hinein as f64 - heraus).max(0.0) * self.step
    }

    /// Die Stelle, die man gerade hört, in Frames der Datei mit Bruchteil: die, von der der nächste Ausgabeframe
    /// stammt.
    ///
    /// Ohne Key-Lock ist das der Lesekopf. Mit Key-Lock liest der Zeitdehner voraus, und das Gehörte liegt um
    /// `Deck::vorlauf` davor — in einer Schleife über deren Anfang zurück ans Ende, solange ihr letzter Rücksatz noch im
    /// Dehner liegt.
    pub fn hoerstelle(&self) -> f64 {
        let ende = self.frames_u64() as f64;
        if let Some(ziel) = self.sprung_ziel {
            return (ziel as f64 + self.sprung_bruch.unwrap_or(0.0))
                .max(0.0)
                .min(ende);
        }
        if self.am_ende {
            return ende;
        }
        let kopf = self.pos as f64 + self.frac;
        let r = self.ruecksatz;
        let zurueck = self.vorlauf();
        // Wie weit das Gehörte noch vor dem letzten Rücksatz liegt; danach ist der Weg zum Lesekopf gerade.
        let davor = zurueck - (kopf - r.von as f64);
        let stelle = if r.summe == 0 || davor <= 0.0 {
            kopf - zurueck
        } else {
            let in_der_schleife = r.summe as f64 - davor;
            if in_der_schleife >= 0.0 {
                r.von as f64 + in_der_schleife % (r.laenge.max(1) as f64)
            } else {
                r.von as f64 + in_der_schleife
            }
        };
        stelle.max(0.0).min(ende)
    }

    /// [`Deck::hoerstelle`] in ganzen Frames, für Bericht, Raster und Marken. Ohne Vorlauf Zahl für Zahl
    /// [`Deck::position`].
    pub fn hoerframe(&self) -> u64 {
        if self.sprung_ziel.is_some() || self.am_ende || self.vorlauf() <= 0.0 {
            return self.position();
        }
        self.hoerstelle() as u64
    }

    /// Gesamtlänge in Frames, oder 0 ohne Track.
    pub fn frames(&self) -> usize {
        usize::try_from(self.frames_u64()).unwrap_or(usize::MAX)
    }

    /// Gesamtlänge ohne plattformabhaengige Verengung.
    pub fn frames_u64(&self) -> u64 {
        self.track.as_ref().map_or(0, DeckQuelle::frames_u64)
    }

    /// Abtastrate des geladenen Tracks, oder 0.
    pub fn track_rate(&self) -> u32 {
        self.track.as_ref().map_or(0, DeckQuelle::abtastrate)
    }

    pub(crate) fn quellen_epoche(&self) -> u64 {
        self.quellen_epoche
    }

    /// Nominale Ausgaben bis `am_ende`, ohne DAC-/Ausklang-/Nachschubgarantie.
    /// Alle Daten stammen aus genau diesem lokalen angewendeten Deckzustand.
    pub(crate) fn rest_ausgabe_frames(&self) -> Result<u64, crate::audio::deck_rest::RestGrund> {
        use crate::audio::deck_rest::RestGrund;
        if self.track.is_none() || self.frames_u64() == 0 {
            return Err(RestGrund::KeineQuelle);
        }
        if self.am_ende {
            return Err(RestGrund::Ende);
        }
        if !self.laeuft {
            return Err(RestGrund::Pause);
        }
        if self.loop_an {
            return Err(RestGrund::Loop);
        }
        if self.slip_an {
            return Err(RestGrund::Slip);
        }
        if self.sprung_ziel.is_some() {
            return Err(RestGrund::Seek);
        }
        if self.luecke_frames != 0 || self.bereit_offen.is_some() {
            return Err(RestGrund::PcmWarten);
        }
        if !self.step.is_finite()
            || self.step <= 0.0
            || !self.frac.is_finite()
            || self.frames_u64() > (1u64 << 53)
        {
            return Err(RestGrund::Messwert);
        }
        let eingang_rest =
            (self.frames_u64() as f64 - self.pos as f64 - self.frac).max(0.0) / self.step;
        if self.dehner_aktiv() {
            let ende = self
                .keylock_quellende
                .unwrap_or(self.wsola.eingangsframes() as f64 + eingang_rest);
            return self.wsola.rest_ausgabe_bis(ende).ok_or(RestGrund::Messwert);
        }
        let rest = eingang_rest.ceil();
        if !rest.is_finite() || rest < 0.0 || rest >= u64::MAX as f64 {
            return Err(RestGrund::Messwert);
        }
        Ok(rest as u64)
    }

    /// Der Wert wird im Callback rein lokal und sättigend erhöht. Der Telemetriepfad
    /// kann ihn einmal je Hostblock lesen, ohne Atomics oder eine Sperre in den
    /// Samplepfad zu bringen.
    pub fn stream_unterlaeufe(&self) -> u64 {
        self.stream_unterlaeufe
    }

    /// Der nächste Ausgabe-Frame als `(links, rechts)`.
    #[inline]
    pub fn naechster_frame(&mut self) -> (f32, f32) {
        // Hier wirkt nur die Hülle; der Kanalfader steht im Mixer.
        let pegel = self.huelle.naechstes();

        if self.track.is_none() {
            return (0.0, 0.0);
        }

        // Genau einmal je AUSGABEframe, auch unter Keylock. Vorleseframes
        // des Dehners und Schleifenwraps sind keine weitere verstrichene Zeit.
        if self.slip_an && self.laeuft {
            self.slip_position =
                (self.slip_position + self.slip_schritt).min(self.frames_u64() as f64);
        }

        // Ein angemeldeter Sprung wird geprüft, bevor irgendetwas gelesen
        // wird: Ist sein Ziel angekommen, soll schon dieser Frame von dort
        // klingen und nicht erst der nächste.
        if self.sprung_ziel.is_some() {
            self.pruefe_sprung();
        }

        // Ein ruhendes Deck rechnet nicht. Pausiert, Huelle auf exakt null, keine
        // Ueberblendung mehr offen: Dann ist das Ergebnis Stille, und der Wandlerkern (bis
        // zu 480 Taps je Frame und Kanal) waere Arbeit fuer eine Null.
        if !self.laeuft && pegel == 0.0 && self.blende_rest == 0 {
            return (0.0, 0.0);
        }

        // Der Anlauf: Der erste Frame nach einem Play oder Sprung klingt erst, wenn
        // die Stelle bereit ist — vier Stützstellen und Vorlauf —, nicht schon bei der
        // ersten lesbaren Stützstelle. Ein Deck im Fluss (keine Messung offen) zahlt dafür
        // einen Vergleich; ein residentes nie mehr.
        if self.bereit_offen.is_some()
            && self.sprung_ziel.is_none()
            && !self.lesbar_bereit(self.pos)
        {
            return self.stream_luecke(pegel);
        }

        // Mit Key-Lock liegt der Dehner zwischen Leser und Ausgang: Er
        // bekommt so viele Frames, wie er für seinen nächsten Block braucht,
        // und gibt genau einen zurück.
        //
        // Die Nachschub-Schleife läuft nur beim ersten Block und nach einem Sprung über
        // mehr als ein paar Frames; danach ist es meist einer.
        if self.dehner_aktiv() {
            let mut fehlt = self.wsola.braucht();
            let mut wache = 0;
            while fehlt > 0 && wache < KEYLOCK_LESEN_MAX {
                let Some((l, r)) = self.lies_und_weiter() else {
                    return self.stream_luecke(pegel);
                };
                self.wsola.schiebe(l, r);
                fehlt -= 1;
                wache += 1;
                if fehlt == 0 {
                    fehlt = self.wsola.braucht();
                }
            }
            // Der Fall zählt lokal, wie `fehl_neu`: ein Vergleich und eine Addition, kein Atomic im
            // Samplepfad; der Callback speichert den Stand je Hostblock in die Telemetrie.
            if fehlt > 0 {
                self.keylock_deckel = self.keylock_deckel.saturating_add(1);
            }
            let (mut l, mut r) = self.wsola.hole();
            // Die Halte-Blende am Pfadwechsel: Kommt der Ausgang aus der Rohlesung (Ausklang einer Pause), aus dem
            // Pfad ohne Key-Lock (Umschalten im Lauf) oder aus einem Sprung, gibt er den letzten Ausgabewert noch her
            // und blendet über [`BLENDE_FRAMES`] in den Dehner. Eine Blende mit altem Kopf gibt es in diesem Pfad nie:
            // `springe_mit` stellt sie im Dehner-Pfad nicht scharf.
            if self.blende_rest > 0 && self.blende_nur_halt {
                let anteil = f32::from(u16::try_from(self.blende_rest).unwrap_or(u16::MAX))
                    / self.blende_laenge as f32;
                l = l * (1.0 - anteil) + self.blende_halt.0 * anteil;
                r = r * (1.0 - anteil) + self.blende_halt.1 * anteil;
                self.blende_rest -= 1;
            }
            let frame = self.stream_frame_erfolgreich(l, r, pegel);
            if let Some(ende) = self.keylock_quellende
                && self
                    .wsola
                    .ausgegebene_quellzeit()
                    .is_some_and(|t| t >= ende)
            {
                // Der letzte echte Dehnerframe bleibt der Haltewert des Ausklangs.
                let frames = i64::try_from(self.frames_u64()).unwrap_or(i64::MAX);
                self.quellende_beenden(frames);
            }
            return frame;
        }

        if self.track.is_none() {
            return (0.0, 0.0);
        }

        // Der Wert an der Stelle: gleiche Rate und Tempo 1,0 reichen bitgleich durch, sonst rechnet der
        // Wandlerkern.
        let Some((mut links, mut rechts)) = self.lies_haupt() else {
            return self.stream_luecke(pegel);
        };

        // Läuft noch eine Überblendung? Dann die alte Stelle dazumischen.
        if self.blende_rest > 0 {
            let anteil = naht_anteil(self.blende_rest, self.blende_laenge, self.blende_sanft);
            // Am Schleifenwrap gibt es keinen alten Kopf.
            let alt = if self.blende_nur_halt {
                None
            } else {
                self.lies_alt()
            };
            if let Some((alt_l, alt_r)) = alt {
                links = links * (1.0 - anteil) + alt_l * anteil;
                rechts = rechts * (1.0 - anteil) + alt_r * anteil;

                // Der alte Zeiger läuft mit, sonst stünde die ausklingende Stelle
                // still und wäre als kurzer Ton hörbar.
                self.alt_frac += self.step;
                let ganze = boden(self.alt_frac);
                self.alt_pos += ganze as i64;
                self.alt_frac -= ganze;
                self.blende_rest -= 1;
            } else {
                links = links * (1.0 - anteil) + self.blende_halt.0 * anteil;
                rechts = rechts * (1.0 - anteil) + self.blende_halt.1 * anteil;
                self.blende_rest -= 1;
            }
        }

        if self.laeuft {
            // Der Haltewert eines Wraps ist dieser Frame: `weiter()` kann die Schleife wickeln, und
            // `springe_mit` hält dann `letzter_stream_frame`. Eine Zuweisung, kein Atomic.
            self.merke_ausgabeframe(links, rechts);
            self.weiter(self.frames_u64());
        }

        self.stream_frame_erfolgreich(links, rechts, pegel)
    }

    /// Ein Teilblock im reinen Durchreichen in einem Zug.
    ///
    /// Spielt das Deck eine residente Quelle mit der Rate des Geräts bei Tempo 1,0 an einer ganzen Stelle — kein
    /// Key-Lock, kein Slip, kein Sprung, keine offene Messung, keine Blende, keine Lücke, Hülle und Lückenhülle stehen
    /// —, und erreicht es in den nächsten `n` Frames weder das Ende seiner Schleife noch das der Quelle, dann gibt
    /// [`Deck::naechster_frame`] in jedem dieser Frames `(l · 1 · h, r · 1 · h)` des nächsten Quellframes und rückt um
    /// genau einen weiter. Genau das geschieht hier in einer Schleife: dieselben Multiplikationen in derselben
    /// Klammerung, derselbe Zustand danach (Stelle, Bruchteil +0,0, letzter Frame, eingerastete Glätter).
    #[inline]
    pub fn frames_durchreichen(&mut self, l: &mut [f32], r: &mut [f32]) -> bool {
        let n = l.len().min(r.len());
        if n == 0
            || !self.laeuft
            || self.keylock
            || self.slip_an
            || self.sprung_ziel.is_some()
            || self.bereit_offen.is_some()
            || self.blende_rest != 0
            || self.luecke_frames != 0
            || self.step != 1.0
            || self.frac != 0.0
            || self.pos < 0
        {
            return false;
        }
        // Nur im Test: Der Gegenentwurf rührt in `lies_haupt` den Ring an, auch beim Durchreichen.
        #[cfg(test)]
        if self.ring_vergisst_an_der_kante {
            return false;
        }
        let Some(DeckQuelle::Resident(track)) = self.track.as_ref() else {
            return false;
        };
        // `weiter` prüft nach jedem Frame, ob die Stelle die Schleifenkante oder das Ende erreicht: Nach dem letzten
        // dieser Frames steht sie auf `pos + n`, und die muss noch davor liegen.
        let Ok(schritte) = i64::try_from(n) else {
            return false;
        };
        let Some(danach) = self.pos.checked_add(schritte) else {
            return false;
        };
        let ende = i64::try_from(track.frames()).unwrap_or(i64::MAX);
        if danach >= ende || (self.loop_an && danach >= self.loop_out) {
            return false;
        }
        let Some(huelle) = self.huelle.fest() else {
            return false;
        };
        if self
            .stream_huelle
            .fest()
            .is_none_or(|z| z.to_bits() != 1.0f32.to_bits())
        {
            return false;
        }
        let stream_pegel = 1.0f32;
        let start = self.pos as usize;
        let mut letzter = self.letzter_stream_frame;
        for (k, (a, b)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
            let (links, rechts) = track.frame(start + k);
            letzter = (links, rechts);
            *a = links * stream_pegel * huelle;
            *b = rechts * stream_pegel * huelle;
        }
        // Der Zustand nach `n` Rufen: die Glätter eingerastet, die Stelle `n` weiter, der Bruchteil +0,0
        // (`(0 + 1) − 1`), der letzte Frame gemerkt.
        let _ = self.huelle.konstant();
        let _ = self.stream_huelle.konstant();
        self.pos = danach;
        self.frac = 0.0;
        self.letzter_stream_frame = letzter;
        true
    }

    /// Ein Teilblock über den Wandlerkern, ohne die Prüfungen je Frame.
    ///
    /// Dieselben Bedingungen wie [`Deck::frames_durchreichen`], aber für jeden Schritt und jeden Bruchteil: Frame für
    /// Frame liest der Kopf an der Stelle ([`Deck::lies_haupt`], derselbe Kern, dieselbe Bank) und rückt sie genau wie
    /// `weiter` vor (`frac + step`, Boden, Rest). Gibt die Zahl der geschriebenen Frames zurück (0 bis `n`); bei 0 hat
    /// sich nichts geändert.
    #[inline]
    pub fn frames_lesen(&mut self, l: &mut [f32], r: &mut [f32]) -> usize {
        if l.is_empty()
            || r.is_empty()
            || !self.laeuft
            || self.keylock
            || self.slip_an
            || self.sprung_ziel.is_some()
            || self.bereit_offen.is_some()
            || self.blende_rest != 0
            || self.luecke_frames != 0
        {
            return 0;
        }
        #[cfg(test)]
        if self.ring_vergisst_an_der_kante {
            return 0;
        }
        // Nur residente Quellen: Sie liefern jede Stützstelle, eine Lücke gibt es nicht.
        let ende = match self.track.as_ref() {
            Some(DeckQuelle::Resident(track)) => i64::try_from(track.frames()).unwrap_or(i64::MAX),
            _ => return 0,
        };
        let Some(huelle) = self.huelle.fest() else {
            return 0;
        };
        if self
            .stream_huelle
            .fest()
            .is_none_or(|z| z.to_bits() != 1.0f32.to_bits())
        {
            return 0;
        }
        let stream_pegel = 1.0f32;
        let mut fertig = 0;
        let mut letzter = self.letzter_stream_frame;
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let frac = self.frac + self.step;
            let ganze = boden(frac);
            let pos = self.pos + ganze as i64;
            if pos >= ende || (self.loop_an && pos >= self.loop_out) {
                break;
            }
            let Some((links, rechts)) = self.lies_haupt() else {
                break;
            };
            self.frac = frac - ganze;
            self.pos = pos;
            letzter = (links, rechts);
            *a = links * stream_pegel * huelle;
            *b = rechts * stream_pegel * huelle;
            fertig += 1;
        }
        if fertig > 0 {
            let _ = self.huelle.konstant();
            let _ = self.stream_huelle.konstant();
            self.letzter_stream_frame = letzter;
        }
        fertig
    }

    /// Merkt den Ausgabeframe dieses Aufrufs als den Wert, den ein Wrap in `weiter()` hält.
    #[inline(always)]
    fn merke_ausgabeframe(&mut self, links: f32, rechts: f32) {
        #[cfg(test)]
        if self.haltewert_vorletzter {
            return;
        }
        self.letzter_stream_frame = (links, rechts);
    }

    /// Ob der nächste Frame den Dehner-Pfad nimmt: Key-Lock an und das Deck läuft. Dieser Pfad kennt keine
    /// Blende mit altem Kopf, sondern nur die Halte-Blende; eine andere senkte er nie. Die Bedingung steht an
    /// einer Stelle, damit der Pfad ([`Deck::naechster_frame`]), die Entscheidung, ob ein Sprung eine Blende scharf
    /// stellt ([`Deck::springe_mit`]), und die Halte-Blende von Pause und Umschalten nicht auseinanderlaufen: Im
    /// Stand (`laeuft` falsch) nimmt der Frame den Pfad ohne Dehner, und der baut jede Blende ab.
    #[inline(always)]
    fn dehner_aktiv(&self) -> bool {
        self.keylock && self.laeuft
    }

    /// Die Halte-Blende: Der Ausgang gibt den letzten Ausgabewert noch her (`letzter_stream_frame`, vor Hülle und
    /// Lückenpegel) und blendet über [`BLENDE_FRAMES`] in das, was der nächste Pfad liefert — dieselbe Mechanik wie am
    /// Schleifenwrap, die ein Wert statt eines alten Kopfes trägt. Sie steht an jedem Wechsel zwischen dem
    /// Dehner-Pfad und dem ohne, an dem der Wert des einen nicht der Fortsetzung des anderen ist: Pause, Play im
    /// Ausklang, Umschalten des Key-Locks im Lauf, Sprung im Lauf. Eine Zuweisung von drei Feldern.
    #[inline]
    fn halte_blende_scharf(&mut self) {
        self.blende_halt = self.letzter_stream_frame;
        self.blende_nur_halt = true;
        self.blende_laenge = BLENDE_FRAMES;
        self.blende_sanft = false;
        self.blende_rest = BLENDE_FRAMES;
    }

    /// Ob ein Pfadwechsel unter Key-Lock die Halte-Blende nimmt — im Betrieb immer.
    #[inline(always)]
    fn pfad_haelt(&self) -> bool {
        #[cfg(test)]
        if self.pfad_ohne_halte_blende || self.keylock_blende_wie_vorher {
            return false;
        }
        true
    }

    /// Ob das Umschalten des Key-Locks den Lesekopf auf die gehörte Stelle setzt — im Betrieb immer.
    #[inline(always)]
    fn zieht_um(&self) -> bool {
        #[cfg(test)]
        if self.pfad_doppelsprung_wie_vorher || !self.pfad_haelt() {
            return false;
        }
        true
    }

    /// Ob Play auf ein laufendes Deck die Halte-Blende stehen lässt.
    #[inline(always)]
    fn pfad_play_laesst_stehen(&self) -> bool {
        #[cfg(test)]
        if self.pfad_play_beendet_blende {
            return false;
        }
        true
    }

    /// Ob ein Sprung, der in eine laufende Blende fällt, vom letzten Ausgabewert blendet statt von einem alten Kopf —
    /// im Betrieb immer, mit und ohne Key-Lock.
    #[inline(always)]
    fn doppelsprung_vom_halt(&self) -> bool {
        #[cfg(test)]
        if self.pfad_doppelsprung_wie_vorher {
            return self.keylock;
        }
        true
    }

    /// Leert den Dehner und beendet die Halte-Blende an seinem Eingang. Gerufen beim Umschalten des Key-Locks, beim
    /// Laden und bei jedem Sprung außer dem Wrap — dort wäre ein Rest der Blende ein Haltewert von einer Stelle, die
    /// niemand mehr hört.
    #[inline]
    fn dehner_leeren(&mut self) {
        self.wsola.leere();
        self.ruecksatz = Ruecksatz::default();
        self.keylock_quellende = None;
        self.wrap_rest = 0;
    }

    #[cfg(test)]
    pub(crate) fn keylock_ende_wie_vorher(&mut self) {
        self.keylock_ende_wie_vorher = true;
    }

    /// Beim Wrap springt der Eingang des Dehners an den Schleifenanfang. Ist die Länge der Schleife kein Vielfaches der
    /// Periode, ist das ein Sprung um bis zu die doppelte Amplitude (1,141 an einem Sinus der Amplitude 1, 523 Hz, 4 817
    /// Frames). Darum blendet der Eingang über [`BLENDE_FRAMES`] vom letzten Eingangswert in das Material des
    /// Schleifenanfangs ([`Deck::lies_und_weiter`]): Der Dehner sieht keine Kante. Der Haltewert ist der Wert, den der
    /// Dehner zuletzt bekam — wie am Wrap ohne Key-Lock der letzte Ausgabewert.
    #[inline]
    fn wrap_im_dehner(&mut self, letzter_eingang: (f32, f32)) {
        // Für `hoerstelle`: Hört man noch das Ende, während der Kopf schon vorn liest? Wickelt eine andere Schleife als
        // zuletzt, zählt nur sie.
        let laenge = (self.loop_out - self.loop_in).max(1);
        let gleich = self.ruecksatz.von == self.loop_in && self.ruecksatz.laenge == laenge;
        let bisher = if gleich { self.ruecksatz.summe } else { 0 };
        self.ruecksatz = Ruecksatz {
            von: self.loop_in,
            laenge,
            summe: bisher.saturating_add(laenge),
        };
        #[cfg(test)]
        match self.wrap_modus {
            WrapModus::Kleben => {}
            WrapModus::WieRunde13 => return,
            WrapModus::HalteAusgang => {
                self.halte_blende_scharf();
                return;
            }
            WrapModus::LeerenUndHalten => {
                self.wsola.leere();
                self.halte_blende_scharf();
                return;
            }
        }
        self.wrap_halt = letzter_eingang;
        self.wrap_laenge = if self.loop_naht_sanft {
            self.sanfte_nahtlaenge(BLENDE_FRAMES)
        } else {
            BLENDE_FRAMES
        };
        self.wrap_sanft = self.loop_naht_sanft && self.wrap_laenge > BLENDE_FRAMES;
        self.wrap_rest = self.wrap_laenge;
    }

    /// Ob ein Sprung außer dem Wrap den Dehner leert — im Betrieb immer.
    #[inline(always)]
    fn pfad_leert(&self) -> bool {
        #[cfg(test)]
        if self.pfad_ohne_leeren {
            return false;
        }
        true
    }

    /// Nur im Test: weder Halte-Blende noch Leeren, zum Vergleich mit dem Betrieb.
    #[cfg(test)]
    pub(crate) fn pfad_stand_ohne_reparatur(&mut self) {
        self.pfad_ohne_halte_blende = true;
        self.pfad_ohne_leeren = true;
    }

    /// Nur im Test: Ein Sprung in eine laufende Blende blendet vom alten Kopf.
    #[cfg(test)]
    pub(crate) fn pfad_doppelsprung_ohne_reparatur(&mut self) {
        self.pfad_doppelsprung_wie_vorher = true;
    }

    /// Nur im Test: Ein Sprung in eine laufende Blende blendet vom alten Kopf.
    #[cfg(test)]
    pub(crate) fn wrap_ohne_reparatur(&mut self) {
        self.wrap_modus = WrapModus::WieRunde13;
    }

    /// Beendet beim Start unter Key-Lock eine stehende Blende — dort, wo Play nicht aus dem Ausklang kommt (aus der Ruhe,
    /// oder auf ein laufendes Deck): Der Dehner-Pfad, der jetzt übernimmt, baut nur die Halte-Blende ab. Aus dem Ausklang
    /// stellt Play selbst die Halte-Blende scharf.
    #[inline]
    fn blende_beim_play_beenden(&mut self) {
        self.blende_beenden();
    }

    /// Beendet eine noch laufende Blende — der Pfad ohne Key-Lock, der sie abbaut, wird verlassen.
    #[inline]
    fn blende_beenden(&mut self) {
        #[cfg(test)]
        if self.keylock_blende_wie_vorher {
            return;
        }
        self.blende_rest = 0;
    }

    /// Beendet eine laufende Blende beim Wechsel der Quelle — Laden und Entladen.
    #[inline]
    fn blende_beim_wechsel_beenden(&mut self) {
        #[cfg(test)]
        if self.laden_laesst_blende_stehen {
            return;
        }
        self.blende_beenden();
    }

    /// Liest einen Frame an der aktuellen Stelle und rückt den Zeiger vor.
    ///
    /// Nur für den Key-Lock-Pfad: Dort füttert der Leser den Dehner, statt direkt auszugeben. Die Überblendung nach
    /// einem Sprung ist hier nicht die des Lesers, sondern die Halte-Blende vor dem Dehner.
    #[inline]
    fn lies_und_weiter(&mut self) -> Option<(f32, f32)> {
        let mut frame = self.lies_haupt()?;
        if self.wrap_rest > 0 {
            let anteil = naht_anteil(self.wrap_rest, self.wrap_laenge, self.wrap_sanft);
            frame.0 = frame.0 * (1.0 - anteil) + self.wrap_halt.0 * anteil;
            frame.1 = frame.1 * (1.0 - anteil) + self.wrap_halt.1 * anteil;
            self.wrap_rest -= 1;
        }
        if self.weiter(self.frames_u64()) {
            self.wrap_im_dehner(frame);
        }
        Some(frame)
    }

    /// Der Wert an der Hauptstelle (`pos`, `frac`) — siehe [`Deck::lies_kopf`].
    #[inline]
    fn lies_haupt(&mut self) -> Option<(f32, f32)> {
        let schleife = self.schleife_um(self.pos);
        // Nur im Test: der Gegenentwurf — der Ring vergisst an der Kante.
        #[cfg(test)]
        if self.ring_vergisst_an_der_kante {
            let drin = schleife.is_some();
            if drin != self.regime_haupt {
                self.kopf.vergessen();
                self.regime_haupt = drin;
            }
        }
        Self::lies_kopf(
            self.track.as_ref(),
            &mut self.kopf,
            self.step,
            self.skala,
            self.bank,
            (self.pos, self.frac),
            schleife,
        )
    }

    /// Der Wert an der alten Stelle (`alt_pos`, `alt_frac`) einer Blende, aus dem alten Kopf.
    #[inline]
    fn lies_alt(&mut self) -> Option<(f32, f32)> {
        let schleife = self.schleife_um(self.alt_pos);
        #[cfg(test)]
        if self.ring_vergisst_an_der_kante {
            let drin = schleife.is_some();
            if drin != self.regime_alt {
                self.kopf_alt.vergessen();
                self.regime_alt = drin;
            }
        }
        Self::lies_kopf(
            self.track.as_ref(),
            &mut self.kopf_alt,
            self.step,
            self.skala,
            self.bank,
            (self.alt_pos, self.alt_frac),
            schleife,
        )
    }

    /// Die Schleife, in der die Stelle `pos` liegt: `Some((von, bis))`, solange eine läuft und die Stelle darin
    /// steht — dann liest der Wandlerkern seine Stützstellen nur aus ihr ([`schleifenindex`]). Eine Stelle
    /// außerhalb (der Lauf vor der Schleife, die alte Stelle einer Blende von draußen) liest, was dort wirklich
    /// liegt: Dort hört man die Musik, nicht die Schleife.
    #[inline]
    fn schleife_um(&self, pos: i64) -> Option<(i64, i64)> {
        #[cfg(test)]
        if self.stuetzstellen_ausserhalb {
            return None;
        }
        (self.loop_an && pos >= self.loop_in && pos < self.loop_out)
            .then_some((self.loop_in, self.loop_out))
    }

    /// Der Wert der Quelle an der Stelle `pos + frac`:
    ///
    /// * Tempo 1,0 und gleiche Rate (`step` exakt 1) an einer ganzen Stelle: bitgleiches
    ///   Durchreichen, das Frame selbst — wie das Hermite-Polynom bei `x = 0`, ohne Rechnung.
    /// * Sonst der Wandlerkern der Echtzeitstufe um die Stelle: bandbegrenzt, ungedehnt (Zeilenpfad)
    ///   oder gedehnt (`skala` unter 1, siehe [`Deck::berechne_skala`]) — gedehnt aus der Bank, wenn das Deck
    ///   eine hat ([`Deck::waehle_bank`]), sonst über den Gather-Pfad des Kerns.
    #[inline]
    fn lies_kopf(
        track: Option<&DeckQuelle>,
        kopf: &mut Lesekopf,
        step: f64,
        skala: f64,
        bank: Option<&Bank>,
        stelle: (i64, f64),
        schleife: Option<(i64, i64)>,
    ) -> Option<(f32, f32)> {
        let quelle = track?;
        let (pos, frac) = stelle;
        if step == 1.0 && frac == 0.0 {
            return quelle.frame(pos);
        }
        if let Some(bank) = bank {
            return kopf.lies_bank(bank, pos, frac, |i| {
                quelle.frame(schleifenindex(i, schleife))
            });
        }
        kopf.lies(pos, frac, skala, |i| {
            quelle.frame(schleifenindex(i, schleife))
        })
    }

    #[inline]
    fn stream_frame_erfolgreich(&mut self, links: f32, rechts: f32, pegel: f32) -> (f32, f32) {
        if self.luecke_frames != 0 || (self.bereit_offen.is_some() && self.sprung_ziel.is_none()) {
            self.wieder_da();
        }
        self.stream_huelle.setze_ziel(1.0);
        let stream_pegel = self.stream_huelle.naechstes();
        self.letzter_stream_frame = (links, rechts);
        (links * stream_pegel * pegel, rechts * stream_pegel * pegel)
    }

    /// Das Material ist da: Die Lücke endet, die Wartezeit wird gezählt. Selten
    /// gerufen — einmal je Lücke und je Start oder Sprung —, darum `cold`.
    #[cold]
    fn wieder_da(&mut self) {
        let laenge = std::mem::take(&mut self.luecke_frames);
        self.warte_frames = 0;
        let fertig = self.sprung_ziel.is_none();
        let bereit = if fertig {
            self.bereit_offen.take()
        } else {
            None
        };
        if let Some(z) = self.zaehler() {
            if laenge != 0 {
                z.laengste_luecke
                    .fetch_max(u64::from(laenge), Ordering::Relaxed);
            }
            if fertig {
                z.wartet.store(false, Ordering::Relaxed);
            }
            if let Some(frames) = bereit {
                // Erst der Wert, dann die Zahl: Wer die neue Zahl sieht, sieht
                // auch ihren Wert (Release/Acquire mit dem Statusbericht).
                z.bereit_frames.store(frames, Ordering::Relaxed);
                z.bereit_anzahl.fetch_add(1, Ordering::Release);
            }
        }
    }

    #[inline]
    fn stream_luecke(&mut self, pegel: f32) -> (f32, f32) {
        let lief = self.laeuft;
        // Gezählt wird nur an einem laufenden Deck: Ein stehendes Deck rechnet weiter, solange
        // seine Hülle ausklingt (73,7 ms bei 48 kHz); springt es dabei an eine Stelle ohne Block,
        // fehlt kein Ton, und der Kopf rückt nicht vor — `streamFehlframesGesamt` nennt nur den
        // Start, der auf seinen Block wartet, und die Lücke im Spiel. Beide Zähler bleiben lokal;
        // der Telemetriezähler wird je Block als Delta gemeldet (`zaehler_veroeffentlichen`),
        // nicht mit einem Atomic je stillem Frame.
        if lief {
            self.stream_unterlaeufe = self.stream_unterlaeufe.saturating_add(1);
            self.fehl_neu = self.fehl_neu.saturating_add(1);
        }
        // Eine Lücke bricht eine offene Überblendung ab: Nur der Erfolgspfad senkt
        // `blende_rest`. Die Lücke blendet ohnehin selbst (`stream_huelle`, 2 ms), die Naht des
        // Sprungs ist damit verdeckt.
        self.blende_rest = 0;
        if lief {
            self.luecke_frames = self.luecke_frames.saturating_add(1);
            self.warte_frames = self.warte_frames.saturating_add(1);
            // Mit einem offenen Sprung hat `pruefe_sprung` diesen Frame schon gezählt (er spielte noch
            // die alte Stelle); fällt die ihrerseits aus, zählte er hier ein zweites Mal.
            if self.sprung_ziel.is_none()
                && let Some(offen) = self.bereit_offen.as_mut()
            {
                *offen = offen.saturating_add(1);
            }
        }
        let laenge = self.luecke_frames;
        let frist_um = lief && self.warte_frames >= self.warte_max;
        if lief && let Some(z) = self.zaehler() {
            if laenge == 1 {
                z.luecken.fetch_add(1, Ordering::Relaxed);
                z.wartet.store(true, Ordering::Relaxed);
            }
            // Alle 64 Frames: Auch eine Lücke, die nie endet, ist sichtbar.
            if laenge.is_multiple_of(64) {
                z.laengste_luecke
                    .fetch_max(u64::from(laenge), Ordering::Relaxed);
            }
        }
        if frist_um {
            self.warte_aufgeben();
        }
        self.stream_huelle.setze_ziel(0.0);
        let stream_pegel = self.stream_huelle.naechstes();
        (
            self.letzter_stream_frame.0 * stream_pegel * pegel,
            self.letzter_stream_frame.1 * stream_pegel * pegel,
        )
    }

    /// Die Frist ist um ([`STREAM_WARTE_MAX_MS`]): Das Material kommt nicht. Das
    /// Deck hält an — `laeuft` wird falsch, der Kopf bleibt stehen —, der
    /// Abbruch wird gezählt, und eine neue Play- oder Sprung-Absicht beginnt
    /// ein neues Warten.
    #[cold]
    fn warte_aufgeben(&mut self) {
        self.warte_beenden();
        self.laeuft = false;
        self.huelle.setze_ziel(0.0);
        if let Some(z) = self.zaehler() {
            // `Release`: Wer die neue Zahl sieht (der Statusbericht liest sie mit `Acquire`, vor
            // `wartet`), sieht auch das `wartet = false` von `warte_beenden` darüber.
            z.abbrueche.fetch_add(1, Ordering::Release);
        }
    }

    /// Der Samplepfad zählt nur lokal ([`Deck::stream_unterlaeufe`]); hier, am Blockende, steht der
    /// einzige `fetch_add`. Die Summe bleibt dieselbe, sie kommt höchstens einen Block später an. Der
    /// Mixer ruft es am Ende jedes Blocks; `lade_quelle` und `entlade` melden vor dem Quellenwechsel,
    /// damit das Delta nicht an einer fremden Quelle hängt.
    #[inline]
    pub fn zaehler_veroeffentlichen(&mut self) {
        if self.fehl_neu == 0 {
            return;
        }
        let neu = std::mem::take(&mut self.fehl_neu);
        if let Some(z) = self.zaehler() {
            z.fehlframes.fetch_add(neu, Ordering::Relaxed);
        }
    }

    /// Bewegt den Lesezeiger um einen Ausgabe-Frame weiter. Gibt `true` zurück, wenn dabei eine Schleife gewickelt
    /// hat: Nur dann springt der Zeiger rückwärts.
    #[inline]
    fn weiter(&mut self, frames: u64) -> bool {
        // `frames as i64` würde bei sehr grossen Werten ins Negative kippen und
        // die Wiedergabe stillschweigend sofort beenden. Bei echten Tracks kann
        // das nicht vorkommen, aber ein sättigender Cast kostet nichts.
        let ende = i64::try_from(frames).unwrap_or(i64::MAX);

        self.frac += self.step;
        let ganze = boden(self.frac);
        self.pos += ganze as i64;
        self.frac -= ganze;

        // Die Schleife hat Vorrang vor dem Track-Ende: Wer einen Loop über die
        // letzten Takte legt, will ihn hören und nicht ins Ende laufen.
        if self.loop_an && self.pos >= self.loop_out {
            // Der Überhang bleibt erhalten — sonst driftete die Schleife bei
            // jedem Durchlauf um Bruchteile eines Frames und liefe nach vielen
            // Runden hörbar aus dem Takt.
            let ueberhang = self.pos - self.loop_out;
            let laenge = (self.loop_out - self.loop_in).max(1);
            let ziel = self.loop_in + ueberhang.rem_euclid(laenge);
            let frac = self.frac;
            // Mit der Blende des Wraps: Der alte Zeiger steht auf `loop_out`, hinter der Schleife —
            // er wird nicht gelesen, der letzte Ausgabewert wird gehalten.
            self.springe_mit(ziel.max(0), true);
            self.frac = frac;
            return true;
        }

        if self.pos >= ende {
            #[cfg(test)]
            let alter_endpfad = self.keylock_ende_wie_vorher;
            #[cfg(not(test))]
            let alter_endpfad = false;
            if self.dehner_aktiv() && !alter_endpfad {
                if self.keylock_quellende.is_none() {
                    // weiter() steht unmittelbar vor schiebe() des gerade gelesenen
                    // Frames. Der fractional Ueberhang bleibt in derselben Zeitbasis.
                    let ueberhang = (self.pos - ende) as f64 + self.frac;
                    self.keylock_quellende =
                        Some(self.wsola.eingangsframes() as f64 + 1.0 - ueberhang / self.step);
                }
                // Die Quelle liefert hinter EOF echte Randstille, keinen Unterlauf.
                // WSOLA braucht sie fuer die noch nicht ausgegebenen Fenster.
                return false;
            }
            self.quellende_beenden(ende);
        }
        false
    }

    /// Endpfad: letzter Quellframe, Halteblende und Huelle. Unter Keylock erst nach
    /// tatsaechlicher Ausgabe des nominalen Quellendes.
    #[inline]
    fn quellende_beenden(&mut self, ende: i64) {
        // Auf den letzten gültigen Frame stellen, nicht auf `ende`. Hinter dem Track
        // liefert die Interpolation Stille — die Hülle würde dann eine Stille ausblenden,
        // während das Signal schon hart abgerissen ist.
        self.pos = (ende - 1).max(0);
        self.frac = 0.0;
        // Die Halte-Blende geht vom letzten Ausgabewert ohne Kante in die Rohlesung.
        if self.dehner_aktiv() && self.huelle.wert() > 0.0 && self.pfad_haelt() {
            self.halte_blende_scharf();
        }
        self.laeuft = false;
        self.am_ende = true;
        // Ausblenden statt hart abschneiden.
        self.huelle.setze_ziel(0.0);
        // Ein Deck, das am Ende steht, wartet auf nichts — wie bei `pause`.
        self.warte_beenden();
    }
}

/// `floor` ohne Bibliotheksruf: Gebaut wird für die x86_64-Basis ohne SSE4.1, und dort ist `f64::floor` ein
/// Aufruf in die C-Laufzeit — in [`Deck::weiter`] je Deck und Ausgabeframe einer. Für `0 < x < 2^52` ist das
/// Abschneiden genau der Boden, und die ganze Zahl ist als `f64` exakt. Bit für Bit dasselbe Ergebnis für
/// jedes `x` (Test `boden_ist_bitgleich_floor`).
#[inline(always)]
fn boden(x: f64) -> f64 {
    if x > 0.0 && x < 4_503_599_627_370_496.0 {
        (x as i64) as f64
    } else {
        x.floor()
    }
}

/// Konvexe S-Kurve: keine zusätzliche Verstärkung und gleiche Gewichte für L/R.
/// Ausgeschaltet gilt der lineare Anteil.
#[inline]
fn naht_anteil(rest: u32, laenge: u32, sanft: bool) -> f32 {
    let anteil = f32::from(u16::try_from(rest).unwrap_or(u16::MAX)) / laenge.max(1) as f32;
    if sanft {
        anteil * anteil * (3.0 - 2.0 * anteil)
    } else {
        anteil
    }
}

/// Schrittweite aus Datei- und Geräte-Abtastrate.
///
/// Eine 44,1-kHz-Datei braucht auf einem 48-kHz-Gerät 0,91875 Datei-Frames je
/// Ausgabe-Frame. Ohne diese Umrechnung liefe sie um 8,8 % zu schnell — fast einen
/// Halbton zu hoch.
#[cfg_attr(not(test), expect(dead_code, reason = "nur in den Tests benutzt"))]
fn schritt(datei_rate: u32, geraete_rate: f32) -> f64 {
    if datei_rate == 0 || geraete_rate <= 0.0 {
        return 1.0;
    }
    f64::from(datei_rate) / f64::from(geraete_rate)
}

/// Bildet einen Frameindex der Quelle auf die Schleife ab, in der die Stelle liegt: ein Index vor `von` kommt vom
/// Ende der Schleife — die periodische Fortsetzung.
///
/// Der Rand rechnet ohne Division. Was eine Länge nicht ins Innere bringt (eine kürzere Schleife, ein weit entfernter
/// Index), fällt auf `rem_euclid` zurück ([`schleifenindex_rest`], kalt).
#[inline(always)]
fn schleifenindex(i: i64, schleife: Option<(i64, i64)>) -> i64 {
    #[cfg(test)]
    INDEX_RUFE.with(|c| c.set(c.get() + 1));
    #[cfg(test)]
    if NAHT_RECHTS.with(std::cell::Cell::get) == NahtRechts::Periodisch {
        return schleifenindex_periodisch(i, schleife);
    }
    match schleife {
        // Hinter dem Ende hält das letzte Frame der Schleife. Ist die Länge kein Vielfaches der Periode, ist sie eine
        // Kante im Material — und der Wandlerkern liest sie schon vor dem Wrap und gibt sie bandbegrenzt aus (Ringen
        // ab 14 Frames davor), wo keine Blende sie trifft: Die Halte-Blende beginnt erst am Wrap.
        Some((von, bis)) if i >= bis => bis.saturating_sub(1).max(von),
        // Vor dem Anfang bleibt die periodische Fortsetzung (das Schleifenende): Dort liegt die Kante hinter dem Wrap,
        // unter dem vollen Gewicht der Blende, und die Absicherungen hängen daran.
        Some((von, bis)) if i < von => {
            let laenge = bis.saturating_sub(von).max(1);
            let eine = i.saturating_add(laenge);
            if (von..bis).contains(&eine) {
                eine
            } else {
                schleifenindex_rest(i, von, laenge)
            }
        }
        _ => i,
    }
}

/// Nur im Test: wie [`schleifenindex`] hinter dem Ende der Schleife liest.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NahtRechts {
    /// Wie im Betrieb: das letzte Frame der Schleife hält.
    Haelt,
    Periodisch,
}

#[cfg(test)]
thread_local! {
    /// Der Zustand der Weiche, je Thread (jeder Test läuft in einem eigenen). Vorgabe: wie im
    /// Betrieb.
    static NAHT_RECHTS: std::cell::Cell<NahtRechts> = const { std::cell::Cell::new(NahtRechts::Haelt) };
}

#[cfg(test)]
pub(crate) fn naht_ohne_reparatur(periodisch: bool) {
    NAHT_RECHTS.with(|c| {
        c.set(if periodisch {
            NahtRechts::Periodisch
        } else {
            NahtRechts::Haelt
        });
    });
}

#[cfg(test)]
thread_local! {
    static ANLAUF_ALTER_STAND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Nur im Test: gibt den gehaltenen Wert von vor der Pause aus.
#[cfg(test)]
pub(crate) fn anlauf_aus_der_ruhe_wie_vorher(an: bool) {
    ANLAUF_ALTER_STAND.with(|c| c.set(an));
}

/// Der Gegenentwurf: die periodische Fortsetzung auf beiden Seiten.
#[cfg(test)]
fn schleifenindex_periodisch(i: i64, schleife: Option<(i64, i64)>) -> i64 {
    match schleife {
        Some((von, bis)) if i < von || i >= bis => {
            let laenge = bis.saturating_sub(von).max(1);
            von.saturating_add(i.saturating_sub(von).rem_euclid(laenge))
        }
        _ => i,
    }
}

/// Der Rückfall von [`schleifenindex`] für einen Index, den eine Schleifenlänge nicht ins Innere bringt. Kalt und
/// nie eingebettet — die heiße Schleife behält ihre Codelage.
///
/// Die Länge wird hier selbst auf mindestens 1 gebracht.
#[cold]
#[inline(never)]
fn schleifenindex_rest(i: i64, von: i64, laenge: i64) -> i64 {
    let laenge = laenge.max(1);
    #[cfg(test)]
    REM_RUFE.with(|c| c.set(c.get() + 1));
    von.saturating_add(i.saturating_sub(von).rem_euclid(laenge))
}

#[cfg(test)]
thread_local! {
    static INDEX_RUFE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// Wie oft [`schleifenindex`] die Division (`rem_euclid`) gerufen hat — nur im Test-Build, je Thread: der Beleg
    /// dafür, dass der Rand der Schleife ohne sie auskommt.
    static REM_RUFE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Der höchste Tempofaktor, den ein Deck ohne Key-Lock für diese Quelle spielt — `None`, wenn es keine
/// Grenze gibt.
///
/// Ohne Key-Lock steckt das Tempo im Leseschritt (`step = Quellrate / Geräterate · Pitch`), und die 20-kHz-Regel
/// ([`Deck::berechne_skala`]) verlangt für `step > schwelle` die Skala `schwelle / step`. Der Lesekopf kann
/// höchstens bis [`DECK_SKALA_MIN`] dehnen: Für `step > schwelle / DECK_SKALA_MIN` (bei 48 kHz im Gerät 4,667)
/// ist der Filter breiter als verlangt, und Töne der Quelle über der Skala 0,25 falten hörbar zurück.
pub fn pitch_grenze(quell_rate: u32, geraete_rate: f32, keylock: bool) -> Option<f64> {
    if keylock || quell_rate == 0 || geraete_rate.is_nan() || geraete_rate < 1.0 {
        return None;
    }
    let basis = f64::from(quell_rate) / f64::from(geraete_rate);
    let schritt_max = schwelle(geraete_rate as u32, HOERBAND_HZ) / DECK_SKALA_MIN;
    let grenze = (schritt_max / basis).max(1.0);
    (grenze < MAX_PITCH).then_some(grenze)
}

// Wie oft der Kern gerechnet hat, zählt `audio::dsp::kern_rufe` — nur im Test-Build, je Thread.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::TrackPuffer;
    use crate::ressourcen::broker::Laufzeitbroker;
    use crate::ressourcen::pcm_stream::{
        PCM_BLOCK_FRAMES, PcmQuelle, Quelleninfo, StreamVorhalt, block_anfordern,
        block_anfordern_mit,
    };
    use std::fs::File;
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    const GERAET: f32 = 48_000.0;
    static DATEI: AtomicU64 = AtomicU64::new(1);

    struct Testdatei(PathBuf);

    impl Drop for Testdatei {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn stream_wav(frames: u32) -> Testdatei {
        let nummer = DATEI.fetch_add(1, Ordering::Relaxed);
        let pfad = std::env::temp_dir().join(format!(
            "hades-deck-stream-{}-{nummer}.wav",
            std::process::id()
        ));
        let rate = 48_000u32;
        let daten_bytes = frames * 2;
        let mut datei = File::create(&pfad).expect("Test-WAV anlegen");
        datei.write_all(b"RIFF").unwrap();
        datei.write_all(&(36 + daten_bytes).to_le_bytes()).unwrap();
        datei.write_all(b"WAVEfmt ").unwrap();
        datei.write_all(&16u32.to_le_bytes()).unwrap();
        datei.write_all(&1u16.to_le_bytes()).unwrap();
        datei.write_all(&1u16.to_le_bytes()).unwrap();
        datei.write_all(&rate.to_le_bytes()).unwrap();
        datei.write_all(&(rate * 2).to_le_bytes()).unwrap();
        datei.write_all(&2u16.to_le_bytes()).unwrap();
        datei.write_all(&16u16.to_le_bytes()).unwrap();
        datei.write_all(b"data").unwrap();
        datei.write_all(&daten_bytes.to_le_bytes()).unwrap();
        for frame in 0..frames {
            let sample = ((frame % 2_000) as i16 - 1_000) * 16;
            datei.write_all(&sample.to_le_bytes()).unwrap();
        }
        datei.sync_all().unwrap();
        Testdatei(pfad)
    }

    fn leeres_stream(generation: u64, epoche: u64, frames: u64) -> Box<DeckStreamQuelle> {
        let info = Quelleninfo {
            abtastrate: 48_000,
            kanaele: 2,
            frames: Some(frames),
        };
        let mut vorhalt = StreamVorhalt::neu(0, info).expect("gueltiger Streamvorhalt");
        while vorhalt.steuerung_mut().epoche() < epoche {
            let plan = vorhalt.steuerung_mut().springen(0);
            vorhalt.plan_uebernehmen(&plan);
        }
        Box::new(DeckStreamQuelle::neu(
            generation,
            info.abtastrate,
            frames,
            vorhalt.momentaufnahme(),
        ))
    }

    /// Baut einen Track aus Stereo-Frames.
    fn track(frames: &[(f32, f32)], rate: u32) -> GeteilterTrack {
        let mut pcm = Vec::with_capacity(frames.len() * 2);
        for (l, r) in frames {
            pcm.push(*l);
            pcm.push(*r);
        }
        Arc::new(TrackPuffer::fuer_test(
            pcm.into_boxed_slice(),
            2,
            rate,
            frames.len(),
        ))
    }

    /// Ein Track mit konstantem Gleichwert — jeder Sprung darin ist ein Fehler.
    fn gleichwert_track(frames: usize, pegel: f32, rate: u32) -> GeteilterTrack {
        Arc::new(TrackPuffer::fuer_test(
            vec![pegel; frames * 2].into_boxed_slice(),
            2,
            rate,
            frames,
        ))
    }

    fn sinus_track(frames: usize, hz: f32, rate: u32) -> GeteilterTrack {
        let daten: Vec<(f32, f32)> = (0..frames)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let s = (std::f32::consts::TAU * hz * t).sin();
                (s, s)
            })
            .collect();
        track(&daten, rate)
    }

    fn deck_mit(t: GeteilterTrack) -> Deck {
        let mut d = Deck::neu(GERAET);
        let alt = d.lade(t);
        assert!(alt.is_none(), "erstes Laden darf nichts zurückgeben");
        d
    }

    /// Der Zug je Teilblock ist Frame für Frame `naechster_frame`: zwei Decks mit derselben Quelle, eines Frame für
    /// Frame, eines im Zug ([`Deck::frames_durchreichen`], sonst [`Deck::frames_lesen`], den Rest Frame für Frame) —
    /// Quellen mit 48, 44,1 und 96 kHz, Tempo 1,0 und daneben, mit und ohne Schleife, Teilblöcke zu 1, 7, 128 und 129
    /// Frames, dazu im Lauf ein Sprung, eine Pause und wieder Play. Gleich sind jeder Ausgabewert Bit für Bit und danach
    /// Stelle, Bruchteil, letzter Frame, Glätter und Ring des Kopfes. Kontrolle: Beide Züge haben gerechnet (der
    /// Vergleich prüfte nicht nur `naechster_frame` gegen sich selbst).
    #[test]
    fn frames_im_zug_sind_bitgleich_zu_naechster_frame() {
        let stand = |d: &Deck| {
            format!(
                "{} {} {:?} {:?} {:?} {:?} {} {} {}",
                d.pos,
                d.frac.to_bits(),
                d.letzter_stream_frame,
                d.huelle,
                d.stream_huelle,
                d.kopf,
                d.blende_rest,
                d.laeuft,
                d.am_ende
            )
        };
        let (mut durchgereicht, mut gelesen) = (0usize, 0usize);
        for (rate, pitch, schleife) in [
            (48_000u32, 1.0f64, false),
            (48_000, 1.0, true),
            (44_100, 1.0, false),
            (96_000, 1.0, true),
            (48_000, 1.06, true),
            (44_100, 0.94, false),
        ] {
            for teil in [1usize, 7, 128, 129] {
                let quelle = sinus_track(40_000, 330.0, rate);
                let mut einzeln = deck_mit(Arc::clone(&quelle));
                let mut zug = deck_mit(quelle);
                for d in [&mut einzeln, &mut zug] {
                    d.setze_pitch(pitch);
                    if schleife {
                        d.setze_loop(5_000, 9_000);
                    }
                    d.play();
                }
                let (mut aus_e, mut aus_z) = (Vec::new(), Vec::new());
                let (mut l, mut r) = (vec![0.0f32; teil], vec![0.0f32; teil]);
                for block in 0..30_000 / teil {
                    let aktion = |d: &mut Deck| match block * teil {
                        x if x == (3_000 / teil) * teil => d.suche(20_000),
                        x if x == (12_000 / teil) * teil => d.pause(),
                        x if x == (15_000 / teil) * teil => d.play(),
                        _ => {}
                    };
                    aktion(&mut einzeln);
                    aktion(&mut zug);
                    for _ in 0..teil {
                        let (a, b) = einzeln.naechster_frame();
                        aus_e.extend([a.to_bits(), b.to_bits()]);
                    }
                    let fertig = if zug.frames_durchreichen(&mut l, &mut r) {
                        durchgereicht += teil;
                        teil
                    } else {
                        let k = zug.frames_lesen(&mut l, &mut r);
                        gelesen += k;
                        k
                    };
                    for j in fertig..teil {
                        (l[j], r[j]) = zug.naechster_frame();
                    }
                    for j in 0..teil {
                        aus_z.extend([l[j].to_bits(), r[j].to_bits()]);
                    }
                }
                let erster = aus_e.iter().zip(&aus_z).position(|(a, b)| a != b);
                assert_eq!(
                    erster, None,
                    "{rate} Hz, Tempo {pitch}, Schleife {schleife}, Teil {teil}: erster abweichender Wert"
                );
                assert_eq!(
                    stand(&einzeln),
                    stand(&zug),
                    "{rate} Hz, Tempo {pitch}, Schleife {schleife}, Teil {teil}: Zustand"
                );
            }
        }
        assert!(
            durchgereicht > 100_000 && gelesen > 100_000,
            "beide Züge müssen rechnen: durchgereicht {durchgereicht}, gelesen {gelesen}"
        );
    }

    #[test]
    fn boden_ist_bitgleich_floor() {
        let mut werte = vec![
            0.0,
            -0.0,
            f64::MIN_POSITIVE,
            -f64::MIN_POSITIVE,
            f64::from_bits(1),
            -f64::from_bits(1),
            0.5,
            f64::from_bits(1.0f64.to_bits() - 1),
            1.0,
            1.0 - f64::EPSILON,
            1.0 + f64::EPSILON,
            2.5,
            -0.5,
            -1.0,
            -1.5,
            4_503_599_627_370_495.5,
            4_503_599_627_370_496.0,
            4_503_599_627_370_497.0,
            9.3e18,
            -9.3e18,
            f64::MAX,
            f64::MIN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ];
        // Die Werte, die `weiter` wirklich sieht: Bruchteil plus Schritt, ueber viele Schritte.
        let mut frac = 0.0f64;
        for k in 0..20_000u32 {
            let schritt = [0.918_75, 48_000.0 / 44_100.0, 2.0, 1.25, 0.25][k as usize % 5];
            frac += schritt;
            werte.push(frac);
            frac -= frac.floor();
        }
        let mut z = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..20_000 {
            z ^= z << 13;
            z ^= z >> 7;
            z ^= z << 17;
            werte.push(f64::from_bits(z));
        }
        for x in werte {
            let (a, b) = (boden(x), x.floor());
            assert!(
                (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits(),
                "boden({x:e}) = {a:e}, floor = {b:e}"
            );
        }
        // Kontrolle: Das blosse Abschneiden ohne Weiche faellt bei negativen Werten und bei -0 auf.
        let abschneiden = |x: f64| (x as i64) as f64;
        assert_ne!(abschneiden(-0.5).to_bits(), (-0.5f64).floor().to_bits());
        assert_ne!(abschneiden(-0.0).to_bits(), (-0.0f64).floor().to_bits());
    }

    #[test]
    fn leeres_deck_ist_still() {
        let mut d = Deck::neu(GERAET);
        for _ in 0..1000 {
            assert_eq!(d.naechster_frame(), (0.0, 0.0));
        }
        assert!(!d.hat_track());
        assert_eq!(d.position(), 0);
    }

    #[test]
    fn slip_loop_kehre_zur_ununterbrochenen_dateiuhr_und_pcm_phase_zurueck() {
        let t = sinus_track(48_000, 523.0, 48_000);
        let mut slip = deck_mit(Arc::clone(&t));
        let mut referenz = deck_mit(t);
        slip.play();
        referenz.play();
        for _ in 0..4_000 {
            slip.naechster_frame();
            referenz.naechster_frame();
        }
        slip.setze_slip(true);
        slip.setze_loop(4_000, 5_024);
        for _ in 0..5_000 {
            slip.naechster_frame();
            referenz.naechster_frame();
        }
        assert!(slip.position() < 5_024);
        assert_eq!(slip.slip_position(), Some(9_000.0));
        slip.loop_aus();
        assert_eq!(slip.position(), 9_000);
        for i in 0..1_024 {
            let a = slip.naechster_frame();
            let b = referenz.naechster_frame();
            if i >= BLENDE_FRAMES {
                assert!((a.0 - b.0).abs() < 1e-5, "PCM-Phase nach Rueckkehr: {i}");
            }
        }
        assert!(
            slip.slip_position().is_some(),
            "Loop-Aus beendet den Modus nicht"
        );
    }

    #[test]
    fn slip_zaehlt_ausgabeframes_mit_wirksamem_pitch_auch_unter_keylock() {
        for keylock in [false, true] {
            let mut d = deck_mit(sinus_track(44_100, 523.0, 44_100));
            d.setze_keylock(keylock);
            d.setze_pitch(1.125);
            d.play();
            d.setze_slip(true);
            d.setze_loop(0, 2_048);
            for _ in 0..4_800 {
                d.naechster_frame();
            }
            let soll = 4_800.0 * 44_100.0 / 48_000.0 * 1.125;
            assert!(
                (d.slip_position().unwrap() - soll).abs() < 1e-6,
                "keylock={keylock}"
            );
            d.pause();
            let stand = d.slip_position();
            for _ in 0..4_800 {
                d.naechster_frame();
            }
            assert_eq!(d.slip_position(), stand, "Pause friert beide Uhren");
            d.setze_slip(false);
            assert!(!d.laeuft(), "Slip-Aus darf die Pause nicht aufheben");
            assert!(!d.loop_laeuft());
            assert!((d.position() as f64 - soll).abs() < 1.0);
        }
    }

    #[test]
    fn slip_endet_begrenzt_am_quellende_und_stop_verwirft_die_uhr() {
        let mut d = deck_mit(gleichwert_track(2_048, 0.25, 48_000));
        d.play();
        d.setze_slip(true);
        d.setze_loop(0, 512);
        for _ in 0..4_096 {
            d.naechster_frame();
        }
        assert_eq!(d.slip_position(), Some(2_048.0));
        d.setze_slip(false);
        assert!(d.am_ende());
        assert!(!d.laeuft());
        assert_eq!(d.position(), 2_048);
        d.play();
        d.setze_slip(true);
        d.stop();
        assert!(d.slip_position().is_none());
        assert_eq!(d.position(), 0);
        d.setze_slip(true);
        let _alt = d.lade(gleichwert_track(2_048, 0.1, 48_000));
        assert!(d.slip_position().is_none(), "Laden verwirft die alte Uhr");
        d.setze_slip(true);
        let _alt = d.entlade();
        assert!(d.slip_position().is_none());
    }

    #[test]
    fn slip_stream_luecke_erfindet_keine_pcm_frames_und_rueckkehr_benutzt_seek() {
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(leeres_stream(1, 0, 96_000)).is_none());
        d.play();
        d.setze_slip(true);
        for _ in 0..100 {
            assert_eq!(d.naechster_frame(), (0.0, 0.0));
        }
        assert_eq!(d.position(), 0);
        assert_eq!(d.slip_position(), Some(100.0));
        d.setze_slip(false);
        assert_eq!(
            d.position(),
            100,
            "bestehender Seek fordert diese Quelle an"
        );
        assert!(d.slip_position().is_none());
    }

    #[test]
    fn nach_dem_bau_haben_beide_lesekoepfe_einen_kern_und_behalten_ihn() {
        let mut d = Deck::neu(GERAET);
        assert!(
            d.kopf.hat_kern() && d.kopf_alt.hat_kern(),
            "der Bau des Decks muss beide Leseköpfe mit dem Kern versehen"
        );
        // Kontrolle: ohne Kern liest der Lesekopf nichts, und das Deck hört es als Lücke.
        let mut leer = Lesekopf::neu(Stufe::Echtzeit, DECK_SKALA_MIN);
        assert!(!leer.hat_kern());
        assert!(leer.lies(100, 0.5, 1.0, |_| Some((0.0, 0.0))).is_none());

        let alt = d.lade(sinus_track(200_000, 440.0, 44_100));
        assert!(alt.is_none());
        d.play();
        let _ = rendere_deck(&mut d, 3_000);
        d.suche(100_000); // mit Blende: die beiden Köpfe tauschen
        let _ = rendere_deck(&mut d, 3_000);
        assert!(d.kopf.hat_kern() && d.kopf_alt.hat_kern());
        let entladen = d.entlade();
        assert!(entladen.is_some());
        assert!(d.kopf.hat_kern() && d.kopf_alt.hat_kern());
        let alt = d.lade(sinus_track(10_000, 220.0, 48_000));
        assert!(alt.is_none());
        assert!(d.kopf.hat_kern() && d.kopf_alt.hat_kern());
    }

    #[tokio::test]
    async fn resident_und_stream_sind_ueber_die_blockgrenze_gleich() {
        let frames = PCM_BLOCK_FRAMES * 2;
        let datei = stream_wav(frames);
        let resident: GeteilterTrack =
            Arc::new(crate::decode::lade(&datei.0).expect("resident dekodieren"));

        let quelle = PcmQuelle::dateifassung(datei.0.clone())
            .await
            .expect("Streamquelle oeffnen");
        let info = quelle.info();
        let mut vorhalt = StreamVorhalt::neu(0, info).expect("Streamvorhalt");
        let start = u64::from(PCM_BLOCK_FRAMES) - 8;
        let plan = vorhalt.steuerung_mut().cursor_fortschreiben(start);
        vorhalt.plan_uebernehmen(&plan);
        let broker = Laufzeitbroker::speicherschonend();
        for wunsch in plan.wuensche.iter().copied() {
            if wunsch.von_frame >= u64::from(frames) {
                continue;
            }
            let block = block_anfordern(&broker, quelle.clone(), wunsch)
                .await
                .expect("PCM-Block dekodieren");
            assert!(vorhalt.block_uebernehmen(wunsch, block));
        }

        let mut voll = Deck::neu(GERAET);
        assert!(voll.lade(resident).is_none());
        voll.suche(start);
        voll.play();

        let mut strom = Deck::neu(GERAET);
        assert!(
            strom
                .lade_stream(Box::new(DeckStreamQuelle::neu(
                    1,
                    info.abtastrate,
                    u64::from(frames),
                    vorhalt.momentaufnahme(),
                )))
                .is_none()
        );
        strom.suche(start);
        strom.play();

        let mut letzter_stream = (0.0, 0.0);
        for index in 0..32 {
            let erwartet = voll.naechster_frame();
            let ist = strom.naechster_frame();
            letzter_stream = ist;
            assert!(
                (erwartet.0 - ist.0).abs() < 1e-6 && (erwartet.1 - ist.1).abs() < 1e-6,
                "Frame {index}: resident {erwartet:?}, Stream {ist:?}"
            );
        }
        assert_eq!(strom.position(), voll.position());
        assert!(strom.position() > u64::from(PCM_BLOCK_FRAMES));
        assert_eq!(strom.stream_unterlaeufe(), 0);

        // Ein spaeteres leeres Fenster simuliert, dass der Worker nicht
        // rechtzeitig nachgeliefert hat. Der erste Lochframe haelt den letzten
        // Wert und blendet ihn aus, statt hart auf null zu springen.
        let _alt = strom.aktualisiere_stream(leeres_stream(1, 2, u64::from(frames)));
        let stand = strom.position();
        let luecke = strom.naechster_frame();
        assert_eq!(strom.position(), stand);
        assert_eq!(strom.stream_unterlaeufe(), 1);
        assert!(
            (luecke.0 - letzter_stream.0).abs() < 0.02,
            "Streamluecke sprang von {} auf {}",
            letzter_stream.0,
            luecke.0
        );
    }

    #[test]
    fn fehlender_streamblock_haelt_position_und_zaehlt() {
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(leeres_stream(1, 1, 96_000)).is_none());
        d.play();
        let stand = d.position();
        for _ in 0..256 {
            let frame = d.naechster_frame();
            assert!(frame.0.is_finite() && frame.1.is_finite());
        }
        assert_eq!(
            d.position(),
            stand,
            "ein PCM-Loch darf den Kopf nicht bewegen"
        );
        assert_eq!(d.stream_unterlaeufe(), 256);
    }

    /// Ein fertig dekodiertes Vorhaltefenster um einen Cursor — das, was die
    /// Pumpe im Betrieb liefert (`server/deck_stream.rs`).
    async fn fenster(
        datei: &std::path::Path,
        broker: &Laufzeitbroker,
        cursor: u64,
    ) -> (Box<DeckStreamQuelle>, u64) {
        let quelle = PcmQuelle::dateifassung(datei.to_path_buf())
            .await
            .expect("Streamquelle oeffnen");
        let info = quelle.info();
        let frames = info.frames.expect("die Probe-WAV nennt ihre Laenge");
        let mut vorhalt = StreamVorhalt::neu(0, info).expect("Streamvorhalt");
        let plan = vorhalt.steuerung_mut().cursor_fortschreiben(cursor);
        vorhalt.plan_uebernehmen(&plan);
        for wunsch in plan.wuensche.iter().copied() {
            if wunsch.von_frame >= frames {
                continue;
            }
            // Ohne Deckslot-Absicht (wie `analyse_block_teilt_cache_ohne_
            // deckslot_absicht`): Die Probe baut mehrere Fenster desselben
            // Decks nacheinander am selben Broker, und zwei Bloecke in
            // demselben Ringslot waeren fuer ihn zwei Absichten mit derselben
            // Adresse. Gemessen wird hier das Deck, nicht die Absichtsfolge.
            let block = block_anfordern_mit(
                broker,
                quelle.clone(),
                wunsch.von_frame,
                crate::ressourcen::Jobklasse::Analyse,
                None,
            )
            .await
            .expect("PCM-Block dekodieren");
            assert!(vorhalt.block_uebernehmen(wunsch, block));
        }
        (
            Box::new(DeckStreamQuelle::neu(
                1,
                info.abtastrate,
                frames,
                vorhalt.momentaufnahme(),
            )),
            frames,
        )
    }

    /// Der Sprung-Vorhalt: die gemessene Stille je Sprung.
    ///
    /// Gemessen wird der Unterlaufzähler des Decks — er zählt genau die Frames, für die
    /// keine Quelle dastand. Ohne diese Kontrolle wüsste niemand, ob die Null unten
    /// vom Vorhalt kommt oder daher, dass der Sprung gar nicht stattfand.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_sprung_wartet_auf_seinen_block_statt_still_zu_werden() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let datei = stream_wav(PCM_BLOCK_FRAMES * 20);
        let broker = Laufzeitbroker::speicherschonend();
        let lieferzeit = 4_560usize;
        let ziel = 15 * block;

        let (f_alt, _) = fenster(&datei.0, &broker, 0).await;
        let mut vorher = Deck::neu(GERAET);
        assert!(vorher.lade_stream(f_alt).is_none());
        vorher.play();
        for _ in 0..600 {
            vorher.naechster_frame();
        }
        assert_eq!(
            vorher.stream_unterlaeufe(),
            0,
            "vor dem Sprung ist alles da"
        );
        vorher.springe_sofort(i64::try_from(ziel).unwrap());
        for _ in 0..lieferzeit {
            vorher.naechster_frame();
        }
        let stille_vorher = vorher.stream_unterlaeufe();
        assert_eq!(
            stille_vorher, lieferzeit as u64,
            "der Gegenentwurf ist jeden Frame der Lieferzeit still"
        );

        // ── Mit dem Vorhalt ────────────────────────────────────────
        let (f0, frames) = fenster(&datei.0, &broker, 0).await;
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(f0).is_none());
        d.play();
        for _ in 0..600 {
            d.naechster_frame();
        }
        let stand = d.position();
        d.suche(ziel);
        assert_eq!(
            d.position(),
            ziel,
            "der Steuerpfad muss das Ziel sehen, sonst holt niemand den Block"
        );
        assert!(stand < ziel);

        let mut laut = 0.0f32;
        for _ in 0..lieferzeit {
            let (l, _) = d.naechster_frame();
            laut = laut.max(l.abs());
        }
        assert_eq!(
            d.stream_unterlaeufe(),
            0,
            "waehrend der Wartezeit spielt die alte Stelle weiter"
        );
        // Die Sägezahn-WAV der Probe geht bis 15.984/32.768 = 0,4878.
        assert!(laut > 0.4, "und sie ist hoerbar: Spitze {laut}");
        assert_eq!(d.sprung_wartet(), lieferzeit as u32, "der Sprung steht an");
        assert_eq!(d.position(), ziel, "gemeldet wird weiterhin das Ziel");

        // Die Pumpe liefert das Fenster um das Ziel.
        let (f1, _) = fenster(&datei.0, &broker, ziel).await;
        let _alt = d.aktualisiere_stream(f1);
        let vorher_unterlauf = d.stream_unterlaeufe();
        for _ in 0..1_000 {
            d.naechster_frame();
        }
        let stille_nachher = d.stream_unterlaeufe() - vorher_unterlauf;
        assert_eq!(d.sprung_wartet(), 0, "der Sprung ist gefahren");
        assert!(
            d.position() >= ziel && d.position() < ziel + 1_100,
            "und zwar genau ans Ziel: {} statt {ziel}",
            d.position()
        );
        assert!(
            stille_nachher < u64::from(PCM_BLOCK_FRAMES),
            "nach dem Sprung weniger als ein Block Stille: {stille_nachher}"
        );
        assert_eq!(stille_nachher, 0, "es sind null Frames");
        assert!(frames > ziel);
    }

    /// Der Gurt. Kommt der Block gar nicht, springt das Deck trotzdem —
    /// nach [`SPRUNG_WARTE_MS`]. Ein Sprung, der nie ankommt, wäre schlimmer
    /// als ein Loch.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_sprung_ohne_block_faellt_nach_der_geduld_in_die_luecke() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let datei = stream_wav(PCM_BLOCK_FRAMES * 20);
        let broker = Laufzeitbroker::speicherschonend();
        let (f0, _) = fenster(&datei.0, &broker, 0).await;
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(f0).is_none());
        d.play();
        for _ in 0..600 {
            d.naechster_frame();
        }
        d.suche(15 * block);
        let geduld = (GERAET * SPRUNG_WARTE_MS / 1000.0) as u32;
        for _ in 0..geduld - 1 {
            d.naechster_frame();
        }
        assert_eq!(
            d.stream_unterlaeufe(),
            0,
            "bis dahin spielt die alte Stelle"
        );
        for _ in 0..200 {
            d.naechster_frame();
        }
        assert_eq!(d.sprung_wartet(), 0, "die Geduld ist aufgebraucht");
        assert_eq!(d.position(), 15 * block, "gesprungen wird trotzdem");
        assert!(
            d.stream_unterlaeufe() >= 200,
            "und danach zaehlt die Luecke wie sonst: {}",
            d.stream_unterlaeufe()
        );
    }

    /// Ein residentes Deck wartet nie: Es hat jeden Frame schon im Speicher.
    /// Ohne diese Kontrolle könnte der Vorhalt jeden Sprung verzögern, ohne
    /// dass ein Test es merkte.
    #[test]
    fn ein_residentes_deck_springt_sofort() {
        let mut d = deck_mit(sinus_track(200_000, 440.0, 48_000));
        d.play();
        for _ in 0..600 {
            d.naechster_frame();
        }
        d.suche(150_000);
        assert_eq!(d.sprung_wartet(), 0);
        assert_eq!(d.position(), 150_000);
    }

    /// Und ein ruhendes Deck ebenso — bei stummer Hülle gibt es nichts zu
    /// überbrücken.
    #[test]
    fn ein_stilles_deck_springt_sofort() {
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(leeres_stream(1, 1, 960_000)).is_none());
        d.suche(500_000);
        assert_eq!(d.sprung_wartet(), 0);
        assert_eq!(d.position(), 500_000);
    }

    /// Ein Fenster mit den ersten `anzahl` Blöcken eines Plans um `cursor` —
    /// in der Reihenfolge, in der die Pumpe sie holt (der Block am Kopf, dann
    /// sein Nachbar, wenn der Vorlauf in ihn hineinreicht).
    async fn teilfenster(
        datei: &std::path::Path,
        broker: &Laufzeitbroker,
        cursor: u64,
        anzahl: usize,
    ) -> Box<DeckStreamQuelle> {
        let quelle = PcmQuelle::dateifassung(datei.to_path_buf())
            .await
            .expect("Streamquelle oeffnen");
        let info = quelle.info();
        let frames = info.frames.expect("die Probe-WAV nennt ihre Laenge");
        let mut vorhalt = StreamVorhalt::neu(0, info).expect("Streamvorhalt");
        let plan = vorhalt.steuerung_mut().cursor_fortschreiben(cursor);
        vorhalt.plan_uebernehmen(&plan);
        for wunsch in plan.wuensche.iter().copied().take(anzahl) {
            let block = block_anfordern_mit(
                broker,
                quelle.clone(),
                wunsch.von_frame,
                crate::ressourcen::Jobklasse::Analyse,
                None,
            )
            .await
            .expect("PCM-Block dekodieren");
            assert!(vorhalt.block_uebernehmen(wunsch, block));
        }
        Box::new(DeckStreamQuelle::neu(
            1,
            info.abtastrate,
            frames,
            vorhalt.momentaufnahme(),
        ))
    }

    /// Hängt ein Fenster an dieselben Zähler wie das Deck — im Betrieb trägt
    /// jedes Fenster eines Decks denselben Verweis.
    fn mit_zaehlern(
        mut fenster: Box<DeckStreamQuelle>,
        zaehler: &Arc<StreamZaehler>,
    ) -> Box<DeckStreamQuelle> {
        fenster.zaehler = Arc::clone(zaehler);
        fenster
    }

    /// Der Anlauf zählt seine Wartezeit. Ein Deck bekommt `play`, ohne dass
    /// ein Fenster da ist: Der Kopf steht, der Ausgang schweigt, `laeuft` bleibt
    /// der Wunsch, und jeder stille Frame ist gezählt. Kommt das Fenster, endet
    /// die Lücke, und die Wartezeit steht da — in Ausgabeframes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_start_ohne_fenster_wartet_und_zaehlt_seine_wartezeit() {
        use std::sync::atomic::Ordering::Relaxed;
        let block = u64::from(PCM_BLOCK_FRAMES);
        let datei = stream_wav(PCM_BLOCK_FRAMES * 4);
        let broker = Laufzeitbroker::speicherschonend();
        let leer = leeres_stream(1, 1, 4 * block);
        let z = Arc::clone(&leer.zaehler);
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(leer).is_none());
        d.play();
        for _ in 0..100 {
            let _ = d.naechster_frame();
        }
        assert_eq!(d.position(), 0, "der Kopf steht");
        assert!(d.laeuft(), "`laeuft` ist der Wunsch, nicht der Klang");
        assert_eq!(d.stream_unterlaeufe(), 100);
        assert!(z.wartet.load(Relaxed), "das Deck meldet, dass es wartet");
        assert_eq!(
            z.bereit_anzahl.load(Relaxed),
            0,
            "noch ist keine Wartezeit abgeschlossen"
        );
        // Blockende: erst hier steht das Delta der Fehlframes im geteilten Zähler.
        d.zaehler_veroeffentlichen();
        assert_eq!(z.fehlframes.load(Relaxed), 100);
        assert_eq!(z.luecken.load(Relaxed), 1);

        // Das Fenster kommt: Die Lücke endet, die Wartezeit ist 100 Frames.
        let (f, _) = fenster(&datei.0, &broker, 0).await;
        let _alt = d.aktualisiere_stream(mit_zaehlern(f, &z));
        for _ in 0..10 {
            let _ = d.naechster_frame();
        }
        assert!(!z.wartet.load(Relaxed), "es wartet nicht mehr");
        assert_eq!(z.bereit_anzahl.load(Relaxed), 1);
        assert_eq!(z.bereit_frames.load(Relaxed), 100, "100 Frames Anlauf");
        assert_eq!(z.laengste_luecke.load(Relaxed), 100);
        d.zaehler_veroeffentlichen();
        assert_eq!(z.fehlframes.load(Relaxed), 100, "danach fehlt nichts mehr");
        assert!(d.position() > 0, "und der Kopf läuft");
    }

    /// Ein warmer Start wartet nicht: null Frames — und die Null zählt (sonst
    /// bestünde die Statistik nur aus den langsamen Fällen).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_warmer_start_zaehlt_null_frames_wartezeit() {
        use std::sync::atomic::Ordering::Relaxed;
        let datei = stream_wav(PCM_BLOCK_FRAMES * 4);
        let broker = Laufzeitbroker::speicherschonend();
        let (f, _) = fenster(&datei.0, &broker, 0).await;
        let z = Arc::clone(&f.zaehler);
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(f).is_none());
        d.play();
        for _ in 0..10 {
            let _ = d.naechster_frame();
        }
        assert_eq!(z.bereit_anzahl.load(Relaxed), 1);
        assert_eq!(z.bereit_frames.load(Relaxed), 0);
        assert_eq!(d.stream_unterlaeufe(), 0);
        assert!(!z.wartet.load(Relaxed));
    }

    /// Ein hörbarer Sprung zählt seine Wartezeit — null, wenn das Ziel im
    /// Fenster liegt, sonst die Frames, die die alte Stelle weiterspielte.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_hoerbarer_sprung_zaehlt_seine_wartezeit() {
        use std::sync::atomic::Ordering::Relaxed;
        let block = u64::from(PCM_BLOCK_FRAMES);
        let datei = stream_wav(PCM_BLOCK_FRAMES * 20);
        let broker = Laufzeitbroker::speicherschonend();
        let (f0, _) = fenster(&datei.0, &broker, 0).await;
        let z = Arc::clone(&f0.zaehler);
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(f0).is_none());
        d.play();
        for _ in 0..600 {
            let _ = d.naechster_frame();
        }
        assert_eq!(z.bereit_anzahl.load(Relaxed), 1, "der Start selbst");

        // Ein warmer Sprung: Das Ziel liegt im Fenster.
        d.suche(2 * block);
        for _ in 0..10 {
            let _ = d.naechster_frame();
        }
        assert_eq!(z.bereit_anzahl.load(Relaxed), 2);
        assert_eq!(z.bereit_frames.load(Relaxed), 0, "warm: null Frames");

        // Ein kalter: 4 000 Frames spielt die alte Stelle, dann kommt das Fenster.
        d.suche(15 * block);
        assert!(
            z.wartet.load(Relaxed),
            "ein offener Sprung ist sichtbar (wartetAufQuelle)"
        );
        for _ in 0..4_000 {
            let _ = d.naechster_frame();
        }
        assert_eq!(z.bereit_anzahl.load(Relaxed), 2, "noch nicht abgeschlossen");
        let (f1, _) = fenster(&datei.0, &broker, 15 * block).await;
        let _alt = d.aktualisiere_stream(mit_zaehlern(f1, &z));
        for _ in 0..10 {
            let _ = d.naechster_frame();
        }
        assert_eq!(z.bereit_anzahl.load(Relaxed), 3);
        assert_eq!(z.bereit_frames.load(Relaxed), 4_000);
        assert!(!z.wartet.load(Relaxed));
        assert_eq!(
            d.stream_unterlaeufe(),
            0,
            "die alte Stelle spielte: keine Stille"
        );
    }

    /// Die Frist. Das Material kommt nie: Nach [`STREAM_WARTE_MAX_MS`] hält
    /// das Deck an (`laeuft` wird falsch, der Kopf bleibt stehen), der Abbruch ist
    /// gezählt, die Auslaufframes sind keine neue Lücke — und ein neues `play`
    /// beginnt ein neues Warten.
    #[test]
    fn ein_warten_ohne_ende_haelt_das_deck_an_und_laesst_einen_neuen_start_zu() {
        use std::sync::atomic::Ordering::Relaxed;
        let leer = leeres_stream(1, 1, 960_000);
        let z = Arc::clone(&leer.zaehler);
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(leer).is_none());
        d.play();
        let frist = (GERAET * STREAM_WARTE_MAX_MS / 1000.0) as u32;
        for _ in 0..frist - 1 {
            let _ = d.naechster_frame();
        }
        assert!(d.laeuft(), "kurz vor der Frist wartet es noch");
        assert_eq!(z.abbrueche.load(Relaxed), 0);
        for _ in 0..200 {
            let _ = d.naechster_frame();
        }
        assert!(!d.laeuft(), "nach der Frist hält es an");
        assert_eq!(z.abbrueche.load(Relaxed), 1);
        assert!(!z.wartet.load(Relaxed));
        assert_eq!(
            z.luecken.load(Relaxed),
            1,
            "die Auslaufframes sind keine zweite Lücke"
        );
        assert!(z.laengste_luecke.load(Relaxed) >= u64::from(frist));
        assert_eq!(d.position(), 0);

        d.play();
        assert!(d.laeuft(), "eine neue Absicht ist möglich");
        for _ in 0..10 {
            let _ = d.naechster_frame();
        }
        assert!(z.wartet.load(Relaxed), "und beginnt ein neues Warten");
        assert_eq!(z.luecken.load(Relaxed), 2);
    }

    /// Das Ende des Tracks beendet ein offenes Warten. Ein hörbarer Sprung auf ein
    /// kaltes Ziel ist offen, die alte Stelle spielt weiter — und erreicht das Ende,
    /// bevor das Ziel kommt. Das Deck hält an und führt den Sprung aus; ein stehendes
    /// Deck wartet auf nichts, und `wartetAufQuelle` darf nicht stehen bleiben.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn das_ende_des_tracks_beendet_ein_offenes_warten() {
        use std::sync::atomic::Ordering::Relaxed;
        let block = u64::from(PCM_BLOCK_FRAMES);
        let frames = 20 * block;
        let datei = stream_wav(PCM_BLOCK_FRAMES * 20);
        let broker = Laufzeitbroker::speicherschonend();
        // Das Fenster liegt am Ende des Tracks; sein Anfang ist kalt.
        let (f, _) = fenster(&datei.0, &broker, frames - 4_000).await;
        let z = Arc::clone(&f.zaehler);
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(f).is_none());
        d.suche(frames - 4_000);
        d.play();
        for _ in 0..600 {
            let _ = d.naechster_frame();
        }
        assert!(d.laeuft(), "das Deck spielt kurz vor dem Ende");
        assert_eq!(z.bereit_anzahl.load(Relaxed), 1, "der Start war warm");

        // Ein hörbarer Sprung auf ein kaltes Ziel bleibt offen.
        d.suche(0);
        assert!(
            z.wartet.load(Relaxed),
            "ein offener Sprung ist sichtbar (wartetAufQuelle)"
        );
        for _ in 0..6_000 {
            let _ = d.naechster_frame();
        }
        assert!(!d.laeuft(), "die alte Stelle erreichte das Ende");
        assert!(
            !z.wartet.load(Relaxed),
            "ein Deck, das am Ende steht, wartet auf nichts"
        );
        assert_eq!(
            z.bereit_anzahl.load(Relaxed),
            1,
            "abgebrochen, nicht als Wartezeit gezählt"
        );
    }

    /// Stop überholt einen offenen Sprung. Der Sprung wartete auf sein Ziel; `stop`
    /// spult an den Anfang — und das Deck meldet den Anfang, nicht das Ziel eines
    /// Sprungs, den der Stop überholt hat.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn stop_waehrend_eines_offenen_sprungs_verwirft_ihn() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let datei = stream_wav(PCM_BLOCK_FRAMES * 20);
        let broker = Laufzeitbroker::speicherschonend();
        let (f0, _) = fenster(&datei.0, &broker, 0).await;
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(f0).is_none());
        d.play();
        for _ in 0..600 {
            let _ = d.naechster_frame();
        }
        d.suche(15 * block);
        assert_eq!(d.position(), 15 * block, "der Sprung ist angemeldet");
        d.stop();
        assert_eq!(d.sprung_wartet(), 0, "der Sprung ist verworfen");
        assert_eq!(d.position(), 0, "Stop spult an den Anfang");
        d.play();
        for _ in 0..100 {
            let _ = d.naechster_frame();
        }
        assert!(
            d.position() < 1_000,
            "das nächste Play beginnt am Anfang, nicht am Ziel des überholten Sprungs: {}",
            d.position()
        );
    }

    /// Bereit heisst Vorlauf, nicht nur die vier Stützstellen: Liegt das
    /// Ziel kurz vor einer Blockgrenze, reicht der Block am Kopf nicht — das
    /// Deck wartet auf den Nachbarn, statt eine Millisekunde zu spielen und in
    /// ein Loch zu laufen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn bereit_heisst_vorlauf_nicht_nur_die_vier_stuetzstellen() {
        use std::sync::atomic::Ordering::Relaxed;
        let block = u64::from(PCM_BLOCK_FRAMES);
        let datei = stream_wav(PCM_BLOCK_FRAMES * 20);
        let broker = Laufzeitbroker::speicherschonend();
        let ziel = 15 * block - 500;
        let nur_kopf = teilfenster(&datei.0, &broker, ziel, 1).await;
        let z = Arc::clone(&nur_kopf.zaehler);
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(nur_kopf).is_none());
        d.suche(ziel);
        d.play();
        for _ in 0..100 {
            let _ = d.naechster_frame();
        }
        assert_eq!(
            d.stream_unterlaeufe(),
            100,
            "die Stützstellen stehen da, der Vorlauf nicht: Das Deck wartet"
        );
        assert_eq!(d.position(), ziel, "und der Kopf steht am Ziel");
        assert!(z.wartet.load(Relaxed));

        let mit_nachbar = teilfenster(&datei.0, &broker, ziel, 2).await;
        let _alt = d.aktualisiere_stream(mit_zaehlern(mit_nachbar, &z));
        for _ in 0..10 {
            let _ = d.naechster_frame();
        }
        assert_eq!(d.stream_unterlaeufe(), 100, "mit dem Nachbarn läuft es");
        assert!(d.position() > ziel);
        assert_eq!(z.bereit_frames.load(Relaxed), 100);
    }

    /// Der kalte Anlauf darf den Zielframe weder überspringen noch doppelt spielen.
    /// Erst der Nachbarblock macht die Blockkante bereit. Der echte Ausgabeframe
    /// wird ohne seine beiden Anlaufhüllen mit der separat vollständig dekodierten
    /// WAV verglichen; die Hüllen selbst sind nicht Gegenstand dieses PCM-Orakels.
    #[tokio::test]
    async fn kalter_anlauf_liefert_exakte_pcm_zielfolge_ueber_blockkante() {
        const TOLERANZ: f32 = 1e-6;
        const ANZAHL: usize = 512;
        let block = u64::from(PCM_BLOCK_FRAMES);
        let datei = stream_wav(PCM_BLOCK_FRAMES * 4);
        let referenz = crate::decode::lade(&datei.0).expect("unabhängige residente Referenz");
        let broker = Laufzeitbroker::speicherschonend();
        for (ziel, warten) in [
            (block - 8, 37usize),
            (2 * block - 13, 257),
            (3 * block - 500, 1024),
        ] {
            let nur_kopf = teilfenster(&datei.0, &broker, ziel, 1).await;
            let z = Arc::clone(&nur_kopf.zaehler);
            let mut deck = Deck::neu(GERAET);
            assert!(deck.lade_stream(nur_kopf).is_none());
            deck.suche(ziel);
            deck.play();
            for _ in 0..warten {
                assert_eq!(deck.naechster_frame(), (0.0, 0.0));
                assert_eq!(deck.position(), ziel, "das kalte Ziel bleibt stehen");
            }
            assert_eq!(deck.stream_unterlaeufe(), warten as u64);
            assert_eq!(z.bereit_anzahl.load(Ordering::Acquire), 0);

            let mit_nachbar = teilfenster(&datei.0, &broker, ziel, 2).await;
            let _alt = deck.aktualisiere_stream(mit_zaehlern(mit_nachbar, &z));
            let mut ist = Vec::with_capacity(ANZAHL);
            for index in 0..ANZAHL {
                let ausgabe = deck.naechster_frame();
                let pegel = deck.huelle.wert() * deck.stream_huelle.wert();
                assert!(
                    pegel.is_finite() && pegel > 0.0,
                    "die echte Anlaufhülle ist offen"
                );
                ist.push((ausgabe.0 / pegel, ausgabe.1 / pegel));
                assert_eq!(
                    deck.position(),
                    ziel + index as u64 + 1,
                    "ein Zielframe je Aufruf"
                );
            }
            assert_eq!(
                deck.stream_unterlaeufe(),
                warten as u64,
                "kein weiteres PCM-Loch"
            );
            assert_eq!(z.bereit_anzahl.load(Ordering::Acquire), 1);
            assert_eq!(z.bereit_frames.load(Ordering::Relaxed), warten as u32);

            let passt = |folge: &[(f32, f32)]| {
                folge.iter().enumerate().all(|(index, frame)| {
                    let soll = referenz.frame(ziel as usize + index);
                    (frame.0 - soll.0).abs() <= TOLERANZ && (frame.1 - soll.1).abs() <= TOLERANZ
                })
            };
            assert!(
                passt(&ist),
                "Ziel {ziel}: tatsächliche PCM-Folge muss mit der unabhängig dekodierten Quelle übereinstimmen"
            );

            // Das Orakel muss beide Fehler erkennen, die ein bloßer Endpositionscheck übersieht.
            let um_einen_frame_verschoben: Vec<_> = (0..ANZAHL)
                .map(|index| referenz.frame(ziel as usize + index + 1))
                .collect();
            assert!(
                !passt(&um_einen_frame_verschoben),
                "falscher erster Zielframe wird erkannt"
            );
            let mut doppelt = ist.clone();
            doppelt[1] = doppelt[0];
            assert!(
                !passt(&doppelt),
                "ein doppelt gespielter Zielframe wird erkannt"
            );
        }
    }

    /// Die Wartezeiten gelten je Quelle — ein neues Laden beginnt sie von
    /// vorn —, die Lebensdauerzähler gehören dem Deck und bleiben.
    #[test]
    fn ein_neues_laden_setzt_die_wartezeiten_zurueck_aber_nicht_die_lebensdauer() {
        use std::sync::atomic::Ordering::Relaxed;
        let gemeinsam = Arc::new(StreamZaehler::default());
        let erste = mit_zaehlern(leeres_stream(1, 1, 96_000), &gemeinsam);
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(erste).is_none());
        d.play();
        for _ in 0..50 {
            let _ = d.naechster_frame();
        }
        gemeinsam.bereit_anzahl.store(3, Relaxed);
        gemeinsam.bereit_frames.store(77, Relaxed);
        d.zaehler_veroeffentlichen();
        assert_eq!(gemeinsam.fehlframes.load(Relaxed), 50);
        assert!(gemeinsam.wartet.load(Relaxed));

        let zweite = mit_zaehlern(leeres_stream(2, 1, 96_000), &gemeinsam);
        let _alt = d.lade_stream(zweite);
        assert_eq!(gemeinsam.bereit_anzahl.load(Relaxed), 0);
        assert_eq!(gemeinsam.bereit_frames.load(Relaxed), 0);
        assert!(!gemeinsam.wartet.load(Relaxed));
        assert_eq!(
            gemeinsam.fehlframes.load(Relaxed),
            50,
            "die Lebensdauer bleibt"
        );
        assert_eq!(gemeinsam.luecken.load(Relaxed), 1);
    }

    #[test]
    fn fremde_generation_und_alte_epoche_ersetzen_den_stream_nicht() {
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(leeres_stream(7, 3, 96_000)).is_none());

        let fremd = d.aktualisiere_stream(leeres_stream(6, 4, 96_000));
        assert!(matches!(fremd, DeckQuelle::Stream(s) if s.generation() == 6));
        let alt = d.aktualisiere_stream(leeres_stream(7, 2, 96_000));
        assert!(matches!(alt, DeckQuelle::Stream(s) if s.epoche() == 2));

        let ersetzt = d.aktualisiere_stream(leeres_stream(7, 4, 96_000));
        assert!(matches!(ersetzt, DeckQuelle::Stream(s) if s.epoche() == 3));
        let aktuell = d.aktualisiere_stream(leeres_stream(7, 4, 96_000));
        assert!(matches!(aktuell, DeckQuelle::Stream(s) if s.epoche() == 4));

        let verspaetetes_laden = d.lade_stream(leeres_stream(7, 5, 96_000));
        assert!(matches!(verspaetetes_laden, Some(DeckQuelle::Stream(s)) if s.epoche() == 5));
    }

    /// Eine Lücke beendet die Blende. Ein hörbarer Sprung auf ein Ziel, das nicht im Fenster liegt
    /// (`springe_sofort`, so wie es der Gurt und der Schleifen-Wrap tun): Die Blende ist scharf, die
    /// Quelle dort tot. Nur der Erfolgspfad senkt `blende_rest`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn eine_luecke_beendet_die_blende_und_ein_angehaltenes_deck_zaehlt_nicht_weiter() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let datei = stream_wav(PCM_BLOCK_FRAMES * 20);
        let broker = Laufzeitbroker::speicherschonend();
        let (f0, _) = fenster(&datei.0, &broker, 0).await;
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(f0).is_none());
        d.play();
        for _ in 0..600 {
            let _ = d.naechster_frame();
        }
        d.springe_sofort(i64::try_from(15 * block).unwrap());
        assert_eq!(
            d.blende_rest, BLENDE_FRAMES,
            "Voraussetzung: die Blende ist scharf"
        );
        let _ = d.naechster_frame();
        assert_eq!(
            d.blende_rest, 0,
            "die Lücke beendet die Blende (sonst bliebe sie bei {BLENDE_FRAMES} stehen)"
        );
        // Die Frist ist um: Das Deck hält an …
        let frist = (GERAET * STREAM_WARTE_MAX_MS / 1000.0) as u32;
        // Die Frist plus die Zeit, in der die Hülle (τ 8 ms) auf null einrastet (rund 3 600 Frames).
        for _ in 0..frist + 6_000 {
            let _ = d.naechster_frame();
        }
        assert!(!d.laeuft(), "nach der Frist hält das Deck an");
        // … und findet in die Ruhe: Es zählt keine Lücken mehr.
        let gezaehlt = d.stream_unterlaeufe();
        for _ in 0..2_000 {
            let _ = d.naechster_frame();
        }
        assert_eq!(
            d.stream_unterlaeufe(),
            gezaehlt,
            "ein angehaltenes Deck in der Ruhe zählt keine Lücken mehr"
        );
    }

    /// Kein Atomic je stillem Frame: Der Samplepfad zählt nur lokal, der geteilte Zähler
    /// bekommt das Delta am Blockende.
    #[test]
    fn die_fehlframes_gehen_je_block_an_den_zaehler_nicht_je_frame() {
        use std::sync::atomic::Ordering::Relaxed;
        let leer = leeres_stream(1, 1, 960_000);
        let z = Arc::clone(&leer.zaehler);
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(leer).is_none());
        d.play();
        for _ in 0..300 {
            let _ = d.naechster_frame();
        }
        assert_eq!(
            d.stream_unterlaeufe(),
            300,
            "Voraussetzung: 300 stille Frames"
        );
        assert_eq!(
            z.fehlframes.load(Relaxed),
            0,
            "im Samplepfad rührt sich der geteilte Zähler nicht"
        );
        d.zaehler_veroeffentlichen();
        assert_eq!(
            z.fehlframes.load(Relaxed),
            300,
            "am Blockende kommt das Delta an"
        );
        d.zaehler_veroeffentlichen();
        assert_eq!(
            z.fehlframes.load(Relaxed),
            300,
            "ein zweiter Aufruf zählt nichts doppelt"
        );
        // Ein Quellenwechsel meldet das Restdelta noch an die Quelle, der es gehörte.
        for _ in 0..25 {
            let _ = d.naechster_frame();
        }
        let neue_zaehler = Arc::new(StreamZaehler::default());
        let _alt = d.lade_stream(mit_zaehlern(leeres_stream(2, 1, 960_000), &neue_zaehler));
        assert_eq!(
            z.fehlframes.load(Relaxed),
            325,
            "das Restdelta bleibt bei der alten Quelle"
        );
        assert_eq!(neue_zaehler.fehlframes.load(Relaxed), 0);
    }

    /// Der Ausklang eines stehenden Decks zählt keine Fehlframes. Ein Deck spielt, hält an und
    /// springt, während seine Hülle noch ausklingt, an eine Stelle ohne Block.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn der_ausklang_eines_stehenden_decks_zaehlt_keine_fehlframes() {
        use std::sync::atomic::Ordering::Relaxed;
        let block = u64::from(PCM_BLOCK_FRAMES);
        let datei = stream_wav(PCM_BLOCK_FRAMES * 20);
        let broker = Laufzeitbroker::speicherschonend();
        let (f0, _) = fenster(&datei.0, &broker, 0).await;
        let z = Arc::clone(&f0.zaehler);
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(f0).is_none());
        d.play();
        for _ in 0..600 {
            let _ = d.naechster_frame();
        }
        d.pause();
        d.suche(15 * block);
        assert!(
            d.huelle.wert() > 0.0,
            "Voraussetzung: die Hülle klingt noch aus — das Deck rechnet weiter"
        );
        for _ in 0..2_000 {
            let _ = d.naechster_frame();
        }
        d.zaehler_veroeffentlichen();
        assert_eq!(
            d.stream_unterlaeufe(),
            0,
            "ein stehendes Deck im Ausklang zählt keine Fehlframes"
        );
        assert_eq!(z.fehlframes.load(Relaxed), 0);
        assert_eq!(z.luecken.load(Relaxed), 0);

        // Kontrolle: Der Start auf die kalte Stelle wartet und zählt — mit einer Lücke.
        d.play();
        for _ in 0..100 {
            let _ = d.naechster_frame();
        }
        d.zaehler_veroeffentlichen();
        assert_eq!(d.stream_unterlaeufe(), 100, "der wartende Start zählt");
        assert_eq!(z.fehlframes.load(Relaxed), 100);
        assert_eq!(z.luecken.load(Relaxed), 1, "mit Lücke");
    }

    /// Kein „Pochen“ im Anlauf. Ein Deck spielt, wird angehalten und kommt zur Ruhe. Beim
    /// nächsten `play` wartet der Anlauf auf sein Material.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_start_aus_der_ruhe_haelt_keinen_wert_von_vor_der_pause() {
        let datei = stream_wav(PCM_BLOCK_FRAMES * 4);
        let broker = Laufzeitbroker::speicherschonend();
        let (f, frames) = fenster(&datei.0, &broker, 0).await;
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(f).is_none());
        d.play();
        // 2 500 Frames: Der Sägezahn der Probe-WAV steht dort bei −0,24 (bei 3 000 durchliefe er
        // gerade die Null, und der Test hielte nichts).
        let mut zuletzt = (0.0f32, 0.0f32);
        for _ in 0..2_500 {
            zuletzt = d.naechster_frame();
        }
        assert!(
            zuletzt.0.abs() > 0.01,
            "Voraussetzung: etwas klingt (Sägezahn), sonst hielte der Test nichts: {zuletzt:?}"
        );
        d.pause();
        // Die Hülle (τ 8 ms = 384 Frames) rastet erst unter 1e-4 auf null ein: nach rund 3 600 Frames.
        for _ in 0..6_000 {
            let _ = d.naechster_frame();
        }
        assert_eq!(
            d.huelle.wert(),
            0.0,
            "Voraussetzung: das Deck ist in der Ruhe"
        );
        // Das Fenster ist jetzt kalt.
        let _alt = d.aktualisiere_stream(leeres_stream(1, 5, frames));
        d.play();
        let mut spitze = 0.0f32;
        for _ in 0..400 {
            let (l, r) = d.naechster_frame();
            spitze = spitze.max(l.abs()).max(r.abs());
        }
        assert!(
            spitze < 1e-6,
            "der Anlauf wartet in Stille, nicht mit dem Wert von vor der Pause: Spitze {spitze}"
        );
    }

    /// Der Wert bleibt, wo er frisch ist: Klingt das Deck noch aus (Hülle über null), hält ein
    /// neuer Start ihn — nur aus der echten Ruhe wird genullt. Kontrolle zum Test darüber.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_start_waehrend_des_ausklangs_behaelt_den_frischen_wert() {
        let datei = stream_wav(PCM_BLOCK_FRAMES * 4);
        let broker = Laufzeitbroker::speicherschonend();
        let (f, frames) = fenster(&datei.0, &broker, 0).await;
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(f).is_none());
        d.play();
        for _ in 0..2_500 {
            let _ = d.naechster_frame();
        }
        d.pause();
        for _ in 0..20 {
            let _ = d.naechster_frame();
        }
        assert!(d.huelle.wert() > 0.0, "Voraussetzung: es klingt noch aus");
        let frisch = d.letzter_stream_frame;
        assert_ne!(frisch, (0.0, 0.0));
        let _alt = d.aktualisiere_stream(leeres_stream(1, 5, frames));
        d.play();
        assert_eq!(
            d.letzter_stream_frame, frisch,
            "der frische Wert bleibt stehen"
        );
    }

    /// Eine Wartezeit zählt einmal je Frame: Mit einem offenen Sprung zählt `pruefe_sprung` den
    /// Frame, der noch die alte Stelle spielte. Fällt die alte Stelle aus (das Fenster
    /// wechselte), darf `stream_luecke` ihn nicht ein zweites Mal zählen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_offener_sprung_zaehlt_seine_wartezeit_auch_bei_ausfall_der_alten_stelle_einmal() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let datei = stream_wav(PCM_BLOCK_FRAMES * 20);
        let broker = Laufzeitbroker::speicherschonend();
        let (f0, frames) = fenster(&datei.0, &broker, 0).await;
        let mut d = Deck::neu(GERAET);
        assert!(d.lade_stream(f0).is_none());
        d.play();
        for _ in 0..600 {
            let _ = d.naechster_frame();
        }
        d.suche(15 * block);
        assert!(d.sprung_ziel.is_some(), "Voraussetzung: ein offener Sprung");
        // Die alte Stelle fällt aus: Die Pumpe hat das Fenster gegen ein leeres getauscht.
        let _alt = d.aktualisiere_stream(leeres_stream(1, 5, frames));
        let vorher = d.bereit_offen.expect("die Messung läuft");
        for _ in 0..100 {
            let _ = d.naechster_frame();
        }
        assert!(d.sprung_ziel.is_some(), "der Sprung wartet weiter");
        assert_eq!(
            d.bereit_offen,
            Some(vorher + 100),
            "100 Frames Wartezeit, nicht 200"
        );
    }

    #[test]
    fn gleiche_abtastrate_ergibt_schrittweite_eins() {
        assert!((schritt(48_000, 48_000.0) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn vierundvierzigeins_auf_achtundvierzig() {
        // Der wichtigste Fall: sonst spielt die Datei 8,8 % zu schnell.
        let s = schritt(44_100, 48_000.0);
        assert!((s - 0.91875).abs() < 1e-9, "Schrittweite war {s}");
    }

    #[test]
    fn unsinnige_raten_entgleisen_nicht() {
        assert_eq!(schritt(0, 48_000.0), 1.0);
        assert_eq!(schritt(48_000, 0.0), 1.0);
        assert!(schritt(u32::MAX, 1.0).is_finite());
    }

    #[test]
    fn pausiertes_deck_bewegt_sich_nicht() {
        let mut d = deck_mit(sinus_track(1000, 440.0, 48_000));
        for _ in 0..500 {
            d.naechster_frame();
        }
        assert_eq!(d.position(), 0, "ohne play darf sich nichts bewegen");
    }

    #[test]
    fn play_bewegt_den_lesezeiger() {
        let mut d = deck_mit(sinus_track(48_000, 440.0, 48_000));
        d.play();
        for _ in 0..1000 {
            d.naechster_frame();
        }
        assert_eq!(d.position(), 1000, "bei gleicher Rate 1:1");
    }

    #[test]
    fn abweichende_rate_bewegt_langsamer() {
        let mut d = deck_mit(sinus_track(48_000, 440.0, 44_100));
        d.play();
        for _ in 0..1000 {
            d.naechster_frame();
        }
        // 1000 * 0,91875 = 918,75
        assert!(
            (918..=919).contains(&d.position()),
            "Position war {}",
            d.position()
        );
    }

    #[test]
    fn haelt_am_ende_an() {
        let mut d = deck_mit(sinus_track(100, 440.0, 48_000));
        d.play();
        for _ in 0..500 {
            d.naechster_frame();
        }
        assert!(d.am_ende(), "muss das Ende gemeldet haben");
        assert!(!d.laeuft(), "darf nicht weiterlaufen");
        assert_eq!(d.position(), 100);
    }

    #[test]
    fn track_ende_reisst_das_signal_nicht_ab() {
        // Das Ende muss ausgeblendet werden, nicht abgeschnitten.
        let mut d = deck_mit(gleichwert_track(200, 0.5, 48_000));
        d.play();
        // Hülle einschwingen lassen.
        for _ in 0..2000 {
            d.naechster_frame();
        }
        let mut vorher = d.naechster_frame().0;
        let mut groesster = 0.0f32;
        for _ in 0..2000 {
            let (l, _) = d.naechster_frame();
            groesster = groesster.max((l - vorher).abs());
            vorher = l;
        }
        assert!(d.am_ende(), "das Ende muss erreicht sein");
        assert!(
            groesster < 0.01,
            "Sprung am Track-Ende: {groesster} zwischen zwei Samples"
        );
    }

    #[test]
    fn sprung_wird_ueberblendet() {
        // Ein Seek mitten im Signal darf keine Kante hinterlassen.
        let mut d = deck_mit(sinus_track(48_000, 220.0, 48_000));
        d.play();
        for _ in 0..3000 {
            d.naechster_frame();
        }
        let vor_dem_sprung = d.naechster_frame().0;
        // An eine Stelle springen, an der die Phase ganz anders steht.
        d.suche(24_101);
        let mut vorher = vor_dem_sprung;
        let mut groesster = 0.0f32;
        for _ in 0..400 {
            let (l, _) = d.naechster_frame();
            groesster = groesster.max((l - vorher).abs());
            vorher = l;
        }
        // Ein 220-Hz-Sinus bei 48 kHz ändert sich natürlich um bis zu
        // 2π·220/48000 = 0,029 je Sample. Mehr darf der Sprung nicht sein.
        assert!(
            groesster < 0.05,
            "Sprung beim Seek: {groesster} zwischen zwei Samples"
        );
    }

    #[test]
    fn pitch_aendert_die_abspielgeschwindigkeit() {
        // Bei +8 % muss das Deck in derselben Zeit 8 % weiter kommen.
        let mut normal = deck_mit(sinus_track(200_000, 220.0, 48_000));
        normal.play();
        let mut schnell = deck_mit(sinus_track(200_000, 220.0, 48_000));
        schnell.play();
        schnell.setze_pitch(1.08);

        for _ in 0..50_000 {
            normal.naechster_frame();
            schnell.naechster_frame();
        }
        let verhaeltnis = schnell.position() as f64 / normal.position() as f64;
        assert!(
            (verhaeltnis - 1.08).abs() < 0.001,
            "Verhältnis war {verhaeltnis}, erwartet 1,08"
        );
    }

    #[test]
    fn pitch_und_abtastrate_stecken_in_einer_stufe() {
        // 44,1-kHz-Datei auf 48-kHz-Gerät mit +8 %: der Schritt muss das
        // Produkt beider Faktoren sein, nicht zwei Stufen hintereinander.
        let mut d = deck_mit(sinus_track(200_000, 220.0, 44_100));
        d.play();
        d.setze_pitch(1.08);
        for _ in 0..48_000 {
            d.naechster_frame();
        }
        let erwartet = 48_000.0 * (44_100.0 / 48_000.0) * 1.08;
        let ist = d.position() as f64;
        assert!(
            (ist / erwartet - 1.0).abs() < 0.001,
            "nach 1 s stand der Zeiger bei {ist}, erwartet {erwartet}"
        );
    }

    #[test]
    fn pitch_ueberlebt_den_trackwechsel() {
        let mut d = deck_mit(sinus_track(1_000, 220.0, 48_000));
        d.setze_pitch(1.16);
        let alt = d.lade(sinus_track(1_000, 220.0, 48_000));
        assert!(alt.is_some());
        assert!((d.pitch() - 1.16).abs() < 1e-12, "Pitch ging verloren");
    }

    #[test]
    fn unsinniger_pitch_wird_geklemmt() {
        let mut d = deck_mit(sinus_track(1_000, 220.0, 48_000));
        for f in [0.0, -1.0, 99.0, f64::NAN, f64::INFINITY] {
            d.setze_pitch(f);
            assert!(
                (MIN_PITCH..=MAX_PITCH).contains(&d.pitch()),
                "bei {f} kam {} heraus",
                d.pitch()
            );
        }
    }

    #[test]
    fn schleife_wiederholt_denselben_abschnitt() {
        let mut d = deck_mit(sinus_track(48_000, 220.0, 48_000));
        d.play();
        d.setze_loop(10_000, 14_000);
        assert!(d.loop_laeuft());
        assert_eq!(d.loop_grenzen(), Some((10_000, 14_000)));

        // Über mehrere Runden darf der Zeiger den Bereich nie verlassen.
        for i in 0..20_000 {
            d.naechster_frame();
            let p = d.position();
            assert!(
                (10_000..14_000).contains(&p),
                "bei Schritt {i} stand der Zeiger bei {p}"
            );
        }
    }

    #[test]
    fn schleife_laeuft_nicht_aus_dem_takt() {
        // Bei einer Abtastratendifferenz ist der Schritt kein glatter Wert.
        // Wenn der Überhang beim Wrap verworfen wird, driftet die Schleife.
        let mut d = deck_mit(sinus_track(48_000, 220.0, 44_100));
        d.play();
        d.setze_loop(10_000, 14_000);
        let laenge = 4_000i64;
        let mut runden = 0;
        let mut letzte = d.position() as i64;
        for _ in 0..40_000 {
            d.naechster_frame();
            let p = d.position() as i64;
            if p < letzte {
                runden += 1;
            }
            letzte = p;
        }
        assert!(runden > 5, "nur {runden} Runden gelaufen");
        // Nach mehreren Runden muss der Zeiger noch im Bereich liegen.
        assert!((10_000..10_000 + laenge).contains(&letzte), "bei {letzte}");
    }

    #[test]
    fn zu_kurze_schleife_wird_aufgeblasen() {
        let mut d = deck_mit(sinus_track(48_000, 220.0, 48_000));
        d.setze_loop(1_000, 1_010);
        let (von, bis) = d.loop_grenzen().expect("Schleife");
        assert_eq!(von, 1_000);
        assert_eq!(bis - von, MIN_LOOP_FRAMES, "auf die Mindestlänge gebracht");
    }

    #[test]
    fn schleife_am_dateiende_behaelt_ihre_laenge() {
        let mut d = deck_mit(sinus_track(48_000, 220.0, 48_000));
        let ende = d.frames() as u64;
        d.setze_loop(ende - 1, ende + 10_000);
        let (von, bis) = d.loop_grenzen().expect("Schleife");
        assert!(
            bis - von >= MIN_LOOP_FRAMES,
            "Schleife von {} Frames am Dateiende",
            bis - von
        );
        assert_eq!(bis, ende, "das Ende bleibt das Dateiende");
        assert_eq!(von, ende - (bis - von), "der Anfang ist zurueckgerueckt");
    }

    #[test]
    fn eine_schleife_hinter_dem_dateiende_wird_ganz_hereingeholt() {
        let mut d = deck_mit(sinus_track(48_000, 220.0, 48_000));
        let ende = d.frames() as u64;
        // Vier Sekunden Schleife bei zwei Sekunden Wunschanfang, aber nur
        // eine Sekunde Datei: Sie muss die ganze Datei umfassen.
        d.setze_loop(ende * 2, ende * 6);
        let (von, bis) = d.loop_grenzen().expect("Schleife");
        assert_eq!((von, bis), (0, ende), "die ganze Datei laeuft");
    }

    #[test]
    fn eine_datei_kuerzer_als_die_mindestlaenge_laeuft_ganz() {
        // 100 Frames Datei, 512 Frames Mindestlaenge. Kappen waere hier richtig; abbrechen
        // waere es nicht.
        let mut d = deck_mit(sinus_track(100, 220.0, 48_000));
        d.setze_loop(0, 4_000);
        let (von, bis) = d.loop_grenzen().expect("Schleife");
        assert_eq!((von, bis), (0, 100), "die ganze, kurze Datei");
    }

    /// Ein Beatloop hält den Schlag, wo im Schlag er auch gedrückt wird: Der Zeiger bewegt sich höchstens um ganze
    /// Schleifenlängen, und die Schleife dreht danach zwischen ihren Kanten. Gerastet wird wie in `beatloop_grenzen`: auf
    /// den Schlag, unter einem Schlag auf die eigene Länge. Kontrolle: `setze_loop` springt in der zweiten Hälfte.
    #[test]
    fn ein_beatloop_haelt_die_lage_im_schlag() {
        const SCHLAG: i64 = 22_500; // 128 BPM bei 48 kHz
        let mut gesprungen = 0;
        for sechzehntel in [1i64, 2, 4, 8, 16, 32, 64] {
            let laenge = SCHLAG * sechzehntel / 16;
            let raster = laenge.min(SCHLAG);
            for lage in [0i64, 1_000, 5_600, 11_200, 11_300, 16_900, 22_400] {
                let druck = 4 * SCHLAG + lage;
                let von = (druck + raster / 2) / raster * raster;
                let leise: Vec<(f32, f32)> = vec![(0.1, 0.1); 480_000];
                let mut d = deck_mit(track(&leise, 48_000));
                d.suche(druck as u64);
                d.play();
                d.setze_beatloop(von as u64, (von + laenge) as u64);
                let nach = d.position() as i64;
                assert_eq!(
                    (nach - druck).rem_euclid(raster),
                    0,
                    "{sechzehntel}/16 Schlag, gedrückt bei {lage}: von {druck} nach {nach}"
                );
                // Nach einem Umlauf steht der Zeiger in der Schleife, und die Lage stimmt immer noch.
                let frames = laenge + raster;
                for _ in 0..frames {
                    let _ = d.naechster_frame();
                }
                let ende = d.position() as i64;
                assert!((von..von + laenge).contains(&ende), "{ende}");
                assert!(((ende - druck - frames).rem_euclid(raster)) == 0, "{ende}");
                let mut frei = deck_mit(track(&leise, 48_000));
                frei.suche(druck as u64);
                frei.setze_loop(von as u64, (von + laenge) as u64);
                gesprungen += usize::from((frei.position() as i64 - druck).rem_euclid(raster) != 0);
            }
        }
        assert!(gesprungen > 10, "Kontrolle: {gesprungen}");
        // Hinter dem Ende: um ganze Längen zurück, nicht an den Anfang.
        let mut d = deck_mit(sinus_track(48_000, 220.0, 48_000));
        d.suche(5_300);
        d.setze_beatloop(1_000, 3_000);
        assert_eq!(d.position(), 1_300);
        // Ein aufgezogener Bereich weit voraus: um ganze Längen hinein, nicht an den Anfang.
        let mut d = deck_mit(sinus_track(48_000, 220.0, 48_000));
        d.suche(5_300);
        d.setze_beatloop(20_000, 24_000);
        assert_eq!(d.position(), 21_300);
    }

    #[test]
    fn schleife_holt_den_zeiger_herein() {
        let mut d = deck_mit(sinus_track(48_000, 220.0, 48_000));
        d.suche(30_000);
        d.setze_loop(1_000, 5_000);
        assert_eq!(d.position(), 1_000, "Zeiger muss in die Schleife springen");
    }

    /// Die Quelle trägt in der Schleife 0 (und einmal 0,25), dahinter 0,5; gerendert wird blockweise (480
    /// Frames, die Hostperiode bei 10 ms), 13 440 Frames, also drei Wraps. Jeder Frame im Lauf muss der
    /// Wert der Schleife sein.
    #[test]
    fn die_blende_am_schleifenwrap_macht_nichts_von_ausserhalb_der_schleife_hoerbar() {
        const VON: usize = 10_000;
        const BIS: usize = 14_000;
        let quelle = |innen: f32| -> GeteilterTrack {
            let daten: Vec<(f32, f32)> = (0..30_000)
                .map(|i| if i < BIS { (innen, innen) } else { (0.5, 0.5) })
                .collect();
            track(&daten, 48_000)
        };
        let blockweise = |d: &mut Deck, bloecke: usize| -> Vec<f32> {
            let mut aus = Vec::with_capacity(bloecke * 480);
            for _ in 0..bloecke {
                aus.extend(rendere_deck(d, 480));
            }
            aus
        };
        for innen in [0.0f32, 0.25] {
            let lauf = |wie_vorher: bool| -> Vec<f32> {
                let mut d = deck_mit(quelle(innen));
                d.wrap_wie_vor = wie_vorher;
                d.play();
                // Die Hülle des Decks (τ = 8 ms) rastet erst nach rund 3 500 Frames auf 1,0 ein: Das Deck
                // spielt sich zuerst ein, gemessen wird danach — vom Setzen der Schleife an, ihr Anfang bei 10 000.
                let _ = blockweise(&mut d, 11);
                d.setze_loop(VON as u64, BIS as u64);
                blockweise(&mut d, 28)
            };
            let abweichung = |aus: &[f32]| -> (f32, usize) {
                aus.iter()
                    .enumerate()
                    .map(|(i, x)| ((x - innen).abs(), i))
                    .fold((0.0f32, 0usize), |m, p| if p.0 > m.0 { p } else { m })
            };
            let (neu, _) = abweichung(&lauf(false));
            assert!(
                neu < 1e-6,
                "innen {innen}: Die Blende am Wrap macht Material von hinter der Schleife hörbar (Abweichung {neu})"
            );
            let alt = lauf(true);
            let (gross, wo) = abweichung(&alt);
            assert!(
                (gross - (0.5 - innen)).abs() < 1e-3,
                "der Mutant muss 0,5 hörbar machen, gefunden {gross} bei {wo} (innen {innen})"
            );
            let erste = alt
                .iter()
                .enumerate()
                .find(|(_, x)| (**x - innen).abs() > 1e-3)
                .map(|(i, _)| i)
                .expect("der Mutant weicht irgendwo ab");
            assert!(
                (3_990..=4_010).contains(&erste),
                "die erste Abweichung liegt am ersten Wrap, nicht irgendwo: {erste}"
            );
        }

        // Positivkontrolle: Ohne Schleife spielt das Deck hinter `loop_out` das Material von draussen, und der
        // Melder (Betrag über 0) findet es.
        let mut d = deck_mit(quelle(0.0));
        d.suche(VON as u64);
        d.play();
        let ohne_schleife = blockweise(&mut d, 14);
        let draussen = ohne_schleife
            .iter()
            .skip(3_000)
            .fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(
            draussen > 0.4,
            "Positivkontrolle: Hinter loop_out liegt 0,5, gefunden {draussen}"
        );
    }

    /// Die Quelle ist eine Rampe — jeder Frame ein eigener Wert, ein Versatz um einen Frame fällt auf. Der erste
    /// Frame nach dem Wrap ist der Haltewert allein (`anteil = 128/128`) und muss genau `muster(loop_out − 1)` sein;
    /// nach `BLENDE_FRAMES` Frames ist die Blende vorbei, und das Deck klingt wie die Quelle.
    ///
    /// Die Positivkontrolle liegt darin, dass die Rampe zwischen zwei Frames wirklich um mehr als die Toleranz
    /// steigt — ein Maß, das beide Werte nicht unterschiede, fiele hier durch.
    #[test]
    fn der_haltewert_am_schleifenwrap_ist_der_letzte_ausgabeframe_der_schleife() {
        const VON: usize = 10_000;
        const BIS: usize = 14_000;
        const SCHRITT: f32 = 3e-5;
        let muster = |i: usize| i as f32 * SCHRITT;
        let quelle = || -> GeteilterTrack {
            let daten: Vec<(f32, f32)> = (0..30_000).map(|i| (muster(i), muster(i))).collect();
            track(&daten, 48_000)
        };
        // Das Ergebnis des Laufs: für jeden Wrap der erste Ausgabeframe danach und der letzte der Schleife davor.
        let lauf = |vorletzter: bool| -> Vec<(f32, f32)> {
            let mut d = deck_mit(quelle());
            d.haltewert_vorletzter = vorletzter;
            d.play();
            // Die Hülle des Decks (τ = 8 ms) rastet erst nach rund 3 500 Frames ein: erst einspielen.
            let _ = rendere_deck(&mut d, 5_000);
            d.setze_loop(VON as u64, BIS as u64);
            let mut wraps = Vec::new();
            for _ in 0..13_000 {
                let vor = d.position();
                let (letzter, _) = d.naechster_frame();
                if d.position() < vor {
                    // Dieser Aufruf hat gewickelt; sein Ausgabewert ist der letzte Frame der Schleife.
                    let (erster, _) = d.naechster_frame();
                    wraps.push((letzter, erster));
                }
            }
            wraps
        };
        let wraps = lauf(false);
        assert!(
            wraps.len() >= 3,
            "der Lauf muss mehrere Wraps zeigen: {}",
            wraps.len()
        );
        for (i, (letzter, erster)) in wraps.iter().enumerate() {
            assert!(
                (letzter - muster(BIS - 1)).abs() < 1e-6,
                "Wrap {i}: der letzte Frame der Schleife klingt {letzter}, die Quelle hat {}",
                muster(BIS - 1)
            );
            assert!(
                (erster - muster(BIS - 1)).abs() < 1e-6,
                "Wrap {i}: der erste Frame nach dem Wrap klingt {erster}, der letzte der Schleife war {} \
                 (der vorletzte {})",
                muster(BIS - 1),
                muster(BIS - 2)
            );
        }
        assert!(
            muster(BIS - 1) - muster(BIS - 2) > 1e-5,
            "die Rampe muss zwischen zwei Frames steigen"
        );
        let alt = lauf(true);
        let (letzter, erster) = alt[0];
        assert!(
            (erster - muster(BIS - 2)).abs() < 1e-6 && (erster - letzter).abs() > 1e-5,
            "der Mutant (Haltewert mit Hüllen) muss den vorletzten Frame halten: erster {erster}, \
             letzter {letzter}, vorletzter der Quelle {}",
            muster(BIS - 2)
        );
        // Nach der Blende klingt das Deck wie die Quelle: 128 Frames hinter dem Wrap, an der Stelle
        // `VON + 128`, ist der Wert der der Quelle (der Haltewert ist ausgeblendet).
        let mut d = deck_mit(quelle());
        d.play();
        let _ = rendere_deck(&mut d, 5_000);
        d.setze_loop(VON as u64, BIS as u64);
        let mut gesehen = false;
        for _ in 0..8_000 {
            let vor = d.position();
            let _ = d.naechster_frame();
            if d.position() < vor {
                // `nach[j]` ist der Ausgang an der Stelle `VON + j`; ab `j = BLENDE_FRAMES` ist `blende_rest`
                // null.
                let nach = rendere_deck(&mut d, BLENDE_FRAMES as usize + 4);
                let k = BLENDE_FRAMES as usize + 3;
                let soll = muster(VON + k);
                assert!(
                    (nach[k] - soll).abs() < 1e-5,
                    "nach der Blende klingt die Quelle: {} gegen {soll}",
                    nach[k]
                );
                gesehen = true;
                break;
            }
        }
        assert!(gesehen, "der Lauf hat keinen Wrap gesehen");
    }

    /// Der Key-Lock-Pfad (`naechster_frame`, `self.keylock && self.laeuft`) hat keine Blende — der Dehner klebt seine
    /// Fenster ohnehin nach Ähnlichkeit zusammen — und senkt `blende_rest` nie. Ein Sprung, der unter Key-Lock die
    /// Blende scharf stellte, ließe sie also stehen, und nach dem Verlassen des Pfads spielte eine veraltete Blende 128
    /// Frames lang: aus der alten Stelle, Sekunden her, in die neue.
    ///
    /// Die Quelle ist still bis Frame 50 000 und dahinter 0,5; gesprungen wird nach 100 000.
    #[test]
    fn ein_sprung_unter_keylock_laesst_keine_blende_fuer_spaeter_stehen() {
        let quelle = || -> GeteilterTrack {
            let daten: Vec<(f32, f32)> = (0..150_000)
                .map(|i| if i < 50_000 { (0.0, 0.0) } else { (0.5, 0.5) })
                .collect();
            track(&daten, 48_000)
        };
        #[derive(Clone, Copy)]
        enum Fall {
            /// Kein Key-Lock, nur der Sprung — der Kontrollfall.
            OhneKeylock,
            /// Der Sprung geschieht unter Key-Lock.
            SprungUnterKeylock,
            /// Der Sprung kommt zuerst, das Key-Lock gleich danach — die Blende läuft noch.
            KeylockNachDemSprung,
        }
        // Der Ausgang nach dem Ausschalten des Key-Locks (bzw. nach dem Sprung im Kontrollfall).
        let lauf = |fall: Fall, wie_vorher: bool| -> Vec<f32> {
            let mut d = deck_mit(quelle());
            d.keylock_blende_wie_vorher = wie_vorher;
            d.play();
            let _ = rendere_deck(&mut d, 6_000);
            match fall {
                Fall::OhneKeylock => d.suche(100_000),
                Fall::SprungUnterKeylock => {
                    d.setze_keylock(true);
                    let _ = rendere_deck(&mut d, 6_000);
                    d.suche(100_000);
                }
                Fall::KeylockNachDemSprung => {
                    d.suche(100_000);
                    d.setze_keylock(true);
                }
            }
            if !matches!(fall, Fall::OhneKeylock) {
                // Im Key-Lock-Pfad: der Dehner läuft sich über das neue Material ein.
                let _ = rendere_deck(&mut d, 8_000);
                d.setze_keylock(false);
            }
            rendere_deck(&mut d, 600)
        };
        let kleinster = |v: &[f32]| v.iter().fold(f32::INFINITY, |m, x| m.min(*x));
        // Der Kontrollfall: Ohne Key-Lock blendet der Sprung — die Rampe beginnt bei 0 und das Maß sieht sie.
        let ohne = lauf(Fall::OhneKeylock, false);
        assert!(
            kleinster(&ohne[..BLENDE_FRAMES as usize]) < 0.05,
            "Kontrollfall: Ohne Key-Lock blendet der Sprung von der alten (stillen) Stelle: Kleinster Wert {}",
            kleinster(&ohne[..BLENDE_FRAMES as usize])
        );
        for fall in [Fall::SprungUnterKeylock, Fall::KeylockNachDemSprung] {
            let sauber = lauf(fall, false);
            assert!(
                kleinster(&sauber) > 0.5 - 1e-6 && sauber.iter().all(|x| (x - 0.5).abs() < 1e-6),
                "nach dem Verlassen des Key-Lock-Pfads spielt eine veraltete Blende: Kleinster Wert {} (verlangt durchgehend 0,5)",
                kleinster(&sauber)
            );
            let alt = lauf(fall, true);
            assert!(
                kleinster(&alt[..BLENDE_FRAMES as usize]) < 0.05,
                "der Mutant muss die veraltete Blende hörbar machen: Kleinster Wert {}",
                kleinster(&alt[..BLENDE_FRAMES as usize])
            );
        }
    }

    #[test]
    fn schleife_aus_laesst_den_track_weiterlaufen() {
        let mut d = deck_mit(sinus_track(48_000, 220.0, 48_000));
        d.play();
        d.setze_loop(10_000, 14_000);
        for _ in 0..5_000 {
            d.naechster_frame();
        }
        d.loop_aus();
        assert!(!d.loop_laeuft());
        for _ in 0..10_000 {
            d.naechster_frame();
        }
        assert!(d.position() > 14_000, "der Track muss weitergelaufen sein");
    }

    #[test]
    fn schleife_ohne_track_stuerzt_nicht_ab() {
        let mut d = Deck::neu(48_000.0);
        d.setze_loop(0, 1_000);
        assert!(!d.loop_laeuft(), "ohne Track gibt es keine Schleife");
    }

    #[test]
    fn play_am_ende_spult_zurueck() {
        let mut d = deck_mit(sinus_track(100, 440.0, 48_000));
        d.play();
        for _ in 0..500 {
            d.naechster_frame();
        }
        assert!(d.am_ende());
        d.play();
        assert!(!d.am_ende());
        assert_eq!(d.position(), 0);
    }

    #[test]
    fn suche_springt_und_klemmt() {
        let mut d = deck_mit(sinus_track(1000, 440.0, 48_000));
        d.suche(500);
        assert_eq!(d.position(), 500);
        d.suche(999_999);
        assert_eq!(d.position(), 1000, "hinter dem Ende wird geklemmt");
    }

    #[test]
    fn relativer_sprung_nimmt_die_jetzige_position_und_klemmt() {
        let mut d = deck_mit(sinus_track(1000, 440.0, 48_000));
        d.suche(500);

        d.springe_relativ(275);
        assert_eq!(d.position(), 775, "positiver Abstand gilt ab jetzt");

        d.springe_relativ(-900);
        assert_eq!(d.position(), 0, "vor dem Anfang wird geklemmt");

        d.springe_relativ(i64::MAX);
        assert_eq!(d.position(), 1000, "hinter dem Ende wird geklemmt");

        // Am natuerlich erreichten Ende liegt der interne Leser auf dem
        // letzten Frame, meldet aber die volle Laenge. Relativ gilt die
        // gemeldete, musikalisch erwartete Position.
        d.play();
        d.naechster_frame();
        assert!(d.am_ende());
        d.springe_relativ(-100);
        assert_eq!(d.position(), 900, "rueckwaerts gilt das gemeldete Ende");

        d.springe_relativ(i64::MIN);
        assert_eq!(d.position(), 0, "auch i64::MIN darf nicht unterlaufen");
    }

    #[test]
    fn stop_spult_zurueck_pause_nicht() {
        let mut d = deck_mit(sinus_track(48_000, 440.0, 48_000));
        d.play();
        for _ in 0..1000 {
            d.naechster_frame();
        }
        d.pause();
        assert_eq!(d.position(), 1000);
        d.stop();
        assert_eq!(d.position(), 0);
    }

    #[test]
    fn start_knackt_nicht() {
        let mut d = deck_mit(sinus_track(48_000, 100.0, 48_000));
        d.play();
        let mut vorher = 0.0f32;
        let mut groesster = 0.0f32;
        for _ in 0..48_000 {
            let (l, _) = d.naechster_frame();
            groesster = groesster.max((l - vorher).abs());
            vorher = l;
        }
        // Ein 100-Hz-Sinus bei Vollpegel springt von sich aus um
        // 2*pi*100/48000 = 0,0131 pro Sample.
        let natuerlich = std::f32::consts::TAU * 100.0 / GERAET;
        assert!(
            groesster <= natuerlich * 1.3 + 0.001,
            "Knack beim Start: {groesster:.5}, natürlich wären {natuerlich:.5}"
        );
    }

    #[test]
    fn lade_gibt_den_alten_track_zurueck() {
        let mut d = deck_mit(sinus_track(100, 440.0, 48_000));
        let alt = d.lade(sinus_track(200, 880.0, 48_000));
        assert!(alt.is_some(), "der alte Track muss zurückkommen");
        assert_eq!(d.frames(), 200);
    }

    #[test]
    fn langer_lauf_friert_nicht_ein() {
        // Der Grund für i64+f64 statt f32: bei 16,7 Mio Frames wäre bei f32
        // der Fortschritt kleiner als der Abstand zweier darstellbarer Zahlen.
        let mut d = Deck::neu(GERAET);
        let alt = d.lade(sinus_track(64, 440.0, 44_100));
        assert!(alt.is_none());
        d.play();
        d.pos = 20_000_000; // jenseits der f32-Auflösung
        d.am_ende = false;
        let vorher = d.pos;
        // Ein realistisch langer Track: 12 Stunden bei 44,1 kHz.
        for _ in 0..100 {
            d.weiter(44_100 * 3600 * 12);
        }
        assert!(
            d.pos > vorher,
            "Lesezeiger steht bei {} fest — das ist der f32-Fehler",
            d.pos
        );
    }

    // -- Key-Lock ----------------------------------------------------------

    /// Die Grundfrequenz über Nulldurchgänge — grob, aber unbestechlich.
    fn tonhoehe(v: &[f32], rate: f32) -> f32 {
        let mut durchgaenge = 0;
        for p in v.windows(2) {
            if (p[0] < 0.0) != (p[1] < 0.0) {
                durchgaenge += 1;
            }
        }
        durchgaenge as f32 * rate / (2.0 * v.len() as f32)
    }

    fn rendere_deck(d: &mut Deck, n: usize) -> Vec<f32> {
        (0..n).map(|_| d.naechster_frame().0).collect()
    }

    #[test]
    fn ohne_keylock_zieht_der_pitch_die_tonhoehe_mit() {
        // Der Ausgangszustand, gegen den Key-Lock sich beweisen muss.
        let mut d = deck_mit(sinus_track(48_000 * 4, 440.0, 48_000));
        d.setze_pitch(1.2);
        d.play();
        let v = rendere_deck(&mut d, 48_000);
        let f = tonhoehe(&v[4_800..], GERAET);
        assert!(
            (f - 528.0).abs() < 12.0,
            "440 Hz mal 1,2 sind 528 Hz, gemessen {f}"
        );
    }

    #[test]
    fn mit_keylock_bleibt_die_tonhoehe() {
        // Das ist der ganze Zweck: schneller, aber nicht hoeher.
        let mut d = deck_mit(sinus_track(48_000 * 8, 440.0, 48_000));
        d.setze_keylock(true);
        d.setze_pitch(1.2);
        d.play();
        let v = rendere_deck(&mut d, 48_000 * 2);
        // Der erste Block faehrt ueber die Fensterfunktion hoch - erst danach
        // messen.
        let f = tonhoehe(&v[24_000..], GERAET);
        assert!(
            (f - 440.0).abs() < 15.0,
            "mit Key-Lock muessen es 440 Hz bleiben, gemessen {f}"
        );
    }

    #[test]
    fn mit_keylock_laeuft_der_track_trotzdem_schneller() {
        // Die andere Haelfte der Aussage: Die Tonhoehe bleibt, das Tempo nicht.
        let mut ohne = deck_mit(sinus_track(48_000 * 8, 440.0, 48_000));
        let mut mit = deck_mit(sinus_track(48_000 * 8, 440.0, 48_000));
        mit.setze_keylock(true);
        for d in [&mut ohne, &mut mit] {
            d.setze_pitch(1.2);
            d.play();
        }
        let _ = rendere_deck(&mut ohne, 48_000);
        let _ = rendere_deck(&mut mit, 48_000);
        // Beide muessen nach einer Ausgabesekunde rund 1,2 s Track verbraucht
        // haben. Beim Key-Lock kommt der Vorlauf des Dehners dazu.
        let a = ohne.position() as i64;
        let b = mit.position() as i64;
        assert!(
            (a - 57_600).abs() < 2_000,
            "ohne Key-Lock: Position {a}, erwartet rund 57 600"
        );
        assert!(
            (b - a).abs() < 4_000,
            "mit Key-Lock: Position {b}, ohne {a} - das Tempo muss dasselbe sein"
        );
    }

    #[test]
    fn keylock_bei_pitch_eins_aendert_nichts_hoerbares() {
        // Wer Key-Lock einschaltet, ohne am Tempo zu drehen, darf keinen
        // Unterschied hoeren.
        let mut d = deck_mit(sinus_track(48_000 * 4, 440.0, 48_000));
        d.setze_keylock(true);
        d.play();
        let v = rendere_deck(&mut d, 48_000);
        let f = tonhoehe(&v[10_000..], GERAET);
        assert!((f - 440.0).abs() < 10.0, "Frequenz {f} statt 440");
        let leistung: f32 =
            v[10_000..].iter().map(|x| x * x).sum::<f32>() / (v.len() - 10_000) as f32;
        assert!(
            leistung > 0.3,
            "das Signal ist zu leise geworden: Leistung {leistung}"
        );
    }

    #[test]
    fn das_umschalten_setzt_den_dehner_zurueck() {
        // Sein Puffer haelt Frames von vorhin; die klaengen nach dem Wechsel
        // als kurzer Rueckfall.
        let mut d = deck_mit(sinus_track(48_000 * 4, 440.0, 48_000));
        d.setze_keylock(true);
        d.setze_pitch(1.2);
        d.play();
        let _ = rendere_deck(&mut d, 24_000);
        d.setze_keylock(false);
        assert!(!d.keylock);
        // Ohne Key-Lock zieht der Pitch die Tonhoehe wieder mit.
        let v = rendere_deck(&mut d, 24_000);
        let f = tonhoehe(&v[4_800..], GERAET);
        assert!(
            (f - 528.0).abs() < 15.0,
            "nach dem Ausschalten muessen es wieder 528 Hz sein, gemessen {f}"
        );
    }

    /// Wie viele Lesungen — Aufrufe des Wandlerkerns — jeder der nächsten `n` Ausgabeframes kostet.
    ///
    /// Zählt nur dort richtig, wo der Kern oder eine Bank gerufen wird: ungleiche Rate, nicht Durchreichen.
    /// Die Tests nehmen darum 44,1-kHz-Material (Zeilenpfad) oder 96-kHz-Material (gedehnt, aus der Bank)
    /// auf dem 48-kHz-Gerät.
    fn lesungen_je_frame(d: &mut Deck, n: usize) -> Vec<u32> {
        use crate::audio::dsp::{bank_rufe, bank_rufe_nullen, kern_rufe, kern_rufe_nullen};
        (0..n)
            .map(|_| {
                kern_rufe_nullen();
                bank_rufe_nullen();
                let _ = d.naechster_frame();
                kern_rufe() + bank_rufe()
            })
            .collect()
    }

    /// Der Anlauf des Dehners holt nur, was sein erster Block braucht.
    ///
    /// Nach `leere()` fragt der Dehner im ersten Ausgabeframe den ganzen Vorlauf auf einmal ab. Der
    /// erste Block wird nicht gesucht (`suche_anfang`: Soll, solange noch keiner gebaut ist) und
    /// braucht darum nur sein Fenster, 1024 Frames.
    #[test]
    fn der_key_lock_anlauf_holt_nur_das_fenster_des_ersten_blocks() {
        let mut d = deck_mit(sinus_track(300_000, 440.0, 44_100));
        d.setze_keylock(true);
        d.play();
        let je_frame = lesungen_je_frame(&mut d, 1_200);
        assert_eq!(
            je_frame[0], 1_024,
            "der erste Ausgabeframe holt den Vorlauf des ersten Blocks, nicht mehr"
        );
        // Kontrolle: Das Maß sieht auch die späteren Nachschübe — der Dehner holt bei Tempo 1,0
        // alle 512 Frames einen Analysesprung, in 1200 Frames also den Anlauf und zwei weitere.
        let nachschuebe = je_frame.iter().filter(|&&n| n > 0).count();
        assert!(
            (2..=4).contains(&nachschuebe),
            "in 1200 Frames kommen der Anlauf und zwei Analysesprünge, gezählt {nachschuebe}"
        );
        assert!(
            je_frame[1..].iter().all(|&n| n == 0 || n >= 512),
            "ein Nachschub ist ein ganzer Analysesprung, nicht ein einzelner Frame"
        );
        // Dass der Ton derselbe bleibt, Bit für Bit, belegt der Test im Dehner
        // (`der_erste_block_braucht_nur_sein_fenster_und_der_ton_bleibt_bitgleich`); hier steht, dass
        // das Deck nach dem Anlauf klingt.
        let klang = rendere_deck(&mut d, 4_000);
        assert!(
            klang.iter().fold(0.0f32, |m, x| m.max(x.abs())) > 0.5,
            "das Deck klingt nach dem Anlauf nicht"
        );
    }

    /// Die Lesungen je Ausgabeframe bleiben unter der Grenze — bei jedem Tempo des Decks, beim Anlauf, nach
    /// Tempowechseln mitten im Lauf und nach einem Sprung. Die Grenze (`KEYLOCK_LESEN_MAX`) ist so gesetzt, dass
    /// sie nie greift: Der größte legitime Bedarf ist ein Analysesprung bei Tempo 2,0 (1024) plus die
    /// Suchtoleranz (512), zusammen 1536.
    ///
    /// Wer `MAX_PITCH` hebt, fährt dieser Test das neue Tempo; greift der Deckel dort, steht `hier` genau auf der
    /// Grenze, und er fällt.
    #[test]
    fn die_lesungen_je_frame_bleiben_unter_der_grenze_und_die_grenze_ist_nicht_lose() {
        let mut groesster = 0u32;
        for rate in [44_100u32, 96_000] {
            for pitch in [MIN_PITCH, 0.75, 1.0, 1.25, 1.5, MAX_PITCH] {
                let mut d = deck_mit(sinus_track(600_000, 440.0, rate));
                d.setze_keylock(true);
                d.setze_pitch(pitch);
                d.play();
                let je_frame = lesungen_je_frame(&mut d, 20_000);
                let hier = je_frame.iter().copied().max().unwrap_or(0);
                assert!(
                    (hier as usize) < KEYLOCK_LESEN_MAX,
                    "{rate} Hz, Tempo {pitch}: {hier} Lesungen in einem Frame, der Deckel {KEYLOCK_LESEN_MAX} greift"
                );
                assert_eq!(d.keylock_deckel(), 0, "{rate} Hz, Tempo {pitch}");
                groesster = groesster.max(hier);
            }
        }
        // Tempowechsel mitten im Lauf und ein Sprung: Der Sollzeiger des Dehners rückt je Block um
        // `512 / s` vor, ein Wechsel auf 2,0 verlangt den größten Nachschub auf einmal.
        let mut d = deck_mit(sinus_track(600_000, 440.0, 44_100));
        d.setze_keylock(true);
        d.play();
        for (n, pitch) in [
            MIN_PITCH, MAX_PITCH, MIN_PITCH, 1.5, MAX_PITCH, 1.0, MAX_PITCH,
        ]
        .into_iter()
        .enumerate()
        {
            d.setze_pitch(pitch);
            if n == 4 {
                d.suche(300_000);
            }
            let je_frame = lesungen_je_frame(&mut d, 4_000);
            let hier = je_frame.iter().copied().max().unwrap_or(0);
            assert!(
                (hier as usize) < KEYLOCK_LESEN_MAX,
                "Wechsel auf {pitch}: {hier} Lesungen in einem Frame, der Deckel {KEYLOCK_LESEN_MAX} greift"
            );
            groesster = groesster.max(hier);
        }
        assert_eq!(d.keylock_deckel(), 0, "der Deckel hat nie gegriffen");
        assert!(
            (groesster as usize) > KEYLOCK_LESEN_MAX / 2,
            "die Grenze {KEYLOCK_LESEN_MAX} ist lose: gemessen höchstens {groesster}"
        );
    }

    /// Greift die Grenze, bleibt der Rest für den nächsten Frame, und der eine Frame gibt Stille aus;
    /// `keylock_deckel` zählt ihn, und die Telemetrie bekommt den Stand (`callback.rs`). Die Kontrolle
    /// steht im Test darüber: bei jedem Tempo bis `MAX_PITCH` bleibt er null.
    #[test]
    fn greift_der_key_lock_deckel_zaehlt_er_den_stillen_frame() {
        let mut d = deck_mit(sinus_track(600_000, 440.0, 44_100));
        d.setze_keylock(true);
        d.play();
        // Außerhalb des Bereichs des Decks: der Dehner allein, geklemmt auf `S_MIN`.
        d.wsola.setze_dehnung(0.1);
        assert!(
            bedarf_je_block_max(4.0) >= KEYLOCK_LESEN_MAX,
            "die Voraussetzung des Tests: Tempo 4 verlangt mehr als der Deckel"
        );
        assert_eq!(d.keylock_deckel(), 0);
        let v = rendere_deck(&mut d, 6_000);
        assert!(
            d.keylock_deckel() >= 1,
            "der Deckel hat gegriffen, aber nichts gezählt (Spitze {})",
            v.iter().fold(0.0f32, |m, x| m.max(x.abs()))
        );
    }

    /// Der Anlauf allokiert nicht: Start aus der Ruhe mit Key-Lock, Pause, Sprung, noch ein
    /// Start — jedes Mal füllt der Dehner seinen Vorlauf im Callback. Kontrolle: Der Bau allokiert.
    #[test]
    fn der_key_lock_anlauf_allokiert_nicht() {
        use crate::haufenzaehler;
        for rate in [44_100u32, 48_000, 96_000] {
            let mut d = deck_mit(sinus_track(400_000, 440.0, rate));
            d.setze_keylock(true);
            haufenzaehler::nullen();
            let mut summe = 0.0f32;
            for runde in 0u32..3 {
                d.play();
                for _ in 0..6_000 {
                    let (l, r) = d.naechster_frame();
                    summe += l + r;
                }
                d.pause();
                for _ in 0..4_000 {
                    let (l, r) = d.naechster_frame();
                    summe += l + r;
                }
                d.suche(100_000 * u64::from(runde + 1));
                d.setze_pitch(1.0 + 0.1 * f64::from(runde));
            }
            std::hint::black_box(summe);
            assert_eq!(
                (haufenzaehler::rufe(), haufenzaehler::freigegeben()),
                (0, 0),
                "Rate {rate}: Der Key-Lock-Anlauf hat den Haufen berührt"
            );
        }
        haufenzaehler::nullen();
        let _ = Deck::neu(GERAET);
        assert!(
            haufenzaehler::rufe() > 0,
            "das Messgerät sieht den Bau nicht"
        );
    }

    /// Gleiche Rate und Tempo 1,0 reichen bitgleich durch — und rechnen keinen Kern. Eine ganze
    /// Stelle gibt das Frame selbst; mit einem Bruchteil (der Pitch kehrt zurück, `frac` bleibt) oder
    /// einem anderen Schritt rechnet der Kern. Der Zähler ist der Beleg, dass der Test den
    /// Unterschied sieht.
    #[test]
    fn gleiche_rate_und_tempo_eins_reichen_bitgleich_durch_und_rechnen_keinen_kern() {
        use crate::audio::dsp::{kern_rufe, kern_rufe_nullen};
        let t = sinus_track(2_000, 440.0, 48_000);
        let quelle = DeckQuelle::Resident(Arc::clone(&t));
        let mut kopf = Lesekopf::mit_kern(kern_fuer(Stufe::Echtzeit), DECK_SKALA_MIN);
        kern_rufe_nullen();
        for pos in [0i64, 1, 500, 1_999, 2_500] {
            let ist = Deck::lies_kopf(Some(&quelle), &mut kopf, 1.0, 1.0, None, (pos, 0.0), None);
            let soll = quelle.frame(pos);
            assert_eq!(
                ist.map(|(l, r)| (l.to_bits(), r.to_bits())),
                soll.map(|(l, r)| (l.to_bits(), r.to_bits())),
                "Stelle {pos}"
            );
        }
        assert_eq!(kern_rufe(), 0, "Durchreichen rechnet keinen Kern");
        // Kontrolle: ein Bruchteil oder ein anderer Schritt rechnet ihn.
        let _ = Deck::lies_kopf(Some(&quelle), &mut kopf, 1.0, 1.0, None, (500, 0.25), None);
        assert_eq!(kern_rufe(), 1, "ein Bruchteil rechnet den Kern");
        let _ = Deck::lies_kopf(
            Some(&quelle),
            &mut kopf,
            0.91875,
            1.0,
            None,
            (500, 0.0),
            None,
        );
        assert_eq!(
            kern_rufe(),
            2,
            "ein anderer Schritt rechnet den Kern, auch an einer ganzen Stelle"
        );
    }

    /// Die Skala folgt Schritt, Pitch und Key-Lock.
    #[test]
    fn die_skala_folgt_schritt_pitch_und_keylock() {
        let grenze = schwelle(48_000, HOERBAND_HZ);
        // 48 → 48, Tempo 1,0: ungedehnt.
        let mut d = deck_mit(sinus_track(1_000, 440.0, 48_000));
        assert_eq!(d.skala, 1.0);
        // Varispeed bis zur Schwelle: ungedehnt; darüber `schwelle / Schritt`.
        d.setze_pitch(1.1);
        assert_eq!(d.skala, 1.0, "1,1 liegt unter der Schwelle {grenze}");
        d.setze_pitch(1.5);
        assert!(
            (d.skala - grenze / 1.5).abs() < 1e-12,
            "Skala {} statt {}",
            d.skala,
            grenze / 1.5
        );
        // Key-Lock: Der Leser liest nur mit der Umrechnung — ungedehnt.
        d.setze_keylock(true);
        assert_eq!(d.skala, 1.0);
        // 96 → 48, Tempo 1,0: ein reiner Ratenwandler, die volle Dehnung.
        let mut e = deck_mit(sinus_track(1_000, 440.0, 96_000));
        assert!((e.skala - 0.5).abs() < 1e-12, "Skala {}", e.skala);
        // Varispeed 1,1: die 20-kHz-Regel, nicht die volle Dehnung 1 / 2,2.
        e.setze_pitch(1.1);
        assert!(
            (e.skala - grenze / 2.2).abs() < 1e-12,
            "Skala {} statt {}",
            e.skala,
            grenze / 2.2
        );
        // Key-Lock: wieder der reine Ratenwandler.
        e.setze_keylock(true);
        assert!((e.skala - 0.5).abs() < 1e-12, "Skala {}", e.skala);
        // 44,1 → 48: ungedehnt.
        let f = deck_mit(sinus_track(1_000, 440.0, 44_100));
        assert_eq!(f.skala, 1.0);
    }

    // ── Die Bank im Deck

    /// Ein Mehrton-Track (Töne im Durchlass jeder Stufe, die ein Test fährt), Stereo mit leicht verschiedenen
    /// Kanälen: Rechts ist links mit 0,8 und um einen Frame versetzt — so unterscheidet der Vergleich auch die
    /// Kanäle.
    fn mehrton_track(frames: usize, rate: u32, toene_hz: &[f64]) -> GeteilterTrack {
        let wert = |i: i64| -> f32 {
            let t = i as f64 / f64::from(rate);
            (toene_hz
                .iter()
                .map(|hz| 0.6 / toene_hz.len() as f64 * (std::f64::consts::TAU * hz * t).sin())
                .sum::<f64>()) as f32
        };
        let daten: Vec<(f32, f32)> = (0..frames as i64)
            .map(|i| (wert(i), 0.8 * wert(i - 1)))
            .collect();
        track(&daten, rate)
    }

    /// Das größte `|a − b|` zweier gleich langer Läufe.
    fn groesste_abweichung(a: &[f32], b: &[f32]) -> f32 {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
    }

    /// Das Deck wählt seine Bank mit der Skala — und fällt sonst auf den Gather-Pfad zurück. Ungedehnt (Skala
    /// 1: gleiche Rate, 44,1 → 48 kHz, Varispeed bis zur Schwelle) gibt es keine Bank. Der Ratenwandler (Tempo
    /// 1,0, Key-Lock) nimmt nur eine Stufe auf den Punkt (1 %): 96 → 48 (0,5), 88,2 → 48 (0,5442, nicht auf der
    /// Leiter) und 48 → 44,1 kHz (0,91875).
    #[test]
    fn das_deck_waehlt_seine_bank_mit_der_skala_und_faellt_sonst_auf_den_gather_pfad_zurueck() {
        // Ungedehnt: keine Bank.
        for rate in [48_000u32, 44_100] {
            let d = deck_mit(sinus_track(1_000, 440.0, rate));
            assert!(d.bank.is_none(), "{rate} Hz: Skala {}", d.skala);
        }
        // 96 → 48 kHz, Tempo 1,0: die Stufe der Leiter, genau; das Fenster ist das der Bank.
        let mut d = deck_mit(sinus_track(1_000, 440.0, 96_000));
        let b = d.bank.expect("96 → 48 kHz hat eine Bank");
        assert!((b.skala() - 0.5).abs() < 1e-9, "Stufe {}", b.skala());
        assert_eq!(d.fenster_halb(), 120, "das Fenster der Bank (⌈60 / 0,5⌉)");
        // Key-Lock: wieder der reine Ratenwandler, dieselbe Bank.
        d.setze_keylock(true);
        assert!((d.bank.expect("Key-Lock").skala() - 0.5).abs() < 1e-9);
        d.setze_keylock(false);
        // Varispeed 1,1 (Skala 0,5303): die Stufe darunter, höchstens 5 % entfernt.
        d.setze_pitch(1.1);
        let b = d.bank.expect("Varispeed 1,1 hat eine Bank");
        assert!(
            b.skala() <= d.skala && b.skala() >= d.skala * (1.0 - TOLERANZ_VARISPEED),
            "Stufe {} für Skala {}",
            b.skala(),
            d.skala
        );
        // Zurück auf Tempo 1,0: wieder die exakte Stufe.
        d.setze_pitch(1.0);
        assert!((d.bank.expect("Tempo 1,0").skala() - 0.5).abs() < 1e-9);
        let e = deck_mit(sinus_track(1_000, 440.0, 88_200));
        let b = e.bank.expect("88,2 → 48 kHz hat eine Bank");
        assert!(
            (b.skala() - 48_000.0 / 88_200.0).abs() < 1e-9,
            "{}",
            b.skala()
        );
        // 48 → 44,1 kHz auf einem 44,1-kHz-Gerät.
        let mut h = Deck::neu(44_100.0);
        assert!(h.lade(sinus_track(1_000, 440.0, 48_000)).is_none());
        assert!((h.bank.expect("48 → 44,1 kHz").skala() - 0.918_75).abs() < 1e-9);
        // 64 → 48 kHz (Skala 0,75): keine Stufe innerhalb 1 %.
        let g = deck_mit(sinus_track(1_000, 440.0, 64_000));
        assert!(g.skala < 1.0 && g.bank.is_none(), "Skala {}", g.skala);
        // Varispeed 1,3 bei 48 kHz (Skala 0,8974): die Stufe darunter; unter der Schwelle (1,1) keine Bank.
        let mut v = deck_mit(sinus_track(1_000, 440.0, 48_000));
        v.setze_pitch(1.3);
        let b = v.bank.expect("Varispeed 1,3 hat eine Bank");
        assert!(b.skala() <= v.skala && b.skala() >= v.skala * (1.0 - TOLERANZ_VARISPEED));
        v.setze_pitch(1.1);
        assert!(
            v.bank.is_none(),
            "unter der Schwelle rechnet der Zeilenpfad"
        );
        // Ein Track mit einer anderen Rate nimmt die Bank mit der Skala mit: laden ändert den Schritt.
        let mut w = deck_mit(sinus_track(1_000, 440.0, 48_000));
        assert!(w.bank.is_none());
        assert!(w.lade(sinus_track(1_000, 440.0, 192_000)).is_some());
        assert!(
            (w.bank.expect("192 → 48 kHz").skala() - 0.25).abs() < 1e-9,
            "vier zu eins: die kleinste Stufe"
        );
    }

    /// Die Bank klingt wie der Gather-Pfad: dasselbe Deck mit und ohne Bank, drei Töne im Durchlass (3, 7, 11 kHz)
    /// und einer nahe der Kante des Nutzbands (19 kHz).
    ///
    /// * Am Ratenwandler (96 → 48 kHz, 88,2 → 48 kHz, 48 → 44,1 kHz) hat die Tabelle die exakte Stufe: Der
    ///   einzige Unterschied ist der Fehler der Zeileninterpolation, größte Abweichung unter 3e-5 bei einer Spitze von
    ///   0,6.
    /// * Im Varispeed (96 kHz mit Pitch 1,1) liegt die Stufe unter der Skala (0,5221 für 0,5303, −1,5 %): Der Tiefpass
    ///   hat einen etwas tieferen Rand, und beide Kaiser-Kerne haben im Durchlass eine Welligkeit von ±0,0002 dB,
    ///   deren Muster sich unterscheidet — am Ton nahe der Kante (19 kHz) ergibt das 6,7e-5 (−79 dB gegen die Spitze).
    #[test]
    fn die_bank_klingt_wie_der_gather_pfad() {
        use crate::audio::dsp::bank_tabelle;
        /// Welche Rechnung das Deck nimmt.
        #[derive(Clone, Copy)]
        enum Weg {
            Tabelle,
            Gather,
            Exakt,
        }
        let toene = [3_000.0, 7_000.0, 11_000.0, 19_000.0];
        let lauf = |rate: u32, geraet: f32, pitch: f64, weg: Weg| -> Vec<f32> {
            let mut d = Deck::neu(geraet);
            let _ = d.lade(mehrton_track(60_000, rate, &toene));
            d.setze_pitch(pitch);
            match weg {
                Weg::Tabelle => {}
                Weg::Gather => d.bank = None,
                Weg::Exakt => {
                    let exakt = Bank::neu(&kern_fuer(Stufe::Echtzeit), d.skala);
                    d.bank = Some(Box::leak(Box::new(exakt)));
                }
            }
            d.play();
            rendere_deck(&mut d, 8_000)
        };
        for (rate, geraet) in [
            (96_000u32, 48_000.0f32),
            (88_200, 48_000.0),
            (48_000, 44_100.0),
        ] {
            let mit = lauf(rate, geraet, 1.0, Weg::Tabelle);
            let ohne = lauf(rate, geraet, 1.0, Weg::Gather);
            let spitze = mit.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(spitze > 0.3, "{rate} Hz: es klingt nichts ({spitze})");
            let d = groesste_abweichung(&mit, &ohne);
            assert!(
                d < 3e-5,
                "{rate} → {geraet} Hz: Bank und Gather weichen um {d:.2e} ab"
            );
        }
        // Varispeed: die Stufe unter der Skala. Erst die Ursache trennen, dann die Grenze.
        let gather = lauf(96_000, 48_000.0, 1.1, Weg::Gather);
        let nur_interpolation =
            groesste_abweichung(&lauf(96_000, 48_000.0, 1.1, Weg::Exakt), &gather);
        let mit_stufe = groesste_abweichung(&lauf(96_000, 48_000.0, 1.1, Weg::Tabelle), &gather);
        eprintln!(
            "Varispeed 96 → 48 kHz, Pitch 1,1: Abweichung der Bank vom Gather-Pfad {nur_interpolation:.2e} auf den Punkt, {mit_stufe:.2e} mit der Stufe"
        );
        assert!(
            nur_interpolation < 3e-5,
            "auf den Punkt der Skala bleibt nur die Interpolation: {nur_interpolation:.2e}"
        );
        assert!(
            mit_stufe < 1.5e-4,
            "mit der Stufe unter der Skala: {mit_stufe:.2e}"
        );
        // Kontrolle: eine Bank mit zu kleiner Skala (0,25) dämpft den 19-kHz-Ton am 96-kHz-Deck.
        let richtig = lauf(96_000, 48_000.0, 1.0, Weg::Tabelle);
        let mut d = Deck::neu(48_000.0);
        let _ = d.lade(mehrton_track(60_000, 96_000, &toene));
        d.bank = bank_tabelle().waehle(0.25, 0.0);
        d.play();
        let falsch = rendere_deck(&mut d, 8_000);
        assert!(
            groesste_abweichung(&richtig, &falsch) > 1e-2,
            "mit der falschen Bank klingt es gleich: das Maß sähe keinen Fehler"
        );
    }

    /// Ein gleitender Pitch wechselt die Bank ohne Klick: Das Tempo gleitet von 1,12 über die Schwelle
    /// (1,1667: Zeilenpfad → Bank) bis 1,9; die Skala wechselt mehrfach die Stufe. Dasselbe Deck ohne Bank (nach
    /// jeder Änderung auf den Gather-Pfad gestellt) rechnet die stetige Skala; die Ausgaben weichen um weniger
    /// als 3e-5 ab — ein Wechsel der Stufe ändert den Tiefpass nur dort, wo kein Signal liegt (Töne bei 3, 5 und
    /// 9 kHz liegen im Durchlass jeder gewählten Stufe).
    #[test]
    fn ein_gleitender_pitch_wechselt_die_bank_ohne_klick() {
        let toene = [3_000.0, 5_000.0, 9_000.0];
        let lauf = |mit_bank: bool| -> (Vec<f32>, usize) {
            let mut d = deck_mit(mehrton_track(80_000, 48_000, &toene));
            d.play();
            let mut aus = Vec::new();
            let mut letzte: Option<&'static Bank> = None;
            let mut wechsel = 0usize;
            for schritt in 0..780u32 {
                d.setze_pitch(1.12 + f64::from(schritt) * 0.001);
                if !mit_bank {
                    d.bank = None;
                }
                if let (Some(a), Some(b)) = (d.bank, letzte)
                    && !std::ptr::eq(a, b)
                {
                    wechsel += 1;
                }
                if d.bank.is_some() {
                    letzte = d.bank;
                }
                aus.extend(rendere_deck(&mut d, 32));
            }
            (aus, wechsel)
        };
        let (mit, wechsel) = lauf(true);
        let (ohne, _) = lauf(false);
        assert!(
            wechsel >= 3,
            "der Test muss die Stufe wechseln (gezählt {wechsel})"
        );
        let spitze = mit.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(spitze > 0.3, "es klingt nichts ({spitze})");
        let d = groesste_abweichung(&mit, &ohne);
        assert!(d < 3e-5, "Bank und Gather weichen im Gleiten um {d:.2e} ab");
    }

    /// Was der Stufenwechsel der Bank an einem Ton nahe dem Rand des Durchlasses anrichtet.
    /// `ein_gleitender_pitch_wechselt_die_bank_ohne_klick` prüft nur mit Tönen bei 3, 5 und 9 kHz — weit im
    /// Durchlass jeder Stufe. Der Wechsel tauscht den Koeffizientensatz ungerampt von einem Frame zum nächsten;
    /// der Rand des Tiefpasses springt dabei um bis zu 4,4 % (der Schritt der Leiter). Ein Ton am Rand sieht den
    /// Unterschied der beiden Durchlasskurven als Sprung.
    #[test]
    #[ignore = "Nur messen: Sprung beim Stufenwechsel der Bank bei Quelltönen um den Rand der Deck-Stufe, mit --ignored --nocapture"]
    fn messlauf_stufenwechsel_der_bank_bei_hohen_toenen() {
        const PITCH: f64 = 1.3;
        let tabelle = bank_tabelle();
        // Die Stufe, die das Deck bei diesem Tempo wählt.
        let mut vorlage = deck_mit(mehrton_track(1_000, 48_000, &[1_000.0]));
        vorlage.setze_pitch(PITCH);
        let a = vorlage.bank.expect("Tempo 1,3 hat eine Bank");
        let b = tabelle
            .banken()
            .iter()
            .find(|k| k.skala() < a.skala() - 1e-9)
            .expect("es gibt eine nächst kleinere Stufe");
        eprintln!(
            "Stufe A (die des Decks) {:.4} (Rand {:.0} Hz), Stufe B {:.4} (Rand {:.0} Hz), Skala des Decks {:.4} \
             (20-kHz-Regel: {:.4}; ein Ratenwandler rechnete {:.4})",
            a.skala(),
            a.skala() * 24_000.0,
            b.skala(),
            b.skala() * 24_000.0,
            vorlage.skala,
            1.1667 / PITCH,
            1.0 / PITCH
        );
        for quell_hz in [17_000.0, 18_000.0, 19_000.0, 20_000.0, 21_000.0, 22_000.0] {
            let aus_hz = quell_hz * PITCH;
            let lauf = |wechseln: bool| -> Vec<f32> {
                let mut d = deck_mit(mehrton_track(60_000, 48_000, &[quell_hz]));
                d.setze_pitch(PITCH);
                d.bank = Some(a);
                d.play();
                let mut aus = rendere_deck(&mut d, 3_000);
                if wechseln {
                    d.bank = Some(b);
                }
                aus.extend(rendere_deck(&mut d, 600));
                aus
            };
            let ohne = lauf(false);
            let mit = lauf(true);
            let vor = groesste_abweichung(&mit[..3_000], &ohne[..3_000]);
            let spitze = ohne[3_000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let sprung = groesste_abweichung(&mit[3_000..], &ohne[3_000..]);
            eprintln!(
                "{quell_hz:>7.0} Hz in der Quelle ({aus_hz:.0} Hz am Ausgang): Spitze mit A {spitze:.4}, größte Differenz nach dem Wechsel {sprung:.4} \
                 ({:.1} dB gegen 0,6); vor dem Wechsel {vor:.1e}",
                20.0 * f64::from(sprung / 0.6).max(1e-12).log10()
            );
            assert!(vor == 0.0, "vor dem Wechsel laufen beide Läufe gleich");
        }
    }

    /// Quelle 192 kHz, Gerät 48 kHz, Pitch 2,0 gewünscht ([`MAX_PITCH`], kein Key-Lock): Der Leseschritt wäre 8, die
    /// 20-kHz-Regel verlangte die Skala `1,1667 / 8 = 0,1458`, Bank und Lesekopf klemmen aber auf [`DECK_SKALA_MIN`]
    /// (0,25). Ein Ton von 15 kHz in der Quelle liegt bei Skala 0,25 im Durchlass (Rand 0,25 · 96 kHz = 24 kHz),
    /// wird mit dem Pitch auf 30 kHz gedehnt und faltet auf 18 kHz zurück. Darum begrenzt
    /// `Deck::aktualisiere_schritt` den wirksamen Pitch auf [`pitch_grenze`] (7/6 ≈ 1,167): Der Ton klingt bei 17,5
    /// kHz (legitim, kein Alias), und bei 18 kHz liegt nichts.
    #[test]
    fn der_wirksame_pitch_endet_an_der_filtergrenze_und_der_alias_bleibt_aus() {
        // Der Pegel einer Frequenz im Ausgang (dB gegen 0,6) und der wirksame Pitch des Decks.
        let messe = |rate: u32, pitch: f64, ohne_grenze: bool, quell_hz: f64, aus_hz: f64| {
            let mut d = deck_mit(mehrton_track(140_000, rate, &[quell_hz]));
            d.pitch_ohne_grenze = ohne_grenze;
            d.setze_pitch(pitch);
            let (gewuenscht, wirksam) = (d.pitch(), d.pitch_wirksam());
            d.play();
            let _ = rendere_deck(&mut d, 4_800);
            let v = rendere_deck(&mut d, 9_600);
            let (mut s, mut c) = (0.0f64, 0.0f64);
            for (i, x) in v.iter().enumerate() {
                let w = std::f64::consts::TAU * aus_hz / f64::from(GERAET) * i as f64;
                s += f64::from(*x) * w.sin();
                c += f64::from(*x) * w.cos();
            }
            let amplitude = 2.0 * (s * s + c * c).sqrt() / v.len() as f64;
            (
                20.0 * (amplitude / 0.6).max(1e-12).log10(),
                gewuenscht,
                wirksam,
            )
        };
        let grenze =
            pitch_grenze(192_000, GERAET, false).expect("192 kHz an 48 kHz hat eine Grenze");
        assert!(
            (grenze - 7.0 / 6.0).abs() < 1e-9,
            "die Grenze für 192 kHz an 48 kHz ist 7/6, gerechnet {grenze}"
        );

        let (kontrolle_db, gewuenscht, wirksam) =
            messe(192_000, MAX_PITCH, false, 4_800.0, 5_600.0);
        let (quellton_db, _, _) = messe(192_000, MAX_PITCH, false, 15_000.0, 17_500.0);
        let (alias_db, _, _) = messe(192_000, MAX_PITCH, false, 15_000.0, 18_000.0);
        eprintln!(
            "gewünscht {gewuenscht}, wirksam {wirksam:.4}; Kontrollton 4,8 kHz -> 5,6 kHz: {kontrolle_db:.2} dB; \
             Quellton 15 kHz -> 17,5 kHz: {quellton_db:.2} dB; Alias bei 18 kHz: {alias_db:.1} dB"
        );
        assert_eq!(
            gewuenscht, MAX_PITCH,
            "der gewünschte Pitch bleibt, wie er war"
        );
        assert!(
            wirksam <= grenze + 1e-12 && wirksam > 1.1,
            "der wirksame Pitch endet an der Grenze: {wirksam} (Grenze {grenze})"
        );
        assert!(
            kontrolle_db.abs() < 0.5,
            "der Durchlass-Kontrollton ist nicht erhalten ({kontrolle_db:.2} dB): das Maß taugt nicht"
        );
        assert!(
            quellton_db.abs() < 0.5,
            "der Quellton von 15 kHz klingt nicht an seinem Platz bei 17,5 kHz ({quellton_db:.2} dB)"
        );
        assert!(
            alias_db < -60.0,
            "Der Alias bei 18 kHz liegt bei {alias_db:.1} dB (verlangt unter -60 dB)"
        );

        let (alias_ohne_db, _, wirksam_ohne) = messe(192_000, MAX_PITCH, true, 15_000.0, 18_000.0);
        eprintln!(
            "Mutant ohne Grenze: wirksam {wirksam_ohne}, Alias bei 18 kHz {alias_ohne_db:.1} dB"
        );
        assert_eq!(
            wirksam_ohne, MAX_PITCH,
            "der Mutant spielt den gewünschten Pitch"
        );
        assert!(
            alias_ohne_db > -6.0,
            "der Mutant (ohne Grenze) muss den Alias zurückbringen, gemessen {alias_ohne_db:.1} dB"
        );

        // Kontrolle 1: 96 kHz bei Pitch 1,5 bleibt unbegrenzt, und der Ton klingt bei 15 kHz.
        assert_eq!(pitch_grenze(96_000, GERAET, false), None);
        let (ton_db, gewuenscht, wirksam) = messe(96_000, 1.5, false, 10_000.0, 15_000.0);
        assert_eq!(
            (gewuenscht, wirksam),
            (1.5, 1.5),
            "bei 96 kHz greift keine Grenze"
        );
        assert!(
            ton_db.abs() < 0.5,
            "96 kHz bei Pitch 1,5 klingt unverändert: {ton_db:.2} dB"
        );

        // Kontrolle 2: Mit Key-Lock gibt es keine Grenze (der Schritt ist nur die Rate).
        assert_eq!(pitch_grenze(192_000, GERAET, true), None);
        let mut d = deck_mit(mehrton_track(10_000, 192_000, &[1_000.0]));
        d.setze_keylock(true);
        d.setze_pitch(MAX_PITCH);
        assert_eq!(
            d.pitch_wirksam(),
            MAX_PITCH,
            "mit Key-Lock gilt der gewünschte Pitch"
        );
        assert_eq!(
            d.step, 4.0,
            "mit Key-Lock ist der Schritt nur die Rate: 192 / 48"
        );
        // Und beim Ausschalten greift sie wieder (dieselbe Stelle, jeder Eingang).
        d.setze_keylock(false);
        assert!(d.pitch_wirksam() <= grenze + 1e-12);
    }

    /// Die Grenze folgt Quelle, Gerät und Key-Lock: die Zahlen der Rechnung für die Standardraten, an
    /// einer Stelle gehalten — der Statusbericht und das Deck rufen dieselbe Funktion.
    #[test]
    fn die_pitch_grenze_folgt_quellrate_geraet_und_keylock() {
        let g = |quelle: u32, geraet: f32, keylock: bool| pitch_grenze(quelle, geraet, keylock);
        for rate in [22_050, 44_100, 48_000, 88_200, 96_000] {
            assert_eq!(g(rate, 48_000.0, false), None, "{rate} Hz");
        }
        let hoch = g(176_400, 48_000.0, false).expect("176,4 kHz");
        assert!((hoch - 1.2698).abs() < 5e-4, "176,4 kHz: {hoch}");
        let hi = g(192_000, 48_000.0, false).expect("192 kHz");
        assert!((hi - 7.0 / 6.0).abs() < 1e-9, "192 kHz: {hi}");
        // Je höher die Rate, desto enger die Grenze; mit Key-Lock gibt es keine; ohne Rate keine.
        assert!(hi < hoch);
        assert_eq!(g(192_000, 48_000.0, true), None);
        assert_eq!(g(0, 48_000.0, false), None);
        assert_eq!(g(192_000, 0.0, false), None);
        assert_eq!(g(192_000, f32::NAN, false), None);
        // Ein 44,1-kHz-Gerät hat weniger Platz (die Schwelle der 20-kHz-Regel liegt tiefer): 192 kHz geht kaum
        // über das Original; und die Grenze fällt nie unter 1,0 — das Original bleibt erlaubt.
        let eng = g(192_000, 44_100.0, false).expect("192 kHz an 44,1 kHz");
        assert!((1.0..1.01).contains(&eng), "192 kHz an 44,1 kHz: {eng}");
        let darueber = g(384_000, 48_000.0, false).expect("384 kHz");
        assert_eq!(darueber, 1.0, "über dem Vertrag: höchstens das Original");
    }

    /// Ein Deck an der Grenze steht auf dem Draht mit seinem Wunsch, und der Wunsch bleibt: `pitch()` ist der
    /// gewünschte Pitch (die Telemetrie und der Sync sehen ihn), `pitch_wirksam()` der klingende; beim Wechsel der
    /// Quelle rechnet das Deck die Grenze neu — eine 96-kHz-Quelle hebt sie auf.
    #[test]
    fn der_gewuenschte_pitch_bleibt_wenn_die_grenze_greift_und_die_quelle_bestimmt_sie() {
        let mut d = deck_mit(sinus_track(10_000, 440.0, 192_000));
        d.setze_pitch(1.5);
        assert_eq!(d.pitch(), 1.5);
        assert!((d.pitch_wirksam() - 7.0 / 6.0).abs() < 1e-9);
        // Eine andere Quelle: Die Grenze fällt, der Wunsch klingt.
        let alt = d.lade(sinus_track(10_000, 440.0, 96_000));
        assert!(alt.is_some());
        assert_eq!(
            d.pitch(),
            1.5,
            "der Tempofaktor bleibt beim Trackwechsel stehen"
        );
        assert_eq!(d.pitch_wirksam(), 1.5);
        // Und zurück: Die Grenze greift wieder.
        let _alt = d.lade(sinus_track(10_000, 440.0, 192_000));
        assert!((d.pitch_wirksam() - 7.0 / 6.0).abs() < 1e-9);
        // Ein Wunsch unter der Grenze klingt, wie er ist.
        d.setze_pitch(1.1);
        assert_eq!(d.pitch_wirksam(), 1.1);
    }

    /// Das Deck allokiert im Lauf nicht: Ring, Koeffizienten und Kern entstehen beim Bau. Gelesen wird
    /// über einen Sprung mit Blende (Kopftausch), Varispeed im Zeilenpfad, gedehnt (96 → 48 kHz, Pitch
    /// über der Schwelle), zurück auf Tempo 1,0, mit Key-Lock und in einer Schleife. Kontrolle: der Bau
    /// selbst allokiert.
    #[test]
    fn das_deck_allokiert_im_lauf_nicht_auch_nicht_ueber_sprung_blende_pitch_und_keylock() {
        use crate::haufenzaehler;
        for rate in [44_100u32, 96_000] {
            let mut d = deck_mit(sinus_track(300_000, 440.0, rate));
            // Bei 96 kHz rechnet das Deck aus der Bank — der Zähler belegt, dass der Test den Weg fährt.
            assert_eq!(d.bank.is_some(), rate == 96_000, "Rate {rate}");
            d.play();
            // Der Anlauf: Ring gefüllt, Hülle oben.
            for _ in 0..2_000 {
                let _ = d.naechster_frame();
            }
            haufenzaehler::nullen();
            let mut summe = 0.0f32;
            for n in 0..60_000 {
                match n {
                    5_000 => d.suche(150_000),
                    15_000 => d.setze_pitch(1.05),
                    25_000 => d.setze_pitch(1.4),
                    35_000 => d.setze_pitch(1.0),
                    40_000 => d.setze_keylock(true),
                    45_000 => d.setze_keylock(false),
                    50_000 => d.setze_loop(10_000, 20_000),
                    55_000 => d.loop_aus(),
                    _ => {}
                }
                let (l, r) = d.naechster_frame();
                summe += l + r;
            }
            std::hint::black_box(summe);
            assert_eq!(
                (haufenzaehler::rufe(), haufenzaehler::freigegeben()),
                (0, 0),
                "Rate {rate}: Das Deck hat im Lauf den Haufen berührt"
            );
            // Und die Pfadwechsel unter Key-Lock: ein Sprung im Lauf (er leert den Dehner), Pause, ein Sprung im
            // Ausklang, Play im Ausklang (die Halte-Blende), Umschalten im Lauf in beide Richtungen, das Ende der Quelle und
            // der Neustart danach. Keiner davon darf den Haufen berühren.
            haufenzaehler::nullen();
            d.setze_keylock(true);
            let mut summe = 0.0f32;
            for n in 0..40_000 {
                match n {
                    3_000 => d.suche(200_000),
                    6_000 => d.pause(),
                    6_100 => d.suche(100_000),
                    6_300 => d.play(),
                    10_000 => d.setze_keylock(false),
                    12_000 => d.setze_keylock(true),
                    14_000 => d.suche(290_000),
                    30_000 => d.play(),
                    _ => {}
                }
                let (l, r) = d.naechster_frame();
                summe += l + r;
            }
            std::hint::black_box(summe);
            assert_eq!(
                (haufenzaehler::rufe(), haufenzaehler::freigegeben()),
                (0, 0),
                "Rate {rate}: Ein Pfadwechsel unter Key-Lock hat den Haufen berührt"
            );
        }
        haufenzaehler::nullen();
        let _ = Deck::neu(GERAET);
        assert!(
            haufenzaehler::rufe() > 0,
            "das Messgerät sieht den Bau nicht"
        );
    }

    /// Anfang, Ende und Länge der Schleife der Matrix, in Frames der Quelle.
    const MATRIX_VON: usize = 20_000;
    const MATRIX_BIS: usize = 24_000;
    const MATRIX_FRAMES: usize = 60_000;

    /// Was die Quelle der Matrix trägt: innen 0 und außen 0,5 — wer sie hört, hört Material von draußen.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum MatrixInhalt {
        /// Innen nichts, außen 0,5.
        Aussen,
        /// Wie `Aussen`, dazu ein Block von 100 Frames mit 0,5 innen (die Positivkontrolle: Was in der
        /// Schleife liegt, klingt).
        Impuls,
    }

    fn matrix_wert(inhalt: MatrixInhalt, i: usize) -> f32 {
        if !(MATRIX_VON..MATRIX_BIS).contains(&i) {
            return 0.5;
        }
        if inhalt == MatrixInhalt::Impuls && (MATRIX_VON + 1_000..MATRIX_VON + 1_100).contains(&i) {
            return 0.5;
        }
        0.0
    }

    /// Eine Mono-WAV mit 16 Bit (0 und 0,5 sind darin exakt), die der Streamweg liest.
    fn matrix_wav(rate: u32, inhalt: MatrixInhalt) -> Testdatei {
        let nummer = DATEI.fetch_add(1, Ordering::Relaxed);
        let pfad =
            std::env::temp_dir().join(format!("hades-matrix-{}-{nummer}.wav", std::process::id()));
        let daten_bytes = (MATRIX_FRAMES * 2) as u32;
        let mut bytes = Vec::with_capacity(44 + MATRIX_FRAMES * 2);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + daten_bytes).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&daten_bytes.to_le_bytes());
        for i in 0..MATRIX_FRAMES {
            let sample = (matrix_wert(inhalt, i) * 32_768.0) as i32;
            bytes.extend_from_slice(&(sample.clamp(-32_768, 32_767) as i16).to_le_bytes());
        }
        std::fs::write(&pfad, bytes).expect("Test-WAV schreiben");
        Testdatei(pfad)
    }

    /// Ein Deck, fertig geladen mit der Quelle der Matrix: resident aus dem Speicher oder gestreamt über
    /// einen echten Vorhalt (WAV, Broker, Blöcke).
    async fn matrix_deck(
        stream: bool,
        rate: u32,
        inhalt: MatrixInhalt,
        datei: &std::path::Path,
        broker: &Laufzeitbroker,
    ) -> Deck {
        let mut d = Deck::neu(GERAET);
        if stream {
            let (quelle, _) = fenster(datei, broker, 0).await;
            assert!(d.lade_stream(quelle).is_none());
        } else {
            let daten: Vec<(f32, f32)> = (0..MATRIX_FRAMES)
                .map(|i| (matrix_wert(inhalt, i), matrix_wert(inhalt, i)))
                .collect();
            assert!(d.lade(track(&daten, rate)).is_none());
        }
        d
    }

    /// Eine Zelle der Matrix: das Deck mit Tempo und Key-Lock, mit oder ohne Schleife, 18 240 Frames in Blöcken zu
    /// 480 (die Hostperiode bei 10 ms), ohne die ersten 6 000 (die Hülle rastet ein, der Dehner läuft sich ein);
    /// zurück kommt der größte Betrag im Rest — mindestens drei Wraps lang.
    fn matrix_lauf(mut d: Deck, pitch: f64, keylock: bool, schleife: bool) -> f32 {
        d.setze_keylock(keylock);
        d.setze_pitch(pitch);
        // Auf Pause am Anfang der Schleife: Das Setzen der Schleife springt nicht, und keine Blende von draußen
        // spielt mit.
        d.suche(MATRIX_VON as u64);
        if schleife {
            d.setze_loop(MATRIX_VON as u64, MATRIX_BIS as u64);
        }
        d.play();
        let mut aus = Vec::with_capacity(38 * 480);
        for _ in 0..38 {
            aus.extend(rendere_deck(&mut d, 480));
        }
        aus[6_000..].iter().fold(0.0f32, |m, x| m.max(x.abs()))
    }

    /// Die Matrix am echten Deckausgang, blockweise. Die Quelle trägt innen 0 und außen
    /// 0,5:
    ///
    /// * Quelle: resident, gestreamt;
    /// * Rate: gleich; 44,1 → 48 kHz; 96 → 48 kHz;
    /// * Pitch: 1,0; 1,08;
    /// * Key-Lock: aus, an.
    #[tokio::test]
    async fn nichts_von_ausserhalb_der_schleife_klingt_in_der_ganzen_matrix() {
        let broker = Laufzeitbroker::speicherschonend();
        let mut zellen = 0;
        let mut mutanten_gefunden = 0;
        let mut leck_spanne = (f32::INFINITY, 0.0f32);
        let mut groesster = (0.0f32, String::new());
        for rate in [48_000u32, 44_100, 96_000] {
            let aussen_wav = matrix_wav(rate, MatrixInhalt::Aussen);
            let impuls_wav = matrix_wav(rate, MatrixInhalt::Impuls);
            for stream in [false, true] {
                for pitch in [1.0f64, 1.08] {
                    for keylock in [false, true] {
                        let zelle = format!(
                            "{} {rate} Hz, Pitch {pitch}, Key-Lock {}",
                            if stream { "gestreamt" } else { "resident" },
                            if keylock { "an" } else { "aus" }
                        );
                        let deck = |inhalt: MatrixInhalt| {
                            let datei = if inhalt == MatrixInhalt::Aussen {
                                &aussen_wav.0
                            } else {
                                &impuls_wav.0
                            };
                            matrix_deck(stream, rate, inhalt, datei, &broker)
                        };
                        // Nichts von außen.
                        let aussen =
                            matrix_lauf(deck(MatrixInhalt::Aussen).await, pitch, keylock, true);
                        if aussen > groesster.0 {
                            groesster = (aussen, zelle.clone());
                        }
                        assert!(
                            aussen < 1e-6,
                            "{zelle}: Material von außerhalb der Schleife klingt (größter Betrag {aussen})"
                        );
                        // Positivkontrolle: Was innen liegt, klingt.
                        let impuls =
                            matrix_lauf(deck(MatrixInhalt::Impuls).await, pitch, keylock, true);
                        assert!(
                            impuls > 0.05,
                            "{zelle}: Der Impuls innen klingt nicht ({impuls}) — das Maß taugt nicht"
                        );
                        // Kontrolle: Ohne Schleife erscheint 0,5.
                        let ohne =
                            matrix_lauf(deck(MatrixInhalt::Aussen).await, pitch, keylock, false);
                        assert!(
                            ohne > 0.3,
                            "{zelle}: Ohne Schleife erscheint das Material von draußen nicht ({ohne})"
                        );
                        let mut alt = deck(MatrixInhalt::Aussen).await;
                        alt.wrap_wie_vor = true;
                        alt.stuetzstellen_ausserhalb = true;
                        let leck = matrix_lauf(alt, pitch, keylock, true);
                        // Mit Key-Lock liest das Deck nur mit der Rate (`step = Quellrate / Geräterate`), die Zeit macht
                        // der Dehner.
                        let reicht_durch = keylock && rate == 48_000;
                        if reicht_durch {
                            assert!(
                                leck < 1e-6,
                                "{zelle}: Das Durchreichen kann nichts von draußen holen ({leck})"
                            );
                        } else {
                            assert!(
                                leck > 0.01,
                                "{zelle}: Der Mutant muss Material von draußen hören lassen, gemessen {leck}"
                            );
                            mutanten_gefunden += 1;
                            leck_spanne = (leck_spanne.0.min(leck), leck_spanne.1.max(leck));
                        }
                        zellen += 1;
                    }
                }
            }
        }
        eprintln!(
            "{zellen} Zellen, größter Betrag von draußen {:.2e} ({}); der Mutant wurde in {mutanten_gefunden} gefunden \
             (Leck {:.3} bis {:.3})",
            groesster.0, groesster.1, leck_spanne.0, leck_spanne.1
        );
        assert_eq!(
            zellen, 24,
            "drei Raten, zwei Quellen, zwei Pitches, zwei Key-Lock"
        );
        assert_eq!(
            mutanten_gefunden, 20,
            "alle außer den vier durchreichenden Zellen (Key-Lock, gleiche Rate: zwei Quellen, zwei Pitches)"
        );
    }

    /// Ein Sprung blendet auch auf einem rechnenden Deck ohne Kante: Der Ring um die alte Stelle
    /// wird beim Sprung der des alten Kopfes (Tausch), die Blende liest ihn weiter. Ein 440-Hz-Sinus
    /// steigt höchstens um 2π·440/48000 = 0,058 je Frame; die Blende über 128 Frames mischt zwei
    /// Phasen und fügt höchstens 2/128 = 0,016 hinzu.
    #[test]
    fn ein_sprung_blendet_auch_beim_rechnenden_deck_ohne_kante() {
        let mut d = deck_mit(sinus_track(300_000, 440.0, 44_100));
        d.play();
        let _ = rendere_deck(&mut d, 5_000);
        d.suche(150_000);
        let v = rendere_deck(&mut d, 600);
        let groesster = v
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(
            groesster < 0.12,
            "größter Schritt nach dem Sprung {groesster}"
        );
        // Kontrolle: Es klingt (die Frequenz stimmt, der Test misst nicht Stille).
        assert!(
            v.iter().fold(0.0f32, |m, x| m.max(x.abs())) > 0.5,
            "das Deck klingt nach dem Sprung nicht"
        );
    }

    /// Der größte Sprung zwischen zwei Nachbarframes.
    fn groesster_sprung(v: &[f32]) -> f32 {
        v.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max)
    }

    /// Laden und Entladen beenden den Rest einer Blende.
    ///
    /// Bliebe die Blende nach einem Sprung kurz vor dem Wechsel mit ihrem alten Zeiger (`alt_pos`) und dem alten
    /// Haltewert stehen, mischte sie nach dem nächsten Play bis zu 128 Frames lang die neue Quelle an der alten
    /// Stelle in deren Anfang.
    ///
    /// Die neue Quelle trägt 0,5 bis Frame 4 000 und dahinter Stille, der alte Zeiger steht bei rund 6 000: Eine
    /// stehengebliebene Blende mischt also Stille in das 0,5 des Anfangs.
    #[test]
    fn laden_und_entladen_lassen_keine_blende_der_alten_quelle_stehen() {
        let neue_quelle = || -> GeteilterTrack {
            let daten: Vec<(f32, f32)> = (0..40_000)
                .map(|i| if i < 4_000 { (0.5, 0.5) } else { (0.0, 0.0) })
                .collect();
            track(&daten, 48_000)
        };
        // Beide Wege des Wechsels: Laden über die alte Quelle, und Entladen gefolgt von Laden.
        for entladen in [false, true] {
            let lauf = |sprung: bool, wie_vorher: bool| -> (u32, Vec<f32>) {
                let mut d = deck_mit(sinus_track(150_000, 440.0, 48_000));
                d.laden_laesst_blende_stehen = wie_vorher;
                d.play();
                let _ = rendere_deck(&mut d, 6_000);
                if sprung {
                    d.suche(100_000);
                    assert_eq!(
                        d.blende_rest, BLENDE_FRAMES,
                        "der Aufbau: Der Sprung eines hörbaren Decks stellt die Blende scharf"
                    );
                }
                if entladen {
                    let weg = d.entlade();
                    assert!(weg.is_some(), "die alte Quelle kommt zurück");
                }
                let alt = d.lade(neue_quelle());
                assert_eq!(alt.is_some(), !entladen, "die alte Quelle kommt zurück");
                let rest = d.blende_rest;
                d.play();
                (rest, rendere_deck(&mut d, 600))
            };
            let weg = if entladen {
                "Entladen, dann Laden"
            } else {
                "Laden"
            };
            let (_, referenz) = lauf(false, false);
            let (rest, mit_sprung) = lauf(true, false);
            assert_eq!(
                rest, 0,
                "{weg}: Nach dem Wechsel der Quelle steht noch eine Blende ({rest} Frames)"
            );
            assert!(
                mit_sprung
                    .iter()
                    .zip(&referenz)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{weg}: Der Sprung vor dem Wechsel verändert den Anfang der neuen Quelle"
            );
            let (rest_alt, alt) = lauf(true, true);
            let abweichung = alt
                .iter()
                .zip(&referenz)
                .take(BLENDE_FRAMES as usize)
                .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            assert_eq!(
                rest_alt, BLENDE_FRAMES,
                "{weg}: Der Mutant lässt die Blende stehen"
            );
            assert!(
                abweichung > 0.05,
                "{weg}: Der Mutant (Blende mit Hüllen) muss die alte Stelle in den Anfang mischen: Abweichung {abweichung}"
            );
            eprintln!(
                "Weg {weg}: Blende nach dem Wechsel {rest}, Mutant {rest_alt}, Abweichung des Mutanten {abweichung:.3}"
            );
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum KantenFall {
        /// Das Deck spielt von draußen, 8 000 Frames vor der Schleife, ohne Sprung in sie hinein.
        EinlaufVonAussen,
        /// Das Deck spielt in der Schleife (die Ringe sind warm) und springt knapp hinter `loop_out`.
        SprungHinterLoopOut,
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum KantenMutant {
        Keiner,
        AlteStuetzstellenAmWrap,
        RingVergisstAnDerKante,
    }

    /// Ein Lauf an der Kante: der Ausgang und der Ausgabeindex, an dem die Kante überquert wird (der Einlauf, oder
    /// der Sprung).
    struct Kantenlauf {
        aus: Vec<f32>,
        kante: usize,
    }

    fn kanten_lauf(mut d: Deck, fall: KantenFall, pitch: f64, mutant: KantenMutant) -> Kantenlauf {
        match mutant {
            KantenMutant::Keiner => {}
            KantenMutant::AlteStuetzstellenAmWrap => {
                d.wrap_wie_vor = true;
                d.stuetzstellen_ausserhalb = true;
            }
            KantenMutant::RingVergisstAnDerKante => d.ring_vergisst_an_der_kante = true,
        }
        d.setze_pitch(pitch);
        // Die Schleife steht, bevor das Deck läuft; der Zeiger beginnt an ihrem Anfang (ein Setzen von draußen
        // spränge ohnehin dorthin).
        d.suche(MATRIX_VON as u64);
        d.setze_loop(MATRIX_VON as u64, MATRIX_BIS as u64);
        let mut aus = Vec::with_capacity(14_000);
        let kante;
        match fall {
            KantenFall::EinlaufVonAussen => {
                d.suche((MATRIX_VON - 8_000) as u64);
                d.play();
                let mut gefunden = None;
                for n in 0..14_000 {
                    aus.push(d.naechster_frame().0);
                    if gefunden.is_none() && d.position() >= MATRIX_VON as u64 {
                        gefunden = Some(n);
                    }
                }
                kante = gefunden.expect("der Lauf muss die Kante überqueren");
            }
            KantenFall::SprungHinterLoopOut => {
                d.play();
                aus.extend(rendere_deck(&mut d, 6_000));
                kante = aus.len();
                d.suche(MATRIX_BIS as u64 + 5);
                aus.extend(rendere_deck(&mut d, 6_000));
            }
        }
        Kantenlauf { aus, kante }
    }

    /// Der Gegenentwurf (`ring_vergisst_an_der_kante`): `vergessen()`, sobald sich
    /// `schleife_um(pos).is_some()` ändert. Der warme Ring ist der bessere Weg, geprüft an zwei Stellen:
    ///
    /// * Einlauf von außen (das Deck spielt ohne Sprung in die Schleife hinein);
    /// * Sprung knapp hinter `loop_out`, aus der laufenden Schleife.
    #[tokio::test]
    async fn der_einlauf_von_aussen_und_der_sprung_ueber_die_kante() {
        let broker = Laufzeitbroker::speicherschonend();
        // Der natürliche Anstieg eines 440-Hz-Sinus je Ausgabeframe (Amplitude 1) bei diesem Pitch.
        let natuerlich = |pitch: f64| std::f32::consts::TAU * 440.0 * pitch as f32 / GERAET;
        let mut zeilen = Vec::new();
        for (rate, pitch, stream) in [
            (48_000u32, 1.08f64, false),
            (44_100, 1.0, false),
            (44_100, 1.08, false),
            (96_000, 1.0, false),
            (44_100, 1.08, true),
        ] {
            let zelle = format!(
                "{} {rate} Hz, Pitch {pitch}",
                if stream { "gestreamt" } else { "resident" }
            );
            let wav = matrix_wav(rate, MatrixInhalt::Aussen);

            // ---- Einlauf von außen, Stetigkeit (ein Sinus läuft durch die Kante) ----
            // Nur resident: Der Ring ist derselbe Code, die Quelle hier nur der Träger des Sinus.
            if !stream {
                let sinus = || deck_mit(sinus_track(MATRIX_FRAMES, 440.0, rate));
                let bis_kante =
                    |l: &Kantenlauf| groesster_sprung(&l.aus[l.kante - 200..l.kante + 400]);
                let ok = kanten_lauf(
                    sinus(),
                    KantenFall::EinlaufVonAussen,
                    pitch,
                    KantenMutant::Keiner,
                );
                let sprung = bis_kante(&ok);
                let grenze = natuerlich(pitch) * 1.3 + 0.01;
                assert!(
                    sprung < grenze,
                    "{zelle}: Der Einlauf von außen ist nicht stetig: Sprung {sprung}, natürlich {} (Grenze {grenze})",
                    natuerlich(pitch)
                );
                let alt = kanten_lauf(
                    sinus(),
                    KantenFall::EinlaufVonAussen,
                    pitch,
                    KantenMutant::RingVergisstAnDerKante,
                );
                let sprung_alt = bis_kante(&alt);
                eprintln!(
                    "{zelle}: Einlauf, größter Sprung {sprung:.4} (natürlich {:.4}, Grenze {grenze:.4}), \
                     Gegenentwurf {sprung_alt:.4}",
                    natuerlich(pitch)
                );
                // Der Gegenentwurf schneidet einen Sprung, der über dem natürlichen Anstieg liegt und über dem, was
                // der warme Ring daraus macht.
                assert!(
                    sprung_alt > grenze && sprung_alt > 1.3 * sprung,
                    "{zelle}: Der Gegenentwurf (der Ring vergisst am Einlauf) muss einen Sprung schneiden: {sprung_alt} \
                     gegen die Grenze {grenze} und den warmen Ring {sprung}"
                );
                zeilen.push(format!(
                    "{zelle}: Einlauf, größter Sprung {sprung:.4} (natürlich {:.4}), Gegenentwurf {sprung_alt:.4}",
                    natuerlich(pitch)
                ));
            }

            // ---- Nichts von außen: beide Fälle, an der Quelle der Matrix (innen 0, außen 0,5) ----
            let matrix = |mutant: KantenMutant, fall: KantenFall| {
                let wav = &wav.0;
                let broker = &broker;
                async move {
                    let d = matrix_deck(stream, rate, MatrixInhalt::Aussen, wav, broker).await;
                    kanten_lauf(d, fall, pitch, mutant)
                }
            };
            // Der Einlauf: Vor der Kante liegt 0,5 (Positivkontrolle); danach, hinter dem Ausschwingen, nichts.
            let ok = matrix(KantenMutant::Keiner, KantenFall::EinlaufVonAussen).await;
            assert!(
                ok.aus[ok.kante - 300] > 0.45,
                "{zelle}: Vor dem Einlauf klingt das Material von draußen nicht ({}) — das Maß taugt nicht",
                ok.aus[ok.kante - 300]
            );
            let rest = ok.aus[ok.kante + 400..]
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(
                rest < 1e-6,
                "{zelle}: Nach dem Einlauf klingt Material von außerhalb der Schleife (größter Betrag {rest})"
            );
            let leck = matrix(
                KantenMutant::AlteStuetzstellenAmWrap,
                KantenFall::EinlaufVonAussen,
            )
            .await;
            let leck_einlauf = leck.aus[leck.kante + 400..]
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()));
            // Gleiche Rate bei Pitch 1: nichts wird gerechnet, nichts reicht hinter die Kante. Hier steht keine solche
            // Zelle in der Liste — jede rechnet.
            assert!(
                leck_einlauf > 0.01,
                "{zelle}: Der Mutant muss am Einlauf Material von draußen hören lassen: {leck_einlauf}"
            );
            // Der Sprung hinter `loop_out`: nichts von draußen, vom ersten Frame an.
            let ok = matrix(KantenMutant::Keiner, KantenFall::SprungHinterLoopOut).await;
            let rest_sprung = ok.aus[ok.kante..]
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(
                rest_sprung < 1e-6,
                "{zelle}: Nach dem Sprung hinter loop_out klingt Material von draußen (größter Betrag {rest_sprung})"
            );
            let leck = matrix(
                KantenMutant::AlteStuetzstellenAmWrap,
                KantenFall::SprungHinterLoopOut,
            )
            .await;
            let leck_sprung = leck.aus[leck.kante..]
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(
                leck_sprung > 0.01,
                "{zelle}: Der Mutant muss nach dem Sprung hinter loop_out Material von draußen hören lassen: {leck_sprung}"
            );
            // Der Gegenentwurf ist hier nicht zu hören: Mit und ohne Vergessen ist der Ausgang null.
            let vergisst = matrix(
                KantenMutant::RingVergisstAnDerKante,
                KantenFall::SprungHinterLoopOut,
            )
            .await;
            assert!(
                vergisst.aus[vergisst.kante..]
                    .iter()
                    .all(|x| x.abs() < 1e-6),
                "{zelle}: Der Gegenentwurf ändert nach dem Sprung etwas, das hörbar wäre"
            );
            zeilen.push(format!(
                "{zelle}: nach dem Einlauf {rest:.1e}, Mutant {leck_einlauf:.3}; nach dem Sprung {rest_sprung:.1e}, Mutant {leck_sprung:.3}"
            ));
        }
        for z in &zeilen {
            eprintln!("{z}");
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum H4 {
        /// Beide Hälften: Im Stand stellt der Sprung die Blende scharf, Play unter Key-Lock beendet sie.
        Repariert,
        OhneStandBlende,
        WieVorH3,
    }

    /// Die Quelle: still bis Frame 50 000, dahinter 0,5 — der Sprung von der stillen zur lauten Stelle ist der
    /// größte, den diese Quelle hergibt.
    fn h4_quelle() -> GeteilterTrack {
        let daten: Vec<(f32, f32)> = (0..150_000)
            .map(|i| if i < 50_000 { (0.0, 0.0) } else { (0.5, 0.5) })
            .collect();
        track(&daten, 48_000)
    }

    fn h4_deck(variante: H4) -> Deck {
        let mut d = deck_mit(h4_quelle());
        match variante {
            H4::Repariert => {}
            H4::OhneStandBlende => d.h4_stand_ohne_blende = true,
            H4::WieVorH3 => d.keylock_blende_wie_vorher = true,
        }
        d
    }

    /// Fall A — der Preis: Pause unter Key-Lock, 100 Frames Ausklang (die Hülle steht noch bei rund 0,77), dann
    /// ein Sprung von der stillen Stelle (0) zu einer lauten (0,5). Gemessen wird der größte Sprung über die Naht
    /// hinweg: Der Frame vor dem Ereignis gehört zum Fenster, sonst läge der Sprung zwischen zwei Fenstern.
    fn fall_a_b(variante: H4) -> f32 {
        let mut d = h4_deck(variante);
        d.setze_keylock(true);
        d.play();
        let _ = rendere_deck(&mut d, 8_000);
        d.pause();
        let ausklang = rendere_deck(&mut d, 100);
        d.suche(100_000);
        let mut fenster = vec![ausklang[ausklang.len() - 1]];
        fenster.extend(rendere_deck(&mut d, 600));
        groesster_sprung(&fenster)
    }

    /// Fall B — warum nicht `&& laeuft` allein: Dasselbe, dann Play (der Key-Lock-Pfad, der die Blende nie
    /// abbaut), 4 000 Frames Betrieb, wieder Pause. Gemessen wird der Ausklang der zweiten Pause: Eine
    /// stehengebliebene Blende (Zeiger von vor Sekunden, alter Haltewert) würde dort erst abgebaut — mit dem Gewicht 1.
    fn fall_b_b(variante: H4) -> f32 {
        let mut d = h4_deck(variante);
        d.setze_keylock(true);
        d.play();
        let _ = rendere_deck(&mut d, 8_000);
        d.pause();
        let _ = rendere_deck(&mut d, 100);
        d.suche(100_000);
        d.play();
        let betrieb = rendere_deck(&mut d, 4_000);
        d.pause();
        let mut fenster = vec![betrieb[betrieb.len() - 1]];
        fenster.extend(rendere_deck(&mut d, 600));
        groesster_sprung(&fenster)
    }

    /// Unter Key-Lock und im Stand (`laeuft` falsch) nimmt `naechster_frame` den Pfad ohne Dehner; er baut eine
    /// Blende ab. Im Lauf nimmt es den Dehner-Pfad, der keine Blende kennt und `blende_rest` nie senkt.
    ///
    /// * A — ein Sprung im Ausklang einer Pause.
    #[test]
    fn pause_unter_keylock_der_groesste_sprung_vor_und_nach_h3() {
        const A_MAX: f32 = 0.00305;
        const B_MAX: f32 = 0.00135;
        let zeilen: Vec<(H4, f32, f32)> = [H4::Repariert, H4::OhneStandBlende, H4::WieVorH3]
            .into_iter()
            .map(|v| (v, fall_a_b(v), fall_b_b(v)))
            .collect();
        for (v, a, b) in &zeilen {
            eprintln!(
                "{v:?}: A (Sprung im Ausklang) {a:.5}, B (Play, Betrieb, zweite Pause) {b:.5}"
            );
        }
        let wert = |v: H4| {
            zeilen
                .iter()
                .find(|z| z.0 == v)
                .map(|z| (z.1, z.2))
                .expect("jede Variante ist gefahren")
        };
        let (a, b) = wert(H4::Repariert);
        assert!(
            a <= A_MAX && b <= B_MAX,
            "Gebauter Weg: A {a} (höchstens 0,0030) und B {b} (höchstens 0,0013) — beide zugleich"
        );
        let (a1, b1) = wert(H4::OhneStandBlende);
        assert!(
            a1 > 0.3 && b1 <= B_MAX,
            "Mutant ohne Hälfte 1: A muss rot werden ({a1}), B bleibt ({b1})"
        );
        let (a3, b3) = wert(H4::WieVorH3);
        assert!(
            a3 <= A_MAX && b3 > 0.3,
            "Vergleichsweg: A verläuft ({a3}), B bricht den Ausklang ({b3})"
        );
        assert!(
            (a - a3).abs() < 1e-6,
            "A klingt wie im Vergleichsweg (bis auf 1e-6): {a} gegen {a3}"
        );
        assert!(
            (b - b1).abs() < 1e-6,
            "B klingt wie ohne Hälfte 1 (bis auf 1e-6): {b} gegen {b1}"
        );
    }

    #[test]
    fn die_blende_unter_keylock_im_lauf_haelt_im_stand_blendet_und_play_stellt_den_halt() {
        let mut d = h4_deck(H4::Repariert);
        d.setze_keylock(true);
        d.play();
        let _ = rendere_deck(&mut d, 8_000);
        d.suche(100_000);
        assert_eq!(
            d.blende_rest, BLENDE_FRAMES,
            "im Lauf unter Key-Lock: ein Sprung stellt die Halte-Blende scharf"
        );
        assert!(
            d.blende_nur_halt,
            "und es ist die Halte-Blende: kein alter Kopf, den der Dehner-Pfad nie las"
        );
        let _ = rendere_deck(&mut d, BLENDE_FRAMES as usize);
        assert_eq!(
            d.blende_rest, 0,
            "der Dehner-Zweig baut die Halte-Blende in 128 Frames ab"
        );
        d.pause();
        assert_eq!(
            d.blende_rest, BLENDE_FRAMES,
            "die Pause unter Key-Lock stellt die Halte-Blende scharf"
        );
        let _ = rendere_deck(&mut d, 100);
        d.suche(120_000);
        assert_eq!(
            d.blende_rest, BLENDE_FRAMES,
            "im Ausklang einer Pause unter Key-Lock stellt der Sprung die Blende scharf"
        );
        d.play();
        assert_eq!(
            d.blende_rest, BLENDE_FRAMES,
            "Play aus dem Ausklang stellt die Halte-Blende scharf"
        );
        assert!(d.blende_nur_halt);
        let _ = rendere_deck(&mut d, BLENDE_FRAMES as usize);
        assert_eq!(
            d.blende_rest, 0,
            "der Dehner-Zweig baut sie ab: Nach dem Play steht keine Blende"
        );
        d.pause();
        let _ = rendere_deck(&mut d, 20_000);
        d.suche(10_000);
        assert_eq!(
            d.blende_rest, 0,
            "in der Ruhe (Hülle null) ist nichts zu überblenden"
        );
        // Kontrolle: Ohne Key-Lock blendet der Sprung im Lauf.
        let mut d = h4_deck(H4::Repariert);
        d.play();
        let _ = rendere_deck(&mut d, 8_000);
        d.suche(100_000);
        assert_eq!(
            d.blende_rest, BLENDE_FRAMES,
            "Kontrolle: Ohne Key-Lock blendet der Sprung im Lauf"
        );
        assert!(
            !d.blende_nur_halt,
            "Kontrolle: ohne Key-Lock liest die Blende den alten Kopf"
        );
    }

    /// Grenze: Play kurz nach einem Sprung im Ausklang.
    #[test]
    fn play_kurz_nach_einem_sprung_im_ausklang_ist_nicht_schlimmer_als_im_stand_ohne_reparatur() {
        let mut zeilen = Vec::new();
        for n in [0usize, 20, 100, 127, 128, 300] {
            let lauf = |v: H4| -> f32 {
                let mut d = h4_deck(v);
                d.setze_keylock(true);
                d.play();
                let _ = rendere_deck(&mut d, 8_000);
                d.pause();
                let ausklang = rendere_deck(&mut d, 100);
                d.suche(100_000);
                let mut aus = vec![ausklang[ausklang.len() - 1]];
                aus.extend(rendere_deck(&mut d, n));
                d.play();
                aus.extend(rendere_deck(&mut d, 1_200));
                groesster_sprung(&aus)
            };
            let neu = lauf(H4::Repariert);
            let h3 = lauf(H4::OhneStandBlende);
            zeilen.push(format!(
                "Play nach {n}: gebauter Weg {neu:.4}, Gegenentwurf {h3:.4}"
            ));
            assert!(
                neu <= h3 + 1e-6,
                "Play nach {n} Frames: Der gebaute Weg springt stärker ({neu}) als der Gegenentwurf ({h3})"
            );
        }
        for z in &zeilen {
            eprintln!("(Grenze): {z}");
        }
    }

    /// Wo der zweite Ton von [`zweiton_quelle`] beginnt (Frame).
    const ZWEITON_AB: usize = 100_000;
    /// Das Ziel der Sprünge: weit hinter [`ZWEITON_AB`], im zweiten Ton. Es läuft mit der Lage über alle Phasen des
    /// Tons (`PFAD_ZIEL + 3 · Lage`, 64 Lagen sind 2,6 Perioden von 660 Hz): Frame 150 000 allein ist ein
    /// Nulldurchgang (2 062,5 Perioden), und an ihm sieht kein Sprung einen Unterschied zwischen dem Dehner-Anlauf
    /// und der Rohlesung. Ein Maß sieht nur, wo das Material verschieden ist.
    const PFAD_ZIEL: u64 = 150_000;
    /// Je Fall so viele Lagen des Ereignisses, im Abstand von [`PFAD_SCHRITT`] Frames: 64 mal 8 sind genau ein
    /// Dehnerblock (512) — jede Lage im Block kommt vor —, und 8 Frames sind 0,73 Perioden des Tons, die Phase des
    /// Tons läuft also gleichmäßig durch. Ein Sinus macht an einer Kante nur dann einen großen Sprung, wenn die Phasen
    /// vor und hinter ihr weit auseinanderliegen; eine einzelne Lage kann zufällig gut treffen.
    const PFAD_LAGEN: usize = 64;
    const PFAD_SCHRITT: usize = 8;
    /// So lange läuft das Deck vor dem Ereignis: Der Dehner ist eingelaufen (sein erster Block steht nach 1 024
    /// Frames), die Hülle steht auf 1.
    const PFAD_VORLAUF: usize = 8_000;

    /// Tonales Material für die Sprünge: ein Sinus der Amplitude 1, bis [`ZWEITON_AB`] mit 440 Hz, dahinter mit
    /// 660 Hz. Der Wechsel des Tons macht die alte Stelle von der neuen unterscheidbar (die Zählung der
    /// Nulldurchgänge zeigt, welche klingt) — mit nur einem Ton wäre ein Geist der alten Stelle nur ein Phasensprung.
    /// Gerechnet in `f64`: Bis Frame 480 000 läuft das Argument des Sinus auf 41 000 rad, und die `f32`-Auflösung
    /// dort (0,004) gäbe der Quelle selbst Sprünge von der Größe der Grenze.
    fn zweiton_quelle() -> GeteilterTrack {
        let daten: Vec<(f32, f32)> = (0..480_000usize)
            .map(|i| {
                let hz = if i < ZWEITON_AB { 440.0f64 } else { 660.0 };
                let s = (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin() as f32;
                (s, s)
            })
            .collect();
        track(&daten, 48_000)
    }

    /// Die Kanten, an denen ein Deck unter Key-Lock zwischen dem Pfad mit Dehner und dem ohne wechselt (oder den
    /// Dehner mitten im Lauf von seiner Stelle trennt).
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Pfadwechsel {
        /// Pause im Lauf: der Dehner-Pfad endet, der Ausklang liest roh an `pos`.
        Pause,
        /// Stop im Lauf: Pause und Sprung an den Anfang in einem Zug.
        Stop,
        /// Pause, `n` Frames Ausklang, Play — ohne Sprung: der Alltagsfall.
        PauseUndPlay(usize),
        /// Pause und im selben Zug ein Sprung (ein Cue-Punkt) in den zweiten Ton.
        PauseUndSprung,
        /// Ein Sprung im Lauf (Seek) in den zweiten Ton.
        SeekImLauf,
        /// Zwei Sprünge im Lauf, 20 Frames auseinander (ein Scratch): Der zweite fällt in die Blende des ersten.
        DoppelsprungImLauf,
        /// Pause, 100 Frames Ausklang, Sprung in den zweiten Ton, `n` Frames Ruhe, dann Play.
        PlayNachSprung(usize),
        KeylockEin,
        /// Key-Lock im Lauf ausschalten.
        KeylockAus,
        Ende,
        /// Ein Sprung im Lauf (Seek) in den zweiten Ton, nach `n` Frames ein Play auf das laufende Deck (Doppelklick,
        /// Skript, MCP).
        SeekUndPlay(usize),
        /// Pause, 20 Frames Ausklang, Play, nach `n` Frames ein zweites Play (der Doppelklick): Die Halte-Blende des ersten
        /// Plays läuft noch.
        PausePlayPlay(usize),
        /// Ohne Key-Lock: zwei Sprünge im Lauf, `n` Frames auseinander — der zweite fällt in die Blende des
        /// ersten. `n = 0` sind zwei Befehle im selben Block.
        DoppelsprungOhneKeylock(usize),
        /// Key-Lock im Lauf ausschalten, nach `n` Frames ein Sprung in den zweiten Ton.
        KeylockAusUndSprung(usize),
    }

    /// Mit welchen Teilen des Pfadwechsels ein Fall läuft.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum PfadStand {
        /// Halte-Blende und Leeren, wie im Betrieb.
        Keiner,
        /// Die Halte-Blende fehlt (der Dehner wird bei Sprüngen aber geleert): Der Ausgang bricht dort auf null ein,
        /// wo der Dehner neu anläuft, und springt an der Kante der Pfade.
        OhneHalteBlende,
        /// Der Dehner bleibt bei einem Sprung ungeleert (die Halte-Blende steht): Der Block der alten Stelle klingt
        /// nach.
        OhneLeeren,
        WieRunde12,
        PlayBeendetBlende,
        DoppelsprungWieVorher,
    }

    /// Stellt den Stand am Deck ein.
    fn pfad_stand_setzen(d: &mut Deck, stand: PfadStand) {
        match stand {
            PfadStand::Keiner => {}
            PfadStand::OhneHalteBlende => d.pfad_ohne_halte_blende = true,
            PfadStand::OhneLeeren => d.pfad_ohne_leeren = true,
            PfadStand::WieRunde12 => {
                d.pfad_ohne_halte_blende = true;
                d.pfad_ohne_leeren = true;
            }
            PfadStand::PlayBeendetBlende => d.pfad_play_beendet_blende = true,
            PfadStand::DoppelsprungWieVorher => d.pfad_doppelsprung_wie_vorher = true,
        }
    }

    /// Die Frequenz des höchsten Tons, den der Fall hören lässt — der natürliche Anstieg richtet sich nach ihm.
    /// Ohne Key-Lock klingt das Tempo mit (Varispeed), mit Key-Lock bleibt der Ton der Quelle.
    fn pfad_hz(fall: Pfadwechsel, tempo: f64) -> f32 {
        match fall {
            Pfadwechsel::PauseUndSprung
            | Pfadwechsel::SeekImLauf
            | Pfadwechsel::DoppelsprungImLauf
            | Pfadwechsel::PlayNachSprung(_)
            | Pfadwechsel::SeekUndPlay(_) => 660.0,
            // Ohne Key-Lock (und nach dem Ausschalten) klingt das Tempo mit: der höchste Ton ist der zweite, mal Tempo.
            Pfadwechsel::DoppelsprungOhneKeylock(_) | Pfadwechsel::KeylockAusUndSprung(_) => {
                660.0 * tempo as f32
            }
            Pfadwechsel::KeylockEin | Pfadwechsel::KeylockAus => 440.0 * tempo as f32,
            Pfadwechsel::Pause
            | Pfadwechsel::Stop
            | Pfadwechsel::PauseUndPlay(_)
            | Pfadwechsel::PausePlayPlay(_)
            | Pfadwechsel::Ende => 440.0,
        }
    }

    /// Der größte Sprung, den ein Sinus der Amplitude 1 von `hz` von selbst macht — je Ausgabeframe.
    fn pfad_anstieg(hz: f32) -> f32 {
        std::f32::consts::TAU * hz / GERAET
    }

    fn pfad_grenze(fall: Pfadwechsel, tempo: f64) -> f32 {
        pfad_anstieg(pfad_hz(fall, tempo)) * 1.3 + 0.01
    }

    /// Das Fenster, in dem ein Fall gemessen wird: vom letzten Frame vor dem Ereignis an (der Sprung über die
    /// Kante gehört dazu) so weit, wie sie nachwirkt. `quelle` ist das Material des Falls (ein Deck je Lage, die
    /// Quelle einmal erzeugt).
    fn pfad_fenster(
        fall: Pfadwechsel,
        tempo: f64,
        lage: usize,
        mutant: PfadStand,
        quelle: &GeteilterTrack,
    ) -> Vec<f32> {
        let vor = PFAD_VORLAUF + lage * PFAD_SCHRITT;
        let mut d = deck_mit(Arc::clone(quelle));
        pfad_stand_setzen(&mut d, mutant);
        d.setze_pitch(tempo);
        d.setze_keylock(!matches!(
            fall,
            Pfadwechsel::KeylockEin | Pfadwechsel::DoppelsprungOhneKeylock(_)
        ));
        d.play();
        if fall == Pfadwechsel::Ende {
            // Bis das Deck anhält: der letzte Frame im Dehner-Pfad ist der Frame vor dem Ereignis.
            let mut aus = Vec::new();
            while d.laeuft() && aus.len() < 100_000 {
                aus.push(d.naechster_frame().0);
            }
            let vor = aus.len();
            aus.extend(rendere_deck(&mut d, 1_200));
            return aus[vor - 1..].to_vec();
        }
        let mut aus = rendere_deck(&mut d, vor);
        match fall {
            Pfadwechsel::Pause => {
                d.pause();
                aus.extend(rendere_deck(&mut d, 1_200));
            }
            Pfadwechsel::Stop => {
                d.stop();
                aus.extend(rendere_deck(&mut d, 1_200));
            }
            Pfadwechsel::PauseUndPlay(n) => {
                d.pause();
                aus.extend(rendere_deck(&mut d, n));
                d.play();
                aus.extend(rendere_deck(&mut d, 3_000));
            }
            Pfadwechsel::PauseUndSprung => {
                d.pause();
                d.suche(PFAD_ZIEL + lage as u64 * 3);
                aus.extend(rendere_deck(&mut d, 1_200));
            }
            Pfadwechsel::SeekImLauf => {
                d.suche(PFAD_ZIEL + lage as u64 * 3);
                aus.extend(rendere_deck(&mut d, 4_000));
            }
            Pfadwechsel::DoppelsprungImLauf => {
                d.suche(PFAD_ZIEL + lage as u64 * 3);
                aus.extend(rendere_deck(&mut d, 20));
                d.suche(PFAD_ZIEL + 50_000 + lage as u64 * 5);
                aus.extend(rendere_deck(&mut d, 4_000));
            }
            Pfadwechsel::PlayNachSprung(n) => {
                d.pause();
                aus.extend(rendere_deck(&mut d, 100));
                let anfang = aus.len() - 1;
                d.suche(PFAD_ZIEL + lage as u64 * 3);
                aus.extend(rendere_deck(&mut d, n));
                d.play();
                aus.extend(rendere_deck(&mut d, 3_000));
                return aus[anfang..].to_vec();
            }
            Pfadwechsel::KeylockEin => {
                d.setze_keylock(true);
                aus.extend(rendere_deck(&mut d, 3_000));
            }
            Pfadwechsel::KeylockAus => {
                d.setze_keylock(false);
                aus.extend(rendere_deck(&mut d, 3_000));
            }
            Pfadwechsel::SeekUndPlay(n) => {
                d.suche(PFAD_ZIEL + lage as u64 * 3);
                aus.extend(rendere_deck(&mut d, n));
                d.play();
                aus.extend(rendere_deck(&mut d, 4_000));
            }
            Pfadwechsel::PausePlayPlay(n) => {
                d.pause();
                aus.extend(rendere_deck(&mut d, 20));
                d.play();
                aus.extend(rendere_deck(&mut d, n));
                d.play();
                aus.extend(rendere_deck(&mut d, 3_000));
            }
            Pfadwechsel::DoppelsprungOhneKeylock(n) => {
                d.suche(PFAD_ZIEL + lage as u64 * 3);
                aus.extend(rendere_deck(&mut d, n));
                d.suche(PFAD_ZIEL + 50_000 + lage as u64 * 5);
                aus.extend(rendere_deck(&mut d, 4_000));
            }
            Pfadwechsel::KeylockAusUndSprung(n) => {
                d.setze_keylock(false);
                aus.extend(rendere_deck(&mut d, n));
                d.suche(PFAD_ZIEL + lage as u64 * 3);
                aus.extend(rendere_deck(&mut d, 4_000));
            }
            Pfadwechsel::Ende => unreachable!("oben behandelt"),
        }
        // Der Zustandszeuge: Nach dem Fall — alle Fenster sind länger als die Blende — steht keine mehr.
        if mutant == PfadStand::Keiner {
            assert_eq!(
                d.blende_rest, 0,
                "{fall:?}, Tempo {tempo}, Lage {lage}: Nach dem Fall steht eine Blende"
            );
        }
        aus[vor - 1..].to_vec()
    }

    /// Ein Sinus der Amplitude 1 mit einer Anfangsphase (1 rad): Frame 0 liegt nicht im Nulldurchgang. Für den Stop,
    /// der an den Anfang springt — an einem Sinus ohne Anfangsphase gäbe die Rohlesung dort null.
    fn sinus_mit_anfangsphase(frames: usize, hz: f64) -> GeteilterTrack {
        let daten: Vec<(f32, f32)> = (0..frames)
            .map(|i| {
                let s = (std::f64::consts::TAU * hz * i as f64 / 48_000.0 + 1.0).sin() as f32;
                (s, s)
            })
            .collect();
        track(&daten, 48_000)
    }

    /// Das Material eines Falls.
    fn pfad_quelle(fall: Pfadwechsel, lage: usize) -> GeteilterTrack {
        match fall {
            Pfadwechsel::Stop => sinus_mit_anfangsphase(60_000, 440.0),
            Pfadwechsel::PauseUndSprung
            | Pfadwechsel::SeekImLauf
            | Pfadwechsel::DoppelsprungImLauf
            | Pfadwechsel::PlayNachSprung(_)
            | Pfadwechsel::SeekUndPlay(_)
            | Pfadwechsel::DoppelsprungOhneKeylock(_)
            | Pfadwechsel::KeylockAusUndSprung(_) => zweiton_quelle(),
            Pfadwechsel::Ende => sinus_track(12_000 + lage * PFAD_SCHRITT, 440.0, 48_000),
            Pfadwechsel::Pause
            | Pfadwechsel::PauseUndPlay(_)
            | Pfadwechsel::PausePlayPlay(_)
            | Pfadwechsel::KeylockEin
            | Pfadwechsel::KeylockAus => sinus_track(60_000, 440.0, 48_000),
        }
    }

    /// Der größte und der mittlere Sprung eines Falls über alle [`PFAD_LAGEN`] Lagen.
    fn pfad_maximum(fall: Pfadwechsel, tempo: f64, mutant: PfadStand) -> (f32, f32) {
        pfad_maximum_mit(fall, tempo, mutant, 1)
    }

    /// Wie [`pfad_maximum`], aber nur jede `schritt`-te Lage (1: alle 64; 4: 16 Lagen im Abstand von 32 Frames — sie
    /// decken denselben Dehnerblock von 512 Frames ab, nur gröber).
    fn pfad_maximum_mit(
        fall: Pfadwechsel,
        tempo: f64,
        mutant: PfadStand,
        schritt: usize,
    ) -> (f32, f32) {
        let gemeinsam = (fall != Pfadwechsel::Ende).then(|| pfad_quelle(fall, 0));
        let (mut max, mut summe, mut n) = (0.0f32, 0.0f32, 0u32);
        for lage in (0..PFAD_LAGEN).step_by(schritt) {
            let quelle = gemeinsam.clone().unwrap_or_else(|| pfad_quelle(fall, lage));
            let s = groesster_sprung(&pfad_fenster(fall, tempo, lage, mutant, &quelle));
            max = max.max(s);
            summe += s;
            n += 1;
        }
        (max, summe / n as f32)
    }

    const PFAD_ABNAHME: [Pfadwechsel; 13] = [
        Pfadwechsel::Pause,
        Pfadwechsel::Stop,
        Pfadwechsel::PauseUndPlay(20),
        Pfadwechsel::PauseUndPlay(300),
        Pfadwechsel::PauseUndSprung,
        Pfadwechsel::SeekImLauf,
        Pfadwechsel::DoppelsprungImLauf,
        Pfadwechsel::PlayNachSprung(0),
        Pfadwechsel::PlayNachSprung(20),
        Pfadwechsel::PlayNachSprung(100),
        Pfadwechsel::PlayNachSprung(300),
        Pfadwechsel::KeylockEin,
        Pfadwechsel::KeylockAus,
    ];

    /// Die Wartezeiten liegen alle innerhalb der Blende von 128 Frames — dahinter läuft keine mehr, und der Fall wäre
    /// derselbe wie ein einzelnes Ereignis.
    const PFAD_ABNAHME_DOPPELT: [Pfadwechsel; 17] = [
        Pfadwechsel::SeekUndPlay(0),
        Pfadwechsel::SeekUndPlay(1),
        Pfadwechsel::SeekUndPlay(5),
        Pfadwechsel::SeekUndPlay(20),
        Pfadwechsel::SeekUndPlay(64),
        Pfadwechsel::SeekUndPlay(100),
        Pfadwechsel::PausePlayPlay(0),
        Pfadwechsel::PausePlayPlay(20),
        Pfadwechsel::PausePlayPlay(64),
        Pfadwechsel::DoppelsprungOhneKeylock(0),
        Pfadwechsel::DoppelsprungOhneKeylock(1),
        Pfadwechsel::DoppelsprungOhneKeylock(20),
        Pfadwechsel::DoppelsprungOhneKeylock(64),
        Pfadwechsel::DoppelsprungOhneKeylock(100),
        Pfadwechsel::KeylockAusUndSprung(0),
        Pfadwechsel::KeylockAusUndSprung(20),
        Pfadwechsel::KeylockAusUndSprung(100),
    ];

    /// An einem Sinus ist der Wechsel zwischen den Pfaden hörbar: Der Dehner liegt dem Lesezeiger um seinen
    /// Vorlauf (1 000 bis 1 600 Frames) hinterher, und die Rohlesung an `pos` springt in einen Ton, der bis zu
    /// einer halben Periode daneben liegt. Gemessen wird der größte Sprung zwischen Nachbarframes im Fenster um
    /// das Ereignis, über 64 Lagen im Dehnerblock und im Ton, bei Tempo 1,0 und 1,08, gegen den natürlichen
    /// Anstieg des höchsten Tons im Fenster: Grenze natürlicher Anstieg mal 1,3 plus 0,01 (wie bei der Naht der
    /// Schleife). Die Fälle: Pause, Stop, Pause mit Sprung im selben Zug, Seek im Lauf, Play nach einem Sprung im
    /// Ausklang (nach 0, 20, 100 und 300 Frames) und Key-Lock-Umschalten im Lauf.
    #[test]
    fn unter_keylock_knackt_kein_pfadwechsel_an_tonalem_material() {
        let mut zeilen = Vec::new();
        let mut verfehlt = Vec::new();
        for tempo in [1.0f64, 1.08] {
            for fall in PFAD_ABNAHME
                .iter()
                .copied()
                .chain([Pfadwechsel::Ende])
                .chain(PFAD_ABNAHME_DOPPELT)
            {
                let (max, mittel) = pfad_maximum(fall, tempo, PfadStand::Keiner);
                let grenze = pfad_grenze(fall, tempo);
                let anstieg = pfad_anstieg(pfad_hz(fall, tempo));
                zeilen.push(format!(
                    "Tempo {tempo}, {fall:?}: größter Sprung {max:.4}, im Mittel {mittel:.4} (natürlich {anstieg:.4}, Grenze {grenze:.4})"
                ));
                if max > grenze {
                    verfehlt.push(format!("Tempo {tempo}, {fall:?}: {max:.4} > {grenze:.4}"));
                }
            }
        }
        for z in &zeilen {
            eprintln!("Kanten: {z}");
        }
        assert!(
            verfehlt.is_empty(),
            "Ein Pfadwechsel unter Key-Lock springt über dem natürlichen Anstieg: {verfehlt:?}"
        );
    }

    /// * `WieRunde12` (weder Halte-Blende noch Leeren): jeder Wechsel zwischen den Pfaden springt, jeder Sprung steht
    ///   zu spät im Ausgang — alles rot, außer dem, was nie einen Pfad wechselt.
    /// * `OhneHalteBlende` (Leeren ohne Blende): dasselbe, und der Sprung im Lauf bricht auf null ein.
    /// * `OhneLeeren` (Halte-Blende ohne Leeren): Pause, Stop, Umschalten und Play ohne Sprung sind in Ordnung; rot
    ///   werden die Fälle, in denen der Block der alten Stelle klingt — der Sprung im Lauf und Play nach einem
    ///   Sprung.
    fn pfad_rot_erwartet(stand: PfadStand, fall: Pfadwechsel) -> bool {
        match stand {
            PfadStand::Keiner => false,
            PfadStand::WieRunde12 | PfadStand::OhneHalteBlende => true,
            PfadStand::OhneLeeren => matches!(
                fall,
                Pfadwechsel::SeekImLauf
                    | Pfadwechsel::DoppelsprungImLauf
                    | Pfadwechsel::PlayNachSprung(_)
                    | Pfadwechsel::SeekUndPlay(_)
            ),
            // Play auf ein laufendes Deck: nur die Fälle, in denen nach dem ersten Ereignis noch eine Halte-Blende läuft.
            PfadStand::PlayBeendetBlende => matches!(
                fall,
                Pfadwechsel::SeekUndPlay(_) | Pfadwechsel::PausePlayPlay(_)
            ),
            // Ein Sprung in eine laufende Blende, ohne dass der Dehner mitspielt: ohne Key-Lock und nach dem Ausschalten.
            PfadStand::DoppelsprungWieVorher => matches!(
                fall,
                Pfadwechsel::DoppelsprungOhneKeylock(_) | Pfadwechsel::KeylockAusUndSprung(_)
            ),
        }
    }

    #[test]
    fn die_abnahme_der_pfadwechsel_sieht_den_stand_ohne_reparatur_und_jede_haelfte_allein() {
        let mut zeilen = Vec::new();
        let mut verfehlt = Vec::new();
        for stand in [
            PfadStand::WieRunde12,
            PfadStand::OhneHalteBlende,
            PfadStand::OhneLeeren,
            PfadStand::Keiner,
        ] {
            for fall in PFAD_ABNAHME {
                let tempo = 1.0;
                let (max, mittel) = pfad_maximum(fall, tempo, stand);
                let grenze = pfad_grenze(fall, tempo);
                let rot = max > grenze;
                zeilen.push(format!(
                    "{stand:?}, {fall:?}: größter Sprung {max:.4}, im Mittel {mittel:.4} (Grenze {grenze:.4}) — {}",
                    if rot { "rot" } else { "grün" }
                ));
                let soll = pfad_rot_erwartet(stand, fall);
                if rot != soll {
                    verfehlt.push(format!(
                        "{stand:?}, {fall:?}: {} statt {} ({max:.4}, Grenze {grenze:.4})",
                        if rot { "rot" } else { "grün" },
                        if soll { "rot" } else { "grün" }
                    ));
                }
            }
        }
        for z in &zeilen {
            eprintln!("Pfadwechsel (Mutanten): {z}");
        }
        assert!(
            verfehlt.is_empty(),
            "Die Abnahme sieht den Zustand nicht, wie er ist: {verfehlt:?}"
        );
    }

    /// Der Weg des Betriebs läuft in `unter_keylock_knackt_kein_pfadwechsel_an_tonalem_material` über alle 64 Lagen.
    #[test]
    fn die_abnahme_sieht_den_stand_ohne_reparatur_und_jede_haelfte_allein() {
        let mut zeilen = Vec::new();
        let mut verfehlt = Vec::new();
        for stand in [
            PfadStand::WieRunde12,
            PfadStand::OhneHalteBlende,
            PfadStand::OhneLeeren,
            PfadStand::PlayBeendetBlende,
            PfadStand::DoppelsprungWieVorher,
            PfadStand::Keiner,
        ] {
            for fall in PFAD_ABNAHME_DOPPELT {
                let tempo = 1.0;
                let (max, mittel) = pfad_maximum_mit(fall, tempo, stand, 4);
                let grenze = pfad_grenze(fall, tempo);
                let rot = max > grenze;
                zeilen.push(format!(
                    "{stand:?}, {fall:?}: größter Sprung {max:.4}, im Mittel {mittel:.4} (Grenze {grenze:.4}) — {}",
                    if rot { "rot" } else { "grün" }
                ));
                let soll = pfad_rot_erwartet(stand, fall);
                if rot != soll {
                    verfehlt.push(format!(
                        "{stand:?}, {fall:?}: {} statt {} ({max:.4}, Grenze {grenze:.4})",
                        if rot { "rot" } else { "grün" },
                        if soll { "rot" } else { "grün" }
                    ));
                }
            }
        }
        for z in &zeilen {
            eprintln!("Doppelsprung (Mutanten): {z}");
        }
        assert!(
            verfehlt.is_empty(),
            "Die Abnahme sieht den Zustand nicht, wie er ist: {verfehlt:?}"
        );
    }

    /// Kontrollfälle: Was Halte-Blende und Leeren nicht berühren dürfen, bleibt Bit für Bit gleich.
    #[test]
    fn ohne_keylock_und_am_schleifenwrap_aendert_die_reparatur_kein_bit() {
        let folge = |keylock: bool,
                     tempo: f64,
                     schleife: Option<u64>,
                     stand: PfadStand,
                     wrap_alt: bool|
         -> Vec<f32> {
            let mut d = deck_mit(sinus_track(300_000, 440.0, 48_000));
            pfad_stand_setzen(&mut d, stand);
            if wrap_alt {
                d.wrap_modus = WrapModus::WieRunde13;
            }
            d.setze_pitch(tempo);
            d.setze_keylock(keylock);
            d.play();
            let mut aus = rendere_deck(&mut d, 8_000);
            if let Some(laenge) = schleife {
                // An der Stelle des Zeigers (eine Beatloop ohne Gitter): Der Zeiger springt nicht, die Schleife wickelt.
                let von = d.position();
                d.setze_loop(von, von + laenge);
                aus.extend(rendere_deck(&mut d, 20_000));
                d.loop_aus();
            }
            d.pause();
            aus.extend(rendere_deck(&mut d, 700));
            d.play();
            aus.extend(rendere_deck(&mut d, 3_000));
            d.suche(150_000);
            aus.extend(rendere_deck(&mut d, 3_000));
            d.pause();
            d.suche(10_000);
            aus.extend(rendere_deck(&mut d, 600));
            d.play();
            aus.extend(rendere_deck(&mut d, 2_000));
            d.stop();
            aus.extend(rendere_deck(&mut d, 2_000));
            aus
        };
        // Zwei Sprünge im Lauf ohne Key-Lock, `abstand` Frames auseinander.
        let doppel = |abstand: usize, stand: PfadStand| -> Vec<f32> {
            let mut d = deck_mit(zweiton_quelle());
            pfad_stand_setzen(&mut d, stand);
            d.play();
            let mut aus = rendere_deck(&mut d, 8_000);
            d.suche(PFAD_ZIEL);
            aus.extend(rendere_deck(&mut d, abstand));
            d.suche(PFAD_ZIEL + 50_000);
            aus.extend(rendere_deck(&mut d, 4_000));
            aus
        };
        let gleich = |a: &[f32], b: &[f32]| {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
        };
        for tempo in [1.0f64, 1.08] {
            // (1)
            let neu = folge(false, tempo, None, PfadStand::Keiner, false);
            let alt = folge(false, tempo, None, PfadStand::WieRunde12, false);
            assert!(
                gleich(&neu, &alt),
                "Tempo {tempo}: Ohne Key-Lock unterscheidet sich der Ausgang vom Gegenentwurf"
            );
            // (3)
            for laenge in [2_400u64, 4_817] {
                let neu = folge(false, tempo, Some(laenge), PfadStand::Keiner, false);
                let alt = folge(false, tempo, Some(laenge), PfadStand::Keiner, true);
                assert!(
                    gleich(&neu, &alt),
                    "Tempo {tempo}: Ohne Key-Lock unterscheidet sich der Wrap ({laenge} Frames) vom Gegenentwurf"
                );
            }
        }
        // (2) Der Wrap unter Key-Lock.
        let neu = folge(true, 1.0, Some(2_400), PfadStand::Keiner, true);
        let alt = folge(true, 1.0, Some(2_400), PfadStand::WieRunde12, true);
        let bis_schleife_aus = 8_000 + 20_000;
        assert!(
            gleich(&neu[..bis_schleife_aus], &alt[..bis_schleife_aus]),
            "Der Wrap einer Schleife unter Key-Lock ändert sich durch die Pfadwechsel"
        );
        // Positivkontrolle der Pfadwechsel: Unter Key-Lock unterscheiden sich die Folgen ab der Pause.
        assert!(
            !gleich(&neu, &alt),
            "Unter Key-Lock müssen sich gebauter Weg und Gegenentwurf unterscheiden"
        );
        // Positivkontrolle des Wraps: Der phasenunstetige Wrap unter Key-Lock ist mit der Blende am Eingang ein
        // anderer.
        let mit = folge(true, 1.0, Some(4_817), PfadStand::Keiner, false);
        let ohne = folge(true, 1.0, Some(4_817), PfadStand::Keiner, true);
        assert!(
            !gleich(&mit[..bis_schleife_aus], &ohne[..bis_schleife_aus]),
            "Der Wrap unter Key-Lock müsste sich vom Gegenentwurf unterscheiden"
        );
        // (4) Ein Doppelsprung ohne Key-Lock hinter der Blende des ersten ändert sich nicht; innerhalb schon.
        for abstand in [128usize, 500] {
            assert!(
                gleich(
                    &doppel(abstand, PfadStand::Keiner),
                    &doppel(abstand, PfadStand::DoppelsprungWieVorher)
                ),
                "Ein Doppelsprung {abstand} Frames auseinander (die Blende des ersten ist vorbei) ändert sich"
            );
        }
        assert!(
            !gleich(
                &doppel(20, PfadStand::Keiner),
                &doppel(20, PfadStand::DoppelsprungWieVorher)
            ),
            "Ein Doppelsprung innerhalb der Blende müsste sich vom Gegenentwurf unterscheiden"
        );
    }

    /// Der Ausgang um die Wraps einer Schleife unter Key-Lock: ein Sinus von `hz`, eine Schleife von `laenge` Frames,
    /// die an der Stelle des Zeigers beginnt, vier Runden lang. Das Fenster beginnt mit dem letzten Frame vor dem
    /// Einschalten der Schleife.
    fn wrap_fenster(tempo: f64, hz: f32, laenge: u64, lage: usize, modus: WrapModus) -> Vec<f32> {
        let mut d = deck_mit(sinus_track(300_000, hz, 48_000));
        d.wrap_modus = modus;
        d.setze_pitch(tempo);
        d.setze_keylock(true);
        d.play();
        let vor = PFAD_VORLAUF + lage * PFAD_SCHRITT;
        let mut aus = rendere_deck(&mut d, vor);
        let von = d.position();
        d.setze_loop(von, von + laenge);
        aus.extend(rendere_deck(&mut d, 4 * laenge as usize + 2_000));
        aus[vor - 1..].to_vec()
    }

    /// Der Effektivwert des Ausgangs hinter dem Einlauf (ab Frame 3 000 des Fensters), geteilt durch den des Tons: 1,0
    /// heisst, dass der Wrap dem Ton nichts nimmt. Eine Lage genügt — es ist ein Maß für die Dauer der Eingriffe, nicht für
    /// die Phase.
    fn wrap_energie(tempo: f64, hz: f32, laenge: u64, modus: WrapModus) -> f32 {
        let aus = wrap_fenster(tempo, hz, laenge, 0, modus);
        let rest = &aus[3_000..];
        (rest.iter().map(|x| x * x).sum::<f32>() / rest.len() as f32).sqrt()
            / std::f32::consts::FRAC_1_SQRT_2
    }

    /// Der größte und der mittlere Sprung um die Wraps, über alle [`PFAD_LAGEN`] Lagen.
    fn wrap_maximum(tempo: f64, hz: f32, laenge: u64, modus: WrapModus) -> (f32, f32) {
        let (mut max, mut summe) = (0.0f32, 0.0f32);
        for lage in 0..PFAD_LAGEN {
            let s = groesster_sprung(&wrap_fenster(tempo, hz, laenge, lage, modus));
            max = max.max(s);
            summe += s;
        }
        (max, summe / PFAD_LAGEN as f32)
    }

    /// Der Wrap einer Schleife unter Key-Lock klickt nicht.
    ///
    /// Eine Schleife, deren Länge und Ton teilerfremd sind (4 817 Frames bei 523 Hz: 52,48 Perioden), springt am Wrap um
    /// eine halbe Periode.
    ///
    /// Was der Dehner am Wrap braucht, entscheidet die Messung (alle vier Stände laufen an der phasenunstetigen
    /// Schleife).
    #[test]
    fn der_wrap_einer_schleife_unter_keylock_klickt_nicht() {
        let mut verfehlt = Vec::new();
        for tempo in [1.0f64, 1.08] {
            for (hz, laenge, art) in [
                (523.0f32, 4_817u64, "phasenunstetig"),
                (440.0, 2_400, "phasenstetig"),
            ] {
                let grenze = pfad_anstieg(hz) * 1.3 + 0.01;
                let staende: &[WrapModus] = if art == "phasenunstetig" {
                    &[
                        WrapModus::Kleben,
                        WrapModus::WieRunde13,
                        WrapModus::HalteAusgang,
                        WrapModus::LeerenUndHalten,
                    ]
                } else {
                    &[WrapModus::Kleben, WrapModus::WieRunde13]
                };
                for modus in staende.iter().copied() {
                    let (max, mittel) = wrap_maximum(tempo, hz, laenge, modus);
                    eprintln!(
                        "Wrap, Tempo {tempo}, {art} ({laenge} Frames, {hz} Hz), {modus:?}: größter Sprung {max:.4}, im Mittel {mittel:.4} (natürlich {:.4}, Grenze {grenze:.4})",
                        pfad_anstieg(hz)
                    );
                    if modus == WrapModus::Kleben && max > grenze {
                        verfehlt.push(format!(
                            "Tempo {tempo}, {art}: der gebaute Weg springt {max:.4} > {grenze:.4}"
                        ));
                    }
                    if modus == WrapModus::WieRunde13 && art == "phasenunstetig" && max <= grenze {
                        verfehlt.push(format!(
                            "Tempo {tempo}: der Gegenentwurf springt nur {max:.4} <= {grenze:.4} — der Fall sieht den Mangel nicht"
                        ));
                    }
                }
            }
        }
        // Was die Wege dem Ton nehmen (gemeldet): Die Blende am Eingang nimmt 128 Eingangsframes, das Leeren lässt den
        // Dehner neu anlaufen.
        for modus in [
            WrapModus::WieRunde13,
            WrapModus::Kleben,
            WrapModus::LeerenUndHalten,
        ] {
            eprintln!(
                "Wrap, phasenstetig (2400 Frames, 440 Hz), Tempo 1, {modus:?}: Effektivwert hinter dem Einlauf {:.4} des Tons",
                wrap_energie(1.0, 440.0, 2_400, modus)
            );
        }
        assert!(
            verfehlt.is_empty(),
            "Der Wrap einer Schleife unter Key-Lock: {verfehlt:?}"
        );
    }

    /// Was ein `Wsola::leere` im Callback kostet — gemeldet, nicht geprüft (eine Wanduhr ist kein Beleg; ein Test auf
    /// eine Zeit wäre nicht deterministisch). Es füllt rund 56 KiB mit Nullen und läuft einmal je Sprung unter Key-Lock,
    /// nie je Frame.
    #[test]
    fn die_kosten_eines_leerens_werden_gemeldet() {
        let mut w = Wsola::neu();
        let n = 20_000u32;
        let t = std::time::Instant::now();
        for i in 0..n {
            w.leere();
            w.schiebe(i as f32, 0.0);
        }
        let je = t.elapsed().as_secs_f64() * 1e6 / f64::from(n);
        eprintln!("Wsola::leere: {je:.2} µs je Aufruf (Testbau, opt-level 1)");
    }

    /// Die Fenster verschiedener Lagen, nur zum Nachlesen, wenn die Probe fällt.
    #[test]
    fn pfad_hilfen_rechnen_den_natuerlichen_anstieg() {
        assert!((pfad_anstieg(440.0) - 0.057_59).abs() < 1e-4);
        assert!((pfad_grenze(Pfadwechsel::Pause, 1.0) - (0.057_59 * 1.3 + 0.01)).abs() < 1e-4);
        assert_eq!(pfad_hz(Pfadwechsel::SeekImLauf, 1.08), 660.0);
        assert!((pfad_hz(Pfadwechsel::KeylockEin, 1.08) - 475.2).abs() < 1e-3);
    }

    /// Der größte Sprung zwischen Nachbarframes um das Einschalten einer Schleife, deren Anfang `abstand` Frames
    /// hinter dem Zeiger liegt (0: genau an der Stelle des Zeigers — der Normalfall einer Beatloop ohne Gitter).
    /// Ein 440-Hz-Sinus (Amplitude 1) läuft durch; das Fenster reicht 100 Frames vor und 500 hinter das Einschalten.
    fn einschalt_sprung(rate: u32, pitch: f64, laenge: u64, abstand: u64, mutant: bool) -> f32 {
        let (vorher, nachher) = einschalt_ausgang(rate, pitch, laenge, abstand, mutant, true);
        let mut fenster = vorher;
        fenster.extend(nachher);
        groesster_sprung(&fenster)
    }

    /// Der Ausgang um das Einschalten: die letzten 100 Frames davor und 500 danach. `mit_schleife` falsch ist der
    /// Lauf ohne Schleife (die Grundlinie, an der sich zeigt, ob das Einschalten den Klang ändert).
    fn einschalt_ausgang(
        rate: u32,
        pitch: f64,
        laenge: u64,
        abstand: u64,
        mutant: bool,
        mit_schleife: bool,
    ) -> (Vec<f32>, Vec<f32>) {
        let mut d = deck_mit(sinus_track(200_000, 440.0, rate));
        d.schleife_vergisst_beide_ringe = mutant;
        d.setze_pitch(pitch);
        d.play();
        let vorher = rendere_deck(&mut d, 6_000);
        let von = d.position().saturating_sub(abstand);
        if mit_schleife {
            d.setze_loop(von, von + laenge);
        }
        let nachher = rendere_deck(&mut d, 500);
        (vorher[vorher.len() - 100..].to_vec(), nachher)
    }

    /// Die Naht beim Einschalten einer Schleife an der Stelle des Zeigers. Im Gegenentwurf lässt `setze_loop`
    /// beide Ringe vergessen.
    ///
    /// Kontrollfälle: Liegt der Anfang der Schleife 500 Frames hinter dem Zeiger, ist jede Stützstelle im Inneren
    /// (die Fensterhälfte ist höchstens 240) — das Maß darf dort keine Naht sehen, in keinem Zustand.
    #[test]
    fn die_schleife_an_der_stelle_des_zeigers_schneidet_keine_naht_in_den_ausgang() {
        let natuerlich = |pitch: f64| std::f32::consts::TAU * 440.0 * pitch as f32 / GERAET;
        let mut zeilen = Vec::new();
        let mut verfehlt = Vec::new();
        let mut unterschiede = Vec::new();
        let mut mutant_findet = 0;
        for (rate, pitch) in [
            (48_000u32, 1.08f64),
            (44_100, 1.0),
            (44_100, 1.08),
            (96_000, 1.0),
        ] {
            let periode = f64::from(rate) / 440.0;
            let grenze = natuerlich(pitch) * 1.3 + 0.01;
            let (mut neu_max, mut alt_max) = (0.0f32, 0.0f32);
            // Gegenphase, Viertelphase, fast in Phase: das Schleifenende liegt um 0,5 / 0,25 / 0,1 Perioden daneben.
            for (name, bruch) in [
                ("Gegenphase", 0.5f64),
                ("Viertelphase", 0.25),
                ("fast in Phase", 0.1),
            ] {
                let laenge = (periode * (20.0 + bruch)).round() as u64;
                let neu = einschalt_sprung(rate, pitch, laenge, 0, false);
                let alt = einschalt_sprung(rate, pitch, laenge, 0, true);
                // Kontrollfall: alle Stützstellen innen — kein Zustand schneidet eine Naht.
                let innen = einschalt_sprung(rate, pitch, laenge, 500, false);
                let innen_alt = einschalt_sprung(rate, pitch, laenge, 500, true);
                zeilen.push(format!(
                    "{rate} Hz, Pitch {pitch}, {name} (Länge {laenge}): größter Sprung {neu:.4} (natürlich {:.4}, Grenze {grenze:.4}), \
                     Gegenentwurf {alt:.4}; Kontrollfall innen {innen:.4} / {innen_alt:.4}",
                    natuerlich(pitch)
                ));
                assert!(
                    innen <= grenze && innen_alt <= grenze,
                    "{rate} Hz, Pitch {pitch}, {name}: Kontrollfall (alle Stützstellen innen) zeigt eine Naht: {innen} / {innen_alt} (Grenze {grenze})"
                );
                if neu > grenze {
                    verfehlt.push(format!(
                        "{rate} Hz, Pitch {pitch}, {name}: {neu:.4} > {grenze:.4}"
                    ));
                }
                // Die Grundlinie: Mit dem warmen Ring ändert das Einschalten nichts am Klang, Bit für Bit — solange
                // die Schleife nicht wickelt (sie liegt hier weit voraus).
                let (_, ohne) = einschalt_ausgang(rate, pitch, laenge, 0, false, false);
                let (_, mit) = einschalt_ausgang(rate, pitch, laenge, 0, false, true);
                if !ohne
                    .iter()
                    .zip(&mit)
                    .all(|(a, b)| a.to_bits() == b.to_bits())
                {
                    unterschiede.push(format!("{rate} Hz, Pitch {pitch}, {name}"));
                }
                neu_max = neu_max.max(neu);
                alt_max = alt_max.max(alt);
            }
            if alt_max > grenze && alt_max > 1.3 * neu_max {
                mutant_findet += 1;
            }
        }
        for z in &zeilen {
            eprintln!("Beatloop-Naht: {z}");
        }
        assert!(
            verfehlt.is_empty(),
            "Beim Einschalten einer Schleife an der Stelle des Zeigers steht ein Sprung über dem natürlichen Anstieg: {verfehlt:?}"
        );
        assert!(
            unterschiede.is_empty(),
            "Das Einschalten der Schleife ändert den Klang (Bit für Bit gegen den Lauf ohne Schleife): {unterschiede:?}"
        );
        assert!(
            mutant_findet >= 3,
            "Der Mutant (beide Ringe vergessen) muss die Naht in mindestens drei der vier Zellen zeigen: {mutant_findet}"
        );
    }

    /// Wie oft fragt der Wandlerkern die Quelle je Ausgabeframe? Einmal je neuem Ring-Frame.
    ///
    /// Der Lesekopf hält einen Ring mit den zuletzt gelesenen Frames, der mitwandert; `Lesekopf::decke` ruft die Quelle
    /// (und mit ihr `schleifenindex`) nur für die Frames, die neu ins Fenster kommen — im Mittel `step` je
    /// Ausgabeframe, nicht die 60 bis 480 Taps.
    #[test]
    fn die_quelle_wird_je_neuem_ringframe_gefragt_nicht_je_tap() {
        for (rate, pitch) in [(44_100u32, 1.0f64), (96_000, 1.0), (48_000, 1.08)] {
            let mut d = deck_mit(sinus_track(300_000, 440.0, rate));
            d.setze_pitch(pitch);
            d.play();
            let _ = rendere_deck(&mut d, 2_000);
            // Die Schleife liegt weit voraus; der Sprung dorthin ist nach 128 Frames überblendet, der Ring warm.
            d.setze_loop(20_000, 150_000);
            let _ = rendere_deck(&mut d, 2_000);
            let vorher = INDEX_RUFE.with(std::cell::Cell::get);
            let _ = rendere_deck(&mut d, 10_000);
            let rufe = INDEX_RUFE.with(std::cell::Cell::get) - vorher;
            let schritt = f64::from(rate) / f64::from(GERAET as u32) * pitch;
            let soll = 10_000.0 * schritt;
            eprintln!(
                "Aufrufe je 10 000 Ausgabeframes: {rufe} (Schritt {schritt:.5}, erwartet {soll:.0}); je Tap wären es mindestens {}",
                60 * 10_000
            );
            assert!(
                (rufe as f64 - soll).abs() <= 0.01 * soll + 4.0,
                "{rate} Hz, Pitch {pitch}: {rufe} Aufrufe, erwartet {soll:.0} (einer je neuem Ring-Frame)"
            );
            assert!(
                (rufe as f64) < 10.0 * 10_000.0,
                "{rate} Hz, Pitch {pitch}: {rufe} Aufrufe — das wäre der Weg je Tap"
            );
        }
    }

    /// Der Rand der Schleife auch für kurze Schleifen: Die Schleife ist mindestens 512 Frames oder die ganze Datei
    /// lang (`setze_loop` klemmt auf die Länge der Datei) — eine Datei unter 512 Frames hat also eine kürzere. Dort
    /// bringt eine Länge einen Index am Rand nicht immer ins Innere (die Fensterhälfte reicht bis 240), und der
    /// Rückfall (`rem_euclid`) trägt die Abbildung vor dem Anfang. Das Ergebnis ist das von `rem_euclid` für jede
    /// Länge von 1 an — die Division ist hier erlaubt, nur falsch darf nichts werden.
    #[test]
    fn schleifenindex_ist_auch_fuer_schleifen_unter_der_mindestlaenge_die_alte_formel() {
        for laenge in [1i64, 2, 7, 100, 239, 240, 241, 300, 511] {
            let (von, bis) = (100_000i64, 100_000 + laenge);
            let alt = |i: i64| von + i.saturating_sub(von).rem_euclid(laenge);
            for i in (von - 480)..(bis + 480) {
                let soll = if i < von {
                    alt(i)
                } else if i >= bis {
                    bis - 1
                } else {
                    i
                };
                assert_eq!(
                    schleifenindex(i, Some((von, bis))),
                    soll,
                    "Länge {laenge}, Index {i}"
                );
            }
        }
    }

    /// Die Fensterhälfte des Wandlerkerns ist höchstens 240 Frames, die Schleife mindestens [`MIN_LOOP_FRAMES`] (512):
    /// Ein Index außerhalb liegt höchstens 240 daneben, eine Schleifenlänge bringt ihn ins Innere. Add oder Sub
    /// ersetzt `rem_euclid` (eine 64-Bit-Division je Stützstelle am Rand); `rem_euclid` bleibt der Rückfall für jeden
    /// Index vor dem Anfang, den eine Länge nicht ins Innere bringt.
    #[test]
    fn schleifenindex_am_rand_rechnet_ohne_division_und_wie_vorher() {
        let rufe = || REM_RUFE.with(std::cell::Cell::get);
        for laenge in [MIN_LOOP_FRAMES as i64, 513, 777, 4_000, 65_536] {
            // `von` liegt über jeder Länge der Liste: Eine Länge bringt `-5` dann nie ins Innere.
            let (von, bis) = (100_000i64, 100_000 + laenge);
            let schleife = Some((von, bis));
            let alt = |i: i64| von + i.saturating_sub(von).rem_euclid(laenge);
            let vorher = rufe();
            for i in (von - 240)..(bis + 240) {
                let soll = if i < von {
                    alt(i)
                } else if i >= bis {
                    bis - 1
                } else {
                    i
                };
                assert_eq!(
                    schleifenindex(i, schleife),
                    soll,
                    "Länge {laenge}, Index {i}"
                );
            }
            assert_eq!(
                rufe(),
                vorher,
                "Länge {laenge}: Der Rand der Schleife ruft die Division"
            );
            // Kontrolle: Weit vor dem Anfang greift der Rückfall — und das Ergebnis bleibt das von `rem_euclid`.
            let weit = [von - 10 * laenge - 7, -5, i64::MIN];
            for i in weit {
                assert_eq!(
                    schleifenindex(i, schleife),
                    alt(i),
                    "Länge {laenge}, Index {i} (Rückfall)"
                );
            }
            assert_eq!(
                rufe(),
                vorher + weit.len() as u32,
                "Länge {laenge}: Der Rückfall wird gebraucht, und der Zähler sieht ihn"
            );
            // Weit hinter dem Ende hält das letzte Frame — ohne Division, bis an die Obergrenze des Wertebereichs.
            let nachher = rufe();
            for i in [bis + 3 * laenge + 1, i64::MAX] {
                assert_eq!(
                    schleifenindex(i, schleife),
                    bis - 1,
                    "Länge {laenge}, Index {i} (hinter dem Ende)"
                );
            }
            assert_eq!(
                rufe(),
                nachher,
                "Länge {laenge}: Hinter dem Ende wird nicht dividiert"
            );
        }
        // Ohne Schleife bleibt der Index; eine entartete Schleife (Länge 0) fällt auf ihren Anfang.
        assert_eq!(schleifenindex(-3, None), -3);
        assert_eq!(schleifenindex(5, Some((10, 10))), 10);
        assert_eq!(schleifenindex(15, Some((10, 10))), 10);
    }

    /// Stellt die Weiche der Fortsetzung hinter dem Schleifenende (nur der Test sieht sie).
    fn naht_stellen(naht: NahtRechts) {
        NAHT_RECHTS.with(|c| c.set(naht));
    }

    /// Der Ausgang um die Wraps einer Schleife an einer Quelle der Rate `rate` — mit Ratenwandlung, wo `rate` nicht
    /// 48 000 ist, und ohne Key-Lock auch bei 48 000 mit Tempo ungleich 1 (der Wandlerkern liest dann statt der
    /// bitgleichen Durchreichung). Wie [`wrap_fenster`]: ein Sinus von `hz`, eine Schleife von `laenge` Quellframes, die an
    /// der Stelle des Zeigers beginnt; das Fenster beginnt mit dem letzten Frame vor dem Einschalten und reicht über
    /// zwei Umläufe. `lage` verschiebt die Stelle im Dehnerblock und die Phase des Tons.
    fn wrap_fenster_rate(
        rate: u32,
        tempo: f64,
        keylock: bool,
        hz: f32,
        laenge: u64,
        lage: usize,
    ) -> Vec<f32> {
        let mut d = deck_mit(sinus_track(200_000, hz, rate));
        d.setze_pitch(tempo);
        d.setze_keylock(keylock);
        d.play();
        let vor = PFAD_VORLAUF + lage * PFAD_SCHRITT;
        let mut aus = rendere_deck(&mut d, vor);
        let von = d.position();
        d.setze_loop(von, von + laenge);
        // Ein Umlauf in Ausgabeframes: Quellframes durch (Rate / Geräterate · Tempo) — mit und ohne Key-Lock dieselbe
        // Rechnung (unter Key-Lock macht der Dehner das Tempo, der Leser liefert ihm `tempo` Frames je Ausgabeframe).
        let schritt = f64::from(rate) / f64::from(GERAET as u32) * tempo;
        let umlauf = (laenge as f64 / schritt) as usize;
        aus.extend(rendere_deck(&mut d, 2 * umlauf + 2_500));
        aus[vor - 1..].to_vec()
    }

    /// Eine Länge, die an einem Ton `hz` der Rate `rate` um `bruch` Perioden neben einer ganzen Zahl liegt und mindestens
    /// `ab` Frames lang ist: `bruch` 0,5 ist die Gegenphase (die schlechteste Naht: der Wrap springt um die doppelte
    /// Amplitude), 0 die phasenstetige Schleife (keine Naht im Material).
    fn naht_laenge(rate: u32, hz: f32, ab: u64, bruch: f64) -> u64 {
        let periode = f64::from(rate) / f64::from(hz);
        let n = (ab as f64 / periode - bruch).ceil().max(1.0);
        ((n + bruch) * periode).round() as u64
    }

    /// Der größte Sprung um die Wraps über `lagen` Lagen — mit der gewählten Fortsetzung hinter dem Schleifenende.
    fn wrap_rate_maximum(
        naht: NahtRechts,
        rate: u32,
        tempo: f64,
        keylock: bool,
        hz: f32,
        laenge: u64,
        lagen: usize,
    ) -> f32 {
        naht_stellen(naht);
        let max = (0..lagen)
            .map(|lage| {
                groesster_sprung(&wrap_fenster_rate(rate, tempo, keylock, hz, laenge, lage))
            })
            .fold(0.0f32, f32::max);
        naht_stellen(NahtRechts::Haelt);
        max
    }

    /// Ohne Key-Lock wandert die Tonhöhe mit dem Tempo.
    fn wrap_rate_grenze(hz: f32, tempo: f64, keylock: bool) -> f32 {
        let klingt = if keylock { hz } else { hz * tempo as f32 };
        pfad_anstieg(klingt) * 1.3 + 0.01
    }

    /// Bei einer Quellrate ungleich der Geräterate (44,1 kHz an 48 kHz) und bei 48 kHz ohne Key-Lock mit Tempo ungleich
    /// 1 liest der Wandlerkern einige Frames vor dem Wrap über die Naht (periodische Fortsetzung hinter dem
    /// Schleifenende): Eine Länge, die kein Vielfaches der Periode ist, hat dort eine Kante im Material, und sie
    /// erscheint bandbegrenzt im Ausgang (Ringen ab rund 14 Frames davor), wo keine Blende sie trifft. Hinter dem Ende
    /// hält deshalb das letzte Frame; das schiebt die Kante in den Sprung des Zeigers selbst.
    ///
    /// Kontrollfall: 48 kHz mit Key-Lock und Tempo 1,0 (Durchreichung ohne Wandlerkern: die Abbildung wird nie gerufen)
    /// ist mit beiden Fortsetzungen Bit für Bit gleich.
    #[test]
    fn der_wrap_bei_ratenwandlung_klickt_nicht() {
        let mut verfehlt = Vec::new();
        let (mut zellen, mut mutant_sieht) = (0, 0);
        // (Quellrate, Key-Lock, Tempo): die Fälle, mit Ratenwandlung oder Tempo ungleich 1 ohne Key-Lock.
        for (rate, keylock, tempo) in [
            (44_100u32, true, 1.0f64),
            (44_100, true, 1.08),
            (44_100, false, 1.0),
            (44_100, false, 1.08),
            (48_000, false, 1.08),
            (96_000, true, 1.0),
        ] {
            for hz in [110.0f32, 523.0] {
                for ab in [600u64, 4_800] {
                    let laenge = naht_laenge(rate, hz, ab, 0.5);
                    let grenze = wrap_rate_grenze(hz, tempo, keylock);
                    let neu =
                        wrap_rate_maximum(NahtRechts::Haelt, rate, tempo, keylock, hz, laenge, 12);
                    let alt = wrap_rate_maximum(
                        NahtRechts::Periodisch,
                        rate,
                        tempo,
                        keylock,
                        hz,
                        laenge,
                        12,
                    );
                    eprintln!(
                        "Wrap bei Ratenwandlung: {rate} Hz, Key-Lock {keylock}, Tempo {tempo}, {hz} Hz, Länge {laenge}: \
                         gebauter Weg {neu:.4}, periodischer Weg {alt:.4} (Grenze {grenze:.4}, Verhältnis {:.1})",
                        alt / grenze
                    );
                    zellen += 1;
                    if neu > grenze {
                        verfehlt.push(format!(
                            "{rate} Hz, Key-Lock {keylock}, Tempo {tempo}, {hz} Hz, Länge {laenge}: {neu:.4} > {grenze:.4}"
                        ));
                    }
                    if alt > grenze {
                        mutant_sieht += 1;
                    }
                }
            }
        }
        assert!(
            verfehlt.is_empty(),
            "Der Wrap bei Ratenwandlung springt über dem natürlichen Anstieg: {verfehlt:?}"
        );
        assert!(
            mutant_sieht * 5 >= zellen * 4,
            "Der periodische Weg zeigt den Mangel nur in {mutant_sieht} von {zellen} Zellen — das Maß sieht ihn nicht"
        );
        // Kontrollfall: Ohne Wandlerkern (48 kHz, Key-Lock, Tempo 1,0) wird die Abbildung nie gerufen — Bit für Bit gleich.
        for (hz, ab) in [(523.0f32, 4_800u64), (110.0, 600)] {
            let laenge = naht_laenge(48_000, hz, ab, 0.5);
            let fenster = |naht: NahtRechts| {
                naht_stellen(naht);
                let v = wrap_fenster_rate(48_000, 1.0, true, hz, laenge, 5);
                naht_stellen(NahtRechts::Haelt);
                v
            };
            let (neu, alt) = (fenster(NahtRechts::Haelt), fenster(NahtRechts::Periodisch));
            assert!(
                neu.len() == alt.len()
                    && neu
                        .iter()
                        .zip(&alt)
                        .all(|(a, b)| a.to_bits() == b.to_bits()),
                "48 kHz mit Key-Lock und Tempo 1,0 ({hz} Hz, Länge {laenge}) unterscheidet sich vom periodischen Weg"
            );
        }
    }

    /// Der Effektivwert hinter dem Einlauf, geteilt durch den des Tons, mit dem gehaltenen letzten Frame und mit der
    /// periodischen Fortsetzung; die Zahlen werden gemeldet, geprüft wird, dass das Halten dem Ton höchstens 0,5 dB
    /// mehr nimmt als die Fortsetzung.
    #[test]
    fn die_reparatur_des_wraps_nimmt_einer_phasenstetigen_schleife_nicht_mehr_als_einen_halben_dezibel()
     {
        for (rate, keylock, tempo) in [
            (44_100u32, false, 1.0f64),
            (44_100, true, 1.0),
            (48_000, false, 1.08),
        ] {
            let hz = 440.0f32;
            let laenge = naht_laenge(rate, hz, 2_400, 0.0);
            let energie = |naht: NahtRechts| {
                naht_stellen(naht);
                let aus = wrap_fenster_rate(rate, tempo, keylock, hz, laenge, 0);
                naht_stellen(NahtRechts::Haelt);
                let rest = &aus[3_000..];
                (rest.iter().map(|x| x * x).sum::<f32>() / rest.len() as f32).sqrt()
                    / std::f32::consts::FRAC_1_SQRT_2
            };
            let (neu, alt) = (energie(NahtRechts::Haelt), energie(NahtRechts::Periodisch));
            let db = 20.0 * (neu / alt).log10();
            eprintln!(
                "Wrap, phasenstetig ({rate} Hz, Key-Lock {keylock}, Tempo {tempo}, Länge {laenge}): Effektivwert gebauter Weg {neu:.4}, periodischer Weg {alt:.4} ({db:+.3} dB)"
            );
            assert!(
                db > -0.5,
                "{rate} Hz, Key-Lock {keylock}, Tempo {tempo}: Der gebaute Weg nimmt dem Ton {db:.3} dB gegen den periodischen Weg"
            );
        }
    }

    /// Die große Matrix: drei Töne, Tempi 0,5 bis 2,0, fünf Längen, 40 Lagen, 44,1 kHz mit und ohne Key-Lock und
    /// 48 kHz ohne. Nur auf Verlangen (`--ignored`): rund eine Minute.
    #[test]
    #[ignore = "die große Matrix (rund eine Minute); der Test oben fährt eine Teilmenge"]
    fn der_wrap_bei_ratenwandlung_die_grosse_matrix() {
        let (mut zellen, mut alt_drueber, mut neu_drueber, mut hoechst) = (0, 0, 0, 0.0f32);
        for (rate, keylock) in [(44_100u32, true), (44_100, false), (48_000, false)] {
            for tempo in [0.5f64, 1.0, 1.08, 2.0] {
                if rate == 48_000 && tempo == 1.0 {
                    continue; // Durchreichung ohne Kern: keine Naht im Leser.
                }
                for hz in [110.0f32, 523.0, 1_760.0] {
                    for ab in [512u64, 2_400, 4_800, 12_000, 24_000] {
                        let laenge = naht_laenge(rate, hz, ab, 0.5);
                        let grenze = wrap_rate_grenze(hz, tempo, keylock);
                        let neu = wrap_rate_maximum(
                            NahtRechts::Haelt,
                            rate,
                            tempo,
                            keylock,
                            hz,
                            laenge,
                            40,
                        );
                        let alt = wrap_rate_maximum(
                            NahtRechts::Periodisch,
                            rate,
                            tempo,
                            keylock,
                            hz,
                            laenge,
                            40,
                        );
                        zellen += 1;
                        alt_drueber += usize::from(alt > grenze);
                        neu_drueber += usize::from(neu > grenze);
                        hoechst = hoechst.max(neu / grenze);
                        if neu > grenze {
                            eprintln!(
                                "ÜBER DER GRENZE: {rate} Hz, Key-Lock {keylock}, Tempo {tempo}, {hz} Hz, Länge {laenge}: {neu:.4} > {grenze:.4} (periodischer Weg {alt:.4})"
                            );
                        }
                    }
                }
            }
        }
        eprintln!(
            "Matrix: {zellen} Zellen; periodischer Weg über der Grenze: {alt_drueber}, gebauter Weg: {neu_drueber} (höchstes Verhältnis des gebauten Wegs {hoechst:.2})"
        );
        assert_eq!(
            neu_drueber, 0,
            "Der gebaute Weg liegt in {neu_drueber} von {zellen} Zellen über der Grenze"
        );
    }
    #[test]
    fn keylock_eof_dauert_bis_zur_ausgabe_auch_an_fenster_und_ratengrenzen() {
        for rate in [44_100, 48_000, 96_000] {
            for frames in [1, 511, 513, 1_025, 4_093] {
                for tempo in [0.5, 0.92, 1.0, 1.08, 2.0] {
                    let mut d = deck_mit(gleichwert_track(frames, 0.25, rate));
                    d.setze_keylock(true);
                    d.setze_pitch(tempo);
                    d.play();
                    let ideal =
                        (frames as f64 / (rate as f64 / GERAET as f64 * tempo)).ceil() as usize;
                    let ende = (1..=ideal + 2)
                        .find(|_| {
                            let _ = d.naechster_frame();
                            d.am_ende()
                        })
                        .expect("Keylock muss die nominelle Ausgabe beenden");
                    assert!(
                        ende.abs_diff(ideal) <= 1,
                        "rate={rate}, frames={frames}, tempo={tempo}: {ende} statt {ideal}"
                    );
                    assert_eq!(d.position(), frames as u64);
                    assert!(!d.laeuft());
                    assert_eq!(d.keylock_deckel(), 0);
                    assert_eq!(d.stream_unterlaeufe(), 0);
                }
            }
        }
    }

    #[test]
    fn keylock_pcm_bis_zum_ende_ist_dieselbe_offline_warpquelle() {
        let frames = 48_003;
        let quelle = sinus_track(frames, 440.0, 48_000);
        for dehnung in [0.9375, 1.0, 1.0625] {
            let tempo = 1.0 / dehnung;
            let faktor = 1.0 / tempo;
            let ideal = (frames as f64 / tempo).ceil() as usize;
            let kopie = crate::schnitt_warp::dehne(&quelle, faktor);
            let mut referenz = Wsola::neu();
            referenz.setze_dehnung(faktor);
            let mut eingang = 0;
            let mut d = deck_mit(Arc::clone(&quelle));
            d.setze_keylock(true);
            d.setze_pitch(tempo);
            d.play();
            // Nur die Deckhuelle neutralisieren: der reale Leser und WSOLA
            // rechnen weiterhin exakt wie im Produkt, einschliesslich EOF.
            d.huelle.setze_sofort(1.0);
            let mut ende = None;
            for i in 0..ideal {
                // Unabhaengiger echter DSP-Lauf bis ceil, auch wenn die Offline-Warpkopie bei
                // round einen Frame weniger hat.
                loop {
                    let fehlt = referenz.braucht();
                    if fehlt == 0 {
                        break;
                    }
                    for _ in 0..fehlt {
                        let frame = if eingang < frames {
                            quelle.frame(eingang)
                        } else {
                            (0.0, 0.0)
                        };
                        referenz.schiebe(frame.0, frame.1);
                        eingang += 1;
                    }
                }
                let soll = referenz.hole();
                if i < kopie.frames() {
                    assert_eq!(
                        soll,
                        kopie.frame(i),
                        "Offline-Prefix dehnung={dehnung}, frame={i}"
                    );
                }
                let live = d.naechster_frame();
                assert_eq!(
                    live, soll,
                    "ganzer nomineller Ausgang dehnung={dehnung}, frame={i}"
                );
                if ende.is_none() && d.am_ende() {
                    ende = Some(i + 1);
                }
            }
            assert_eq!(
                ende,
                Some(ideal),
                "erstes Ende bleibt an seiner wirklichen Ausgabezeit"
            );
        }
    }

    #[test]
    fn keylock_programmende_erhaelt_den_bestehenden_deckausklang() {
        let mut d = deck_mit(gleichwert_track(4_093, 0.5, 48_000));
        d.setze_keylock(true);
        d.play();
        d.huelle.setze_sofort(1.0);
        for n in 1..=4_093 {
            let _ = d.naechster_frame();
            assert_eq!(d.am_ende(), n == 4_093);
        }
        assert!(
            d.naechster_frame().0 > 0.0,
            "die Huelle darf nicht hart abgeschnitten sein"
        );
        for _ in 0..10_000 {
            let _ = d.naechster_frame();
        }
        assert!(d.steht());
        assert_eq!(d.naechster_frame(), (0.0, 0.0));
    }

    #[test]
    fn pause_play_am_vorgelesenen_ende_erhaelt_den_restblock_und_seek_verwirft_ihn() {
        let mut d = deck_mit(gleichwert_track(4_093, 0.25, 48_000));
        d.setze_keylock(true);
        d.play();
        let vor = (1..4_093)
            .find(|_| {
                let _ = d.naechster_frame();
                d.keylock_quellende.is_some()
            })
            .expect("Vorausleser muss EOF vor der letzten Ausgabe erreichen");
        assert!(!d.am_ende() && d.laeuft());
        assert_eq!(d.position(), 4_093);
        let endstelle = d.keylock_quellende;
        let ausgegeben = d.wsola.ausgegebene_quellzeit();
        d.pause();
        for _ in 0..256 {
            let _ = d.naechster_frame();
        }
        assert_eq!(d.keylock_quellende, endstelle);
        assert_eq!(d.wsola.ausgegebene_quellzeit(), ausgegeben);
        d.play();
        for n in vor + 1..=4_093 {
            let _ = d.naechster_frame();
            assert_eq!(d.am_ende(), n == 4_093);
        }
        d.suche(0);
        assert_eq!(d.keylock_quellende, None);
        assert_eq!(d.wsola.ausgegebene_quellzeit(), None);
        d.play();
        let _ = d.naechster_frame();
        assert!(!d.am_ende());
        d.setze_keylock(false);
        assert_eq!(d.keylock_quellende, None);
        d.stop();
        assert_eq!(d.position(), 0);
    }

    #[test]
    fn loop_am_dateiende_hat_vorrang_und_loopaus_bindet_das_wirkliche_eof() {
        let mut d = deck_mit(gleichwert_track(4_093, 0.25, 48_000));
        d.setze_keylock(true);
        d.setze_loop(0, 4_093);
        d.play();
        for _ in 0..12_000 {
            let _ = d.naechster_frame();
            assert!(!d.am_ende() && d.laeuft());
            assert_eq!(d.keylock_quellende, None);
        }
        d.loop_aus();
        assert!((0..8_192).any(|_| {
            let _ = d.naechster_frame();
            d.am_ende()
        }));
        let endstelle = d
            .keylock_quellende
            .expect("EOF muss nach Loopaus erfasst werden");
        assert!(
            endstelle > 4_093.0,
            "Loop-Wraps haben den Dehner nicht geleert"
        );
        assert!(d.wsola.ausgegebene_quellzeit().unwrap() >= endstelle);
        assert_eq!(d.stream_unterlaeufe(), 0);
    }

    #[test]
    fn tempowechsel_nach_vorgelesenem_eof_datiert_keinen_restblock_um() {
        let mut d = deck_mit(gleichwert_track(4_093, 0.25, 48_000));
        d.setze_keylock(true);
        d.play();
        for _ in 0..3_001 {
            let _ = d.naechster_frame();
        }
        assert!(d.keylock_quellende.is_some() && !d.am_ende());
        d.setze_pitch(2.0);
        // Der laufende Block endet weiterhin bei 3072 mit Tempo 1.
        // Die 1021 verbleibenden Eingangsframes brauchen danach ceil(1021/2)=511 Ausgaben.
        let erwartet = 3_072 + 511;
        for n in 3_002..=erwartet {
            let _ = d.naechster_frame();
            assert_eq!(d.am_ende(), n == erwartet);
        }
    }

    #[test]
    fn quellenwechsel_verwirft_eine_vorgelesene_keylock_endstelle() {
        let mut d = deck_mit(gleichwert_track(4_093, 0.25, 48_000));
        d.setze_keylock(true);
        d.play();
        for _ in 0..3_001 {
            let _ = d.naechster_frame();
        }
        assert!(d.keylock_quellende.is_some() && !d.am_ende());
        assert!(d.lade(gleichwert_track(6_001, 0.5, 44_100)).is_some());
        assert_eq!(d.keylock_quellende, None);
        d.play();
        let ideal = (6_001.0_f64 / (44_100.0 / 48_000.0)).ceil() as usize;
        let ende = (1..=ideal + 2)
            .find(|_| {
                let _ = d.naechster_frame();
                d.am_ende()
            })
            .expect("neue Quelle endet an ihrer eigenen Ausgabezeit");
        assert!(ende.abs_diff(ideal) <= 1);
        assert_eq!(d.position(), 6_001);
        assert!(d.entlade().is_some());
        assert_eq!(d.keylock_quellende, None);
        assert!(!d.hat_track());
    }
    // Nahtweiche und Grenze sind die der grossen Matrix.
    fn langsamer_wrap_fenster(
        rate: u32,
        tempo: f64,
        keylock: bool,
        laenge: u64,
        lage: usize,
        wie_vorher: bool,
    ) -> (Vec<f32>, Vec<usize>, u64, u64) {
        let mut d = deck_mit(sinus_track(200_000, 110.0, rate));
        d.wrap_blende_wie_vorher = wie_vorher;
        d.setze_pitch(tempo);
        d.setze_keylock(keylock);
        d.play();
        let vor = PFAD_VORLAUF + lage * PFAD_SCHRITT;
        let einlauf = rendere_deck(&mut d, vor);
        let von = d.position();
        d.setze_loop(von, von + laenge);
        let schritt = f64::from(rate) / f64::from(GERAET as u32) * tempo;
        let umlauf = (laenge as f64 / schritt) as usize;
        let mut aus = Vec::with_capacity(2 * umlauf + 2_501);
        aus.push(einlauf[vor - 1]);
        let mut wraps = Vec::new();
        for _ in 0..2 * umlauf + 2_500 {
            let vorher = d.position();
            aus.push(d.naechster_frame().0);
            if d.position() < vorher {
                // Der zuletzt ausgegebene Frame wickelte. Dieser Index ist
                // der erste Frame danach, an dem die Halte-Blende beginnt.
                wraps.push(aus.len());
            }
        }
        (aus, wraps, d.position(), d.frac.to_bits())
    }

    #[test]
    fn langsamer_wrap_haelt_die_unveraenderte_originalgrenze() {
        // Zwei Kohorten mit je 40 Lagen: 160 Decklaeufe statt 13200 der grossen Matrix,
        // mit derselben Schwelle.
        for rate in [44_100u32, 48_000] {
            let laenge = naht_laenge(rate, 110.0, 2_400, 0.5);
            let grenze = wrap_rate_grenze(110.0, 0.5, false);
            let (mut max_neu, mut max_alt, mut alt_sieht) = (0.0f32, 0.0f32, 0usize);
            for lage in 0..40 {
                let (neu, wraps_neu, pos_neu, frac_neu) =
                    langsamer_wrap_fenster(rate, 0.5, false, laenge, lage, false);
                let (alt, wraps_alt, pos_alt, frac_alt) =
                    langsamer_wrap_fenster(rate, 0.5, false, laenge, lage, true);
                assert_eq!(wraps_neu, wraps_alt, "Raten-/Loopuhr muss gleich bleiben");
                assert_eq!((pos_neu, frac_neu), (pos_alt, frac_alt));
                assert_eq!(neu.len(), alt.len());
                assert!(
                    wraps_alt.len() >= 2,
                    "zwei tatsaechliche Wraps sind erforderlich"
                );
                let erster = wraps_alt[0];
                assert!(
                    neu[..erster]
                        .iter()
                        .zip(&alt[..erster])
                        .all(|(a, b)| a.to_bits() == b.to_bits()),
                    "vor dem ersten Wrap darf sich kein PCM aendern"
                );
                let (sprung_alt, wo_alt) = alt
                    .windows(2)
                    .enumerate()
                    .map(|(i, w)| ((w[1] - w[0]).abs(), i + 1))
                    .fold((0.0f32, 0usize), |m, p| if p.0 > m.0 { p } else { m });
                let sprung_neu = groesster_sprung(&neu);
                max_neu = max_neu.max(sprung_neu);
                max_alt = max_alt.max(sprung_alt);
                assert!(neu.iter().all(|x| x.is_finite()));
                assert!(neu.iter().any(|x| x.abs() > 0.5), "Stille ist kein Erfolg");
                assert!(
                    sprung_neu <= grenze,
                    "{rate} Hz/Lage {lage}: Sprung {sprung_neu} > Grenze {grenze}"
                );
                if sprung_alt > grenze {
                    alt_sieht += 1;
                    assert!(
                        wraps_alt
                            .iter()
                            .any(|w| *w <= wo_alt && wo_alt <= *w + BLENDE_FRAMES as usize),
                        "{rate} Hz/Lage {lage}: Maximum des Gegenentwurfs {wo_alt} liegt nicht hinter einem Wrap: {wraps_alt:?}"
                    );
                }
            }
            eprintln!(
                "TONHOEHE langsamer Wrap: {rate} Hz, 110 Hz, Tempo0.5, Laenge{laenge}, 40Lagen: Gegenentwurf {max_alt}, Deck {max_neu}, Grenze {grenze}, Gegenentwurf darueber {alt_sieht}"
            );
            assert!(
                max_alt > grenze && alt_sieht > 0,
                "der Gegenentwurf muss den Mangel zeigen"
            );
        }
    }

    #[test]
    fn wrap_dauer_aendert_normale_und_keylock_pfade_keinen_pcm_frame() {
        for (rate, keylock, tempo) in [
            (44_100u32, false, 1.0f64),
            (48_000, false, 1.08),
            (48_000, false, 2.0),
            (44_100, true, 0.5),
            (48_000, true, 1.0),
        ] {
            let laenge = naht_laenge(rate, 110.0, 2_400, 0.5);
            let (neu, wn, pn, fn_) = langsamer_wrap_fenster(rate, tempo, keylock, laenge, 0, false);
            let (alt, wa, pa, fa) = langsamer_wrap_fenster(rate, tempo, keylock, laenge, 0, true);
            assert_eq!((wn, pn, fn_), (wa, pa, fa));
            assert_eq!(neu.len(), alt.len());
            assert!(
                neu.iter()
                    .zip(&alt)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{rate} Hz/Keylock {keylock}/Tempo {tempo}: unbetroffener Pfad aendert PCM"
            );
        }
    }

    #[test]
    fn wrap_dauer_bleibt_im_lauf_fest_und_ein_seek_nimmt_wieder_128() {
        let mut d = deck_mit(sinus_track(20_000, 110.0, 48_000));
        d.setze_pitch(0.5);
        d.play();
        let _ = rendere_deck(&mut d, PFAD_VORLAUF);
        let von = d.position();
        d.setze_loop(von, von + 2_400);
        let mut gewickelt = false;
        for _ in 0..5_000 {
            let vorher = d.position();
            let _ = d.naechster_frame();
            if d.position() < vorher {
                gewickelt = true;
                break;
            }
        }
        assert!(
            gewickelt,
            "echter Wrap muss innerhalb der nominalen 4800 Frames kommen"
        );
        assert_eq!((d.blende_rest, d.blende_laenge), (256, 256));
        let _ = rendere_deck(&mut d, 17);
        d.setze_pitch(0.75);
        assert_eq!(
            (d.blende_rest, d.blende_laenge),
            (239, 256),
            "Pitchwechsel darf keinen neuen Blendnenner in den laufenden Uebergang setzen"
        );
        let _ = rendere_deck(&mut d, 64);
        assert_eq!((d.blende_rest, d.blende_laenge), (175, 256));
        let halt = d.letzter_stream_frame;
        d.suche(von + 400);
        assert_eq!((d.blende_rest, d.blende_laenge), (128, 128));
        assert_eq!(
            d.blende_halt, halt,
            "zweiter Sprung haelt den tatsaechlichen letzten Wert"
        );
        assert_eq!(d.naechster_frame(), halt);
        d.setze_keylock(true);
        assert_eq!((d.blende_rest, d.blende_laenge), (128, 128));
        let _ = d.entlade();
        assert_eq!(d.blende_rest, 0);

        // Eine kurze ganze Datei darf durch das Dehnen keine laengere Blende bekommen als
        // die normalen 128 Frames.
        let mut kurz = deck_mit(sinus_track(100, 110.0, 48_000));
        kurz.setze_pitch(0.5);
        kurz.setze_loop(0, 100);
        kurz.play();
        let _ = rendere_deck(&mut kurz, 200);
        assert_eq!((kurz.blende_rest, kurz.blende_laenge), (128, 128));
    }

    #[test]
    fn langsamer_wrap_ist_ueber_hostblockgrenzen_pcm_gleich() {
        let quelle = sinus_track(30_000, 110.0, 44_100);
        let lauf = |block: usize| {
            let mut d = deck_mit(Arc::clone(&quelle));
            d.setze_pitch(0.5);
            d.play();
            let _ = rendere_deck(&mut d, PFAD_VORLAUF);
            let von = d.position();
            d.setze_loop(von, von + 2_606);
            let mut aus = Vec::new();
            while aus.len() < 15_000 {
                let n = block.min(15_000 - aus.len());
                aus.extend(rendere_deck(&mut d, n));
            }
            assert_eq!(d.stream_unterlaeufe(), 0);
            (aus, d.position(), d.frac.to_bits())
        };
        let (bezug, pos, frac) = lauf(15_000);
        assert!(bezug.iter().any(|x| x.abs() > 0.5));
        for block in [64usize, 480, 1_024] {
            let (pcm, p, f) = lauf(block);
            assert_eq!((p, f), (pos, frac));
            assert_eq!(pcm.len(), bezug.len());
            assert!(
                pcm.iter()
                    .zip(&bezug)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "Block {block}: laufende Deckblende verliert PCM-Identitaet"
            );
        }
    }

    // -- Die gehörte Stelle und das mitlaufende Sprungziel -------------------------------------

    /// Ein laufendes Deck ab `start`.
    fn laufendes_deck(quelle: &GeteilterTrack, keylock: bool, tempo: f64, start: u64) -> Deck {
        let mut d = deck_mit(Arc::clone(quelle));
        d.setze_keylock(keylock);
        d.setze_pitch(tempo);
        d.suche(start);
        d.play();
        d
    }

    /// Lässt mehrere Decks gleich lange laufen.
    fn laufe_zusammen(decks: &mut [&mut Deck], frames: usize) {
        for _ in 0..frames {
            for d in decks.iter_mut() {
                let _ = d.naechster_frame();
            }
        }
    }

    /// Wie weit zwei Stellen auseinanderliegen, in Millisekunden der Quelle.
    fn abstand_ms(d: &Deck, a: f64, b: f64) -> f64 {
        (a - b).abs() * 1_000.0 / f64::from(d.track_rate())
    }

    /// Wie weit `ist` von `soll` entfernt ist, wenn beide in einem Raster umlaufen — in Frames.
    fn im_raster(ist: f64, soll: f64, raster: f64) -> f64 {
        ((ist - soll + raster / 2.0).rem_euclid(raster) - raster / 2.0).abs()
    }

    /// Zwei gleiche Decks liegen übereinander, auch wenn nur eines Key-Lock hat: drei Quellraten, drei Tempi, zwei
    /// Sekunden lang.
    #[test]
    fn die_gehoerte_stelle_ist_mit_und_ohne_keylock_dieselbe() {
        for rate in [44_100u32, 48_000, 96_000] {
            let quelle = sinus_track(rate as usize * 3, 440.0, rate);
            for tempo in [0.92f64, 1.0, 1.03] {
                let mut mit = laufendes_deck(&quelle, true, tempo, 1_000);
                let mut ohne = laufendes_deck(&quelle, false, tempo, 1_000);
                laufe_zusammen(&mut [&mut mit, &mut ohne], 2_100);
                for _ in 0..120 {
                    laufe_zusammen(&mut [&mut mit, &mut ohne], 777);
                    let gehoert = abstand_ms(&mit, mit.hoerstelle(), ohne.hoerstelle());
                    assert!(gehoert < 1.0, "{rate} Hz, Tempo {tempo}: {gehoert} ms");
                    assert!(mit.hoerframe().abs_diff(ohne.hoerframe()) < u64::from(rate) / 1_000);
                    let gelesen = abstand_ms(&mit, mit.position() as f64, ohne.position() as f64);
                    assert!(
                        (15.0..40.0).contains(&gelesen),
                        "Kontrolle, {rate} Hz, Tempo {tempo}: {gelesen} ms"
                    );
                }
                assert_eq!(ohne.hoerframe(), ohne.position(), "ohne Dehner dasselbe");
            }
        }
    }

    /// In der Schleife zählt, was noch im Dehner liegt: Während der Lesekopf schon wieder vorn ist, hört man noch das
    /// Ende. Eine lange Schleife und eine, die kürzer ist als der Vorlauf. Kontrolle: der Lesekopf, und die Rechnung
    /// ohne Rücksatz, die aus der Schleife herausfällt.
    #[test]
    fn die_gehoerte_stelle_laeuft_in_der_schleife_mit_um() {
        const VON: u64 = 10_000;
        let quelle = sinus_track(96_000, 440.0, 48_000);
        for laenge in [4_817u64, 600] {
            for tempo in [0.92f64, 1.0, 1.03] {
                let mut mit = laufendes_deck(&quelle, true, tempo, VON);
                let mut ohne = laufendes_deck(&quelle, false, tempo, VON);
                mit.setze_loop(VON, VON + laenge);
                ohne.setze_loop(VON, VON + laenge);
                laufe_zusammen(&mut [&mut mit, &mut ohne], 2_100);
                let (mut kopf_daneben, mut draussen) = (0, 0);
                for _ in 0..30_000 {
                    laufe_zusammen(&mut [&mut mit, &mut ohne], 1);
                    let stelle = mit.hoerstelle();
                    let raster = laenge as f64;
                    let fehler = im_raster(stelle, ohne.hoerstelle(), raster);
                    assert!(
                        fehler < 48.0,
                        "Länge {laenge}, Tempo {tempo}: {fehler} Frames"
                    );
                    assert!(
                        (VON as f64..(VON + laenge) as f64).contains(&stelle),
                        "außerhalb der Schleife: {stelle}"
                    );
                    let kopf = im_raster(mit.position() as f64, ohne.position() as f64, raster);
                    kopf_daneben += usize::from(kopf > 48.0);
                    let ohne_ruecksatz = mit.pos as f64 + mit.frac - mit.vorlauf();
                    draussen += usize::from(ohne_ruecksatz < VON as f64);
                }
                assert!(kopf_daneben > 15_000, "Kontrolle Kopf: {kopf_daneben}");
                assert!(draussen > 5_000, "Kontrolle Rücksatz: {draussen}");
            }
        }
    }

    /// Sechs Beat-Jumps unter Key-Lock halten die Phase zum Deck ohne Key-Lock.
    #[test]
    fn beat_jumps_unter_keylock_halten_die_phase() {
        let quelle = sinus_track(48_000 * 8, 440.0, 48_000);
        for tempo in [0.92f64, 1.0, 1.03] {
            let mut mit = laufendes_deck(&quelle, true, tempo, 1_000);
            let mut ohne = laufendes_deck(&quelle, false, tempo, 1_000);
            let mut vorher = laufendes_deck(&quelle, true, tempo, 1_000);
            for weite in [22_500i64, -5_625, 45_000, -22_500, 22_500, 11_250] {
                laufe_zusammen(&mut [&mut mit, &mut ohne, &mut vorher], 9_000);
                mit.springe_relativ(weite);
                ohne.springe_relativ(weite);
                vorher.suche(vorher.position().saturating_add_signed(weite));
            }
            laufe_zusammen(&mut [&mut mit, &mut ohne, &mut vorher], 3_000);
            let neu = abstand_ms(&mit, mit.hoerstelle(), ohne.hoerstelle());
            assert!(neu < 1.0, "Tempo {tempo}: {neu} ms");
            let alt = abstand_ms(&mit, vorher.hoerstelle(), ohne.hoerstelle());
            assert!(alt > 100.0, "Kontrolle, Tempo {tempo}: {alt} ms");
        }
    }

    /// Slip unter Key-Lock kehrt dorthin zurück, wo das andere Deck ist. Kontrolle: Beginnt die Uhr beim
    /// Lesekopf, landet das Deck um den Vorlauf davor.
    #[test]
    fn slip_unter_keylock_kehrt_zum_anderen_deck_zurueck() {
        let quelle = sinus_track(48_000 * 2, 440.0, 48_000);
        let lauf = |uhr_am_kopf: bool| -> f64 {
            let mut mit = laufendes_deck(&quelle, true, 1.0, 1_000);
            let mut ohne = laufendes_deck(&quelle, false, 1.0, 1_000);
            laufe_zusammen(&mut [&mut mit, &mut ohne], 8_000);
            mit.setze_slip(true);
            if uhr_am_kopf {
                mit.slip_position = mit.position() as f64;
            }
            let von = mit.position();
            mit.setze_loop(von, von + 2_400);
            laufe_zusammen(&mut [&mut mit, &mut ohne], 10_000);
            mit.setze_slip(false);
            laufe_zusammen(&mut [&mut mit, &mut ohne], 3_000);
            abstand_ms(&mit, mit.hoerstelle(), ohne.hoerstelle())
        };
        let neu = lauf(false);
        assert!(neu < 1.0, "{neu} ms");
        let alt = lauf(true);
        assert!(alt > 15.0, "Kontrolle: {alt} ms");
    }

    /// Key-Lock aus im Lauf: Das Deck bleibt, wo es ist, auch mitten in einer Schleife.
    #[test]
    fn keylock_aus_im_lauf_bleibt_an_der_gehoerten_stelle() {
        let quelle = sinus_track(48_000 * 2, 440.0, 48_000);
        let lauf = |wie_vorher: bool, schleife: bool, frames: usize| -> f64 {
            let mut mit = laufendes_deck(&quelle, true, 1.03, 1_000);
            let mut ohne = laufendes_deck(&quelle, false, 1.03, 1_000);
            mit.pfad_doppelsprung_wie_vorher = wie_vorher;
            if schleife {
                mit.setze_loop(1_000, 5_800);
                ohne.setze_loop(1_000, 5_800);
            }
            laufe_zusammen(&mut [&mut mit, &mut ohne], frames);
            mit.setze_keylock(false);
            laufe_zusammen(&mut [&mut mit, &mut ohne], 1_000);
            if schleife {
                im_raster(mit.hoerstelle(), ohne.hoerstelle(), 4_800.0) / 48.0
            } else {
                abstand_ms(&mit, mit.hoerstelle(), ohne.hoerstelle())
            }
        };
        for frames in (6_000..12_000).step_by(311) {
            for schleife in [false, true] {
                let neu = lauf(false, schleife, frames);
                assert!(neu < 1.0, "Schleife {schleife}, {frames}: {neu} ms");
                let alt = lauf(true, schleife, frames);
                assert!(
                    alt > 15.0,
                    "Kontrolle, Schleife {schleife}, {frames}: {alt} ms"
                );
            }
        }
    }

    /// Key-Lock aus im Ausklang einer Pause knackt nicht: Der Kopf zieht an die gehörte Stelle um, der Halt deckt den
    /// Wechsel. Kontrolle: Ohne ihn spränge der Ausgang um den Unterschied der beiden Stellen.
    #[test]
    fn keylock_aus_im_ausklang_einer_pause_knackt_nicht() {
        let quelle = sinus_track(48_000, 440.0, 48_000);
        let (mut mit_halt, mut ohne_halt) = (0.0f32, 0.0f32);
        for frames in (6_000..7_000).step_by(37) {
            let mut d = laufendes_deck(&quelle, true, 1.0, 1_000);
            laufe_zusammen(&mut [&mut d], frames);
            d.pause();
            laufe_zusammen(&mut [&mut d], 200);
            let vorher = d.naechster_frame().0;
            let am_kopf = quelle.frame(d.position() as usize).0;
            let gehoert = quelle.frame(d.hoerframe() as usize).0;
            ohne_halt = ohne_halt.max((am_kopf - gehoert).abs() * d.huelle.wert());
            d.setze_keylock(false);
            mit_halt = mit_halt.max((d.naechster_frame().0 - vorher).abs());
        }
        assert!(mit_halt < 0.02, "{mit_halt}");
        assert!(ohne_halt > 0.1, "Kontrolle: {ohne_halt}");
    }

    /// Ein Beatloop unter Key-Lock hält die gehörte Lage im Schlag, auch wenn der Lesekopf schon hinter dem Ende liegt
    /// und der Dehner neu beginnt.
    #[test]
    fn ein_beatloop_unter_keylock_haelt_die_gehoerte_lage() {
        const SCHLAG: i64 = 22_500; // 128 BPM bei 48 kHz
        let quelle = sinus_track(48_000 * 4, 440.0, 48_000);
        let mut daneben = 0;
        for (sechzehntel, abstand) in [(1i64, 937), (2, 937), (4, 4_100), (8, 4_100), (16, 4_100)] {
            let laenge = SCHLAG * sechzehntel / 16;
            let raster = laenge.min(SCHLAG);
            for lage in (0..SCHLAG).step_by(abstand) {
                let start = (2 * SCHLAG + lage - 9_000) as u64;
                let mut d = laufendes_deck(&quelle, true, 1.0, start);
                let mut alt = laufendes_deck(&quelle, true, 1.0, start);
                laufe_zusammen(&mut [&mut d, &mut alt], 9_000);
                let druck = d.hoerstelle();
                let von = (druck as i64 + raster / 2) / raster * raster;
                let bis = von + laenge;
                d.setze_beatloop(von as u64, bis as u64);
                let kopf = alt.position() as i64;
                if kopf >= bis {
                    alt.suche((von + (kopf - bis) % laenge) as u64);
                }
                alt.setze_beatloop(von as u64, bis as u64);
                let frames = (2 * laenge + raster) as usize;
                laufe_zusammen(&mut [&mut d, &mut alt], frames);
                let soll = druck + frames as f64;
                let neu = im_raster(d.hoerstelle(), soll, raster as f64);
                assert!(
                    neu < 48.0,
                    "{sechzehntel}/16 Schlag, gedrückt bei {lage}: {neu} Frames daneben"
                );
                let stelle = d.hoerstelle();
                assert!(
                    (von as f64..bis as f64).contains(&stelle),
                    "{stelle} liegt nicht in {von}..{bis}"
                );
                let alt_fehler = im_raster(alt.hoerstelle(), soll, raster as f64);
                daneben += usize::from(alt_fehler > 48.0);
            }
        }
        assert!(daneben > 3, "Kontrolle: {daneben}");
    }

    /// Ein Beat-Jump auf eine Stelle, die noch nicht geladen ist, lässt das Deck nicht zurückfallen: Solange er wartet,
    /// spielt die alte Stelle weiter, und das Ziel läuft im selben Schritt mit. Dasselbe gilt für die Rückkehr aus Slip.
    /// Kontrolle: ein absoluter Sprung an dieselbe Stelle.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_kalter_beat_jump_faellt_nicht_um_die_wartezeit_zurueck() {
        #[derive(Clone, Copy, Debug)]
        enum Sprung {
            Relativ,
            SlipZurueck,
            Absolut,
            /// Um Schläge, während ein Hotcue noch auf seine Stelle wartet: Auch das neue Ziel bleibt stehen.
            HinterHotcue,
        }
        let weite = i64::from(PCM_BLOCK_FRAMES) * 15;
        let datei = stream_wav(PCM_BLOCK_FRAMES * 20);
        let broker = Laufzeitbroker::speicherschonend();
        for tempo in [1.0f64, 1.03] {
            for wartezeit in [480usize, 4_560] {
                for sprung in [
                    Sprung::Relativ,
                    Sprung::SlipZurueck,
                    Sprung::Absolut,
                    Sprung::HinterHotcue,
                ] {
                    let bleibt_stehen = matches!(sprung, Sprung::Absolut | Sprung::HinterHotcue);
                    let fall = format!("{sprung:?}, Tempo {tempo}, Wartezeit {wartezeit}");
                    let (f0, _) = fenster(&datei.0, &broker, 0).await;
                    let mut d = Deck::neu(GERAET);
                    assert!(d.lade_stream(f0).is_none());
                    d.setze_pitch(tempo);
                    d.play();
                    laufe_zusammen(&mut [&mut d], 601);
                    let ziel = d.hoerstelle() + weite as f64;
                    match sprung {
                        Sprung::Relativ => d.springe_relativ(weite),
                        Sprung::SlipZurueck => {
                            d.setze_slip(true);
                            d.slip_position = ziel;
                            d.setze_slip(false);
                        }
                        Sprung::Absolut => d.suche(ziel as u64),
                        Sprung::HinterHotcue => {
                            d.suche(ziel as u64 - 4_800);
                            d.springe_relativ(4_800);
                        }
                    }
                    laufe_zusammen(&mut [&mut d], wartezeit);
                    assert_eq!(d.sprung_wartet() as usize, wartezeit, "{fall}");
                    let gelaufen = wartezeit as f64 * tempo;
                    let mit = if bleibt_stehen { 0.0 } else { gelaufen };
                    assert!((d.hoerstelle() - ziel - mit).abs() <= 1.0, "{fall}");
                    // Die Pumpe liefert das Fenster um das, was das Deck jetzt nennt.
                    let (f1, _) = fenster(&datei.0, &broker, d.position()).await;
                    let _alt = d.aktualisiere_stream(f1);
                    laufe_zusammen(&mut [&mut d], 1_000);
                    assert_eq!(d.sprung_wartet(), 0, "{fall}: gelandet");
                    assert_eq!(d.stream_unterlaeufe(), 0, "{fall}: ohne Lücke");
                    // Wo ein Deck stünde, das den Sprung ohne Warten bekommen hätte.
                    let soll = ziel + (wartezeit + 1_000) as f64 * tempo;
                    let fehler = d.hoerstelle() - soll;
                    if bleibt_stehen {
                        assert!((fehler + gelaufen).abs() <= 1.0, "Kontrolle {fall}");
                    } else {
                        assert!(fehler.abs() <= 1.0, "{fall}: {fehler} Frames daneben");
                    }
                }
            }
        }
    }

    /// Das mitlaufende Ziel bleibt in der Quelle und läuft in einer Schleife mit um.
    #[test]
    fn ein_mitlaufendes_ziel_klemmt_am_ende_und_laeuft_in_der_schleife_um() {
        const FRAMES: u64 = 96_000;
        // Ein laufendes Stream-Deck ohne einen einzigen Block: Kein Ziel wird je bereit.
        let wartend = |ziel: i64, bruch: Option<f64>| -> Deck {
            let mut d = Deck::neu(GERAET);
            assert!(d.lade_stream(leeres_stream(1, 0, FRAMES)).is_none());
            d.play();
            d.melde_sprung_an(ziel, bruch);
            d
        };
        let mut d = wartend(FRAMES as i64 - 100, Some(0.25));
        for _ in 0..500 {
            d.pruefe_sprung();
            assert!(d.position() <= FRAMES);
        }
        assert_eq!(d.position(), FRAMES, "am Ende der Quelle bleibt das Ziel");
        assert_eq!(d.hoerstelle(), FRAMES as f64);

        let mut d = wartend(20_900, Some(0.5));
        d.loop_an = true;
        d.loop_in = 20_000;
        d.loop_out = 21_000;
        for _ in 0..1_250 {
            d.pruefe_sprung();
            assert!((20_000..21_000).contains(&d.position()), "{}", d.position());
        }
        assert_eq!(d.position(), 20_150, "nach 100 am Ende, dann 1 150 weiter");
    }
}
