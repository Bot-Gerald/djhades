//! Befehle vom Steuer-Pfad an den Audio-Thread.
//!
//! Die Verbindung ist ein lock-freier Ringbuffer (`rtrb`).
//!
//! ## Warum dieses Enum nicht `Copy` ist
//!
//! Mit [`AudioBefehl::DeckLade`] trägt ein Befehl einen `Arc<TrackPuffer>`.
//!
//! - Der ankommende `Arc` wird nicht fallen gelassen, sondern in das Deck gelegt.
//! - Der dadurch verdrängte alte `Arc` geht über einen zweiten Ringbuffer
//!   zurück an den Steuer-Thread, der ihn freigibt.

use crate::audio::{Griff, GriffDruck, GriffOrt};
use crate::deck::{DeckId, DeckStreamQuelle, MAX_KANAELE};
use crate::decode::GeteilterTrack;

/// Ein Befehl an den Audio-Thread.
///
/// Nicht Clone: Ein Befehl kann einen ganzen Spurspeicher tragen; eine Kopie waere
/// eine Allokation von hunderten Kilobyte - und ein clone() im Callback ein Fehler,
/// den niemand sieht.
#[derive(Debug)]
pub enum AudioBefehl {
    /// Fertig reservierte serielle Kanalfolge; verdrängte Kästen brauchen den Müllring.
    EffektfolgeSetzen(crate::audio::EffektZiel, Box<crate::audio::Effektfolge>),
    /// Echozeiten eines Deckkanals nachziehen, ohne neue Zustände aufzubauen.
    EffektfolgeTempo(crate::deck::DeckId, f64),
    /// Der Steuerpfad hat Art und Bereich geprüft. `gleiten`: ein Wert der Hand (`effektParam`), der über den Abstand
    /// der Werte gleitet; ohne — eine Tat, Klang- oder Pultladen.
    EffektParam {
        ziel: crate::audio::EffektZiel,
        revision: u64,
        index: u8,
        kennung: u8,
        wert: f32,
        gleiten: bool,
    },
    /// Fertiges Stereo hinter der Masterkette; PCM-/Brokerbesitz braucht einen Müllplatz.
    DateivorschauSetzen(Option<Box<crate::audio::DateivorschauSpieler>>),
    /// Hörbares Stoppen ohne Entsorgung; die Liveausgabe wird unmittelbar frei.
    DateivorschauStop,
    /// Die verdrängte Bank braucht einen Müllplatz. Die Adresse sagt, wessen Bank: 255 die globale Zeitlinie
    /// (Summe), 0 bis 15 die Deckzeitlinie im Kanal ihres Decks.
    ZeitlinienClips(u8, Option<Box<crate::audio::ZeitlinienClipbank>>),
    // ── Testton ────────────────────────────────────────────────────────
    /// Testton ein- oder ausschalten. Wird als Rampe ausgeführt.
    TestTon(bool),
    /// Frequenz des Testtons in Hertz.
    TestFrequenz(f32),
    /// Lautstärke des Testtons in Dezibel.
    TestGainDb(f32),

    // ── Deck ───────────────────────────────────────────────────────────
    /// Legt einen dekodierten Track auf.
    ///
    /// Der verdrängte Track braucht einen Entsorgungsplatz, siehe
    /// [`AudioBefehl::verdraengt_track`].
    DeckLade(DeckId, GeteilterTrack),
    /// Legt ein begrenztes, bereits dekodiertes PCM-Fenster als neue
    /// Streamquelle auf. Der Kasten haelt Generation, Rate, Laenge und die
    /// gepinnten Bloecke zusammen und bleibt im Befehlsring zeigergross.
    DeckStreamLade(DeckId, Box<DeckStreamQuelle>),
    /// Aktualisiert das Vorhaltefenster derselben Streamgeneration. Ein altes
    /// oder fremdes Fenster wird im Callback nicht fallengelassen, sondern
    /// genauso wie ein verdraengter Track ueber den Muellring zurueckgegeben.
    DeckStreamFenster(DeckId, Box<DeckStreamQuelle>),
    /// Nimmt den Track herunter.
    DeckEntlade(DeckId),
    /// Wiedergabe starten.
    DeckPlay(DeckId),
    /// Anhalten, Position behalten.
    DeckPause(DeckId),
    /// Anhalten und an den Anfang zurückspulen.
    DeckStop(DeckId),
    /// Anhalten und an einen Frame zurückspringen, in einem Zug — der Rücksprung des Cue-Knopfs: derselbe Weg
    /// wie [`AudioBefehl::DeckStop`], nur mit einem anderen Ziel als dem Anfang; `DeckStopBei(d, 0)` tut, was
    /// `DeckStop(d)` tut. Ein Befehl statt `DeckPause` plus `DeckSuche`, damit ein voller Ring nie nur die Hälfte
    /// annimmt.
    DeckStopBei(DeckId, u64),
    /// An eine Frame-Position in der Datei springen.
    DeckSuche(DeckId, u64),
    /// Kanalfader des Kanals in Dezibel, −60…0.
    ///
    /// Angewandt wird der Wert im Mixer, hinter Isolator und Filter und vor dem
    /// Crossfader.
    DeckGainDb(DeckId, f32),
    /// Ein EQ-Band eines Decks. Der Faktor ist im Steuer-Pfad aus der Reglerstellung
    /// gerechnet — der Callback rampt ihn nur noch.
    DeckEqGain(DeckId, crate::audio::dsp::Band, f32),
    /// Filter-Sweep eines Decks: Reglerstellung −1…+1 und Güte.
    DeckFilter(DeckId, f32, f32),
    /// Schleife von/bis in Frames der Datei.
    DeckLoop(DeckId, u64, u64),
    /// Dieselbe Schleife über Schläge (`setBeatloop`): Der Zeiger behält seine Lage im Schlag, statt an den Anfang zu
    /// springen ([`crate::deck::Deck::setze_beatloop`]).
    DeckBeatloop(DeckId, u64, u64),
    /// Schleife abschalten, Track läuft weiter.
    DeckLoopAus(DeckId),
    DeckSlip(DeckId, bool),
    /// Datei-Uhr nach einem Geraetewechsel; bleibt in derselben 24-Byte-Grenze.
    DeckSlipPosition(DeckId, f64),
    /// Tempofaktor eines Decks. 1,0 ist Originalgeschwindigkeit.
    DeckPitch(DeckId, f64),
    /// Key-Lock: Tempo ändern, Tonhöhe halten.
    DeckKeylock(DeckId, bool),

    // ── Mixer ──────────────────────────────────────────────────────────
    /// Fertig berechnete Crossfader-Gains für Deck A und B.
    ///
    /// Die Kurve wird im Steuer-Pfad gerechnet: `powf` pro Sample wäre teuer und
    /// unnötig, weil sich die Kurve nur bei Faderbewegung ändert.
    Crossfader {
        a: f32,
        b: f32,
    },
    /// Summenlautstärke in Dezibel.
    MasterGainDb(f32),

    // ── Cue / Kopfhörer
    /// Ob dieser Kanal auf den Cue-Bus geht (PFL).
    ///
    /// Der Abgriff ist parallel und pre-Fader. Der Befehl ändert am
    /// Klang der Anlage nichts — nur daran, was im Kopfhörer liegt.
    Pfl(DeckId, bool),
    /// Cue/Master-Mix, 0 = nur Cue, 1 = nur Master.
    CueMix(f32),
    /// Kopfhörerpegel als fertiger Faktor, nicht als Dezibelwert.
    ///
    /// Die Umrechnung ist ein `powf` und gehört in den Steuer-Pfad — dieselbe
    /// Aufteilung wie bei [`SeqBefehl::StimmeGain`] und den EQ-Bändern. Der Callback
    /// rampt nur noch.
    CuePegel(f32),
    /// Der Booth-Pegel als fertiger Faktor, nicht als Dezibelwert.
    ///
    /// Wort für Wort dieselbe Aufteilung wie eine Zeile darüber: Das `powf`
    /// rechnet der Steuerpfad, einmal je Reglerbewegung. Der Callback rampt
    /// nur noch.
    BoothPegel(f32),
    /// Setzt die gehaltenen Spitzenwerte der Pegelanzeige zurück.
    PegelZuruecksetzen,
    /// Nur der Geräte-Monitor: Aufnahme und Export behalten Stereo.
    MonoVorschau(bool),
    /// „Satt“: der Bass beim leisen Hören des Studios. Weder eine gerechnete Datei noch ein Deck trägt ihn.
    Satt(bool),
    /// Auf welche Seite des Crossfaders ein Kanal gehört.
    XfadeSeite(DeckId, crate::server::XfadeSeite),
    /// Der Insert-Slot eines Kanals.
    ///
    /// Ein Befehl fuer den ganzen Slot und nicht fuenf: Die Werte werden in
    /// der Oberflaeche zusammen gestellt, und fuenf Befehle waeren fuenf
    /// Gelegenheiten, ihn halb zu setzen.
    ///
    /// `umgangen` ist der Schalter, `anteil` der Regler.
    KanalEffektSetzen {
        deck: DeckId,
        typ: crate::audio::Effekttyp,
        anteil: f32,
        zeit_s: f32,
        laenge: f32,
        daempfung: f32,
        umgangen: bool,
    },
    /// Wohin das Mithoeren geht. Beide Vorgabe `false`.
    ///
    /// Zwei Ziele in einem Befehl: Sie werden in der Oberflaeche zusammen
    /// gesetzt, und zwei Befehle waeren zwei Gelegenheiten, den Ring mit
    /// nur einem halben Zustand laufen zu lassen.
    MikroWege {
        anlage: bool,
        kopfhoerer: bool,
    },
    /// Der Vorverstaerker des Mithoerens, als linearer Faktor.
    ///
    /// Umgerechnet wird im Steuer-Pfad, wie bei jedem Pegel.
    MikroGain(f32),
    /// Der Steuerpfad klemmt den Wert auf `1..=MAX_KANAELE`, bevor er hier
    /// hineingeht — der Callback prüft nicht, er zählt nur.
    KanaeleSetzen(u8),

    // ── Sequenzer ───────────────────────────────────────────────
    /// Ein Befehl an einen Sequenzer, mit seiner Adresse.
    Seq(Seqadresse, SeqBefehl),
    /// Der Sequenzer eines Decks kommt oder geht.
    ///
    /// `Some` haengt ihn ein, `None` nimmt ihn heraus; in beiden Faellen faehrt ein
    /// etwaiger alter Kasten als [`crate::audio::Abfall`] zurueck. Ein Befehl fuer
    /// beides und nicht zwei.
    SeqDeckSetzen(DeckId, Option<Box<crate::audio::Sequenzer>>),

    /// Der Abspielkopf des Schnitts: laufen oder halten.
    SchnittPlay(bool),
    /// Der Summenregler der Fläche, in dB — ein Glaetter im Callback,
    /// kein Neu-Render.
    SchnittMasterDb(f32),
    /// Wie lang die Flaeche ist, in Frames.
    ///
    /// Nur fuer die Unterlaufzaehlung. Der Spieler haelt ohnehin an, wenn keine
    /// Bloecke mehr kommen; diese Zahl unterscheidet "hinter dem Ende" von "der
    /// Renderer haengt".
    SchnittFrames(u64),
    /// Sprung an einen Frame, mit der Epoche, ab der die Blöcke des
    /// Renderers gelten. Blöcke älterer Epochen werden verworfen.
    SchnittSpringen(u64, u32),
    /// Änderung ohne Sprung: Ab Frame `.1` gilt nur noch Epoche `.0`;
    /// ältere Blöcke davor spielen zu Ende.
    SchnittEpoche(u32, u64),
    /// Die Schleife der Fläche: von/bis in Frames.
    ///
    /// Der Spieler kennt die Naht selbst. Er darf nicht darauf warten, dass der
    /// Steuerpfad ihm den Rücksprung rechtzeitig schickt — bei `bis` setzt er die
    /// Position auf `von` und liest weiter.
    SchnittLoop(u64, u64),
    /// Schleife aus: Der Kopf läuft über `bis` hinaus weiter.
    SchnittLoopAus,

