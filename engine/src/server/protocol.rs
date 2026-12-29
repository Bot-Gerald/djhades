//! Das Drahtformat zwischen Oberfläche und Engine.
//!
//! Diese Datei ist die einzige Wahrheit über die Nachrichten.
//!
//! Beispiel auf der Leitung:
//! ```text
//! → {"type":"loadTrack","id":7,"deck":"a","path":"C:/Musik/lied.mp3"}
//! ← {"type":"trackLoaded","id":7,"deck":"a","track":{"name":"lied.mp3",…}}
//! ← {"type":"status","audio":{…},"decks":[{…},{…}],"master":{…}}
//! ```

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::decktempo::{DeckTempo, Tempoart};
use crate::deck::{DeckId, MAX_KANAELE};

#[path = "instrumentwissen.rs"]
pub(crate) mod instrumentwissen;

/// Wird beim Verbindungsaufbau ausgetauscht. Wird erhöht, sobald eine Änderung
/// eine ältere Oberfläche brechen würde.
pub const PROTOCOL_VERSION: u32 = 5;

/// Ein benannter Klangregler innerhalb eines atomaren [`Command::SeqKlang`].
///
/// Namen bleiben auf der Leitung lesbar und stabil. Der Server ordnet sie
/// vor dem Echtzeitpfad in das feste Dreierfeld des Instruments ein.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KlangreglerWert {
    pub param: String,
    pub wert: f32,
}

/// Ein Eintrag der Klangpalette, wie ihn `seqPresets` meldet.
///
/// Die Abbildung der Makros kommt mit. Ohne sie müsste die Oberfläche die Tabelle
/// aus `presets.rs` abschreiben, und zwei Listen laufen auseinander.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetEintrag {
    /// Die stabile Kennung. Umbenannt wird sie nur mit Rückweg.
    pub id: &'static str,
    /// Fehlt bei fast allen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub frueher: Vec<String>,
    pub name: &'static str,
    /// `kick`, `bass`, `stab`, `drum` oder `fx`.
    pub gruppe: &'static str,
    /// Welches Instrument klingt — ein Name aus `Klangart`.
    pub klang: &'static str,
    /// Die fünf Makros 0…1: Länge, Tonhöhe, Bewegung, Drive, Ausgangspegel.
    pub makros: [f32; crate::audio::presets::MAKRO_ZAHL],
    /// Wohin jedes Makro zeigt, in derselben Reihenfolge.
    pub makro_ziele: [Option<Makroziel>; crate::audio::presets::MAKRO_ZAHL],
    /// Der Stimmenpegel dieses Presets in Dezibel.
    pub ausgangspegel_db: f32,
    /// Kanonisierte Klangwerte, unabhängig von der Makroabbildung.
    pub parameter: Vec<serde_json::Value>,
}

/// Wohin ein Makro bei einer Klangart zeigt.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Makroziel {
    /// Der Name des Reglers, den es bewegt.
    pub param: &'static str,
    /// Und über welchen Bereich, linear.
    pub von: f32,
    pub bis: f32,
}

/// Die Rampe, wie sie im Statusbericht steht.
///
/// Ein eigenes Objekt und nicht sechs lose Felder: Die sechs Zahlen ergeben nur
/// zusammen einen Sinn, und die Oberfläche reicht sie als Ganzes durch.
/// `Deserialize` steht hier, weil die Rampe mitgespeichert wird.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationBericht {
    pub an: bool,
    pub ziel: AutoZielWahl,
    pub von: f32,
    pub bis: f32,
    pub start: u8,
    pub laenge: u8,
}

impl From<crate::audio::Automation> for AutomationBericht {
    fn from(a: crate::audio::Automation) -> Self {
        Self {
            an: a.an,
            ziel: AutoZielWahl::von_ziel(a.ziel),
            von: a.von,
            bis: a.bis,
            start: a.start,
            laenge: a.laenge,
        }
    }
}

/// Der Rückweg — aus der Datei zurück in die Engine.
impl From<AutomationBericht> for crate::audio::Automation {
    fn from(b: AutomationBericht) -> Self {
        Self {
            an: b.an,
            ziel: b.ziel.zu_ziel(),
            von: b.von,
            bis: b.bis,
            start: b.start,
            laenge: b.laenge,
        }
    }
}

impl Default for AutomationBericht {
    fn default() -> Self {
        crate::audio::Automation::default().into()
    }
}

/// Die Vorgabe ist [`Aufnahmequelle::Master`].
///
/// `beides` heisst zwei Dateien, nicht eine gemischte.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Aufnahmequelle {
    /// Die Summe — was aus dem Lautsprecher kommt. Vorgabe.
    #[default]
    Master,
    /// Nur das Mikrofon, trocken.
    Mikrofon,
    /// Beides, in zwei Dateien.
    ///
    /// `beide` wird als zweites Wort dafür angenommen.
    #[serde(alias = "beide")]
    Beides,
    /// Was andere Programme am Rechner spielen, ohne den eigenen Ton.
    Rechner,
}

impl Aufnahmequelle {
    /// Ob die Summe mitgeschrieben wird.
    pub fn mit_master(self) -> bool {
        matches!(self, Self::Master | Self::Beides)
    }

    /// Ob das Mikrofon mitgeschrieben wird.
    pub fn mit_mikrofon(self) -> bool {
        matches!(self, Self::Mikrofon | Self::Beides)
    }

    /// Ob mitgeschrieben wird, was andere Programme spielen. Das läuft immer allein.
    pub fn mit_rechner(self) -> bool {
        matches!(self, Self::Rechner)
    }
}

/// Welcher Effekt im Master-Slot steckt — im Protokoll als Wort.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum EffektWahl {
    Echo,
    Hall,
}

impl EffektWahl {
    pub fn zu_typ(self) -> crate::audio::Effekttyp {
        match self {
            Self::Echo => crate::audio::Effekttyp::Echo,
            Self::Hall => crate::audio::Effekttyp::Hall,
        }
    }
}

/// Der Insert-Slot eines Kanals, wie er im Statusbericht steht.
///
/// Neben [`EffektBericht`] und nicht statt ihm: Der Master-Slot ist der eine
/// grosse, dieser hier gehoert dem Kanal. Beide tragen dieselben Werte, weil
/// dahinter dieselben Bausteine stehen.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KanalEffektBericht {
    pub typ: EffektWahl,
    /// Ob der Slot umgangen ist. Vorgabe `true` — und dann aendert er
    /// kein Bit.
    pub umgangen: bool,
    /// Wie viel vom nassen Signal dazukommt, 0…1.
    pub anteil: f32,
    /// Echo: Verzoegerung in Beats. Beim Hall unbenutzt.
    pub beats: f64,
    /// Das Tempo, auf das sich `beats` bezieht.
    ///
    /// Die Engine setzt es, nicht der Client. Beim Master-Slot schickt die
    /// Oberflaeche es mit, weil die Summe kein eigenes Tempo hat und eine Rangfolge
    /// braucht; ein Kanal hat eines.
    pub bpm: f64,
    /// Worauf sich `bpm` bezieht.
    ///
    /// Dieselben drei Werte wie bei der Beatloop und aus demselben Grund: Es ist
    /// dieselbe Frage — welche Uhr? Ein zweites Vokabular fuer dieselbe Sache waere
    /// eines zu viel.
    pub bpm_bezug: LoopbasisArt,
    /// Echo: Nachhallzeit in Sekunden. Hall: Raumgroesse 0…1.
    pub laenge: f32,
    /// Wie stark die Hoehen verschwinden, 0…1.
    pub daempfung: f32,
}

impl Default for KanalEffektBericht {
    /// Umgangen, mit denselben Zahlen, mit denen der Master-Slot startet.
    fn default() -> Self {
        Self {
            typ: EffektWahl::Echo,
            umgangen: true,
            anteil: 0.0,
            beats: 0.5,
            bpm: 128.0,
            // Nicht `Grid`: Ein frischer Slot gehoert zu einem Deck ohne
            // Track, und 128 ist die Vorgabe des Sequenzers, nicht die
            // eines Beatgrids. Sobald ein Track liegt, zieht der
            // Waechter beides nach.
            bpm_bezug: LoopbasisArt::Sequenzer,
            laenge: 2.0,
            daempfung: 0.5,
        }
    }
}

impl KanalEffektBericht {
    /// Macht aus dem gemeldeten Stand den Befehl fuer den Audio-Thread.
    ///
    /// Eine Rechnung, zwei Aufrufer — `setKanalEffekt` und der
    /// Neuaufbau. Dieselbe Aufteilung wie bei [`EffektBericht::zu_befehl`],
    /// und aus demselben Grund: Zwei Kopien laufen auseinander.
    pub fn zu_befehl(&self, deck: DeckId) -> crate::commands::AudioBefehl {
        let zeit = crate::audio::dsp_sekunden_aus_beats(self.bpm, self.beats);
        let laenge = match self.typ {
            EffektWahl::Echo => {
                crate::audio::dsp_rueckkopplung_aus_nachhall(zeit, f64::from(self.laenge))
            }
            EffektWahl::Hall => self.laenge,
        };
        crate::commands::AudioBefehl::KanalEffektSetzen {
            deck,
            typ: self.typ.zu_typ(),
            anteil: self.anteil,
            zeit_s: zeit as f32,
            laenge,
            daempfung: self.daempfung,
            umgangen: self.umgangen,
        }
    }
}

/// Macht aus dem Stand des Stimmen-Effektpaars den Befehl für den Audio-Thread.
///
/// Eine Rechnung, zwei Aufrufer — `seqFx` in `ws.rs` und der Neuaufbau in
/// `geraetewechsel.rs`. Dieselbe Aufteilung wie bei [`EffektBericht::zu_befehl`],
/// und aus demselben Grund: Zwei Kopien laufen auseinander.
pub fn seq_fx_werte(
    typ: EffektWahl,
    beats: f64,
    laenge: f32,
    daempfung: f32,
    seq_bpm: f64,
) -> (crate::audio::Effekttyp, f32, f32, f32) {
    let zeit = crate::audio::dsp_sekunden_aus_beats(seq_bpm, beats);
    let werk_laenge = match typ {
        EffektWahl::Echo => crate::audio::dsp_rueckkopplung_aus_nachhall(zeit, f64::from(laenge)),
        EffektWahl::Hall => laenge,
    };
    (typ.zu_typ(), zeit as f32, werk_laenge, daempfung)
}

/// Dieselbe Rechnung, fertig als Befehl für den Ring.
///
/// Zwei Funktionen und keine mit einem Schalter: `ws.rs` und der Neuaufbau
/// wollen den Befehl, der Offline-Render (`muster::rechne`) ruft den Setter
/// direkt und braucht die Werte. Ein `if let` auf eine Enum-Variante, die
/// immer dieselbe ist, wäre an dieser Stelle eine stille Falle — schlüge
/// sie einmal fehl, bliebe das Gerät ungestellt und niemand erführe es.
pub fn seq_fx_befehl(
    adresse: crate::commands::Seqadresse,
    typ: EffektWahl,
    beats: f64,
    laenge: f32,
    daempfung: f32,
    seq_bpm: f64,
) -> crate::commands::AudioBefehl {
    let (typ, zeit_s, laenge, daempfung) = seq_fx_werte(typ, beats, laenge, daempfung, seq_bpm);
    crate::commands::SeqBefehl::StimmenFx {
        typ,
        zeit_s,
        laenge,
        daempfung,
    }
    .an(adresse)
}

/// Der Effekt-Slot, wie er im Statusbericht steht.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffektBericht {
    pub typ: EffektWahl,
    pub send: f32,
    pub beats: f64,
    pub bpm: f64,
    pub laenge: f32,
    pub daempfung: f32,
}

impl Default for EffektBericht {
    /// Die Vorgabe des Master-Slots: ein Echo auf Send 0. Der Effekt ist da, tut aber nichts, bis jemand ihn aufzieht — ein
    /// Hall, der beim Start mitläuft, wäre eine Überraschung. Eine Stelle: Der Spiegel (`AppState::neu`) startet mit
    /// ihr, und eine Pultdatei, der der Effekt fehlt, bekommt sie.
    fn default() -> Self {
        Self {
            typ: EffektWahl::Echo,
            send: 0.0,
            beats: 0.5,
            bpm: 128.0,
            laenge: 2.0,
            daempfung: 0.5,
        }
    }
}

impl EffektBericht {
    /// Macht aus dem gemeldeten Stand den Befehl für den Audio-Thread.
    ///
    /// Eine Rechnung, zwei Aufrufer — `setEffekt` (`ws.rs`) und der Neuaufbau
    /// (`geraetewechsel.rs`). Eine zweite Kopie der Rechnung liefe auseinander.
    pub fn zu_befehl(&self) -> crate::commands::AudioBefehl {
        let zeit = crate::audio::dsp_sekunden_aus_beats(self.bpm, self.beats);
        let laenge = match self.typ {
            EffektWahl::Echo => {
                crate::audio::dsp_rueckkopplung_aus_nachhall(zeit, f64::from(self.laenge))
            }
            EffektWahl::Hall => self.laenge,
        };
        crate::commands::AudioBefehl::EffektSetzen {
            typ: self.typ.zu_typ(),
            send: self.send,
            zeit_s: zeit as f32,
            laenge,
            daempfung: self.daempfung,
        }
    }
}

/// Was eine Rampe steuert — im Protokoll als Wort, nicht als Zahl.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AutoZielWahl {
    BassFilter,
    Lautstaerke,
}

impl AutoZielWahl {
    pub fn zu_ziel(self) -> crate::audio::AutoZiel {
        match self {
            Self::BassFilter => crate::audio::AutoZiel::BassFilter,
            Self::Lautstaerke => crate::audio::AutoZiel::Lautstaerke,
        }
    }

    pub fn von_ziel(z: crate::audio::AutoZiel) -> Self {
        match z {
            crate::audio::AutoZiel::BassFilter => Self::BassFilter,
            crate::audio::AutoZiel::Lautstaerke => Self::Lautstaerke,
        }
    }
}

/// Oberfläche → Engine.
///
/// `deny_unknown_fields` ist Absicht: ein Tippfehler im Feldnamen soll auffallen, statt
/// still ignoriert zu werden.
#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "art",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum MasterAuswahl {
    AktuellesPult,
    Projektmaster {
        projekt: String,
        erwartete_revision: String,
        tempo_bpm: f64,
    },
}

/// Erwartete gespeicherte Fassung plus lokale Schnittsicht. Keine implizite Speicherung.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittKanonisch {
    pub projekt: String,
    pub edit_revision: u64,
    pub revision: String,
    pub sicht: serde_json::Value,
    /// Temporäre Hände an Root-Audiospuren dieser vollständigen Sicht. Kein Speichern.
    #[serde(default)]
    pub haende: Vec<SchnittKanonischeHand>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittKanonischeHand {
    pub spur: usize,
    pub hand: SchnittHand,
}

/// Der Schwung eines Musters, der nur im gerade verlangten Plan steht ([`Command::SeqZeitlinieAktivieren`]).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Schwungvorschau {
    pub muster: crate::projekt::ObjectId,
    pub schwung: crate::projekt::Shuffle,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Command {
    VergleichLesen {
        id: u32,
    },
    VergleichMelden {
        id: u32,
        vergleiche: super::vergleich::Vergleiche,
        #[serde(default)]
        auftrag: Option<u64>,
        #[serde(default)]
        angewendet: bool,
    },
    VergleichSetzen {
        id: u32,
        sitzung: u32,
        deck: DeckId,
        vergleich: Option<DeckId>,
        erwartet: u64,
    },
    /// Additive Messhuelle: innen derselbe bestehende normale Regler mit identischer id.
    ReglerGemessen {
        id: u32,
        stream_generation: u64,
        regler: Box<Command>,
    },
    /// Dauerhafte Own-Quittung für einzelne Regler; ein Mixecho bestätigt keine Audioanwendung.
    ReglerVerfolgt {
        id: u32,
        stream_generation: u64,
        regler: Box<Command>,
    },
    ReglerMessungStart {
        id: u32,
        stream_generation: u64,
    },
    ReglerMessungEnde {
        id: u32,
        stream_generation: u64,
    },
    ReglerMessungHolen {
        id: u32,
        stream_generation: u64,
    },
    SchnittMasterAuftrag {
        id: u32,
        name: String,
        auswahl: MasterAuswahl,
    },
    SchnittVorhoeren {
        id: u32,
        name: String,
        tempo: f64,
        #[serde(default)]
        tempo_karte: Option<crate::projekt::TempoMap>,
        #[serde(default)]
        kanonisch: Option<SchnittKanonisch>,
        clips: Vec<SchnittClip>,
        #[serde(default)]
        spuren: Vec<SchnittSpur>,
        #[serde(default)]
        master_db: f32,
        #[serde(default)]
        bereich: Option<SchnittBereich>,
        #[serde(default)]
        fahne: bool,
        #[serde(default)]
        master_auftrag: Option<crate::audio::masterauftrag::MasterSchnappschuss>,
        /// Klingt gerade eine gleich lange Vorschau, geht es an ihrer Stelle weiter statt von vorn.
        #[serde(default)]
        fortsetzen: bool,
        /// Aus dem Studio vorgehört: so leise wie das Studio.
        #[serde(default)]
        studio: bool,
    },
    DateivorschauStop {
        id: u32,
    },
    /// Lebenszeichen und Laufzeitmessung. Antwort ist [`Event::Pong`].
    Ping {
        id: u32,
    },
    /// Metadaten und Projektbindungen nach Drahtabriss erneut lesen.
    KontextLesen {
        id: u32,
    },

    // ── Testton ────────────────────────────────────────────────────────
    /// Testton ein- oder ausschalten.
    TestTon {
        id: u32,
        an: bool,
    },
    /// Frequenz des Testtons in Hertz.
    SetFreq {
        id: u32,
        hz: f32,
    },
    /// Lautstärke des Testtons in Dezibel.
    SetGain {
        id: u32,
        gain_db: f32,
    },

    // ── Deck ───────────────────────────────────────────────────────────
    /// Lädt eine Datei. Antwort ist [`Event::TrackLoaded`].
    LoadTrack {
        id: u32,
        deck: DeckId,
        path: String,
    },
    /// Nimmt den Track herunter.
    UnloadTrack {
        id: u32,
        deck: DeckId,
    },
    /// Wiedergabe starten.
    Play {
        id: u32,
        deck: DeckId,
    },
    /// Anhalten, Position behalten.
    Pause {
        id: u32,
        deck: DeckId,
    },
    /// Anhalten und an den Anfang zurückspulen.
    Stop {
        id: u32,
        deck: DeckId,
    },
    /// Der Cue-Knopf des Decks, gedrückt (`true`) oder losgelassen (`false`) — wie an einem DJ-Spieler.
    ///
    /// Gedrückt: Läuft das Deck, springt es an den Cue-Punkt und hält an. Steht es auf dem Cue-Punkt, spielt es,
    /// solange der Knopf gehalten wird.
    Cue {
        id: u32,
        deck: DeckId,
        gedrueckt: bool,
    },
    /// Einen Griff drücken (`an: true`) oder loslassen (`an: false`) — Live-Effekte im Takt, die wirken, solange
    /// man sie hält. Derselbe Befehl noch einmal stellt an einem gehaltenen Griff nur Stärke und Muster.
    ///
    /// `ort`: `studio` (die Summe des Sequenzers) oder `pult` (die Summe des Pults vor dem Limiter).
    GriffHalten {
        id: u32,
        ort: crate::audio::GriffOrt,
        griff: crate::audio::Griff,
        #[serde(default = "volle_staerke")]
        staerke: f32,
        an: bool,
        #[serde(default)]
        muster: Option<u8>,
        #[serde(default)]
        start: crate::audio::GriffStart,
        #[serde(default)]
        schlaege: Option<f32>,
    },
    /// Griffe loslassen: ohne `griff` alle des Orts, ohne `ort` an beiden Orten.
    ///
    /// `landen` gibt es nur für `drop` an einem Ort: Statt sofort zu enden, macht er einen Schlag Stille und schlägt auf der
    /// nächsten Eins ein. Ohne das Feld bricht auch er ab.
    GriffLoesen {
        id: u32,
        #[serde(default)]
        ort: Option<crate::audio::GriffOrt>,
        #[serde(default)]
        griff: Option<crate::audio::Griff>,
        #[serde(default)]
        landen: bool,
    },
    /// An eine Position in Sekunden springen.
    Seek {
        id: u32,
        deck: DeckId,
        position_s: f64,
    },
    /// Kanalfader des Decks in Dezibel.
    SetDeckGain {
        id: u32,
        deck: DeckId,
        gain_db: f32,
    },
    /// Der Trim des Kanals in Dezibel, −12…+12.
    ///
    /// Ein zweiter Regler neben [`Command::SetDeckGain`], kein Ersatz: Der
    /// Trim sitzt im Mixer vor dem Isolator und darf auch anheben.
    SetDeckTrim {
        id: u32,
        deck: DeckId,
        gain_db: f32,
    },
    /// Der Effekt-Send dieses Kanals, 0…1.
    ///
    /// Wie viel der Kanal in den einen Slot am Master schickt — abgegriffen post-Fader
    /// und post-Crossfader.
    ///
    /// Kein Ersatz für `setEffekt`, sondern der zweite Griff am selben Slot:
    /// `setEffekt.send` sagt, wie laut der Effekt ist, dieser hier,
    /// wer ihn füttert.
    SetDeckSend {
        id: u32,
        deck: DeckId,
        wert: f32,
    },
    /// Der PFL-Schalter eines Kanals: Vorhören im Kopfhörer.
    ///
    /// Der Abgriff ist parallel und pre-Fader — der Klang der Anlage ändert sich
    /// dadurch nicht.
    SetPfl {
        id: u32,
        deck: DeckId,
        an: bool,
    },
    /// Cue/Master im Kopfhörer: 0 = nur Cue, 1 = nur Master.
    SetCueMix {
        id: u32,
        wert: f32,
    },
    /// Der Kopfhörerpegel in Dezibel, −60…0.
    ///
    /// Kein Bereich über 0 dB: Ein Kopfhörer am Ohr ist der falsche Ort für
    /// einen Vorverstärker.
    SetCuePegel {
        id: u32,
        gain_db: f32,
    },
    /// Mono ausschließlich für den Geräte-Monitor; Export und Aufnahme bleiben Stereo.
    SetMonoVorschau {
        id: u32,
        an: bool,
    },
    /// „Satt“: Je leiser der Hörpegel des Studios steht, desto mehr Bass kommt zurück. Nur zum Hören; gerechnete Dateien
    /// und Decks tragen es nie, ein Mitschnitt schon.
    SetSatt {
        id: u32,
        an: bool,
    },
    /// Der Booth-Pegel in Dezibel, −60…0.
    ///
    /// Der Monitorausgang für die Kabine — dasselbe Programm wie der Master,
    /// aber mit eigenem Pegel unabhängig vom Summenregler. Auch hier kein
    /// Bereich über 0 dB: Ein Ausgang, der anheben darf, ist ein Verstärker,
    /// und den hat die Kabine schon.
    SetBoothPegel {
        id: u32,
        gain_db: f32,
    },
    /// Ein EQ-Band eines Decks. `wert` läuft von 0 (zu) über 0,5 (neutral)
    /// bis 1 (oberer Anschlag, per Vorgabe +6 dB).
    SetEq {
        id: u32,
        deck: DeckId,
        band: Bandwahl,
        wert: f32,
        /// `true` = Isolator mit echtem Kill am Anschlag, `false` = weiche EQ-Kurve bis
        /// `cutDb`.
        isolator: bool,
    },
    /// Die Kennlinie der drei Bänder eines Decks.
    ///
    /// Im Isolator-Modus bleibt der untere Ast quadratisch bis zur exakten Null —
    /// `isolator` in [`Command::SetEq`] behält seine Bedeutung, und `cut_db` greift
    /// dort nicht.
    ///
    /// Nach diesem Befehl schickt die Engine die drei Bandfaktoren des Decks
    /// von sich aus neu, aus den gemerkten Knopfstellungen: Ohne das änderte
    /// sich erst beim nächsten Anfassen eines Reglers etwas am Klang.
    SetEqKennlinie {
        id: u32,
        deck: DeckId,
        boost_db: f32,
        cut_db: f32,
    },

    // ── Mixer ──────────────────────────────────────────────────────────
    /// Tempo eines Decks in Prozent. 0 ist Originalgeschwindigkeit,
    /// +8 bedeutet acht Prozent schneller. Die Tonhöhe wandert mit.
    SetPitch {
        id: u32,
        deck: DeckId,
        prozent: f64,
    },
    /// Ausdrueckliche Quelle fuer das musikalische Raster dieses Tracks.
    /// `bpm: null` stellt die echte Originalanalyse wieder her. Eine alte
    /// `quelle_version` wird nach einem Trackwechsel verworfen.
    SetDeckTempo {
        id: u32,
        deck: DeckId,
        quelle_version: u64,
        bpm: Option<f64>,
        anchor_s: f64,
        #[serde(default)]
        art: Tempoart,
    },
    /// Key-Lock ein oder aus: Tempo ändern, Tonhöhe halten.
    SetKeylock {
        id: u32,
        deck: DeckId,
        an: bool,
    },
    /// Virtuelle Datei-Uhr fuer voruebergehende Schleifen und Spruenge.
    SetSlip {
        id: u32,
        deck: DeckId,
        an: bool,
    },

    /// Legt eine Schleife über `beats` Beats ab der aktuellen Stelle.
    ///
    /// Ein Analyse-/Handraster bestimmt die Quellbeats. Ohne Raster gilt
    /// die im Status benannte Haus-/Sequenzerzeitbasis einschliesslich Pitch.
    SetBeatloop {
        id: u32,
        deck: DeckId,
        beats: f64,
    },
    /// Legt eine Schleife über einen frei gewählten Bereich, in Sekunden.
    ///
    /// Der Gegenpol zu `SetBeatloop`: Dort bestimmt das Beatgrid, wo die Schleife
    /// anfängt und wie lang sie ist.
    ///
    /// Braucht kein Beatgrid.
    SetLoop {
        id: u32,
        deck: DeckId,
        von_s: f64,
        bis_s: f64,
        /// Die Grenzen liegen auf Schlägen: Ein laufendes Deck behält seine Lage im Schlag, statt an den Anfang zu
        /// springen, und die Schleife trägt ihre Schläge als Basis. Gilt nur mit Beatgrid und einer Länge in ganzen
        /// Schlägen; sonst ist es der freie Bereich.
        #[serde(default)]
        im_takt: bool,
    },
    /// Exakte Frames der geladenen Quelle; keine Sekundenrundung und kein Snap.
    SetLoopFrames {
        id: u32,
        deck: DeckId,
        quelle_version: u64,
        von_frame: u64,
        bis_frame: u64,
    },
    /// Schaltet die Schleife ab.
    ClearLoop {
        id: u32,
        deck: DeckId,
    },
    /// Freiwillige Stereo-Nahtbehandlung ohne Änderung der Loopgrenzen.
    SetLoopNaht {
        id: u32,
        deck: DeckId,
        sanft: bool,
    },

    /// Setzt einen Hotcue an die aktuelle Position des Decks.
    SetHotcue {
        id: u32,
        deck: DeckId,
        index: u8,
        #[serde(default)]
        position_s: Option<f64>,
    },
    /// Springt zu einem Hotcue. Ohne gesetzten Cue passiert nichts.
    JumpHotcue {
        id: u32,
        deck: DeckId,
        index: u8,
    },
    /// Löscht einen Hotcue.
    ClearHotcue {
        id: u32,
        deck: DeckId,
        index: u8,
    },

    /// Filter-Sweep eines Decks. `stellung` läuft von −1 (Tiefpass ganz zu)
    /// über 0 (neutral) bis +1 (Hochpass ganz zu), `guete` von 0,707 bis 4.
    SetFilter {
        id: u32,
        deck: DeckId,
        stellung: f32,
        guete: f32,
    },
    /// Welchen Filter der Regler bedient.
    ///
    /// `lp`, `hp` und `bp` sperren den Regler auf einen Typ und legen ihm den ganzen
    /// Weg von 20 Hz bis 20 kHz als Eckfrequenz unter.
    SetFilterTyp {
        id: u32,
        deck: DeckId,
        typ: Filterwahl,
    },

    /// Crossfader-Stellung: −1 ganz auf A, 0 Mitte, +1 ganz auf B.
    ///
    /// Die drei Formfelder tragen `#[serde(default)]`.
    SetCrossfader {
        id: u32,
        position: f32,
        /// `mix` (additiv, Standard), `club` (Constant Power) oder `cut`.
        ///
        /// Zusammen mit `kurveWert` wählt dieses Feld nur noch die
        /// Familie: `mix` ist additiv, `club` und `cut` sind konstante
        /// Leistung. Die beiden lassen sich nicht verschmelzen — in der Mitte
        /// stehen sie auf 1,0 beziehungsweise 0,707.
        kurve: Kurvenwahl,
        /// Die stufenlose Kurvenstrecke, 0…1.
        ///
        /// 0 ist Exponent 1, 1 ist Exponent 1000 — logarithmisch dazwischen.
        /// Fehlt das Feld, gilt der feste Exponent von `kurve`, und das ist
        /// nicht dasselbe wie 0: Nur so bleibt `club` bit-genau `club`.
        #[serde(default)]
        kurve_wert: Option<f32>,
        /// Totzone je Seite, `[links, rechts]`, 0…0,5 der Faderreise.
        #[serde(default)]
        cut_in: [f32; 2],
        /// Hamster: die Faderreise wird gespiegelt, `x' = 1 − x`.
        #[serde(default)]
        hamster: bool,
    },
    /// Summenlautstärke in Dezibel.
    SetMasterGain {
        id: u32,
        gain_db: f32,
    },
    /// Ein Band des Master-Isolators.
    ///
    /// Derselbe Reglerweg wie [`Command::SetEq`], nur ohne `deck`: `wert`
    /// läuft von 0 (zu) über 0,5 (neutral) bis 1 (oberer Anschlag,
    /// +9 dB — der Master-Isolator großer Club-Mixer, nicht die +6 dB des
    /// Kanalzugs). `isolator` wählt zwischen echtem Kill und der weichen
    /// EQ-Kurve, genau wie am Deck.
    SetMasterEq {
        id: u32,
        band: Bandwahl,
        wert: f32,
        isolator: bool,
    },
    /// Der Master-Filter.
    ///
    /// Derselbe Reglerweg wie [`Command::SetFilter`], nur ohne `deck`:
    /// `stellung` läuft von −1 (Tiefpass ganz zu) über 0 (neutral) bis +1
    /// (Hochpass ganz zu), `guete` von 0,5 bis 4.
    ///
    /// `typ` trägt `#[serde(default)]` und ist damit `sweep`, wenn es fehlt.
    SetMasterFilter {
        id: u32,
        stellung: f32,
        guete: f32,
        #[serde(default)]
        typ: Filterwahl,
    },
    /// Die Stufe des Limiters am Ausgang.
    ///
    /// Legacy: `0` ist aus. Neue Modi: `0`/`1` sind Grundschutz −1 dBFS, `2` bis `6`
    /// senken die Decke um 3 bis 15 dB.
    SetLimiter {
        id: u32,
        stufe: u8,
    },
    /// Ausgangsklang. Drive gilt für Saturator/Clipper, 0 bis +24 dB.
    SetMasterAusgang {
        id: u32,
        modus: crate::audio::master::Mastermodus,
        #[serde(default)]
        drive_db: f32,
        /// Fehlt das Feld bei einem aelteren Client, bleibt dessen bisheriger
        /// 1x-Klang unveraendert.
        #[serde(default)]
        qualitaet: crate::audio::master::Masterqualitaet,
    },
    /// Auf welche Seite des Crossfaders ein Kanal gelegt ist.
    SetXfadeSeite {
        id: u32,
        deck: DeckId,
        seite: XfadeSeite,
    },
    /// Wie viele Kanäle mitlaufen sollen — 1 bis `maxKanaele` aus `hello`.
    ///
    /// Wird die Zahl kleiner, entlädt der Steuerpfad die wegfallenden Kanäle, bevor er
    /// den Befehl schickt: Ein Track, den der Callback fallen lässt, wäre ein `dealloc`
    /// im Callback.
    SetKanaele {
        id: u32,
        anzahl: u8,
    },
    /// Quittiert die gehaltenen Spitzen der Pegelanzeigen.
    ResetPeaks {
        id: u32,
    },
    /// Der Messplatz setzt vor jedem Lastfall zurück.
    TaktReset {
        id: u32,
    },

    /// Was ein Deck fuehrt: seine Tonspur oder seinen Sequenzer.
    ///
    /// `"sequenzer"` legt den Sequenzer dieses Decks an — auf dem Steuer-Pfad, denn
    /// `Sequenzer::neu` alloziert rund ein Megabyte, und im Callback waere das
    /// verboten. `"track"` nimmt ihn wieder heraus; der alte Kasten faehrt ueber den
    /// Muellring zurueck.
    DeckInhalt {
        id: u32,
        deck: DeckId,
        inhalt: Deckinhalt,
    },

    // ── Sequenzer ──────────────────────────────────────────────────────
    SeqStart {
        id: u32,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Hält an. Die Stimmen klingen aus, statt abzureissen.
    SeqStop {
        id: u32,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Eigenes Tempo des Sequenzers, 40–220 BPM.
    SeqBpm {
        id: u32,
        bpm: f64,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Gleicht den Sequenzer an ein Deck an — Tempo und Schlag.
    ///
    /// Einmalig, kein Dauerzustand: Beide hängen an derselben Geräte-Uhr, also bleibt
    /// es stehen, sobald es einmal stimmt. Ändert sich der Pitch des Decks, gleicht man
    /// neu an.
    SeqAngleichen {
        id: u32,
        deck: DeckId,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Lautstärke des Sequenzers in Dezibel.
    SeqGain {
        id: u32,
        gain_db: f32,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Der Pegel einer Stimme in Dezibel.
    ///
    /// −60 dB ist zu, 0 dB die Vorgabe, +6 dB der Anschlag nach oben.
    SeqStimmeGain {
        id: u32,
        stimme: Stimmwahl,
        gain_db: f32,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
        /// Weitere Stimmen derselben Adresse mit demselben Pegel: der Gruppenpegel eines
        /// Beatgeräts als ein Befehl je Bild statt einer je Rolle.
        #[serde(default)]
        stimmen: Option<Vec<Stimmwahl>>,
        /// Das Ende eines Pegelzugs, dessen Tat die Pegelbahn ausschaltet: Der laufende
        /// Plan setzt mit der Pegelbahn dieses Musters den Pegel der Stimmen nicht zurück.
        #[serde(default)]
        fahrt_aus: bool,
        /// Das Muster der ausgeschalteten Pegelbahn: der Musterplatz ab 1, wie das Pult
        /// zählt. Klingt ein anderes Muster (Klang je Muster), setzt die Engine den Pegel
        /// nicht — er gehört dem klingenden —, und die Bahn ruht, bis ihr Muster drankommt.
        /// Nur mit `fahrtAus`; weggelassen: das klingende Muster.
        #[serde(default)]
        fahrt_aus_platz: Option<u8>,
        /// Die Hand am Pegel: `true` im Zug, `false` am Ende — wie `griff` an
        /// `seqGeraetParam`. Solange die Hand greift, setzt kein Punkt einer Pegelbahn und
        /// kein Satz eines Musters den Pegel dieser Stimmen zurück, auch wenn sie den Knopf
        /// still hält.
        #[serde(default)]
        griff: Option<bool>,
    },
    /// Legt einen Audio-Clip auf eine Sequenzer-Stimme.
    ///
    /// `pfad: null` nimmt den Clip herunter. Die Datei wird im Steuer-Pfad dekodiert —
    /// dasselbe wie beim Deck, derselbe Decoder, dieselben erlaubten Endungen.
    SeqClipAusschnitt {
        id: u32,
        stimme: Stimmwahl,
        pfad: String,
        ausschnitt: crate::audio::SampleAusschnitt,
        /// Erwartung aus dem Quellenheader der tatsaechlich bestaetigten Anzeige.
        #[serde(default)]
        quellen_fassung: Option<String>,
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Bereitet mehrere Sampleausschnitte vor und publiziert sie in einem einzigen Audio-Stapel.
    SeqClipStapel {
        id: u32,
        clips: Vec<SeqClipStapelEintrag>,
        /// Weist den ganzen Stapel ab, falls eines der Zielpads belegt ist.
        #[serde(default)]
        nur_leer: bool,
        /// Fordert einen eng auf diesen Clip-Stapel begrenzten Rueckweg an.
        #[serde(default)]
        rueckweg_id: Option<String>,
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Stellt genau den vorherigen Clipzustand des letzten Stapels wieder her.
    SeqClipStapelZurueck {
        id: u32,
        rueckweg_id: String,
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    SeqClip {
        id: u32,
        stimme: Stimmwahl,
        pfad: Option<String>,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Stimmt den Clip einer Sequenzer-Stimme, in Halbtönen.
    ///
    /// −24 bis +24, auch gebrochen (0,5 sind 50 Cent). Gespielt wird wie in jedem
    /// Sampler: um `2^(n/12)` schneller oder langsamer gelesen — +12 klingt eine Oktave
    /// höher und ist halb so lang.
    SeqClipTonhoehe {
        id: u32,
        stimme: Stimmwahl,
        halbtoene: f32,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Schaltet einen Schritt einer Stimme.
    SeqStep {
        id: u32,
        stimme: Stimmwahl,
        schritt: u8,
        an: bool,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Löscht alle Schritte eines Muster-Platzes.
    ///
    /// `slot` darf fehlen und heisst dann „der bearbeitete".
    ///
    /// Geleert werden nur die Schritte.
    SeqClear {
        id: u32,
        #[serde(default)]
        slot: Option<u8>,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Tonhöhe der Bass-Stimme als MIDI-Nummer (24–60).
    SeqNote {
        id: u32,
        note: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },

    // ── Pattern-Kette ──────────────────────────────────────────────────
    //
    // Der Sequenzer hält acht Muster-Plätze. `seqStep` und `seqClear` bearbeiten immer
    // den gewählten Platz; was klingt, bestimmt die Kette.
    /// Wählt den Platz, den `seqStep` und `seqClear` bearbeiten (0–7).
    SeqSlot {
        id: u32,
        slot: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Kopiert einen Muster-Platz auf einen anderen.
    ///
    /// Alles, was ein Muster ausmacht: Schritte, Tonhöhen, Notenlängen,
    /// Anschlagstärken, Ratschen und die Rampe. Genau die sechs Dinge, die auch in die
    /// Musterdatei gehen — eine Kopie, die nur die Kästchen mitnimmt, wäre ein anderes
    /// Muster mit demselben Raster.
    SeqSlotCopy {
        id: u32,
        von: u8,
        nach: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Setzt ein Kettenglied: welcher Platz, wie oft.
    ///
    /// `wiederholungen: 0` überspringt das Glied, ohne die Kette umzubauen —
    /// so lässt sich ein Teil stummschalten und später zurückholen.
    SeqChainStep {
        id: u32,
        index: u8,
        slot: u8,
        wiederholungen: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// 0 schaltet sie ab — dann läuft der bearbeitete Platz in Schleife.
    SeqChainLength {
        id: u32,
        laenge: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Die Tonhöhe eines einzelnen Schritts.
    ///
    /// `seqNote` setzt alle Schritte der Bass-Stimme auf einmal.
    ///
    /// `stimme` darf fehlen und heisst dann `bass`.
    SeqStepNote {
        id: u32,
        schritt: u8,
        note: u8,
        #[serde(default)]
        stimme: Option<Stimmwahl>,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Die Notenlänge eines Schritts, in Sechzehnteln (1–16).
    SeqStepGate {
        id: u32,
        schritt: u8,
        gate: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Die Zwei-Punkt-Rampe des bearbeiteten Musters.
    ///
    /// `wert(t) = von + (bis − von) · clamp((t − start) / laenge, 0, 1)`,
    /// mit `t` in Sechzehnteln seit Taktanfang. `von` und `bis` sind
    /// normalisiert (0…1); was sie bedeuten, sagt `ziel`.
    SeqAutomation {
        id: u32,
        an: bool,
        ziel: AutoZielWahl,
        von: f32,
        bis: f32,
        start: u8,
        laenge: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },

    /// Der Effekt-Slot am Master: Typ, Sendemenge und drei Regler.
    ///
    /// Ein Befehl statt fünf: Die Werte gehören zusammen, und der Send ist
    /// zugleich der Schalter — auf 0 gezogen läuft die Fahne aus, statt
    /// abzureissen.
    SetEffekt {
        id: u32,
        typ: EffektWahl,
        /// Wie viel vom Summensignal in den Effekt geht, 0…1.
        send: f32,
        /// Echo: Verzögerung in Beats. Beim Hall unbenutzt.
        beats: f64,
        /// Das Tempo, auf das sich `beats` bezieht.
        bpm: f64,
        /// Echo: Nachhallzeit in Sekunden. Hall: Raumgrösse 0…1.
        laenge: f32,
        /// Wie stark die Höhen verschwinden, 0…1.
        daempfung: f32,
    },
    /// Der Insert-Slot eines Kanals.
    ///
    /// Neben dem Master-Slot und nicht statt ihm: Der eine grosse gehoert der Summe,
    /// dieser hier dem Kanal.
    ///
    /// `umgangen` ist die Vorgabe.
    SetKanalEffekt {
        id: u32,
        deck: DeckId,
        typ: EffektWahl,
        #[serde(default = "wahr")]
        umgangen: bool,
        /// Wie viel vom nassen Signal dazukommt, 0…1.
        anteil: f32,
        /// Echo: Verzoegerung in Beats. Beim Hall unbenutzt.
        beats: f64,
        /// Echo: Nachhallzeit in Sekunden. Hall: Raumgroesse 0…1.
        laenge: f32,
        /// Wie stark die Hoehen verschwinden, 0…1.
        daempfung: f32,
    },
    /// Die Anschlagstärke eines Schritts (1–127).
    ///
    /// Anders als Tonhöhe und Länge hat jede Stimme eine: Ein leiser
    /// Hi-Hat-Schlag zwischen zwei lauten ist der halbe Groove.
    SeqStepVelocity {
        id: u32,
        stimme: Stimmwahl,
        schritt: u8,
        velocity: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Wie oft ein Schritt innerhalb seiner Länge auslöst, 1–4.
    ///
    /// 1 ist die Vorgabe.
    SeqStepRatchet {
        id: u32,
        stimme: Stimmwahl,
        schritt: u8,
        anzahl: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Die Choke-Gruppe einer Stimme, 0–4.
    ///
    /// 0 heisst „keine Gruppe". Zwei Stimmen in derselben Gruppe schneiden
    /// einander ab — die geschlossene HiHat stoppt die offene.
    SeqChoke {
        id: u32,
        stimme: Stimmwahl,
        gruppe: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Wie viele Stimmen der Sequenzer führt, 1–64.
    ///
    /// Vier ist die Vorgabe.
    SeqVoices {
        id: u32,
        anzahl: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Welcher Klang auf einer Spur liegt.
    ///
    /// `klang` ist einer von `kick`, `snare`, `hihat`, `bass`, `stumm`. Ein unbekannter
    /// Name wird abgewiesen und nicht still zu `stumm` — ein Tippfehler soll eine
    /// Absage bekommen, keine verstummte Spur.
    SeqKlang {
        id: u32,
        stimme: Stimmwahl,
        klang: String,
        /// Vollstaendiger Satz der sichtbaren Regler. Fehlt das Feld, setzt der Befehl nur
        /// den Klang. Ist es vorhanden, nimmt die Engine Klang und Werte gemeinsam oder gar
        /// nicht an.
        #[serde(default)]
        werte: Option<Vec<KlangreglerWert>>,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Legt ein benanntes Preset auf eine Spur.
    ///
    /// Ein unbekannter Name wird abgewiesen und nicht still zu irgendeinem Klang —
    /// dieselbe Linie wie bei `seqKlang`. Welche es gibt, sagt [`Command::SeqPresets`].
    SeqPreset {
        id: u32,
        stimme: Stimmwahl,
        preset: String,
        #[serde(default)]
        makros: Option<Vec<f32>>,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Fragt die ganze Palette ab. Antwort: [`Event::Presets`].
    ///
    /// Einmal beim Aufbau der Oberfläche, nicht im Statusbericht: Die
    /// Palette ändert sich nur mit der Engine, und sechzehn Einträge
    /// zehnmal je Sekunde über die Leitung zu schicken wäre Verschwendung.
    SeqPresets {
        id: u32,
    },
    /// Ein Regler des Klangs auf einer Spur.
    ///
    /// `param` ist einer von `tiefe`, `oktave` (Sub) und `hoehe`,
    /// `abfall`, `guete` (Acid); `wert` ist der fertige Wert in der
    /// Einheit des Reglers. Ein unbekannter Name wird abgewiesen; ein
    /// Regler, den der liegende Klang nicht kennt, wird stillschweigend
    /// nicht angewandt - die Oberflaeche zeigt ohnehin nur seine eigenen.
    SeqKlangParam {
        id: u32,
        stimme: Stimmwahl,
        param: String,
        wert: f32,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Ein Regler einer Gerätestimme, sofort live.
    ///
    /// Adressierung wie [`Command::SeqKlangParam`]; `param` ist eine Kennung der
    /// Parametertafel (`kick.tuneHz`, `filter.baseHz` …), `wert` der Wert in ihrer
    /// Einheit. Geprüft gegen die Klangart, die auf der Stimme liegt: Eine Kennung, die
    /// nicht zu ihr gehört, oder eine Stimme ohne Gerätestimme ist `badRequest` mit
    /// Satz; ein Wert ausserhalb des Bereichs wird begrenzt.
    SeqGeraetParam {
        id: u32,
        stimme: Stimmwahl,
        param: String,
        wert: f32,
        #[serde(default)]
        seq_deck: Option<DeckId>,
        #[serde(default)]
        stimmen: Option<Vec<Stimmwahl>>,
        #[serde(default)]
        griff: Option<bool>,
        #[serde(default)]
        fahrt_aus: bool,
        /// Das Muster der ausgeschalteten Bahn, Musterplatz ab 1. Nur mit `fahrtAus`;
        /// weggelassen: das Muster der Strecke, die den Regler führt, sonst das klingende.
        #[serde(default)]
        fahrt_aus_platz: Option<u8>,
    },
    /// Ein Werkspreset sofort hören: Der Steuerpfad baut den Satz des Presets aus dem
    /// Katalog — für jede genannte Rolle, deren Stimme an dieser Adresse geladen ist
    /// und dieselbe Gerätestimme trägt — und schickt ihn wie der Folger nach der Tat
    /// `geraetPreset` an den Callback: Werte, Spurpegel, Saat der geladenen Stimme.
    /// Schreibt nichts ins Projekt; das tut erst die Tat. `art` ist die Geräteart
    /// (`kerberos` …), `preset` die Kennung eines Werkspresets, `rollen` je Rolle ihre
    /// Stimme.
    SeqGeraetPresetLive {
        id: u32,
        art: String,
        preset: String,
        rollen: std::collections::BTreeMap<String, Stimmwahl>,
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Eine Schnipselgrenze unter der Hand hören: die Anfänge der Schnipsel der Aufnahme, die an dieser Stimme
    /// liegt, in Frames ihrer Datei ab dem Anfang des Fensters, wie `schnipsel` in der Tat `geraetMaterial`. Gerechnet
    /// wird aus derselben Welle; ein klingender Ton läuft weiter. Schreibt nichts ins Projekt: Das tut beim Loslassen
    /// die Tat.
    SeqGeraetSchnipsel {
        id: u32,
        stimme: Stimmwahl,
        schnipsel: Vec<u32>,
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Ein Regler des Mix eines Sequenzers, sofort live.
    ///
    /// `regler` ist eine Kennung der Tafeln von Raum (`hall.*`), Delay (`delay.*`) oder Ducker (`duck.attackMs` …). Geprüft, nicht geklemmt: eine
    /// fremde Kennung oder ein Wert ausserhalb des Bereichs ist `badRequest` mit Satz.
    SeqMixRegler {
        id: u32,
        regler: String,
        wert: f32,
        #[serde(default)]
        stimme: Option<Stimmwahl>,
        #[serde(default)]
        stimmen: Option<Vec<Stimmwahl>>,
        #[serde(default)]
        seq_deck: Option<DeckId>,
        #[serde(default)]
        start: crate::audio::GriffStart,
        #[serde(default)]
        griff: Option<bool>,
        #[serde(default)]
        fahrt_aus: bool,
        #[serde(default)]
        fahrt_aus_platz: Option<u8>,
    },
    /// Die Pegel der Mixerseite: je Stimme die gehaltene Spitze ihres Zugs, dazu Raum, Delay, Glanz, Summe, die Kurve des Duckers und
    /// die Höhe des Weichens. Rein lesend; die Antwort ist `seqPegel`. Gemessen wird nur, solange jemand fragt — die Mixerseite rund
    /// 25-mal je Sekunde.
    SeqPegel {
        id: u32,
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Ein Wert eines Effekts in einer laufenden Effektfolge, sofort live.
    ///
    /// Geprüft wie eine Tat, nicht geklemmt: ein fremder Parameter oder ein Wert ausserhalb ist `badRequest` mit Satz.
    /// `revision` (optional) ist die Revision der Folge, die der Absender kennt; passt sie nicht, ist es `verworfen`.
    EffektParam {
        id: u32,
        ziel: crate::audio::EffektZiel,
        effekt: String,
        param: String,
        wert: f64,
        #[serde(default)]
        revision: Option<u64>,
        /// `false` lässt den Regler los. Fehlt das Feld, hält die Hand ihn, bis die Fahrt endet.
        #[serde(default)]
        griff: Option<bool>,
    },
    /// Die Summenkette eines Sequenzers an oder aus. Die Latenz springt um 136 Frames (48 kHz):
    /// in Stille oder unter Blende schalten. Vorgabe aus, dann bitgleich.
    SeqSummeAktiv {
        id: u32,
        an: bool,
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Ein Preset der Summenkette: `sauber` (progpsy), `dicht` (mainstage) oder `hart`
    /// (hardtechno). Setzt alle 21 Regler, gleitend; schaltet die Kette nicht ein.
    SeqSummePreset {
        id: u32,
        preset: String,
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Eine Taste der Klaviatur, gedrueckt.
    SeqNoteAn {
        id: u32,
        stimme: Stimmwahl,
        note: u8,
        velocity: u8,
        /// Die Nummer dieses Tastendrucks.
        ///
        /// Die Oberflaeche zaehlt sie je gedrueckter Taste hoch. Mit ihr
        /// bekommt der Anschlag eine eigene Noteninstanz: Akkorde und zwei
        /// ueberlappende Anschlaege derselben Note stehen nebeneinander,
        /// statt sich zu verdraengen.
        #[serde(default)]
        instanz: Option<u16>,
        /// Welche Silbe der Aufnahme der Ton singt, 1 bis 64. Fehlt sie, entscheidet das Gerät.
        #[serde(default)]
        silbe: Option<u8>,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Dieselbe Taste, losgelassen.
    ///
    /// `note` und `instanz` benennen genau den Tastendruck, der beendet
    /// werden soll. Sie gehoeren zusammen: Wer nur eines von beiden
    /// schickt, bekommt eine Absage, statt still eine fremde Stimme zu
    /// beenden.
    SeqNoteAus {
        id: u32,
        stimme: Stimmwahl,
        /// Die Notennummer des Anschlags, zusammen mit `instanz`.
        #[serde(default)]
        note: Option<u8>,
        /// Die Nummer des Tastendrucks, zusammen mit `note`.
        #[serde(default)]
        instanz: Option<u16>,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Die freie Aufnahme an- oder ausschalten.
    ///
    /// Solange sie an ist, wird jede angenommene `seqNoteAn` zusaetzlich
    /// zum Klingen auch in das Muster geschrieben: auf den naechstliegenden
    /// Schritt des gewaehlten Rasters, als gewoehnlicher Schritt mit
    /// Tonhoehe und Anschlagstaerke.
    ///
    /// `raster` ist `1/16` oder `1/8` und darf beim Ausschalten fehlen.
    SeqAufnahme {
        id: u32,
        an: bool,
        #[serde(default)]
        raster: Option<String>,
    },
    /// Ein EQ-Band im Kanalzug einer Stimme.
    ///
    /// `wert` ist die Reglerstellung 0…1, 0,5 ist neutral — dieselbe Skala wie bei
    /// `setEq` am Deck, und dieselbe Kennlinie.
    SeqVoiceEq {
        id: u32,
        stimme: Stimmwahl,
        band: Bandwahl,
        wert: f32,
        isolator: bool,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Wie viel eine Stimme in das Effektpaar der Stimmen schickt, 0…1. Vorgabe 0.
    ///
    /// Ein Befehl je Stimme, nicht acht Werte in einem.
    SeqVoiceSend {
        id: u32,
        stimme: Stimmwahl,
        send: f32,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Das eine Effektpaar der Stimmen.
    ///
    /// Dieselben Felder wie `setEffekt` am Master — ohne `send` (den tragen die
    /// acht Stimmen-Sends) und ohne `bpm`: Der Sequenzer hat sein eigenes Tempo,
    /// und die Engine setzt es selbst. Dieselbe Regel wie bei `setKanalEffekt`, und aus
    /// demselben Grund — ein Client, der ein Tempo mitschickte, würde sich über die Uhr
    /// irren, die hier gilt.
    SeqFx {
        id: u32,
        typ: EffektWahl,
        /// Echo: Verzögerung in Beats des Sequenzer-Tempos.
        beats: f64,
        /// Echo: Nachhallzeit in Sekunden. Hall: Raumgrösse 0…1.
        laenge: f32,
        daempfung: f32,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Filterstellung, Guete und wahlweise die Art im Kanalzug einer Stimme.
    ///
    /// `stellung` laeuft von −1 (Tiefpass zu) ueber 0 (neutral) bis +1
    /// (Hochpass zu) — dieselbe Skala wie bei `setFilter` am Deck. `typ`
    /// darf fehlen; dann bleibt die Art, wie sie ist.
    SeqVoiceFilter {
        id: u32,
        stimme: Stimmwahl,
        stellung: f32,
        guete: f32,
        #[serde(default)]
        typ: Option<Filterwahl>,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Wählt eine Stimme des Sequenzers.
    ///
    /// Ansichtszustand, kein Klang: Die Engine merkt sich je Sequenzeradresse, welche
    /// Stimme gewählt ist, die wievielte Wahl es ist und wer gewählt hat, und nennt es
    /// jeder Verbindung im Statusbericht (`seqStimmwahl.wahlen`). Jede offene
    /// Oberfläche, deren Studio diese Adresse zeigt, zieht mit.
    SeqStimmeWaehlen {
        id: u32,
        stimme: Stimmwahl,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Was diese Oberfläche von der Stimmwahl zeigt.
    ///
    /// Jedes Fenster meldet die Adresse seines Studios, die Stimme, die es markiert,
    /// die Nummer der Wahl, der seine Anzeige folgt (`nr`, 0 ohne), und ob es eine
    /// neuere Wahl noch zurückhält (`wartet`: ein offener Notenentwurf). Erst diese
    /// Meldung sagt, dass eine Oberfläche eine Wahl zeigt — die Annahme von
    /// `seqStimmeWaehlen` sagt es nicht.
    SeqStimmeGezeigt {
        id: u32,
        stimme: Stimmwahl,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
        #[serde(default)]
        nr: u32,
        #[serde(default)]
        wartet: bool,
    },
    /// Speichert das aktuelle Muster unter einem Namen.
    SeqSave {
        id: u32,
        name: String,
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Lädt ein gespeichertes Muster.
    SeqLoad {
        id: u32,
        name: String,
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Fragt die Namen aller gespeicherten Muster ab.
    SeqList {
        id: u32,
    },
    /// Sichert das Pult unter einem Namen: die Mischung, die Insert-Slots, der Master-Effekt und der Key-Lock je
    /// Deck — ohne Tracks, Positionen, Tempo und Sequenzer-Muster. Eine Datei je Name unter `daten/pulte/`; ein
    /// vorhandener Name wird nur bei `ueberschreiben: true` ersetzt. Vorgabe false verhindert stillen Verlust.
    PultSichern {
        id: u32,
        name: String,
        #[serde(default)]
        ueberschreiben: bool,
    },
    /// Fragt die stabil sortierten Namen gespeicherter Pulte ab.
    PultListe {
        id: u32,
    },
    /// Lädt ein Pult: Die Befehle gehen über denselben Weg wie der Neuaufbau nach einem Gerätewechsel in den
    /// Ring, die Rampen gleiten, die Filterwechsel blenden — ein Laden mitten im Spiel ist eine Überblendung. Ein
    /// unbekannter Name, eine beschädigte oder neuere Datei ändern nichts und antworten mit `badRequest` und
    /// einem ganzen Satz.
    PultLaden {
        id: u32,
        name: String,
    },
    /// Wählt das Startpult: das gesicherte Pult, das die Engine bei jedem Start einmal lädt, sobald ihre
    /// Ausgabe zum ersten Mal läuft. `name: null` oder ein fehlendes Feld nimmt die Wahl heraus; ein leerer Name ist
    /// ein Fehler, kein „keins“. Ein Name muss eine jetzt lesbare Pultdatei nennen — ein Tippfehler fällt beim
    /// Wählen auf, nicht beim nächsten Start.
    PultStartSetzen {
        id: u32,
        #[serde(default)]
        name: Option<String>,
    },
    /// Füllt eine Stimme: jeder `jeder`-te Schritt an, um `versatz` verschoben.
    ///
    /// Vier auf den Boden ist `jeder = 4, versatz = 0`; die Snare auf 5 und 13 ist
    /// `jeder = 8, versatz = 4`.
    SeqFill {
        id: u32,
        stimme: Stimmwahl,
        jeder: u8,
        #[serde(default)]
        versatz: u8,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Kopiert die Schritte einer Stimme auf eine andere.
    SeqCopy {
        id: u32,
        von: Stimmwahl,
        nach: Stimmwahl,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Die Spielweise einer Stimme.
    ///
    /// `poly` gibt jedem Anschlag eine eigene Stimme. `mono` blendet den vorigen
    /// Anschlag derselben Spur aus, `legato` übergibt ihn weich, `glide` fährt die
    /// Tonhöhe hinüber.
    SeqSpielweise {
        id: u32,
        stimme: Stimmwahl,
        modus: Spielweise,
        #[serde(default)]
        sustain: Option<bool>,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },

    /// Echte isolierte Vorschau einer kanonischen Musterquelle oder Clipinstanz.
    MusterVorhoeren {
        id: u32,
        projekt: String,
        ziel: crate::projekt::noten::Notenziel,
        #[serde(default)]
        bereich: Option<crate::server::mustervorhoeren::Vorhoerbereich>,
        edit_revision: u64,
        /// Aus dem Studio vorgehört: so leise wie das Studio.
        #[serde(default)]
        studio: bool,
    },

    // ── Ereigniszeitlinie
    /// Übersetzt ein gespeichertes Projekt in eine samplegenaue
    /// Zeitlinie und hängt sie an den Planungsdienst.
    ///
    /// `projekt` ist der Name in `daten/projekte`, derselbe wie bei `GET
    /// /projekt?name=…`. `seqDeck` wählt die Adresse: ein Deck bekommt seine eigene
    /// Zeitlinie, `null` die globale.
    SeqZeitlinieAktivieren {
        id: u32,
        projekt: String,
        /// Welcher Sequenzer, hier: welche Zeitlinie. `null` oder weggelassen: die
        /// globale.
        ///
        /// Heisst `seqDeck` und nicht `deck`, wie bei jedem anderen
        /// `seq*`-Befehl: Die Oberflaeche adressiert alle an genau einer
        /// Stelle (`adressiereSeq` in `ui/js/seq-adresse.js`), und die
        /// erkennt einen bereits adressierten Befehl an diesem Feldnamen.
        #[serde(default)]
        seq_deck: Option<DeckId>,
        /// Ab welchem Takt gespielt wird. Fehlt das Feld, beginnt die
        /// Zeitlinie an ihrer eigenen gespeicherten Position — bei einem
        /// Muster ist das der Anfang.
        ///
        /// Vier Viertel je Takt, wie bei `schnittSpielen`.
        #[serde(default)]
        ab_takt: Option<f64>,
        /// Vor der Aktivierung Instrumente, Samples und Stimmenkanäle aus
        /// demselben Projektdokument laden. Weggelassen bleibt der Klang bestehen.
        #[serde(default)]
        klang_laden: bool,
        /// Laufzeittransport gezielt setzen; ohne Angabe gilt der Projektstand.
        #[serde(default)]
        spielen: Option<bool>,
        /// Den laufenden Plan fortsetzen statt ersetzen.
        ///
        /// Klingt an der Adresse eine Zeitlinie, übernimmt die neue ihre Stelle
        /// samplegenau. `abTakt` gilt dann nicht — die Stelle kommt von der Engine.
        #[serde(default)]
        nahtlos: bool,
        /// Dem Projekt folgen: Nach jedem erfolgreichen Schreiben dieses Projekts (jede
        /// Sitzung, auch MCP) plant die Engine die spielende Zeitlinie selbst nahtlos neu,
        /// gebündelt mit 30 ms Nachlauf. Die Quittung trägt dann `folgen: true`.
        /// Weggelassen: `false`.
        #[serde(default)]
        folgen: bool,
        /// Welches Muster klingt: seine Kennung. Überstimmt `playingPatternId` nur im geladenen Modell;
        /// die Datei bleibt, wie sie ist. Weggelassen: das Muster der Datei.
        #[serde(default)]
        muster: Option<String>,
        /// Ob die Kette gilt, ebenso nur im geladenen Modell (`chainEnabled`). Weggelassen: wie in der Datei.
        /// Bis die Datei die Wahl trägt (Tat `musterWahl`), merkt sie sich der Folger je Adresse: Eine Neuplanung
        /// dazwischen und `seqStart` springen nicht auf das alte Muster zurück.
        #[serde(default)]
        kette: Option<bool>,
        /// Schwung zum Mithören beim Ziehen: gilt nur für diesen Plan, die Datei bleibt, wie sie ist. Fehlt das
        /// Muster im Projekt, wird abgesagt. Zusammen mit `klangLaden` ohne Wirkung.
        #[serde(default)]
        schwung: Option<Schwungvorschau>,
        /// Ein gebautes Stück zum Mithören, bevor es geschrieben ist: neue und ersetzte Muster, ihre Bahnen, ihr Klang und
        /// die Kette. Gilt nur für diesen Plan; `revision` der Antwort ist die der Datei mit `#` und der `marke`. Der Klang des
        /// Projekts muss schon geladen sein, sonst wird abgesagt.
        #[serde(default)]
        stueck: Option<Box<super::stueck_vorschau::Stueckvorschau>>,
        /// Auf der Eins wechseln: Der neue Plan wartet, der klingende läuft weiter, und am nächsten Vielfachen von so
        /// vielen Takten — spätestens am Ende seines Durchgangs — setzt der neue samplegenau bei seinem Takt 1 ein. 0, 1,
        /// 2, 4, 8 oder 16; fehlt oder 0: sofort, und wer noch wartet, fällt weg. Wirkt nur mit `nahtlos` und nur, wenn
        /// an der Adresse eine Zeitlinie klingt.
        #[serde(default)]
        wechsel_takte: Option<u32>,
    },
    /// Gibt die Zeitlinie einer Adresse wieder frei.
    ///
    /// Klingende Instanzen werden durch den nächsten Transportreset beendet.
    SeqZeitlinieStopp {
        id: u32,
        /// Welcher Sequenzer - wie bei [`Command::SeqZeitlinieAktivieren`].
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },
    /// Takte kreisen lassen: Von der klingenden Zeitlinie dieser Adresse laufen nur noch die Takte zwischen zwei
    /// Ticks, gezählt ab dem Anfang ihrer Folge. Fehlen beide, läuft das Stück von da weiter, wo der Kopf steht.
    ///
    /// Der Kreis gehört dem Lauf und nicht dem Projekt: Ein Stopp beendet ihn, und keine Datei weiß von ihm.
    SeqKreis {
        id: u32,
        #[serde(default)]
        seq_deck: Option<DeckId>,
        #[serde(default)]
        von_tick: Option<i64>,
        #[serde(default)]
        bis_tick: Option<i64>,
    },

    // ── Aufnahme ───────────────────────────────────────────────────────
    /// Startet die Aufnahme in eine WAV-Datei — Master, Mikrofon oder beides.
    ///
    /// Fehlt `quelle`, gilt [`Aufnahmequelle::Master`].
    ///
    /// Bei `beides` entstehen zwei Dateien, `<name>.wav` und
    /// `<name>-mikro.wav`, und keine Mischung: Die beiden Ströme können
    /// verschiedene Abtastraten und Kanalzahlen haben, und eine trockene
    /// Sprachspur ist genau das, was sich hinterher noch bearbeiten lässt.
    RecStart {
        id: u32,
        name: String,
        #[serde(default)]
        quelle: Aufnahmequelle,
    },
    /// Beendet die Aufnahme. Antwort `ok` nennt additiv die tatsächlich
    /// abgeschlossenen `pfade`; kein Raten nach der neuesten Datei.
    ///
    /// Wirkt auf alle laufenden Aufnahmen: Wer zwei gestartet hat, beendet beide mit
    /// einem Befehl.
    RecStop {
        id: u32,
        /// Additiver Schutz des bestellten Takes; fehlend bleibt der bewusste Gesamtstopp.
        #[serde(default)]
        aufnahme_id: Option<u64>,
    },
    /// Setzt eine Marke an der aktuellen Stelle der laufenden Aufnahme.
    ///
    /// Kein Feld: Was zu notieren ist, weiss die Engine besser als die
    /// Oberflaeche — die Zeit kommt aus dem Frame-Zaehler der Aufnahme, die
    /// Namen aus den Decks. Ein `text`-Feld waere ein zweiter Weg, dieselbe
    /// Sache zu sagen, und der erste ist genauer.
    RecMark {
        id: u32,
    },

    // ── Einstellungen ──────────────────────────────────────────────────
    /// Nimmt ein gespeichertes Muster wieder weg. Antwort: [`Event::MusterListe`].
    ///
    /// Ohne diesen Befehl liesse sich ein einmal gespeichertes Muster nie wieder
    /// entfernen — und bei 64 Mustern ist Schluss.
    SeqDelete {
        id: u32,
        name: String,
    },

    // ── Sync ────────────────────────────────────────────────
    //
    // Vier Befehle statt eines: Tempo und Phase sind getrennt bedienbar, und
    // ob dauerhaft nachgeführt wird, ist eine eigene Entscheidung. Die
    // Rechnung dahinter steht vollständig in [`crate::server::sync`] — hier
    // kommt nur an, wer was tun soll.
    /// Bestimmt, welches Deck das Tempo vorgibt. `null` hebt die Wahl auf.
    ///
    /// Ein ausdrücklich gewählter Master statt „das jeweils andere Deck“:
    /// Bei zwei Decks wäre beides gleichwertig, aber nur ein benannter Master
    /// bleibt richtig, wenn beide Decks laufen und eines davon führen soll.
    SetSyncMaster {
        id: u32,
        #[serde(default)]
        deck: Option<DeckId>,
    },
    /// Gleicht das Tempo dieses Decks an das klingende Tempo des Masters an.
    ///
    /// Wirkt wie ein `SetPitch` mit gerechnetem Wert — der Pitch-Regler der
    /// Oberfläche springt danach auf diesen Wert und zeigt damit die Wahrheit.
    SyncTempo {
        id: u32,
        deck: DeckId,
    },
    /// Schiebt dieses Deck auf die Phase des Masters.
    ///
    /// Als kurzer Tempoversatz, nicht als Sprung: Ein `seek` klickt, weil
    /// sich die Wellenform an der Sprungstelle nicht deckt.
    SyncPhase {
        id: u32,
        deck: DeckId,
    },
    /// Hält dieses Deck dauerhaft auf der Phase des Masters.
    ///
    /// Geprüft wird periodisch, eingegriffen nur oberhalb der
    /// Hörbarkeitsschwelle — siehe [`crate::server::sync`].
    ///
    /// Mit `stueck` ist der Bezug nicht der Master, sondern das Stück im Studio: sofort sein Tempo, und sobald beide laufen,
    /// sein Schlag.
    SetSyncDauer {
        id: u32,
        deck: DeckId,
        an: bool,
        #[serde(default)]
        stueck: bool,
    },

    /// Springt um `beats` Beats vor (positiv) oder zurück (negativ).
    ///
    /// Nicht auf das Raster einrastend, sondern um genau diese Strecke von
    /// der aktuellen Stelle aus: Das erhält die Phase, und genau dafür ist
    /// Beat-Jump da. Wer auf einen Beat rasten will, nimmt einen Hotcue.
    BeatJump {
        id: u32,
        deck: DeckId,
        beats: f64,
    },

    /// Fragt Geräteliste und Latenz ab. Antwort: [`Event::Einstellungen`].
    GetSettings {
        id: u32,
    },
    // ── Schnittfläche ──────────────────────────────────────────────────
    /// Rendert die Schnittfläche zu einer WAV. Antwort: [`Event::SchnittFertig`].
    ///
    /// Kein Zielordner im Befehl: Er kommt nie vom Client.
    SchnittRendern {
        id: u32,
        /// Vorhandene Exportdateien nur auf ausdrücklichen Ersatzwunsch.
        #[serde(default)]
        ueberschreiben: bool,
        /// Wunschname der Datei, ohne Endung und ohne Pfad.
        name: String,
        /// Tempo der Fläche in Schlägen je Minute.
        tempo: f64,
        #[serde(default)]
        tempo_karte: Option<crate::projekt::TempoMap>,
        #[serde(default)]
        master_auftrag: Option<crate::audio::masterauftrag::MasterSchnappschuss>,
        #[serde(default)]
        kanonisch: Option<SchnittKanonisch>,
        clips: Vec<SchnittClip>,
        /// Die Spurstufe, Index für Index.
        ///
        /// Fehlt sie, gibt es keine Spurstufe — nicht etwa eine neutrale. Der
        /// Unterschied ist der Kern der Abwärtskompatibilität.
        #[serde(default)]
        spuren: Vec<SchnittSpur>,
        /// Der Summenregler der Fläche, in Dezibel.
        ///
        /// Fehlt er, gilt 0 — und null Dezibel sind der Faktor 1,0. Ein
        /// Auftrag ohne dieses Feld klingt also unverändert; im Bounce
        /// findet die Multiplikation dann gar nicht erst statt
        /// (`schnitt::rendere`, Abschnitt Master).
        #[serde(default)]
        master_db: f32,

        // ── Der Umfang des Exports
        //
        // Alle fünf mit `#[serde(default)]`.
        /// Welcher Ausschnitt geschrieben wird. Fehlt er, die ganze Fläche.
        ///
        /// Geklemmt wird in `schnitt::Wahl::fenster` und nicht hier —
        /// dieselbe Haltung wie bei `masterDb`: Zwei Klemmungen für
        /// dieselbe Grösse wären zwei Wahrheiten.
        #[serde(default)]
        bereich: Option<SchnittBereich>,
        /// Zusätzlich eine Datei je klingender Spur.
        #[serde(default)]
        stems: bool,
        /// Einzelne Stem-Indizes, None bedeutet alle klingenden Spuren.
        #[serde(default)]
        stem_spuren: Option<Vec<usize>>,
        /// `wav` (Vorgabe) oder `flac` — der Encoder.
        #[serde(default)]
        format: crate::schnitt::Format,
        /// Zusätzlich `<name>.cue` aus den Marken.
        #[serde(default)]
        cue_sheet: bool,
        /// Optionale Offline-Exportinformationen, Vorgabe aus.
        #[serde(default)]
        wav_info: bool,
        /// Sicherer Unterordner mit Mixstamm; Vorgabe bleibt die flache Ablage.
        #[serde(default)]
        ordner_je_export: bool,
        /// `<mix>.wav.familie.json` neben dem WAV-Gesamtmix — nur auf Wunsch, Vorgabe aus.
        #[serde(default)]
        familie: bool,
        /// Die Marken der Fläche, in Takten. Nur für das Cue-Sheet.
        ///
        /// Sie stehen sonst allein im Modell der Oberfläche; der Bounce rechnet nicht mit
        /// ihnen.
        #[serde(default)]
        marken: Vec<SchnittMarke>,

        // ── Das Ausgabeformat
        //
        // Sechs weitere Felder mit `#[serde(default)]`. Dieselbe Regel wie bei den fünf
        // Feldern darüber.
        /// Die Abtastrate der Datei: 44100, 48000 oder 96000.
        /// Fehlt sie oder steht etwas anderes da, bleibt es bei der Rate
        /// des Auftrags (48 kHz).
        #[serde(default)]
        zielrate: Option<u32>,
        /// `float32` (Vorgabe), `int24` oder `int16`. FLAC bleibt 24 Bit.
        #[serde(default)]
        bitformat: crate::schnitt::Bitformat,
        /// `auto` (Vorgabe: TPDF, sobald wirklich reduziert wird) oder `aus`.
        #[serde(default)]
        dither: crate::schnitt::Dither,
        /// Der Würfelstart des Dithers. Gleiche Zahl, gleiche Datei.
        #[serde(default)]
        dither_seed: u64,
        /// Die Namensvorlage mit `{projekt}`, `{spur}` und `{bereich}`. Fehlt sie, gilt
        /// `{projekt}{spur}{bereich}`.
        #[serde(default)]
        namensvorlage: Option<String>,
        /// Ob hinter einem Bereich die Fahne mitgeschrieben wird: was dort
        /// noch über −60 dBFS steht, höchstens 10 s.
        #[serde(default)]
        fahne: bool,

        // ── Das Renderziel
        //
        // Ein weiteres Feld mit `#[serde(default)]`.
        /// Was die Datei hören soll: `schnittmix` (Vorgabe) — die Fläche ohne Pult; oder `mastermix` — die
        /// Fläche durch den Master-Weg des Pults, mit dem Zustand beim Eintreffen dieses Befehls
        /// eingefroren (Master-Isolator, Master-Filter, Effekt-Slot samt Fahne, Summenregler, Ausgangsstufe).
        /// Nur der Gesamtmix läuft durch das Pult; Stems bleiben Schnittmix.
        #[serde(default)]
        ziel: crate::schnitt::Renderziel,
    },

    /// Lädt die Schnittfläche in den Abspielkopf. Antwort: [`Event::SchnittBereit`].
    ///
    /// Dieselbe Nutzlast wie `schnittRendern`, nur ohne `name` — es wird nichts
    /// geschrieben.
    SchnittSpielen {
        id: u32,
        tempo: f64,
        #[serde(default)]
        tempo_karte: Option<crate::projekt::TempoMap>,
        #[serde(default)]
        kanonisch: Option<SchnittKanonisch>,
        clips: Vec<SchnittClip>,
        #[serde(default)]
        spuren: Vec<SchnittSpur>,
        #[serde(default)]
        master_db: f32,
        /// Wohin der Kopf dabei springen soll, in Takten. Fehlt es, bleibt
        /// er, wo er ist — auch mitten im Lauf.
        #[serde(default)]
        ab_takt: Option<f64>,
    },

    /// Nur die Werte der geladenen Fläche ändern. Antwort:
    /// [`Event::SchnittBereit`], dieselbe wie bei `schnittSpielen`.
    ///
    /// Spurpegel, Panorama, Stumm, Solo, die Kette je Spur und der Summenregler — mehr
    /// nicht.
    SchnittWerte {
        id: u32,
        #[serde(default)]
        spuren: Vec<SchnittSpur>,
        #[serde(default)]
        master_db: f32,
    },
    /// Ein Spurregler der Fläche, während die Hand zieht. Antwort: `ok`.
    ///
    /// Der leichte Weg neben `schnittWerte`: kein neuer Plan, kein Job, keine Datei.
    SchnittSpurLive {
        id: u32,
        #[serde(default)]
        spur: Option<usize>,
        #[serde(default)]
        db: Option<f32>,
        #[serde(default)]
        pan: Option<f32>,
        #[serde(default)]
        kette: Option<SchnittKette>,
        #[serde(default)]
        hand: Option<f32>,
        #[serde(default)]
        hand_los: bool,
        #[serde(default)]
        master_db: Option<f32>,
    },
    /// Behalten ohne Neubau. Antwort: `ok`.
    ///
    /// Nach dem Loslassen eines reinen Wertes (Pegel, Panorama, Kette, Summenregler): Der Wert wird die Basis des
    /// laufenden Plans — die Live-Tafel hält ihn, und im Altweg nimmt ihn auch der gehaltene Auftrag auf (ein späteres
    /// `schnittWerte` baut damit).
    SchnittBasisWerte {
        id: u32,
        #[serde(default)]
        spuren: Vec<SchnittBasisSpur>,
        #[serde(default)]
        master_db: Option<f32>,
    },
    /// Der Transport des Abspielkopfs. `stop` hält und springt an den
    /// Anfang, `springen` braucht `takt`, `loop` braucht `von` und `bis`.
    /// Antwort: `ok`.
    SchnittTransport {
        id: u32,
        aktion: SchnittAktion,
        #[serde(default)]
        takt: Option<f64>,
        /// Anfang der Schleife in Takten (nur bei `loop`).
        #[serde(default)]
        von: Option<f64>,
        /// Ende der Schleife in Takten, ausschliesslich (nur bei `loop`).
        #[serde(default)]
        bis: Option<f64>,
    },
    /// Nimmt die Fläche aus dem Abspielkopf: Renderer leeren, Spieler halten
    /// und an den Anfang, Quellen freigeben. Antwort: `ok`.
    SchnittEntladen {
        id: u32,
    },

    // ── Bibliothek ─────────────────────────────────────────────────────
    /// Liest einen Ordner samt Unterordnern oder genau eine Audiodatei ein.
    /// Antwort: [`Event::Bibliothek`].
    LibScan {
        id: u32,
        pfad: String,
        #[serde(default)]
        weitere: Vec<String>,
    },
    /// Sucht in der Bibliothek. Antwort: [`Event::Bibliothek`].
    LibList {
        id: u32,
        #[serde(default)]
        suche: String,
        /// Nur Tracks aus dieser Playlist, `null` für alle.
        #[serde(default)]
        playlist: Option<String>,
        /// Wonach geordnet wird. Vorgabe: Dateiname.
        ///
        /// Sortiert wird hier und nicht in der Oberfläche, weil der Server die Rohwerte
        /// hat: Die Oberfläche zeigt „120,0", „0:20,0" und „10A" — nach diesen Strings
        /// geordnet käme „10A" vor „2A".
        #[serde(default)]
        sortierung: crate::bibliothek::Sortierung,
        /// Umgekehrte Richtung. Fehlende Werte bleiben trotzdem hinten.
        #[serde(default)]
        absteigend: bool,
        /// Nullbasierter Offset. Explizites limit: 1..500, ohne: Altvertrag bis 20000.
        #[serde(default)]
        offset: usize,
        #[serde(default)]
        limit: Option<usize>,
        /// Reine Leseabfrage: gemeinsame Sortierung nicht umstellen.
        #[serde(default)]
        nur_lesen: bool,
    },
    /// Bewertet einen Track mit 0 bis 5 Sternen. 0 heisst unbewertet.
    LibRate {
        id: u32,
        pfad: String,
        sterne: u8,
    },
    /// Setzt die Farbmarkierung eines Tracks. `null` nimmt sie weg.
    LibColor {
        id: u32,
        pfad: String,
        #[serde(default)]
        farbe: Option<String>,
    },
    /// Analysiert Bibliothekseinträge im Stapel — Tempo und Tonart.
    ///
    /// `pfade: null` heisst: alle, denen Tempo oder Tonart fehlt.
    ///
    /// Antwortet nicht mit `ok`, sondern mit einer Folge von
    /// [`Event::LibAnalyseFortschritt`] — einem je Track und einem Schlussereignis.
    LibAnalyse {
        id: u32,
        #[serde(default)]
        pfade: Option<Vec<String>>,
    },
    /// Bricht die laufende Stapelanalyse ab — nach dem laufenden Track.
    ///
    /// Ohne laufenden Stapel ist es kein Fehler, sondern nichts.
    LibAnalyseStop {
        id: u32,
        /// Optional: nur genau diesen Lauf abbrechen, niemals seinen Nachfolger.
        #[serde(default)]
        lauf: Option<u64>,
    },
    LibClean {
        id: u32,
        #[serde(default)]
        aktion: BibliothekAufraeumen,
    },
    /// Legt eine Playlist an oder ändert sie. Eine leere Liste löscht sie.
    LibPlaylist {
        id: u32,
        name: String,
        #[serde(default)]
        pfade: Vec<String>,
        #[serde(default)]
        erwartet: Option<String>,
        #[serde(default)]
        aktion: crate::bibliothek::taten::PlaylistTat,
        #[serde(default)]
        neu: Option<String>,
    },
    /// Setzt Tempo und Tonart eines Tracks von Hand. Antwort:
    /// [`Event::Bibliothek`].
    LibSetzeAnalyse {
        id: u32,
        pfad: String,
        #[serde(default, deserialize_with = "doppelt_optional")]
        bpm: Option<Option<f64>>,
        #[serde(default, deserialize_with = "doppelt_optional")]
        camelot: Option<Option<String>>,
    },

    /// Setzt die Schlagworte eines Tracks. Leere Liste nimmt alle weg.
    ///
    /// Ohne dazu die ganze Liste (Altvertrag).
    LibTags {
        id: u32,
        pfad: String,
        tags: Vec<String>,
        #[serde(default)]
        erwartet: Option<String>,
        #[serde(default)]
        dazu: bool,
    },

    /// Legt eine Smart-Kiste an oder ändert sie. Leere Abfrage löscht sie.
    ///
    /// Eine Smart-Kiste ist eine gespeicherte Frage, keine Liste von Tracks.
    LibSmart {
        id: u32,
        name: String,
        abfrage: String,
    },
    /// Liest, setzt, benennt oder löscht eine titelgebundene Marke.
    ///
    /// Die Marke gehört dem Titel (Bibliothekseintrag), nicht dem Deck und nicht der Schnittspur. Adressiert wird
    /// der Titel über `pfad` oder über `deck` („der Titel, der dort liegt“) — genau eines von beiden.
    TitelMarke {
        id: u32,
        #[serde(default)]
        pfad: Option<String>,
        #[serde(default)]
        deck: Option<DeckId>,
        aktion: String,
        #[serde(default)]
        marke: Option<u32>,
        #[serde(default)]
        s: Option<f64>,
        #[serde(default)]
        name: Option<String>,
    },
    // ── Engine ─────────────────────────────────────────────────────────
    /// Fährt die Engine herunter. Antwort ist [`Event::Ok`], danach ist Schluss.
    ///
    /// Eine laufende Aufnahme wird deshalb zuerst geschlossen.
    Beenden {
        id: u32,
    },

    /// Wählt das Ausgabegerät. `null` bedeutet: das Standardgerät des Systems.
    ///
    /// Wirkt sofort, im laufenden Betrieb.
    SetDevice {
        id: u32,
        #[serde(default)]
        geraet: Option<String>,
        /// Native CPAL-ID; fehlt bei älteren Oberflächen.
        #[serde(default)]
        endpunkt_id: Option<String>,
    },

    /// Wählt das Cue-Gerät für den Kopfhörer.
    ///
    /// `null` heisst: kein Kopfhörerweg, die PFL-Knöpfe bleiben ausgegraut.
    /// Derselbe Name wie das Ausgabegerät heisst: Kanal 3/4 desselben
    /// Streams — das setzt vier Kanäle voraus.
    SetCueDevice {
        id: u32,
        #[serde(default)]
        geraet: Option<String>,
        #[serde(default)]
        endpunkt_id: Option<String>,
    },
    /// Wählt das Booth-Gerät für den Monitorausgang.
    ///
    /// `null` heisst: kein Booth-Weg, der Booth-Regler bleibt gesperrt. Derselbe Name
    /// wie das Ausgabegerät heisst: Kanal 5/6 desselben Streams — das setzt sechs
    /// Kanäle voraus.
    SetBoothDevice {
        id: u32,
        #[serde(default)]
        geraet: Option<String>,
        #[serde(default)]
        endpunkt_id: Option<String>,
    },

    /// Setzt denselben Grund, den sonst der cpal-Fehler-Callback oder der
    /// Wachhund setzt, und der Neuaufbau-Wächter sieht ihn eine Viertelsekunde
    /// später. `grund` ist ein Wert aus `audio::neuaufbaugrund`.
    PruefstandFehler {
        id: u32,
        #[serde(default)]
        grund: Option<u32>,
        #[serde(default)]
        meldung: Option<String>,
        #[serde(default)]
        strom: Option<String>,
    },
    /// Wählt das Mikrofon.
    ///
    /// `null` heisst: kein Eingang. Der Name muss aus `mic_geraete` stammen; ein Name,
    /// den es nicht gibt, führt zu einer Absage mit Text und nicht zum
    /// Standardgerät — anders als bei jedem Ausgang.
    SetMicDevice {
        id: u32,
        #[serde(default)]
        geraet: Option<String>,
        #[serde(default)]
        endpunkt_id: Option<String>,
    },
    /// Wohin das Mikrofon mitgehoert wird. Beide Vorgabe `false`, also aus.
    ///
    /// Zwei Ziele in einem Befehl: Sie stehen in der Oberflaeche nebeneinander und
    /// werden zusammen gesetzt.
    SetMicMonitor {
        id: u32,
        #[serde(default)]
        anlage: bool,
        #[serde(default)]
        kopfhoerer: bool,
    },
    /// Der Vorverstaerker des Mithoerens, in dB.
    ///
    /// −60 bis 0 dB, Vorgabe −6,0 dB wie Kanalfader und Kopfhoerer. Er
    /// wirkt nur auf den Mithoer-Weg, nie auf die Aufnahme: Die Datei
    /// bleibt die trockene Spur.
    SetMicGain {
        id: u32,
        #[serde(rename = "gainDb")]
        gain_db: f32,
    },
    // ── Tempo-Kopplung ─────────────────────────────────────────────────
    /// Das eigene Tempo des Ganzen, in Schlägen je Minute.
    ///
    /// Ihm folgt der Sequenzer immer — und ein Deck nur, wenn es ausdrücklich folgt
    /// ([`Command::SetDeckFolgtTempo`]). Der Regler am Master soll aber kein anderes
    /// Deck verstellen.
    SetTempo {
        id: u32,
        bpm: f64,
    },
    /// Ob dieses Deck dem Gesamttempo folgt. Vorgabe aus — wer nichts anfasst,
    /// behält sein Tempo.
    ///
    /// Einschalten zieht das Deck sofort auf ein laufendes Gesamttempo nach;
    /// Ausschalten verstellt nichts, was läuft, läuft weiter.
    SetDeckFolgtTempo {
        id: u32,
        deck: DeckId,
        an: bool,
    },

    // ── Sequenzer, Teil 2: das Muster wird eine Datei ──────────────────
    /// Rechnet das bearbeitete Muster offline zu einer WAV und trägt sie in die
    /// Bibliothek ein. Antwort: [`Event::SeqGerendert`].
    ///
    /// Kein Zielordner im Befehl — genau wie bei [`Command::SchnittRendern`] und
    /// aus demselben Grund: Der Ordner kommt aus `muster::beat_ordner()` und nie vom
    /// Client.
    SeqRendern {
        id: u32,
        #[serde(default)]
        stems: Option<super::seq_stems::StemWunsch>,
        /// Vorhandene Beatdatei nur auf ausdrücklichen Ersatzwunsch.
        #[serde(default)]
        ueberschreiben: bool,
        /// Wunschname der Datei, ohne Endung und ohne Pfad.
        ///
        /// Fehlt er oder ist er leer, baut die Engine `beat-JJJJMMTT-hhmm`.
        /// `schnitt::sicherer_name` lässt nur Buchstaben, Ziffern, Strich
        /// und Unterstrich stehen.
        #[serde(default)]
        name: Option<String>,
        /// Musikalische Takte zu vier Vierteln, ab Takt 1 — in jedem Weg dasselbe. Beim
        /// Raster 1 bis 16; mit `projekt` oder `seqDeck` läuft die Folge dafür weiter und
        /// endet am Taktende, so weit der Arbeitsraum eines Renders reicht (sonst
        /// `badRequest` mit einem Satz, bevor gerechnet wird).
        ///
        /// Fehlen `takte` und `durchlaeufe`, rechnet das Raster `muster::VORGABE_TAKTE`
        /// Takte, jede andere Quelle einen Durchlauf.
        #[serde(default)]
        takte: Option<u32>,
        /// Mit `takte` zusammen nur, wenn beide dieselbe Länge nennen.
        #[serde(default)]
        durchlaeufe: Option<u32>,
        #[serde(default)]
        nahtlos: bool,
        /// Fehlt das Feld, entscheidet `seq_rendern::ist_messung`: Aus der Oberfläche bleibt die Datei immer.
        #[serde(default)]
        probe: Option<bool>,
        /// Der Name eines gespeicherten Projekts: Dann rechnet die Engine dessen globalen
        /// Sequenzer über die Ereignisleitung (das spielende Muster oder die Kette — was
        /// `seqZeitlinieAktivieren` spielte) statt des Rasters im Spiegel. Fehlt das Feld
        /// (und `seqDeck`), bleibt es das Raster.
        #[serde(default)]
        projekt: Option<String>,
        /// Global oder ein Deck; additiv. Ohne Projekt wird ein vollständiger Snapshot
        /// dieser Live-Adresse gerendert.
        #[serde(default)]
        seq_deck: Option<DeckId>,
        /// Ausdrückliche Sample-Spitzennormalisierung, -24 bis 0 dBFS. Ohne Feld bleibt der
        /// Pegel unverändert. Kein Lautheitsmastering.
        #[serde(default)]
        ziel_spitze_dbfs: Option<f32>,
        /// `<beat>.wav.familie.json` neben dem Beat — nur auf Wunsch, Vorgabe aus.
        #[serde(default)]
        familie: bool,
    },

    /// Wie lang wird ein Render — bevor er rechnet.
    ///
    /// Dieselben Quell- und Längenfelder wie [`Command::SeqRendern`] (`takte`,
    /// `durchlaeufe`, `projekt`, `seqDeck`).
    SeqRenderPlanen {
        id: u32,
        #[serde(default)]
        stems: Option<super::seq_stems::StemWunsch>,
        #[serde(default)]
        takte: Option<u32>,
        #[serde(default)]
        durchlaeufe: Option<u32>,
        /// Wie in [`Command::SeqRendern`]; die Antwort nennt dann `ausklangMaxS` 0.
        #[serde(default)]
        nahtlos: bool,
        #[serde(default)]
        projekt: Option<String>,
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },

    /// Bricht einen laufenden Export ab.
    ///
    /// `exportId` ist die Nummer der Engine — sie steht in `exportGestartet`, in jedem Ereignis des Exports und
    /// im Statusbericht (`exporte`) —, nicht die `id` des bestellenden Befehls (die ist je Verbindung frei
    /// gewählt und kann in zwei Fenstern dieselbe sein).
    ExportAbbrechen {
        id: u32,
        export_id: u64,
    },

    /// `anteil` ist die Reglerstellung `s`: 0,5 ist gerade, 2/3 die Triole,
    /// 0,75 der Anschlag. Die Engine macht daraus den Faktor `2s − 1` und
    /// verschiebt jeden ungeraden Sechzehntel um `L · (2s − 1)` nach
    /// hinten — das Raster selbst bleibt, wo es ist.
    ///
    /// Vorgabe 0,5.
    SeqSwing {
        id: u32,
        anteil: f32,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },

    /// `ms` ist die Streuung des Auslösers in Millisekunden (0…30), und sie schleppt
    /// nur. `velocity` ist der Anteil, um den die Anschlagstärke nach oben und unten
    /// schwanken darf (0…0,5).
    ///
    /// Vorgabe 0/0.
    SeqHumanize {
        id: u32,
        ms: f32,
        velocity: f32,
        /// Welcher Sequenzer. `null` oder weggelassen: der globale.
        #[serde(default)]
        seq_deck: Option<DeckId>,
    },

    /// Die beiden Trennfrequenzen des Isolators eines Decks.
    ///
    /// `tief_hz` 80…500 teilt Bass von Mitten, `hoch_hz` 1500…8000 die Mitten von den
    /// Höhen. Vorgabe bleiben 250 und 2500.
    SetEqTrennung {
        id: u32,
        deck: DeckId,
        tief_hz: f32,
        hoch_hz: f32,
    },

    /// Auf welchen Kanal der Sequenzer geht.
    ///
    /// `deck: null` ist die Vorgabe und heißt „Summe“: Der Beat geht wie der
    /// Testton an EQ und Crossfader vorbei direkt in die Summe. Ein Kanal
    /// legt ihn statt dessen auf dessen Kanalzug — Trim, Isolator, Kill,
    /// Filter, Kanalfader, Crossfader.
    SeqZiel {
        id: u32,
        #[serde(default)]
        deck: Option<DeckId>,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeqClipStapelEintrag {
    pub stimme: Stimmwahl,
    pub pfad: String,
    pub ausschnitt: crate::audio::SampleAusschnitt,
    /// Verbindet Einsatzanalyse und Cliptransfer mit derselben Quellenfassung.
    pub quellen_fassung: String,
}

/// Welches EQ-Band gemeint ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bandwahl {
    Low,
    Mid,
    High,
}

impl From<Bandwahl> for crate::audio::dsp::Band {
    fn from(b: Bandwahl) -> Self {
        match b {
            Bandwahl::Low => crate::audio::dsp::Band::Tief,
            Bandwahl::Mid => crate::audio::dsp::Band::Mitte,
            Bandwahl::High => crate::audio::dsp::Band::Hoch,
        }
    }
}

/// Welchen Filter der Regler eines Decks bedient.
///
/// Die Kurznamen sind die des Mischpults und nicht die deutschen Wörter der
/// Engine: Auf einer Frontplatte steht `LP`, nicht „Tiefpass".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Filterwahl {
    /// Links Tiefpass, rechts Hochpass, Mitte neutral.
    #[default]
    Sweep,
    Lp,
    Hp,
    Bp,
}

impl From<Filterwahl> for crate::audio::dsp::Filterart {
    fn from(f: Filterwahl) -> Self {
        match f {
            Filterwahl::Sweep => crate::audio::dsp::Filterart::Sweep,
            Filterwahl::Lp => crate::audio::dsp::Filterart::Tief,
            Filterwahl::Hp => crate::audio::dsp::Filterart::Hoch,
            Filterwahl::Bp => crate::audio::dsp::Filterart::Band,
        }
    }
}

/// `poly` ist die Vorgabe: Jeder Anschlag bekommt seine eigene Stimme. Die
/// Übergangszeiten von `legato` und `glide` stehen nicht im Protokoll — sie sind
/// eine Eigenschaft des Instruments, und eine zweite Zahl im Draht wäre eine zweite
/// Wahrheit darüber.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Spielweise {
    #[default]
    Poly,
    Mono,
    Legato,
    Glide,
}

/// Wie lange Legato und Glide von einer Note zur nächsten brauchen.
///
/// 12 ms sind kurz genug, um als Anschlag durchzugehen, und lang genug,
/// damit kein Knacks entsteht. Bei 48 kHz sind das 576 Frames.
const UEBERGANG_MS: f32 = 12.0;

impl Spielweise {
    /// Die Übergangszeiten werden hier, im Steuer-Pfad, in Frames gerechnet
    /// — dieselbe Aufteilung wie bei jedem Dezibelwert: Der Callback bekommt
    /// eine Zahl und keine Umrechnung.
    pub fn zu_modus(self, abtastrate: u32) -> crate::audio::StimmenModus {
        let frames = (UEBERGANG_MS / 1000.0 * abtastrate as f32).round() as u32;
        match self {
            Spielweise::Poly => crate::audio::StimmenModus::Poly,
            Spielweise::Mono => crate::audio::StimmenModus::Mono,
            Spielweise::Legato => crate::audio::StimmenModus::Legato {
                uebergang_frames: frames,
            },
            Spielweise::Glide => crate::audio::StimmenModus::Glide {
                gleit_frames: frames,
            },
        }
    }
}

/// Welche Crossfader-Kurve gefahren wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kurvenwahl {
    Mix,
    Club,
    Cut,
}

impl From<Kurvenwahl> for crate::audio::dsp::Kurve {
    fn from(k: Kurvenwahl) -> Self {
        match k {
            Kurvenwahl::Mix => crate::audio::dsp::Kurve::Mix,
            Kurvenwahl::Club => crate::audio::dsp::Kurve::Club,
            Kurvenwahl::Cut => crate::audio::dsp::Kurve::Cut,
        }
    }
}

/// Serialisiert das Kurvenbild und die Stimmenfelder als JSON-Listen. Serde
/// unterstuetzt Arrays direkt nur bis 32 Elemente; Kurvenbild (33) und
/// Stimmenfelder (64) nutzen denselben Listenweg.
fn serialize_array<T, S, const N: usize>(values: &[T; N], serializer: S) -> Result<S::Ok, S::Error>
where
    T: Serialize,
    S: Serializer,
{
    serializer.collect_seq(values.iter())
}

/// Baut die Crossfader-Form aus den vier Protokollfeldern.
///
/// Eine Stelle, zwei Aufrufer: Der Steuerpfad rechnet daraus die Gains, der
/// Spiegel daraus das Kurvenbild.
pub fn xfade_form(
    kurve: Kurvenwahl,
    kurve_wert: Option<f32>,
    cut_in: [f32; 2],
    hamster: bool,
) -> crate::audio::dsp::Form {
    crate::audio::dsp::Form {
        kurve: kurve.into(),
        wert: kurve_wert,
        cut_in,
        hamster,
    }
}

/// Liest ein Feld, das gesetzt, `null` oder gar nicht da sein darf.
///
/// Der Trick steckt im Zusammenspiel mit `#[serde(default)]`: Fehlt das Feld, ruft
/// serde diese Funktion nicht auf und nimmt `None`. Ist es da, kommt `Some(…)`
/// heraus — bei `null` eben `Some(None)`.
fn doppelt_optional<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

impl Command {
    /// Die Nummer, mit der die Antwort zugeordnet wird.
    pub fn id(&self) -> u32 {
        match *self {
            Command::ReglerGemessen { id, .. }
            | Command::ReglerVerfolgt { id, .. }
            | Command::ReglerMessungStart { id, .. }
            | Command::ReglerMessungEnde { id, .. }
            | Command::ReglerMessungHolen { id, .. }
            | Command::SchnittMasterAuftrag { id, .. }
            | Command::SchnittVorhoeren { id, .. }
            | Command::DateivorschauStop { id }
            | Command::Ping { id }
            | Command::KontextLesen { id }
            | Command::TestTon { id, .. }
            | Command::SetFreq { id, .. }
            | Command::SetGain { id, .. }
            | Command::UnloadTrack { id, .. }
            | Command::Play { id, .. }
            | Command::Pause { id, .. }
            | Command::Stop { id, .. }
            | Command::Cue { id, .. }
            | Command::GriffHalten { id, .. }
            | Command::GriffLoesen { id, .. }
            | Command::Seek { id, .. }
            | Command::SetKanaele { id, .. }
            | Command::SetXfadeSeite { id, .. }
            | Command::SeqAngleichen { id, .. }
            | Command::SeqClip { id, .. }
            | Command::SeqClipAusschnitt { id, .. }
            | Command::SeqClipStapel { id, .. }
            | Command::SeqClipStapelZurueck { id, .. }
            | Command::SetDeckGain { id, .. }
            | Command::SetDeckTrim { id, .. }
            | Command::SetDeckSend { id, .. }
            | Command::SetEq { id, .. }
            | Command::SetEqKennlinie { id, .. }
            | Command::SetEqTrennung { id, .. }
            | Command::SetFilter { id, .. }
            | Command::SetFilterTyp { id, .. }
            | Command::SetSyncMaster { id, .. }
            | Command::SetDeckTempo { id, .. }
            | Command::SyncTempo { id, .. }
            | Command::SyncPhase { id, .. }
            | Command::SetSyncDauer { id, .. }
            | Command::BeatJump { id, .. }
            | Command::LibRate { id, .. }
            | Command::LibColor { id, .. }
            | Command::SeqSlot { id, .. }
            | Command::SeqChainStep { id, .. }
            | Command::SeqChainLength { id, .. }
            | Command::SeqStepNote { id, .. }
            | Command::SeqStepGate { id, .. }
            | Command::SeqAutomation { id, .. }
            | Command::SetEffekt { id, .. }
            | Command::SetKanalEffekt { id, .. }
            | Command::SeqStepVelocity { id, .. }
            | Command::SeqStepRatchet { id, .. }
            | Command::SeqChoke { id, .. }
            | Command::SeqKlang { id, .. }
            | Command::SeqPreset { id, .. }
            | Command::SeqPresets { id, .. }
            | Command::SeqKlangParam { id, .. }
            | Command::SeqGeraetParam { id, .. }
            | Command::SeqGeraetPresetLive { id, .. }
            | Command::SeqGeraetSchnipsel { id, .. }
            | Command::SeqMixRegler { id, .. }
            | Command::SeqPegel { id, .. }
            | Command::EffektParam { id, .. }
            | Command::SeqSummeAktiv { id, .. }
            | Command::SeqSummePreset { id, .. }
            | Command::SeqNoteAn { id, .. }
            | Command::SeqNoteAus { id, .. }
            | Command::SeqAufnahme { id, .. }
            | Command::SeqVoices { id, .. }
            | Command::SeqVoiceEq { id, .. }
            | Command::SeqVoiceSend { id, .. }
            | Command::SeqClipTonhoehe { id, .. }
            | Command::SeqFx { id, .. }
            | Command::SeqVoiceFilter { id, .. }
            | Command::SeqStimmeWaehlen { id, .. }
            | Command::SeqStimmeGezeigt { id, .. }
            | Command::SeqSpielweise { id, .. }
            | Command::MusterVorhoeren { id, .. }
            | Command::SeqZeitlinieAktivieren { id, .. }
            | Command::SeqZeitlinieStopp { id, .. }
            | Command::SeqKreis { id, .. }
            | Command::VergleichLesen { id }
            | Command::VergleichMelden { id, .. }
            | Command::VergleichSetzen { id, .. }
            | Command::SetPitch { id, .. }
            | Command::SetKeylock { id, .. }
            | Command::SetSlip { id, .. }
            | Command::SetBeatloop { id, .. }
            | Command::SetLoop { id, .. }
            | Command::SetLoopFrames { id, .. }
            | Command::SetLoopNaht { id, .. }
            | Command::ClearLoop { id, .. }
            | Command::SetHotcue { id, .. }
            | Command::JumpHotcue { id, .. }
            | Command::ClearHotcue { id, .. }
            | Command::SetCrossfader { id, .. }
            | Command::SetMasterGain { id, .. }
            | Command::SetMasterEq { id, .. }
            | Command::SetMasterFilter { id, .. }
            | Command::SetLimiter { id, .. }
            | Command::SetMasterAusgang { id, .. }
            | Command::DeckInhalt { id, .. }
            | Command::SeqStart { id, .. }
            | Command::SeqStop { id, .. }
            | Command::SeqBpm { id, .. }
            | Command::SeqGain { id, .. }
            | Command::SeqStimmeGain { id, .. }
            | Command::SeqZiel { id, .. }
            | Command::SeqStep { id, .. }
            | Command::SeqClear { id, .. }
            | Command::SeqSlotCopy { id, .. }
            | Command::SeqNote { id, .. }
            | Command::SeqSave { id, .. }
            | Command::SeqLoad { id, .. }
            | Command::SeqList { id }
            | Command::PultListe { id }
            | Command::PultSichern { id, .. }
            | Command::PultLaden { id, .. }
            | Command::PultStartSetzen { id, .. }
            | Command::SeqFill { id, .. }
            | Command::SeqCopy { id, .. }
            | Command::SeqDelete { id, .. }
            | Command::RecStart { id, .. }
            | Command::RecStop { id, .. }
            | Command::RecMark { id }
            | Command::GetSettings { id }
            | Command::Beenden { id }
            | Command::SetDevice { id, .. }
            | Command::SetCueDevice { id, .. }
            | Command::SetPfl { id, .. }
            | Command::SetCueMix { id, .. }
            | Command::SetCuePegel { id, .. }
            | Command::SetMonoVorschau { id, .. }
            | Command::SetSatt { id, .. }
            | Command::SetBoothDevice { id, .. }
            | Command::SetMicDevice { id, .. }
            | Command::SetMicMonitor { id, .. }
            | Command::SetMicGain { id, .. }
            | Command::SetBoothPegel { id, .. }
            | Command::SchnittRendern { id, .. }
            | Command::SeqRendern { id, .. }
            | Command::SeqRenderPlanen { id, .. }
            | Command::ExportAbbrechen { id, .. }
            | Command::SeqSwing { id, .. }
            | Command::SeqHumanize { id, .. }
            | Command::SchnittSpielen { id, .. }
            | Command::SchnittWerte { id, .. }
            | Command::SchnittSpurLive { id, .. }
            | Command::SchnittBasisWerte { id, .. }
            | Command::SchnittTransport { id, .. }
            | Command::SchnittEntladen { id }
            | Command::LibScan { id, .. }
            | Command::LibList { id, .. }
            | Command::LibAnalyse { id, .. }
            | Command::LibAnalyseStop { id, .. }
            | Command::LibClean { id, .. }
            | Command::LibPlaylist { id, .. }
            | Command::LibTags { id, .. }
            | Command::TitelMarke { id, .. }
            | Command::LibSmart { id, .. }
            | Command::LibSetzeAnalyse { id, .. }
            | Command::SetTempo { id, .. }
            | Command::PruefstandFehler { id, .. }
            | Command::SetDeckFolgtTempo { id, .. }
            | Command::ResetPeaks { id }
            | Command::TaktReset { id } => id,
            Command::LoadTrack { id, .. } => id,
        }
    }
}

/// Fehlerarten, die die Oberfläche unterscheiden können muss.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// Kein gültiges JSON, kein bekannter Befehl, oder ein Wert ausserhalb des Bereichs.
    BadRequest,
    KeinAudio,
    /// Heute nur von `setMicDevice` benutzt. Additiv: Eine Oberfläche, die diese Art
    /// nicht kennt, zeigt die Meldung der Engine ohne Zusatz — sie rät nicht.
    KeinEingang,
    Ueberlastet,
    /// Die Datei liess sich nicht laden.
    LadeFehler,
    /// Kein freier Platz beim Export; die eigenen Teildateien werden entfernt.
    PlatteVoll,
    /// Heute nur von `loadTrack`: Ein Ladevorgang dauert Sekunden und läuft neben der
    /// Befehlsschleife; wer in dieser Zeit entlädt, die Kanalzahl verkleinert oder
    /// einen anderen Track auf dasselbe Deck zieht, hat die neuere Absicht.
    ///
    /// Eine eigene Art und nicht [`ErrorCode::LadeFehler`]: Der heisst „die Datei
    /// ist da und lässt sich nicht lesen". Hier ist die Datei in Ordnung, sie ist sogar
    /// fertig dekodiert — nur will sie niemand mehr.
    Verworfen,
}

/// Eigene freie Rasteraufnahme. Der Zustand gilt ausschließlich für die
/// angegebene WebSocket-Sitzung, nicht für andere Fenster oder HTTP-Leser.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeqAufnahmestand {
    pub session_id: u32,
    pub an: bool,
    pub raster: Option<&'static str>,
    /// Der vorhandene Mitschnitt quantisiert gegen den globalen Rasterzähler.
    pub zeitquelle: &'static str,
    pub notenbereich: [u8; 2],
    pub mehrstimmig: bool,
}

/// Der Kanal, der einen Aussetzer wirklich zeigt. `audio.xruns` kann es
/// nicht: cpal 0.18.2 setzt `ErrorKind::Xrun` unter WASAPI ausschliesslich in
/// `process_input`, nie in `process_output` — ein Ausgabe-Aussetzer erzeugt
/// dort keinen Zähler. Und `audio.last`/`lastSpitze` messen die Dauer im
/// Callback; ein Callback, der zu spät kommt und dann schnell rechnet, sieht
/// dort tadellos aus.
#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaktStatus {
    /// Sollperiode eines Blocks in Millisekunden, wie der Callback sie sieht.
    pub periode_ms: f32,
    /// Grösster Abstand zwischen zwei Callback-Eintritten.
    pub luecke_max_ms: f32,
    pub luecken15: u64,
    /// Der eigene Ausgang zählt, wie oft er es leer vorfand.
    pub luecken2: u64,
    /// Gemessene Rechenzeit groesser als die Periode genau desselben Blocks.
    /// Ein eigener Zaehler; kein Beleg fuer einen vom Geraet gemeldeten Unterlauf.
    pub deadline_ueberschreitungen: u64,
    /// Rechenzeit im Callback: Maximum, Median und 99. Perzentil.
    ///
    /// Median und Perzentil kommen aus einer Eimer-Verteilung, die der Callback führt.
    pub dauer_max_ms: f32,
    pub dauer_median_ms: f32,
    pub dauer_p95_ms: f32,
    pub dauer_p99_ms: f32,
    pub dauer_p999_ms: f32,
    /// Kleinste und groesste echte Blockgroesse in Frames.
    ///
    /// WASAPI darf nach einem verspaeteten Aufruf einen groesseren Block
    /// verlangen. Ohne diese Zahlen sieht eine berechtigte grosse Luecke aus
    /// wie ein Aussetzer - und das Zeitbudget waechst unbemerkt mit.
    pub frames_min: u32,
    pub frames_max: u32,
    pub fenster: u64,
    /// Grösster Befehlsstau im Ring beim Eintritt in den Callback.
    pub befehle_stau: u32,
    pub bedien_ms: f32,
    pub bedien_max_ms: f32,
    /// Ohne Bedienung wird nicht gemessen — eine grosse Zahl hier heisst „lange nichts
    /// angefasst", nicht „langsam".
    pub bedien_alter_ms: f32,
}

/// Zustand der Audio-Ausgabe.
///
/// Alle Werte stammen aus den Atomics, die der Audio-Callback setzt.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StereoStatus {
    pub spitze_links: f32,
    pub spitze_rechts: f32,
    pub rms_links: f32,
    pub rms_rechts: f32,
    pub korrelation: Option<f32>,
    pub frames: u32,
    /// Effektivwerte von Mitte und Seite.
    pub mitte_rms: f32,
    pub seite_rms: f32,
    pub kanaele_gleich: bool,
    /// Seite relativ zur Mitte in dB; `null` ohne Seite oder ohne Mitte.
    pub seite_db: Option<f32>,
    /// Die Einordnung aus `analyze::stereobild` — im Steuerpfad gerechnet.
    pub kanalbild: crate::analyze::stereobild::Kanalbild,
}
impl From<crate::audio::dsp::StereoStand> for StereoStatus {
    fn from(s: crate::audio::dsp::StereoStand) -> Self {
        Self {
            spitze_links: s.spitze_links,
            spitze_rechts: s.spitze_rechts,
            rms_links: s.rms_links,
            rms_rechts: s.rms_rechts,
            korrelation: s.korrelation,
            frames: s.frames,
            mitte_rms: s.mitte_rms,
            seite_rms: s.seite_rms,
            kanaele_gleich: s.kanaele_gleich,
            seite_db: crate::analyze::stereobild::seite_db(&s),
            kanalbild: crate::analyze::stereobild::kanalbild(&s),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DateivorschauBericht {
    pub auftrag_id: crate::projekt::ObjectId,
    pub name: String,
    pub master_auftrag_id: Option<crate::projekt::ObjectId>,
    pub position: u64,
    pub frames: u64,
    pub abtastrate: u32,
    pub fertig: bool,
    pub ausgabe_aktiv: bool,
    pub angewendet: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioStatus {
    /// Eindeutiger Hauptstream dieses Status-Handles; kein Mono-Queue-Ticket.
    pub stream_generation: u64,
    pub dateivorschau: Option<DateivorschauBericht>,
    pub stereo: Option<StereoStatus>,
    /// Im Callback angewendete Monitorwahl; keine Aussage über DAC oder Exporte.
    pub mono_vorschau: bool,
    /// Bei `monoVorschau` die tatsächliche Monosumme, sonst das ungefaltete Gerätepaar.
    /// `null` ohne Gerätepaar oder vor dem ersten Block.
    pub mono_abgriff: Option<StereoStatus>,
    /// Ob der Testton gerade gewünscht ist.
    pub ton_an: bool,
    pub abtastrate: u32,
    pub kanaele: u32,
    /// Blockgrösse des letzten Callbacks in Frames.
    pub puffer_frames: u32,
    /// Daraus folgende Periodendauer in Millisekunden.
    pub periode_ms: f32,
    /// Wie lange es dauert, bis ein jetzt geschriebener Frame zu hören ist.
    ///
    /// Immer grösser als `periodeMs`.
    pub ausgabelatenz_ms: f32,
    /// Additiv. Wie viel fertiger Ton gerade im Gerät vorgehalten wird. In Ruhe rund 22 ms; hält Windows die Engine an
    /// oder rechnet sie schwer, wächst er bis 100 ms und geht nach einer halben Minute Ruhe zurück.
    pub vorrat_ms: f32,
    /// Wie viel davon der Look-ahead der Ausgangsstufe beisteuert, in Millisekunden.
    ///
    /// Die Frames seiner Verzögerungsleitung stecken schon in
    /// `ausgabelatenzMs`; dieses Feld sagt, welcher Teil davon aus ihm kommt.
    /// Ohne diese Trennung sähe man einen Sprung in der Ausgabelatenz und
    /// wüsste nicht, woher er kommt.
    pub limiter_latenz_ms: f32,
    /// Anteil der optionalen 4x-Farbformung an der eingeschwungenen Latenz.
    /// Transparent, Legacy und die Standardqualitaet melden exakt 0,0.
    pub oversampling_latenz_ms: f32,
    /// Vom Audio-Callback bestaetigter Istwert. Der bestellte Sollwert steht
    /// getrennt in `mischung.masterQualitaet`.
    pub master_modus: crate::audio::master::Mastermodus,
    pub master_qualitaet: crate::audio::master::Masterqualitaet,
    pub master_qualitaetswechsel: bool,
    pub master_oversampling_aktiv: bool,
    /// Gemessene digitale Sample-Peaks vor und hinter der Ausgangsstufe.
    pub master_vor_peak: f32,
    pub master_nach_peak: f32,
    /// Stärkste geglättet angezeigte Schutzabsenkung, in positiven dB.
    pub limiter_reduktion_db: f32,
    /// Rechenzeit im Verhältnis zum Zeitbudget. 1.0 heisst: Budget aufgebraucht.
    pub last: f32,
    pub last_spitze: f32,
    /// Wie oft der Puffer leerlief — jedes Mal hat es geknackt.
    ///
    /// Wer nach Aussetzern sucht, liest `takt`, nicht dieses Feld.
    pub xruns: u32,
    /// Die Pünktlichkeit des Callbacks.
    pub takt: TaktStatus,
    /// Ob gerade aufgenommen wird, und wie weit.
    pub aufnahme_laeuft: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aufnahme_id: Option<u64>,
    pub aufnahme_frames: u64,
    /// Verworfene Samples.
    pub aufnahme_verworfen: u64,
    /// Tatsächlicher Callback-Rohzähler der laufenden oder letzten Masteraufnahme
    /// dieses Streams. Bleibt nach Stop erhalten, neuer Master-Take setzt ihn auf 0.
    /// streamGeneration bindet ihn an denselben AudioHandle.
    pub master_aufnahme_verworfen: u64,
    pub aufnahme_dateien: u64,
    /// Woraus gerade aufgenommen wird, `null` wenn nichts läuft.
    ///
    /// Dieselben Wörter wie in [`Command::RecStart`]: `master`, `mikrofon`, `beides`,
    /// `rechner`. Ohne dieses Feld wüsste eine Oberfläche nur das, was sie selbst
    /// gestartet hat — nach einem Neuladen, in einem zweiten Fenster oder neben einer
    /// zweiten Oberfläche stünde dort „Master", während zwei Dateien laufen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aufnahme_quelle: Option<Aufnahmequelle>,
    /// Warum der Schreiber aufgehört hat, obwohl niemand ihn anhielt. Fehlt,
    /// solange nichts passiert ist.
    ///
    /// Wer eine Stunde später auf Stopp drückt, hat eine Stunde umsonst gespielt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aufnahme_fehler: Option<String>,
    /// Zählt jeden Callback. Steht er still, ist der Audio-Thread tot.
    pub herzschlag: u64,
    pub verworfene_befehle: u32,
    /// Wie oft die Entsorgung des Callbacks am Kopf der Befehlsschlange wartete. Prozessweit und monoton: Der Zähler
    /// überlebt einen Neuaufbau. Fehlt, solange er 0 ist (wie `keylockDeckel`): Eine Oberfläche, die ihn nicht kennt,
    /// sieht nichts, und eine Engine ohne Blockade meldet nichts.
    #[serde(skip_serializing_if = "u64_ist_null")]
    pub entsorgung_gebremst: u64,
    /// Prozessweit und monoton wie [`AudioStatus::entsorgung_gebremst`]. Fehlt, solange er 0 ist.
    #[serde(skip_serializing_if = "u32_ist_null")]
    pub muell_belegt_max: u32,

    /// Wie oft cpal einen Fehler gemeldet hat, seit die Ausgabe läuft.
    ///
    /// Ein verweigerter Echtzeit-Thread oder ein Gerät, das sich unter der Wiedergabe
    /// umbaut, zeigt sich hier.
    pub fehler_zaehler: u32,
    pub letzter_fehler: Option<String>,

    /// `#[serde(default)]`: Eine Oberfläche, die das Feld noch nicht kennt, soll nicht
    /// daran scheitern — und eine ältere Engine, deren Bericht hier nichts liefert,
    /// ebensowenig.
    #[serde(default)]
    pub neuaufbau: NeuaufbauStatus,
    /// Sample- und 4x-True-Peaks des finalen Master-Ausgangs.
    ///
    /// Die beiden Kanaele stehen immer als `[links, rechts]` und bleiben linear; eine
    /// Darstellung kann daraus dBFS beziehungsweise dBTP berechnen.
    #[serde(default)]
    pub master_ausgang: Ausgangsspitzen,
}

/// Der Zustand des automatischen Neuaufbaus.
///
/// Drei Zahlen, kein Verlauf. Wie oft es gerade schiefging, warum, und wie
/// lange das schon so ist.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NeuaufbauStatus {
    /// `0` heisst: kein Ausfall, oder der erste Versuch steht noch aus.
    pub versuche: u32,
    /// Ob gerade ein Ausfall behandelt wird. Daran hängt das Wort in der
    /// Kopfleiste — `versuche` allein reichte nicht: Vor dem ersten Versuch
    /// steht es auf null, und der Ton ist trotzdem weg.
    pub laeuft: bool,
    /// Bleibt nach der Erholung stehen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub letzter_grund: Option<String>,
    /// Wie lange der jetzige Zustand schon gilt, in Millisekunden.
    pub seit_ms: u64,
    /// Auf welchem Gerät der Ton jetzt läuft. Fehlt, solange dieser Lauf der Engine das
    /// Gerät nicht gewechselt hat; das vom Start nennt `hello.geraet`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geraet: Option<String>,
    /// Das gewählte Ausgabegerät, solange es fehlt und der Ton ersatzweise auf dem
    /// Standardgerät läuft.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wunsch_fehlt: Option<String>,
}

/// Ein Track, wie ihn die Bibliothek zeigt.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BibliothekEintrag {
    /// Der volle Pfad. Anders als bei [`TrackInfo`] gehört er hierher: Die
    /// Oberfläche muss ihn zurückschicken können, um den Track zu laden.
    pub pfad: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub titel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interpret: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dauer_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camelot: Option<String>,

    /// Das Beatgrid des Tracks — Anker, Abstand, Schläge je Takt.
    ///
    /// Die Schnittfläche zeichnet daraus die Beat-Striche im Clip und rastet dessen
    /// Eins auf eine Taktlinie.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anker_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intervall_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schlaege_je_takt: Option<u8>,

    /// Bewertung von 0 bis 5. 0 heisst unbewertet.
    pub bewertung: u8,
    /// Farbmarkierung als Name, `null` wenn keine gesetzt ist.
    pub farbe: Option<String>,
    /// Freie Schlagworte, kleingeschrieben. Leer, wenn keine.
    ///
    /// Kein `skip_serializing_if`: Eine leere Liste ist eine Aussage („dieser Track hat
    /// keine"), und die Oberfläche zeichnet danach.
    pub tags: Vec<String>,
    /// Anders als die Nachbarn immer mitgeschickt: Es ist kein fehlender
    /// Messwert, sondern eine Aussage, und die Oberfläche soll sie nicht aus
    /// einem abwesenden Feld erschliessen müssen.
    pub von_hand: bool,
}

/// Auf welcher Seite des Crossfaders ein Kanal liegt.
///
/// `Durch` ist keine dritte Seite, sondern die Abwesenheit einer: Der Kanal
/// läuft immer voll, egal wo der Fader steht. An einem echten Pult ist das
/// die Mittelstellung des Zuweisungsschalters — und die Vorgabe für jeden
/// Kanal ab dem dritten.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum XfadeSeite {
    A,
    B,
    /// Vom Crossfader unberührt. Vorgabe ab Kanal 2.
    #[default]
    Durch,
}

/// Eine Smart-Kiste, wie sie über die Leitung geht.
///
/// Name und Abfrage: Die Oberfläche zeigt den Namen und setzt beim Klick
/// die Abfrage ins Suchfeld. Ohne die Abfrage wäre die Kiste eine Blackbox,
/// deren Inhalt niemand erklären kann.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartkistenEintrag {
    pub name: String,
    pub abfrage: String,
}

/// Tatsächlicher Stand des einen Analysestapels, auch für später verbundene Leser.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BibliothekAnalyseStand {
    pub lauf: u64,
    pub laeuft: bool,
    /// Beim Sammeln noch unbekannt; null bedeutet ausdrücklich nicht null Tracks.
    pub gesamt: Option<usize>,
    pub fertig: usize,
    pub pfad: Option<String>,
    pub abgebrochen: bool,
}

/// Eine Playlist mit ihrer Länge.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistEintrag {
    pub name: String,
    pub anzahl: usize,
    pub stand: String,
}

/// Ein Ausgabegerät zur Auswahl.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeraeteEintrag {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpunkt_id: Option<String>,
    /// Ob Windows dieses Gerät als Standard führt.
    pub standard: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abtastrate: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kanaele: Option<u16>,
    /// Ob die Engine darüber ausgeben kann. Sie rechnet in `f32`.
    pub nutzbar: bool,
}

/// Ein Pegel, linear. Die Umrechnung in Dezibel macht die Oberfläche.
///
/// `Default`: Ein Eingang, der nicht läuft, meldet trotzdem einen Pegel — drei
/// Nullen.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pegel {
    /// Momentane Spitze, fällt mit der Zeit ab.
    pub spitze: f32,
    /// Geglätteter Effektivwert.
    pub rms: f32,
    /// Über 1,0 heisst: übersteuert.
    pub gehalten: f32,
}

/// Blockwert und quittierbarer Haltewert eines Stereo-Peaks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Spitzenstand {
    /// Hoechster Wert des zuletzt vollstaendig beendeten Callback-Blocks,
    /// `[links, rechts]`.
    pub block: [f64; 2],
    /// Hoechster Wert seit Start oder [`Command::ResetPeaks`], `[links, rechts]`.
    pub gehalten: [f64; 2],
}

/// Messung unmittelbar hinter einer finalen Stereo-Ausgangsstufe.
///
/// `true_peak_4x` ist die lesende Vierfach-Rekonstruktion aus ITU-R BS.1770-5. Sie
/// veraendert das Audiosignal nicht.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ausgangsspitzen {
    pub sample_peak: Spitzenstand,
    pub true_peak_4x: Spitzenstand,
    /// Nicht-endliche Eingangssamples im letzten Block. Sie werden vor der
    /// Rekonstruktion durch Stille ersetzt und bleiben damit sichtbar.
    pub ungueltige_samples_block: u64,
    /// Summe seit Start oder [`Command::ResetPeaks`].
    pub ungueltige_samples_gehalten: u64,
}

impl Ausgangsspitzen {
    pub(crate) fn aus_messung(
        block: crate::audio::truepeak::TruePeakWerte,
        gehalten: crate::audio::truepeak::TruePeakWerte,
    ) -> Self {
        Self {
            sample_peak: Spitzenstand {
                block: block.sample_peak,
                gehalten: gehalten.sample_peak,
            },
            true_peak_4x: Spitzenstand {
                block: block.true_peak,
                gehalten: gehalten.true_peak,
            },
            ungueltige_samples_block: block.ungueltige_samples,
            ungueltige_samples_gehalten: gehalten.ungueltige_samples,
        }
    }
}

/// Der Pegel eines Kanals: was hinter dem Fader ankommt und was davor
/// anlag.
///
/// Die drei Felder des Post-Werts stehen `flatten`-flach im Objekt.
///
/// Der Master hat nur einen [`Pegel`]: Dort gibt es keinen Kanalfader, beide Werte
/// wären gleich.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Kanalpegel {
    #[serde(flatten)]
    pub nach_fader: Pegel,
    /// Derselbe Kanal vor dem Fader, also hinter Trim, Isolator und Filter.
    pub vor_fader: Pegel,
}

/// Was der Kanalzug eines Decks wirklich anlegt: die Faktoren der Glaetter von Kanalfader, Crossfader und
/// Effekt-Send am Ende eines der letzten Audioblöcke, linear. Die drei werden einzeln gelesen und können aus zwei
/// aufeinanderfolgenden Blöcken stammen.
///
/// Der Gegenpart zum Spiegel der Hand in `mischung` (`deckGainDb`, `xfadeSeite`/`crossfader`, `deckSend`): Dort steht,
/// was die Hand gestellt hat; hier, womit die Mischschleife rechnet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KanalWirksam {
    /// Kanalfader, linearer Faktor (1,0 = 0 dB).
    pub fader: f32,
    /// Crossfader-Faktor dieses Kanals (0 = durch den Crossfader stumm, 1,0 = voll).
    pub crossfader: f32,
    /// Effekt-Send in den Master-Slot (post-Fader, post-Crossfader), Faktor 0 bis 1.
    pub send: f32,
}

/// Der Kopfhörerweg im Statusbericht.
///
/// Hier stehen nur die Zahlen, die sich laufend ändern. Gerät, Weg und Latenz
/// stehen in [`Event::Einstellungen`] — sie ändern sich beim Rebuild, nicht zehnmal
/// je Sekunde.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CueStatus {
    /// Der Pegel des Cue-Busses, gemessen vor der Begrenzung.
    pub pegel: Pegel,
    /// Zwei Uhren driften, und daran ist nichts zu ändern — nur daran, ob
    /// man es merkt. Steigt die Zahl im Lauf, kommt der Ring nicht mit.
    pub unterlauf: u64,
    pub ueberlauf: u64,
    /// Frames, die die Bruecke ausgeglichen hat, um das Ziel zu halten - je einer,
    /// verworfen oder wiederholt.
    ///
    /// Keine Stoerung, sondern eine Rate.
    pub ausgleich: u64,
    /// Messung hinter Cue-Regler und eigener Ausgangsstufe.
    #[serde(default)]
    pub ausgang: Ausgangsspitzen,
    /// Fehlt, solange nichts im Wege steht (wie `mic.fehler`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fehler: Option<String>,
    /// Der Teil von `ueberlauf`, den die Notbremse des Lesers verworfen hat; `ueberlauf
    /// − notbremse` verwarf der Sender bei vollem Ring.
    pub notbremse: u64,
    pub einschwingen: u64,
    /// Die grösste Lücke zwischen zwei Aufrufen des Bus-Geräts in µs, an den
    /// Zeitstempeln von cpal, einschliesslich des Anlaufs. Im Takt liegt sie bei
    /// der Blockdauer; weit darüber hat das Gerät ausgesetzt.
    pub luecke_max_us: u32,
    /// Dieselbe Lücke nur im Betrieb, ab dem Ende des Einschwingens. 0, solange der Bus
    /// nicht eingeschwungen ist.
    pub luecke_max_betrieb_us: u32,
}

/// Haushaltsreservierungen und Cachebelegung im Steuerpfad. Die acht
/// Haushaltsfelder stammen aus einem Haushaltssnapshot; die zwei Cachefelder aus
/// einem eigenen Cachesnapshot. Keine CPU-Zeit, IO-Rate oder Prozess-RAM.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HaushaltsStatus {
    pub offen: usize,
    pub wartend: usize,
    pub laufend: usize,
    pub verbraucher: usize,
    pub cpu_belegt: u16,
    pub io_belegt: u16,
    pub bytes_belegt: u64,
    pub bytes_resident: u64,
    /// null statt einer erfundenen Null bei resident > belegt.
    pub arbeits_bytes_reserviert: Option<u64>,
    pub cache_eintraege: usize,
    /// Anzahl gepinnter Cacheeintraege, nicht Anzahl externer Leihen.
    pub cache_gepinnt: usize,
    /// CPU-Einheiten der laufenden nicht interaktiven Arbeit (Modell, Analyse, Export, Welle) - aus demselben
    /// Haushaltssnapshot wie `cpuBelegt`, nie groesser.
    pub cpu_nicht_interaktiv: u16,
    /// Wie viele Einheiten diese Arbeit hoechstens belegen darf (alle ausser der Live-Reserve).
    pub quote_nicht_interaktiv: u16,
    pub hoerbar_gestartet: u64,
    pub hoerbar_in_reserve: u64,
    pub hoerbar_warte_us: [u64; crate::ressourcen::HOERBAR_WARTE_KLASSEN],
    pub getrennt: GetrenntStatus,
    /// Start und wirkliches Ende der Worker je Ressourcenart, `einmalig` fuer Einmalarbeit (Export,
    /// Projekt-I/O, Quellenhaltung, Trennung).
    pub worker_je_art: std::collections::BTreeMap<&'static str, WorkerArtStatus>,
    pub worker_erfolgreich: u64,
    pub worker_fehler: u64,
    pub anfragen_abgebrochen: u64,
    pub anfragen_ueberholt: u64,
}

/// Ein Posten der getrennten Bilanz.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct PostenStatus {
    pub jetzt: u64,
    pub spitze: u64,
}

impl From<crate::ressourcen::Posten> for PostenStatus {
    fn from(posten: crate::ressourcen::Posten) -> Self {
        Self {
            jetzt: posten.jetzt,
            spitze: posten.spitze,
        }
    }
}

/// Die getrennte Bilanz einer Jobklasse oder des ganzen Haushalts. Bytes sind reservierte oder
/// gehaltene Haushaltsbytes, keine gemessene Allokation und kein Prozess-RAM.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KlassenbilanzStatus {
    /// Angemeldete, noch nicht laufende Auftraege (Warteschlange).
    pub wartend: PostenStatus,
    pub wartend_bytes: PostenStatus,
    pub laufend: PostenStatus,
    /// Arbeitsraum der laufenden Auftraege (Decoder-, Render-, Analysepuffer).
    pub arbeit_bytes: PostenStatus,
    /// Ergebnispuffer: residente Ergebnisbytes beendeter Auftraege.
    pub ergebnis_bytes: PostenStatus,
    /// Gepinnte Bloecke: Cacheeintraege mit mindestens einer Leihe.
    pub gepinnt_bytes: PostenStatus,
    /// Arbeitsraum eines einzelnen Auftrags: jetzt der groesste laufende, Spitze der groesste je gelaufene.
    pub auftrag_bytes: PostenStatus,
}

impl KlassenbilanzStatus {
    fn aus(buch: &crate::ressourcen::Klassenbuch, gepinnt: crate::ressourcen::Posten) -> Self {
        Self {
            wartend: buch.wartend.into(),
            wartend_bytes: buch.wartend_bytes.into(),
            laufend: buch.laufend.into(),
            arbeit_bytes: buch.arbeit_bytes.into(),
            ergebnis_bytes: buch.ergebnis_bytes.into(),
            gepinnt_bytes: gepinnt.into(),
            auftrag_bytes: buch.auftrag_bytes.into(),
        }
    }
}

/// `wellen.haushalt.getrennt`: gesamt und je Klasse unter ihrem Drahtnamen
/// (`hoerbaresVorladen`, `projektIo`, `sichtbareWelle`, `export`, `analyse`, `modell`).
#[derive(Debug, Clone, Serialize)]
pub struct GetrenntStatus {
    pub gesamt: KlassenbilanzStatus,
    pub klassen: std::collections::BTreeMap<&'static str, KlassenbilanzStatus>,
}

/// Die Workerzaehler einer Ressourcenart. `beendet` zaehlt erst nach dem Join des Blockingtasks, wenn der
/// Haushalt die Reservierung zurueck hat; `abgebrochen` und `fehler` sind Teile davon.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct WorkerArtStatus {
    pub gestartet: u64,
    pub beendet: u64,
    pub laufend: u64,
    pub abgebrochen: u64,
    pub fehler: u64,
}

impl From<crate::ressourcen::broker::Haushaltsdiagnose> for HaushaltsStatus {
    fn from(stand: crate::ressourcen::broker::Haushaltsdiagnose) -> Self {
        use crate::ressourcen::Jobklasse;
        use crate::ressourcen::broker::{WORKERARTEN, workerart_name};
        let getrennt = GetrenntStatus {
            gesamt: KlassenbilanzStatus::aus(&stand.getrennt.gesamt, stand.gepinnt_bytes.gesamt),
            klassen: Jobklasse::NACH_RANG
                .iter()
                .map(|klasse| {
                    let i = klasse.index();
                    (
                        klasse.drahtname(),
                        KlassenbilanzStatus::aus(
                            &stand.getrennt.je_klasse[i],
                            stand.gepinnt_bytes.je_klasse[i],
                        ),
                    )
                })
                .collect(),
        };
        let worker_je_art = (0..WORKERARTEN)
            .map(|i| {
                let w = stand.worker_je_art[i];
                (
                    workerart_name(i),
                    WorkerArtStatus {
                        gestartet: w.gestartet,
                        beendet: w.beendet,
                        laufend: w.laufend(),
                        abgebrochen: w.abgebrochen,
                        fehler: w.fehler,
                    },
                )
            })
            .collect();
        Self {
            getrennt,
            worker_je_art,
            worker_erfolgreich: stand.worker_erfolgreich,
            worker_fehler: stand.worker_fehler,
            anfragen_abgebrochen: stand.anfragen_abgebrochen,
            anfragen_ueberholt: stand.anfragen_ueberholt,
            cpu_nicht_interaktiv: stand.reserve.cpu_nicht_interaktiv,
            quote_nicht_interaktiv: stand.reserve.quote_nicht_interaktiv,
            hoerbar_gestartet: stand.reserve.hoerbar.gestartet,
            hoerbar_in_reserve: stand.reserve.hoerbar.in_reserve,
            hoerbar_warte_us: stand.reserve.hoerbar.warte_klassen,
            offen: stand.offen,
            wartend: stand.wartend,
            laufend: stand.laufend,
            verbraucher: stand.verbraucher,
            cpu_belegt: stand.cpu_belegt,
            io_belegt: stand.io_belegt,
            bytes_belegt: stand.bytes_belegt,
            bytes_resident: stand.bytes_resident,
            arbeits_bytes_reserviert: stand.arbeits_bytes_reserviert,
            cache_eintraege: stand.cache_eintraege,
            cache_gepinnt: stand.cache_gepinnt,
        }
    }
}

#[cfg(test)]
mod haushaltsstatus_proben {
    #[test]
    fn haushaltsstatus_traegt_die_reservefelder_unter_ihren_drahtnamen() {
        let broker = crate::ressourcen::broker::Laufzeitbroker::speicherschonend();
        let wert = serde_json::to_value(super::HaushaltsStatus::from(broker.haushaltsdiagnose()))
            .expect("der Haushaltsstatus ist serialisierbar");
        assert_eq!(wert["cpuNichtInteraktiv"], 0);
        assert_eq!(
            wert["quoteNichtInteraktiv"], 3,
            "vier Einheiten, eine Reserve"
        );
        assert_eq!(wert["hoerbarGestartet"], 0);
        assert_eq!(wert["hoerbarInReserve"], 0);
        // Zwoelf Klassen: so viele liest die Probe (elf Grenzen in `ProbeWarteGrenzenUs` und eine darueber).
        assert_eq!(wert["hoerbarWarteUs"].as_array().map(Vec::len), Some(12));
    }

    /// Die getrennte Bilanz und das Workerende je Art unter ihren Drahtnamen. Ein Posten hat `jetzt` und
    /// `spitze`; sechs Klassen, neun Workerstellen.
    #[test]
    fn haushaltsstatus_traegt_getrennte_bilanz_und_workerende_je_art() {
        let broker = crate::ressourcen::broker::Laufzeitbroker::speicherschonend();
        let wert = serde_json::to_value(super::HaushaltsStatus::from(broker.haushaltsdiagnose()))
            .expect("der Haushaltsstatus ist serialisierbar");
        assert_eq!(wert["bytesBelegt"], 0, "die alten Felder bleiben");
        let gesamt = &wert["getrennt"]["gesamt"];
        for posten in [
            "wartend",
            "wartendBytes",
            "laufend",
            "arbeitBytes",
            "ergebnisBytes",
            "gepinntBytes",
            "auftragBytes",
        ] {
            assert_eq!(gesamt[posten]["jetzt"], 0, "{posten}");
            assert_eq!(gesamt[posten]["spitze"], 0, "{posten}");
        }
        let klassen = wert["getrennt"]["klassen"]
            .as_object()
            .expect("Klassen als Objekt");
        let mut namen: Vec<_> = klassen.keys().map(String::as_str).collect();
        namen.sort_unstable();
        assert_eq!(
            namen,
            [
                "analyse",
                "export",
                "hoerbaresVorladen",
                "modell",
                "projektIo",
                "sichtbareWelle"
            ]
        );
        let arten = wert["workerJeArt"].as_object().expect("Arten als Objekt");
        assert_eq!(arten.len(), 9);
        for art in ["pcmFenster", "sequenzerClip", "stretch", "einmalig"] {
            for feld in ["gestartet", "beendet", "laufend", "abgebrochen", "fehler"] {
                assert_eq!(arten[art][feld], 0, "{art}.{feld}");
            }
        }
        for feld in [
            "workerErfolgreich",
            "workerFehler",
            "anfragenAbgebrochen",
            "anfragenUeberholt",
        ] {
            assert_eq!(wert[feld], 0, "{feld}");
        }
    }
}

/// Die Wellen-Schleuse im Statusbericht.
///
/// Zähler und keine Raten.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WellenStatus {
    /// Alle begonnenen Brokerworker, auch Quellenhaltung und Einmaljobs.
    pub decodes: u64,
    /// Begonnene cachebare Ressourcenaufträge; keine Quellenhaltungs-/Einmaljobs.
    pub ressourcen_laeufe: u64,
    pub treffer: u64,
    /// Laufende Cachepublikationen (`Brokerbilanz::laufende_publikationen`),
    /// keine Anzahl laufender Worker. Direkte Einmalexporte fehlen hier;
    /// ihre Reservierung steht in der additiven Haushaltsdiagnose.
    pub in_flight: u64,
    /// Wieviele Anfragen gerade warten - auf ein Ergebnis oder auf einen Platz.
    pub wartend: u64,
    pub cache_bytes: u64,
    /// Ob gleiche Anfragen zusammengefasst werden.
    pub zusammengefasst: bool,
    /// Wieviele lange Arbeiten aus dem Steuerpfad gerade offen sind: angenommen,
    /// aber noch nicht beantwortet.
    ///
    /// `loadTrack`, `seqClip`, `libAnalyse`, `schnittRendern`, `seqRendern`
    /// und `schnittSpielen` — alles, was eine ganze Datei dekodiert.
    ///
    /// Bleibt auf 0: Der Ressourcenbroker weist keine Befehle ab, sondern reiht sie
    /// nach Prioritaet ein und begrenzt nach Speicher.
    #[serde(default)]
    pub befehle_offen: u64,
    /// Bleibt auf 0: Der Ressourcenbroker weist keine Befehle ab, sondern reiht sie
    /// nach Prioritaet ein und begrenzt nach Speicher.
    #[serde(default)]
    pub befehle_abgewiesen: u64,
    /// Additive echte Haushaltsdiagnose. Fehlt bei einem aelteren Erzeuger;
    /// fehlende Messung wird weder mit Default noch mit Nullwerten ersetzt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub haushalt: Option<HaushaltsStatus>,
    /// Startbudgets aus CPU-/RAM-Erkennung, keine Lastmessung.
    #[serde(rename = "leistungsprofil", skip_serializing_if = "Option::is_none")]
    pub performance_profile: Option<crate::ressourcen::performance_profile::PerformanceProfile>,
}

/// Die Zähler beantworten genau eine Frage: Kommt der Planungsthread mit?
///
/// `planUnterlaeufe > 0` heisst, dass der Callback ein Zeitfenster ohne
/// fertigen Plan vorfand. `spaeteEreignisse` zählt Ereignisse, die erst
/// nach ihrem eigenen Frame ankamen; beide zusammen sagen, ob die Leitung
/// hält.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EreignisStatus {
    /// Laufende Nummer des Streamaufbaus. Sie ändert sich bei jedem
    /// Gerätewechsel und macht alte Pläne ungültig.
    pub stream_epoche: u64,
    /// Am Callbackbeginn bereits um die Blocklänge erhöhter Geräteframe:
    /// Ende des begonnenen Blocks / Anfang des folgenden, kein Abschlussnachweis.
    pub geraeteframe: u64,
    pub plan_unterlaeufe: u64,
    pub spaete_ereignisse: u64,
    /// Wie oft eine Nutzlast nicht sofort in den Rücklauf passte.
    pub rueckgabe_parkierungen: u64,
    pub planungsfehler: u64,
    pub vorgefuellte_pakete: u64,
    /// Ob der Planungsthread beendet ist. `true` heisst: keine neuen Pläne.
    pub dienst_beendet: bool,
}

impl From<crate::audio::EreignisStandbild> for EreignisStatus {
    fn from(s: crate::audio::EreignisStandbild) -> Self {
        Self {
            stream_epoche: s.stream_epoche,
            geraeteframe: s.geraeteframe,
            plan_unterlaeufe: s.plan_unterlaeufe,
            spaete_ereignisse: s.spaete_ereignisse,
            rueckgabe_parkierungen: s.rueckgabe_parkierungen,
            planungsfehler: s.planungsfehler,
            vorgefuellte_pakete: s.vorgefuellte_pakete,
            dienst_beendet: s.dienst_beendet,
        }
    }
}

/// Ohne Angabe wirkt ein Griff ganz.
fn volle_staerke() -> f32 {
    1.0
}

/// Was an einer Zeitlinie auf die nächste Taktgrenze wartet.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeqWartend {
    /// Die Kennung des wartenden Musters; `null`, wenn eine Kette wartet.
    pub muster: Option<String>,
    /// Wie viele Takte bis zu seinem Einsatz noch klingen, mit Bruchteil.
    pub rest_takte: f64,
}

/// Bestätigte musikalische Position einer laufenden kanonischen Zeitlinie.
/// Die beiden Epochen binden den Punkt an genau den aktivierten Audioplan.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeqPosition {
    pub adresse: u8,
    pub stream_epoche: u64,
    pub zeitlinien_epoche: u32,
    pub geraeteframe: u64,
    pub position: crate::projekt::MusicalTime,
    pub umlauf: u64,
    /// Solange hier ein Muster auf seine Taktgrenze wartet; sonst fehlt das Feld.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wartend: Option<SeqWartend>,
    pub durchlauf: u64,
    /// Solange hier Takte kreisen; sonst fehlt das Feld.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kreis: Option<crate::projekt::planung::Kreisstand>,
}

impl From<crate::audio::EreignisPosition> for SeqPosition {
    fn from(s: crate::audio::EreignisPosition) -> Self {
        Self {
            adresse: s.adresse,
            stream_epoche: s.stream_epoche,
            zeitlinien_epoche: s.zeitlinien_epoche,
            geraeteframe: s.geraeteframe,
            position: s.position,
            umlauf: s.umlauf,
            wartend: None,
            durchlauf: s.durchlauf,
            kreis: s.kreis,
        }
    }
}

/// Der Booth-Weg im Statusbericht.
///
/// Dieselbe Aufteilung wie bei [`CueStatus`] darüber: Hier stehen nur die
/// Zahlen, die sich laufend ändern; Gerät, Weg und Latenz stehen in
/// [`Event::Einstellungen`], weil sie sich beim Rebuild ändern und nicht
/// zehnmal je Sekunde.
///
/// Der klassische fallende RMS-/Pegelbalken bleibt dem Cue vorbehalten.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoothStatus {
    pub unterlauf: u64,
    pub ueberlauf: u64,
    /// Derselbe Ausgleichszaehler wie beim Cue, aus seinem eigenen Ring.
    pub ausgleich: u64,
    /// Messung hinter Booth-Regler und eigener Ausgangsstufe.
    #[serde(default)]
    pub ausgang: Ausgangsspitzen,
    /// Fehlt, solange nichts im Wege steht.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fehler: Option<String>,
    /// Dieselben Diagnosefelder wie beim Cue, aus dem eigenen Ring.
    pub notbremse: u64,
    pub einschwingen: u64,
    pub luecke_max_us: u32,
    pub luecke_max_betrieb_us: u32,
}

/// Der Mikrofon-Eingang im Statusbericht.
///
/// Anders als bei Cue und Booth stehen hier auch Gerät, Rate und Kanalzahl:
/// Der Eingang wird im Betrieb ausgetauscht, ohne dass ein Rebuild
/// stattfindet, der eine neue `einstellungen`-Antwort auslöste. Wer den
/// Wechsel sehen will, sieht ihn im Bericht — und das ist die Stelle, an der
/// eine Oberfläche ohnehin hinsieht.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MikroStatus {
    /// Ob ein Eingangsstrom läuft.
    pub aktiv: bool,
    /// Über welches Gerät, `null` wenn keiner läuft.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geraet: Option<String>,
    /// Abtastrate des Eingangs — die des Geräts, nicht verhandelt.
    ///
    /// Sie darf von der Ausgaberate abweichen; für die Datei ist das harmlos, der
    /// WAV-Kopf trägt sie mit. Fürs Mithören ist es das nicht, und deshalb steht sie
    /// hier.
    pub rate: u32,
    /// Kanalzahl des Eingangs. Mono bleibt in der Datei Mono.
    pub kanaele: u16,
    /// Der Eingangspegel — derselbe Dreiklang wie `status.master`, linear.
    ///
    /// Läuft, sobald ein Mikrofon gewählt ist, nicht erst bei laufender
    /// Aufnahme: Sein Zweck ist das Einpegeln vor dem Take.
    pub pegel: Pegel,
    /// Die volle Eingangslatenz in Millisekunden: gemessener Gerätepuffer
    /// plus Vorfüllung des Monitor-Rings.
    ///
    /// Gemessen, nicht geschätzt. `InputCallbackInfo` trägt den Zeitpunkt
    /// der Aufnahme und den des Callbacks; ihre Differenz ist der
    /// Eingangspuffer.
    pub latenz_ms: f32,
    /// Die gemessene Eingangsperiode in Millisekunden, `null` bevor ein
    /// Block angekommen ist.
    ///
    /// Mittlere Blockgrösse geteilt durch die Abtastrate. WASAPI liefert dem Eingang
    /// verschieden grosse Blöcke, mehrfach je Ereignis — ein Mittelwert ist hier die
    /// ehrliche Zahl.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub periode_ms: Option<f32>,
    pub unterlauf: u64,
    pub ueberlauf: u64,
    /// Samples, die der Datei-Ring verwarf, weil die Platte nicht mitkam. Gezählt
    /// gegen alle Samples des Blocks, nicht nur gegen die ganzen Frames: Ein
    /// angebrochener Frame kann bei cpal nicht vorkommen, und fände sich doch einer,
    /// stünde er hier statt nirgendwo.
    ///
    /// Dieselbe Bedeutung wie `audio.aufnahmeVerworfen`, nur für den
    /// Eingang: Über null heisst, dass in der Mikrofondatei ein Loch ist.
    pub verworfen: u64,
    /// Wohin das Mithoeren geht. Beide Vorgabe `false`.
    ///
    /// Aus dem Spiegel und nicht aus dem Callback: Der Callback fuehrt nur
    /// die geglaetteten Faktoren, und eine Oberflaeche, die einen Schalter
    /// zeichnet, will wissen, was gewuenscht ist - nicht, wo die Blende
    /// gerade steht.
    pub mithoeren_anlage: bool,
    pub mithoeren_kopfhoerer: bool,
    /// Der Vorverstaerker des Mithoerens in dB.
    pub mithoeren_db: f32,
    /// Warum nicht mitgehoert werden kann, obwohl es gewuenscht ist.
    ///
    /// Heute genau ein Fall: Der Eingang laeuft mit einer anderen Rate als die Ausgabe.
    /// Ein Frame hinein, ein Frame heraus geht dann nicht, und ein Resampler im
    /// Callback waere die schlechteste aller Antworten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mithoeren_fehler: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fehler: Option<String>,
}

/// Die laufende Aufnahme dessen, was andere Programme spielen. Fehlt, solange keine läuft.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RechnerStatus {
    pub pegel: Pegel,
    /// An wie vielen Stellen mitten im Klang etwas fehlt, weil der Rechner nicht nachkam. In der Datei steht dort Stille.
    pub luecken: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoopbasisArt {
    /// Das Beatgrid des Tracks. Die Schleife liegt auf seinen Schlägen.
    Grid,
    /// Das Gesamttempo aus der Master-Karte.
    Gesamt,
    /// Das Tempo des Sequenzers — die letzte verlässliche Uhr im Haus.
    Sequenzer,
}

/// Tempo und Länge einer laufenden Beat-Schleife, mit ihrer Herkunft.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Loopbasis {
    pub art: LoopbasisArt,
    pub bpm: f64,
    /// Die nominelle Länge in Schlägen — die Zahl auf dem Knopf.
    /// Sie ändert sich durch eine Pitch-Änderung nicht.
    pub beats: f64,
}

/// Ein eigener Typ und kein `bool`: „Sequenzer an/aus" liesse offen, was das
/// Deck dann tut, und ein drittes Wort (etwa eine Live-Quelle) waere spaeter
/// eine Formataenderung statt einer Ergaenzung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Deckinhalt {
    #[default]
    Track,
    /// Der Sequenzer dieses Decks.
    Sequenzer,
}

/// Zustand eines Decks.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckStatus {
    pub deck: DeckId,
    /// Wer zuletzt gestellt hat: je `lauf`, `sprung`, `schleife`, `hotcue` und `tempo`
    /// der Urheber (`von`: die Sitzungsnummer aus `hello`, `"engine"` oder
    /// `"unbekannt"`) und die laufende Nummer der Stellung. Eine Art, die noch niemand
    /// gestellt hat, fehlt; das Objekt selbst steht immer da. Geführt im Steuerpfad.
    pub gestellt: crate::server::urheber::DeckGestellt,
    /// Bestaetigter Laufzustand und adressiertes Muster dieses Decks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sequenzer: Option<SequenzerStatus>,
    /// Was das Deck fuehrt: seine Tonspur oder seinen Sequenzer.
    pub inhalt: Deckinhalt,
    pub hat_track: bool,
    /// Annahme und Anwendung im Callback sind verschiedene Schritte; kein DAC-Beleg.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transport_angefordert: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transport_angewendet: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transport_messung: Option<crate::audio::TransportMessung>,
    /// Kohärente nominale EOF-Restmessung und gelatchte 30-s-Warnung, kein DAC-Termin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest_messung: Option<crate::audio::DeckRestMessung>,
    pub laeuft: bool,
    pub am_ende: bool,
    /// Position in Sekunden. Aus Frames der Datei gerechnet, nicht des Geräts.
    pub position_s: f64,
    pub dauer_s: f64,
    /// Abtastrate des Tracks. Weicht sie von der Geräterate ab, rechnet das
    /// Deck den Unterschied selbst ein.
    pub track_rate: u32,
    /// Null bleibt aus dem Drahtbild weg; ein positiver Wert macht eine zu knappe
    /// Vorhaltung messbar.
    #[serde(skip_serializing_if = "u64_ist_null")]
    pub stream_unterlaeufe: u64,
    /// Was dieses Deck über sein Warten auf PCM sagt. Die Felder stehen neben den
    /// übrigen im Deckobjekt.
    #[serde(flatten)]
    pub stream: StreamBericht,
    /// Die acht Hotcues als Position in Sekunden, `null` wo keiner gesetzt ist.
    pub hotcues: [Option<f64>; crate::server::state::ANZAHL_HOTCUES],
    /// Die titelgebundenen Marken des Titels in diesem Deck: Kennung, Name, Sekunden der Quelle. Sie stehen in
    /// der Bibliothek, das Deck zeigt nur. Fehlt, solange der Titel keine hat.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub titel_marken: Vec<crate::bibliothek::TitelMarke>,
    /// Die anderen Decks, auf denen derselbe Titel liegt. Fehlt, solange es keins gibt.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub titel_auch_auf: Vec<DeckId>,
    /// Der Cue-Punkt in Sekunden. Fehlt, solange keiner gesetzt ist — dann ist er der Trackanfang.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue_s: Option<f64>,
    /// Ob der Cue-Knopf gehalten wird und das Deck vom Cue-Punkt spielt. Fehlt bei falsch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cue_haelt: bool,
    /// Tempo in Prozent gegenüber dem Original. 0 heisst unverändert. Das gewünschte Tempo: Liegt es über
    /// [`DeckStatus::pitch_grenze`], spielt das Deck die Grenze.
    pub pitch_prozent: f64,
    /// Ob Key-Lock an ist: Tempo ändern, Tonhöhe halten.
    pub keylock: bool,
    /// Vom Callback angewendet, keine Sendebestaetigung und keine DAC-Messung.
    pub slip: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slip_position_s: Option<f64>,
    /// Die Grenze des Tempos dieses Decks. Eine Oberfläche, die das Feld nicht kennt, überliest es und
    /// zeigt nur `pitchProzent`.
    ///
    /// Fehlt, solange es für die Quelle des Decks keine gibt — der Normalfall.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pitch_grenze: Option<PitchGrenze>,
    /// Ein anderer Begriff als [`DeckStatus::pitch_grenze`]: ein Zähler für einen Fall, der nach der Bauart
    /// nie eintritt, kein Zustand des Decks. Fehlt, solange 0 — im Betrieb immer; ein Wert über null ist ein
    /// Fehler im Deck, den die Oberfläche melden soll.
    #[serde(skip_serializing_if = "u64_ist_null")]
    pub keylock_deckel: u64,
    /// Der Insert-Slot dieses Kanals.
    ///
    /// Steht beim Deck und nicht in einer eigenen Liste: Er gehoert zum
    /// Kanalzug wie EQ und Filter, und wer die Kanalkarte zeichnet, hat
    /// ihn damit im selben Objekt.
    pub kanal_effekt: crate::server::protocol::KanalEffektBericht,
    /// Das tatsächlich klingende Tempo, also BPM mal Tempofaktor.
    /// `null`, solange keine Analyse vorliegt.
    pub effektive_bpm: Option<f64>,
    /// Ob gerade eine Schleife läuft, und wo sie liegt.
    pub loop_an: bool,
    /// Tatsächlich angewendeter Nahtmodus; additiv im Deckstatus.
    #[serde(default)]
    pub loop_naht_sanft: bool,
    pub loop_von_s: f64,
    pub loop_bis_s: f64,
    /// Tatsächlich vom Callback angewendete Frames, Ende exklusiv.
    pub loop_von_frame: u64,
    pub loop_bis_frame: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer_quelle: Option<serde_json::Value>,
    /// `null` bei jeder freien Schleife (Loop-IN/OUT) und wenn keine läuft. Eine
    /// Oberfläche, die das Feld nicht kennt, überliest es.
    ///
    /// Wer später das Gesamttempo verstellt, deutet damit keine laufende Schleife um —
    /// die Grenzen der Schleife liegen fest, also muss auch ihre Beschriftung liegen
    /// bleiben.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loop_basis: Option<Loopbasis>,
    /// Kanalpegel hinter dem Fader, mit `vorFader` daneben.
    pub pegel: Kanalpegel,
    /// Die Faktoren, die der Kanalzug wirklich anlegt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kanal_wirksam: Option<KanalWirksam>,
    /// Ob dieses Deck das Tempo vorgibt.
    pub sync_master: bool,
    /// Ob dieses Deck dauerhaft auf der Phase des Masters gehalten wird.
    pub sync_dauer: bool,
    /// Ob es am Stück im Studio hängt; fehlt, wenn nicht. `phasenfehlerMs` misst dann gegen das Stück.
    #[serde(skip_serializing_if = "ist_falsch")]
    pub sync_stueck: bool,
    /// Ob dieses Deck dem Gesamttempo folgt. Vorgabe `false`: Der Regler am Master
    /// verstellt kein Deck, das nicht ausdrücklich folgt.
    pub folgt_tempo: bool,
    /// Der aktuelle Phasenversatz zum Master in Millisekunden, `null` ohne
    /// Master oder ohne Beatgrid. Die Oberfläche zeigt daran, ob es passt —
    /// eine Zahl, die man auch ohne Dauer-Sync lesen will.
    pub phasenfehler_ms: Option<f64>,
}

fn u64_ist_null(wert: &u64) -> bool {
    *wert == 0
}

fn u32_ist_null(wert: &u32) -> bool {
    *wert == 0
}

fn ist_falsch(wert: &bool) -> bool {
    !*wert
}

/// Die Grenze, an der das Tempo eines Decks endet.
///
/// Steht im Deckobjekt nur dort, wo es für die Quelle eine gibt: ohne Key-Lock bei einer Quelle von mehr als
/// rund 96 kHz an einem Gerät mit 48 kHz (192 kHz: +16,7 %, 176,4 kHz: +27 %). Derselbe Wert, den das Deck im
/// Callback anlegt (`deck::pitch_grenze`) — der Bericht rechnet ihn nicht anders.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PitchGrenze {
    /// Das höchste Tempo, das dieses Deck spielt, in Prozent gegenüber dem Original — wie `pitchProzent`.
    pub max_prozent: f64,
    /// Ein Feld der Oberfläche kann daraus einen Satz machen; weitere Gründe kämen als weitere Wörter hinzu.
    pub grund: &'static str,
    /// Ob das gewünschte Tempo (`pitchProzent`) über der Grenze liegt und das Deck sie darum spielt.
    pub begrenzt: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportArt {
    /// `schnittRendern`: die Fläche — auch mit Stems je Spur und Cue-Sheet.
    Schnitt,
    /// `seqRendern`: das bearbeitete Muster als Beat.
    Muster,
}

/// Ein laufender Export im Statusbericht.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportStatus {
    /// Die Nummer der Engine — dieselbe in jedem Ereignis dieses Exports und in `exportAbbrechen`.
    pub export_id: u64,
    pub art: ExportArt,
    /// Wie weit, 0 bis 1 über alle Dateien: der zuletzt gemeldete Stand (in 5-%-Schritten).
    pub anteil: f32,
    /// Die Verbindung, die ihn bestellt hat (`sessionId` aus `hello`). Auch dann genannt, wenn sie längst
    /// geschlossen ist: Der Export lebt weiter.
    pub sitzung: u32,
    /// Die `id` des bestellenden Befehls in dieser Sitzung.
    pub auftrag: u32,
    /// Ob ein Abbruch angefordert ist und die Arbeit ausläuft.
    #[serde(skip_serializing_if = "ist_falsch")]
    pub abbruch: bool,
}

/// Das Warten eines Decks auf lesbares PCM — additive Felder im Deckobjekt.
///
/// Ein Feld steht nur da, wenn es etwas zu sagen gibt. Eine Streamquelle im Deck
/// meldet immer `ladeGeneration`: Sie ist der Strukturbeweis, dass die Engine die
/// übrigen Felder kennt — fehlt dann ein Zähler, ist er null, und fehlt
/// `ladeGeneration`, liegt keine Streamquelle im Deck und die Engine ist älter.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamBericht {
    /// Die Ladegeneration der Streamquelle im Deck (monoton je Deck).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lade_generation: Option<u64>,
    /// Zählt jede Stille aus fehlendem Material: den Start, der auf seinen Block
    /// wartet, ebenso wie eine Lücke im laufenden Spiel. Der Unterschied steht in
    /// `bereitNachMs` und `wartetAufQuelle`. Nur an einem laufenden Deck: Der
    /// Ausklang eines angehaltenen Decks, das an eine Stelle ohne Block springt, zählt
    /// nicht — dort fehlt kein Ton.
    #[serde(skip_serializing_if = "u64_ist_null")]
    pub stream_fehlframes_gesamt: u64,
    /// Zahl der getrennten Lücken (zusammenhängende stille Strecken) —
    /// Lebensdauer.
    #[serde(skip_serializing_if = "u64_ist_null")]
    pub stream_luecken_anzahl: u64,
    #[serde(skip_serializing_if = "u64_ist_null")]
    pub stream_abbrueche: u64,
    /// Die längste Lücke in Frames.
    #[serde(skip_serializing_if = "u64_ist_null")]
    pub stream_laengste_luecke_frames: u64,
    /// PCM, das am Kopf ohne Lücke lesbar ist, in Frames der Datei, gedeckelt bei dem,
    /// was das Fenster fassen kann (fünf Blöcke). Moment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pcm_vorrat_frames: Option<u64>,
    /// Die zuletzt abgeschlossene Wartezeit von Start oder Sprung in Millisekunden
    /// Ausgabezeit. Steht erst nach der ersten Messung dieser Quelle da.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bereit_nach_ms: Option<f64>,
    #[serde(skip_serializing_if = "u32_ist_null")]
    pub bereit_anzahl: u32,
    /// Ob das Deck gerade auf lesbares Material wartet: beim Start (Kopf steht,
    /// Ausgang schweigt, `laeuft` bleibt wahr), bei einem offenen Sprung (die
    /// alte Stelle spielt, `positionS` meldet schon das Ziel) und in einer
    /// Lücke. Moment.
    #[serde(skip_serializing_if = "ist_falsch")]
    pub wartet_auf_quelle: bool,
    /// Ein Satz, solange die Pumpe einen Block dieses Decks aufgegeben hat: nach
    /// zwölf Fehlschlägen in Folge fragt sie ihn erst nach der nächsten Absicht (Start,
    /// Sprung, Laden) wieder an. Ein spielendes Deck spielt dann seinen Vorrat aus,
    /// wartet die Frist und hält an (`streamAbbrueche`); der Satz nennt Stelle und
    /// Grund. Fehlt, solange nichts aufgegeben ist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_aufgegeben: Option<String>,
}

/// Was an den Reglern steht — alles, was der Statusbericht nicht trägt.
///
/// Ein eigener Typ und ein Feld in der Antwort auf [`Command::GetSettings`],
/// nicht im Statusbericht: Diese Werte ändern sich nur, wenn jemand einen
/// Regler bewegt. Zehnmal je Sekunde mitzuschicken wäre dieselbe Verschwendung
/// wie bei der Geräteliste und den Track-Angaben.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mischung {
    /// Kanalfader je Deck, in Dezibel. Sitzt im Mixer, hinter dem Filter.
    pub deck_gain_db: [f32; MAX_KANAELE],
    /// EQ-Stellung je Deck und Band, 0…1, in der Reihenfolge tief, mitte, hoch.
    /// Dieselbe Zahl, die `setEq` schickt — nicht der daraus gerechnete Gain.
    pub eq: [[f32; 3]; MAX_KANAELE],
    /// Ob der EQ des Decks als Isolator arbeitet.
    pub isolator: [bool; MAX_KANAELE],
    /// Filterstellung je Deck, −1…+1. Null heisst neutral.
    pub filter: [f32; MAX_KANAELE],
    /// Güte des Filters je Deck.
    pub guete: [f32; MAX_KANAELE],
    /// Crossfader, −1 (nur A) bis +1 (nur B).
    pub crossfader: f32,
    pub kurve: Kurvenwahl,
    /// Die stufenlose Kurvenstrecke, 0…1 — `null` heisst: die feste Raste von `kurve`.
    pub kurve_wert: Option<f32>,
    /// Totzone je Seite, `[links, rechts]`, 0…0,5 der Faderreise.
    pub cut_in: [f32; 2],
    /// Ob der Fader gespiegelt läuft.
    pub hamster: bool,
    /// Die Kurve als Stützstellen für die Anzeige: `[gain_a, gain_b]` je Punkt,
    /// gleichmässig über die Faderreise.
    ///
    /// Warum die Engine das Bild liefert und nicht die Oberfläche es
    /// nachbaut: Die Form steckt in [`crate::audio::dsp::gains_form`], und
    /// eine zweite Fassung davon in JavaScript wäre eine zweite Wahrheit über
    /// die Kurve. Die Punkte kommen aus derselben Funktion, die den Ton macht.
    #[serde(serialize_with = "serialize_array")]
    pub kurve_bild: [[f32; 2]; crate::audio::dsp::BILD_PUNKTE],
    pub master_gain_db: f32,
    pub test_hz: f32,
    pub test_gain_db: f32,
    pub seq_gain_db: f32,
    /// Der Pegel je Sequenzer-Stimme in Dezibel.
    ///
    /// Reihenfolge Kick, Snare, HiHat, Bass — dieselbe wie im Muster und in
    /// `Stimme::alle()`.
    ///
    /// Kein `serde(default)`, und das ist Absicht: `Mischung` wird nur
    /// serialisiert, nie gelesen — sie geht ausschliesslich Engine → Oberfläche.
    #[serde(serialize_with = "serialize_array")]
    pub seq_stimme_gain_db: [f32; crate::audio::MAX_STIMMEN],
    /// Auf welcher Seite des Crossfaders jeder Kanal liegt.
    pub xfade_seite: [XfadeSeite; MAX_KANAELE],
    /// Steht hier und nicht nur in `AppState`, weil die Mischung der Spiegel des
    /// Mixer-Zustands ist — und die Kanalzahl ist Mixer-Zustand. Der zweite Grund
    /// ist handfester: Der Spiegel wird erst angewandt, nachdem der Befehl wirklich
    /// im Ring liegt. Ein Befehl, der an einer fehlenden Audio-Ausgabe scheitert, darf
    /// die gemeldete Kanalzahl nicht verstellen.
    pub aktive_kanaele: u8,
    /// Der Trim je Kanal in Dezibel.
    ///
    /// Vorgabe 0,0 dB, also Faktor 1,0 — dieselbe Zahl, mit der der Mixer seine
    /// Trim-Glätter startet.
    ///
    /// Kein `serde(default)`, aus demselben Grund wie bei
    /// [`Mischung::seq_stimme_gain_db`]: Die Mischung wird nur serialisiert,
    /// nie gelesen.
    pub deck_trim_db: [f32; MAX_KANAELE],
    /// Das gemeinsame Tempo der Tempo-Kopplung in BPM, `0` heisst aus.
    ///
    /// Warum die Kopplung überhaupt gespiegelt wird, obwohl der Pitch es bewusst nicht
    /// ist: Der Pitch steht schon im Statusbericht (`decks[].pitchProzent`), die
    /// Kopplung nirgends.
    pub tempo_bpm: f64,
    /// Der obere Anschlag der EQ-Kennlinie je Deck, in Dezibel.
    ///
    /// Vorgabe [`crate::audio::dsp::MAX_BOOST_DB`] = 6,0.
    pub boost_db: [f32; MAX_KANAELE],
    /// Der untere Anschlag der EQ-Kennlinie je Deck, in Dezibel.
    ///
    /// Vorgabe [`crate::audio::dsp::MIN_EQ_DB`] = −26,0, die Kurve verbreiteter Club-Mixer.
    /// Gilt nur im EQ-Modus: Im Isolator-Modus geht der untere Ast
    /// quadratisch bis zur exakten Null, und das ist keine Zahl, die man
    /// stellen könnte.
    pub cut_db: [f32; MAX_KANAELE],
    /// Welchen Filter der Regler je Deck bedient.
    ///
    /// Vorgabe `sweep` — dieselbe Art, mit der der Mixer seine Filter baut.
    pub filter_typ: [Filterwahl; MAX_KANAELE],
    /// Die drei Stellungen des Master-Isolators, 0…1, in der Reihenfolge tief,
    /// mitte, hoch.
    ///
    /// Dieselbe Zahl, die `setMasterEq` schickt — nicht der daraus gerechnete Gain.
    /// Vorgabe 0,5, also neutral — dieselbe Stellung, mit der die Master-Kette startet.
    pub master_eq: [f32; 3],
    /// Ob der Master-EQ als Isolator arbeitet. Vorgabe `true`, wie am Deck.
    pub master_isolator: bool,
    /// Stellung des Master-Filters, −1…+1. Null heisst neutral.
    pub master_filter: f32,
    /// Güte des Master-Filters.
    pub master_guete: f32,
    /// Welchen Filter der Master-Regler bedient: `sweep`, `lp`, `hp`, `bp`. Vorgabe
    /// `sweep`, wie am Deck.
    pub master_filter_typ: Filterwahl,
    /// Schutzstufe 0 bis 6. Die Bedeutung der Grundstufe folgt master_modus.
    pub limiter: u8,
    /// Neue Mischungen starten transparent; die Altprojektmigration wählt Legacy.
    pub master_modus: crate::audio::master::Mastermodus,
    pub master_drive_db: f32,
    /// Welche Kanäle auf den Cue-Bus gehen.
    ///
    /// Vorgabe: alles aus.
    pub pfl: [bool; MAX_KANAELE],
    /// Cue/Master-Mix, 0 = nur Cue, 1 = nur Master.
    pub cue_mix: f32,
    /// Kopfhörerpegel in Dezibel, −60…0.
    pub cue_pegel_db: f32,

    /// Die beiden Trennfrequenzen des Isolators je Deck, in Hertz.
    ///
    /// `[unten, oben]`, Vorgabe `[250, 2500]`.
    pub eq_trennung: [[f32; 2]; MAX_KANAELE],

    /// Die drei Bandregler im Kanalzug je Sequenzer-Stimme.
    ///
    /// Reglerstellungen 0…1, Vorgabe 0,5 — dieselbe Skala und dieselbe Kennlinie wie
    /// [`Mischung::eq`] am Deck. Sie stehen hier und nicht im Sequenzer-Status, weil
    /// hier schon [`Mischung::seq_stimme_gain_db`] steht: Die Mischung ist der Spiegel
    /// des Mixer-Zustands, und eine zweite Kopie im Statusbericht waere die zweite
    /// Wahrheit.
    #[serde(serialize_with = "serialize_array")]
    pub seq_stimme_eq: [[f32; 3]; crate::audio::MAX_STIMMEN],
    /// Ob der Kanalzug einer Stimme die Isolator-Kurve fährt.
    ///
    /// Vorgabe `true`, wie am Deck — nur der Isolator kann ein echtes Kill.
    #[serde(serialize_with = "serialize_array")]
    pub seq_stimme_isolator: [bool; crate::audio::MAX_STIMMEN],
    /// Stellung des Filters je Stimme, −1…+1. Null heisst neutral.
    #[serde(serialize_with = "serialize_array")]
    pub seq_stimme_filter: [f32; crate::audio::MAX_STIMMEN],
    /// Guete des Filters je Stimme.
    #[serde(serialize_with = "serialize_array")]
    pub seq_stimme_guete: [f32; crate::audio::MAX_STIMMEN],
    /// Welchen Filter der Regler einer Stimme bedient.
    #[serde(serialize_with = "serialize_array")]
    pub seq_stimme_filter_typ: [Filterwahl; crate::audio::MAX_STIMMEN],
    /// Welcher Kanal den Sequenzer als Quelle führt.
    ///
    /// Der Index des Kanals, nicht sein Kürzel — dieselbe Zählung wie bei
    /// [`Mischung::aktive_kanaele`], und dieselbe, mit der die Oberfläche ihre Kanäle
    /// aufbaut. `null` heißt „Summe“ und ist die Vorgabe.
    pub seq_ziel: Option<u8>,

    /// Booth-Pegel in Dezibel, −60…0.
    ///
    /// Der Monitorausgang für die Kabine, unabhängig vom Summenregler.
    pub booth_pegel_db: f32,

    /// Der Effekt-Send je Kanal, 0…1.
    ///
    /// Wie viel dieser Kanal in den einen Slot am Master schickt, post-Fader und
    /// post-Crossfader abgegriffen.
    ///
    /// Steht hier und nicht im Statusbericht, aus demselben Grund wie
    /// [`Mischung::deck_trim_db`]: Die Mischung ist der Spiegel des Mixer-Zustands, und
    /// eine zweite Kopie neben `decks[]` wäre die zweite Wahrheit.
    pub deck_send: [f32; MAX_KANAELE],

    /// Der Send je Sequenzer-Stimme in das eine Effektpaar der Stimmen, 0…1.
    ///
    /// Vorgabe 0 — und damit wird das Paar übersprungen. Das ist die Umkehrung von
    /// [`Mischung::deck_send`] (Vorgabe 1,0).
    #[serde(serialize_with = "serialize_array")]
    pub seq_stimme_send: [f32; crate::audio::MAX_STIMMEN],
    /// Welcher Effekt im Stimmen-Paar steckt.
    pub seq_fx_typ: EffektWahl,
    /// Echo: Verzögerung in Beats des Sequenzer-Tempos. Beim Hall
    /// unbenutzt.
    ///
    /// In Beats und nicht in Sekunden, weil der Sequenzer sein eigenes Tempo hat und
    /// die Zeit ihm folgen muss — wie beim Kanal-Insert, nur ist die Uhr hier
    /// eindeutig.
    pub seq_fx_beats: f64,
    /// Echo: Nachhallzeit in Sekunden. Hall: Raumgrösse 0…1.
    pub seq_fx_laenge: f32,
    /// Wie stark die Höhen im Stimmen-Effekt verschwinden, 0…1.
    pub seq_fx_daempfung: f32,
    /// Rechenqualitaet der Master-Farbmodi.
    pub master_qualitaet: crate::audio::master::Masterqualitaet,
    /// Die Tonhöhe des Clips je Sequenzer-Stimme, in Halbtönen, −24…+24.
    ///
    /// Hier und nicht neben den Clipnamen: Die Zahl gehört der Stimme wie ihr Pegel und
    /// ihr Send, und die Mischung ist der Spiegel dafür.
    #[serde(serialize_with = "serialize_array")]
    pub seq_clip_tonhoehe: [f32; crate::audio::MAX_STIMMEN],
    /// Bedienwuensche, kanonisch unter dem Mischungsschloss.
    pub deck_inhalt: [Deckinhalt; MAX_KANAELE],
    pub mono_vorschau: bool,
    pub mithoeren: super::state::Mithoerwunsch,
    /// „Satt“: der Bass beim leisen Hören des Studios.
    pub satt: bool,
}

impl Default for Mischung {
    fn default() -> Self {
        Self {
            aktive_kanaele: crate::deck::VORGABE_KANAELE as u8,
            // Kanal 0 auf A, Kanal 1 auf B, alles Weitere durch.
            xfade_seite: std::array::from_fn(|i| match i {
                0 => XfadeSeite::A,
                1 => XfadeSeite::B,
                _ => XfadeSeite::Durch,
            }),
            deck_gain_db: [crate::audio::DECK_START_GAIN_DB; MAX_KANAELE],
            // Null Dezibel ist der Faktor 1,0 — und mit 1,0 startet der Mixer seine
            // Trim-Glätter.
            deck_trim_db: [0.0; MAX_KANAELE],
            // 0,5 ist die neutrale Knopfstellung: `knopf_zu_gain(0.5, _)` ergibt
            // 1,0, und mit 1,0 startet der Mixer seine EQ-Glätter.
            eq: [[0.5; 3]; MAX_KANAELE],
            isolator: [true; MAX_KANAELE],
            // Die beiden Grenzen der Kennlinie.
            boost_db: [crate::audio::dsp::MAX_BOOST_DB; MAX_KANAELE],
            cut_db: [crate::audio::dsp::MIN_EQ_DB; MAX_KANAELE],
            // Die Weiche — aus denselben Konstanten wie die Kennlinie eine Zeile darüber, und
            // aus demselben Grund: Zwei Stellen mit derselben Zahl laufen sonst auseinander.
            eq_trennung: [[
                crate::audio::dsp::TRENNUNG_1_HZ,
                crate::audio::dsp::TRENNUNG_2_HZ,
            ]; MAX_KANAELE],
            filter: [0.0; MAX_KANAELE],
            guete: [crate::audio::dsp::Q_NEUTRAL; MAX_KANAELE],
            // Der Sweep ist die Vorgabe.
            filter_typ: [Filterwahl::Sweep; MAX_KANAELE],
            crossfader: 0.0,
            kurve: Kurvenwahl::Mix,
            // `None`, nicht `Some(0.0)`: Der Fader startet auf der Raste `mix`, nicht am
            // unteren Ende der Strecke.
            kurve_wert: None,
            cut_in: [0.0, 0.0],
            hamster: false,
            kurve_bild: crate::audio::dsp::bild(crate::audio::dsp::Form::fest(
                crate::audio::dsp::Kurve::Mix,
            )),
            master_gain_db: 0.0,
            test_hz: crate::audio::TESTTON_START_HZ,
            test_gain_db: crate::audio::TESTTON_START_GAIN_DB,
            seq_gain_db: crate::audio::SEQ_START_GAIN_DB,
            // Null Dezibel ist der Faktor 1,0 — und mit 1,0 startet der
            // Sequenzer seine vier Glätter.
            seq_stimme_gain_db: [0.0; crate::audio::MAX_STIMMEN],
            // Kein Kanal auf dem Kopfhörer, bis jemand drückt.
            pfl: [false; MAX_KANAELE],
            // Dieselben Konstanten, mit denen der Mixer seine zwei
            // Cue-Glätter startet. Zwei Stellen mit derselben Zahl laufen
            // sonst auseinander — dasselbe Argument wie beim Kanalfader.
            cue_mix: crate::audio::CUE_MIX_START,
            cue_pegel_db: crate::audio::CUE_PEGEL_START_DB,
            // Und dieselbe Konstante für den Booth — 0 dB, offen.
            booth_pegel_db: crate::audio::BOOTH_PEGEL_START_DB,
            // Alle Sends offen — dieselbe 1,0, mit der der Mixer seine `deck_send`-Glätter
            // startet. Zwei Stellen mit derselben Zahl laufen sonst auseinander.
            deck_send: [1.0; MAX_KANAELE],
            // Aus.
            tempo_bpm: 0.0,
            // 0,5 ist die neutrale Knopfstellung: `knopf_zu_gain(0.5, _)` ergibt 1,0, und mit
            // 1,0 startet die Master-Kette ihre drei Glätter.
            master_eq: [0.5; 3],
            master_isolator: true,
            // Null ist die Totzone: Dort gibt der Sweep sein Signal bitgleich durch.
            master_filter: 0.0,
            master_guete: crate::audio::dsp::Q_NEUTRAL,
            master_filter_typ: Filterwahl::Sweep,
            // Aus, wie an Club-Mixern ab Werk.
            limiter: 0,
            master_modus: crate::audio::master::Mastermodus::Transparent,
            master_drive_db: 0.0,
            master_qualitaet: crate::audio::master::Masterqualitaet::Standard,
            // Der Kanalzug je Stimme steht neutral und wird umgangen: 0,5 ergibt ueber
            // `knopf_zu_gain` exakt 1,0, und die Filterstellung 0 liegt in der Totzone.
            seq_stimme_eq: [[0.5; 3]; crate::audio::MAX_STIMMEN],
            seq_stimme_isolator: [true; crate::audio::MAX_STIMMEN],
            seq_stimme_filter: [0.0; crate::audio::MAX_STIMMEN],
            seq_stimme_guete: [crate::audio::dsp::Q_NEUTRAL; crate::audio::MAX_STIMMEN],
            seq_stimme_filter_typ: [Filterwahl::Sweep; crate::audio::MAX_STIMMEN],
            seq_ziel: None,
            // Alle Sends zu — und damit wird das Paar uebersprungen. Anders als `deck_send`
            // mit seiner 1,0.
            seq_stimme_send: [0.0; crate::audio::MAX_STIMMEN],
            // Dieselben Startwerte wie am Master-Slot und am Kanal-Insert.
            // Drei Stellen mit denselben Zahlen sind zwei zu viel — sie
            // stehen hier trotzdem einzeln, weil `EffektBericht::default`
            // fuer den Master gilt und ein `..Default::default()` daraus
            // ein Feld unterschlagen wuerde, das spaeter dazukommt.
            seq_fx_typ: EffektWahl::Echo,
            seq_fx_beats: 0.5,
            seq_fx_laenge: 2.0,
            seq_fx_daempfung: 0.5,
            seq_clip_tonhoehe: [0.0; crate::audio::MAX_STIMMEN],
            deck_inhalt: [Deckinhalt::Track; MAX_KANAELE],
            mono_vorschau: false,
            mithoeren: super::state::Mithoerwunsch::default(),
            satt: false,
        }
    }
}

/// Der Abspielkopf des Schnitts im Statusbericht. Steht nur im Bericht, solange
/// eine Fläche geladen ist.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchnittStatus {
    /// Einreihung, tatsächliche Blockanwendung und gelesene PCM-Epoche bleiben getrennt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annahme: Option<SchnittAnnahme>,
    #[serde(skip_serializing_if = "u64_ist_null")]
    pub befehl_nummer: u64,
    #[serde(skip_serializing_if = "u32_ist_null")]
    pub pcm_epoche: u32,
    pub laeuft: bool,
    /// Wo der Kopf steht, in Ausgabe-Frames …
    pub frame: u64,
    /// … und dasselbe in Takten der Fläche.
    pub takt: f64,
    /// Wie lang die Fläche ist, in Frames.
    pub frames: u64,
    /// Steigt das im Lauf, kommt der Renderer nicht hinterher.
    pub unterlauf: u64,
    /// Der kleinste Vorrat an fertigen Blöcken, den der Abspielkopf vorfand. `null`,
    /// solange die Fläche nicht spielt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vorrat_min: Option<u32>,
    pub epoche: u32,
    /// Die Schleife in Takten, oder `null`, wenn keine gesetzt ist.
    ///
    /// Das Feld heisst auf der Leitung `loop` — das ist das übliche Wort; `schleife`
    /// hiesse es nur hier. In Rust geht `loop` nicht als Bezeichner, deshalb der
    /// Umbenenner.
    #[serde(rename = "loop")]
    pub schleife: Option<SchnittSchleife>,
    /// Wer den Pegel jeder Spur mit Pegelfahrt schreibt, und was klingt: je Spur der Istwert (der Faktor, mit dem
    /// gerade multipliziert wird), der Sollwert des Schreibers und der Schreiber — genau einer: `"fahrt"` oder
    /// `"hand"`. Gerechnet an der Stelle des Kopfes (`frame`) mit derselben Funktion wie Bounce und Abspielkopf
    /// (`schnitt::Pegelbahn::wirksam`): Der Bericht zeigt, was klingt, nicht, was die Oberfläche wünscht.
    #[serde(skip_serializing_if = "SchnittSpurStaende::ist_leer")]
    pub spuren: SchnittSpurStaende,
    /// Die Kausalkette der Änderungen, flach: Ihre Felder stehen neben den obigen.
    /// `None` heisst: nicht berichtet (nur in Tests).
    #[serde(flatten)]
    pub kette: Option<SchnittKausalkette>,
}

/// Exakter angenommener Schnittauftrag; keine Aussage über bereits abgegebene Samples.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchnittAnnahme {
    pub stream_generation: u64,
    pub nummer: u64,
    pub lade_generation: u64,
    pub epoche: u32,
}
impl SchnittAnnahme {
    pub(crate) fn aus(q: crate::audio::SchnittQuittung, lade_generation: u64, epoche: u32) -> Self {
        Self {
            stream_generation: q.stream_generation,
            nummer: q.nummer,
            lade_generation,
            epoche,
        }
    }
    pub(crate) fn pcm_passt(self, stream_generation: u64, nummer: u64, epoche: u32) -> bool {
        self.nummer != 0
            && self.stream_generation == stream_generation
            && self.nummer == nummer
            && epoche != 0
            && self.epoche == epoche
    }
}

/// Der Pegel einer Spur mit Pegelfahrt im Bericht.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchnittSpurStand {
    /// Die Nummer der Spur, ab 0 — der Index in `spuren[]` der Fläche.
    pub spur: u16,
    /// Der Istwert: der Faktor, mit dem die Spur gerade multipliziert wird. Er springt nicht — er gleitet über 960
    /// Frames zum Sollwert, wenn der Schreiber wechselt.
    pub wert: f32,
    /// Der Sollwert des Schreibers: der Wert der Hand in ihrer Strecke, sonst der der Fahrt.
    pub soll: f32,
    /// Wer schreibt: `"fahrt"` oder `"hand"` — genau einer.
    pub schreiber: &'static str,
}

pub const SCHNITT_SPUREN_BERICHT_MAX: usize = 16;

/// Die Spuren mit Pegelfahrt im Bericht: ein festes Feld, damit [`SchnittStatus`] `Copy` bleibt (Konstruktoren und
/// Berichte kopieren es), und auf der Leitung eine Liste ohne die leeren Plätze.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SchnittSpurStaende {
    liste: [Option<SchnittSpurStand>; SCHNITT_SPUREN_BERICHT_MAX],
}

impl SchnittSpurStaende {
    /// Füllt von vorn mit den ersten [`SCHNITT_SPUREN_BERICHT_MAX`] Spuren; was darüber liegt, fällt weg.
    pub fn aus(spuren: impl IntoIterator<Item = SchnittSpurStand>) -> Self {
        let mut s = Self::default();
        for (platz, spur) in s.liste.iter_mut().zip(spuren) {
            *platz = Some(spur);
        }
        s
    }

    /// Ob keine Spur zu nennen ist (dann fehlt das Feld auf der Leitung).
    pub fn ist_leer(&self) -> bool {
        self.liste.iter().all(Option::is_none)
    }

    /// Die genannten Spuren.
    pub fn spuren(&self) -> impl Iterator<Item = &SchnittSpurStand> {
        self.liste.iter().flatten()
    }
}

impl Serialize for SchnittSpurStaende {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.spuren())
    }
}

/// Der Schleifenbereich, wie ihn der Bericht zeigt: in Takten, wie ihn die
/// Oberfläche gesetzt hat. Frames stehen daneben im Feld `frame`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchnittSchleife {
    pub von: f64,
    pub bis: f64,
}

/// Die Kausalkette einer Änderung am Abspielkopf: angefordert → angenommen →
/// vorbereitet → hörbar wirksam, je Stufe eine Zahl, damit „gesendet" nie für
/// „man hört es" steht. Felder ohne Messung fehlen (`None`), es steht keine Null
/// für etwas, das es nicht gibt.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchnittKausalkette {
    pub plan_queue_laenge: u32,
    pub plan_queue_bytes: u64,
    pub plan_queue_spitze: u32,
    pub plan_queue_bytes_spitze: u64,
    pub plaene_ueberholt: u64,
    pub epoche_angefordert: u32,
    pub plan_gueltig_ab: u64,
    pub epoche_vorbereitet: u32,
    pub plan_fertig_bis: u64,
    pub epoche_angewendet: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vorlauf_bloecke: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vorlauf_bloecke_min: Option<f64>,
    /// Angewendet: Änderungen, deren Epoche der Callback einzeln spielte —
    /// beobachtet, nicht abgeleitet.
    pub aenderungen: u64,
    pub aenderungen_angenommen: u64,
    pub aenderungen_zusammengefasst: u64,
    /// Ein Verlust macht die Latenzaussage des Abschnitts ungültig.
    pub aenderungen_verloren: u64,
    /// Die Latenz tatsächlich angewendeter Änderungen je Klasse: obere Grenzen
    /// 25, 50, 100, 150, 200, 250, 400, 800 ms (einschliesslich), das neunte Feld
    /// ist offen nach oben. Kumulativ; Perzentile aus dem Zuwachs.
    pub aenderung_latenz_eimer: [u64; crate::audio::schnitt::LATENZ_EIMER],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aenderung_latenz_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aenderung_latenz_max_ms: Option<f64>,
    pub unterlauf_anfang: u64,
    pub unterlauf_spaet: u64,
}

/// Zustand des Step-Sequenzers.
///
/// Kein `Copy`, weil die Clip-Namen dazugehören: Ein `Vec<Option<String>>` liegt
/// auf dem Heap.
///
/// Jede Liste je Spur ist so lang wie die Spurbreite des Sequenzers: mindestens
/// sechzehn ([`crate::audio::ALT_SPURBREITE`]) und nie weniger als `stimmen`,
/// höchstens [`crate::audio::MAX_STIMMEN`] = 64.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenzerStatus {
    /// Angenommener Modus/Halt und Übergangszeit aus dem Steuerpfad, je Stimme.
    pub spielweisen: Vec<crate::server::state::SeqSpielstand>,
    pub kanalzug: crate::server::state::SeqKanalzug,
    pub clip_ausschnitte: Vec<Option<crate::audio::SampleAusschnitt>>,
    pub laeuft: bool,
    /// Welcher der sechzehn Schritte gerade klingt — für die Laufanzeige.
    pub schritt: u32,
    pub bpm: f64,
    /// Tonhöhe der Bass-Stimme als MIDI-Nummer.
    pub note: u8,
    /// Je Stimme sechzehn Schritte, in der Reihenfolge Kick, Snare, HiHat, Bass.
    pub muster: Vec<[bool; crate::audio::SCHRITTE]>,
    /// Welcher Muster-Platz gerade bearbeitet wird (0–7).
    pub platz: u8,
    /// Welcher Platz gerade klingt. Ohne Kette derselbe wie `platz`.
    pub klingt: u8,
    /// Die Tonhöhe je Schritt im bearbeiteten Platz, als MIDI-Nummer.
    ///
    /// Die Bass-Reihe. Daneben steht `notenStimmen` mit allen vier.
    pub noten: [u8; crate::audio::SCHRITTE],
    /// Die Tonhöhe je Stimme und Schritt.
    ///
    /// Reihenfolge Kick, Snare, HiHat, Bass — dieselbe wie bei `muster` und `velocity`.
    pub noten_stimmen: Vec<[u8; crate::audio::SCHRITTE]>,
    /// Die Notenlänge je Schritt, in Sechzehnteln.
    pub gates: [u8; crate::audio::SCHRITTE],
    /// Die Rampe des bearbeiteten Musters.
    pub automation: AutomationBericht,
    /// Die Anschlagstärke je Stimme und Schritt, 1–127.
    pub velocity: Vec<[u8; crate::audio::SCHRITTE]>,
    /// Wie oft ein Schritt auslöst, je Stimme und Schritt, 1–4.
    ///
    /// Reihenfolge wie bei `muster` und `velocity`.
    pub ratchets: Vec<[u8; crate::audio::SCHRITTE]>,
    /// Die Choke-Gruppe je Stimme, 0–4. 0 heisst: keine Gruppe.
    pub choke: Vec<u8>,
    /// Welcher Klang auf welcher Spur liegt.
    ///
    /// Welche es gibt, steht in [`crate::audio::Klangart`] und nur dort.
    pub klaenge: Vec<&'static str>,
    /// Die Regler je Spur, in der Reihenfolge von `KlangParam::ALLE`. Welche das
    /// sind, steht dort — aus demselben Grund wie eine Zeile weiter oben. Die
    /// Laenge steht ebenfalls nicht hier, sondern an
    /// [`crate::audio::KLANG_PARAM_ZAHL`]; wer einen Regler dazunimmt, aendert die
    /// Konstante und nicht dieses Feld.
    pub klang_werte: Vec<[f32; crate::audio::KLANG_PARAM_ZAHL]>,
    /// Welches Preset auf welcher Spur liegt.
    ///
    /// `null` heisst: von Hand eingestellt. Welche Kennungen es gibt, sagt
    /// `seqPresets`; hier steht keine zweite Liste, aus demselben Grund wie bei
    /// `klaenge` eine Zeile höher.
    pub presets: Vec<Option<&'static str>>,
    /// Welche Stimme in welchem Muster-Platz überhaupt vorkommt.
    ///
    /// Bit `platz * STIMMEN + stimme`. Damit kann die Arrangement-Ansicht
    /// über alle acht Plätze zeigen, wo welche Spur spielt — ohne dass
    /// acht vollständige Muster zehnmal je Sekunde über die Leitung gehen.
    pub belegung: u32,
    /// Welche Stimmen einen Audio-Clip tragen.
    ///
    /// Bit `stimme.index()`. Kommt aus dem Callback — er allein weiss,
    /// was wirklich aufliegt.
    pub clips: u32,
    /// Oberes Wort der internen u64-Maske, additiv.
    pub clips_hoch: u32,
    /// Der Dateiname des Clips je Stimme, oder `null`.
    ///
    /// Nur die Beschriftung. Ob ein Clip klingt, sagt `clips`; hier steht, wie er
    /// heisst.
    pub clip_namen: Vec<Option<String>>,
    /// Welches Kettenglied läuft, und die wievielte Wiederholung.
    /// `null`, wenn keine Kette eingerichtet ist.
    pub glied: Option<u8>,
    pub durchlauf: Option<u8>,

    /// Die Swing-Stellung, 0,5 bis 0,75.
    ///
    /// Die Stellung und nicht der Faktor `2s − 1`, den die Engine daraus
    /// macht: Die Oberfläche zeigt Prozent, und eine zweite Umrechnung in
    /// JavaScript wäre eine zweite Wahrheit über denselben Regler.
    pub swing: f32,
    /// Wie weit der Auslöser je Schritt schleppt, in Millisekunden (0…30).
    pub humanize_ms: f32,
    /// Wie weit die Anschlagstärke je Schritt streut, als Anteil (0…0,5).
    pub humanize_velocity: f32,
    /// 0 heisst: keine Kette.
    ///
    /// Aus dem Callback, wie `glied` und `durchlauf`.
    pub ketten_laenge: u8,
    /// Die Kette Glied für Glied: `[platz, wiederholungen]`, sechzehn Paare.
    ///
    /// Aus dem Spiegel im Steuer-Pfad, wie `muster`, `noten` und
    /// `velocity`. Nur die ersten `kettenLaenge` Paare gelten; die übrigen
    /// stehen da, damit ein Glied, das man anhängt, seinen alten Wert
    /// wiederfindet.
    pub kette: Vec<[u8; 2]>,

    /// Wie viele Stimmen der Sequenzer gerade führt, 1–64.
    ///
    /// Aus dem Callback, wie die Belegung. Die Reihen von `muster`, `velocity`,
    /// `noten`, `ratchets` und `choke` stehen in der Spurbreite da (mindestens
    /// sechzehn, nie weniger als diese Zahl); diese Zahl sagt, wie viele davon gelten.
    pub stimmen: u8,
    /// Welche Stimme in welchem Muster-Platz vorkommt — ein Wort je Platz.
    ///
    /// Bit `stimme` im Wort `platz`. Acht Wörter und nicht ein grösseres, weil acht mal
    /// acht Bit in kein `u32` passen und ein `u64` in JavaScript oberhalb von 2^53
    /// still gerundet würde.
    pub belegung_plaetze: [u32; crate::audio::SLOTS],
    pub belegung_plaetze_hoch: [u32; crate::audio::SLOTS],
}

/// Welche Sequenzer-Stimme gemeint ist.
///
/// Ein Name oder eine Zahl. Die vier gebauten Stimmen heissen auf der Leitung
/// weiter `"kick"`, `"snare"`, `"hihat"` und `"bass"` und bedeuten unveraendert 0
/// bis 3; alles darueber gibt es nur als Zahl `0`…`63`, denn eine freie Stimme hat
/// keinen Namen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stimmwahl(u8);

impl Stimmwahl {
    pub const KICK: Stimmwahl = Stimmwahl(0);
    pub const SNARE: Stimmwahl = Stimmwahl(1);
    pub const HIHAT: Stimmwahl = Stimmwahl(2);
    pub const BASS: Stimmwahl = Stimmwahl(3);

    /// Der Name, unter dem eine Stimme auf der Leitung steht — oder `None`
    /// fuer die freien, die keinen haben.
    fn name(self) -> Option<&'static str> {
        match self.0 {
            0 => Some("kick"),
            1 => Some("snare"),
            2 => Some("hihat"),
            3 => Some("bass"),
            _ => None,
        }
    }

    /// Der Umkehrweg: aus dem Namen die Stimme.
    fn aus_namen(wort: &str) -> Option<Stimmwahl> {
        match wort {
            "kick" => Some(Stimmwahl::KICK),
            "snare" => Some(Stimmwahl::SNARE),
            "hihat" => Some(Stimmwahl::HIHAT),
            "bass" => Some(Stimmwahl::BASS),
            _ => None,
        }
    }
}

impl Serialize for Stimmwahl {
    /// Die vier gebauten gehen als Name hinaus, die freien als Zahl.
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.name() {
            Some(wort) => s.serialize_str(wort),
            None => s.serialize_u8(self.0),
        }
    }
}

impl<'de> Deserialize<'de> for Stimmwahl {
    /// Nimmt `"kick"` genauso an wie `0` — und `4` bis `MAX_STIMMEN - 1` fuer die
    /// freien.
    ///
    /// Ausserhalb wird abgewiesen, nicht geklemmt: Ein still
    /// zurechtgebogener Index liesse den Anrufer glauben, er habe Stimme 9
    /// getroffen. Dieselbe Linie wie ueberall im Steuer-Pfad.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Besuch;
        impl serde::de::Visitor<'_> for Besuch {
            type Value = Stimmwahl;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                write!(
                    f,
                    "eine Stimme: \"kick\", \"snare\", \"hihat\", \"bass\" oder eine Zahl 0 bis {}",
                    crate::audio::MAX_STIMMEN - 1
                )
            }

            fn visit_str<E: serde::de::Error>(self, wort: &str) -> Result<Stimmwahl, E> {
                Stimmwahl::aus_namen(wort)
                    .ok_or_else(|| E::custom(format!("Stimme \"{wort}\" gibt es nicht")))
            }

            fn visit_u64<E: serde::de::Error>(self, n: u64) -> Result<Stimmwahl, E> {
                let max = crate::audio::MAX_STIMMEN as u64;
                if n < max {
                    Ok(Stimmwahl(n as u8))
                } else {
                    Err(E::custom(format!(
                        "Stimme {n} liegt nicht zwischen 0 und {}",
                        max - 1
                    )))
                }
            }

            fn visit_i64<E: serde::de::Error>(self, n: i64) -> Result<Stimmwahl, E> {
                if n < 0 {
                    return Err(E::custom(format!("Stimme {n} ist negativ")));
                }
                self.visit_u64(n as u64)
            }
        }
        d.deserialize_any(Besuch)
    }
}

impl From<crate::audio::Stimme> for Stimmwahl {
    fn from(s: crate::audio::Stimme) -> Self {
        Stimmwahl(s.index() as u8)
    }
}

impl From<Stimmwahl> for crate::audio::Stimme {
    fn from(s: Stimmwahl) -> Self {
        crate::audio::Stimme::von_index(usize::from(s.0))
    }
}

/// Der musikalische Umfang eines gerechneten Beats — der Beleg, an dem die
/// Oberfläche einen Deckplan vorbelegt.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderUmfang {
    /// Frames des musikalischen Teils, ohne Ausklang.
    pub musik_frames: u64,
    /// Die Rate der Datei.
    pub abtastrate: u32,
    /// Musikalische Takte zu vier Vierteln.
    pub takte: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfo {
    /// Ladegeneration; schuetzt tempoaendernde Dialoge vor Trackwechseln.
    pub generation: u64,
    /// Explizite Quelle; Originalanalyse und ihre Konfidenz bleiben erhalten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tempo_quelle: Option<DeckTempo>,
    /// Dateiname ohne Pfad — der Pfad selbst geht die Oberfläche nichts an.
    pub name: String,
    pub dauer_s: f64,
    pub abtastrate: u32,
    pub kanaele: u16,
    pub frames: u64,
    /// Encoder-Delay, am Anfang abgeschnitten. Bei MP3 typisch 576.
    pub enc_delay: u32,
    /// Padding am Ende, ebenfalls abgeschnitten.
    pub enc_padding: u32,
    pub ladedauer_ms: u64,
    /// Belegter Arbeitsspeicher in Mebibyte.
    pub speicher_mib: f32,

    /// Wo die Oberfläche die Wellenform abholt, z. B. `/wellenform/a?v=3`.
    ///
    /// Die Spitzenwerte selbst stehen nicht hier: 100.000 Zahlen als JSON würden
    /// die Oberfläche beim Laden einfrieren lassen. Hier steht nur die Adresse der
    /// Binärdatei.
    pub wellenform_url: String,
    pub wellenform_stride: u32,
    pub wellenform_buckets: u32,
    pub wellenform_ms: u64,

    /// Tempo und Beatgrid, sofern sich eins finden liess.
    ///
    /// `None` ist ein gültiges Ergebnis, kein Fehler: nicht jede Aufnahme hat
    /// einen durchgehenden Puls. Eine erfundene Zahl wäre schlimmer als keine.
    pub analyse: Option<AnalyseInfo>,

    /// Wie viele Sekunden vom Anfang Tempo, Beatgrid und Tonart gesehen haben —
    /// sonst nicht da.
    ///
    /// Die Analyse beim Laden liest ein begrenztes Fenster ab Frame null (90 s, bei
    /// hohen Abtastraten weniger). War die Datei kürzer als dieses Fenster, hat die
    /// Analyse alles gesehen, und hier steht nichts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analyse_fenster_s: Option<u32>,

    /// Warum dieser Track ein Teilergebnis ist — sonst nicht da.
    ///
    /// Ein fertiger Satz und kein Code: Er entsteht im Decoder, der als
    /// einziger weiss, was er gesehen hat, und die Oberfläche soll ihn
    /// zeigen, nicht deuten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dekodier_hinweis: Option<String>,
}

/// Tempo, Beatgrid und Tonart eines Tracks.
///
/// Alle Zeiten in Sekunden als `f64`. Beat-Positionen als ganze Samples
/// aufzuaddieren summiert den Rundungsfehler: bei 128 BPM fehlen nach sechs Minuten
/// 15 ms, und der Mix läuft hörbar auseinander.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyseInfo {
    /// Das erkannte Tempo, ungefaltet.
    pub bpm: f64,
    /// Dasselbe Tempo in den Bereich [78, 156) geklappt.
    pub bpm_gefaltet: f64,
    /// Zeitpunkt des Beats mit Index 0.
    pub anchor_s: f64,
    /// Abstand zweier Beats.
    pub interval_s: f64,
    pub beats_per_bar: u8,
    pub downbeat_index: i32,
    /// Halbes und doppeltes Tempo — für den Umschaltknopf, ohne neu zu rechnen.
    pub oktav_kandidaten: [f64; 2],
    /// Streuung der Restfehler in Millisekunden.
    pub residuen_ms: f64,
    pub beats: usize,
    /// Das Tempo schwankt — ein konstantes Grid passt nur ungefähr.
    pub nicht_konstant: bool,
    /// Der Beweis für einen Takt, 0…1 — der Vorsprung des Gipfels vor dem besten
    /// fremden Abstand. Ab 0,12 gilt ein Tempo als belegt.
    pub staerke: f64,
    /// Die Oktave ist zweifelhaft: Rohschätzung und Grid liegen um einen
    /// Oktavfaktor auseinander.
    pub oktav_verdacht: bool,
    /// Die Tonart, oder `null`. Siehe [`TonartInfo`].
    pub tonart: Option<TonartInfo>,
    pub dauer_ms: u64,
}

/// Die erkannte Tonart eines Tracks.
///
/// `null` statt einer geratenen Tonart: Perkussion, Sprache und Geräusch haben
/// keine, und eine erfundene Angabe wäre schlimmer als gar keine.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TonartInfo {
    /// Der übliche Name, etwa `Am` oder `F`.
    pub name: String,
    /// Die Camelot-Notation, etwa `8A`. Benachbarte Zahlen und der Wechsel zwischen A
    /// und B bei gleicher Zahl klingen zusammen.
    pub camelot: String,
    /// Die Tonika als Halbtonklasse, C = 0.
    pub tonika: u8,
    /// `true` für Dur, `false` für Moll.
    pub dur: bool,
    /// Wie gut das Tonprofil passte, 0…1.
    pub korrelation: f64,
    /// Stimmungsversatz in Cent, −33 bis +33.
    pub stimmung_cent: f64,
}

impl From<crate::analyze::Tonart> for TonartInfo {
    fn from(t: crate::analyze::Tonart) -> Self {
        Self {
            name: t.name(),
            camelot: t.camelot(),
            tonika: t.tonika,
            dur: t.geschlecht == crate::analyze::Tongeschlecht::Dur,
            korrelation: t.korrelation,
            stimmung_cent: t.stimmung_cent,
        }
    }
}

impl From<crate::analyze::Analyse> for AnalyseInfo {
    fn from(a: crate::analyze::Analyse) -> Self {
        Self {
            bpm: a.grid.bpm(),
            bpm_gefaltet: a.bpm_gefaltet,
            anchor_s: a.grid.anchor_s,
            interval_s: a.grid.interval_s,
            beats_per_bar: a.grid.beats_per_bar,
            downbeat_index: a.grid.downbeat_index,
            oktav_kandidaten: a.oktav_kandidaten,
            residuen_ms: a.residuen_ms,
            beats: a.beats,
            nicht_konstant: a.nicht_konstant,
            staerke: a.staerke,
            oktav_verdacht: a.oktav_verdacht,
            tonart: a.tonart.map(Into::into),
            dauer_ms: a.dauer_ms,
        }
    }
}

/// Ein gespeichertes Muster.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GespeichertesMuster {
    #[serde(default)]
    pub kanalzug: Option<crate::server::state::SeqKanalzug>,
    #[serde(default)]
    pub groove: Option<crate::server::state::Groove>,
    /// Die stabile Kennung des Musters.
    ///
    /// Sie gehört dem Muster, nicht seinem Namen: Wer umbenennt, behält sie,
    /// und wer unter demselben Namen überschreibt, behält sie auch. Nur so
    /// darf etwas anderes auf ein Muster verweisen — eine Pattern-Kette
    /// über Namen bräche, sobald jemand umbenennt.
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub bpm: f64,
    pub note: u8,
    /// Lautstärke des Sequenzers, in Dezibel.
    ///
    /// `serde(default)` mit dem Startwert: Ältere Dateien tragen das Feld
    /// nicht, und ein fehlender Wert soll nicht die ganze Datei verwerfen.
    #[serde(default = "seq_gain_vorgabe")]
    pub gain_db: f32,
    pub muster: Vec<Vec<bool>>,
    #[serde(default)]
    pub clip_pfade: Vec<Option<String>>,
    #[serde(default)]
    pub clip_ausschnitte: Vec<Option<crate::audio::SampleAusschnitt>>,

    // ── Was ein Muster sonst noch ausmacht
    //
    // Ohne diese Felder käme ein Muster mit unterschiedlichen Tonhöhen, Notenlängen
    // und Anschlagstärken und einer Rampe beim Laden als flaches Gitter zurück.
    //
    // Alle vier mit `serde(default)`: Eine ältere Datei trägt sie nicht und soll
    // deshalb nicht verworfen werden.
    /// Tonhöhe je Schritt, als MIDI-Nummer. Gilt für die Bass-Stimme.
    #[serde(default)]
    pub noten: Vec<u8>,
    /// Tonhöhe je Stimme und Schritt.
    ///
    /// `serde(default)` wie die vier darüber.
    #[serde(default)]
    pub noten_stimmen: Vec<Vec<u8>>,
    /// Notenlänge je Schritt, in Sechzehnteln (1–16).
    #[serde(default)]
    pub gates: Vec<u8>,
    /// Anschlagstärke je Stimme und Schritt, 1–127.
    #[serde(default)]
    pub velocity: Vec<Vec<u8>>,
    /// Wie oft ein Schritt auslöst, je Stimme und Schritt, 1–4.
    ///
    /// `serde(default)` wie die Felder darüber.
    #[serde(default)]
    pub ratchet: Vec<Vec<u8>>,
    /// Die Choke-Gruppe je Stimme, 0–4. Leer heisst: keine.
    #[serde(default)]
    pub choke: Vec<u8>,
    /// Welcher Klang auf welcher Spur liegt.
    ///
    /// Namen und keine Zahlen: Eine Datei bleibt lesbar, und ein Einschub in der Mitte
    /// der Aufzaehlung deutet keine alte Datei um. Leer heisst die Vorgabe.
    #[serde(default)]
    pub klaenge: Vec<String>,
    /// Die Regler je Spur, eine Zeile je Spur.
    ///
    /// Leer heisst die Vorgabe.
    #[serde(default)]
    pub klang_werte: Vec<Vec<f32>>,
    /// Welches Preset auf welcher Spur liegt, je Spur eine Kennung oder `null`.
    ///
    /// Nur die Beschriftung. Was wirklich klingt, steht vollstaendig in `klaenge`
    /// und `klang_werte`.
    #[serde(default)]
    pub preset_ids: Vec<Option<String>>,
    /// Wie viele Stimmen das Muster braucht, 1–64.
    ///
    /// `serde(default)` mit vier. Die Reihen darüber sind `Vec` und deshalb ohnehin
    /// so lang, wie sie sind — eine kürzere Reihe aus einer älteren Datei ist kein
    /// Fehler.
    #[serde(default = "seq_stimmen_vorgabe")]
    pub stimmen: u8,
    /// Die Zwei-Punkt-Rampe des Musters.
    #[serde(default)]
    pub automation: AutomationBericht,
    /// Der Kanalzug je Stimme: drei Reglerstellungen 0…1.
    ///
    /// `serde(default)` wie die Felder darueber. Eine kuerzere Reihe ist kein Fehler.
    #[serde(default)]
    pub stimmen_eq: Vec<Vec<f32>>,
    /// Ob der Zug einer Stimme die Isolator-Kurve faehrt.
    #[serde(default)]
    pub stimmen_isolator: Vec<bool>,
    /// Filterstellung je Stimme, −1…+1. Leer heisst: neutral.
    #[serde(default)]
    pub stimmen_filter: Vec<f32>,
    /// Guete des Filters je Stimme. Leer heisst: [`crate::audio::dsp::Q_NEUTRAL`].
    #[serde(default)]
    pub stimmen_guete: Vec<f32>,
    /// Filterart je Stimme. Leer heisst: `sweep`.
    #[serde(default)]
    pub stimmen_filter_typ: Vec<Filterwahl>,
}

/// Was ein fehlendes `umgangen` bei `setKanalEffekt` bedeutet: umgangen.
///
/// Die Vorgabe steht auf der sicheren Seite. Ein Client, der das Feld
/// vergisst, schaltet keinen Effekt ein, den niemand bestellt hat.
fn wahr() -> bool {
    true
}

/// Wie viele Stimmen eine Musterdatei ohne das Feld meint.
fn seq_stimmen_vorgabe() -> u8 {
    crate::audio::VORGABE_STIMMEN as u8
}

/// Der Wert, mit dem der Mixer den Sequenzer startet.
fn seq_gain_vorgabe() -> f32 {
    crate::audio::SEQ_START_GAIN_DB
}

/// Engine → Oberfläche.
///
/// Ein `Box` darum würde eine Allokation je Bericht bringen, ohne etwas zu
/// gewinnen: Das Ereignis entsteht, wird sofort serialisiert und ist danach weg.
/// Zehn dieser Werte pro Sekunde auf dem Stack sind kein Thema, eine Allokation je
/// Bericht wäre der schlechtere Tausch.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittClip {
    /// Clip stumm; der gespeicherte Pegel bleibt getrennt erhalten.
    #[serde(default)]
    pub stumm: bool,
    /// Die Quelldatei, absolut.
    pub pfad: String,
    /// Wann er klingt, in Takten ab Flächenbeginn.
    pub start_takt: f64,
    /// Wie lang er klingt, in Takten.
    pub laenge_takte: f64,
    /// Wo im Quellmaterial er beginnt, in Sekunden.
    #[serde(default)]
    pub quelle_start_s: f64,
    /// Pegel, linear. Fehlt er, gilt 1,0 — unverändert.
    #[serde(default = "pegel_eins")]
    pub gain: f32,
    /// Auf welcher Spur er liegt — der Index in `spuren`.
    ///
    /// Fehlt er, gilt 0. Zeigt er über die Liste hinaus, gibt es für ihn keine
    /// Spurstufe; er klingt dann unverändert.
    #[serde(default)]
    pub spur: usize,
    /// Die Einblende an seiner linken Kante, in Takten.
    ///
    /// Takte und nicht Sekunden: Die Fläche misst in Takten, und eine Blende soll beim
    /// Tempowechsel musikalisch bleiben. Fehlt das Feld, gilt 0 — und 0 heisst nicht
    /// „hart".
    #[serde(default)]
    pub einblend_takte: f64,
    /// Dasselbe an der rechten Kante.
    #[serde(default)]
    pub ausblend_takte: f64,
    /// Die Kurvenform der linken Kante — fehlend oder `null` heisst automatisch.
    ///
    /// Und automatisch heisst nicht „linear", sondern hängt von der Art der
    /// Kante ab: linear an der freien, equal power an der überlappten. Ein
    /// Vorgabewert `linear` liesse jeden Auftrag ohne dieses Feld an seinen
    /// Überlappungen still um 3 dB einbrechen.
    #[serde(default)]
    pub einblend_kurve: Option<crate::schnitt::Kurve>,
    /// Dasselbe an der rechten Kante.
    #[serde(default)]
    pub ausblend_kurve: Option<crate::schnitt::Kurve>,
    /// Der Tempo-Angleich dieses Clips: das Verhältnis von Ausgabelänge zu
    /// Quelllänge, `clip_bpm / projekt_bpm`.
    ///
    /// Eine Zahl und kein `warp: true`: Ein Wahrheitswert allein sagt der Engine nicht,
    /// wie weit. Sie müsste das Tempo des Clips selbst suchen, und das steht nur in der
    /// Bibliothek — der Bounce wäre damit von ihr abhängig und `schnitt::Auftrag` keine
    /// reine Rechnung mehr.
    #[serde(default = "dehnung_eins")]
    pub dehnung: f64,
    /// Lokale sichtbare Anker und erhaltener vollständiger Kontext.
    #[serde(default)]
    pub warp_marker: Vec<crate::schnitt_warp::LokalerMarker>,
    #[serde(default)]
    pub warp_kontext: Option<crate::schnitt_warp::WarpKontext>,
    /// Phasenumkehr dieses Clips. Fehlt das Feld, gilt `false`.
    ///
    /// Ein Wahrheitswert und kein negativer `gain`: Der Pegel ist eine Grösse, die
    /// Polarität ein Schalter, und beide getrennt zu schicken erspart der Oberfläche
    /// jede Vorzeichenakrobatik.
    #[serde(default)]
    pub polaritaet: bool,
    /// Zeitlage dieses Clips in Millisekunden. Positiv heisst später; fehlt das
    /// Feld, gilt 0,0.
    ///
    /// Verschoben wird der Inhalt im Clipfenster, nicht das Fenster: Der Clip
    /// behält seinen Platz auf der Fläche und seine Hüllkurve, und nur der Lesestart in
    /// der Quelle wandert (`projekt::pegel::quellstart_mit_versatz`).
    #[serde(default)]
    pub versatz_ms: f64,
    /// Die Tonhöhen-Absicht dieses Clips in Halbtönen — und zugleich der Schalter
    /// der Nahtableitung.
    ///
    /// Die Engine klingt dieses Feld nicht: Eine Tonhöhe klingt erst, wenn
    /// `tonhoeheRendern` sie in eine Datei gebacken hat. Sie liest es nur, um zu
    /// entscheiden, ob die Naht zu ihrem Nachbarn neutral ist.
    #[serde(default)]
    pub tonhoehe_halbtoene: Option<f64>,
    /// Wie die Tonhöhe entsteht: `"geschwindigkeit"` (die Vorgabe) oder `"dauer"` — das
    /// Vokabular der Oberfläche (`tonhoeheModus`). Nur gelesen, wo `tonhoeheHalbtoene`
    /// steht. Der Typ ist [`crate::schnitt::TonhoeheModus`] selbst und kein
    /// Zwilling: Ein unbekannter Name wird abgewiesen, nicht still zur Vorgabe.
    #[serde(default)]
    pub tonhoehe_modus: Option<crate::schnitt::TonhoeheModus>,
}

/// Die Vorgabe der Dehnung: 1,0 heißt „nicht dehnen".
fn dehnung_eins() -> f64 {
    1.0
}

fn pegel_eins() -> f32 {
    1.0
}

/// Welcher Ausschnitt der Fläche exportiert wird.
///
/// Zwei Takte und kein Modus.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittBereich {
    pub von_takt: f64,
    pub bis_takt: f64,
}

/// Eine Marke der Fläche — für das Cue-Sheet.
///
/// Dieselben zwei Felder wie im Modell der Oberfläche
/// (`schnitt-modell.js`, `marken: [{takt, name}]`). Der Name darf leer
/// sein; `schnitt::cue_wort` macht daraus „Ohne Namen".
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittMarke {
    pub takt: f64,
    #[serde(default)]
    pub name: String,
}

/// Eine Datei, die ein Export geschrieben hat.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchnittDatei {
    /// Vollständige Dekodierprobe vor Veröffentlichung, kein Lautheitsziel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpruefung: Option<crate::schnitt::endpruefung::Endpruefung>,
    pub pfad: String,
    /// Welche Spur — `null` beim Gesamtmix und beim Cue-Sheet, sonst der
    /// Spurindex (0-basiert, wie `SchnittClip::spur`).
    pub spur: Option<u8>,
    /// 0 beim Cue-Sheet — es ist kein Ton.
    pub dauer_s: f64,
    /// Die Spitze dieser Datei in dBFS. Über 0 heisst übersteuert.
    ///
    /// Boden bei −120.
    pub spitze_dbfs: f32,

    // ── Was wirklich in der Datei steht
    //
    // Alle fünf fehlen beim Cue-Sheet — es ist kein Ton.
    /// Das Zahlenformat der Datei: `"float32"`, `"int24"` oder `"int16"`.
    /// Ein FLAC-Export steht immer auf `"int24"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<&'static str>,
    /// Immer 0 bei `float32` — dort wird nie begrenzt, und die Datei trägt jeden
    /// Überpegel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub begrenzte_frames: Option<u64>,
    /// Die Spitze am Formatübergang in dBFS: nach der Ratenwandlung, vor
    /// Dither, Runden und Begrenzen. Boden bei −120 wie `spitze_dbfs`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spitze_vor_begrenzung_dbfs: Option<f32>,
    /// Der größte Betrag eines Samples in der Datei, in dBFS. Bei einer
    /// Ganzzahl liegt er nie über 0; bei `float32` kann er es.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spitze_final_dbfs: Option<f32>,
    /// Der True-Peak der Datei in dBTP (vierfach überabgetastet, ITU-R
    /// BS.1770-5). Er kann auch bei einer Spitze unter 0 dBFS darüber liegen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub true_peak_final_dbtp: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render_herkunft: Option<crate::ressourcen::renderherkunft::Renderherkunft>,

    // ── Der Beleg von der Platte
    //
    // Die Felder darüber sagen, was die Rechnung geschrieben haben will; `beleg` sagt,
    // was nach dem Veröffentlichen wirklich auf der Platte liegt — Bytes aus den
    // Metadaten, Frames, Rate, Kanäle und Bits aus dem Kopf der Datei, neu gelesen.
    /// Was die Engine nach dem Schreiben von der Datei gelesen hat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beleg: Option<Dateibeleg>,
    /// Warum es keinen Beleg gibt — ein ganzer Satz statt eines stillen Fehlens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beleg_fehler: Option<String>,
    /// Bestaetigter Eintrag unter genau diesem Pfad, nach dem Rendern gelesen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bibliothek: Option<bool>,
}

/// Was die Engine nach dem Schreiben von der Platte über eine Exportdatei liest.
///
/// Gelesen, nicht gerechnet. `bytes` kommt aus den Metadaten der fertigen Datei, `frames`, `abtastrate`,
/// `kanaele` und `bits` aus ihrem Kopf (WAV: `fmt `- und `data`-Block, FLAC: `STREAMINFO`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dateibeleg {
    /// `"wav"`, `"flac"` oder `"cue"`.
    pub art: &'static str,
    /// Grösse der Datei in Bytes.
    pub bytes: u64,
    /// Ton-Frames laut Kopf; beim Cue-Sheet nicht da.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abtastrate: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kanaele: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bits: Option<u16>,
}

/// Der Bereich, mit dem die Engine gerendert hat — in der Zählung des Befehls.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchnittBereichBeleg {
    pub von_takt: f64,
    pub bis_takt: f64,
}

/// Eine Spur der Fläche, so weit der Bounce sie kennt.
///
/// Die zwei Schalter, der Pegel und das Panorama. Name und Farbe sind Ansicht und
/// haben im Auftrag nichts zu suchen — sie wären Felder, die niemand liest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SchnittAktion {
    Play,
    Pause,
    Stop,
    Springen,
    /// Schleife setzen — braucht `von` und `bis` in Takten.
    Loop,
    /// Schleife abschalten.
    #[serde(rename = "loopAus")]
    LoopAus,
    /// Ein Schritt beim Ziehen im Lineal — braucht `takt`. Hörbar, weil
    /// die Engine ein kurzes Fenster ab dort in Schleife legt.
    Scrub,
    #[serde(rename = "scrubAus")]
    ScrubAus,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittSpur {
    /// Der eigene Schalter dieser Spur.
    #[serde(default)]
    pub stumm: bool,
    /// Der Filter über die ganze Fläche. Additiv: mehrere dürfen solo stehen.
    #[serde(default)]
    pub solo: bool,
    /// Der Pegel dieser Spur, in Dezibel. Fehlt er, gilt 0 — und null
    /// Dezibel sind der Faktor 1,0, ändern also nichts.
    ///
    /// Der Bereich ist −60 bis +6 wie in `ui/js/pegel.js`; geklemmt wird in
    /// `schnitt::db_zu_linear_bounce`, nicht hier.
    #[serde(default)]
    pub db: f32,
    /// Wo die Spur im Stereobild steht: −1 links, 0 Mitte, +1 rechts.
    ///
    /// Wer `spuren` mitschickt, mischt über einen Kanalzug.
    ///
    /// Geklemmt wird in `schnitt::pan_gains` und nicht hier — aus demselben Grund
    /// wie bei `db`.
    #[serde(default)]
    pub pan: f32,
    /// Isolator und Filter dieser Spur.
    ///
    /// Fehlt das Feld, gilt die neutrale Kette.
    #[serde(default)]
    pub kette: SchnittKette,
    /// Eingefroren: Die Spur klingt nur über ihren Stem, und der trägt Pegel, Panorama,
    /// Kette und Automation schon. Darum gilt für sie die neutrale Stufe ohne Kette
    /// (`schnitt::spurstufe`) — im Bounce wie im Abspielkopf. Mute und Solo gelten weiter.
    #[serde(default)]
    pub eingefroren: bool,
    /// Die Pegelfahrt dieser Spur: die Punkte der Automationsbahn, die die Fläche im Dokument hat. Die Engine fährt
    /// sie hörbar — im Export, im Stem und im Abspielkopf aus derselben Funktion (`schnitt::Pegelbahn`).
    #[serde(default)]
    pub pegel_bahn: Option<Vec<SchnittBahnPunkt>>,
    /// Die Hand an der Pegelfahrt dieser Spur: eine Strecke, in der die Hand schreibt statt der Fahrt — genau
    /// eine, solange sie greift. Die Engine rechnet eine Priorität (die Hand in ihrer Strecke, sonst die Fahrt; der
    /// Istwert gleitet über 960 Frames) und meldet sie im Statusbericht.
    #[serde(default)]
    pub pegel_hand: Option<SchnittHand>,
}

/// Die Hand an der Pegelfahrt einer Spur, wie sie auf dem Draht steht.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittHand {
    /// Der Wert, den die Hand hält: der lineare Faktor des Spurpegels wie bei der Fahrt. Geklemmt wird in
    /// `schnitt::PegelHand::neu`, nicht hier (eine Skala, eine Klemme).
    pub wert: f64,
    /// Wo die Strecke beginnt, in Takten ab Flächenanfang (derselbe Takt wie `takt` der Fahrt).
    pub von_takt: f64,
    /// Wo sie endet. Fehlt es, hält die Hand noch.
    #[serde(default)]
    pub bis_takt: Option<f64>,
}

/// Ein Punkt der Pegelfahrt einer Spur, wie er auf dem Draht steht.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittBahnPunkt {
    /// Wo, in Takten ab Flächenanfang (derselbe Takt wie `startTakt` der Clips).
    pub takt: f64,
    /// Der lineare Faktor des Spurpegels: 1 ändert nichts, 0 ist Stille. Geklemmt wird in
    /// `schnitt::Pegelbahn::neu`, nicht hier (eine Skala, eine Klemme).
    pub wert: f64,
    #[serde(default)]
    pub kurve: Option<String>,
}

/// Isolator und Filter einer Schnitt-Spur, wie sie auf dem Draht stehen.
///
/// Zwei Untergruppen und keine sechs flachen Felder: `isolator` und
/// `filter` sind zwei Geräte, und ein Leser des Mitschnitts soll sehen,
/// welcher Wert zu welchem gehört. Dieselbe Gliederung hat die Klappe im
/// Spurkopf.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittKette {
    #[serde(default)]
    pub isolator: SchnittIsolator,
    #[serde(default)]
    pub filter: SchnittFilter,
}

/// Eine Spur in `schnittBasisWerte`: nur die Werte, die die Hand eben losgelassen hat.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittBasisSpur {
    pub spur: usize,
    #[serde(default)]
    pub db: Option<f32>,
    #[serde(default)]
    pub pan: Option<f32>,
    #[serde(default)]
    pub kette: Option<SchnittKette>,
}

/// Die drei Bandregler einer Spur, 0…1 — 0,5 ist neutral.
///
/// Dieselbe Skala und dieselbe Kennlinie wie `seqStimmeEq`: Isolator-Modus, unten
/// das echte Kill bei exakt null, oben linear in Dezibel bis +6. Die Rechnung steht
/// im Projekt genau einmal (`dsp::knopf_zu_gain`).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittIsolator {
    #[serde(default = "mitte")]
    pub tief: f32,
    #[serde(default = "mitte")]
    pub mitte: f32,
    #[serde(default = "mitte")]
    pub hoch: f32,
}

/// Die Mittelstellung eines Bandreglers. `serde` braucht dafür eine
/// Funktion; `f32::default()` wäre 0,0 und damit ein Kill.
fn mitte() -> f32 {
    0.5
}

impl Default for SchnittIsolator {
    fn default() -> Self {
        Self {
            tief: 0.5,
            mitte: 0.5,
            hoch: 0.5,
        }
    }
}

/// Der eine Filterregler einer Spur — Art, Stellung und Güte.
///
/// Dieselben drei Werte wie am Deck und an der Sequenzer-Stimme, und dieselbe
/// Vorgabe: `sweep` in der Mitte tut nichts.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchnittFilter {
    #[serde(default)]
    pub art: Filterwahl,
    /// −1 (Tiefpass zu) über 0 (neutral) bis +1 (Hochpass zu).
    #[serde(default)]
    pub wert: f32,
    /// Die Güte, `Q_MIN`…`Q_MAX`. Geklemmt wird in `schnitt_kette`,
    /// nicht hier — dieselbe Begründung wie bei `db` und `pan`.
    #[serde(default = "guete_neutral")]
    pub resonanz: f32,
}

/// Die neutrale Güte (Butterworth).
fn guete_neutral() -> f32 {
    crate::audio::dsp::Q_NEUTRAL
}

impl Default for SchnittFilter {
    fn default() -> Self {
        Self {
            art: Filterwahl::Sweep,
            wert: 0.0,
            resonanz: crate::audio::dsp::Q_NEUTRAL,
        }
    }
}

impl From<SchnittKette> for crate::schnitt_kette::Kette {
    fn from(k: SchnittKette) -> Self {
        Self {
            baender: [k.isolator.tief, k.isolator.mitte, k.isolator.hoch],
            filter_art: k.filter.art.into(),
            filter: k.filter.wert,
            resonanz: k.filter.resonanz,
        }
    }
}

/// Ohne Angabe: alles heraus, was keine Datei mehr hat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BibliothekAufraeumen {
    #[default]
    Alle,
    /// Nur Titel, an denen nichts Eigenes hängt.
    OhneAngaben,
    /// Nichts wegnehmen, nur nachsehen. Antwort: [`Event::LibAufraeumen`].
    Zaehlen,
    /// Zurück mit dem, was frühere Aufräumen genommen haben.
    Zurueckholen,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    /// Lesende Wiederherstellung; innere Ereignisse sind keine Befehlsquittungen.
    Kontext { id: u32, ereignisse: Vec<Event> },
    /// Die Pegel der Mixerseite: Spitzen linear (1,0 = 0 dBFS) mit rund 140 ms Rückfall, `stimmen` in der Stimmenfolge
    /// des Sequenzers. `duck` ist die Kurvenhöhe des Pumpens, `weich` die des Weichens, beide 0 offen bis 1 und mit nur
    /// rund 31 ms Rückfall; die Absenkung in dB folgt erst aus der gestellten Tiefe. `master` ist die Spitze der Summe
    /// am Ausgang, mit demselben Rückfall wie die Spuren.
    SeqPegel {
        id: u32,
        seq_deck: Option<DeckId>,
        stimmen: Vec<f32>,
        raum: f32,
        delay: f32,
        glanz: f32,
        summe: f32,
        duck: f32,
        weich: f32,
        master: f32,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        gekuerzt: Vec<u8>,
    },
    /// Bestätigte Spurauswahl im Steuerpfad, noch keine Anzeige eines Fensters.
    SeqStimmeGewaehlt {
        id: u32,
        wahl: crate::server::stimmwahl::Wahl,
    },
    VergleichSitzungen {
        id: u32,
        sitzungen: Vec<super::vergleich::Sicht>,
    },
    VergleichSicht {
        id: u32,
        sicht: super::vergleich::Sicht,
    },
    VergleichAnnahme {
        id: u32,
        sitzung: u32,
        auftrag: u64,
        angenommen: bool,
        angewendet: bool,
    },
    VergleichAuftrag {
        sitzung: u32,
        auftrag: super::vergleich::Auftrag,
    },
    SchnittMasterAuftrag {
        id: u32,
        auftrag: crate::audio::masterauftrag::MasterSchnappschuss,
    },
    /// Angenommener Vorhörauftrag; tatsächliche Ausgabe steht in audio.dateivorschau.
    DateivorschauBereit {
        id: u32,
        auftrag_id: crate::projekt::ObjectId,
        name: String,
        frames: u64,
        abtastrate: u32,
        master_auftrag: Option<crate::audio::masterauftrag::MasterSchnappschuss>,
    },
    /// Die Schnittfläche liegt im Abspielkopf.
    SchnittBereit {
        id: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        annahme: Option<SchnittAnnahme>,
        /// Länge der Fläche in Ausgabe-Frames …
        frames: u64,
        /// … in Takten …
        takte: f64,
        /// … und in Sekunden.
        dauer_s: f64,
        /// Wie viele Quelldateien dekodiert im Speicher liegen …
        quellen: usize,
        /// … und wie viele Bytes sie belegen.
        bytes: u64,
    },
    /// Besitzt den Einreihungsbeleg; die Anwendung folgt separat im echten Schnittstatus.
    #[serde(rename = "ok")]
    SchnittAngenommen { id: u32, annahme: SchnittAnnahme },
    /// Die Schnittfläche ist gerendert und liegt als WAV.
    SchnittFertig {
        id: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        master_auftrag: Option<crate::audio::masterauftrag::MasterSchnappschuss>,
        pfad: String,
        dauer_s: f64,
        /// Der höchste Betrag nach dem Master und vor jeder Begrenzung.
        ///
        /// Über 1,0 heisst: Es hat übersteuert. Gemeldet und nicht still normalisiert.
        spitze: f32,
        /// Alle geschriebenen Dateien: der Mix, die Stems, das Cue-Sheet.
        dateien: Vec<SchnittDatei>,
        /// Additiv.
        #[serde(skip_serializing_if = "Option::is_none")]
        ziel: Option<&'static str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        bereich: Option<SchnittBereichBeleg>,
    },

    /// Kommt aus dem Render-Thread (`spawn_blocking`, Analysepfad) über
    /// denselben Rückkanal wie [`Event::LibAnalyseFortschritt`] und mit
    /// demselben `try_send`: Der Kanal fasst acht, und eine Oberfläche,
    /// die gerade nicht liest, darf einen Render nicht anhalten.
    ///
    /// Diese Ereignisse dürfen verlorengehen — was fehlt, ist Anzeige,
    /// nie Arbeit. `schnittFertig` danach geht mit `send().await` heraus
    /// und kann es nicht.
    SchnittFortschritt {
        id: u32,
        /// 0 bis 1, über alle Dateien dieses Exports.
        anteil: f32,
        /// An welcher Spur gerade gerechnet wird — `null` beim Gesamtmix.
        spur: Option<u8>,
        /// Gezählt, nicht geschätzt — `anteil` umfasst auch das Rechnen, diese Zahl nur
        /// das Schreiben.
        frames: u64,
        /// Wie viele es zusammen werden, über alle Dateien dieses Exports.
        frames_gesamt: u64,
    },

    /// Ein Track der Stapelanalyse ist durch.
    ///
    /// Kommt einmal je Track und ein letztes Mal zum Schluss. Nicht am Ende
    /// gesammelt: Ein Lauf über 229 Tracks dauert Minuten, und eine
    /// Oberfläche, die dabei nichts hört, kann „läuft" nicht von „hängt"
    /// unterscheiden.
    LibAnalyseFortschritt {
        id: u32,
        lauf: u64,
        geplant: Option<usize>,
        abgebrochen: bool,
        /// Leer im Schlussereignis.
        pfad: String,
        /// Sein Anzeigename, damit die Oberfläche keinen Pfad zerlegen muss.
        name: String,
        /// Wie viele Tracks durch sind, diesen eingeschlossen.
        fertig: usize,
        gesamt: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        bpm: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        camelot: Option<String>,
        /// Warum dieser Track nichts ergab — fehlende Datei, kaputter
        /// Decoder. Kein Abbruch: Der Stapel geht zum nächsten weiter.
        #[serde(skip_serializing_if = "Option::is_none")]
        fehler: Option<String>,
    },

    /// Antwort auf `titelMarke`: die Marken des Titels, wie sie jetzt in der Bibliothek stehen, nach Stelle geordnet,
    /// und die Decks, auf denen dieser Titel liegt. `marke` ist die gesetzte, benannte oder gelöschte Marke (beim
    /// Löschen trägt sie, was der Rückweg wieder setzt); bei `lesen` fehlt sie. `speicherfehler` nennt ein
    /// gescheitertes Speichern.
    TitelMarken {
        id: u32,
        pfad: String,
        marken: Vec<crate::bibliothek::TitelMarke>,
        decks: Vec<DeckId>,
        #[serde(skip_serializing_if = "Option::is_none")]
        marke: Option<crate::bibliothek::TitelMarke>,
        #[serde(skip_serializing_if = "Option::is_none")]
        speicherfehler: Option<String>,
    },

    /// Ein Ausschnitt der Bibliothek.
    ///
    /// Immer nur eine Seite: Zwanzigtausend Einträge als JSON würden die Oberfläche
    /// beim Zeichnen einfrieren lassen — dieselbe Überlegung wie bei der Wellenform.
    Bibliothek {
        id: u32,
        offset: usize,
        limit: usize,
        analyse: BibliothekAnalyseStand,
        /// CAS-Stände der Taglisten, Schlüssel ist der Trackpfad der Seite.
        tag_staende: std::collections::BTreeMap<String, String>,
        playlist_neu_stand: String,
        eintraege: Vec<BibliothekEintrag>,
        /// Wie viele Treffer es insgesamt gibt, auch die nicht gesendeten.
        treffer: usize,
        gesamt: usize,
        playlists: Vec<PlaylistEintrag>,
        /// Die gespeicherten Abfragen.
        smartkisten: Vec<SmartkistenEintrag>,
        /// Jedes Schlagwort, das irgendwo vergeben ist — alphabetisch.
        ///
        /// Kommt mit derselben Antwort wie die Trefferliste: Eine eigene Nachricht dafür
        /// wäre ein zweiter Rundlauf für eine Handvoll Wörter.
        alle_tags: Vec<String>,
        /// Was ein Einlesedurchlauf ergeben hat, sonst leer.
        #[serde(skip_serializing_if = "Option::is_none")]
        meldung: Option<String>,
        /// Ob diese Meldung eine schlechte Nachricht ist.
        ///
        /// Fehlt im Normalfall.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        meldung_schwer: bool,
        /// Steht in jeder Antwort dieses Laufs, denn es gilt den ganzen Lauf lang.
        #[serde(skip_serializing_if = "Option::is_none")]
        hinweis: Option<String>,
    },

    /// Antwort auf [`Command::LibClean`] mit `aktion: "zaehlen"`.
    LibAufraeumen {
        id: u32,
        /// Titel ohne Datei, an denen nichts Eigenes hängt.
        ohne_angaben: usize,
        /// Titel ohne Datei mit Hotcues, Marken, Sternen, Farbe, Schlagworten, einem Tempo von Hand oder einem Listenplatz.
        mit_angaben: usize,
        /// Titel, deren Laufwerk oder oberster Ordner gerade fehlt, je Ort. Sie bleiben in jedem Fall.
        fern: std::collections::BTreeMap<String, usize>,
        zurueck: usize,
    },

    /// Geräteliste und Latenz. Antwort auf [`Command::GetSettings`].
    ///
    /// Ein eigenes Ereignis statt eines Feldes im Statusbericht: Die Liste
    /// ändert sich fast nie, der Bericht kommt zehnmal je Sekunde.
    Einstellungen {
        id: u32,
        geraete: Vec<GeraeteEintrag>,
        /// Das Gerät, über das gerade wirklich ausgegeben wird.
        #[serde(skip_serializing_if = "Option::is_none")]
        aktiv: Option<String>,
        /// Das gespeicherte Wunschgerät. `null` heisst: Standardgerät.
        #[serde(skip_serializing_if = "Option::is_none")]
        gewuenscht: Option<String>,
        /// `false` heisst: Es läuft etwas anderes als eingestellt.
        wunsch_erfuellt: bool,
        puffer_hinweis: String,
        /// Profil des aufgebauten Hauptstreams; fehlt ohne Audio-Ausgabe.
        #[serde(skip_serializing_if = "Option::is_none")]
        geraeteprofil: Option<crate::audio::Geraeteprofil>,
        /// Gespeicherter nativer Hauptendpunkt, falls bereits migriert.
        #[serde(skip_serializing_if = "Option::is_none")]
        gewuenscht_id: Option<String>,
        cue_gewuenscht_id: Option<String>,
        booth_gewuenscht_id: Option<String>,
        mic_gewuenscht_id: Option<String>,
        cue_profil: Option<crate::audio::Geraeteprofil>,
        booth_profil: Option<crate::audio::Geraeteprofil>,
        mic_profil: Option<crate::audio::Geraeteprofil>,
        /// Die Oberfläche übernimmt diese Mischung, statt ihre eigenen Vorgaben zu
        /// schicken.
        mischung: Mischung,

        // ── Der Kopfhörerweg
        /// Über welches Gerät der Cue wirklich läuft, `null` wenn keiner
        /// läuft.
        #[serde(skip_serializing_if = "Option::is_none")]
        cue_aktiv: Option<String>,
        /// Das gespeicherte Cue-Gerät. `null` heisst: kein Kopfhörerweg.
        #[serde(skip_serializing_if = "Option::is_none")]
        cue_gewuenscht: Option<String>,
        /// `aus`, `kanal34` oder `zweiterStream`.
        cue_weg: String,
        /// Erst ab vier darf die Oberfläche „Kanal 3/4 desselben Geräts"
        /// anbieten — sonst schickte sie eine Wahl, die die Engine gleich
        /// wieder abweisen müsste.
        geraete_kanaele: u16,
        /// Die volle Latenz des Cue-Wegs in Millisekunden: Vorfüllziel plus
        /// gemessener Gerätepuffer. Bluetooth liegt bei 100–250 ms — das ist
        /// eine Eigenschaft des Funkwegs und wird angezeigt, nicht versteckt.
        cue_latenz_ms: f32,
        /// Warum kein Cue läuft, obwohl einer gewünscht ist.
        #[serde(skip_serializing_if = "Option::is_none")]
        cue_fehler: Option<String>,

        // ── Der Booth-Weg
        /// Über welches Gerät der Booth wirklich läuft, `null` wenn
        /// keiner läuft.
        #[serde(skip_serializing_if = "Option::is_none")]
        booth_aktiv: Option<String>,
        /// Das gespeicherte Booth-Gerät. `null` heisst: kein Monitorweg.
        #[serde(skip_serializing_if = "Option::is_none")]
        booth_gewuenscht: Option<String>,
        /// `aus`, `kanal56` oder `zweiterStream`.
        ///
        /// `kanal56` und nicht `kanal34`: Das Paar 3/4 gehört dem Cue,
        /// auch wenn gerade keiner läuft. Ein Kanalpaar hat einen Namen.
        booth_weg: String,
        /// Die volle Latenz des Booth-Wegs in Millisekunden: Vorfüllziel plus
        /// gemessener Gerätepuffer, genau wie beim Cue.
        booth_latenz_ms: f32,
        #[serde(skip_serializing_if = "Option::is_none")]
        booth_fehler: Option<String>,

        // ── Das Mikrofon
        /// Die Eingabegeräte zur Auswahl.
        ///
        /// Eine eigene Liste neben `geraete`, und die beiden vermischen sich
        /// nie: `input_devices()` filtert auf die Aufnahme-Endpunkte. Ein
        /// Ausgabegerät, als Eingang aufgemacht, liefert unter WASAPI das
        /// Loopback der Anlage — ein Werkzeug für einen Prüflauf von Hand,
        /// kein Mikrofon, und es steht deshalb nicht zur Wahl.
        mic_geraete: Vec<GeraeteEintrag>,
        /// Über welches Gerät der Eingang wirklich läuft, `null` wenn
        /// keiner läuft.
        #[serde(skip_serializing_if = "Option::is_none")]
        mic_aktiv: Option<String>,
        /// Das gespeicherte Mikrofon. `null` heisst: kein Eingang.
        ///
        /// Steht `mic_gewuenscht` da und `mic_aktiv` nicht, sagt
        /// `mic_fehler`, warum — das ist genau der Fall des abgezogenen
        /// Interfaces, in dem nicht ausgewichen wird.
        #[serde(skip_serializing_if = "Option::is_none")]
        mic_gewuenscht: Option<String>,
        /// Abtastrate des laufenden Eingangs, 0 wenn keiner läuft.
        mic_rate: u32,
        /// Kanalzahl des laufenden Eingangs, 0 wenn keiner läuft.
        mic_kanaele: u16,
        #[serde(skip_serializing_if = "Option::is_none")]
        mic_fehler: Option<String>,
    },

    /// Die Reglerstellungen haben sich geändert — unaufgefordert.
    ///
    /// Ohne Nummer, weil niemand danach gefragt hat: Sie kommt, wenn eine
    /// andere offene Oberfläche etwas verstellt hat. Geschickt wird
    /// höchstens einmal je Statustakt und nur bei echter Änderung — im
    /// Statusbericht selbst hätte sie zehnmal je Sekunde nichts zu suchen.
    MischungGeaendert {
        mischung: Mischung,
        gestellt_von: Vec<crate::server::urheber::Urheber>,
    },

    /// Ein Projekt ist bei der Engine geschrieben worden.
    ///
    /// Ohne Nummer, aus demselben Grund wie bei [`Event::MischungGeaendert`]
    /// darüber: Niemand hat danach gefragt. Es kommt, wenn irgendeine
    /// Oberfläche ein `PUT /projekt` erfolgreich hinter sich gebracht hat —
    /// auch die, die selbst gerade schreibt.
    ProjektGeschrieben {
        /// Der Name ohne Endung — genau der, den `GET /projekt?name=`
        /// erwartet.
        projekt: String,
        /// Über welche Sicht geschrieben wurde. Ein Empfänger, der nur eine führt, kann die
        /// anderen übergehen.
        format: String,
        /// Der neue Stand, wie ihn `x-hades-revision` nennt.
        revision: String,
        /// Welche WebSocket-Sitzung geschrieben hat — `null`, wenn der
        /// Schreiber sie nicht genannt hat (`&sitzung=` an `PUT /projekt`).
        ///
        /// Damit erkennt ein Schreiber sein eigenes Ereignis und holt
        /// nicht nach, was er gerade selbst hingelegt hat.
        session_id: Option<u32>,
    },

    /// Die Namen aller gespeicherten Muster.
    ///
    /// Ein eigenes Ereignis statt eines Feldes im Statusbericht: Die Liste
    /// ändert sich selten, der Bericht kommt zehnmal je Sekunde. Sie käme
    /// sonst dreissigtausend Mal umsonst über die Leitung.
    MusterListe { id: u32, namen: Vec<String> },
    /// Gespeicherte Pulte, Antwort auf `pultListe`, ohne eine Zustandsänderung.
    PultListe {
        id: u32,
        namen: Vec<String>,
        /// Die gespeicherte Wahl des Startpults.
        #[serde(skip_serializing_if = "Option::is_none")]
        startpult: Option<String>,
    },
    /// Das Startpult dieses Laufs: unaufgefordert und ohne Nummer — gleich nach `hello` an jede neue
    /// Verbindung, wenn ein Ergebnis vorliegt, und im Statustakt an jede offene, wenn es später entsteht; einmal je
    /// Verbindung und Ergebnis. `geladen: false` trägt den Grund als ganzen Satz in `meldung`. Nie über
    /// `hello.audioFehler`: Ein Startpult, das nicht lud, ist kein fehlender Ton.
    PultStart {
        name: String,
        geladen: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        meldung: Option<String>,
    },
    /// Die ganze Klangpalette, Antwort auf `seqPresets`.
    Presets {
        id: u32,
        /// Die Namen der fünf Makros, in der Reihenfolge, in der sie in
        /// `makros` und `makroZiele` stehen. Von der Engine und nicht
        /// abgeschrieben — eine zweite Liste in der Oberfläche wäre eine,
        /// die jemand vergisst.
        makro_namen: [&'static str; crate::audio::presets::MAKRO_ZAHL],
        presets: Vec<PresetEintrag>,
        /// Wirksame Regler und Verhalten aller Klangarten, nur im Steuerpfad.
        instrumente: Vec<serde_json::Value>,
    },

    /// Erste Nachricht nach dem Verbindungsaufbau.
    Hello {
        protocol_version: u32,
        engine_version: String,
        session_id: u32,
        /// Steht hier und nicht im Statusbericht: Die Höchstzahl der Kanäle ändert sich nie
        /// zur Laufzeit. Wieviele davon gerade laufen, sagt die Länge von `decks` im Status
        /// — dafür braucht es kein eigenes Feld.
        max_kanaele: u8,
        /// Ob diese Engine ihre Ausgabe nullt.
        ///
        /// Steht im `hello` und nicht im Bericht: Der Schalter wird beim
        /// Start gelesen und ändert sich zur Laufzeit nie. Er ist da, damit
        /// niemand eine stumme Engine für kaputt hält — die Oberfläche
        /// schreibt „stumm" neben den Verbindungszustand.
        stumm: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        geraet: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        audio_fehler: Option<String>,
        /// Ob die Engine das Fenster an seiner Kennung (`fenster=`) wiedererkannt hat: Seine Rückgängig-Schritte von
        /// vor dem Neuladen liegen jetzt unter `session_id`. `false` heißt, der Verlauf beginnt leer.
        verlauf_uebernommen: bool,
    },
    /// Antwort auf [`Command::Ping`].
    Pong { id: u32, uptime_ms: u64 },
    /// Befehl angenommen.
    Ok { id: u32 },
    /// Derselbe kompatible OK-Draht, mit den tatsächlich geschlossenen Dateien.
    #[serde(rename = "ok")]
    AufnahmeGestoppt {
        id: u32,
        aufnahme_id: u64,
        pfade: Vec<String>,
    },
    /// Nach dem Writerabschluss im Analysearbeiter geprüft; keine zweite Stopquittung.
    AufnahmeGeprueft {
        aufnahme_id: u64,
        datei: String,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        grund: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        frames: Option<u64>,
    },
    #[serde(rename = "ok")]
    AufnahmeGestartet {
        id: u32,
        aufnahme_id: u64,
        pfade: Vec<String>,
    },
    ReglerAntwort {
        id: u32,
        sitzung: u32,
        stream_generation: u64,
        angenommen: bool,
        quittung: Option<crate::audio::ReglerQuittung>,
        code: Option<ErrorCode>,
        message: Option<String>,
    },
    ReglerAbschluesse {
        sitzung: u32,
        stream_generation: u64,
        zeilen: Vec<crate::audio::ReglerProduktZeile>,
    },
    ReglerMessung {
        id: u32,
        sitzung: u32,
        stream_generation: u64,
        bericht: crate::audio::ReglerBericht,
    },
    /// Verbindungsgebundene Rasteraufnahme, kein globaler Gerätezustand.
    #[serde(rename = "ok")]
    SeqAufnahmeBestaetigt {
        id: u32,
        seq_aufnahme: SeqAufnahmestand,
    },
    TrackLoaded {
        id: u32,
        deck: DeckId,
        track: TrackInfo,
    },
    /// Regelmässiger Zustandsbericht.
    Status {
        audio: AudioStatus,
        bibliothek_analyse: BibliothekAnalyseStand,
        /// Der Abspielkopf des Schnitts — nur, solange eine Fläche geladen ist.
        #[serde(skip_serializing_if = "Option::is_none")]
        schnitt: Option<SchnittStatus>,
        /// Die aktiven Kanäle, in Reihenfolge ab Kanal 0.
        ///
        /// Ein `Vec` und kein festes Feld: Die Länge sagt der Oberfläche, wie viele Kanäle
        /// gerade laufen.
        decks: Vec<DeckStatus>,
        sequenzer: SequenzerStatus,
        /// Nur vom WebSocket mit dem Zustand genau dieser Verbindung ergänzt.
        #[serde(skip_serializing_if = "Option::is_none")]
        seq_aufnahme: Option<SeqAufnahmestand>,
        master: Pegel,
        /// Der Effekt-Slot am Master. Er gehört der Summe, nicht einem Deck
        /// und nicht dem Sequenzer — deshalb steht er hier und nicht darin.
        effekt: EffektBericht,
        /// Der Kopfhörerweg — Pegel und die drei Driftzähler.
        cue: CueStatus,
        /// Der Booth-Weg — nur die drei Driftzähler.
        booth: BoothStatus,
        /// Der Mikrofon-Eingang — Gerät, Pegel, Latenz, Zähler.
        ///
        /// Er steht im Bericht und nicht in `einstellungen`, weil er als einziger Strom im
        /// Betrieb wechselt, ohne dass ein Rebuild eine neue `einstellungen`-Antwort
        /// auslöst.
        mic: MikroStatus,
        #[serde(skip_serializing_if = "Option::is_none")]
        rechner: Option<RechnerStatus>,
        /// Die Wellen-Schleuse - vier Zähler und ein Schalter.
        wellen: WellenStatus,
        /// `null`, solange keine Audio-Ausgabe läuft.
        #[serde(skip_serializing_if = "Option::is_none")]
        ereignisse: Option<EreignisStatus>,
        /// Nur bestätigte laufende Zeitlinien; eine leere Liste entfernt
        /// alle alten Positionsanzeigen. Derselbe Snapshot wie `ereignisse`.
        seq_positionen: Vec<SeqPosition>,
        /// Die gehaltenen Griffe je Ort. Fehlt, solange keiner gehalten wird.
        #[serde(skip_serializing_if = "crate::server::griffe::GriffBericht::ist_leer")]
        griffe: crate::server::griffe::GriffBericht,
        /// Die gewählte Stimme je Sequenzeradresse und was jede Oberfläche davon zeigt.
        /// Fehlt, solange niemand gewählt und keine Oberfläche gemeldet hat.
        #[serde(skip_serializing_if = "crate::server::stimmwahl::StimmwahlBericht::ist_leer")]
        seq_stimmwahl: crate::server::stimmwahl::StimmwahlBericht,
        /// Die laufenden Exporte der Engine. Eine neu verbundene Oberfläche liest hier, was läuft.
        ///
        /// Fehlt, solange nichts läuft.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        exporte: Vec<ExportStatus>,
        /// Gesetzte Hotcues sind noch nicht auf der Platte, mit dem Grund; die Engine versucht es weiter. Fehlt im
        /// Normalfall.
        #[serde(skip_serializing_if = "Option::is_none")]
        marken_offen: Option<String>,
    },
    /// Ein Export hat begonnen — an alle Verbindungen. Er steht ab jetzt im Statusbericht (`exporte`), bis
    /// seine Arbeit wirklich zu Ende ist.
    ///
    /// `auftrag` ist die `id` des bestellenden Befehls in der Verbindung `sitzung`: Wer diesen Export bestellt
    /// hat, erkennt ihn daran (`sitzung` ist seine eigene `sessionId` und `auftrag` die `id`, die er geschickt hat)
    /// und kennt ab dann seine `exportId`.
    ExportGestartet {
        export_id: u64,
        art: ExportArt,
        sitzung: u32,
        auftrag: u32,
    },
    /// Wie weit ein Export ist — an alle Verbindungen, gedrosselt auf 5 %, die 1,0 am Ende kommt immer. Dieselben
    /// Zahlen wie [`Event::SchnittFortschritt`], aber mit der Nummer der Engine und der Sitzung: Dieses Ereignis
    /// kann ein anderes Fenster nicht mit seinem eigenen verwechseln. Diese Ereignisse dürfen verlorengehen — der
    /// Statusbericht trägt den Anteil.
    ExportFortschritt {
        export_id: u64,
        art: ExportArt,
        sitzung: u32,
        /// 0 bis 1 über alle Dateien dieses Exports.
        anteil: f32,
        /// Fortlaufend gerechnete Frames, sofern der Export sie meldet.
        #[serde(skip_serializing_if = "Option::is_none")]
        frames: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        frames_gesamt: Option<u64>,
    },
    /// Ein Export ist fertig, die Datei liegt — an alle Verbindungen. Die Einzelheiten (Stems, Pegel, Format)
    /// stehen weiter in [`Event::SchnittFertig`] und [`Event::SeqGerendert`] an die bestellende Verbindung.
    ExportFertig {
        export_id: u64,
        art: ExportArt,
        sitzung: u32,
        pfad: String,
        dauer_s: f64,
    },
    /// Ein Export ist gescheitert — an alle Verbindungen, mit demselben Satz wie [`Event::Error`] an die
    /// bestellende. Eine Teil-Datei bleibt nicht liegen.
    ExportFehler {
        export_id: u64,
        art: ExportArt,
        sitzung: u32,
        code: ErrorCode,
        message: String,
    },
    /// Ein Export wird abgebrochen — an alle Verbindungen. Zwei Mal, mit derselben Nummer: `beendet: false`
    /// ist die Quittung auf `exportAbbrechen` (oder auf das Ende der Engine), binnen einer Sekunde: Der
    /// Abbruch ist angenommen, die Arbeit läuft aus. `beendet: true` kommt, wenn die Arbeit wirklich zu Ende
    /// ist.
    ExportAbgebrochen {
        export_id: u64,
        art: ExportArt,
        sitzung: u32,
        /// `ausdruecklich` (jemand hat `exportAbbrechen` geschickt) oder `engineEnde` (die Engine endet).
        grund: &'static str,
        beendet: bool,
    },
    /// Die Antwort auf `exportAbbrechen`, nur an die fragende Verbindung.
    ExportAbbruch {
        id: u32,
        export_id: u64,
        ergebnis: &'static str,
    },
    /// Die Werte einer Gerätestimme haben sich geändert, an alle Sitzungen: zum
    /// Abgleich aller Gerätefenster. `quelle` ist `projekt`, wenn das Projekt sie
    /// geschrieben hat (Tat, Zurück, Vor, eine andere Sitzung). Ein Ereignis je
    /// geschriebenem Stand und Stimme, nie je Reglerschritt eines Zugs.
    SeqGeraetWerte {
        /// `null` für den globalen Sequenzer, sonst das Deck.
        seq_deck: Option<DeckId>,
        stimme: Stimmwahl,
        /// Kennung → Wert, die ganze Tafel der Stimme.
        werte: serde_json::Map<String, serde_json::Value>,
        /// Der Spurpegel in dB.
        pegel_db: f32,
        quelle: &'static str,
        /// Die Sitzung, die geschrieben hat, wenn sie sich genannt hat.
        gestellt_von: Option<u32>,
    },
    /// Die Antwort auf `seqZeitlinieAktivieren` und `seqZeitlinieStopp`.
    SeqZeitlinie {
        id: u32,
        /// Monotone Steuerpfadquittung je Adresse; ältere direkte Antworten
        /// dürfen einen bereits neueren Fremdstand nicht zurücksetzen.
        transport_revision: u64,
        /// Ursprung der Quittung; Befehlsnummern sind nur innerhalb einer
        /// Sitzung eindeutig. Der letzte bestätigte Stand geht an alle.
        #[serde(skip_serializing_if = "Option::is_none")]
        session_id: Option<u32>,
        /// Gebundenes Projekt, auch beim bestätigten Anhalten. Noch keine
        /// Bindung an dieser Adresse bedeutet `None`.
        #[serde(skip_serializing_if = "Option::is_none")]
        projekt: Option<String>,
        /// CAS-Revision genau des geladenen Dokuments; `None` beim Stopp.
        revision: Option<String>,
        /// Tatsächlich kompiliertes Einzelmuster; Kette/Arrangement: `None`.
        muster: Option<String>,
        /// Identität des Streams und des tatsächlich angenommenen Plans.
        stream_epoche: u64,
        zeitlinien_epoche: Option<u32>,
        /// Ob nach diesem Befehl eine Zeitlinie an dieser Adresse hängt.
        aktiv: bool,
        /// Ob der aktivierte Plan spielt. Der Legacy-Sequenzerstatus ist
        /// während einer kanonischen Zeitlinie kein Transportnachweis.
        spielend: bool,
        /// 0–15 für ein Deck, 255 für die globale Zeitlinie.
        adresse: u8,
        /// Woher die Ereignisse stammen: `deck`, `globalSequencer` oder
        /// `globalArrangement`.
        quelle: &'static str,
        spuren: u32,
        ereignisse: u64,
        /// Die Zähler des Planpfads unmittelbar nach dem Schalten.
        stand: EreignisStatus,
        /// Die Bindung folgt dem Projekt: Nach jedem erfolgreichen Schreiben dieses
        /// Projekts plant die Engine die spielende Zeitlinie selbst nahtlos neu. Fehlt es,
        /// folgt sie nicht, und die Oberfläche plant selbst.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        folgen: bool,
        /// Sätze des Klangladens, die keine Absage sind, etwa ein `glideMs` an einer
        /// Charon-Spur, das nicht ausgewertet wird. Fehlt ohne Hinweis.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        hinweise: Vec<String>,
        /// Was auf die nächste Taktgrenze wartet; `null`, wenn nichts wartet. `muster` daneben bleibt bis zur Grenze
        /// das klingende.
        wartend: Option<SeqWartend>,
        /// Nur in der Antwort auf einen Auftrag mit `wechselTakte`: Er wartet, und so viele Takte noch.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        wartet: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        rest_takte: Option<f64>,
    },
    /// Das Muster ist gerechnet und liegt als WAV.
    ///
    /// Danach steht es in der Bibliothek, mit seinem exakten Bau-Tempo —
    /// derselbe Weg wie beim Schnitt-Bounce, und aus demselben Grund kein
    /// zweiter Befehl dafür: `merke_analyse` ändert einen Eintrag, es legt
    /// keinen an. Wer erst auflegt und dann einliest, verliert das Tempo.
    SeqGerendert {
        id: u32,
        /// Nur beim Stemlauf: vollständiger Dateisatz, Snapshot und Summenbeleg.
        #[serde(skip_serializing_if = "Option::is_none")]
        stems: Option<serde_json::Value>,
        pfad: String,
        /// Der Dateiname ohne Pfad — so steht er in der Trefferliste.
        name: String,
        /// Wie lang das Ergebnis ist, samt Ausklang.
        dauer_s: f64,
        /// Der höchste Betrag der geschriebenen Datei.
        ///
        /// Gemeldet und nicht still normalisiert, wie bei [`Event::SchnittFertig`].
        spitze: f32,
        bpm: f64,
        /// Die Endprüfung der veröffentlichten Datei: vollständig dekodiert, Solldauer auf den
        /// Frame.
        #[serde(skip_serializing_if = "Option::is_none")]
        endpruefung: Option<crate::schnitt::endpruefung::Endpruefung>,
        #[serde(skip_serializing_if = "Option::is_none")]
        familie: Option<String>,
        /// Der musikalische Umfang: Frames ohne Ausklang, Rate und Takte. Daran belegt „Zum
        /// Deckplan“ Loop und Takte, statt sie zu erfinden. Fehlt beim Raster-Beat.
        #[serde(skip_serializing_if = "Option::is_none")]
        umfang: Option<RenderUmfang>,
    },
    /// Die Antwort auf [`Command::SeqRenderPlanen`]: was ein `seqRendern` mit denselben
    /// Feldern rechnen würde — bevor etwas gerechnet ist. Geht nur an die fragende
    /// Verbindung.
    SeqRenderPlan {
        id: u32,
        /// `raster` (der bearbeitete Platz des globalen Live-Sequenzers),
        /// `live` (der Live-Stand eines Deck-Sequenzers) oder `projekt`.
        quelle: &'static str,
        /// `platz` (ein Takt des Rasters), `muster` (das spielende Muster)
        /// oder `kette`.
        umfang: &'static str,
        /// Musikalische Takte zu vier Vierteln, ab Takt 1.
        takte: f64,
        /// Durchläufe der Folge — gebrochen, wenn die Takte mitten in einem
        /// Durchlauf enden.
        durchlaeufe: f64,
        takte_je_durchlauf: f64,
        /// Frames des musikalischen Teils bei `abtastrate`, ohne Ausklang.
        frames: u64,
        abtastrate: u32,
        /// Dieselbe Länge in Sekunden.
        dauer_s: f64,
        /// Wie lang der Ausklang höchstens dazukommt: beim Raster 2 s, sonst
        /// 10 s. `seqGerendert.dauerS` nennt danach die wirkliche Länge.
        ausklang_max_s: f64,
        /// Das Tempo, in dem gerechnet wird.
        bpm: f64,
        /// Nur mit `stems`: wie viele Abgriffe der eine Lauf je Frame rechnet.
        #[serde(skip_serializing_if = "Option::is_none")]
        abgriffe: Option<u32>,
        /// Nur mit `stems`: geschätzte Rechenzeit in Sekunden, bemessen am langsamsten Zielrechner.
        /// Eine Schätzung, keine Zusage; Oberfläche und Adapter setzen ihre Frist danach.
        #[serde(skip_serializing_if = "Option::is_none")]
        schaetzung_s: Option<f64>,
    },
    Error {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u32>,
        code: ErrorCode,
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exportersatz_ist_beim_lesen_des_befehls_standardmaessig_aus() {
        for art in ["seqRendern", "schnittRendern"] {
            let mut value = serde_json::json!({"type":art,"id":1,"name":"probe"});
            if art == "schnittRendern" {
                value["tempo"] = serde_json::json!(120);
                value["clips"] = serde_json::json!([]);
            }
            let ersetzt = |v: serde_json::Value| match serde_json::from_value::<Command>(v).unwrap()
            {
                Command::SeqRendern { ueberschreiben, .. }
                | Command::SchnittRendern { ueberschreiben, .. } => ueberschreiben,
                _ => panic!("kein Renderbefehl"),
            };
            assert!(!ersetzt(value.clone()));
            value["ueberschreiben"] = serde_json::json!(true);
            assert!(ersetzt(value.clone()));
            value["ueberschreiben"] = serde_json::json!("true");
            assert!(serde_json::from_value::<Command>(value).is_err());
        }
    }

    /// `durchlaeufe` und `seqRenderPlanen` sind additiv.
    #[test]
    fn durchlaeufe_und_der_renderplan_sind_additiv() {
        let alt: Command =
            serde_json::from_value(serde_json::json!({"type":"seqRendern","id":1,"takte":4}))
                .unwrap();
        assert!(matches!(
            alt,
            Command::SeqRendern {
                takte: Some(4),
                durchlaeufe: None,
                ..
            }
        ));
        let neu: Command = serde_json::from_value(serde_json::json!({
            "type":"seqRendern","id":2,"projekt":"P","durchlaeufe":3,"seqDeck":"b"
        }))
        .unwrap();
        let Command::SeqRendern {
            takte,
            durchlaeufe,
            seq_deck,
            ..
        } = neu
        else {
            panic!("kein seqRendern");
        };
        assert_eq!((takte, durchlaeufe), (None, Some(3)));
        assert_eq!(seq_deck.map(|d| d.index()), Some(1));
        // „Nahtlos“ ist additiv: ohne das Feld aus, mit ihm in beiden Befehlen an.
        let nahtlos =
            |feld: serde_json::Value| match serde_json::from_value::<Command>(feld).unwrap() {
                Command::SeqRendern { nahtlos, .. } | Command::SeqRenderPlanen { nahtlos, .. } => {
                    nahtlos
                }
                _ => panic!("weder Render noch Plan"),
            };
        for art in ["seqRendern", "seqRenderPlanen"] {
            assert!(!nahtlos(
                serde_json::json!({"type":art,"id":7,"projekt":"P"})
            ));
            assert!(nahtlos(
                serde_json::json!({"type":art,"id":8,"projekt":"P","nahtlos":true})
            ));
        }
        // Eine Messung nennt nur der Render; der Plan rechnet nichts und schreibt nichts.
        for feld in [None, Some(true), Some(false)] {
            let mut roh = serde_json::json!({"type":"seqRendern","id":9,"projekt":"P"});
            if let Some(wert) = feld {
                roh["probe"] = serde_json::json!(wert);
            }
            let Command::SeqRendern { probe, .. } = serde_json::from_value(roh).unwrap() else {
                panic!("kein seqRendern");
            };
            assert_eq!(probe, feld);
        }
        let plan: Command = serde_json::from_value(serde_json::json!({
            "type":"seqRenderPlanen","id":3,"projekt":"P","takte":160,"durchlaeufe":1
        }))
        .unwrap();
        assert_eq!(plan.id(), 3);
        let Command::SeqRenderPlanen {
            takte,
            durchlaeufe,
            projekt,
            seq_deck,
            ..
        } = plan
        else {
            panic!("kein seqRenderPlanen");
        };
        assert_eq!((takte, durchlaeufe), (Some(160), Some(1)));
        assert_eq!(projekt.as_deref(), Some("P"));
        assert!(seq_deck.is_none());
        for falsch in [
            serde_json::json!({"type":"seqRenderPlanen","id":4,"name":"x"}),
            serde_json::json!({"type":"seqRenderPlanen","id":5,"durchlaeufe":-1}),
            serde_json::json!({"type":"seqRendern","id":6,"durchlaeufe":"4"}),
        ] {
            assert!(
                serde_json::from_value::<Command>(falsch.clone()).is_err(),
                "{falsch}"
            );
        }
    }

    #[test]
    fn seq_zeitlinie_transport_und_klangladen_bleiben_optional() {
        let roh = serde_json::json!({"type":"seqZeitlinieAktivieren","id":7,"projekt":"Muster"});
        let alt: Command = serde_json::from_value(roh.clone()).unwrap();
        assert!(matches!(
            alt,
            Command::SeqZeitlinieAktivieren {
                klang_laden: false,
                spielen: None,
                ..
            }
        ));
        let mut neu = roh;
        neu["klangLaden"] = serde_json::json!(true);
        neu["spielen"] = serde_json::json!(false);
        neu["schwung"] =
            serde_json::json!({"muster":"m","schwung":{"on":true,"amount":0.6,"grid":"sixteenth"}});
        let neu: Command = serde_json::from_value(neu).unwrap();
        assert!(matches!(
            neu,
            Command::SeqZeitlinieAktivieren {
                klang_laden: true,
                spielen: Some(false),
                ..
            }
        ));
    }

    /// Die Musterwahl im Befehl ist additiv.
    #[test]
    fn seq_zeitlinie_muster_und_kette_bleiben_optional() {
        let roh = serde_json::json!({"type":"seqZeitlinieAktivieren","id":7,"projekt":"Muster"});
        let wahl = |wert: serde_json::Value| match serde_json::from_value(wert) {
            Ok(Command::SeqZeitlinieAktivieren { muster, kette, .. }) => Ok((muster, kette)),
            Ok(_) => panic!("ein anderer Befehl"),
            Err(grund) => Err(grund),
        };
        assert_eq!(wahl(roh.clone()).unwrap(), (None, None));
        let mut neu = roh.clone();
        neu["muster"] = serde_json::json!("muster:3");
        neu["kette"] = serde_json::json!(false);
        assert_eq!(wahl(neu).unwrap(), (Some("muster:3".into()), Some(false)));
        let mut falsch = roh;
        falsch["kette"] = serde_json::json!("ja");
        assert!(wahl(falsch).is_err(), "Kontrolle: kein geratener Wert");
    }

    /// `wechselTakte` ist additiv.
    #[test]
    fn seq_zeitlinie_wechseltakte_bleibt_optional() {
        let roh = serde_json::json!({"type":"seqZeitlinieAktivieren","id":7,"projekt":"Muster","nahtlos":true});
        let takte = |wert: serde_json::Value| match serde_json::from_value(wert) {
            Ok(Command::SeqZeitlinieAktivieren { wechsel_takte, .. }) => Ok(wechsel_takte),
            Ok(_) => panic!("ein anderer Befehl"),
            Err(grund) => Err(grund),
        };
        assert_eq!(takte(roh.clone()).unwrap(), None);
        let mit = |wert: serde_json::Value| {
            let mut neu = roh.clone();
            neu["wechselTakte"] = wert;
            takte(neu)
        };
        assert_eq!(mit(serde_json::json!(4)).unwrap(), Some(4));
        assert!(mit(serde_json::json!("vier")).is_err());
        assert!(mit(serde_json::json!(-1)).is_err());
    }

    /// Im Bericht steht `wartend` am Abspielkopf nur, solange jemand auf seine Taktgrenze wartet; wartet eine Kette, ist
    /// `muster` null. Dass das Feld sonst fehlt, prüft auch der Statusbericht weiter unten.
    #[test]
    fn seq_position_nennt_den_wartenden_nur_solange_er_wartet() {
        let mut punkt = SeqPosition {
            adresse: 255,
            stream_epoche: 1,
            zeitlinien_epoche: 2,
            geraeteframe: 3,
            position: crate::projekt::MusicalTime::ZERO,
            umlauf: 0,
            durchlauf: 0,
            wartend: None,
            kreis: None,
        };
        let json = |punkt: &SeqPosition| serde_json::to_value(punkt).unwrap();
        assert!(json(&punkt).get("wartend").is_none());
        assert!(json(&punkt).get("kreis").is_none());
        punkt.wartend = Some(SeqWartend {
            muster: None,
            rest_takte: 1.5,
        });
        assert_eq!(
            json(&punkt)["wartend"],
            serde_json::json!({"muster":null,"restTakte":1.5})
        );
        // Kreisende Takte stehen ebenso nur da, solange sie kreisen.
        punkt.kreis = Some(crate::projekt::planung::Kreisstand {
            von_tick: 15_360,
            bis_tick: 30_720,
            runde: 2,
        });
        assert_eq!(
            json(&punkt)["kreis"],
            serde_json::json!({"vonTick":15360,"bisTick":30720,"runde":2})
        );
    }

    /// `seqKreis`: zwei Ticks lassen kreisen, `null` oder gar kein Tick lässt weiterlaufen.
    #[test]
    fn seq_kreis_nimmt_zwei_ticks_oder_keinen() {
        let lies = |wert: serde_json::Value| match serde_json::from_value(wert) {
            Ok(Command::SeqKreis {
                id,
                seq_deck,
                von_tick,
                bis_tick,
            }) => Ok((id, seq_deck, von_tick, bis_tick)),
            Ok(_) => panic!("ein anderer Befehl"),
            Err(grund) => Err(grund),
        };
        assert_eq!(
            lies(serde_json::json!({"type":"seqKreis","id":7,"seqDeck":"b","vonTick":15360,"bisTick":30720}))
                .unwrap(),
            (7, Some(DeckId::B), Some(15_360), Some(30_720))
        );
        assert_eq!(
            lies(serde_json::json!({"type":"seqKreis","id":8,"seqDeck":null,"vonTick":null,"bisTick":null}))
                .unwrap(),
            (8, None, None, None)
        );
        assert_eq!(
            lies(serde_json::json!({"type":"seqKreis","id":9})).unwrap(),
            (9, None, None, None)
        );
        assert!(
            lies(serde_json::json!({"type":"seqKreis","id":9,"vonTick":1.5,"bisTick":3840}))
                .is_err()
        );
    }

    #[test]
    fn ausschnitt_protokoll_behaelt_altclient_und_bindet_optionale_quellenfassung() {
        let mut json = serde_json::json!({ "type": "seqClipAusschnitt", "id": 19, "stimme": "kick", "pfad": "quelle.wav", "ausschnitt": { "abtastrate": 48000, "anfang": 0, "laenge": 1000, "einblendFrames": 0, "ausblendFrames": 0, "einblendKurve": "linear", "ausblendKurve": "linear" } });
        let alt: Command = serde_json::from_value(json.clone()).unwrap();
        assert!(matches!(
            alt,
            Command::SeqClipAusschnitt {
                quellen_fassung: None,
                ..
            }
        ));
        json["quellenFassung"] = serde_json::json!("dateifassung-test:2:0123456789");
        let neu: Command = serde_json::from_value(json.clone()).unwrap();
        assert!(
            matches!(neu, Command::SeqClipAusschnitt { quellen_fassung: Some(f), .. } if f == "dateifassung-test:2:0123456789")
        );
        json["quellenFassung"] = serde_json::json!(42);
        assert!(
            serde_json::from_value::<Command>(json).is_err(),
            "keine erfundene Zahl als Quellenbeleg"
        );
    }

    #[test]
    fn seq_clip_stapel_bindet_eindeutige_eintraege_an_quellenfassungen() {
        let rohe_daten = serde_json::json!({
            "type": "seqClipStapel", "id": 27, "seqDeck": null, "nurLeer": true,
            "rueckwegId": "0123456789abcdef0123456789abcdef",
            "clips": [
                {"stimme":"kick", "pfad":"kick.wav", "quellenFassung":"sha256:kick", "ausschnitt": {
                    "abtastrate":48000,"anfang":0,"laenge":1000,
                    "einblendFrames":0,"ausblendFrames":0,
                    "einblendKurve":"linear","ausblendKurve":"linear"
                }},
                {"stimme":5, "pfad":"snare.wav", "quellenFassung":"sha256:test",
                 "ausschnitt": {
                    "abtastrate":48000,"anfang":1000,"laenge":1000,
                    "einblendFrames":0,"ausblendFrames":0,
                    "einblendKurve":"linear","ausblendKurve":"linear"
                }}
            ]
        });
        let command: Command = serde_json::from_value(rohe_daten.clone()).unwrap();
        assert_eq!(command.id(), 27);
        assert!(matches!(
            command,
            Command::SeqClipStapel {
                clips,
                nur_leer: true,
                rueckweg_id: Some(ref kennung),
                ..
            }
                if clips.len() == 2
                    && clips[0].quellen_fassung == "sha256:kick"
                    && clips[1].quellen_fassung == "sha256:test"
                    && kennung == "0123456789abcdef0123456789abcdef"
        ));
        let mut mit_standard = rohe_daten.clone();
        mit_standard.as_object_mut().unwrap().remove("nurLeer");
        assert!(matches!(
            serde_json::from_value::<Command>(mit_standard).unwrap(),
            Command::SeqClipStapel {
                nur_leer: false,
                ..
            }
        ));
        let mut ohne_fassung = rohe_daten;
        ohne_fassung["clips"][0]
            .as_object_mut()
            .unwrap()
            .remove("quellenFassung");
        assert!(
            serde_json::from_value::<Command>(ohne_fassung).is_err(),
            "ohne Quellenbindung darf ein Clipstapel nicht angenommen werden"
        );
        let rueckweg = serde_json::json!({
            "type": "seqClipStapelZurueck", "id": 28,
            "rueckwegId": "0123456789abcdef0123456789abcdef", "seqDeck": "b"
        });
        let command: Command = serde_json::from_value(rueckweg).unwrap();
        assert_eq!(command.id(), 28);
        assert!(
            matches!(command, Command::SeqClipStapelZurueck { rueckweg_id, seq_deck: Some(DeckId::B), .. } if rueckweg_id == "0123456789abcdef0123456789abcdef")
        );
    }

    #[test]
    fn alte_und_native_geraetewahl_teilen_ein_protokoll() {
        let alt: Command =
            serde_json::from_str(r#"{"type":"setDevice","id":7,"geraet":"Interface"}"#).unwrap();
        assert!(matches!(
            alt,
            Command::SetDevice {
                id: 7,
                geraet: Some(_),
                endpunkt_id: None
            }
        ));
        let neu: Command = serde_json::from_str(r#"{"type":"setDevice","id":8,"geraet":"Interface","endpunktId":"wasapi:endpunkt-zwei"}"#).unwrap();
        assert!(
            matches!(neu, Command::SetDevice { id: 8, endpunkt_id: Some(id), .. } if id == "wasapi:endpunkt-zwei")
        );
        let standard: Command =
            serde_json::from_str(r#"{"type":"setDevice","id":9,"geraet":null}"#).unwrap();
        assert!(matches!(
            standard,
            Command::SetDevice {
                geraet: None,
                endpunkt_id: None,
                ..
            }
        ));
    }

    #[test]
    fn nebenstromwahl_liest_alte_namen_und_native_ids_additiv() {
        for typ in ["setCueDevice", "setBoothDevice", "setMicDevice"] {
            let alt: Command = serde_json::from_value(
                serde_json::json!({"type": typ, "id": 3, "geraet": "Interface"}),
            )
            .unwrap();
            let neu: Command = serde_json::from_value(serde_json::json!({"type": typ, "id": 4, "geraet": "Interface", "endpunktId": "wasapi:zwei"})).unwrap();
            let id_aus = |c: Command| match c {
                Command::SetCueDevice { endpunkt_id, .. }
                | Command::SetBoothDevice { endpunkt_id, .. }
                | Command::SetMicDevice { endpunkt_id, .. } => endpunkt_id,
                _ => panic!("falscher Befehl"),
            };
            assert!(id_aus(alt).is_none());
            assert_eq!(id_aus(neu).as_deref(), Some("wasapi:zwei"));
        }
    }

    /// `recStart` ohne `quelle` nimmt den Master auf.
    ///
    /// Die Kontrolle steht im selben Test: Mit Feld muss etwas anderes
    /// herauskommen.
    #[test]
    fn rec_start_ohne_quelle_nimmt_den_master_auf() {
        fn lies(json: &str) -> Aufnahmequelle {
            let b: Command =
                serde_json::from_str(json).unwrap_or_else(|e| panic!("{json} muss gehen: {e}"));
            match b {
                Command::RecStart { quelle, .. } => quelle,
                anderes => panic!("erwartet RecStart, bekam {anderes:?}"),
            }
        }

        assert_eq!(
            lies(r#"{"type":"recStart","id":1,"name":"mein-set"}"#),
            Aufnahmequelle::Master,
            "ohne Feld gilt der Master"
        );
        assert_eq!(
            lies(r#"{"type":"recStart","id":1,"name":"x","quelle":"master"}"#),
            Aufnahmequelle::Master
        );
        assert_eq!(
            lies(r#"{"type":"recStart","id":1,"name":"x","quelle":"mikrofon"}"#),
            Aufnahmequelle::Mikrofon
        );
        // Beide Schreibweisen.
        assert_eq!(
            lies(r#"{"type":"recStart","id":1,"name":"x","quelle":"beides"}"#),
            Aufnahmequelle::Beides
        );
        assert_eq!(
            lies(r#"{"type":"recStart","id":1,"name":"x","quelle":"beide"}"#),
            Aufnahmequelle::Beides,
            "das zweite Wort fuer dieselbe Sache muss ebenfalls ankommen"
        );

        // Und ein Wort, das es nicht gibt, wird abgewiesen statt still zum
        // Master zu werden: Wer sich vertippt, soll es merken.
        assert!(
            serde_json::from_str::<Command>(
                r#"{"type":"recStart","id":1,"name":"x","quelle":"alles"}"#
            )
            .is_err(),
            "eine unbekannte Quelle darf nicht stillschweigend zum Master werden"
        );

        // Zurueck ueber die Leitung geht nur ein Wort - das kanonische.
        assert_eq!(
            serde_json::to_string(&Aufnahmequelle::Beides).unwrap(),
            "\"beides\""
        );
    }

    /// `setMicDevice` versteht `null` als „kein Mikrofon".
    #[test]
    fn set_mic_device_versteht_null_und_namen() {
        fn lies(json: &str) -> Option<String> {
            let b: Command =
                serde_json::from_str(json).unwrap_or_else(|e| panic!("{json} muss gehen: {e}"));
            match b {
                Command::SetMicDevice { geraet, .. } => geraet,
                anderes => panic!("erwartet SetMicDevice, bekam {anderes:?}"),
            }
        }
        assert_eq!(lies(r#"{"type":"setMicDevice","id":1}"#), None, "ohne Feld");
        assert_eq!(
            lies(r#"{"type":"setMicDevice","id":1,"geraet":null}"#),
            None
        );
        assert_eq!(
            lies(r#"{"type":"setMicDevice","id":1,"geraet":"Mikrofon (USB)"}"#),
            Some("Mikrofon (USB)".to_string())
        );
    }

    /// Eine Stimme darf als Name oder als Zahl kommen.
    #[test]
    fn stimme_als_zahl_und_als_name_meinen_dasselbe() {
        fn lies(json: &str) -> crate::audio::Stimme {
            let b: Command =
                serde_json::from_str(json).unwrap_or_else(|e| panic!("{json} muss gehen: {e}"));
            match b {
                Command::SeqStep { stimme, .. } => stimme.into(),
                anderes => panic!("erwartet SeqStep, bekam {anderes:?}"),
            }
        }

        for (name, zahl) in [("kick", 0), ("snare", 1), ("hihat", 2), ("bass", 3)] {
            let aus_namen = lies(&format!(
                r#"{{"type":"seqStep","id":1,"stimme":"{name}","schritt":0,"an":true}}"#
            ));
            let aus_zahl = lies(&format!(
                r#"{{"type":"seqStep","id":1,"stimme":{zahl},"schritt":0,"an":true}}"#
            ));
            assert_eq!(
                aus_namen, aus_zahl,
                "\"{name}\" und {zahl} muessen dieselbe Stimme meinen"
            );
            assert_eq!(aus_namen.index(), zahl, "und sie hat den Index {zahl}");
        }

        // Die freien Stimmen gibt es nur als Zahl - sie haben keinen Namen.
        for zahl in 4..crate::audio::MAX_STIMMEN {
            let s = lies(&format!(
                r#"{{"type":"seqStep","id":1,"stimme":{zahl},"schritt":0,"an":true}}"#
            ));
            assert_eq!(s.index(), zahl, "Stimme {zahl} traegt ihren Index");
        }

        for zahl in [15usize, 16, 30, 31, 32, 62, 63] {
            let s = lies(&format!(
                r#"{{"type":"seqStep","id":1,"stimme":{zahl},"schritt":0,"an":true}}"#
            ));
            assert_eq!(s.index(), zahl, "Spur {} gibt es", zahl + 1);
        }

        // Kontrolle: Was es nicht gibt, wird abgewiesen und nicht still
        // geklemmt. Sonst glaubte der Anrufer, er habe Stimme 9 getroffen.
        for schlecht in [
            // Zweiunddreissig - Index 32 (Spur 33) ist die erste, die es nicht gibt.
            r#"{"type":"seqStep","id":1,"stimme":64,"schritt":0,"an":true}"#,
            r#"{"type":"seqStep","id":1,"stimme":-1,"schritt":0,"an":true}"#,
            r#"{"type":"seqStep","id":1,"stimme":"tom","schritt":0,"an":true}"#,
        ] {
            assert!(
                serde_json::from_str::<Command>(schlecht).is_err(),
                "{schlecht} haette abgewiesen werden muessen"
            );
        }
    }

    /// Und der Rueckweg: Die vier gebauten gehen als Name hinaus, die freien als Zahl.
    #[test]
    fn stimmen_gehen_als_name_oder_zahl_hinaus() {
        assert_eq!(serde_json::to_string(&Stimmwahl::KICK).unwrap(), "\"kick\"");
        assert_eq!(serde_json::to_string(&Stimmwahl::BASS).unwrap(), "\"bass\"");
        let frei: Stimmwahl = serde_json::from_str("5").expect("Zahl 5 ist eine Stimme");
        assert_eq!(serde_json::to_string(&frei).unwrap(), "5");
    }

    /// Der Befehl heisst auf der Leitung `seqVoices`.
    #[test]
    fn seq_voices_kommt_an() {
        let b: Command = serde_json::from_str(r#"{"type":"seqVoices","id":7,"anzahl":6}"#)
            .expect("seqVoices muss gehen");
        assert_eq!(b.id(), 7);
        match b {
            Command::SeqVoices { anzahl, .. } => assert_eq!(anzahl, 6),
            anderes => panic!("erwartet SeqVoices, bekam {anderes:?}"),
        }
    }

    /// Die zwei Befehle der Stimmwahl: Wort oder Zahl als Stimme, `seqDeck` darf
    /// fehlen, und ein fremdes Feld wird abgewiesen.
    #[test]
    fn seq_stimme_waehlen_und_gezeigt_kommen_an() {
        let b: Command =
            serde_json::from_str(r#"{"type":"seqStimmeWaehlen","id":11,"stimme":4,"seqDeck":"c"}"#)
                .expect("seqStimmeWaehlen muss gehen");
        assert_eq!(b.id(), 11);
        match b {
            Command::SeqStimmeWaehlen {
                stimme, seq_deck, ..
            } => {
                assert_eq!(stimme, Stimmwahl(4));
                assert_eq!(seq_deck, DeckId::von_kurz("c"));
                assert!(seq_deck.is_some(), "Deck c ist ein Deck");
            }
            anderes => panic!("erwartet SeqStimmeWaehlen, bekam {anderes:?}"),
        }
        let b: Command =
            serde_json::from_str(r#"{"type":"seqStimmeWaehlen","id":12,"stimme":"bass"}"#)
                .expect("ohne seqDeck: der globale");
        assert!(matches!(
            b,
            Command::SeqStimmeWaehlen {
                stimme: Stimmwahl::BASS,
                seq_deck: None,
                ..
            }
        ));
        let b: Command = serde_json::from_str(
            r#"{"type":"seqStimmeGezeigt","id":13,"stimme":2,"nr":5,"wartet":true}"#,
        )
        .expect("seqStimmeGezeigt muss gehen");
        assert_eq!(b.id(), 13);
        match b {
            Command::SeqStimmeGezeigt {
                stimme,
                seq_deck,
                nr,
                wartet,
                ..
            } => {
                assert_eq!(
                    (stimme, seq_deck, nr, wartet),
                    (Stimmwahl::HIHAT, None, 5, true)
                );
            }
            anderes => panic!("erwartet SeqStimmeGezeigt, bekam {anderes:?}"),
        }
        // `nr` und `wartet` dürfen fehlen: keiner Wahl gefolgt, nichts wartet.
        let b: Command =
            serde_json::from_str(r#"{"type":"seqStimmeGezeigt","id":14,"stimme":0}"#).unwrap();
        assert!(matches!(
            b,
            Command::SeqStimmeGezeigt {
                nr: 0,
                wartet: false,
                ..
            }
        ));
        // Kontrolle: Ein Tippfehler im Feld und eine Stimme jenseits des
        // Bereichs kommen nicht durch.
        assert!(
            serde_json::from_str::<Command>(
                r#"{"type":"seqStimmeWaehlen","id":15,"stimme":1,"seqDek":"a"}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<Command>(&format!(
                r#"{{"type":"seqStimmeWaehlen","id":16,"stimme":{}}}"#,
                crate::audio::MAX_STIMMEN
            ))
            .is_err()
        );
    }

    /// Die vier Fehlerarten heissen im Protokoll genau so, wie die
    /// Oberflaeche sie erwartet.
    ///
    /// Ein Umbenennen hier bricht das lautlos. Kein Fehler, keine Ausnahme, nur eine
    /// Hilfe weniger.
    #[test]
    fn fehlerarten_heissen_wie_die_oberflaeche_sie_erwartet() {
        let paare = [
            (ErrorCode::BadRequest, "badRequest"),
            (ErrorCode::KeinAudio, "keinAudio"),
            (ErrorCode::KeinEingang, "keinEingang"),
            (ErrorCode::Ueberlastet, "ueberlastet"),
            (ErrorCode::LadeFehler, "ladeFehler"),
            (ErrorCode::PlatteVoll, "platteVoll"),
        ];
        for (art, wort) in paare {
            let json = serde_json::to_string(&art).expect("serialisierbar");
            assert_eq!(
                json,
                format!("\"{wort}\""),
                "{art:?} heisst anders als erwartet"
            );
        }
    }

    /// Und der Code steht wirklich in der Nachricht, nicht nur im Typ.
    ///
    /// Kontrolle zum Test darueber: Der prueft die Schreibweise des
    /// Wertes. Dieser prueft, dass er ueberhaupt beim Empfaenger
    /// ankommt - ein `skip_serializing_if` am falschen Feld haette
    /// denselben Effekt wie ein Tippfehler.
    #[test]
    fn eine_fehlernachricht_traegt_ihren_code() {
        let nachricht = Event::Error {
            id: Some(7),
            code: ErrorCode::KeinAudio,
            message: "keine Ausgabe".into(),
        };
        let json = serde_json::to_string(&nachricht).expect("serialisierbar");
        assert!(
            json.contains(r#""code":"keinAudio""#),
            "code fehlt in {json}"
        );
        assert!(json.contains(r#""id":7"#), "id fehlt in {json}");
    }

    fn beispiel_kanalpegel() -> Kanalpegel {
        Kanalpegel {
            nach_fader: beispiel_pegel(),
            vor_fader: beispiel_pegel(),
        }
    }

    fn beispiel_pegel() -> Pegel {
        Pegel {
            spitze: 0.5,
            rms: 0.3,
            gehalten: 0.9,
        }
    }

    fn beispiel_ausgang(seed: f64) -> Ausgangsspitzen {
        Ausgangsspitzen {
            sample_peak: Spitzenstand {
                block: [seed, seed],
                gehalten: [seed + 1.0, seed + 1.0],
            },
            true_peak_4x: Spitzenstand {
                block: [seed + 2.0, seed + 2.0],
                gehalten: [seed + 3.0, seed + 3.0],
            },
            ungueltige_samples_block: 2,
            ungueltige_samples_gehalten: 7,
        }
    }

    /// Ein ruhender Audio-Bericht: kein Ton, keine Aufnahme, keine Fehler.
    ///
    /// Ausgangspunkt für Tests, die ein Feld verstellen und ansehen, was
    /// auf der Leitung ankommt.
    fn beispiel_status_audio() -> AudioStatus {
        AudioStatus {
            ton_an: false,
            stereo: None,
            stream_generation: 1,
            mono_vorschau: false,
            mono_abgriff: None,
            abtastrate: 48_000,
            kanaele: 2,
            puffer_frames: 480,
            periode_ms: 10.0,
            ausgabelatenz_ms: 21.3,
            vorrat_ms: 22.0,
            limiter_latenz_ms: 0.0,
            oversampling_latenz_ms: 0.0,
            master_modus: crate::audio::master::Mastermodus::Transparent,
            master_qualitaet: crate::audio::master::Masterqualitaet::Standard,
            master_qualitaetswechsel: false,
            master_oversampling_aktiv: false,
            master_vor_peak: 0.0,
            master_nach_peak: 0.0,
            limiter_reduktion_db: 0.0,
            last: 0.03,
            last_spitze: 0.11,
            xruns: 0,
            // Ruhiger Takt: keine Luecke, keine Dauer, kein Stau.
            takt: TaktStatus::default(),
            aufnahme_laeuft: false,
            aufnahme_id: None,
            aufnahme_frames: 0,
            aufnahme_verworfen: 0,
            master_aufnahme_verworfen: 0,
            aufnahme_dateien: 0,
            aufnahme_quelle: None,
            aufnahme_fehler: None,
            herzschlag: 42,
            verworfene_befehle: 0,
            entsorgung_gebremst: 0,
            muell_belegt_max: 0,
            fehler_zaehler: 0,
            letzter_fehler: None,
            // Ruhe: kein Ausfall, kein Grund.
            neuaufbau: NeuaufbauStatus::default(),
            master_ausgang: Ausgangsspitzen::default(),

            dateivorschau: None,
        }
    }

    fn beispiel_deck(d: DeckId) -> DeckStatus {
        DeckStatus {
            deck: d,
            gestellt: Default::default(),
            sequenzer: None,
            inhalt: Deckinhalt::Track,
            kanal_effekt: KanalEffektBericht::default(),
            hat_track: true,
            transport_angefordert: Some(0),
            transport_angewendet: Some(0),
            transport_messung: None,
            rest_messung: None,
            laeuft: false,
            am_ende: false,
            position_s: 1.5,
            dauer_s: 214.0,
            track_rate: 44_100,
            stream_unterlaeufe: 0,
            stream: StreamBericht::default(),
            hotcues: [None, Some(12.5), None, None, None, None, None, None],
            titel_marken: Vec::new(),
            titel_auch_auf: Vec::new(),
            cue_s: None,
            cue_haelt: false,
            pitch_prozent: 0.0,
            keylock: false,
            slip: false,
            slip_position_s: None,
            pitch_grenze: None,
            keylock_deckel: 0,
            effektive_bpm: Some(128.0),
            loop_an: true,
            loop_naht_sanft: false,
            loop_von_s: 4.0,
            loop_bis_s: 5.875,
            loop_von_frame: 192_000,
            loop_bis_frame: 282_000,
            transfer_quelle: None,
            loop_basis: Some(Loopbasis {
                art: LoopbasisArt::Grid,
                bpm: 128.0,
                beats: 4.0,
            }),
            pegel: beispiel_kanalpegel(),
            kanal_wirksam: None,
            sync_master: false,
            sync_dauer: false,
            sync_stueck: false,
            folgt_tempo: false,
            phasenfehler_ms: None,
        }
    }

    #[test]
    fn kanal_wirksam_steht_im_deckobjekt_und_fehlt_ohne_messung() {
        let ohne = serde_json::to_value(beispiel_deck(DeckId::A)).unwrap();
        assert!(
            ohne.get("kanalWirksam").is_none(),
            "ohne Messung kein Feld: {ohne}"
        );
        let mut d = beispiel_deck(DeckId::A);
        d.kanal_wirksam = Some(KanalWirksam {
            fader: 0.2,
            crossfader: 0.0,
            send: 1.0,
        });
        let mit = serde_json::to_value(d).unwrap();
        let w = &mit["kanalWirksam"];
        assert!((w["fader"].as_f64().unwrap() - 0.2).abs() < 1e-6, "{w}");
        assert_eq!(w["crossfader"].as_f64(), Some(0.0));
        assert_eq!(w["send"].as_f64(), Some(1.0));
        assert_eq!(w.as_object().map(|o| o.len()), Some(3), "{w}");
    }

    /// Zieht die drei Zustände eines Feldes aus einem `libSetzeAnalyse`.
    fn setze_analyse(json: &str) -> (Option<Option<f64>>, Option<Option<String>>) {
        match serde_json::from_str::<Command>(json).expect("gültiger Befehl") {
            Command::LibSetzeAnalyse { bpm, camelot, .. } => (bpm, camelot),
            anderes => panic!("falsche Variante: {anderes:?}"),
        }
    }

    #[test]
    fn drei_zustaende_je_feld_kommen_unterschieden_an() {
        // 1. Weggelassen — der Eintrag behält, was er hat.
        let (bpm, camelot) =
            setze_analyse(r#"{"type":"libSetzeAnalyse","id":1,"pfad":"C:/a.mp3"}"#);
        assert_eq!(bpm, None);
        assert_eq!(camelot, None);

        // 2. Ausdrücklich null — löschen.
        let (bpm, camelot) = setze_analyse(
            r#"{"type":"libSetzeAnalyse","id":1,"pfad":"C:/a.mp3","bpm":null,"camelot":null}"#,
        );
        assert_eq!(bpm, Some(None));
        assert_eq!(camelot, Some(None));

        // 3. Mit Wert — setzen.
        let (bpm, camelot) = setze_analyse(
            r#"{"type":"libSetzeAnalyse","id":1,"pfad":"C:/a.mp3","bpm":128.5,"camelot":"5A"}"#,
        );
        assert_eq!(bpm, Some(Some(128.5)));
        assert_eq!(camelot, Some(Some("5A".to_string())));

        // Die Felder sind einzeln steuerbar: Tempo gelöscht, Tonart nicht genannt.
        let (bpm, camelot) =
            setze_analyse(r#"{"type":"libSetzeAnalyse","id":1,"pfad":"C:/a.mp3","bpm":null}"#);
        assert_eq!(bpm, Some(None));
        assert_eq!(camelot, None);
    }

    #[test]
    fn bibliothekseintrag_traegt_von_hand_immer() {
        let e = BibliothekEintrag {
            pfad: "C:/a.mp3".to_string(),
            name: "a".to_string(),
            titel: None,
            interpret: None,
            album: None,
            dauer_s: None,
            bpm: Some(128.0),
            camelot: None,
            anker_s: None,
            intervall_s: None,
            schlaege_je_takt: None,
            bewertung: 0,
            farbe: None,
            tags: Vec::new(),
            von_hand: true,
        };
        let json = serde_json::to_string(&e).expect("serialisierbar");
        assert!(json.contains(r#""vonHand":true"#), "{json}");
        // Kontrolle: `false` fällt nicht weg — sonst könnte die Oberfläche
        // „nicht da" nicht von „nein" unterscheiden.
        let json = serde_json::to_string(&BibliothekEintrag {
            von_hand: false,
            ..e
        })
        .expect("serialisierbar");
        assert!(json.contains(r#""vonHand":false"#), "{json}");
        // Und die abwesenden Messwerte fehlen weiterhin ganz.
        assert!(!json.contains("camelot"), "{json}");
        // Dasselbe gilt für das Beatgrid: ohne Gitter kein Feld.
        assert!(!json.contains("ankerS"), "{json}");
        assert!(!json.contains("intervallS"), "{json}");
        assert!(!json.contains("schlaegeJeTakt"), "{json}");
    }

    /// Der Eintrag MIT Gitter trägt es camelCase auf der Leitung.
    ///
    /// Die Kontrolle zum Test darüber: Dort wird gezeigt, dass die Felder fehlen, wenn
    /// es nichts zu sagen gibt — hier, dass sie ankommen, wenn es etwas zu sagen gibt.
    #[test]
    fn bibliothekseintrag_traegt_das_gitter_camelcase() {
        let e = BibliothekEintrag {
            pfad: "C:/a.mp3".to_string(),
            name: "a".to_string(),
            titel: None,
            interpret: None,
            album: None,
            dauer_s: None,
            bpm: Some(128.0),
            camelot: None,
            anker_s: Some(0.9375),
            intervall_s: Some(0.46875),
            schlaege_je_takt: Some(4),
            bewertung: 0,
            farbe: None,
            tags: Vec::new(),
            von_hand: false,
        };
        let json = serde_json::to_string(&e).expect("serialisierbar");
        assert!(json.contains(r#""ankerS":0.9375"#), "{json}");
        assert!(json.contains(r#""intervallS":0.46875"#), "{json}");
        assert!(json.contains(r#""schlaegeJeTakt":4"#), "{json}");
    }

    #[test]
    fn setze_analyse_weist_tippfehler_ab() {
        // Kontrolle zur Toleranz oben: `default` macht fehlende Felder
        // erlaubt, ein falsch geschriebenes Feld bleibt trotzdem ein Fehler —
        // sonst verschwände es still (`deny_unknown_fields`).
        assert!(
            serde_json::from_str::<Command>(
                r#"{"type":"libSetzeAnalyse","id":1,"pfad":"C:/a.mp3","camelo":"5A"}"#
            )
            .is_err()
        );
        // Und der Pfad ist Pflicht.
        assert!(serde_json::from_str::<Command>(r#"{"type":"libSetzeAnalyse","id":1}"#).is_err());
    }

    #[test]
    fn deckbefehl_braucht_eine_deck_angabe() {
        let cmd: Command = serde_json::from_str(r#"{"type":"play","id":1,"deck":"b"}"#).unwrap();
        assert!(matches!(
            cmd,
            Command::Play {
                deck: DeckId::B,
                ..
            }
        ));

        // Ohne `deck` muss es fehlschlagen — sonst landet der Befehl blind auf A.
        let ohne: Result<Command, _> = serde_json::from_str(r#"{"type":"play","id":1}"#);
        assert!(ohne.is_err(), "deck darf nicht weggelassen werden können");
    }

    #[test]
    fn ladebefehl_wird_gelesen() {
        let cmd: Command =
            serde_json::from_str(r#"{"type":"loadTrack","id":9,"deck":"a","path":"C:/a/b.mp3"}"#)
                .unwrap();
        match cmd {
            Command::LoadTrack { id, deck, path } => {
                assert_eq!(id, 9);
                assert_eq!(deck, DeckId::A);
                assert_eq!(path, "C:/a/b.mp3");
            }
            anderes => panic!("erwartet LoadTrack, bekam {anderes:?}"),
        }
    }

    #[test]
    fn crossfader_wird_mit_kurve_gelesen() {
        let cmd: Command = serde_json::from_str(
            r#"{"type":"setCrossfader","id":1,"position":-0.5,"kurve":"club"}"#,
        )
        .unwrap();
        match cmd {
            Command::SetCrossfader {
                position, kurve, ..
            } => {
                assert!((position + 0.5).abs() < 1e-6);
                assert_eq!(kurve, Kurvenwahl::Club);
            }
            anderes => panic!("erwartet SetCrossfader, bekam {anderes:?}"),
        }
    }

    /// Fehlt `kurveWert`, bleibt er `None`: `Some(0.0)` wäre Exponent 1 und damit eine
    /// andere Kurve als die Raste `club`.
    #[test]
    fn ohne_die_formfelder_bleibt_der_crossfader_wie_er_war() {
        let cmd: Command = serde_json::from_str(
            r#"{"type":"setCrossfader","id":1,"position":0.25,"kurve":"club"}"#,
        )
        .unwrap();
        match cmd {
            Command::SetCrossfader {
                kurve,
                kurve_wert,
                cut_in,
                hamster,
                ..
            } => {
                assert_eq!(kurve_wert, None, "fehlendes Feld ist None, nicht 0,0");
                assert_eq!(cut_in, [0.0, 0.0]);
                assert!(!hamster);
                let form = xfade_form(kurve, kurve_wert, cut_in, hamster);
                assert_eq!(
                    crate::audio::dsp::gains_form(0.25, form),
                    crate::audio::dsp::gains_form(
                        0.25,
                        crate::audio::dsp::Form::fest(crate::audio::dsp::Kurve::Club)
                    )
                );
            }
            anderes => panic!("erwartet SetCrossfader, bekam {anderes:?}"),
        }
    }

    /// Und mit den Feldern kommen sie vollständig an.
    #[test]
    fn die_formfelder_werden_gelesen() {
        let cmd: Command = serde_json::from_str(
            r#"{"type":"setCrossfader","id":1,"position":0.0,"kurve":"club",
                "kurveWert":0.5,"cutIn":[0.2,0.1],"hamster":true}"#,
        )
        .unwrap();
        match cmd {
            Command::SetCrossfader {
                kurve_wert,
                cut_in,
                hamster,
                ..
            } => {
                assert_eq!(kurve_wert, Some(0.5));
                assert_eq!(cut_in, [0.2, 0.1]);
                assert!(hamster);
            }
            anderes => panic!("erwartet SetCrossfader, bekam {anderes:?}"),
        }
    }

    #[test]
    fn unbekannte_kurve_wird_abgelehnt() {
        let ergebnis: Result<Command, _> = serde_json::from_str(
            r#"{"type":"setCrossfader","id":1,"position":0.0,"kurve":"quatsch"}"#,
        );
        assert!(ergebnis.is_err());
    }

    /// Ein `schnittSpielen` mit genau einem Clip; `zusatz` kommt in den Clip.
    ///
    /// Ein Helfer statt vier fast gleicher Literale: Der Test darunter prüft
    /// ein Feld in vier Zuständen, und vier Kopien desselben Auftrags
    /// wären vier Gelegenheiten, versehentlich etwas anderes mitzuändern.
    fn schnitt_auftrag(zusatz: &str) -> Result<Command, serde_json::Error> {
        serde_json::from_str(&format!(
            r#"{{"type":"schnittSpielen","id":1,"tempo":120.0,"spuren":[],
                 "clips":[{{"pfad":"C:/m/a.wav","startTakt":0.0,
                            "laengeTakte":4.0{zusatz}}}]}}"#
        ))
    }

    /// Die Blendenkurve eines Clips über den Draht.
    ///
    /// Käme ohne die Felder `Linear` heraus, fiele jede bestehende Überlappung still um
    /// 3 dB.
    #[test]
    fn die_blendenkurve_kommt_optional_ueber_den_draht() {
        use crate::schnitt::Kurve;

        let Ok(Command::SchnittSpielen { clips, .. }) = schnitt_auftrag("") else {
            panic!("ein Auftrag ohne Kurvenfelder muss lesbar bleiben");
        };
        assert_eq!(clips[0].einblend_kurve, None, "fehlend heisst automatisch");
        assert_eq!(clips[0].ausblend_kurve, None);

        // Mit den Feldern, in der Schreibweise der Oberfläche.
        let gesetzt = r#","einblendKurve":"sKurve","ausblendKurve":"equalPower""#;
        let Ok(Command::SchnittSpielen { clips, .. }) = schnitt_auftrag(gesetzt) else {
            panic!("gesetzte Kurven muessen lesbar sein");
        };
        assert_eq!(clips[0].einblend_kurve, Some(Kurve::SKurve));
        assert_eq!(clips[0].ausblend_kurve, Some(Kurve::EqualPower));

        // `null` heisst dasselbe wie „fehlt" — so schickt es die Oberfläche.
        let Ok(Command::SchnittSpielen { clips, .. }) = schnitt_auftrag(r#","einblendKurve":null"#)
        else {
            panic!("null muss wie ein fehlendes Feld gelesen werden");
        };
        assert_eq!(clips[0].einblend_kurve, None);

        // Kontrolle: ein erfundener Name wird abgewiesen und nicht still zu „automatisch".
        // Sonst wäre ein Tippfehler eine stille Änderung des Klangs — und dieser Test
        // bestünde auch ohne die Felder.
        assert!(
            schnitt_auftrag(r#","einblendKurve":"gauss""#).is_err(),
            "ein erfundener Kurvenname muss auffallen"
        );
    }

    /// Ein `schnittSpielen` mit einer Spurliste; `spur` ist der Inhalt des einen Eintrags.
    fn schnitt_mit_spur(spur: &str) -> Result<Command, serde_json::Error> {
        serde_json::from_str(&format!(
            r#"{{"type":"schnittSpielen","id":1,"tempo":120.0,"spuren":[{{{spur}}}],
                 "clips":[{{"pfad":"C:/m/a.wav","startTakt":0.0,"laengeTakte":4.0}}]}}"#
        ))
    }

    /// `ziel` über den Draht: additiv, Vorgabe Schnittmix.
    #[test]
    fn ziel_kommt_optional_ueber_den_draht() {
        use crate::schnitt::Renderziel;
        let auftrag = |ziel: &str| -> Result<Command, serde_json::Error> {
            serde_json::from_str(&format!(
                r#"{{"type":"schnittRendern","id":1,"name":"x","tempo":120.0,"clips":[]{ziel}}}"#
            ))
        };
        let Ok(Command::SchnittRendern { ziel, .. }) = auftrag("") else {
            panic!("ein Auftrag ohne `ziel` muss lesbar bleiben");
        };
        assert_eq!(ziel, Renderziel::Schnittmix, "fehlend heisst Schnittmix");
        let Ok(Command::SchnittRendern { ziel, .. }) = auftrag(r#","ziel":"mastermix""#) else {
            panic!("`ziel: mastermix` muss lesbar sein");
        };
        assert_eq!(ziel, Renderziel::Mastermix);
        let Ok(Command::SchnittRendern { ziel, .. }) = auftrag(r#","ziel":"schnittmix""#) else {
            panic!("`ziel: schnittmix` muss lesbar sein");
        };
        assert_eq!(ziel, Renderziel::Schnittmix);
        assert!(
            auftrag(r#","ziel":"pult""#).is_err(),
            "ein unbekanntes Ziel wird abgewiesen, nicht still zum Schnittmix"
        );
    }

    #[test]
    fn checka_exportkomfort_ist_additiv_und_verlangt_booleans() {
        let basis = serde_json::json!({ "type": "schnittRendern", "id": 1, "name": "Mix", "tempo": 128.0, "clips": [] });
        for wert in [None, Some(false), Some(true)] {
            let mut json = basis.clone();
            if let Some(wert) = wert {
                json["wavInfo"] = wert.into();
                json["ordnerJeExport"] = wert.into();
            }
            let befehl: Command = serde_json::from_value(json).unwrap();
            let Command::SchnittRendern {
                wav_info,
                ordner_je_export,
                ..
            } = befehl
            else {
                panic!("falscher Befehl");
            };
            assert_eq!(wav_info, wert.unwrap_or(false));
            assert_eq!(ordner_je_export, wert.unwrap_or(false));
        }
        let mut falsch = basis;
        falsch["wavInfo"] = "ja".into();
        assert!(serde_json::from_value::<Command>(falsch).is_err());
    }

    /// `familie` ist per Vorgabe aus.
    #[test]
    fn familie_ist_additiv_und_per_vorgabe_aus() {
        let basis = serde_json::json!({ "type": "schnittRendern", "id": 1, "name": "Mix", "tempo": 128.0, "clips": [] });
        for (json_wert, erwartet) in [(None, false), (Some(false), false), (Some(true), true)] {
            let mut json = basis.clone();
            if let Some(wert) = json_wert {
                json["familie"] = serde_json::Value::Bool(wert);
            }
            let Ok(Command::SchnittRendern { familie, .. }) = serde_json::from_value(json) else {
                panic!("schnittRendern mit familie={json_wert:?} muss lesbar sein");
            };
            assert_eq!(familie, erwartet);
        }
        let mut falsch = basis;
        falsch["familie"] = "ja".into();
        assert!(serde_json::from_value::<Command>(falsch).is_err());
    }

    /// `spuren[].eingefroren` über den Draht: additiv, Vorgabe `false`.
    #[test]
    fn eingefroren_kommt_optional_ueber_den_draht() {
        let Ok(Command::SchnittSpielen { spuren, .. }) = schnitt_mit_spur(r#""db":-3.0,"pan":0.5"#)
        else {
            panic!("ein Auftrag ohne `eingefroren` muss lesbar bleiben");
        };
        assert!(!spuren[0].eingefroren, "fehlend heisst nicht eingefroren");
        // Die Vorgabe ist `false` — auch bei einer leeren Spur.
        let Ok(Command::SchnittSpielen { spuren, .. }) = schnitt_mit_spur("") else {
            panic!("eine leere Spur muss lesbar bleiben");
        };
        assert!(!spuren[0].eingefroren);
        let Ok(Command::SchnittSpielen { spuren, .. }) =
            schnitt_mit_spur(r#""db":-3.0,"pan":0.5,"eingefroren":true"#)
        else {
            panic!("`eingefroren` muss lesbar sein");
        };
        assert!(spuren[0].eingefroren);
        assert_eq!(
            (spuren[0].db, spuren[0].pan),
            (-3.0, 0.5),
            "die Stufe reist mit"
        );
        let Ok(Command::SchnittSpielen { spuren, .. }) = schnitt_mit_spur(r#""eingefroren":false"#)
        else {
            panic!("`eingefroren: false` muss lesbar sein");
        };
        assert!(!spuren[0].eingefroren);
        // Kontrolle: Ein Tippfehler wird abgewiesen, nicht still ignoriert.
        assert!(
            schnitt_mit_spur(r#""eingefrohren":true"#).is_err(),
            "ein Tippfehler im Feldnamen muss auffallen"
        );
    }

    /// Ein `schnittSpielen` mit einem Clip; `mehr` hängt weitere Felder hinter die drei Pflichtfelder.
    fn schnitt_mit_clip(mehr: &str) -> Result<Command, serde_json::Error> {
        serde_json::from_str(&format!(
            r#"{{"type":"schnittSpielen","id":1,"tempo":120.0,
                 "clips":[{{"pfad":"C:/m/a.wav","startTakt":0.0,"laengeTakte":4.0{mehr}}}]}}"#
        ))
    }

    /// `clips[].tonhoeheHalbtoene` und `tonhoeheModus` über den Draht: additiv, ohne Vorgabe.
    #[test]
    fn die_tonhoehe_der_clips_kommt_optional_ueber_den_draht() {
        use crate::schnitt::TonhoeheModus;
        let Ok(Command::SchnittSpielen { clips, .. }) = schnitt_mit_clip("") else {
            panic!("ein Clip ohne Tonhöhe muss lesbar bleiben");
        };
        assert_eq!(
            (clips[0].tonhoehe_halbtoene, clips[0].tonhoehe_modus),
            (None, None),
            "fehlend heisst: der Clip beschreibt seine Naht nicht"
        );
        let Ok(Command::SchnittSpielen { clips, .. }) =
            schnitt_mit_clip(r#","tonhoeheHalbtoene":-2.5,"tonhoeheModus":"dauer""#)
        else {
            panic!("Tonhöhe und Modus müssen lesbar sein");
        };
        assert_eq!(clips[0].tonhoehe_halbtoene, Some(-2.5));
        assert_eq!(clips[0].tonhoehe_modus, Some(TonhoeheModus::Dauer));
        let Ok(Command::SchnittSpielen { clips, .. }) =
            schnitt_mit_clip(r#","tonhoeheHalbtoene":0"#)
        else {
            panic!("`0` Halbtöne müssen lesbar sein");
        };
        assert_eq!(
            (clips[0].tonhoehe_halbtoene, clips[0].tonhoehe_modus),
            (Some(0.0), None),
            "0 ist ein Wert, kein Fehlen; ohne Modus gilt später die Vorgabe"
        );
        let Ok(Command::SchnittSpielen { clips, .. }) =
            schnitt_mit_clip(r#","tonhoeheModus":"geschwindigkeit""#)
        else {
            panic!("der Modus allein muss lesbar sein");
        };
        assert_eq!(
            clips[0].tonhoehe_modus,
            Some(TonhoeheModus::Geschwindigkeit)
        );
        // Kontrollen: Abgewiesen wird, was nicht genau dieses Feld ist.
        assert!(
            schnitt_mit_clip(r#","tonhoeheModus":"schnell""#).is_err(),
            "ein erfundener Modus muss auffallen"
        );
        assert!(
            schnitt_mit_clip(r#","tonhoeheHalbtoen":1"#).is_err(),
            "ein Tippfehler im Feldnamen muss auffallen"
        );
        assert!(
            schnitt_mit_clip(r#","tonhoeheHalbtoene":"hoch""#).is_err(),
            "keine Zahl, keine Tonhöhe"
        );
    }

    #[test]
    fn unbekanntes_feld_wird_abgelehnt() {
        let ergebnis: Result<Command, _> =
            serde_json::from_str(r#"{"type":"ping","id":7,"tippfehler":1}"#);
        assert!(ergebnis.is_err());
    }

    #[test]
    fn snake_case_auf_der_leitung_wird_abgelehnt() {
        let ergebnis: Result<Command, _> =
            serde_json::from_str(r#"{"type":"setGain","id":1,"gain_db":-6.0}"#);
        assert!(ergebnis.is_err());
    }

    #[test]
    fn ereignis_wird_als_camel_case_geschrieben() {
        let json = serde_json::to_string(&Event::Pong {
            id: 7,
            uptime_ms: 1423,
        })
        .unwrap();
        assert_eq!(json, r#"{"type":"pong","id":7,"uptimeMs":1423}"#);
    }

    #[test]
    fn schnitt_fertig_traegt_den_ausgabestand_additiv() {
        let json = serde_json::to_string(&Event::SchnittFertig {
            id: 42,
            pfad: "mix.wav".into(),
            dauer_s: 2.0,
            spitze: 1.5,
            dateien: vec![
                SchnittDatei {
                    endpruefung: None,
                    bibliothek: None,
                    pfad: "mix.wav".into(),
                    spur: None,
                    dauer_s: 2.0,
                    spitze_dbfs: 3.5,
                    format: Some("int16"),
                    begrenzte_frames: Some(12),
                    spitze_vor_begrenzung_dbfs: Some(3.5),
                    spitze_final_dbfs: Some(0.0),
                    true_peak_final_dbtp: Some(0.25),
                    render_herkunft: None,
                    beleg: None,
                    beleg_fehler: None,
                },
                SchnittDatei {
                    endpruefung: None,
                    bibliothek: None,
                    pfad: "mix.cue".into(),
                    spur: None,
                    dauer_s: 0.0,
                    spitze_dbfs: -120.0,
                    format: None,
                    begrenzte_frames: None,
                    spitze_vor_begrenzung_dbfs: None,
                    spitze_final_dbfs: None,
                    true_peak_final_dbtp: None,
                    render_herkunft: None,
                    beleg: None,
                    beleg_fehler: None,
                },
            ],

            master_auftrag: None,
            ziel: None,
            bereich: None,
        })
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let audio = &v["dateien"][0];
        assert_eq!(audio["format"], "int16", "{json}");
        assert_eq!(audio["begrenzteFrames"], 12, "{json}");
        assert_eq!(audio["spitzeVorBegrenzungDbfs"], 3.5, "{json}");
        assert_eq!(audio["spitzeFinalDbfs"], 0.0, "{json}");
        assert_eq!(audio["truePeakFinalDbtp"], 0.25, "{json}");
        assert_eq!(audio["pfad"], "mix.wav", "{json}");
        assert_eq!(audio["spitzeDbfs"], 3.5, "{json}");
        let cue = v["dateien"][1].as_object().unwrap();
        for neu in [
            "format",
            "begrenzteFrames",
            "spitzeVorBegrenzungDbfs",
            "spitzeFinalDbfs",
            "truePeakFinalDbtp",
        ] {
            assert!(
                !cue.contains_key(neu),
                "{neu} gehört nicht ins Cue-Sheet: {json}"
            );
        }
        assert_eq!(v["spitze"], 1.5, "{json}");
        // Ohne Beleg, Ziel und Bereich steht davon nichts auf dem Draht.
        for neu in ["ziel", "bereich"] {
            assert!(v.get(neu).is_none(), "{neu} ohne Wert: {json}");
        }
        assert!(
            audio.get("beleg").is_none() && audio.get("belegFehler").is_none(),
            "{json}"
        );
    }

    /// Die Namen sind die des Drahts (camelCase); ein Beleg ohne Ton (Cue-Sheet) trägt nur Art und Bytes.
    #[test]
    fn schnitt_fertig_nennt_ziel_bereich_und_beleg() {
        let datei =
            |pfad: &str, beleg: Option<Dateibeleg>, beleg_fehler: Option<String>| SchnittDatei {
                endpruefung: None,
                pfad: pfad.into(),
                spur: None,
                dauer_s: 4.0,
                spitze_dbfs: -6.0,
                format: None,
                begrenzte_frames: None,
                spitze_vor_begrenzung_dbfs: None,
                spitze_final_dbfs: None,
                true_peak_final_dbtp: None,
                render_herkunft: None,
                beleg,
                beleg_fehler,
                bibliothek: None,
            };
        let json = serde_json::to_string(&Event::SchnittFertig {
            id: 7,
            pfad: "mix.wav".into(),
            dauer_s: 4.0,
            spitze: 0.5,
            dateien: vec![
                datei(
                    "mix.wav",
                    Some(Dateibeleg {
                        art: "wav",
                        bytes: 1_536_044,
                        frames: Some(192_000),
                        abtastrate: Some(48_000),
                        kanaele: Some(2),
                        bits: Some(32),
                    }),
                    None,
                ),
                datei(
                    "mix.cue",
                    Some(Dateibeleg {
                        art: "cue",
                        bytes: 120,
                        frames: None,
                        abtastrate: None,
                        kanaele: None,
                        bits: None,
                    }),
                    None,
                ),
                datei("weg.wav", None, Some("weg.wav: Datei nicht lesbar".into())),
            ],
            master_auftrag: None,
            ziel: Some("mastermix"),
            bereich: Some(SchnittBereichBeleg {
                von_takt: 1.0,
                bis_takt: 3.0,
            }),
        })
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["ziel"], "mastermix", "{json}");
        assert_eq!(v["bereich"]["vonTakt"], 1.0, "{json}");
        assert_eq!(v["bereich"]["bisTakt"], 3.0, "{json}");
        let mix = &v["dateien"][0]["beleg"];
        assert_eq!(mix["art"], "wav", "{json}");
        assert_eq!(mix["bytes"], 1_536_044, "{json}");
        assert_eq!(mix["frames"], 192_000, "{json}");
        assert_eq!(mix["abtastrate"], 48_000, "{json}");
        assert_eq!(mix["kanaele"], 2, "{json}");
        assert_eq!(mix["bits"], 32, "{json}");
        let cue = v["dateien"][1]["beleg"].as_object().unwrap();
        assert_eq!(cue.len(), 2, "nur Art und Bytes beim Cue-Sheet: {json}");
        assert!(v["dateien"][2].get("beleg").is_none(), "{json}");
        assert_eq!(
            v["dateien"][2]["belegFehler"], "weg.wav: Datei nicht lesbar",
            "{json}"
        );
    }

    #[test]
    fn fehler_ohne_id_laesst_das_feld_weg() {
        let json = serde_json::to_string(&Event::Error {
            id: None,
            code: ErrorCode::BadRequest,
            message: "kaputt".into(),
        })
        .unwrap();
        assert!(!json.contains("\"id\""), "id sollte fehlen: {json}");
        assert!(json.contains(r#""code":"badRequest""#), "{json}");
    }

    /// Der Statusbericht traegt genau so viele Decks, wie Kanaele laufen.
    #[test]
    fn schnitt_spielen_und_transport_werden_gelesen() {
        let c: Command = serde_json::from_str(
            r#"{"type":"schnittSpielen","id":7,"tempo":120,"clips":[{"pfad":"a.wav","startTakt":0,"laengeTakte":1}],"abTakt":2.5}"#,
        )
        .unwrap();
        let Command::SchnittSpielen {
            id,
            tempo,
            clips,
            spuren,
            master_db,
            ab_takt,

            tempo_karte: None,
            kanonisch: None,
        } = c
        else {
            panic!("kein schnittSpielen");
        };
        assert_eq!((id, tempo, clips.len()), (7, 120.0, 1));
        assert!(spuren.is_empty());
        assert_eq!(master_db, 0.0);
        assert_eq!(ab_takt, Some(2.5));

        let t: Command = serde_json::from_str(
            r#"{"type":"schnittTransport","id":8,"aktion":"springen","takt":4}"#,
        )
        .unwrap();
        assert!(matches!(
            t,
            Command::SchnittTransport {
                id: 8,
                aktion: SchnittAktion::Springen,
                takt: Some(x),
                ..
            } if x == 4.0
        ));
        // Die Schleife: zwei Arme, `loopAus` mit ausgeschriebenem Namen.
        let l: Command = serde_json::from_str(
            r#"{"type":"schnittTransport","id":9,"aktion":"loop","von":0,"bis":4}"#,
        )
        .unwrap();
        assert!(matches!(
            l,
            Command::SchnittTransport {
                aktion: SchnittAktion::Loop,
                von: Some(a),
                bis: Some(b),
                ..
            } if a == 0.0 && b == 4.0
        ));
        let la: Command =
            serde_json::from_str(r#"{"type":"schnittTransport","id":10,"aktion":"loopAus"}"#)
                .unwrap();
        assert!(matches!(
            la,
            Command::SchnittTransport {
                aktion: SchnittAktion::LoopAus,
                von: None,
                bis: None,
                ..
            }
        ));
        // Scrubbing: `scrub` trägt den Takt, `scrubAus` darf ihn tragen.
        // Beide Namen sind ausgeschrieben — `scrubaus` stünde sonst allein
        // gegen jedes andere Wort auf der Leitung.
        let sc: Command = serde_json::from_str(
            r#"{"type":"schnittTransport","id":11,"aktion":"scrub","takt":2.5}"#,
        )
        .unwrap();
        assert!(matches!(
            sc,
            Command::SchnittTransport {
                aktion: SchnittAktion::Scrub,
                takt: Some(t),
                ..
            } if t == 2.5
        ));
        let sa: Command = serde_json::from_str(
            r#"{"type":"schnittTransport","id":12,"aktion":"scrubAus","takt":3.0}"#,
        )
        .unwrap();
        assert!(matches!(
            sa,
            Command::SchnittTransport {
                aktion: SchnittAktion::ScrubAus,
                takt: Some(t),
                ..
            } if t == 3.0
        ));
        let sa2: Command =
            serde_json::from_str(r#"{"type":"schnittTransport","id":13,"aktion":"scrubAus"}"#)
                .unwrap();
        assert!(matches!(
            sa2,
            Command::SchnittTransport {
                aktion: SchnittAktion::ScrubAus,
                takt: None,
                ..
            }
        ));
        // Kontrolle: Kleinschreibung ist kein gültiger Name - sonst
        // bestünde der Test auch, wenn `rename` verschwände.
        assert!(
            serde_json::from_str::<Command>(
                r#"{"type":"schnittTransport","id":14,"aktion":"scrubaus"}"#
            )
            .is_err()
        );
        let p: Command =
            serde_json::from_str(r#"{"type":"schnittTransport","id":8,"aktion":"play"}"#).unwrap();
        assert!(matches!(
            p,
            Command::SchnittTransport {
                aktion: SchnittAktion::Play,
                takt: None,
                ..
            }
        ));
        // Eine unbekannte Aktion ist ein Lesefehler, kein stiller Play.
        assert!(
            serde_json::from_str::<Command>(
                r#"{"type":"schnittTransport","id":8,"aktion":"rueckwaerts"}"#
            )
            .is_err()
        );
        let e: Command = serde_json::from_str(r#"{"type":"schnittEntladen","id":9}"#).unwrap();
        assert_eq!(e.id(), 9);
    }

    /// Additiv: Eine Oberfläche, die sie nicht kennt, sieht nichts.
    #[test]
    fn die_zaehler_der_entsorgung_stehen_nur_ueber_null_auf_dem_draht() {
        let mut a = beispiel_status_audio();
        let json = serde_json::to_value(&a).expect("serialisierbar");
        assert!(
            json.get("entsorgungGebremst").is_none() && json.get("muellBelegtMax").is_none(),
            "bei null fehlen beide Schlüssel"
        );
        a.entsorgung_gebremst = 3;
        a.muell_belegt_max = 5;
        let json = serde_json::to_value(&a).expect("serialisierbar");
        assert_eq!(json["entsorgungGebremst"], 3);
        assert_eq!(json["muellBelegtMax"], 5);
        // Nur einer über null: Der andere fehlt weiter.
        a.entsorgung_gebremst = 0;
        let json = serde_json::to_value(&a).expect("serialisierbar");
        assert!(json.get("entsorgungGebremst").is_none());
        assert_eq!(json["muellBelegtMax"], 5);
    }

    #[test]
    fn schnitt_status_traegt_camel_case() {
        let json = serde_json::to_string(&SchnittStatus {
            annahme: None,
            befehl_nummer: 0,
            pcm_epoche: 0,
            laeuft: true,
            frame: 96_000,
            takt: 1.0,
            frames: 288_000,
            unterlauf: 0,
            vorrat_min: None,
            epoche: 3,
            schleife: None,
            spuren: SchnittSpurStaende::default(),
            kette: None,
        })
        .unwrap();
        assert_eq!(
            json,
            r#"{"laeuft":true,"frame":96000,"takt":1.0,"frames":288000,"unterlauf":0,"epoche":3,"loop":null}"#
        );
        // Mit Schleife: das Feld heisst auf der Leitung `loop`, in Takten.
        let mit = serde_json::to_string(&SchnittStatus {
            annahme: None,
            befehl_nummer: 0,
            pcm_epoche: 0,
            laeuft: true,
            frame: 0,
            takt: 0.0,
            frames: 288_000,
            unterlauf: 0,
            vorrat_min: None,
            epoche: 3,
            schleife: Some(SchnittSchleife { von: 1.0, bis: 3.0 }),
            spuren: SchnittSpurStaende::default(),
            kette: None,
        })
        .unwrap();
        assert!(mit.ends_with(r#""loop":{"von":1.0,"bis":3.0}}"#), "{mit}");
        // Die Spuren mit Pegelfahrt stehen als Liste da — Istwert, Sollwert, Schreiber —, und fehlen, solange
        // keine eine hat (die zwei Berichte oben).
        let spuren = serde_json::to_string(&SchnittStatus {
            annahme: None,
            befehl_nummer: 0,
            pcm_epoche: 0,
            laeuft: true,
            frame: 0,
            takt: 0.0,
            frames: 288_000,
            unterlauf: 0,
            vorrat_min: None,
            epoche: 3,
            schleife: None,
            spuren: SchnittSpurStaende::aus([
                SchnittSpurStand {
                    spur: 0,
                    wert: 0.625,
                    soll: 0.5,
                    schreiber: "hand",
                },
                SchnittSpurStand {
                    spur: 2,
                    wert: 1.0,
                    soll: 1.0,
                    schreiber: "fahrt",
                },
            ]),
            kette: None,
        })
        .unwrap();
        assert!(
            spuren.contains(
                r#""spuren":[{"spur":0,"wert":0.625,"soll":0.5,"schreiber":"hand"},{"spur":2,"wert":1.0,"soll":1.0,"schreiber":"fahrt"}]"#
            ),
            "{spuren}"
        );
        assert!(
            !json.contains("spuren") && !mit.contains("spuren"),
            "ohne Spuren mit Fahrt fehlt das Feld"
        );
    }

    #[test]
    fn status_traegt_beide_decks_und_den_master() {
        let json = serde_json::to_string(&Event::Status {
            bibliothek_analyse: BibliothekAnalyseStand::default(),
            audio: AudioStatus {
                ton_an: false,
                stereo: None,
                stream_generation: 1,
                mono_vorschau: false,
                mono_abgriff: None,
                abtastrate: 48_000,
                kanaele: 2,
                puffer_frames: 480,
                periode_ms: 10.0,
                ausgabelatenz_ms: 21.3,
                vorrat_ms: 22.0,
                limiter_latenz_ms: 0.0,
                oversampling_latenz_ms: 0.0,
                master_qualitaet: crate::audio::master::Masterqualitaet::Standard,
                master_modus: crate::audio::master::Mastermodus::Transparent,
                master_qualitaetswechsel: false,
                master_oversampling_aktiv: false,
                master_vor_peak: 0.0,
                master_nach_peak: 0.0,
                limiter_reduktion_db: 0.0,
                last: 0.03,
                last_spitze: 0.11,
                xruns: 0,
                takt: TaktStatus::default(),
                aufnahme_laeuft: false,
                aufnahme_id: None,
                aufnahme_frames: 0,
                aufnahme_verworfen: 0,
                master_aufnahme_verworfen: 0,
                aufnahme_dateien: 0,
                // Nichts laeuft, also steht auch keine Quelle da. Dass das Feld dann fehlt und bei
                // laufender Aufnahme sein Wort traegt, misst
                // `die_aufnahmequelle_steht_nur_im_bericht_wenn_etwas_laeuft`.
                aufnahme_quelle: None,
                // Nichts kaputt, also fehlt auch der Grund.
                aufnahme_fehler: None,
                herzschlag: 42,
                verworfene_befehle: 0,
                entsorgung_gebremst: 0,
                muell_belegt_max: 0,
                fehler_zaehler: 0,
                letzter_fehler: None,
                // Ruhe: kein Ausfall, kein Grund.
                neuaufbau: NeuaufbauStatus::default(),
                master_ausgang: beispiel_ausgang(0.50),

                dateivorschau: None,
            },
            // `vec!` statt Feld: Auf der Leitung stehen nur die aktiven Kanaele, und die
            // Vorgabe sind zwei.
            decks: vec![beispiel_deck(DeckId::A), beispiel_deck(DeckId::B)],
            schnitt: None,
            sequenzer: SequenzerStatus {
                spielweisen: vec![
                    crate::server::state::SeqSpielstand::default();
                    crate::audio::ALT_SPURBREITE
                ],
                clip_ausschnitte: Vec::new(),
                laeuft: true,
                // Der Groove steht auf der Vorgabe: gerade und still.
                swing: crate::audio::SWING_VORGABE,
                humanize_ms: 0.0,
                humanize_velocity: 0.0,
                // Ratchets und Choke auf der Vorgabe: einmal auslösen, keine Gruppe.
                ratchets: vec![
                    [crate::audio::RATCHET_VORGABE; crate::audio::SCHRITTE];
                    crate::audio::ALT_SPURBREITE
                ],
                choke: vec![0; crate::audio::ALT_SPURBREITE],
                klaenge: (0..crate::audio::ALT_SPURBREITE)
                    .map(|i| crate::audio::Klangart::vorgabe(i).name())
                    .collect(),
                klang_werte: vec![
                    crate::audio::KlangParam::vorgaben();
                    crate::audio::ALT_SPURBREITE
                ],
                presets: vec![None; crate::audio::ALT_SPURBREITE],
                // Platz 0 traegt Kick und Snare - genug, um zu sehen, dass
                // die Bits an der richtigen Stelle stehen.
                belegung: 0b11,
                // Ein Clip auf der Kick - genug, um zu sehen, dass Maske
                // und Beschriftung getrennt ueber die Leitung gehen.
                clips: 0b1,
                clips_hoch: 0,
                clip_namen: vec![Some("kick.wav".to_string()), None, None, None],
                schritt: 3,
                bpm: 128.0,
                note: 36,
                muster: vec![[false; crate::audio::SCHRITTE]; crate::audio::ALT_SPURBREITE],
                noten: [36; crate::audio::SCHRITTE],
                noten_stimmen: vec![[36; crate::audio::SCHRITTE]; crate::audio::ALT_SPURBREITE],
                ketten_laenge: 0,
                kette: Vec::new(),
                stimmen: crate::audio::VORGABE_STIMMEN as u8,
                belegung_plaetze: [0; crate::audio::SLOTS],
                belegung_plaetze_hoch: [0; crate::audio::SLOTS],
                gates: [1; crate::audio::SCHRITTE],
                velocity: vec![
                    [crate::audio::VELOCITY_VORGABE; crate::audio::SCHRITTE];
                    crate::audio::ALT_SPURBREITE
                ],
                automation: crate::audio::Automation::default().into(),
                platz: 0,
                klingt: 0,
                glied: None,
                durchlauf: None,

                kanalzug: Default::default(),
            },
            master: beispiel_pegel(),
            effekt: EffektBericht {
                typ: EffektWahl::Echo,
                send: 0.0,
                beats: 0.5,
                bpm: 128.0,
                laenge: 2.0,
                daempfung: 0.5,
            },
            cue: CueStatus {
                pegel: Pegel {
                    spitze: 0.25,
                    rms: 0.2,
                    gehalten: 0.4,
                },
                unterlauf: 0,
                ueberlauf: 0,
                ausgleich: 12,
                ausgang: beispiel_ausgang(0.20),
                fehler: None,
                notbremse: 0,
                einschwingen: 2016,
                luecke_max_us: 10_000,
                luecke_max_betrieb_us: 9_875,
            },
            // Der Booth daneben. Absichtlich mit Zahlen, die sich vom Cue unterscheiden: Zwei
            // Nullen nebeneinander bewiesen nicht, dass die Felder auch getrennt ankommen.
            booth: BoothStatus {
                unterlauf: 7,
                ueberlauf: 3,
                ausgleich: 5,
                ausgang: beispiel_ausgang(0.70),
                fehler: None,
                notbremse: 1,
                einschwingen: 1440,
                luecke_max_us: 62_500,
                luecke_max_betrieb_us: 41_250,
            },
            // Und der Mikrofon-Eingang, ebenfalls mit eigenen Zahlen: 44,1 kHz mono gegen 48
            // kHz stereo an der Ausgabe. Zwei gleiche Raten nebeneinander bewiesen nicht, dass
            // der Eingang seine eigene traegt.
            mic: MikroStatus {
                aktiv: true,
                geraet: Some("Mikrofon (USB)".to_string()),
                rate: 44_100,
                kanaele: 1,
                pegel: Pegel {
                    spitze: 0.31,
                    rms: 0.08,
                    gehalten: 0.44,
                },
                latenz_ms: 41.25,
                periode_ms: Some(10.5),
                unterlauf: 0,
                ueberlauf: 5,
                verworfen: 2,
                // Mithoeren auf die Anlage, aber nicht auf den Kopfhoerer - zwei verschiedene
                // Werte, damit ein vertauschtes Feldpaar auffiele.
                mithoeren_anlage: true,
                mithoeren_kopfhoerer: false,
                mithoeren_db: -6.0,
                mithoeren_fehler: None,
                fehler: None,
            },
            rechner: Some(RechnerStatus {
                pegel: Pegel {
                    spitze: 0.27,
                    rms: 0.05,
                    gehalten: 0.91,
                },
                luecken: 3,
            }),
            // Und die Wellen-Schleuse. Wieder eigene Zahlen, aus demselben Grund wie beim
            // Booth: Fuenf Nullen nebeneinander bewiesen nicht, dass die Felder getrennt
            // ankommen.
            wellen: WellenStatus {
                decodes: 9,
                ressourcen_laeufe: 5,
                treffer: 41,
                in_flight: 2,
                wartend: 6,
                cache_bytes: 12_345_678,
                zusammengefasst: true,
                // Und die zwei des Steuerpfads - wieder eigene Zahlen, aus demselben Grund.
                befehle_offen: 3,
                befehle_abgewiesen: 7,
                haushalt: None,
                performance_profile: None,
            },
            ereignisse: Some(EreignisStatus {
                stream_epoche: 4,
                geraeteframe: 96_000,
                plan_unterlaeufe: 1,
                spaete_ereignisse: 2,
                rueckgabe_parkierungen: 3,
                planungsfehler: 0,
                vorgefuellte_pakete: 11,
                dienst_beendet: false,
            }),
            seq_positionen: vec![
                crate::audio::EreignisPosition {
                    adresse: 255,
                    stream_epoche: 4,
                    zeitlinien_epoche: 7,
                    geraeteframe: 96_000,
                    position: crate::projekt::MusicalTime {
                        tick: 480,
                        sub_tick: 17,
                    },
                    umlauf: 3,
                    durchlauf: 5,
                    kreis: None,
                }
                .into(),
            ],
            seq_aufnahme: None,
            // Niemand hat eine Stimme gewählt: Das Feld fehlt.
            seq_stimmwahl: crate::server::stimmwahl::StimmwahlBericht::default(),
            griffe: crate::server::griffe::GriffBericht::default(),
            // Ein laufender Export: Der Bericht trägt seine Nummer, Art, Anteil und Sitzung. (Die Art ist hier
            // `muster`: Dieser Test verlangt weiter unten, dass das Wort „schnitt“ im Bericht fehlt,
            // solange keine Fläche im Abspielkopf liegt — `art: "schnitt"` träfe diese Prüfung.)
            exporte: vec![ExportStatus {
                export_id: 7,
                art: ExportArt::Muster,
                anteil: 0.25,
                sitzung: 3,
                auftrag: 12,
                abbruch: false,
            }],
            marken_offen: None,
        })
        .unwrap();
        assert!(
            !json.contains("markenOffen"),
            "ohne offene Marken fehlt das Feld: {json}"
        );
        assert!(
            json.contains(r#""exporte":[{"exportId":7,"art":"muster","anteil":0.25,"sitzung":3,"auftrag":12}]"#),
            "der laufende Export steht im Bericht (ohne `abbruch`, solange keiner angefordert ist): {json}"
        );
        assert!(json.contains(r#""deck":"a""#), "{json}");
        // camelCase auf der Leitung, wie jedes andere Feld auch.
        assert!(
            json.contains(r#""wellen":{"decodes":9,"ressourcenLaeufe":5,"treffer":41,"inFlight":2,"wartend":6,"cacheBytes":12345678,"zusammengefasst":true,"befehleOffen":3,"befehleAbgewiesen":7}"#),
            "die Wellen-Schleuse steht im Bericht: {json}"
        );
        // Und die acht Zaehler des Planpfads daneben.
        assert!(
            json.contains(r#""ereignisse":{"streamEpoche":4,"geraeteframe":96000,"planUnterlaeufe":1,"spaeteEreignisse":2,"rueckgabeParkierungen":3,"planungsfehler":0,"vorgefuelltePakete":11,"dienstBeendet":false}"#),
            "der Planpfad steht im Bericht: {json}"
        );
        assert!(json.contains(r#""deck":"b""#), "{json}");
        assert!(json.contains(r#""master":{"spitze":0.5"#), "{json}");
        assert!(json.contains(r#""gehalten":0.9"#), "{json}");
        let gelesen: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            gelesen["seqPositionen"],
            serde_json::json!([{
                "adresse":255,"streamEpoche":4,"zeitlinienEpoche":7,"geraeteframe":96000,
                "position":{"tick":480,"subTick":17},"umlauf":3,"durchlauf":5
            }]),
            "der bestätigte Abspielkopf behält Adresse, beide Epochen und Unterticks"
        );
        assert_eq!(
            gelesen["audio"]["masterAusgang"]["samplePeak"]["block"][0], 0.5,
            "finaler Master-Sample-Peak: {json}"
        );
        assert_eq!(
            gelesen["audio"]["masterAusgang"]["truePeak4x"]["gehalten"][0], 3.5,
            "gehaltener 4x-True-Peak des Masters: {json}"
        );
        assert!(
            gelesen.get("schnitt").is_none(),
            "ohne Fläche fehlt das Feld: {json}"
        );
        assert!(
            gelesen.get("seqStimmwahl").is_none(),
            "ohne Wahl und Meldung fehlt das Feld: {json}"
        );

        // Zwei Decks, nicht sechzehn: Die Leitung traegt nur die aktiven.
        // Ohne diese Zeile waere der Unterschied zwischen "gekuerzt" und
        // "voll" genau der, den niemand bemerkt - bis die Oberflaeche
        // vierzehn leere Decks zeichnet.
        let anzahl = gelesen["decks"].as_array().map(Vec::len).unwrap_or(0);
        assert_eq!(anzahl, 2, "der Bericht traegt genau die aktiven Kanaele");

        // Und der Booth-Weg mit seinen zwei eigenen Zählern.
        assert_eq!(gelesen["booth"]["unterlauf"], 7);
        assert_eq!(gelesen["booth"]["ueberlauf"], 3);
        assert_eq!(gelesen["booth"]["ausgleich"], 5, "additiv: {json}");
        assert!(
            gelesen["booth"].get("pegel").is_none(),
            "der Booth hat keine Pegelanzeige: {json}"
        );
        assert_eq!(
            gelesen["booth"]["ausgang"]["samplePeak"]["block"][0], 0.7,
            "Booth-Ausgang ist vom Master getrennt: {json}"
        );
        // Die Diagnose des zweiten Streams: je Bus eigene Zahlen, in camelCase.
        assert_eq!(gelesen["booth"]["notbremse"], 1, "{json}");
        assert_eq!(gelesen["booth"]["einschwingen"], 1440, "{json}");
        assert_eq!(gelesen["booth"]["lueckeMaxUs"], 62_500, "{json}");
        assert_eq!(gelesen["cue"]["einschwingen"], 2016, "{json}");
        assert_eq!(gelesen["cue"]["lueckeMaxUs"], 10_000, "{json}");
        // Die Lücke im Betrieb: ein eigenes Feld je Bus, neben der Lücke samt Anlauf.
        assert_eq!(gelesen["cue"]["lueckeMaxBetriebUs"], 9_875, "{json}");
        assert_eq!(gelesen["booth"]["lueckeMaxBetriebUs"], 41_250, "{json}");
        assert!(
            json.contains(r#""booth":{"unterlauf":7,"ueberlauf":3,"ausgleich":5,"#),
            "die drei Zähler bleiben am Stück: {json}"
        );

        // Der Kopfhörerweg steht additiv daneben — Pegel und die drei Driftzähler, in
        // camelCase wie alles andere.
        assert!(json.contains(r#""cue":{"pegel":{"spitze":0.25"#), "{json}");
        assert_eq!(gelesen["cue"]["unterlauf"], 0);
        assert_eq!(gelesen["cue"]["ueberlauf"], 0);
        // Und der Ausgleichszaehler daneben. Eine eigene Zahl, nicht noch eine Null: Zwei
        // Nullen nebeneinander bewiesen nicht, dass das Feld ueberhaupt ankommt.
        assert_eq!(gelesen["cue"]["ausgleich"], 12, "additiv: {json}");
        assert_eq!(
            gelesen["cue"]["ausgang"]["truePeak4x"]["block"][0], 2.2,
            "Cue-Ausgang traegt seinen eigenen 4x-Peak: {json}"
        );

        // Und der Mikrofon-Eingang: Er traegt seine eigene Rate und Kanalzahl, nicht die
        // der Ausgabe. Genau das ist der Punkt - eine Mono-Aufnahme mit 44,1 kHz neben
        // einer Stereo-Summe mit 48.
        assert_eq!(gelesen["mic"]["aktiv"], true);
        assert_eq!(gelesen["mic"]["geraet"], "Mikrofon (USB)");
        assert_eq!(gelesen["mic"]["rate"], 44_100);
        assert_eq!(gelesen["mic"]["kanaele"], 1);
        assert_ne!(
            gelesen["mic"]["rate"], gelesen["audio"]["abtastrate"],
            "der Eingang darf mit einer anderen Rate laufen als die Ausgabe"
        );
        assert_eq!(gelesen["mic"]["latenzMs"], 41.25, "camelCase: {json}");
        assert_eq!(gelesen["mic"]["periodeMs"], 10.5);
        assert_eq!(gelesen["mic"]["pegel"]["gehalten"], 0.44);
        assert_eq!(gelesen["mic"]["ueberlauf"], 5);
        assert_eq!(gelesen["mic"]["verworfen"], 2);
        assert!(
            gelesen["mic"].get("fehler").is_none(),
            "ohne Grund steht dort nichts: {json}"
        );
        assert_eq!(gelesen["rechner"]["pegel"]["gehalten"], 0.91);
        assert_eq!(gelesen["rechner"]["luecken"], 3);

        // Ohne Eingang steht das Feld trotzdem da - mit Nullen, ohne Geraet.
        // Ein Feld, das mal fehlt und mal nicht, zwingt jede Oberflaeche zu
        // einer Fallunterscheidung, die nichts traegt.
        let leer = serde_json::to_string(&MikroStatus::default()).unwrap();
        assert!(leer.contains(r#""aktiv":false"#), "{leer}");
        assert!(leer.contains(r#""rate":0"#), "{leer}");
        assert!(!leer.contains("geraet"), "ohne Geraet kein Feld: {leer}");
        assert!(!leer.contains("periodeMs"), "ohne Block keine Zahl: {leer}");
    }

    /// Woraus aufgenommen wird, steht im Bericht.
    ///
    /// Ohne dieses Feld wüsste eine Oberfläche nur, was sie selbst gestartet hat: Nach
    /// einem Neuladen oder in einem zweiten Fenster stünde dort „Master", während zwei
    /// Dateien laufen. Und läuft nichts, fehlt das Feld — kein Wort für etwas, das es
    /// nicht gibt.
    #[test]
    fn die_aufnahmequelle_steht_nur_im_bericht_wenn_etwas_laeuft() {
        let mut a = beispiel_status_audio();
        a.aufnahme_laeuft = true;
        a.aufnahme_quelle = Some(Aufnahmequelle::Beides);
        let json = serde_json::to_string(&a).unwrap();
        assert!(
            json.contains(r#""aufnahmeQuelle":"beides""#),
            "camelCase und dasselbe Wort wie in recStart: {json}"
        );

        // Die Kontrolle: Ohne laufende Aufnahme steht dort nichts.
        let still = serde_json::to_string(&beispiel_status_audio()).unwrap();
        assert!(
            !still.contains("aufnahmeQuelle"),
            "was nicht laeuft, hat keine Quelle: {still}"
        );

        // Und die vier Wörter sind dieselben, die `recStart` versteht -
        // sonst hiesse dasselbe auf dem Hin- und dem Rueckweg anders.
        for (q, wort) in [
            (Aufnahmequelle::Master, "master"),
            (Aufnahmequelle::Mikrofon, "mikrofon"),
            (Aufnahmequelle::Beides, "beides"),
            (Aufnahmequelle::Rechner, "rechner"),
        ] {
            assert_eq!(serde_json::to_string(&q).unwrap(), format!("\"{wort}\""));
        }
    }

    /// Die Kontrolle steht daneben. Ohne sie bestünde der Test auch dann,
    /// wenn das Feld ab sofort immer mitginge — und eine ruhige Aufnahme
    /// trüge einen leeren roten Kasten.
    #[test]
    fn der_grund_einer_gestorbenen_aufnahme_steht_im_bericht() {
        let mut a = beispiel_status_audio();
        a.aufnahme_laeuft = true;
        a.aufnahme_fehler = Some("Die Aufnahme schreibt nicht mehr mit".into());
        let json = serde_json::to_string(&a).unwrap();
        assert!(
            json.contains(r#""aufnahmeFehler":"Die Aufnahme schreibt nicht mehr mit""#),
            "camelCase und der ganze Satz, unveraendert: {json}"
        );
        // Und `aufnahmeLaeuft` bleibt daneben wahr: Der Griff steht noch im
        // Zustand, nur `recStop` schliesst ihn. Ein Feld, das das eine gegen
        // das andere tauscht, liesse die Datei offen.
        assert!(
            json.contains(r#""aufnahmeLaeuft":true"#),
            "der Griff steht noch, das Feld sagt nur, dass er nichts mehr schreibt: {json}"
        );

        // Kontrolle: Einer heilen Aufnahme fehlt das Feld ganz.
        let mut heil = beispiel_status_audio();
        heil.aufnahme_laeuft = true;
        let still = serde_json::to_string(&heil).unwrap();
        assert!(
            !still.contains("aufnahmeFehler"),
            "was nicht kaputt ist, hat keinen Grund: {still}"
        );
    }

    #[test]
    fn trackinfo_nennt_die_trimwerte() {
        let json = serde_json::to_string(&Event::TrackLoaded {
            id: 3,
            deck: DeckId::B,
            track: TrackInfo {
                name: "lied.mp3".into(),
                generation: 7,
                tempo_quelle: None,
                dauer_s: 214.3,
                abtastrate: 44_100,
                kanaele: 2,
                frames: 9_450_630,
                enc_delay: 576,
                enc_padding: 1_152,
                ladedauer_ms: 640,
                speicher_mib: 72.1,
                wellenform_url: "/wellenform/b?v=7".into(),
                wellenform_stride: 128,
                wellenform_buckets: 73_833,
                wellenform_ms: 190,
                analyse: None,
                analyse_fenster_s: None,
                dekodier_hinweis: None,
            },
        })
        .unwrap();
        assert!(json.contains(r#""deck":"b""#), "{json}");
        assert!(json.contains(r#""encDelay":576"#), "{json}");
        assert!(json.contains(r#""ladedauerMs":640"#), "{json}");
        assert!(
            json.contains(r#""wellenformUrl":"/wellenform/b?v=7""#),
            "{json}"
        );
        assert!(json.contains(r#""wellenformStride":128"#), "{json}");
        // Additiv heisst: im Normalfall gar nicht da. Ein sauber dekodierter Track schickt
        // das Feld nicht - darum `skip_serializing_if` und nicht `null`.
        assert!(
            !json.contains("dekodierHinweis"),
            "ohne Hinweis darf das Feld gar nicht auftauchen: {json}"
        );
    }

    /// Und die Kontrolle: Ist ein Hinweis da, steht er auch drin.
    ///
    /// Ohne sie bestünde die Zeile darüber auch dann, wenn das Feld
    /// niemals serialisiert würde - und die Oberfläche erführe nie
    /// etwas, während jeder Test grün bliebe.
    #[test]
    fn ein_dekodier_hinweis_steht_im_trackinfo() {
        let json = serde_json::to_string(&Event::TrackLoaded {
            id: 4,
            deck: DeckId::A,
            track: TrackInfo {
                name: "halb.ogg".into(),
                generation: 1,
                tempo_quelle: None,
                dauer_s: 12.0,
                abtastrate: 48_000,
                kanaele: 2,
                frames: 576_000,
                enc_delay: 0,
                enc_padding: 0,
                ladedauer_ms: 12,
                speicher_mib: 4.4,
                wellenform_url: "/wellenform/a?v=1".into(),
                wellenform_stride: 128,
                wellenform_buckets: 4_500,
                wellenform_ms: 3,
                analyse: None,
                analyse_fenster_s: None,
                dekodier_hinweis: Some("abgebrochen vor dem Dateiende".into()),
            },
        })
        .unwrap();
        assert!(
            json.contains(r#""dekodierHinweis":"abgebrochen vor dem Dateiende""#),
            "der Satz geht unverändert an die Oberfläche: {json}"
        );
    }

    /// Das gekürzte Analysefenster steht im `trackLoaded` — und fehlt, wenn die
    /// Analyse alles gesehen hat.
    ///
    /// Dieselbe Bauart wie beim Dekodierhinweis, und aus demselben Grund beide
    /// Richtungen in einem Test: Die erste Hälfte belegt, dass ein langer Track die
    /// Zahl wirklich mitbringt, die zweite, dass ein ganz analysierter das Feld nicht
    /// schickt. Ohne die erste bestünde der Test auch für ein Feld, das niemals
    /// serialisiert wird, ohne die zweite auch für eins, das immer dasteht.
    #[test]
    fn ein_gekuerztes_analysefenster_steht_im_trackinfo() {
        let mut track = TrackInfo {
            name: "lang.flac".into(),
            generation: 2,
            tempo_quelle: None,
            dauer_s: 480.0,
            abtastrate: 44_100,
            kanaele: 2,
            frames: 21_168_000,
            enc_delay: 0,
            enc_padding: 0,
            ladedauer_ms: 900,
            speicher_mib: 8.0,
            wellenform_url: "/wellenform/a?v=2".into(),
            wellenform_stride: 128,
            wellenform_buckets: 100_000,
            wellenform_ms: 400,
            analyse: None,
            analyse_fenster_s: Some(90),
            dekodier_hinweis: None,
        };
        let json = serde_json::to_string(&Event::TrackLoaded {
            id: 5,
            deck: DeckId::A,
            track: track.clone(),
        })
        .unwrap();
        assert!(
            json.contains(r#""analyseFensterS":90"#),
            "acht Minuten, aber nur 90 Sekunden analysiert - das gehört ins Ereignis: {json}"
        );

        // Kontrolle: Dieselbe Struktur ohne Kürzung schweigt ganz.
        track.analyse_fenster_s = None;
        let ganz = serde_json::to_string(&Event::TrackLoaded {
            id: 6,
            deck: DeckId::A,
            track,
        })
        .unwrap();
        assert!(
            !ganz.contains("analyseFensterS"),
            "wer alles gesehen hat, meldet nichts: {ganz}"
        );
    }

    /// Der Spiegel muss mit denselben Werten starten wie der Mixer.
    ///
    /// Steht er auf etwas anderem, übernimmt die Oberfläche beim ersten
    /// Verbinden eine Lüge — und das wäre genau der Fehler, gegen den es
    /// [`Mischung`] überhaupt gibt, nur andersherum.
    ///
    /// Geprüft wird nicht die Zahl, sondern ihre Wirkung: was der Mixer aus ihr
    /// rechnet.
    #[test]
    fn spiegel_startet_wie_der_mixer() {
        use crate::audio::dsp;

        let m = Mischung::default();

        // Summe und Crossfader: der Mixer startet beide Wege auf 1,0.
        assert_eq!(dsp::db_zu_linear(m.master_gain_db), 1.0);
        assert_eq!(
            dsp::gains_form(m.crossfader, dsp::Form::fest(m.kurve.into())),
            (1.0, 1.0)
        );

        // EQ: der Mixer startet jeden Glätter auf 1,0.
        for deck in 0..MAX_KANAELE {
            for band in 0..3 {
                assert_eq!(
                    dsp::knopf_zu_gain(
                        m.eq[deck][band],
                        m.isolator[deck],
                        m.boost_db[deck],
                        m.cut_db[deck],
                    ),
                    1.0,
                    "EQ-Vorgabe Deck {deck} Band {band} ist nicht neutral"
                );
            }
            // Ohne diese zwei Zeilen könnte die Vorgabe wandern, ohne dass ein Test es merkt.
            assert_eq!(m.boost_db[deck], dsp::MAX_BOOST_DB);
            assert_eq!(m.cut_db[deck], dsp::MIN_EQ_DB);
            // Kanalfader und Filter kommen aus denselben Konstanten wie dort.
            assert_eq!(m.deck_gain_db[deck], crate::audio::DECK_START_GAIN_DB);
            // Der Trim startet neutral: Der Mixer setzt seinen Glätter auf 1,0, die Mischung
            // muss dieselbe Zahl melden.
            assert_eq!(
                dsp::db_zu_linear(m.deck_trim_db[deck]),
                1.0,
                "Trim-Vorgabe Deck {deck} ist nicht neutral"
            );
            assert_eq!(m.filter[deck], 0.0);
            assert_eq!(m.guete[deck], dsp::Q_NEUTRAL);
            // Und die Filterart: Der Mixer baut jeden `Sweep` mit
            // `Filterart::Sweep`, die Mischung muss dasselbe melden.
            assert_eq!(
                dsp::Filterart::from(m.filter_typ[deck]),
                dsp::Filterart::default(),
                "Filterart-Vorgabe Deck {deck} ist nicht der Sweep"
            );
        }

        assert_eq!(m.test_hz, crate::audio::TESTTON_START_HZ);
        assert_eq!(m.test_gain_db, crate::audio::TESTTON_START_GAIN_DB);
        assert_eq!(m.seq_gain_db, crate::audio::SEQ_START_GAIN_DB);
    }

    /// Die Mischung geht in camelCase über die Leitung — wie alles andere.
    ///
    /// Anders als der Statusbericht wird die Mischung nicht gekürzt: Sie ist der
    /// Spiegel des vollständigen Mixer-Zustands, und ein halber Spiegel wäre keiner.
    /// Die Oberfläche greift ohnehin über den Deck-Index zu.
    #[test]
    fn mischung_serialisiert_in_camelcase() {
        let json = serde_json::to_string(&Mischung::default()).unwrap();

        let gains = ["-6.0"; MAX_KANAELE].join(",");
        assert!(
            json.contains(&format!(r#""deckGainDb":[{gains}]"#)),
            "{json}"
        );

        assert!(json.contains(r#""masterGainDb":0.0"#), "{json}");
        assert!(json.contains(r#""kurve":"mix""#), "{json}");

        let baender = ["[0.5,0.5,0.5]"; MAX_KANAELE].join(",");
        assert!(json.contains(&format!(r#""eq":[{baender}]"#)), "{json}");
    }

    /// Belegt, ob `serde_json` `1e400` — eine Zahl, die jedes `f64` sprengt — als
    /// +unendlich annimmt oder die ganze Nachricht als ungültig zurückweist. Das
    /// entscheidet, ob ein nicht-endlicher Wert von der Oberfläche aus überhaupt bis
    /// zur Befehlsannahme im Mixer (`audio::engine` zusätzlich mit `is_finite`
    /// gesichert) kommen könnte.
    ///
    /// `serde_json` prüft beim Parsen selbst und liefert `Error("number out of
    /// range")`, bevor die Zahl je ein Feld erreicht.
    #[test]
    fn serde_json_lehnt_1e400_ab() {
        let fehler =
            serde_json::from_str::<Command>(r#"{"type":"setMasterGain","id":1,"gainDb":1e400}"#)
                .expect_err("1e400 sprengt f64 schon beim Parsen — erwartet einen Fehler");
        assert!(
            fehler.to_string().contains("out of range"),
            "andere Fehlerart als erwartet: {fehler}"
        );
    }
}
#[cfg(test)]
mod master_ausgang_vertrag_tests {
    use super::*;

    #[test]
    fn master_ausgang_hat_expliziten_modus_und_vorbereiteten_drive() {
        let c: Command = serde_json::from_str(
            r#"{"type":"setMasterAusgang","id":41,"modus":"saturator","driveDb":12.0}"#,
        )
        .unwrap();
        assert_eq!(c.id(), 41);
        assert!(matches!(
            c,
            Command::SetMasterAusgang {
                modus: crate::audio::master::Mastermodus::Saturator,
                drive_db: 12.0,
                qualitaet: crate::audio::master::Masterqualitaet::Standard,
                ..
            }
        ));
        let hochwertig: Command = serde_json::from_str(
            r#"{"type":"setMasterAusgang","id":42,"modus":"clipper","driveDb":18.0,"qualitaet":"oversampled4x"}"#,
        )
        .unwrap();
        assert!(matches!(
            hochwertig,
            Command::SetMasterAusgang {
                modus: crate::audio::master::Mastermodus::Clipper,
                drive_db: 18.0,
                qualitaet: crate::audio::master::Masterqualitaet::Oversampled4x,
                ..
            }
        ));
        assert!(
            serde_json::from_str::<Command>(
                r#"{"type":"setMasterAusgang","id":41,"modus":"truePeak"}"#
            )
            .is_err()
        );
        let m = serde_json::to_value(Mischung::default()).unwrap();
        assert_eq!(m["masterModus"], "transparent");
        assert_eq!(m["masterDriveDb"], 0.0);
        assert_eq!(m["masterQualitaet"], "standard");
    }

    #[test]
    fn alte_pult_sicherung_ersetzt_ohne_ausdrueckliche_wahl_keine_datei() {
        let c: Command =
            serde_json::from_str(r#"{"type":"pultSichern","id":41,"name":"Mein Pult"}"#)
                .expect("alter additiver Befehl");
        assert_eq!(c.id(), 41);
        assert!(matches!(
            c,
            Command::PultSichern {
                ueberschreiben: false,
                ..
            }
        ));
        let c: Command = serde_json::from_str(
            r#"{"type":"pultSichern","id":42,"name":"Mein Pult","ueberschreiben":true}"#,
        )
        .expect("bewusst ersetzen");
        assert!(matches!(
            c,
            Command::PultSichern {
                ueberschreiben: true,
                ..
            }
        ));
        let liste: Command =
            serde_json::from_str(r#"{"type":"pultListe","id":43}"#).expect("Liste");
        assert_eq!(liste.id(), 43);
        let antwort = serde_json::to_value(Event::PultListe {
            id: 43,
            namen: vec!["Mein Pult".to_string()],
            startpult: None,
        })
        .expect("Antwort");
        assert_eq!(antwort["type"], "pultListe");
        assert_eq!(antwort["id"], 43);
    }

    #[test]
    fn pult_start_ist_additiv_und_null_nimmt_es_heraus() {
        let mit: Command =
            serde_json::from_str(r#"{"type":"pultStartSetzen","id":51,"name":"Orion"}"#)
                .expect("mit Name");
        assert_eq!(mit.id(), 51);
        assert!(
            matches!(&mit, Command::PultStartSetzen { name: Some(n), .. } if n.as_str() == "Orion")
        );
        let null: Command =
            serde_json::from_str(r#"{"type":"pultStartSetzen","id":53,"name":null}"#)
                .expect("null nimmt heraus");
        assert!(matches!(null, Command::PultStartSetzen { name: None, .. }));
        let ohne: Command = serde_json::from_str(r#"{"type":"pultStartSetzen","id":54}"#)
            .expect("ohne Feld ist keins");
        assert!(matches!(ohne, Command::PultStartSetzen { name: None, .. }));
        assert!(
            serde_json::from_str::<Command>(
                r#"{"type":"pultStartSetzen","id":55,"name":"Orion","laden":true}"#
            )
            .is_err(),
            "ein fremdes Feld wird abgewiesen"
        );

        let ohne_wahl = serde_json::to_string(&Event::PultListe {
            id: 43,
            namen: vec!["Mein Pult".to_string()],
            startpult: None,
        })
        .expect("Liste");
        assert_eq!(
            ohne_wahl,
            r#"{"type":"pultListe","id":43,"namen":["Mein Pult"]}"#
        );
        let mit_wahl = serde_json::to_value(Event::PultListe {
            id: 52,
            namen: vec!["Orion".to_string()],
            startpult: Some("Orion".to_string()),
        })
        .expect("Liste");
        assert_eq!(mit_wahl["startpult"], "Orion");

        let geladen = serde_json::to_value(Event::PultStart {
            name: "Orion".to_string(),
            geladen: true,
            meldung: None,
        })
        .expect("geladen");
        assert_eq!(
            geladen,
            serde_json::json!({"type":"pultStart","name":"Orion","geladen":true}),
            "bei Erfolg kein Schlüssel meldung"
        );
        let gescheitert = serde_json::to_value(Event::PultStart {
            name: "Orion".to_string(),
            geladen: false,
            meldung: Some("Ein Pult „Orion“ gibt es nicht".to_string()),
        })
        .expect("gescheitert");
        assert_eq!(gescheitert["geladen"], false);
        assert_eq!(gescheitert["meldung"], "Ein Pult „Orion“ gibt es nicht");
    }

    #[test]
    fn masterauswahl_verlangt_echte_projektdatei_und_snapshot_ist_additiv() {
        let echt:Command=serde_json::from_value(serde_json::json!({"type":"schnittMasterAuftrag","id":91,"name":"Projektmaster","auswahl":{"art":"projektmaster","projekt":"Mein Mix","erwarteteRevision":"dateifassung","tempoBpm":120.0}})).unwrap();
        assert_eq!(echt.id(), 91);
        assert!(serde_json::from_value::<Command>(serde_json::json!({"type":"schnittMasterAuftrag","id":91,"name":"Fremd","auswahl":{"art":"projektmaster","master":{"gainDb":-6},"revision":4}})).is_err());
        let alt:Command=serde_json::from_value(serde_json::json!({"type":"schnittVorhoeren","id":92,"name":"Ausschnitt","tempo":120,"clips":[]})).unwrap();
        assert!(matches!(
            alt,
            Command::SchnittVorhoeren {
                tempo_karte: None,
                master_auftrag: None,
                fortsetzen: false,
                ..
            }
        ));
        let stop: Command =
            serde_json::from_str(r#"{"type":"dateivorschauStop","id":93}"#).unwrap();
        assert_eq!(stop.id(), 93);
        let karte = crate::projekt::TempoMap::constant(124.0);
        let neu:Command=serde_json::from_value(serde_json::json!({"type":"schnittSpielen","id":94,"tempo":124,"tempoKarte":karte,"clips":[]})).unwrap();
        assert!(matches!(
            neu,
            Command::SchnittSpielen {
                tempo_karte: Some(_),
                ..
            }
        ));
    }
    #[test]
    fn annahme_passt_nur_zur_exakten_callback_und_pcm_generation() {
        let a = SchnittAnnahme {
            stream_generation: 11,
            nummer: 22,
            lade_generation: 7,
            epoche: 3,
        };
        assert!(a.pcm_passt(11, 22, 3));
        assert!(
            !SchnittAnnahme { nummer: 0, ..a }.pcm_passt(11, 0, 3),
            "gerätelose Queuefixture ohne Callbacknummer darf nie PCM bestätigen"
        );
        assert!(
            !a.pcm_passt(12, 22, 3),
            "gleiches Ticket am anderen Gerät ist kein Beleg"
        );
        assert!(
            !a.pcm_passt(11, 21, 3),
            "angenommen und noch nicht angewendet"
        );
        assert!(
            !a.pcm_passt(11, 23, 3),
            "neuerer Stop darf älteres ungeprüftes Pack nicht quittieren"
        );
        assert!(
            !a.pcm_passt(11, 22, 2),
            "alte PCM-Epoche trotz neuer Queuequittung"
        );
        assert!(
            !a.pcm_passt(11, 22, 0),
            "nie gelesene Epoche ist kein PCM-Beleg"
        );
    }
}