    /// Der Effekt-Slot am Master: Typ, Sendemenge und die fertigen Werte.
    ///
    /// Fertig gerechnet. Der Steuer-Pfad macht aus Beats und Tempo die Verzögerung
    /// und aus der Nachhallzeit die Rückkopplung — beides in `f64`, wo es hingehört.
    EffektSetzen {
        typ: crate::audio::Effekttyp,
        /// Wie viel vom Summensignal in den Effekt geht, 0…1.
        send: f32,
        /// Echo: Verzögerung in Sekunden. Hall: unbenutzt.
        zeit_s: f32,
        /// Echo: Rückkopplungsfaktor 0…0,99. Hall: Raumgrösse 0…1.
        laenge: f32,
        /// Beide: wie stark die Höhen verschwinden, 0…1.
        daempfung: f32,
    },

    /// Der Trim eines Kanals in Dezibel, −12…+12.
    ///
    /// Nicht dasselbe wie [`AudioBefehl::DeckGainDb`], obwohl beide „Gain" heissen: Der
    /// Trim ist das erste Glied der Kette und darf anheben, der Fader das
    /// letzte vor dem Crossfader und kann nur dämpfen. Wer beide zusammenlegte,
    /// hätte einen Regler weniger und eine Signalkette mehr, die keinem Vorbild
    /// entspricht.
    DeckTrimDb(DeckId, f32),

    /// Wie viel dieser Kanal in den Effekt-Slot schickt, 0…1.
    ///
    /// Der Wert ist der fertige Faktor und keine Dezibelzahl — wie bei
    /// [`AudioBefehl::CueMix`] und anders als beim Trim darüber: Ein Send ist
    /// ein Anteil, kein Pegel, und die Vorgabe 1,0 ist genau „alles".
    ///
    /// Kein Ersatz für [`AudioBefehl::EffektSetzen`], sondern der zweite Griff am
    /// selben Slot: Jener sagt, wie laut der Effekt ist, dieser, wer ihn füttert.
    DeckSendGain(DeckId, f32),

    /// Welchen Filter der Regler eines Decks bedient.
    ///
    /// Ein eigener Befehl und kein Feld in [`AudioBefehl::DeckFilter`]:
    /// Die Art ändert sich beim Wechsel *einmal*, die Stellung bei jeder
    /// Mausbewegung. Zusammengelegt schickte die Oberfläche die Art
    /// hundertmal je Sekunde mit — und der Callback müsste bei jedem Frame
    /// prüfen, ob sie sich geändert hat.
    DeckFilterTyp(DeckId, crate::audio::dsp::Filterart),

    /// Ein Band des Master-Isolators.
    ///
    /// Derselbe Baustein wie am Deck und derselbe Weg: Die Kennlinie rechnet
    /// der Steuer-Pfad (`knopf_zu_gain` mit Boost 9 dB), der Callback
    /// bekommt einen fertigen Faktor und rampt ihn. Kein `powf` je Sample.
    MasterEqGain(crate::audio::dsp::Band, f32),

    /// Der Master-Filter: Art, Reglerstellung und Güte.
    ///
    /// Drei Werte in einem Befehl und nicht zwei Befehle wie am Deck. Hier reist es
    /// mit — und kostet nichts, weil `Sweep::setze_art` bei unveränderter Art sofort
    /// zurückkehrt und die Prüfung in `Mixer::befehl` steht, nicht in `rendere`.
    MasterFilter(crate::audio::dsp::Filterart, f32, f32),

    /// Die Stufe des Limiters am Ausgang.
    ///
    /// Im Modus Legacy ist 0 der Bypass; in den übrigen Ausgangsmodi wählen 0/1 den
    /// Grundschutz −1 dBFS.
    LimiterSetzen(u8),

    /// Gewaehlter Ausgangsklang, vorberechneter Drive-Faktor und optionale
    /// Rechenqualitaet. Alle drei Werte erreichen den Callback atomar; so
    /// existiert kein Block mit neuer Kennlinie und alter FIR-Topologie.
    MasterAusgang(
        crate::audio::master::Mastermodus,
        f32,
        crate::audio::master::Masterqualitaet,
    ),

    /// Die beiden Trennfrequenzen des Isolators eines Decks.
    ///
    /// Untere und obere Weiche in Hertz. Der Callback rechnet daraus fünf
    /// Koeffizientensätze, einmal je Befehl und nicht je Sample, und fährt den Wechsel
    /// über eine Blende von zehn Millisekunden ein.
    DeckEqTrennung(DeckId, f32, f32),

    // ── Messung ────────────────────────────────────────────────────────
    /// Ein Lineal für die Bedienlatenz.
    ///
    /// Der Callback nimmt sie aus dem Ring wie jeden anderen Befehl, gibt sie aber
    /// nicht an den Mixer weiter: Sie klingt nicht, sie misst. Weil der Ring FIFO
    /// ist, erlebt eine Zeitmarke genau die Wartezeit, die ein gleichzeitig
    /// abgeschickter Reglerbefehl erlebt.
    Zeitmarke(u64),

    /// Springt relativ zur Position, die das Deck beim Abarbeiten dieses
    /// Befehls im Audio-Callback erreicht hat.
    ///
    /// Der vorzeichenbehaftete Abstand steht in Frames der Datei. Anders als bei
    /// [`AudioBefehl::DeckSuche`] berechnet der Steuerpfad kein absolutes Ziel aus
    /// einem zwangsläufig älteren Positionsspiegel.
    DeckSpringeRelativ(DeckId, i64),
    /// Atomare Sendestapel stellen diese Bestätigung unmittelbar hinter Play/Pause/Stop.
    /// Einziger Schreiber der Bestätigung ist der Callback, keine Annahme im Steuerpfad.
    DeckTransportMarke(DeckId, u64),
    /// FIFO-Bestätigung einer Transferquelle, zusammen mit ihrer Übernahme gesendet.
    DeckQuellMarke(DeckId, u64),
    /// Interne FIFO-Endmarke des Geräteumbaus, kein WS-Befehl. Nur die eigene
    /// Streamgeneration gilt. Der Callback quittiert erst nach Veröffentlichung des
    /// tatsächlich angewendeten Deckzustands.
    WiederaufbauMarke(u64),
    /// Freiwillige Stereo-Nahtbehandlung der geladenen Deckquelle. Zahlen/Bool im
    /// vorhandenen Ring; keine Änderung der Loopuhr.
    DeckLoopNaht(DeckId, bool),
    /// Ein gemeinsamer Startpunkt, höchstens 16 Decks, ohne Haufenbesitz.
    DeckGruppenstart(u16, u32),
    /// Ein Griff wird gedrückt oder seine Stärke gestellt.
    GriffDruecken(GriffOrt, GriffDruck),
    /// Ein Griff wird losgelassen; `None` meint alle Orte beziehungsweise alle Griffe.
    GriffLoesen(Option<GriffOrt>, Option<Griff>),
    /// Der Takt eines Orts, bezogen auf einen Geräteframe. Diese vier gehen vor dem Druck in den Ring.
    GriffTaktFrame {
        ort: GriffOrt,
        frame: u64,
        lage: f32,
        schlag_frames: f32,
    },
    /// Der Takt vom Beatgrid eines Decks; die Position kennt nur der Callback auf den Frame genau.
    GriffTaktDeck {
        ort: GriffOrt,
        deck: DeckId,
        anker_s: f32,
        intervall_s: f32,
    },
    /// Der Takt des laufenden Sequenzers (ohne Zeitlinie).
    GriffTaktSequenzer(GriffOrt),
    /// Nur ein Tempo: Der Takt beginnt mit dem Druck.
    GriffTaktFrei {
        ort: GriffOrt,
        bpm: f32,
    },
}

/// Wohin ein Sequenzer-Befehl geht.
///
/// Die Adresse steht am Befehl und nicht in der Verbindung. Ein Modus
/// „ab jetzt meine ich Deck B“ waere eine zweite Wahrheit darueber, wer
/// gemeint ist — und die liefe irgendwann auseinander, etwa wenn ein
/// Befehl im Ring verloren geht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seqadresse {
    Global,
    /// Der Sequenzer dieses Decks.
    ///
    /// Jeder `seq*`-Befehl traegt ein Feld `seqDeck`, und `ws::adresse` macht daraus
    /// diese Variante.
    ///
    /// Ein Befehl an ein Deck ohne eigenen Sequenzer wird verworfen und geht nicht
    /// heimlich an den globalen — gemessen in
    /// `ein_befehl_an_ein_deck_ohne_sequenzer_verschwindet_ohne_umweg`.
    Deck(DeckId),
}

/// Wie viele Sequenzer es hoechstens gibt: der globale plus einer je Deck.
///
/// Die Zahl steht hier und nicht im Spiegel, weil sie aus der Adresse
/// folgt und nicht aus dessen Buchhaltung: Wer eine dritte Art Sequenzer
/// einfuehrt, aendert [`Seqadresse`] — und der Uebersetzer schickt ihn
/// hierher.
pub const SEQ_ADRESSEN: usize = 1 + MAX_KANAELE;

impl Seqadresse {
    /// Der Platz dieser Adresse in einem Feld der Laenge [`SEQ_ADRESSEN`].
    ///
    /// Null ist der globale.
    #[inline]
    pub fn index(self) -> usize {
        match self {
            Seqadresse::Global => 0,
            Seqadresse::Deck(d) => 1 + d.index(),
        }
    }
}

/// Ein eigenes `enum` und kein `Box<AudioBefehl>` als Umschlag. Der Umschlag fiele
/// im Callback: Der Kasten muesste dort freigegeben werden, also ueber den
/// Muellring, und zwar bei jedem Sequenzer-Befehl statt bei den wenigen, die
/// Haufenspeicher tragen. Ein eigenes `enum` hat endliche Groesse.
#[derive(Debug)]
pub enum SeqBefehl {
    /// Gleicht den Sequenzer an ein Deck an — Tempo und Schlag.
    ///
    /// Der Befehl trägt das Beatgrid, nicht die fertige Phase. Der Grund ist
    /// Latenz: Zwischen Absenden und Ausführen liegt bis zu eine Blockperiode.
    Angleichen {
        deck: DeckId,
        anker_s: f32,
        intervall_s: f32,
        /// Der Tempofaktor, den der Sequenzer übernimmt, solange das Deck in einer Phasenkorrektur steckt: sein
        /// Grundtempo, denn das Tempo des Augenblicks ist absichtlich verstellt. 0: keine Korrektur, es gilt der
        /// Tempofaktor des Decks in dem Frame, in dem der Befehl ankommt.
        grundpitch: f32,
    },
    Start,
    Stop,
    Bpm(f64),
    GainDb(f32),
    /// Der Pegel einer Stimme, als fertiger Faktor.
    ///
    /// Kein Dezibelwert: Die Umrechnung ist ein `powf`, und die gehört in den
    /// Steuer-Pfad — dieselbe Aufteilung wie bei den EQ-Bändern. Der Callback rampt nur
    /// noch.
    StimmeGain(crate::audio::Stimme, f32),
    /// Stimme, Schrittnummer, an oder aus.
    Schritt(crate::audio::Stimme, u8, bool),
    /// Löscht die Schritte eines genannten Platzes.
    ///
    /// Der Platz kommt schon aufgelöst herein: `seqClear` ohne Feld `slot`
    /// meint den bearbeiteten, und wer das übersetzt, ist der
    /// Steuer-Pfad — dieselbe Aufteilung wie beim Klemmen der Stimmenzahl.
    /// Der Callback bekommt eine Zahl und keine Frage.
    Leeren(u8),
    /// Tonhöhe der Bass-Stimme als MIDI-Nummer.
    Note(u8),
    /// Kopiert einen Muster-Platz auf einen anderen: von, nach.
    PlatzKopie(u8, u8),
    /// Grösserer Spurspeicher, und wie viele Spuren danach mitlaufen.
    ///
    /// Der Kasten kommt fertig aus dem Steuer-Pfad; der Callback zieht die lebenden
    /// Spuren hinüber, tauscht und schickt den alten Kasten über den Müllring zurück.
    /// Im Callback wird dabei nichts alloziert und nichts freigegeben.
    Spurspeicher(Box<crate::audio::Spurspeicher>, u8),
    /// Welchen Muster-Platz `SeqSchritt` bearbeitet — und welchen
    /// `SeqLeeren` meint, wenn die Oberfläche keinen nennt.
    ///
    /// Ändert nicht, was klingt: Man baut das nächste Muster, während
    /// das aktuelle läuft.
    Platz(u8),
    /// Ein Kettenglied: Index, Platz, Wiederholungen.
    ///
    /// 0 Wiederholungen überspringen das Glied, ohne die Kette umzubauen.
    Kettenglied(u8, u8, u8),
    /// 0 schaltet sie ab — dann läuft der bearbeitete Platz in Schleife.
    KettenLaenge(u8),
    /// Die Tonhöhe eines Schritts einer Stimme im bearbeiteten Platz.
    ///
    /// Jede Stimme hat Tonhöhen. Gehört wird sie beim Bass immer, bei Kick, Snare
    /// und HiHat nur dann, wenn ein Clip aufliegt — ihr gebauter Klang ist ein
    /// Geräusch.
    SchrittNote(crate::audio::Stimme, u8, u8),
    /// Die Notenlänge eines Schritts, in Sechzehnteln (1–16).
    SchrittGate(u8, u8),
    /// Die Anschlagstärke eines Schritts (1–127).
    SchrittVelocity(crate::audio::Stimme, u8, u8),
    /// Die Zwei-Punkt-Rampe des bearbeiteten Musters.
    AutomationSetzen(crate::audio::Automation),
    /// Legt einen Audio-Clip auf eine Sequenzer-Stimme.
    ///
    /// `None` nimmt ihn herunter. Der Puffer ist derselbe Typ wie beim Deck
    /// — und das ist der Grund, warum hier kein zweiter Müllkanal nötig ist:
    /// Der verdrängte Puffer geht denselben Weg zurück in den Steuer-Thread
    /// wie ein verdrängter Track.
    Clip(crate::audio::Stimme, Option<GeteilterTrack>),
    /// Der Wert ist der fertige Faktor `2s − 1` aus der Reglerstellung `s`, also 0 bei
    /// 50 % und 1/3 bei zwei Dritteln — nicht die Prozentzahl selbst. Dieselbe
    /// Aufteilung wie bei [`SeqBefehl::StimmeGain`]: Was sich einmal je Reglerzug
    /// rechnen lässt, rechnet der Steuer-Pfad.
    Swing(f32),
    /// `.0` ist die Zeitstreuung in Millisekunden (0…30), `.1` der
    /// Anteil der Anschlagstärke (0…0,5). Die Millisekunden rechnet der
    /// Callback einmal beim Setzen in Frames um — die Abtastrate kennt er,
    /// der Steuer-Pfad nicht ohne laufende Ausgabe.
    ///
    /// Ein Befehl für beide Zahlen und nicht zwei: Sie beschreiben dieselbe Sache und
    /// kommen von derselben Bedienung.
    Humanize(f32, f32),
    /// Wie oft ein Schritt auslöst, 1 bis 4.
    ///
    /// `.0` die Stimme, `.1` der Schritt (0–15), `.2` die Wiederholungszahl. 1 ist die
    /// Vorgabe.
    SchrittRatchet(crate::audio::Stimme, u8, u8),
    /// Die Choke-Gruppe einer Stimme, 0 bis 4.
    ///
    /// 0 heisst „keine Gruppe" und ist die Vorgabe. Drei Byte.
    Choke(crate::audio::Stimme, u8),
    /// Wie viele Sequenzer-Stimmen mitlaufen, 1 bis 64.
    ///
    /// Vier ist die Vorgabe. Der Steuer-Pfad klemmt den Wert, bevor er hier hineingeht
    /// — dieselbe Aufteilung wie bei [AudioBefehl::KanaeleSetzen], und aus demselben
    /// Grund: Der Callback zählt, er prüft nicht.
    StimmenZahl(u8),
    /// Ein EQ-Band im Kanalzug einer Sequenzer-Stimme.
    ///
    /// Der fertige Faktor, nicht die Reglerstellung: Die Kennlinie
    /// rechnet `dsp::knopf_zu_gain` im Steuer-Pfad, dieselbe Aufteilung wie
    /// bei [`AudioBefehl::DeckEqGain`] und [`SeqBefehl::StimmeGain`].
    StimmeEq(crate::audio::Stimme, crate::audio::dsp::Band, f32),
    /// Stellung und Guete des Filters im Kanalzug einer Stimme.
    ///
    /// Zwei Zahlen in einem Befehl, wie [`AudioBefehl::DeckFilter`]: Sie
    /// beschreiben zusammen eine Filterstellung, und zwei Befehle liessen
    /// den Sweep zweimal hintereinander neu anfangen.
    StimmeFilter(crate::audio::Stimme, f32, f32),
    /// Welchen Filter der Regler einer Stimme bedient.
    ///
    /// Ein eigener Befehl und kein Feld in [`SeqBefehl::StimmeFilter`],
    /// aus demselben Grund wie bei [`AudioBefehl::DeckFilterTyp`]: Die Art
    /// wechselt selten, die Stellung dauernd.
    StimmeFilterTyp(crate::audio::Stimme, crate::audio::dsp::Filterart),
    /// Das eine Effektpaar der Sequenzer-Stimmen.
    ///
    /// Typ, Zeit, Fahne, Höhen in einem Befehl — dieselbe Aufteilung wie
    /// bei [`AudioBefehl::EffektSetzen`] und
    /// [`AudioBefehl::KanalEffektSetzen`]: Sie werden zusammen gestellt,
    /// und vier Befehle wären vier Gelegenheiten, das Gerät halb zu setzen.
    ///
    /// Kein `anteil` und kein `umgangen`.
    StimmenFx {
        typ: crate::audio::Effekttyp,
        zeit_s: f32,
        laenge: f32,
        daempfung: f32,
    },
    /// Wie viel eine Stimme in das Effektpaar schickt, 0…1.
    ///
    /// Ein Befehl je Stimme und nicht acht Werte in einem.
    StimmeSend(crate::audio::Stimme, f32),
    /// Die Tonhöhe des Clips einer Stimme, in Halbtönen.
    ///
    /// Halbtöne und kein fertiger Faktor: Der Offline-Render ruft denselben Setter
    /// (`Sequenzer::setze_clip_tonhoehe`), und die eine Umrechnung `2^(n/12)` steht
    /// dort. Ein `powf` je Befehl, nicht je Frame.
    ClipTonhoehe(crate::audio::Stimme, f32),
    /// Ein Befehl an den Mix des Sequenzers: Tafelregler als Index, Ducktiefe und -quelle,
    /// Send in Raum oder Delay, Summenkette an/aus und Preset. Kein Haufen, keine Zeichenkette:
    /// Die Kennung holt sich der Callback aus der festen Tafel.
    Mix(crate::audio::MixBefehl),
    /// Welcher Kanal den Sequenzer als Quelle führt.
    ///
    /// `None` ist die Vorgabe: Der Beat geht wie der Testton direkt in die
    /// Summe, an EQ und Crossfader vorbei. `Some(deck)` legt ihn auf den
    /// Kanalzug dieses Kanals — Trim, Isolator, Kill, Filter, Kanalfader,
    /// Crossfader.
    Ziel(Option<DeckId>),
    /// Welcher Klang auf einer Sequenzer-Spur liegt.
    ///
    /// Der Klang ist ein Wert, nicht der Index der Spur: Wer eine zweite Kick will,
    /// waehlt sie, statt eine Datei aufzulegen.
    ///
    /// Der Steuer-Pfad weist einen unbekannten Namen ab, bevor er hier
    /// hineingeht — der Callback waehlt, er raet nicht.
    Klang(crate::audio::Stimme, crate::audio::Klangart),
    /// Klang und sein vollstaendiger Satz sichtbarer Regler.
    ///
    /// Ein einziger Ringeintrag verhindert einen halben Presetwechsel bei Ueberlast.
    /// Welche der drei Zahlen was bedeutet, bestimmt `Klangart::regler`; unbenutzte
    /// Endplaetze sind null.
    KlangSatz(crate::audio::Stimme, crate::audio::Klangart, [f32; 3]),
    /// Ein Regler des Klangs, der auf einer Spur liegt.
    ///
    /// Der fertige Wert, nicht die Reglerstellung — Sekunden, Faktor, Guete. Anders
    /// als beim Kanalzug rechnet hier keine Kennlinie: Die Grenzen kennt das Instrument
    /// und klemmt selbst, und sie zweimal zu fuehren waere die naechste Stelle, an der
    /// eine der beiden vergessen wird.
    KlangParam(crate::audio::Stimme, crate::audio::KlangParam, f32),
    /// Eine Note der Klaviatur, gedrueckt.
    ///
    /// Stimme, MIDI-Note, Anschlagstaerke 1..127. Der Steuer-Pfad prueft die
    /// Bereiche, bevor sie hier hineingehen; der Callback spielt, er prueft
    /// nicht.
    NoteAn(crate::audio::Stimme, u8, u8, Option<u16>, u8),
    /// Dieselbe Note, losgelassen.
    ///
    /// `Some(griff)` beendet genau diesen Tastendruck. `None` ist der alte Draht
    /// ohne Notennummer — dort spielt eine Spur eine Stimme zur Zeit, und „welche Note
    /// lasse ich los" hat genau eine Antwort.
    NoteAus(crate::audio::Stimme, Option<Tastengriff>),
    /// Die Spielweise einer Spur: Poly, Mono, Legato oder Glide.
    ///
    /// Die Übergangszeiten stecken schon als Frames im Modus — die
    /// Umrechnung aus Millisekunden macht der Steuer-Pfad, dieselbe
    /// Aufteilung wie bei [`SeqBefehl::StimmeGain`] und
    /// [`SeqBefehl::Humanize`]. Der Callback kennt die Abtastrate zwar,
    /// aber eine Zahl zweimal zu rechnen heisst, sie zweimal ändern zu
    /// müssen.
    Spielweise(crate::audio::Stimme, crate::audio::StimmenModus),
    /// Der Halt einer Spur: `true` hält losgelassene Gate-Stimmen fest, `false`
    /// gibt sie alle gleichzeitig frei.
    ///
    /// Ein eigener Befehl und kein Feld in [`SeqBefehl::Spielweise`]: Die
    /// beiden kommen von verschiedenen Bedienungen, und ein Pedaltritt darf
    /// die eingestellte Spielweise nicht mitschicken. Drei Byte.
    Sustain(crate::audio::Stimme, bool),
    /// Alles los, was die Klaviatur haelt.
    ///
    /// Ein Befehl je Adresse beim Verbindungsende.
    ///
    /// Ohne Spur: Wer die Verbindung verliert, verliert sie fuer alle sechzehn.
    AlleNotenAus,
    /// Die sechzehn Schritte einer Stimme in einem Befehl: Bit `s` ist Schritt `s`
    /// im bearbeiteten Platz, an oder aus.
    ///
    /// Geschickt wird er nur vom Wiederaufbau nach einem Gerätewechsel und nur für
    /// die Spuren ab der siebzehnten ([`crate::audio::ALT_SPURBREITE`]).
    ///
    /// Der Callback ruft je Schritt `Sequenzer::setze_schritt` — dieselbe Wache,
    /// dieselbe Wirkung wie sechzehn Einzelbefehle, eine feste Schleife ohne
    /// Allokation.
    SchrittReihe(crate::audio::Stimme, u16),
    /// Acht Tonhöhen einer Stimme ab Schritt `.1` (0 oder 8) im bearbeiteten Platz
    /// — derselbe Wiederaufbau wie [`SeqBefehl::SchrittReihe`], derselbe Setter wie
    /// [`SeqBefehl::SchrittNote`]. Acht und nicht sechzehn: Sechzehn Byte Nutzlast
    /// hoben den Befehl über die 24 aus `befehl_bleibt_klein`.
    NotenAcht(crate::audio::Stimme, u8, [u8; 8]),
    /// Acht Anschlagstärken einer Stimme ab Schritt `.1`, wie
    /// [`SeqBefehl::NotenAcht`] mit dem Setter von [`SeqBefehl::SchrittVelocity`].
    VelocityAcht(crate::audio::Stimme, u8, [u8; 8]),
    /// Die sechzehn Wiederholungszahlen einer Stimme in zwei Bit je Schritt:
    /// Schritt `s` steht in den Bits `2s` und `2s + 1`, der Wert ist `Bits + 1`, also 1
    /// bis [`crate::audio::RATCHET_MAX`].
    RatchetReihe(crate::audio::Stimme, u32),
    /// Live-Abgriff nach dem Spurkanal, vor gemeinsamem Send-FX. Maske 0 trennt.
    Transfer(DeckId, u64),
    /// Ein Wert einer Gerätestimme im Laufzeitblock der Spur: Stimme, Index in der
    /// Parametertafel, fertiger und begrenzter Wert.
    ///
    /// Geprüft wird im Steuerpfad gegen den Katalog (`geraete::wert_pruefen`); der
    /// Callback speichert nur. Der Zug eines Drehknopfs schickt diesen Befehl, Preset
    /// und Laden schicken [`SeqBefehl::GeraetSatz`].
    #[cfg_attr(not(test), allow(dead_code))]
    GeraetParam(crate::audio::Stimme, u8, f32),
    /// Mehrere Spuren eines Geräts in einem Ringeintrag: Preset, Laden, Rückgängig.
    /// Ein Kit wechselt in einem Block, nicht Spur für Spur.
    ///
    /// Haufeninhalt wie [`SeqBefehl::Spurspeicher`]: Der Kasten fährt über den Müllring
    /// zurück (`Abfall::Geraetesatz`) und steht darum in
    /// [`AudioBefehl::verdraengt_track`].
    #[cfg_attr(not(test), allow(dead_code))]
    GeraetSatz(Box<crate::audio::geraete::GeraeteSatz>),
    /// Ein Live-Wert an mehrere Spuren in einem Ringeintrag und die Hand am Regler.
    ///
    /// `maske`: Bit `i` ist Spur `i` (höchstens 64); `index` der Platz in der Tafel, gleich für alle Spuren (der
    /// Steuerpfad hat jede Spur gegen ihren Katalog geprüft); `wert` fertig begrenzt. `griff`: `Some(true)` die Hand
    /// greift (die Fahrt dieses Reglers ruht), `Some(false)` sie lässt los, `None` unverändert.
    GeraetParamMaske {
        maske: u64,
        index: u8,
        wert: f32,
        griff: Option<bool>,
        fahrt_aus: FahrtAus,
    },
    /// Der Pegel mehrerer Stimmen in einem Ringeintrag: der Gruppenpegel eines Beatgeräts, `seqStimmeGain` mit
    /// `stimmen`. Bit `i` der `maske` ist Stimme `i` (höchstens 64), `faktor` wie bei [`SeqBefehl::StimmeGain`] fertig
    /// umgerechnet. Ein Gruppenregler über zwölf Rollen ist damit ein Befehl je Bild statt zwölf — bei 144 Hz 144 statt
    /// 1 728 Befehle je Sekunde gegen die Ratenbremse von 1 200.
    StimmeGainMaske {
        maske: u64,
        faktor: f32,
        fahrt_aus: FahrtAus,
        griff: Option<bool>,
    },
    /// Die Tafel „Klang je Muster“: je Musterplatz ein vollständiger Klangsatz der Gerätespuren,
    /// nachgeschlagen vom Planereignis `Klang { platz }`. `None` nimmt die Tafel heraus. Nur an den globalen
    /// Sequenzer (Geräte gibt es nur dort), nur wenn das Projekt `extensions.musterKlang` trägt.
    KlangTafel(Option<Box<crate::audio::geraete::KlangTafel>>),
    /// Ein Wert der Mixerseite an mehrere Spuren in einem Ringeintrag: der Zug eines Geräts mit zwölf Rollen. Bit
    /// `i` der `maske` ist Stimme `i` (höchstens 64), `was` der Spurwert, `wert` fertig geprüft. Im Callback eine
    /// Schleife über die gesetzten Bits, je Bit derselbe Weg wie [`SeqBefehl::Mix`].
    MixMaske {
        maske: u64,
        was: crate::audio::MixSpurwert,
        wert: f32,
    },
}

/// Die kompakten Reihen des Wiederaufbaus setzen sechzehn Schritte voraus und vier
/// Wiederholungen in zwei Bit. Wer eine der beiden Zahlen ändert, bricht hier den
/// Build statt still Schritte zu verlieren.
const _: () = assert!(
    crate::audio::SCHRITTE == 16 && crate::audio::RATCHET_MAX as usize <= 4,
    "SchrittReihe/RatchetReihe/NotenAcht brauchen 16 Schritte und hoechstens vier Ratschen"
);

/// Der Griff einer einzelnen Klaviaturtaste.
///
/// Zwei Zahlen, aus denen der Callback den Schluessel der Noteninstanz
/// baut — `NotenInstanzId` selbst ist 24 Byte und darf nicht in den Ring.
/// Die `instanz` zaehlt die Oberflaeche je Tastendruck hoch und wiederholt
/// sich erst nach 65 536 Anschlaegen; die `note` steht daneben im
/// Schluessel, damit ein Note-Off nie eine andere Tonhoehe trifft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tastengriff {
    pub note: u8,
    /// Die fortlaufende Nummer dieses Tastendrucks.
    pub instanz: u16,
}

/// „Fahrt aus“ am Loslassen in einem Byte — ein zweites Feld schöbe [`SeqBefehl::GeraetParamMaske`] über das
/// Budget des Rings (24 Byte je [`AudioBefehl`]). 0 heisst nein; sonst schaltet die Tat, die folgt, die Bahn des Reglers
/// (beim Pegel die Pegelbahn) aus, und [`Self::platz`] nennt ihr Muster: den Musterplatz ab 1, wie das Pult zählt, 0 =
/// nicht genannt (dann das klingende bzw. das der führenden Strecke).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FahrtAus(u8);

impl FahrtAus {
    pub const NEIN: Self = Self(0);
    /// Der Wert für „ja, ohne Musterplatz“.
    const OHNE_PLATZ: u8 = u8::MAX;

    /// „Fahrt aus“ für die Bahn des Musterplatzes `platz` (1 bis 254); ohne Platz oder ausserhalb: ohne Musterplatz.
    pub fn im_muster(platz: Option<u8>) -> Self {
        Self(
            platz
                .filter(|p| (1..Self::OHNE_PLATZ).contains(p))
                .unwrap_or(Self::OHNE_PLATZ),
        )
    }

    /// Ob das Loslassen die Fahrt ausschaltet.
    #[inline]
    pub fn an(self) -> bool {
        self.0 != 0
    }

    /// Der genannte Musterplatz ab 1; 0, wenn keiner genannt ist oder gar kein „Fahrt aus“ vorliegt.
    #[inline]
    pub fn platz(self) -> u8 {
        if self.0 == Self::OHNE_PLATZ {
            0
        } else {
            self.0
        }
    }
}

impl SeqBefehl {
    /// Verpackt diesen Befehl mit seiner Adresse.
    #[inline]
    pub fn an(self, adresse: Seqadresse) -> AudioBefehl {
        AudioBefehl::Seq(adresse, self)
    }
}

/// Verpackt einen Sequenzer-Befehl mit seiner Adresse.
#[inline]
pub fn an(adresse: Seqadresse, befehl: SeqBefehl) -> AudioBefehl {
    AudioBefehl::Seq(adresse, befehl)
}

/// Schiebt einen Sequenzer-Befehl an den globalen in eine Liste.
///
/// Es gibt sie, damit aus `liste.seq(SeqBefehl::Bpm(x))` kein
/// `liste.push(AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::Bpm(x)))` wird.
pub trait SeqListe {
    /// An den globalen Sequenzer.
    fn seq(&mut self, befehl: SeqBefehl);
    /// An den Sequenzer hinter `adresse`.
    ///
    /// Der Weg des Geraetewechsels: Er baut dieselbe Liste fuer den globalen
    /// und fuer jedes Deck, das auf „Sequenzer" steht.
    fn seq_an(&mut self, adresse: Seqadresse, befehl: SeqBefehl);
}

impl SeqListe for Vec<AudioBefehl> {
    fn seq(&mut self, befehl: SeqBefehl) {
        self.push(an(Seqadresse::Global, befehl));
    }

    fn seq_an(&mut self, adresse: Seqadresse, befehl: SeqBefehl) {
        self.push(an(adresse, befehl));
    }
}

// Schon beim Übersetzen: Der Befehl bleibt im Budget des Rings — dieselbe Grenze wie der Test
// `befehl_bleibt_klein`, aber ohne Testlauf sichtbar.
const _: () = assert!(
    std::mem::size_of::<AudioBefehl>() <= 24,
    "AudioBefehl ist größer als 24 Byte"
);

impl AudioBefehl {
    /// Ob dieser Befehl einen Puffer verdrängen kann und deshalb einen freien
    /// Entsorgungsplatz braucht, bevor er verarbeitet werden darf.
    ///
    /// Jede Variante, die ein `Option<GeteilterTrack>` zurückgeben kann, gehört
    /// hierher. Wer sie vergisst, hebelt die Sperre in `befehle_abholen` aus — der
    /// Befehl wird dann auch bei vollem Müllkanal verarbeitet, sein Arc landet auf dem
    /// Parkplatz, und der nächste überschreibt ihn.
    pub fn verdraengt_track(&self) -> bool {
        matches!(
            self,
            AudioBefehl::DeckLade(..)
                | AudioBefehl::DeckStreamLade(..)
                | AudioBefehl::DeckStreamFenster(..)
                | AudioBefehl::DeckEntlade(_)
                | AudioBefehl::Seq(_, SeqBefehl::Clip(..))
                | AudioBefehl::Seq(_, SeqBefehl::Spurspeicher(..))
                | AudioBefehl::Seq(_, SeqBefehl::GeraetSatz(..))
                | AudioBefehl::Seq(_, SeqBefehl::KlangTafel(..))
                | AudioBefehl::SeqDeckSetzen(..)
                | AudioBefehl::DateivorschauSetzen(..)
                | AudioBefehl::ZeitlinienClips(..)
                | AudioBefehl::EffektfolgeSetzen(..)
        )
    }
}

/// Was ein Befehl für das Zusammenfassen auf der Steuerseite ist.
///
/// Die Steuerseite darf zwei Befehle nur dann zu einem machen, wenn der spätere den früheren ganz ersetzt. Das
/// weiss nur, wer jeden Befehl einzeln benannt hat: [`AudioBefehl::art`] und [`SeqBefehl::art`] sind ein `match`
/// ohne Auffangarm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Befehlsart {
    /// Ein späterer Wert mit demselben [`Schluessel`] ersetzt den früheren vollständig: Zwischenwerte darf die
    /// Steuerseite verwerfen, nur der letzte muss ankommen.
    Absolut(Schluessel),
    /// Filter: Klassenanfang und Endwert bleiben, Zwischenwerte derselben Klasse sind ersetzbar.
    AbsolutMitKlasse(Schluessel, u8),
    /// Jede Anwendung zählt und die Reihenfolge auch — nie zusammenfassen.
    Ereignis,
    /// Trägt Besitz (einen `Arc`, einen Kasten) oder wechselt die Struktur — nie berühren: Sie geht durch den
    /// Ring wie jedes Ereignis, und der Callback entsorgt, was sie verdrängt ([`AudioBefehl::verdraengt_track`]).
    Transaktion,
    /// Misst, klingt nicht (die Zeitmarke). Geht ohne Barriere in den Ring.
    Diagnose,
}

/// Was ein absoluter Wert ersetzt: die Art des Werts und, wo es sie gibt, das Deck und das Band.
///
/// Vollständig oder ein Fehler. Ein vergessenes Feld hiesse, dass zwei verschiedene Werte denselben Schlüssel
/// tragen — und der spätere den früheren verschluckte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Schluessel {
    wert: Wertart,
    /// Der Kanal, `0` bei einem Wert ohne Kanal (die Art trennt dort schon).
    deck: u8,
    /// Das Band, `0` bei einem Wert ohne Band.
    band: u8,
}

/// Elf rein absolute Arten und zwei Filterarten mit geschützter Klassenfolge. Ein
/// Filterendwert ersetzt nur den wartenden Endwert derselben Klasse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wertart {
    DeckGain,
    DeckTrim,
    DeckSend,
    DeckEq,
    Crossfader,
    MasterGain,
    MasterEq,
    CueMix,
    CuePegel,
    BoothPegel,
    MikroGain,
    DeckFilter,
    MasterFilter,
}

/// Rein absolute Schlüssel: 16 Decks mit Fader, Trim, Send und drei EQ-Bändern,
/// dazu neun Werte ohne Kanal, zusammen 105.
pub(crate) const ABSOLUTE_SCHLUESSEL_ZAHL: usize = MAX_KANAELE * (3 + 3) + 1 + 1 + 3 + 3 + 1;
/// Ein Filterschlüssel je Deck und einer für den Master, zusammen 17.
pub(crate) const FILTER_SCHLUESSEL_ZAHL: usize = MAX_KANAELE + 1;
/// Insgesamt 122 Schlüssel. Die Kapazität der wartenden Folge ist größer als
/// die Schlüsselzahl: 105 absolute Endwerte plus höchstens 102 Filterwerte = 207.
pub(crate) const SCHLUESSEL_ZAHL: usize = ABSOLUTE_SCHLUESSEL_ZAHL + FILTER_SCHLUESSEL_ZAHL;

impl Schluessel {
    /// Interner Messbezug, keine neue DSP-Abbildung. An genau diese Quelle gebunden.
    pub(crate) fn messcode(self) -> u32 {
        ((self.wert as u32) << 16) | (u32::from(self.deck) << 8) | u32::from(self.band)
    }

    /// Ein Wert ohne Kanal und ohne Band.
    fn einzeln(wert: Wertart) -> Self {
        Self {
            wert,
            deck: 0,
            band: 0,
        }
    }

    /// Ein Wert je Kanal.
    fn kanal(wert: Wertart, deck: DeckId) -> Self {
        Self {
            wert,
            deck: deck.index() as u8,
            band: 0,
        }
    }

    /// Ein Wert je Kanal und Band.
    fn kanal_und_band(wert: Wertart, deck: DeckId, band: crate::audio::dsp::Band) -> Self {
        #[cfg(test)]
        if crate::ressourcen::mutanten::aktiv("schluessel_ohne_band") {
            return Self::kanal(wert, deck);
        }
        Self {
            wert,
            deck: deck.index() as u8,
            band: band.index() as u8,
        }
    }

    /// Ein Wert je Band (der Master hat keine Kanäle).
    fn band(wert: Wertart, band: crate::audio::dsp::Band) -> Self {
        Self {
            wert,
            deck: 0,
            band: band.index() as u8,
        }
    }
}

impl AudioBefehl {
    /// Die Art dieses Befehls für das Zusammenfassen (siehe [`Befehlsart`]).
    ///
    /// Jede Variante steht namentlich da, ohne Auffangarm — `#[deny(clippy::wildcard_enum_match_arm)]` hält sie
    /// auch dann fern, wenn jemand sie einfügt. Absolut sind die Werte, bei denen `Mixer::befehl` ein Rampenziel
    /// setzt (`setze_ziel`) und der Wert allein den Zustand bestimmt.
    #[deny(clippy::wildcard_enum_match_arm)]
    pub(crate) fn art(&self) -> Befehlsart {
        // Ein Transportbefehl, der als absolut gälte, ginge still verloren; ein Besitzträger im Speicher fiele
        // dort.
        #[cfg(test)]
        {
            if crate::ressourcen::mutanten::aktiv("art_ereignis_absolut")
                && matches!(self, AudioBefehl::DeckPlay(_))
            {
                return Befehlsart::Absolut(Schluessel::kanal(Wertart::DeckGain, DeckId::A));
            }
            if crate::ressourcen::mutanten::aktiv("art_besitz_absolut")
                && matches!(self, AudioBefehl::DeckLade(..))
            {
                return Befehlsart::Absolut(Schluessel::kanal(Wertart::DeckTrim, DeckId::A));
            }
            // Die Filter gälten als absolut und würden zusammengefasst — ein Zug über die Mitte spränge hart um.
            // Jeder borgt sich einen Schlüssel, den im Filtertest sonst niemand sendet.
            if crate::ressourcen::mutanten::aktiv("filter_absolut") {
                if let AudioBefehl::DeckFilter(deck, _, _) = self {
                    return Befehlsart::Absolut(Schluessel::kanal(Wertart::DeckSend, *deck));
                }
                if matches!(self, AudioBefehl::MasterFilter(..)) {
                    return Befehlsart::Absolut(Schluessel::einzeln(Wertart::MasterGain));
                }
            }
        }
        match self {
            // ── Absolut: ein Rampenziel, der letzte Wert gilt ────────────────────────────────────
            AudioBefehl::DeckGainDb(deck, _) => {
                Befehlsart::Absolut(Schluessel::kanal(Wertart::DeckGain, *deck))
            }
            AudioBefehl::DeckTrimDb(deck, _) => {
                Befehlsart::Absolut(Schluessel::kanal(Wertart::DeckTrim, *deck))
            }
            AudioBefehl::DeckSendGain(deck, _) => {
                Befehlsart::Absolut(Schluessel::kanal(Wertart::DeckSend, *deck))
            }
            AudioBefehl::DeckEqGain(deck, band, _) => {
                Befehlsart::Absolut(Schluessel::kanal_und_band(Wertart::DeckEq, *deck, *band))
            }
            AudioBefehl::Crossfader { .. } => {
                Befehlsart::Absolut(Schluessel::einzeln(Wertart::Crossfader))
            }
            AudioBefehl::MasterGainDb(_) => {
                Befehlsart::Absolut(Schluessel::einzeln(Wertart::MasterGain))
            }
            AudioBefehl::MasterEqGain(band, _) => {
                Befehlsart::Absolut(Schluessel::band(Wertart::MasterEq, *band))
            }
            AudioBefehl::CueMix(_) => Befehlsart::Absolut(Schluessel::einzeln(Wertart::CueMix)),
            AudioBefehl::CuePegel(_) => Befehlsart::Absolut(Schluessel::einzeln(Wertart::CuePegel)),
            AudioBefehl::BoothPegel(_) => {
                Befehlsart::Absolut(Schluessel::einzeln(Wertart::BoothPegel))
            }
            AudioBefehl::MikroGain(_) => {
                Befehlsart::Absolut(Schluessel::einzeln(Wertart::MikroGain))
            }

            AudioBefehl::DeckFilter(deck, u, q) if u.is_finite() && q.is_finite() => {
                // Die Deckart kommt in einem eigenen Barrierebefehl. Sweep klassifiziert
                // konservativ: Eine feste Art darf zusätzliche Grenzen behalten.
                Befehlsart::AbsolutMitKlasse(
                    Schluessel::kanal(Wertart::DeckFilter, *deck),
                    crate::audio::dsp::abbildung_fuer(crate::audio::dsp::Filterart::Sweep, *u).0
                        as u8,
                )
            }
            AudioBefehl::MasterFilter(art, u, q) if u.is_finite() && q.is_finite() => {
                Befehlsart::AbsolutMitKlasse(
                    Schluessel::einzeln(Wertart::MasterFilter),
                    (*art as u8) * 4 + crate::audio::dsp::abbildung_fuer(*art, *u).0 as u8,
                )
            }

            // ── Transaktion: trägt Besitz oder wechselt die Struktur ────────────────────────────
            AudioBefehl::DeckLade(..)
            | AudioBefehl::DeckStreamLade(..)
            | AudioBefehl::DeckStreamFenster(..)
            | AudioBefehl::DeckEntlade(_)
            | AudioBefehl::SeqDeckSetzen(..)
            | AudioBefehl::DateivorschauSetzen(..)
            | AudioBefehl::KanaeleSetzen(_)
            | AudioBefehl::ZeitlinienClips(..)
            | AudioBefehl::EffektfolgeSetzen(..) => Befehlsart::Transaktion,

            // ── Der Sequenzer sagt es selbst ──────────────────────────────────────────────────────
            AudioBefehl::Seq(_, befehl) => befehl.art(),

            // ── Diagnose ──────────────────────────────────────────────────────────────────────
            AudioBefehl::Zeitmarke(_)
            | AudioBefehl::DeckTransportMarke(..)
            | AudioBefehl::DeckQuellMarke(..) => Befehlsart::Diagnose,

            // ── Ereignis: jede Anwendung zählt, die Reihenfolge auch ──────────────────────────────
            AudioBefehl::TestTon(_)
            | AudioBefehl::EffektfolgeTempo(..)
            // Werte verschiedener Effekte und Parameter teilen keinen Schlüssel; im Zweifel ein Ereignis.
            | AudioBefehl::EffektParam { .. }
            | AudioBefehl::TestFrequenz(_)
            | AudioBefehl::TestGainDb(_)
            | AudioBefehl::DeckPlay(_)
            | AudioBefehl::DeckGruppenstart(..)
            | AudioBefehl::DeckPause(_)
            | AudioBefehl::DeckStop(_)
            | AudioBefehl::DeckStopBei(..)
            | AudioBefehl::DeckSuche(..)
            | AudioBefehl::DeckSpringeRelativ(..)
            | AudioBefehl::WiederaufbauMarke(_)
            | AudioBefehl::DeckLoop(..)
            | AudioBefehl::DeckBeatloop(..)
            | AudioBefehl::DeckLoopAus(_)
            | AudioBefehl::DeckLoopNaht(..)
            | AudioBefehl::DeckSlip(..)
            | AudioBefehl::DeckSlipPosition(..)
            | AudioBefehl::DeckPitch(..)
            | AudioBefehl::DeckKeylock(..)
            | AudioBefehl::DeckFilter(..)
            | AudioBefehl::DeckFilterTyp(..)
            | AudioBefehl::DeckEqTrennung(..)
            | AudioBefehl::Pfl(..)
            | AudioBefehl::PegelZuruecksetzen
            | AudioBefehl::MonoVorschau(_)
            | AudioBefehl::Satt(_)
            | AudioBefehl::DateivorschauStop
            | AudioBefehl::XfadeSeite(..)
            | AudioBefehl::KanalEffektSetzen { .. }
            | AudioBefehl::MikroWege { .. }
            | AudioBefehl::EffektSetzen { .. }
            | AudioBefehl::MasterFilter(..)
            | AudioBefehl::LimiterSetzen(_)
            | AudioBefehl::MasterAusgang(..)
            | AudioBefehl::SchnittPlay(_)
            | AudioBefehl::SchnittMasterDb(_)
            | AudioBefehl::SchnittFrames(_)
            | AudioBefehl::SchnittSpringen(..)
            | AudioBefehl::SchnittEpoche(..)
            | AudioBefehl::SchnittLoop(..)
            | AudioBefehl::GriffDruecken(..)
            | AudioBefehl::GriffLoesen(..)
            | AudioBefehl::GriffTaktFrame { .. }
            | AudioBefehl::GriffTaktDeck { .. }
            | AudioBefehl::GriffTaktSequenzer(_)
            | AudioBefehl::GriffTaktFrei { .. }
            | AudioBefehl::SchnittLoopAus => Befehlsart::Ereignis,
        }
    }
}

impl SeqBefehl {
    /// Die Art dieses Sequenzer-Befehls für das Zusammenfassen (siehe [`Befehlsart`]).
    ///
    /// Jeder Sequenzer-Befehl ist ein Ereignis, einer mit Besitz eine Transaktion. Pegel, Filter und Sends
    /// je Stimme sähen absolut aus (`StimmeGain`, `StimmeEq`, `StimmeFilter`, `StimmeSend`) — aber sie
    /// gehen an eine Adresse (global oder ein Deck), die der Schlüssel nicht kennt.
    #[deny(clippy::wildcard_enum_match_arm)]
    pub(crate) fn art(&self) -> Befehlsart {
        match self {
            SeqBefehl::Clip(..)
            | SeqBefehl::Spurspeicher(..)
            | SeqBefehl::GeraetSatz(..)
            | SeqBefehl::KlangTafel(..) => Befehlsart::Transaktion,
            SeqBefehl::Angleichen { .. }
            | SeqBefehl::Start
            | SeqBefehl::Stop
            | SeqBefehl::Bpm(_)
            | SeqBefehl::GainDb(_)
            | SeqBefehl::StimmeGain(..)
            | SeqBefehl::Schritt(..)
            | SeqBefehl::Leeren(_)
            | SeqBefehl::Note(_)
            | SeqBefehl::PlatzKopie(..)
            | SeqBefehl::Platz(_)
            | SeqBefehl::Kettenglied(..)
            | SeqBefehl::KettenLaenge(_)
            | SeqBefehl::SchrittNote(..)
            | SeqBefehl::SchrittGate(..)
            | SeqBefehl::SchrittVelocity(..)
            | SeqBefehl::AutomationSetzen(_)
            | SeqBefehl::Swing(_)
            | SeqBefehl::Humanize(..)
            | SeqBefehl::SchrittRatchet(..)
            | SeqBefehl::Choke(..)
            | SeqBefehl::StimmenZahl(_)
            | SeqBefehl::StimmeEq(..)
            | SeqBefehl::StimmeFilter(..)
            | SeqBefehl::StimmeFilterTyp(..)
            | SeqBefehl::StimmenFx { .. }
            | SeqBefehl::StimmeSend(..)
            | SeqBefehl::ClipTonhoehe(..)
            | SeqBefehl::Mix(_)
            | SeqBefehl::Ziel(_)
            | SeqBefehl::Klang(..)
            | SeqBefehl::KlangSatz(..)
            | SeqBefehl::KlangParam(..)
            | SeqBefehl::NoteAn(..)
            | SeqBefehl::NoteAus(..)
            | SeqBefehl::Spielweise(..)
            | SeqBefehl::Sustain(..)
            | SeqBefehl::AlleNotenAus
            | SeqBefehl::SchrittReihe(..)
            | SeqBefehl::NotenAcht(..)
            | SeqBefehl::VelocityAcht(..)
            | SeqBefehl::RatchetReihe(..)
            | SeqBefehl::GeraetParam(..)
            | SeqBefehl::GeraetParamMaske { .. }
            | SeqBefehl::StimmeGainMaske { .. }
            | SeqBefehl::MixMaske { .. }
            | SeqBefehl::Transfer(..) => Befehlsart::Ereignis,
        }
    }
}

/// Ein Befehl für jeden möglichen Schlüssel — nur Tests: sechzehn Kanäle mal Fader, Trim, Send und drei
/// EQ-Bänder, dazu Crossfader, Master-Pegel, drei Master-Bänder, Cue-Mix, Cue-Pegel, Booth-Pegel und der
/// Mikrofon-Pegel. Zwei Verbraucher: `commands::tests` zählt daran [`SCHLUESSEL_ZAHL`] nach, und `audio::tests`
/// schickt sie alle durch den Sendespeicher und prüft, dass er nie über seinen Vorrat wächst.
#[cfg(test)]
pub(crate) fn alle_absoluten_befehle() -> Vec<AudioBefehl> {
    use crate::audio::dsp::Band;
    let baender = [Band::Tief, Band::Mitte, Band::Hoch];
    let mut alle = Vec::new();
    for deck in DeckId::alle() {
        alle.push(AudioBefehl::DeckGainDb(deck, 0.0));
        alle.push(AudioBefehl::DeckTrimDb(deck, 0.0));
        alle.push(AudioBefehl::DeckSendGain(deck, 1.0));
        for band in baender {
            alle.push(AudioBefehl::DeckEqGain(deck, band, 1.0));
        }
    }
    alle.push(AudioBefehl::Crossfader { a: 1.0, b: 1.0 });
    alle.push(AudioBefehl::MasterGainDb(0.0));
    for band in baender {
        alle.push(AudioBefehl::MasterEqGain(band, 1.0));
    }
    alle.push(AudioBefehl::CueMix(0.5));
    alle.push(AudioBefehl::CuePegel(1.0));
    alle.push(AudioBefehl::BoothPegel(1.0));
    alle.push(AudioBefehl::MikroGain(1.0));
    alle
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::TrackPuffer;
    use crate::ressourcen::pcm_stream::{Quelleninfo, StreamVorhalt};
    use std::sync::Arc;

    fn stream(generation: u64, epoche: u64) -> Box<DeckStreamQuelle> {
        let info = Quelleninfo {
            abtastrate: 48_000,
            kanaele: 2,
            frames: Some(96_000),
        };
        let mut vorhalt = StreamVorhalt::neu(0, info).expect("gueltiger Testvorhalt");
        for _ in 0..epoche {
            let plan = vorhalt.steuerung_mut().springen(0);
            vorhalt.plan_uebernehmen(&plan);
        }
        Box::new(DeckStreamQuelle::neu(
            generation,
            info.abtastrate,
            info.frames.unwrap(),
            vorhalt.momentaufnahme(),
        ))
    }

    #[test]
    fn nur_laden_und_entladen_verdraengen_einen_track() {
        let t: GeteilterTrack = Arc::new(TrackPuffer::fuer_test(
            vec![0.0; 4].into_boxed_slice(),
            2,
            48_000,
            2,
        ));
        assert!(AudioBefehl::DeckLade(DeckId::A, t).verdraengt_track());
        assert!(AudioBefehl::DeckStreamLade(DeckId::A, stream(1, 1)).verdraengt_track());
        assert!(AudioBefehl::DeckStreamFenster(DeckId::A, stream(1, 2)).verdraengt_track());
        assert!(AudioBefehl::DeckEntlade(DeckId::B).verdraengt_track());
        // Der Spurspeicher traegt neunzehn Haufenbloecke zurueck, darunter bis zu 256 kB
        // Verzoegerungsleitungen. Ohne diese Zeile faellt der Test nicht, wenn jemand die
        // Variante wieder aus `verdraengt_track` nimmt.
        assert!(
            SeqBefehl::Spurspeicher(Box::new(crate::audio::Spurspeicher::roh(8)), 8)
                .an(Seqadresse::Global)
                .verdraengt_track()
        );

        // Und die dritte, aus demselben Grund: Sie traegt einen ganzen Sequenzer zurueck -
        // rund ein Megabyte Haufen und die `Arc`s aller Clips darin.
        assert!(
            AudioBefehl::SeqDeckSetzen(
                DeckId::A,
                Some(Box::new(crate::audio::Sequenzer::neu(48_000.0)))
            )
            .verdraengt_track()
        );
        // Auch das Wegnehmen: Es gibt den alten Kasten heraus, und der
        // braucht denselben Platz. Ohne diese Zeile bestuende der Test auch
        // dann, wenn nur `Some(..)` eingetragen waere.
        assert!(AudioBefehl::SeqDeckSetzen(DeckId::B, None).verdraengt_track());
        // Ohne diesen Eintrag nähme `befehle_abholen` den Befehl auch bei belegtem Müll und Parkplatz, und
        // `entsorge` liesse den vorigen Parkplatzinhalt im Callback fallen.
        assert!(
            AudioBefehl::EffektfolgeSetzen(
                crate::audio::EffektZiel::Deck { deck: DeckId::A },
                crate::audio::Effektfolge::vorbereiten(&[], 48_000, 120.0, 1, Arc::default())
                    .expect("leere Folge")
            )
            .verdraengt_track()
        );

        for b in [
            AudioBefehl::TestTon(true),
            AudioBefehl::TestFrequenz(440.0),
            AudioBefehl::TestGainDb(-6.0),
            AudioBefehl::DeckPlay(DeckId::A),
            AudioBefehl::DeckPause(DeckId::A),
            AudioBefehl::DeckStop(DeckId::B),
            AudioBefehl::DeckSuche(DeckId::A, 0),
            AudioBefehl::DeckSpringeRelativ(DeckId::A, -1),
            AudioBefehl::DeckLoopNaht(DeckId::A, true),
            AudioBefehl::DeckGainDb(DeckId::B, 0.0),
            AudioBefehl::DeckTrimDb(DeckId::A, 6.0),
            AudioBefehl::DeckSendGain(DeckId::A, 0.0),
            AudioBefehl::DeckFilterTyp(DeckId::A, crate::audio::dsp::Filterart::Band),
            AudioBefehl::Crossfader { a: 1.0, b: 0.0 },
            AudioBefehl::MasterGainDb(0.0),
            AudioBefehl::PegelZuruecksetzen,
            AudioBefehl::SchnittPlay(true),
            AudioBefehl::SchnittMasterDb(-6.0),
            AudioBefehl::SchnittSpringen(0, 1),
            AudioBefehl::SchnittEpoche(1, 0),
            AudioBefehl::SchnittLoop(0, 96_000),
            AudioBefehl::SchnittLoopAus,
            // Der Sequenzer als Quelle eines Kanals: trägt keinen Puffer, verdrängt keinen —
            // auch nicht den Track des Kanals, den er führt.
            SeqBefehl::Ziel(None).an(Seqadresse::Global),
            SeqBefehl::Ziel(Some(DeckId::B)).an(Seqadresse::Global),
            // Die Zeitmarke: traegt keinen Puffer, verdraengt keinen, und wird ohnehin vor dem
            // Mixer abgefangen.
            AudioBefehl::Zeitmarke(0),
        ] {
            assert!(
                !b.verdraengt_track(),
                "{b:?} braucht keinen Entsorgungsplatz"
            );
        }
    }

    #[test]
    fn befehl_bleibt_klein() {
        assert!(
            size_of::<AudioBefehl>() <= 24,
            "AudioBefehl ist {} Byte gross",
            size_of::<AudioBefehl>()
        );
    }

    /// Der Tastengriff der Akkorde passt in den Ring.
    ///
    /// `NotenInstanzId` ist 24 Byte und darf deshalb nicht hier hinein;
    /// gefahren werden zwei Zahlen, aus denen der Callback sie baut. Der
    /// Test misst beides: dass der Befehl klein bleibt und dass die Zahlen
    /// unverändert wieder herauskommen.
    #[test]
    fn akkordbefehl_bleibt_im_budget() {
        let bytes = size_of::<AudioBefehl>();
        println!("AudioBefehl: {bytes} Byte (Budget: 24 Byte)");
        assert!(bytes <= 24, "AudioBefehl ist {bytes} Byte gross");
        assert!(
            size_of::<Tastengriff>() <= 4,
            "der Tastengriff ist {} Byte gross",
            size_of::<Tastengriff>()
        );

        let an = SeqBefehl::NoteAn(crate::audio::Stimme::Bass, 48, 100, Some(7), 3);
        match an {
            SeqBefehl::NoteAn(_, note, velocity, instanz, silbe) => {
                assert_eq!((note, velocity, instanz, silbe), (48, 100, Some(7), 3));
            }
            _ => unreachable!(),
        }
        // Der alte Draht bleibt unterscheidbar — `None` ist nicht Nummer 0.
        let aus = SeqBefehl::NoteAus(
            crate::audio::Stimme::Bass,
            Some(Tastengriff {
                note: 48,
                instanz: 0,
            }),
        );
        match aus {
            SeqBefehl::NoteAus(_, griff) => {
                assert_eq!(
                    griff,
                    Some(Tastengriff {
                        note: 48,
                        instanz: 0
                    })
                );
            }
            _ => unreachable!(),
        }
        assert!(
            !SeqBefehl::AlleNotenAus
                .an(Seqadresse::Global)
                .verdraengt_track()
        );
    }

    #[test]
    fn masterqualitaet_bleibt_im_befehlsbudget() {
        let bytes = size_of::<AudioBefehl>();
        println!("AudioBefehl: {bytes} Byte (Budget: 24 Byte)");
        assert!(bytes <= 24);
        let befehl = AudioBefehl::MasterAusgang(
            crate::audio::master::Mastermodus::Clipper,
            15.848_932,
            crate::audio::master::Masterqualitaet::Oversampled4x,
        );
        match befehl {
            AudioBefehl::MasterAusgang(modus, drive, qualitaet) => {
                assert_eq!(modus, crate::audio::master::Mastermodus::Clipper);
                assert_eq!(drive, 15.848_932);
                assert_eq!(
                    qualitaet,
                    crate::audio::master::Masterqualitaet::Oversampled4x
                );
            }
            _ => unreachable!(),
        }
    }

    // ── Befehlsart: was zusammengefasst werden darf

    /// Ein Vertreter jeder Variante von [`AudioBefehl`] (ohne `Seq`) und von [`SeqBefehl`] (in `Seq` verpackt) — der
    /// Weg, auf dem zwei Wahrheiten gegeneinander gehalten werden: „trägt Besitz“ (`verdraengt_track`, ein
    /// `matches!` mit Liste) und „ist Transaktion“ (`art`, ein `match` ohne Auffangarm).
    fn alle_vertreter() -> Vec<AudioBefehl> {
        use crate::audio::dsp::{Band, Filterart};
        use crate::audio::master::{Mastermodus, Masterqualitaet};
        use crate::audio::{
            Automation, Effekttyp, KlangParam, Klangart, Spurspeicher, Stimme, StimmenModus,
        };
        let track: GeteilterTrack = Arc::new(TrackPuffer::fuer_test(
            vec![0.0; 4].into_boxed_slice(),
            2,
            48_000,
            2,
        ));
        let clip = Arc::clone(&track);
        let a = DeckId::A;
        let global = Seqadresse::Global;
        let s = Stimme::Kick;
        vec![
            AudioBefehl::DateivorschauSetzen(None),
            AudioBefehl::DateivorschauStop,
            AudioBefehl::TestTon(true),
            AudioBefehl::TestFrequenz(440.0),
            AudioBefehl::TestGainDb(-6.0),
            AudioBefehl::DeckLade(a, track),
            AudioBefehl::DeckStreamLade(a, stream(1, 1)),
            AudioBefehl::DeckStreamFenster(a, stream(1, 2)),
            AudioBefehl::DeckEntlade(a),
            AudioBefehl::DeckPlay(a),
            AudioBefehl::DeckPause(a),
            AudioBefehl::DeckStop(a),
            AudioBefehl::DeckSuche(a, 0),
            AudioBefehl::DeckGainDb(a, -6.0),
            AudioBefehl::DeckEqGain(a, Band::Tief, 1.0),
            AudioBefehl::DeckFilter(a, 0.5, 0.7),
            AudioBefehl::DeckLoop(a, 0, 96_000),
            AudioBefehl::DeckLoopAus(a),
            AudioBefehl::DeckSlip(a, true),
            AudioBefehl::DeckSlipPosition(a, 17.5),
            AudioBefehl::DeckPitch(a, 1.0),
            AudioBefehl::DeckKeylock(a, true),
            AudioBefehl::Crossfader { a: 1.0, b: 0.0 },
            AudioBefehl::MasterGainDb(-3.0),
            AudioBefehl::Pfl(a, true),
            AudioBefehl::CueMix(0.5),
            AudioBefehl::CuePegel(1.0),
            AudioBefehl::BoothPegel(1.0),
            AudioBefehl::PegelZuruecksetzen,
            AudioBefehl::MonoVorschau(false),
            AudioBefehl::Satt(true),
            AudioBefehl::XfadeSeite(a, crate::server::XfadeSeite::A),
            AudioBefehl::KanalEffektSetzen {
                deck: a,
                typ: Effekttyp::Echo,
                anteil: 0.0,
                zeit_s: 0.25,
                laenge: 0.3,
                daempfung: 0.5,
                umgangen: true,
            },
            AudioBefehl::MikroWege {
                anlage: false,
                kopfhoerer: false,
            },
            AudioBefehl::MikroGain(1.0),
            AudioBefehl::KanaeleSetzen(2),
            AudioBefehl::SeqDeckSetzen(a, Some(Box::new(crate::audio::Sequenzer::neu(48_000.0)))),
            AudioBefehl::SchnittPlay(true),
            AudioBefehl::SchnittMasterDb(-6.0),
            AudioBefehl::SchnittFrames(1_000),
            AudioBefehl::SchnittSpringen(0, 1),
            AudioBefehl::SchnittEpoche(1, 0),
            AudioBefehl::SchnittLoop(0, 96_000),
            AudioBefehl::SchnittLoopAus,
            AudioBefehl::EffektSetzen {
                typ: Effekttyp::Echo,
                send: 0.0,
                zeit_s: 0.25,
                laenge: 0.3,
                daempfung: 0.5,
            },
            AudioBefehl::DeckTrimDb(a, 6.0),
            AudioBefehl::DeckSendGain(a, 0.0),
            AudioBefehl::DeckFilterTyp(a, Filterart::Band),
            AudioBefehl::MasterEqGain(Band::Tief, 1.0),
            AudioBefehl::MasterFilter(Filterart::Sweep, 0.0, 0.7),
            AudioBefehl::LimiterSetzen(2),
            AudioBefehl::MasterAusgang(Mastermodus::Transparent, 1.0, Masterqualitaet::Standard),
            AudioBefehl::DeckEqTrennung(a, 250.0, 2_500.0),
            AudioBefehl::Zeitmarke(0),
            AudioBefehl::DeckSpringeRelativ(a, -1),
            AudioBefehl::DeckTransportMarke(a, 1),
            AudioBefehl::WiederaufbauMarke(1),
            AudioBefehl::DeckLoopNaht(a, true),
            AudioBefehl::GriffDruecken(
                GriffOrt::Studio,
                GriffDruck {
                    griff: Griff::Stottern8,
                    staerke: 1.0,
                    muster: 0,
                    start: crate::audio::GriffStart::Sofort,
                    schlaege: 0.0,
                },
            ),
            AudioBefehl::GriffLoesen(None, None),
            AudioBefehl::GriffTaktFrame {
                ort: GriffOrt::Studio,
                frame: 0,
                lage: 0.0,
                schlag_frames: 24_000.0,
            },
            AudioBefehl::GriffTaktDeck {
                ort: GriffOrt::Pult,
                deck: a,
                anker_s: 0.0,
                intervall_s: 0.5,
            },
            AudioBefehl::GriffTaktSequenzer(GriffOrt::Studio),
            AudioBefehl::GriffTaktFrei {
                ort: GriffOrt::Pult,
                bpm: 128.0,
            },
            // ── die Sequenzer-Befehle
            SeqBefehl::Angleichen {
                deck: a,
                anker_s: 0.0,
                intervall_s: 0.5,
                grundpitch: 0.0,
            }
            .an(global),
            SeqBefehl::Start.an(global),
            SeqBefehl::Stop.an(global),
            SeqBefehl::Bpm(120.0).an(global),
            SeqBefehl::GainDb(0.0).an(global),
            SeqBefehl::StimmeGain(s, 1.0).an(global),
            SeqBefehl::Schritt(s, 0, true).an(global),
            SeqBefehl::Leeren(0).an(global),
            SeqBefehl::Note(48).an(global),
            SeqBefehl::PlatzKopie(0, 1).an(global),
            SeqBefehl::Spurspeicher(Box::new(Spurspeicher::roh(8)), 8).an(global),
            SeqBefehl::Platz(0).an(global),
            SeqBefehl::Kettenglied(0, 0, 1).an(global),
            SeqBefehl::KettenLaenge(1).an(global),
            SeqBefehl::SchrittNote(s, 0, 48).an(global),
            SeqBefehl::SchrittGate(0, 1).an(global),
            SeqBefehl::SchrittVelocity(s, 0, 100).an(global),
            SeqBefehl::AutomationSetzen(Automation::default()).an(global),
            SeqBefehl::Clip(s, Some(clip)).an(global),
            SeqBefehl::Swing(0.0).an(global),
            SeqBefehl::Humanize(0.0, 0.0).an(global),
            SeqBefehl::SchrittRatchet(s, 0, 1).an(global),
            SeqBefehl::Choke(s, 0).an(global),
            SeqBefehl::StimmenZahl(4).an(global),
            SeqBefehl::StimmeEq(s, Band::Tief, 1.0).an(global),
            SeqBefehl::StimmeFilter(s, 0.0, 0.7).an(global),
            SeqBefehl::StimmeFilterTyp(s, Filterart::Sweep).an(global),
            SeqBefehl::StimmenFx {
                typ: Effekttyp::Echo,
                zeit_s: 0.25,
                laenge: 0.3,
                daempfung: 0.5,
            }
            .an(global),
            SeqBefehl::StimmeSend(s, 0.0).an(global),
            SeqBefehl::ClipTonhoehe(s, 0.0).an(global),
            SeqBefehl::Ziel(None).an(global),
            SeqBefehl::Klang(s, Klangart::Kick).an(global),
            SeqBefehl::KlangSatz(s, Klangart::Kick, [0.0; 3]).an(global),
            SeqBefehl::KlangParam(s, KlangParam::Tiefe, 0.5).an(global),
            SeqBefehl::NoteAn(s, 48, 100, None, 0).an(global),
            SeqBefehl::NoteAus(s, None).an(global),
            SeqBefehl::Spielweise(s, StimmenModus::Poly).an(global),
            SeqBefehl::Sustain(s, true).an(global),
            SeqBefehl::AlleNotenAus.an(global),
            SeqBefehl::Mix(crate::audio::MixBefehl::SummeAktiv(false)).an(global),
            SeqBefehl::MixMaske {
                maske: 0b1,
                was: crate::audio::MixSpurwert::Zug,
                wert: 0.0,
            }
            .an(global),
        ]
    }

    /// Der Name der Variante aus ihrer Debug-Ausgabe: alles vor der ersten Klammer, dem ersten Leerzeichen.
    ///
    /// Die Ausgabe wird nach 48 Zeichen abgebrochen: Der Kopf genügt, und die Debug-Ausgabe eines ganzen
    /// Sequenzers oder Spurspeichers (ein Megabyte Haufen) soll nicht entstehen.
    fn variantenname(befehl: &AudioBefehl) -> String {
        use std::fmt::Write;
        struct Kopf(String);
        impl Write for Kopf {
            fn write_str(&mut self, s: &str) -> std::fmt::Result {
                if self.0.len() + s.len() > 48 {
                    return Err(std::fmt::Error);
                }
                self.0.push_str(s);
                Ok(())
            }
        }
        let mut kopf = Kopf(String::new());
        let _ = write!(kopf, "{befehl:?}");
        kopf.0
            .split(['(', ' ', '{'])
            .next()
            .unwrap_or_default()
            .to_string()
    }

    /// Die elf Arten absoluter Werte, nach dem Namen der Variante. Wer die Tabelle wachsen lässt, ändert sie
    /// hier.
    fn die_elf_absoluten() -> Vec<&'static str> {
        let mut namen = vec![
            "DeckGainDb",
            "DeckTrimDb",
            "DeckSendGain",
            "DeckEqGain",
            "Crossfader",
            "MasterGainDb",
            "MasterEqGain",
            "CueMix",
            "CuePegel",
            "BoothPegel",
            "MikroGain",
        ];
        namen.sort_unstable();
        namen
    }

    /// Die Klassifikation ist ein `match` ohne Auffangarm — vergessen kann niemand eine Variante, aber falsch
    /// zuordnen kann man sie. Dieser Test hält die Zuordnung gegen das, was unabhängig davon feststeht: (1) jede
    /// Variante mit `verdraengt_track() == true` ist eine Transaktion; (2) ein Absoluter trägt keinen Besitz.
    #[test]
    fn die_art_stimmt_mit_den_unabhaengigen_wahrheiten_ueberein() {
        let alle = alle_vertreter();
        assert_eq!(
            alle.len(),
            105,
            "vierundsechzig Varianten von AudioBefehl (ohne Seq mit den sechs der Griffe) und \
             einundvierzig von SeqBefehl (mit `MixMaske`): eine neue Variante braucht hier ihren \
             Vertreter"
        );
        let mut absolut = Vec::new();
        let mut transaktionen = Vec::new();
        for b in &alle {
            let art = b.art();
            if b.verdraengt_track() {
                assert_eq!(
                    art,
                    Befehlsart::Transaktion,
                    "{b:?} verdrängt einen Puffer und muss eine Transaktion sein"
                );
            }
            match art {
                Befehlsart::Absolut(_) => {
                    assert!(
                        !b.verdraengt_track(),
                        "{b:?} trägt Besitz und darf nie in den Speicher"
                    );
                    absolut.push(variantenname(b));
                }
                Befehlsart::AbsolutMitKlasse(_, _) => {
                    assert!(!b.verdraengt_track(), "Filterwerte tragen keinen Besitz");
                    assert!(matches!(
                        b,
                        AudioBefehl::DeckFilter(..) | AudioBefehl::MasterFilter(..)
                    ));
                }
                Befehlsart::Transaktion => transaktionen.push(variantenname(b)),
                Befehlsart::Ereignis | Befehlsart::Diagnose => {}
            }
        }
        absolut.sort();
        assert_eq!(
            absolut,
            die_elf_absoluten(),
            "die elf absoluten Werte der Klassentabelle — nicht mehr und nicht weniger"
        );
        transaktionen.sort();
        let mut erwartet_t = vec![
            "DateivorschauSetzen",
            "DeckLade",
            "DeckStreamLade",
            "DeckStreamFenster",
            "DeckEntlade",
            "SeqDeckSetzen",
            "KanaeleSetzen",
            "Seq",
            "Seq",
        ];
        // Die zwei Sequenzer-Transaktionen stehen in `Seq(..)` verpackt: Ihr Name ist der der Hülle.
        erwartet_t.sort_unstable();
        assert_eq!(
            transaktionen, erwartet_t,
            "die Besitzträger und der Strukturwechsel"
        );

        // (4) Kein Transportbefehl — nichts, dessen Anwendung zählt — ist absolut.
        let a = DeckId::A;
        for b in [
            AudioBefehl::DeckPlay(a),
            AudioBefehl::DeckPause(a),
            AudioBefehl::DeckStop(a),
            AudioBefehl::DeckSuche(a, 0),
            AudioBefehl::DeckSpringeRelativ(a, 1),
            AudioBefehl::DeckLoop(a, 0, 96_000),
            AudioBefehl::DeckLoopAus(a),
            AudioBefehl::DeckLoopNaht(a, true),
            AudioBefehl::DeckSlip(a, true),
            AudioBefehl::DeckSlipPosition(a, 17.5),
            AudioBefehl::DeckPitch(a, 1.0),
            AudioBefehl::DeckKeylock(a, true),
            AudioBefehl::SchnittPlay(true),
            AudioBefehl::SchnittPlay(false),
            AudioBefehl::SchnittSpringen(0, 1),
            AudioBefehl::SchnittEpoche(1, 0),
            AudioBefehl::SchnittLoop(0, 96_000),
            AudioBefehl::SchnittLoopAus,
            SeqBefehl::Start.an(Seqadresse::Global),
            SeqBefehl::Stop.an(Seqadresse::Global),
            SeqBefehl::NoteAn(crate::audio::Stimme::Kick, 48, 100, None, 0).an(Seqadresse::Global),
            SeqBefehl::AlleNotenAus.an(Seqadresse::Global),
        ] {
            assert_eq!(
                b.art(),
                Befehlsart::Ereignis,
                "{b:?} ist ein Transportbefehl: jede Anwendung zählt, nie zusammenfassen"
            );
        }
        // Die Zeitmarke misst nur.
        assert_eq!(AudioBefehl::Zeitmarke(0).art(), Befehlsart::Diagnose);

        // (5) Klassenfolge schützt den Zustand des Filters.
        for b in [
            AudioBefehl::DeckFilter(a, -0.5, 0.7),
            AudioBefehl::DeckFilter(a, 0.5, 0.7),
            AudioBefehl::MasterFilter(crate::audio::dsp::Filterart::Sweep, -0.5, 0.7),
            AudioBefehl::MasterFilter(crate::audio::dsp::Filterart::Sweep, 0.5, 0.7),
        ] {
            assert_eq!(
                b.art(),
                match b {
                    AudioBefehl::DeckFilter(deck, u, _) => Befehlsart::AbsolutMitKlasse(
                        Schluessel::kanal(Wertart::DeckFilter, deck),
                        crate::audio::dsp::abbildung_fuer(crate::audio::dsp::Filterart::Sweep, u).0
                            as u8,
                    ),
                    AudioBefehl::MasterFilter(art, u, _) => Befehlsart::AbsolutMitKlasse(
                        Schluessel::einzeln(Wertart::MasterFilter),
                        (art as u8) * 4 + crate::audio::dsp::abbildung_fuer(art, u).0 as u8,
                    ),
                    _ => unreachable!(),
                },
                "{b:?}: ein Filterzug behält die Klassenfolge"
            );
        }
    }

    /// Die 105 rein absoluten Schlüssel bleiben getrennt von den 17 Filtern.
    /// Dieser Test zählt die rein absoluten Schlüssel nach — an einer Aufzählung, die für jeden möglichen Schlüssel genau einen
    /// Befehl trägt (sechzehn Kanäle mal sechs, dazu neun ohne Kanal): alle sind absolut, keine zwei teilen einen
    /// Schlüssel, und es sind genau `SCHLUESSEL_ZAHL`. Dass die Aufzählung vollständig ist, hält der zweite
    /// Teil: Sie trägt genau die elf Arten der Klassentabelle ([`die_elf_absoluten`]) — kommt eine Art dazu, fällt
    /// erst jener Test, dann dieser.
    #[test]
    fn jeder_moegliche_schluessel_hat_seinen_platz() {
        let alle = alle_absoluten_befehle();
        let mut schluessel: Vec<Schluessel> = Vec::new();
        for b in &alle {
            let Befehlsart::Absolut(s) = b.art() else {
                panic!("{b:?} ist nicht absolut");
            };
            assert!(
                !schluessel.contains(&s),
                "{b:?}: dieser Schlüssel kommt in der Aufzählung zweimal vor"
            );
            schluessel.push(s);
        }
        assert_eq!(
            schluessel.len(),
            ABSOLUTE_SCHLUESSEL_ZAHL,
            "ABSOLUTE_SCHLUESSEL_ZAHL stimmt nicht mit der Zahl der möglichen Schlüssel überein"
        );
        let mut arten: Vec<String> = alle.iter().map(variantenname).collect();
        arten.sort();
        arten.dedup();
        assert_eq!(
            arten,
            die_elf_absoluten(),
            "die Aufzählung trägt jede der elf Arten — und keine andere"
        );
    }

    /// Ein vergessenes Feld hiesse, dass zwei verschiedene Werte denselben Schlüssel tragen — und der spätere den
    /// früheren verschluckte. Je Art: gleiche Deck/Band-Angabe, gleicher Schlüssel (auch bei anderem Wert);
    /// anderes Deck, anderes Band oder andere Art, anderer Schlüssel — über alle sechzehn Kanäle.
    #[test]
    fn schluessel_trennen_deck_und_band() {
        use crate::audio::dsp::Band;
        let schluessel = |befehl: AudioBefehl| match befehl.art() {
            Befehlsart::Absolut(s) => s,
            andere => panic!("{befehl:?} ist nicht absolut, sondern {andere:?}"),
        };
        let (a, b) = (DeckId::A, DeckId::B);

        // Derselbe Wert, derselbe Schlüssel — auch wenn die Zahl eine andere ist.
        assert_eq!(
            schluessel(AudioBefehl::DeckGainDb(a, -3.0)),
            schluessel(AudioBefehl::DeckGainDb(a, -6.0))
        );
        assert_eq!(
            schluessel(AudioBefehl::DeckEqGain(a, Band::Mitte, 0.5)),
            schluessel(AudioBefehl::DeckEqGain(a, Band::Mitte, 1.5))
        );
        assert_eq!(
            schluessel(AudioBefehl::Crossfader { a: 1.0, b: 0.0 }),
            schluessel(AudioBefehl::Crossfader { a: 0.2, b: 0.8 })
        );

        // Jeder Kanal hat seinen eigenen Schlüssel, in jeder Art mit Kanal.
        for bauen in [
            (|d| AudioBefehl::DeckGainDb(d, 0.0)) as fn(DeckId) -> AudioBefehl,
            |d| AudioBefehl::DeckTrimDb(d, 0.0),
            |d| AudioBefehl::DeckSendGain(d, 0.0),
            |d| AudioBefehl::DeckEqGain(d, Band::Hoch, 1.0),
        ] {
            let alle: Vec<_> = (0..u8::try_from(MAX_KANAELE).expect("die Kanalzahl passt in u8"))
                .map(|i| schluessel(bauen(DeckId::neu(i).expect("gültiger Kanal"))))
                .collect();
            for (i, x) in alle.iter().enumerate() {
                for (j, y) in alle.iter().enumerate() {
                    assert_eq!(i == j, x == y, "Kanal {i} gegen Kanal {j}");
                }
            }
        }

        // Jedes Band desselben Decks hat seinen eigenen Schlüssel — am Deck und am Master.
        let baender = [Band::Tief, Band::Mitte, Band::Hoch];
        for (i, x) in baender.iter().enumerate() {
            for (j, y) in baender.iter().enumerate() {
                assert_eq!(
                    i == j,
                    schluessel(AudioBefehl::DeckEqGain(a, *x, 1.0))
                        == schluessel(AudioBefehl::DeckEqGain(a, *y, 1.0)),
                    "Deck-Band {x:?} gegen {y:?}"
                );
                assert_eq!(
                    i == j,
                    schluessel(AudioBefehl::MasterEqGain(*x, 1.0))
                        == schluessel(AudioBefehl::MasterEqGain(*y, 1.0)),
                    "Master-Band {x:?} gegen {y:?}"
                );
            }
        }

        // Jede Art hat ihren eigenen Schlüssel: Kein Paar der elf teilt einen — auch nicht Deck-Band
        // gegen Master-Band mit gleichem Band, und nicht Deck A gegen den Wert ohne Kanal.
        let arten = [
            schluessel(AudioBefehl::DeckGainDb(a, 0.0)),
            schluessel(AudioBefehl::DeckTrimDb(a, 0.0)),
            schluessel(AudioBefehl::DeckSendGain(a, 0.0)),
            schluessel(AudioBefehl::DeckEqGain(a, Band::Tief, 1.0)),
            schluessel(AudioBefehl::Crossfader { a: 1.0, b: 1.0 }),
            schluessel(AudioBefehl::MasterGainDb(0.0)),
            schluessel(AudioBefehl::MasterEqGain(Band::Tief, 1.0)),
            schluessel(AudioBefehl::CueMix(0.5)),
            schluessel(AudioBefehl::CuePegel(1.0)),
            schluessel(AudioBefehl::BoothPegel(1.0)),
            schluessel(AudioBefehl::MikroGain(1.0)),
        ];
        for (i, x) in arten.iter().enumerate() {
            for (j, y) in arten.iter().enumerate() {
                assert_eq!(i == j, x == y, "Art {i} gegen Art {j}");
            }
        }
        // Und derselbe Befehl an einem anderen Kanal ist ein anderer Schlüssel (Kontrollfall der Schleife oben).
        assert_ne!(
            schluessel(AudioBefehl::DeckGainDb(a, 0.0)),
            schluessel(AudioBefehl::DeckGainDb(b, 0.0))
        );
    }
}
