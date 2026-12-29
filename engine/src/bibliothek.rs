//! Die Track-Bibliothek: einlesen, suchen, in Playlists ordnen.
//!
//! Steuer-Pfad, teilweise Analyse-Pfad. Datei-Zugriff über viele Dateien — im
//! Callback wäre davon jede einzelne Zeile verboten.
//!
//! Beim Einlesen wird nicht dekodiert. `probe()` liest nur den Kopf der Datei:
//! Dauer, Rate, Kanäle und die Tags.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::bestandsdatei::{self, Lesefehler};
use crate::server::ANZAHL_HOTCUES;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use tracing::{debug, warn};

pub mod aufraeumen;
mod dateitags;
pub mod taten;

/// Welche Endungen als Audiodatei gelten.
///
/// Die Liste ist absichtlich kurz: Es sind die Formate, die `symphonia` in
/// unserer Zusammenstellung wirklich öffnet. Eine Endung aufzunehmen, die
/// danach beim Laden scheitert, wäre ein Versprechen, das die Engine bricht.
const ENDUNGEN: [&str; 6] = ["mp3", "wav", "flac", "ogg", "m4a", "aac"];

const MAX_TIEFE: usize = 8;

/// Eine Grenze, damit die JSON-Datei nicht unbemerkt auf hundert Megabyte
/// wächst. 20.000 Tracks sind rund 40 Tage Musik am Stück.
pub const MAX_EINTRAEGE: usize = 20_000;

/// Getrennt von [`MAX_EINTRAEGE`]: Ein Ordner voller Textdateien soll den
/// Durchlauf beenden, nicht endlos beschäftigen.
const MAX_BESUCHE: usize = 200_000;

/// Ein Track, wie ihn die Bibliothek führt.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Eintrag {
    /// Der vollständige Pfad. Er ist zugleich die Kennung: Zwei Dateien mit
    /// demselben Pfad sind dieselbe Datei, alles andere kann sich doppeln.
    ///
    /// Immer in einer Schreibweise — siehe [`vereinheitliche`].
    pub pfad: String,
    /// Dateiname ohne Endung — das, was jemand sucht, wenn es keine Tags gibt.
    pub name: String,
    pub titel: Option<String>,
    pub interpret: Option<String>,
    pub album: Option<String>,
    /// Datei-Genre (WAV IGNR, ID3 TCON, Vorbis GENRE), getrennt von freien Schlagworten.
    pub genre: Option<String>,
    pub dauer_s: Option<f64>,
    pub bpm: Option<f64>,
    /// Tonart im Camelot-Rad, ebenfalls aus der Analyse.
    pub camelot: Option<String>,

    /// Das Beatgrid des Tracks — Anker, Abstand, Schläge je Takt.
    ///
    /// Es steht hier und nicht nur im Deck, damit auch die Schnittfläche den Anker
    /// kennt.
    pub anker_s: Option<f64>,
    /// Abstand zweier Schläge in Sekunden. Ohne ihn gibt es kein Gitter.
    pub intervall_s: Option<f64>,
    /// Für Tanzmusik praktisch immer 4.
    pub schlaege_je_takt: Option<u8>,

    /// Die gesetzten Hotcues in Sekunden, `None` für eine freie Marke.
    ///
    /// Sie gehören zum Track, nicht zum Deck — derselbe Track in Deck B
    /// hat dieselben Marken. Und sie gehören hierher und nicht in eine
    /// eigene Datei: Der Pfad ist hier schon der Schlüssel, schon
    /// vereinheitlicht, und der Eintrag ist das, was wir über einen Track
    /// wissen.
    pub hotcues: [Option<f64>; ANZAHL_HOTCUES],

    /// Bewertung von 0 bis 5 Sternen. 0 heisst unbewertet, nicht
    /// „schlecht" — deshalb ein eigener Wert und kein `Option`.
    ///
    /// `serde(default)` steht an der Struktur: Ältere Dateien bekommen 0.
    pub bewertung: u8,

    /// Eine Farbmarkierung als Camelot-freier Ordnungsbegriff.
    ///
    /// Als Name gespeichert (`"rot"`, `"blau"` …), nicht als Hex: Die
    /// Zuordnung Name → Farbwert gehört in die Oberfläche, damit eine
    /// Änderung der Palette keine Datenmigration auslöst.
    pub farbe: Option<String>,
    /// Freie Schlagworte, kleingeschrieben und ohne Doppelte.
    ///
    /// Warum Schlagworte und Playlists: Eine Playlist ist eine geordnete Liste, die
    /// man von Hand füllt; ein Schlagwort ist eine Eigenschaft, die ein Track hat.
    ///
    /// `serde(default)` steht schon an der Struktur.
    pub tags: Vec<String>,
    /// `true`, sobald jemand Tempo oder Tonart von Hand gesetzt hat.
    ///
    /// Der Tonart-Erkenner meldet unter Korrelation 0,60 bewusst gar nichts — wer sein
    /// Stück kennt, trägt es selbst ein, und die nächste Analyse darf das nicht wieder
    /// wegräumen.
    ///
    /// Über `#[serde(default)]` am Struct fehlt das Feld in alten
    /// `bibliothek.json`-Dateien ohne Folgen: Es kommt dann als `false`.
    pub von_hand: bool,
    /// Die titelgebundenen Marken: benannte Stellen in Sekunden der Quelle, die
    /// überall gelesen werden, wo dieser Titel liegt — am Deck und im Schnitt. Eine
    /// Quelle der Wahrheit: Sie stehen hier und nirgends sonst; Deck und Schnitt zeigen
    /// nur.
    ///
    /// Getrennt von [`Eintrag::hotcues`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marken: Vec<TitelMarke>,
}

/// Eine titelgebundene Marke: Kennung, Name, Stelle der Quelle.
///
/// Die Kennung ist je Titel eindeutig und wird nie wiederverwendet, solange
/// die Marke lebt — so trifft „umbenennen“ und „löschen“ genau sie, auch wenn
/// zwei Marken gleich heissen. Der Rückweg nach dem Löschen setzt dieselbe
/// Kennung wieder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TitelMarke {
    pub id: u32,
    pub name: String,
    /// Sekunden der Quelle ab ihrem ersten Frame (nach Encoder-Delay, wie
    /// Hotcues und Deckposition).
    pub s: f64,
}

pub const MAX_TITELMARKEN: usize = 64;
pub const MAX_MARKENNAME: usize = 48;

#[derive(Debug, Clone, PartialEq)]
pub enum TitelMarkenTat {
    /// Neu setzen. Mit `id` ist es der Rückweg nach dem Löschen: dieselbe
    /// Kennung kommt wieder, sofern sie frei ist.
    Setzen {
        id: Option<u32>,
        s: f64,
        name: Option<String>,
    },
    /// Einen neuen Namen geben.
    Benennen { id: u32, name: String },
    /// Herausnehmen. Die Antwort trägt die Marke, damit der Rückweg sie kennt.
    Loeschen { id: u32 },
}

/// Die erlaubten Farbmarkierungen.
///
/// Eine feste, kleine Liste statt freier Eingabe: Sieben Farben kann man
/// unterscheiden, zwanzig nicht — und eine Farbe, die nur einmal vorkommt,
/// ordnet nichts.
pub const FARBEN: [&str; 6] = ["rot", "orange", "gelb", "gruen", "blau", "violett"];

impl Eintrag {
    /// Das Beatgrid dieses Eintrags — oder gar keins.
    ///
    /// Der eine Leseweg. Die drei Felder stehen flach nebeneinander wie ihre
    /// Nachbarn `bpm` und `camelot`, und damit wäre ein halbes Gitter darstellbar: ein
    /// Anker ohne Abstand, ein Abstand von null, eine von Hand verstellte
    /// `bibliothek.json`.
    pub fn gitter(&self) -> Option<(f64, f64, u8)> {
        let anker = self.anker_s?;
        let intervall = self.intervall_s?;
        if !anker.is_finite() || !intervall.is_finite() || intervall <= 0.0 {
            return None;
        }
        let takt = self.schlaege_je_takt.filter(|s| *s > 0).unwrap_or(4);
        Some((anker, intervall, takt))
    }

    /// Ob dieser Eintrag eine einzelne Suchbedingung erfüllt.
    ///
    /// Ein fehlender Wert erfüllt keine Bedingung über ihn. Wer nach `bpm:>120`
    /// sucht, will keine unanalysierten Tracks in der Liste — sie könnten passen oder
    /// nicht, und „könnte passen" ist beim Auflegen keine brauchbare Antwort.
    fn erfuellt(&self, b: &crate::suchabfrage::Bedingung) -> bool {
        use crate::suchabfrage::Bedingung as B;
        let enthaelt = |feld: &Option<String>, w: &str| {
            feld.as_ref().is_some_and(|t| t.to_lowercase().contains(w))
        };
        match b {
            B::Text(w) => self.suchtext().contains(w.as_str()),
            B::Interpret(w) => enthaelt(&self.interpret, w),
            B::Titel(w) => enthaelt(&self.titel, w),
            B::Album(w) => enthaelt(&self.album, w),
            B::Ordner(w) => {
                let pfad = self.pfad.replace('\\', "/");
                let ordner = pfad.rfind('/').map(|i| &pfad[..if i == 0 { 1 } else { i }]);
                ordner.is_some_and(|o| crate::suchabfrage::normalisiere_ordner(o) == *w)
            }
            B::Bpm(v) => self.bpm.is_some_and(|x| v.trifft(x)),
            B::Tonart(k) => self
                .camelot
                .as_ref()
                .is_some_and(|c| c.to_lowercase() == *k),
            B::TonartVerwandt(k) => {
                let nachbarn = crate::suchabfrage::camelot_nachbarn(k);
                self.camelot
                    .as_ref()
                    .is_some_and(|c| nachbarn.contains(&c.to_lowercase()))
            }
            // Die Bewertung fehlt nie — 0 heisst „unbewertet" und ist ein
            // gueltiger Wert, nach dem man auch suchen koennen muss.
            B::Bewertung(v) => v.trifft(f64::from(self.bewertung)),
            B::Farbe(None) => self.farbe.is_none(),
            B::Farbe(Some(f)) => self.farbe.as_ref().is_some_and(|x| x.to_lowercase() == *f),
            B::Tag(None) => self.tags.is_empty(),
            // Eines muss passen, nicht alle: Ein Track traegt mehrere
            // Schlagworte, und `tag:warmup` soll ihn finden, auch wenn er
            // ausserdem `peaktime` traegt.
            B::Tag(Some(t)) => self.tags.iter().any(|x| x.to_lowercase() == *t),
        }
    }

    /// Der Text, gegen den gesucht wird — einmal kleingeschrieben.
    fn suchtext(&self) -> String {
        let mut s = self.name.to_lowercase();
        for t in [&self.titel, &self.interpret, &self.album, &self.genre]
            .into_iter()
            .flatten()
        {
            s.push(' ');
            s.push_str(&t.to_lowercase());
        }
        s
    }
}

/// Eine benannte Zusammenstellung von Tracks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Playlist {
    pub name: String,
    /// Pfade in der Reihenfolge, in der sie gespielt werden sollen.
    ///
    /// Pfade und nicht Indizes: Ein Index zeigt nach dem nächsten Einlesen auf
    /// einen anderen Track, und dann steht das falsche Stück im Set.
    pub pfade: Vec<String>,
}

/// Eine gespeicherte Abfrage, die sich selbst fuellt.
///
/// Der Unterschied zur [`Playlist`] ist der ganze Sinn: Eine Playlist ist eine
/// Liste von Pfaden, die jemand von Hand gefuellt hat. Eine Smart-Kiste ist eine
/// Frage — „was ist zwischen 124 und 128 bpm und traegt das Schlagwort warmup?"
/// —, und ihre Antwort aendert sich, sobald neue Tracks dazukommen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SmartKiste {
    pub name: String,
    /// Der Suchausdruck, genau wie er ins Suchfeld getippt wuerde.
    pub abfrage: String,
}

/// Alles, was die Bibliothek weiss.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bibliothek {
    pub eintraege: Vec<Eintrag>,
    pub playlists: Vec<Playlist>,
    /// Gespeicherte Abfragen. `serde(default)` steht an der Struktur.
    pub smartkisten: Vec<SmartKiste>,
    /// Wo diese Bibliothek auf der Platte liegt — gesetzt von [`lade`],
    /// benutzt von [`speichere`]. Nicht Teil der Datei (`serde(skip)`).
    ///
    /// Warum ein Feld und kein Blick in die Umgebung beim Speichern: Die Umgebung ist
    /// prozessweit.
    #[serde(skip)]
    pub datei: PathBuf,

    /// `None` heisst: alles in Ordnung.
    ///
    /// Eine fehlende Datei ist kein Fehler und setzt das Feld nicht:
    /// Beim ersten Start gibt es noch keine, und die erste Bewertung soll
    /// sie anlegen duerfen. Gesetzt wird es nur, wenn eine Datei da ist und
    /// sich nicht lesen laesst - ein Syntaxfehler, ein halber Schreibvorgang,
    /// eine Datei, die jemand anders haelt.
    #[serde(skip)]
    pub lesefehler: Option<String>,

    #[serde(skip)]
    pub ersatz: Option<String>,
}

impl Bibliothek {
    pub fn hinweis(&self) -> Option<String> {
        self.ersatz.clone().or_else(|| self.lesefehler.clone())
    }
}

/// Wo die Bibliothek liegt. Über `HADES_DATEN` umstellbar.
fn datei() -> PathBuf {
    crate::orte::daten().join("bibliothek.json")
}

/// Liest die Bibliothek aus `HADES_DATEN` (sonst `daten/`). Eine fehlende
/// Datei ergibt eine leere — die sich aber merkt, wohin sie gehört.
pub fn lade() -> Bibliothek {
    lade_aus(datei())
}

/// Liest die Bibliothek aus einer bestimmten Datei und merkt sich den Pfad
/// für das Speichern.
pub fn lade_aus(pfad: PathBuf) -> Bibliothek {
    // Fehlt sie, oder ist sie kaputt? Das ist derselbe leere Anblick und ein ganz
    // anderer Fall.
    let mut b: Bibliothek = match bestandsdatei::lies(&pfad) {
        Ok(Some(b)) => b,
        Ok(None) => {
            return Bibliothek {
                datei: pfad,
                ..Bibliothek::default()
            };
        }
        Err(fehler) => aus_tagesstand(&pfad, &fehler),
    };
    // Doppel, die dabei zusammenfallen, werden gleich darunter verschmolzen.
    for e in &mut b.eintraege {
        e.pfad = vereinheitliche(std::path::Path::new(&e.pfad));
    }
    // Zusammenfallende Doppel werden verschmolzen, nicht verworfen: Der eine Eintrag
    // kann die Dauer kennen, der andere das Tempo.
    b.eintraege = verschmelze_doppel(std::mem::take(&mut b.eintraege));
    for pl in &mut b.playlists {
        for p in &mut pl.pfade {
            *p = vereinheitliche(std::path::Path::new(p));
        }
    }
    b.datei = pfad;
    b
}

/// Die Datei ist da, aber nicht zu lesen: Es gilt ihr jüngster Tagesstand, sonst eine leere Bibliothek, die weiss, warum sie
/// leer ist.
///
/// Gespeichert wird erst wieder, wenn der beschädigte Inhalt daneben aufgehoben ist. Eine Datei, die sich nur nicht öffnen
/// lässt, kann heil sein und bleibt unberührt, bis die Engine sie gelesen hat.
fn aus_tagesstand(pfad: &Path, fehler: &Lesefehler) -> Bibliothek {
    let grund = fehler.satz().to_string();
    warn!(
        grund,
        "Bibliothek nicht zu lesen — sie wird nicht überschrieben"
    );
    let Some((mut b, tag)) = bestandsdatei::juengster_tagesstand::<Bibliothek>(pfad) else {
        return Bibliothek {
            lesefehler: Some(grund),
            ..Bibliothek::default()
        };
    };
    let aufgehoben = matches!(fehler, Lesefehler::Beschaedigt(_))
        && match bestandsdatei::hebe_beschaedigte_auf(pfad) {
            Ok(ziel) => {
                warn!(datei = %ziel.display(), "Beschädigte Bibliothek aufgehoben");
                true
            }
            Err(e) => {
                warn!(fehler = %e, "Beschädigte Bibliothek nicht aufgehoben");
                false
            }
        };
    let stand = format!("Geladen ist der Stand zu Beginn des {tag}");
    b.ersatz = Some(if aufgehoben {
        format!("Die Bibliothek war beschädigt. {stand}.")
    } else {
        format!("{grund}. {stand}, gespeichert wird nichts.")
    });
    if !aufgehoben {
        b.lesefehler = Some(grund);
    }
    b
}

/// Wohin diese Bibliothek gehoert.
fn ziel(bibliothek: &Bibliothek) -> std::path::PathBuf {
    if bibliothek.datei.as_os_str().is_empty() {
        datei()
    } else {
        bibliothek.datei.clone()
    }
}

/// Macht aus der Bibliothek den Text, der in die Datei soll — ohne jedes I/O.
///
/// Getrennt von [`bestandsdatei::ersetze`], damit der Aufrufer das Schloss ueber der
/// Bibliothek genau so lange halten kann, wie gerechnet wird, und keine Sekunde
/// laenger.
pub fn als_text(bibliothek: &Bibliothek) -> Result<(std::path::PathBuf, String), String> {
    // Die eine Stelle, an der das Speichern abgelehnt wird.
    //
    // Sie steht hier und nicht bei den Aufrufern, weil hier jeder vorbeikommt:
    // `speichere` fuer Tests und Werkzeuge, `AppState::speichere_bibliothek_mit` fuer
    // den Server.
    if let Some(grund) = &bibliothek.lesefehler {
        return Err(format!(
            "{grund}. Es bleibt beim alten Stand, damit die Sammlung nicht \
             verlorengeht — Datei reparieren oder wegschieben, dann die \
             Engine neu starten."
        ));
    }
    let pfad = ziel(bibliothek);
    let text = serde_json::to_string_pretty(bibliothek)
        .map_err(|e| format!("Bibliothek nicht serialisierbar: {e}"))?;
    Ok((pfad, text))
}

/// Schreibt die Bibliothek in einem Zug — fuer Tests, die beide Haelften
/// brauchen. Der Server geht ueber `AppState::speichere_bibliothek`, weil
/// nur der weiss, wann er das Schloss loslassen darf.
#[cfg(test)]
pub fn speichere(bibliothek: &Bibliothek) -> Result<(), String> {
    let (pfad, text) = als_text(bibliothek)?;
    bestandsdatei::ersetze(&pfad, &text)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scanergebnis {
    pub neu: usize,
    pub bekannt: usize,
    /// Dateien mit passender Endung, die sich nicht öffnen liessen.
    pub unlesbar: usize,
    pub gesamt: usize,
    pub abgeschnitten: bool,
}

impl Scanergebnis {
    /// Der Satz, den die Oberfläche nach dem Einlesen zeigt — nur die Zahlen, die etwas sagen.
    ///
    /// Ein längerer Satz bräuchte eine eigene Zeile, und die Liste darunter spränge. Nullen
    /// sagen nichts, und die Summe steht daneben in der Seitenleiste („Alle Tracks“); das
    /// Ereignis `bibliothek` führt sie weiter als eigenes Feld (`gesamt`), das Laufprotokoll
    /// alle vier Zahlen (`lies_ein` in `server/ws.rs`).
    pub fn meldung(&self) -> String {
        let mut teile = Vec::with_capacity(3);
        if self.neu > 0 || (self.bekannt == 0 && self.unlesbar == 0) {
            teile.push(format!("{} neu", self.neu));
        }
        if self.bekannt > 0 {
            teile.push(format!("{} schon bekannt", self.bekannt));
        }
        if self.unlesbar > 0 {
            teile.push(format!("{} nicht lesbar", self.unlesbar));
        }
        let mut satz = teile.join(", ");
        if self.abgeschnitten {
            satz.push_str(" (Grenze erreicht, nicht alles eingelesen)");
        }
        satz
    }
}

/// Liest mehrere Dateien und Ordner in einem Durchgang ein. Was sich davon nicht lesen lässt, wird gezählt und hält den Rest
/// nicht auf; ein einzelner Pfad scheitert mit seinem eigenen Satz.
pub fn scanne_alle(
    bibliothek: &mut Bibliothek,
    quellen: &[PathBuf],
) -> Result<Scanergebnis, String> {
    if let [eine] = quellen {
        return scanne(bibliothek, eine);
    }
    let mut summe = Scanergebnis {
        neu: 0,
        bekannt: 0,
        unlesbar: 0,
        gesamt: bibliothek.eintraege.len(),
        abgeschnitten: false,
    };
    for quelle in quellen {
        match scanne(bibliothek, quelle) {
            Ok(teil) => {
                summe.neu += teil.neu;
                summe.bekannt += teil.bekannt;
                summe.unlesbar += teil.unlesbar;
                summe.gesamt = teil.gesamt;
                summe.abgeschnitten |= teil.abgeschnitten;
            }
            Err(grund) => {
                warn!(quelle = %quelle.display(), %grund, "nicht eingelesen");
                summe.unlesbar += 1;
            }
        }
    }
    Ok(summe)
}

/// Liest einen Ordner samt Unterordnern ein.
///
/// Bekannte Pfade werden übersprungen, nicht neu gelesen: Ein zweiter
/// Durchlauf über dieselbe Sammlung soll schnell sein und darf vor allem die
/// schon eingetragenen BPM-Werte nicht wegwerfen.
pub fn scanne(bibliothek: &mut Bibliothek, ordner: &Path) -> Result<Scanergebnis, String> {
    if ordner.is_file() {
        if !ist_audiodatei(ordner) {
            return Err("Die Datei hat kein unterstütztes Audioformat".into());
        }
        let mut ergebnis = Scanergebnis {
            neu: 0,
            bekannt: 0,
            unlesbar: 0,
            gesamt: bibliothek.eintraege.len(),
            abgeschnitten: false,
        };
        let pfad = vereinheitliche(ordner);
        if bibliothek.eintraege.iter().any(|e| e.pfad == pfad) {
            ergebnis.bekannt = 1;
        } else if bibliothek.eintraege.len() >= MAX_EINTRAEGE {
            ergebnis.abgeschnitten = true;
        } else if let Some(e) = lies_kopf(ordner) {
            bibliothek.eintraege.push(e);
            bibliothek.eintraege.sort_by_key(|e| e.name.to_lowercase());
            ergebnis.neu = 1;
            ergebnis.gesamt = bibliothek.eintraege.len();
        } else {
            ergebnis.unlesbar = 1;
        }
        return Ok(ergebnis);
    }
    if !ordner.is_dir() {
        return Err(format!("{} ist kein Ordner", ordner.display()));
    }

    let bekannt_vorher: HashSet<String> = bibliothek
        .eintraege
        .iter()
        .map(|e| e.pfad.clone())
        .collect();

    let mut ergebnis = Scanergebnis {
        neu: 0,
        bekannt: 0,
        unlesbar: 0,
        gesamt: bibliothek.eintraege.len(),
        abgeschnitten: false,
    };
    let mut besuche = 0usize;

    // Eigene Warteschlange statt Rekursion: Eine tiefe Ordnerkette würde den
    // Stack sprengen, und ein Absturz beim Einlesen wäre eine sehr teure Art,
    // einen Symlink-Kreis zu bemerken.
    let mut warteschlange: Vec<(PathBuf, usize)> = vec![(ordner.to_path_buf(), 0)];

    while let Some((aktuell, tiefe)) = warteschlange.pop() {
        let Ok(inhalt) = std::fs::read_dir(&aktuell) else {
            // Ein Ordner ohne Leserecht beendet nicht den ganzen Durchlauf.
            warn!(ordner = %aktuell.display(), "nicht lesbar, übersprungen");
            continue;
        };

        for eintrag in inhalt.flatten() {
            besuche += 1;
            if besuche > MAX_BESUCHE {
                ergebnis.abgeschnitten = true;
                break;
            }
            let pfad = eintrag.path();
            // `file_type` statt `metadata`: Es folgt keinem Symlink und kann
            // deshalb nicht in einem Kreis hängen bleiben.
            let Ok(art) = eintrag.file_type() else {
                continue;
            };
            if art.is_dir() {
                if tiefe < MAX_TIEFE {
                    warteschlange.push((pfad, tiefe + 1));
                }
                continue;
            }
            if !art.is_file() || !ist_audiodatei(&pfad) {
                continue;
            }

            let text = vereinheitliche(&pfad);
            if bekannt_vorher.contains(&text) {
                ergebnis.bekannt += 1;
                continue;
            }
            if bibliothek.eintraege.len() >= MAX_EINTRAEGE {
                ergebnis.abgeschnitten = true;
                break;
            }

            match lies_kopf(&pfad) {
                Some(neu) => {
                    bibliothek.eintraege.push(neu);
                    ergebnis.neu += 1;
                }
                None => ergebnis.unlesbar += 1,
            }
        }

        if ergebnis.abgeschnitten {
            break;
        }
    }

    // Alphabetisch nach dem, was auch angezeigt wird.
    bibliothek.eintraege.sort_by_key(|e| e.name.to_lowercase());
    ergebnis.gesamt = bibliothek.eintraege.len();
    debug!(
        neu = ergebnis.neu,
        bekannt = ergebnis.bekannt,
        unlesbar = ergebnis.unlesbar,
        "Bibliothek eingelesen"
    );
    Ok(ergebnis)
}

/// Ob die Endung eine ist, die wir öffnen können.
///
/// `pub(crate)`, weil `GET /aufnahmen` dieselbe Frage stellt: Eine zweite
/// Endungsliste wäre eine zweite Antwort darauf, was hier eine Tondatei ist.
pub(crate) fn ist_audiodatei(pfad: &Path) -> bool {
    pfad.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let klein = e.to_lowercase();
            ENDUNGEN.contains(&klein.as_str())
        })
        .unwrap_or(false)
}

/// Liest Dauer und Tags einer Datei, ohne sie zu dekodieren.
///
/// `pub(crate)`, weil `GET /aufnahmen` dieselbe Dauer braucht. Eine eigene Rechnung
/// dort wäre eine zweite Zahl für dieselbe Datei.
pub(crate) fn lies_kopf(pfad: &Path) -> Option<Eintrag> {
    let name = pfad.file_stem()?.to_string_lossy().into_owned();
    let datei = std::fs::File::open(pfad).ok()?;
    let quelle = MediaSourceStream::new(Box::new(datei), MediaSourceStreamOptions::default());

    let mut hint = Hint::new();
    if let Some(endung) = pfad.extension().and_then(|e| e.to_str()) {
        hint.with_extension(endung);
    }

    let mut leser = symphonia::default::get_probe()
        .probe(
            &hint,
            quelle,
            Default::default(),
            symphonia::core::meta::MetadataOptions::default(),
        )
        .ok()?;

    let spur = leser.default_track(TrackType::Audio)?;
    let rate = match spur.codec_params.as_ref() {
        Some(symphonia::core::codecs::CodecParameters::Audio(a)) => a.sample_rate,
        _ => None,
    };
    let dauer_s = match (spur.num_frames, rate) {
        (Some(frames), Some(rate)) if rate > 0 => Some(frames as f64 / f64::from(rate)),
        _ => None,
    };

    let mut eintrag = Eintrag {
        // Vereinheitlicht, nicht roh: Ein mit Schrägstrichen eingelesener Ordner erzeugte
        // sonst Schlüssel wie `C:/a/b\datei.wav`, die `merke_analyse`, `merke_hotcues` und
        // `setze_von_hand` nie wiederfanden.
        pfad: vereinheitliche(pfad),
        name,
        dauer_s,
        ..Default::default()
    };

    // FLAC-Vorbiskommentare und MP3-ID3 kommen aus symphonia. Dessen WAV-Leser
    // verwirft INFO und endet am data-Chunk.
    dateitags::FileTags::from_reader(leser.as_mut()).apply_to(&mut eintrag);
    dateitags::read_wave(pfad, &mut eintrag);

    Some(eintrag)
}

/// Ergaenzt fehlende Datei-Tags samt Genre nach der Stapelanalyse,
/// ohne Dateizugriff unter dem Bibliotheksschloss und ohne
/// Handarbeit oder Analysen anzufassen.
pub(crate) fn merke_dateitags(bibliothek: &mut Bibliothek, kopf: Eintrag) -> bool {
    let Some(eintrag) = bibliothek
        .eintraege
        .iter_mut()
        .find(|e| e.pfad == kopf.pfad)
    else {
        return false;
    };
    let mut geaendert = false;
    for (ziel, quelle) in [
        (&mut eintrag.titel, kopf.titel),
        (&mut eintrag.interpret, kopf.interpret),
        (&mut eintrag.album, kopf.album),
        (&mut eintrag.genre, kopf.genre),
    ] {
        if ziel.as_ref().is_none_or(|s| s.trim().is_empty()) && quelle.is_some() {
            *ziel = quelle;
            geaendert = true;
        }
    }
    geaendert
}

/// Fuehrt Eintraege mit demselben Pfad zusammen.
///
/// Das geschieht im Speicher, nicht in der Datei. `lade()` heilt bei
/// jedem Start; geschrieben wird erst beim naechsten Schreibvorgang -
/// einer Bewertung, einem Schlagwort, einem neuen Track.
fn verschmelze_doppel(eintraege: Vec<Eintrag>) -> Vec<Eintrag> {
    let mut zusammen: Vec<Eintrag> = Vec::with_capacity(eintraege.len());
    let mut wohin: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for e in eintraege {
        match wohin.get(&e.pfad) {
            Some(&i) => {
                let ziel: &mut Eintrag = &mut zusammen[i];
                if ziel.titel.is_none() {
                    ziel.titel = e.titel;
                }
                if ziel.interpret.is_none() {
                    ziel.interpret = e.interpret;
                }
                if ziel.album.is_none() {
                    ziel.album = e.album;
                }
                if ziel.genre.is_none() {
                    ziel.genre = e.genre;
                }
                if ziel.dauer_s.is_none() {
                    ziel.dauer_s = e.dauer_s;
                }
                if ziel.bpm.is_none() {
                    ziel.bpm = e.bpm;
                }
                if ziel.camelot.is_none() {
                    ziel.camelot = e.camelot;
                }
                if ziel.farbe.is_none() {
                    ziel.farbe = e.farbe;
                }
                if ziel.bewertung == 0 {
                    ziel.bewertung = e.bewertung;
                }
                for (platz, cue) in ziel.hotcues.iter_mut().zip(e.hotcues) {
                    if platz.is_none() {
                        *platz = cue;
                    }
                }
                for tag in e.tags {
                    if !ziel.tags.contains(&tag) {
                        ziel.tags.push(tag);
                    }
                }
            }
            None => {
                wohin.insert(e.pfad.clone(), zusammen.len());
                zusammen.push(e);
            }
        }
    }
    zusammen
}

/// Bringt einen Pfad in eine Schreibweise.
///
/// `Path::components()` wirft „.", doppelte Trenner und die Unterschiede zwischen
/// `/` und `\\` weg und setzt den Pfad mit dem Trennzeichen des Systems wieder
/// zusammen.
///
/// Bewusst kein `canonicalize`: Das liefert unter Windows verbatim-Pfade
/// (`\\\\?\\C:\\...`), die niemand wiedererkennt, und es schlägt fehl,
/// sobald die Datei gerade nicht erreichbar ist.
pub fn vereinheitliche(pfad: &std::path::Path) -> String {
    use std::path::{Component, Prefix};
    let mut heraus = std::path::PathBuf::new();
    for teil in pfad.components() {
        // `components()` allein reicht nicht: Es wirft „." und doppelte Trenner weg, aber
        // ein `Prefix(VerbatimDisk)` ueberlebt es unveraendert.
        //
        // Zurueckgebaut wird nur VerbatimDisk.
        match teil {
            Component::Prefix(p) => match p.kind() {
                Prefix::VerbatimDisk(buchstabe) => {
                    heraus.push(format!("{}:", buchstabe as char));
                }
                _ => heraus.push(teil.as_os_str()),
            },
            _ => heraus.push(teil.as_os_str()),
        }
    }
    heraus.to_string_lossy().into_owned()
}

/// Trägt das Analyseergebnis eines geladenen Tracks nach.
///
/// So sammelt sich das Tempo der Sammlung nebenbei an. Ihn beim Einlesen zu
/// analysieren würde bei tausend Tracks Stunden dauern.
pub fn setze_bewertung(bibliothek: &mut Bibliothek, pfad: &str, sterne: u8) -> bool {
    let vereinheitlicht = vereinheitliche(std::path::Path::new(pfad));
    let Some(eintrag) = bibliothek
        .eintraege
        .iter_mut()
        .find(|e| e.pfad == vereinheitlicht)
    else {
        return false;
    };
    let neu = sterne.min(5);
    if eintrag.bewertung == neu {
        return false;
    }
    eintrag.bewertung = neu;
    true
}

/// Setzt die Farbmarkierung. `None` nimmt sie weg.
///
/// Eine unbekannte Farbe wird abgewiesen, nicht gespeichert: Sie hätte in
/// der Oberfläche keinen Farbwert und stünde als unsichtbare Markierung da.
pub fn setze_farbe(
    bibliothek: &mut Bibliothek,
    pfad: &str,
    farbe: Option<&str>,
) -> Result<bool, String> {
    if let Some(f) = farbe
        && !FARBEN.contains(&f)
    {
        return Err(format!(
            "Unbekannte Farbe „{f}“ — erlaubt sind: {}",
            FARBEN.join(", ")
        ));
    }
    let vereinheitlicht = vereinheitliche(std::path::Path::new(pfad));
    let Some(eintrag) = bibliothek
        .eintraege
        .iter_mut()
        .find(|e| e.pfad == vereinheitlicht)
    else {
        return Ok(false);
    };
    let neu = farbe.map(str::to_string);
    if eintrag.farbe == neu {
        return Ok(false);
    }
    eintrag.farbe = neu;
    Ok(true)
}

/// Trägt Tempo und Tonart eines Tracks nach. `None` ergänzt, es löscht nicht.
///
/// Ein `Some` überschreibt weiterhin bedingungslos — die frischere Messung gilt.
pub fn merke_analyse(
    bibliothek: &mut Bibliothek,
    pfad: &str,
    bpm: Option<f64>,
    camelot: Option<&str>,
    gitter: Option<(f64, f64, u8)>,
) -> bool {
    let Some(eintrag) = bibliothek.eintraege.iter_mut().find(|e| e.pfad == pfad) else {
        return false;
    };
    // Handarbeit schlägt Analyse: Wer Tempo oder Tonart selbst eingetragen hat, kennt
    // sein Stück besser als der Erkenner — und der Erkenner schweigt bei schwierigem
    // Material ohnehin. Der Ausstieg steht vor dem Vergleich, damit hier gar
    // nichts überschrieben wird.
    if eintrag.von_hand {
        return false;
    }
    let neu_bpm = bpm.filter(|b| b.is_finite() && *b > 0.0);
    let neu_camelot = camelot.map(str::to_string);

    // Zwei getrennte Prüfungen und kein gemeinsamer Vergleich: Ein Aufruf
    // darf das Tempo bringen und die Tonart offenlassen, und dann muss
    // genau das Tempo geschrieben werden — nicht beides oder keins.
    let mut geaendert = false;
    if neu_bpm.is_some() && eintrag.bpm != neu_bpm {
        eintrag.bpm = neu_bpm;
        geaendert = true;
    }
    if neu_camelot.is_some() && eintrag.camelot != neu_camelot {
        eintrag.camelot = neu_camelot;
        geaendert = true;
    }
    // Das Gitter, nach derselben Regel — und als Ganzes. Ein Anker ohne
    // Abstand wäre die halbe Wahrheit, aus der `gitter()` ohnehin `None`
    // machen müsste; also wird er gar nicht erst geschrieben.
    if let Some((anker, intervall, takt)) =
        gitter.filter(|(a, i, t)| a.is_finite() && i.is_finite() && *i > 0.0 && *t > 0)
        && (eintrag.anker_s != Some(anker)
            || eintrag.intervall_s != Some(intervall)
            || eintrag.schlaege_je_takt != Some(takt))
    {
        eintrag.anker_s = Some(anker);
        eintrag.intervall_s = Some(intervall);
        eintrag.schlaege_je_takt = Some(takt);
        geaendert = true;
    }
    geaendert
}

/// Die Einträge, denen Tempo oder Tonart fehlt — Pfad und Name.
///
/// Die Auswahl der Stapelanalyse, als reine Funktion: Sie fasst keine Datei an und
/// keinen Zustand, und genau deshalb ist sie ohne Engine prüfbar. Der Handler in
/// `ws.rs` bekommt von ihr nur eine Liste.
pub fn ohne_analyse(bibliothek: &Bibliothek) -> Vec<(String, String)> {
    bibliothek
        .eintraege
        .iter()
        .filter(|e| e.bpm.is_none() || e.camelot.is_none())
        .map(|e| (e.pfad.clone(), e.name.clone()))
        .collect()
}

/// Trägt die Hotcues eines Tracks nach.
///
/// Anders als [`merke_analyse`] legt diese Funktion einen Eintrag an,
/// wenn es noch keinen gibt: Wer eine Marke setzt, meint diesen Track, und
/// eine Marke, die still verfällt, wäre schlimmer als ein Eintrag mehr.
/// Ein blosses Laden fügt weiterhin nichts hinzu — nur das Markieren.
pub fn merke_hotcues(
    bibliothek: &mut Bibliothek,
    pfad: &str,
    name: &str,
    hotcues: [Option<f64>; ANZAHL_HOTCUES],
) -> bool {
    if let Some(eintrag) = bibliothek.eintraege.iter_mut().find(|e| e.pfad == pfad) {
        if eintrag.hotcues == hotcues {
            return false;
        }
        eintrag.hotcues = hotcues;
        return true;
    }
    if bibliothek.eintraege.len() >= MAX_EINTRAEGE {
        warn!(pfad, "Bibliothek voll, Marken nicht gemerkt");
        return false;
    }
    bibliothek.eintraege.push(Eintrag {
        pfad: pfad.to_string(),
        name: name.to_string(),
        hotcues,
        ..Eintrag::default()
    });
    true
}

/// Die titelgebundenen Marken eines Titels, nach Stelle geordnet. Unbekannt heisst:
/// keine.
pub fn titel_marken_von(bibliothek: &Bibliothek, pfad: &str) -> Vec<TitelMarke> {
    bibliothek
        .eintraege
        .iter()
        .find(|e| e.pfad == pfad)
        .map(|e| e.marken.clone())
        .unwrap_or_default()
}

/// Ein Markenname: ohne Leerraum am Rand, nicht leer, höchstens
/// [`MAX_MARKENNAME`] Zeichen, ohne Steuerzeichen.
fn markenname(roh: &str) -> Result<String, String> {
    let name = roh.trim();
    if name.is_empty()
        || name.chars().count() > MAX_MARKENNAME
        || name.chars().any(char::is_control)
    {
        return Err(format!(
            "Ein Markenname ist nicht leer, höchstens {MAX_MARKENNAME} Zeichen lang und ohne Steuerzeichen"
        ));
    }
    Ok(name.to_string())
}

/// Setzt, benennt oder löscht eine titelgebundene Marke.
///
/// Wirkt auf einen Titel: Welche Decks ihn gerade zeigen, ist eine Folge, kein
/// Teil des Befehls. Setzen legt wie [`merke_hotcues`] einen Eintrag an, wenn der
/// Titel noch keinen hat — wer eine Marke setzt, meint diesen Titel.
pub fn titel_marke(
    bibliothek: &mut Bibliothek,
    pfad: &str,
    tat: TitelMarkenTat,
) -> Result<TitelMarke, String> {
    let vereinheitlicht = vereinheitliche(Path::new(pfad));
    if vereinheitlicht.is_empty() {
        return Err("Ohne Pfad gibt es keinen Titel für die Marke".to_string());
    }
    let index = bibliothek
        .eintraege
        .iter()
        .position(|e| e.pfad == vereinheitlicht);
    match tat {
        TitelMarkenTat::Setzen { id, s, name } => {
            if !s.is_finite() || s < 0.0 {
                return Err(format!("Die Stelle {s} liegt nicht in der Quelle"));
            }
            let name = match name {
                Some(n) => Some(markenname(&n)?),
                None => None,
            };
            let index = match index {
                Some(i) => i,
                None => {
                    if bibliothek.eintraege.len() >= MAX_EINTRAEGE {
                        return Err("Die Bibliothek ist voll; die Marke wurde nicht gesetzt".into());
                    }
                    let stamm = Path::new(&vereinheitlicht)
                        .file_stem()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| vereinheitlicht.clone());
                    bibliothek.eintraege.push(Eintrag {
                        pfad: vereinheitlicht.clone(),
                        name: stamm,
                        ..Eintrag::default()
                    });
                    bibliothek.eintraege.len() - 1
                }
            };
            let eintrag = &mut bibliothek.eintraege[index];
            if let Some(dauer) = eintrag.dauer_s.filter(|d| d.is_finite() && *d > 0.0)
                && s > dauer
            {
                return Err(format!(
                    "Die Stelle {s:.3} s liegt hinter dem Ende des Titels ({dauer:.3} s)"
                ));
            }
            if eintrag.marken.len() >= MAX_TITELMARKEN {
                return Err(format!("Höchstens {MAX_TITELMARKEN} Marken je Titel"));
            }
            let id = match id {
                Some(gewuenscht) if eintrag.marken.iter().any(|m| m.id == gewuenscht) => {
                    return Err(format!(
                        "Die Marke {gewuenscht} gibt es an diesem Titel schon"
                    ));
                }
                Some(gewuenscht) if gewuenscht > 0 => gewuenscht,
                _ => eintrag.marken.iter().map(|m| m.id).max().unwrap_or(0) + 1,
            };
            let marke = TitelMarke {
                id,
                name: name.unwrap_or_else(|| format!("Marke {id}")),
                s,
            };
            eintrag.marken.push(marke.clone());
            eintrag
                .marken
                .sort_by(|a, b| a.s.total_cmp(&b.s).then(a.id.cmp(&b.id)));
            Ok(marke)
        }
        TitelMarkenTat::Benennen { id, name } => {
            let name = markenname(&name)?;
            let marke = index
                .and_then(|i| {
                    bibliothek.eintraege[i]
                        .marken
                        .iter_mut()
                        .find(|m| m.id == id)
                })
                .ok_or_else(|| format!("Die Marke {id} gibt es an diesem Titel nicht"))?;
            marke.name = name;
            Ok(marke.clone())
        }
        TitelMarkenTat::Loeschen { id } => {
            let eintrag = index
                .map(|i| &mut bibliothek.eintraege[i])
                .ok_or_else(|| format!("Die Marke {id} gibt es an diesem Titel nicht"))?;
            let stelle = eintrag
                .marken
                .iter()
                .position(|m| m.id == id)
                .ok_or_else(|| format!("Die Marke {id} gibt es an diesem Titel nicht"))?;
            Ok(eintrag.marken.remove(stelle))
        }
    }
}

/// Die gemerkten Hotcues eines Tracks. Unbekannt heißt: acht leere Marken.
pub fn hotcues_von(bibliothek: &Bibliothek, pfad: &str) -> [Option<f64>; ANZAHL_HOTCUES] {
    bibliothek
        .eintraege
        .iter()
        .find(|e| e.pfad == pfad)
        .map(|e| e.hotcues)
        .unwrap_or_default()
}

/// Prüft, ob ein Text die Camelot-Form `1A` … `12B` hat.
///
/// Es gibt im Projekt sonst keine solche Prüfung: `analyze::tonart` erzeugt
/// Camelot-Werte aus Arithmetik und muss sie nie lesen.
pub fn ist_camelot(text: &str) -> bool {
    let Some(buchstabe) = text.chars().last() else {
        return false;
    };
    if buchstabe != 'A' && buchstabe != 'B' {
        return false;
    }
    // `A` und `B` sind je ein Byte — der Schnitt liegt sicher auf einer Grenze.
    let zahl = &text[..text.len() - 1];
    if zahl.is_empty() || zahl.starts_with('0') || !zahl.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    matches!(zahl.parse::<u32>(), Ok(n) if (1..=12).contains(&n))
}

/// Setzt Tempo und Tonart von Hand.
///
/// Jedes der beiden Felder kennt drei Zustände, und der Aufrufer drückt sie
/// über die doppelte Option aus:
///
/// | Wert | Bedeutung |
/// |---|---|
/// | `None` | nicht genannt — der Eintrag behält, was er hat |
/// | `Some(None)` | gelöscht |
/// | `Some(Some(w))` | auf `w` gesetzt |
///
/// Ein gesetzter Wert macht den Eintrag zur Handarbeit; sind danach beide
/// Felder leer, gibt er sich wieder frei und die nächste Analyse darf ihn
/// füllen. Gibt zurück, ob sich etwas geändert hat — nur dann lohnt das
/// Speichern.
pub fn setze_von_hand(
    bibliothek: &mut Bibliothek,
    pfad: &str,
    bpm: Option<Option<f64>>,
    camelot: Option<Option<&str>>,
) -> Result<bool, String> {
    // Erst prüfen, dann anfassen: Ein abgewiesener Camelot-Wert darf nicht ein
    // schon geschriebenes BPM hinterlassen.
    if let Some(Some(wert)) = bpm
        && !(wert.is_finite() && wert > 0.0)
    {
        return Err(format!("bpm muss endlich und größer 0 sein, nicht {wert}"));
    }
    if let Some(Some(text)) = camelot
        && !ist_camelot(text)
    {
        return Err(format!(
            "Die Tonart muss die Form 1A bis 12B haben, nicht {text:?}"
        ));
    }
    if bpm.is_none() && camelot.is_none() {
        // Nichts genannt heisst nichts zu tun. Ohne diesen Ausstieg würde die
        // Neuberechnung unten einen rein analysierten Eintrag zur Handarbeit
        // erklären, nur weil jemand einen leeren Befehl geschickt hat.
        return Ok(false);
    }
    let Some(eintrag) = bibliothek.eintraege.iter_mut().find(|e| e.pfad == pfad) else {
        return Err(format!("kein Eintrag mit dem Pfad {pfad}"));
    };

    let vorher = (eintrag.bpm, eintrag.camelot.clone(), eintrag.von_hand);
    if let Some(neu) = bpm {
        eintrag.bpm = neu;
    }
    if let Some(neu) = camelot {
        eintrag.camelot = neu.map(str::to_string);
    }
    // Aus dem Zustand abgeleitet, nicht aus dem Befehl: Wer beides löscht,
    // bekommt seinen Eintrag zurück in die Obhut der Analyse.
    eintrag.von_hand = eintrag.bpm.is_some() || eintrag.camelot.is_some();

    Ok(vorher != (eintrag.bpm, eintrag.camelot.clone(), eintrag.von_hand))
}

/// Sucht in der Bibliothek.
///
/// Alle Wörter des Suchbegriffs müssen vorkommen, in beliebiger Reihenfolge — so
/// findet „nord rund" auch „Nord Funk — Rund um den See". Eine Volltextsuche mit
/// Rangfolge wäre ein eigenes Projekt und für eine Sammlung dieser Grösse nicht
/// nötig.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Sortierung {
    /// Dateiname — die Ordnung, in der die Bibliothek ohnehin liegt.
    #[default]
    Name,
    Titel,
    Interpret,
    Bpm,
    Tonart,
    Dauer,
    Bewertung,
}

/// Vergleicht zwei Einträge nach dem gewählten Schlüssel.
///
/// Fehlende Werte stehen immer hinten, in beiden Richtungen. Ein Track ohne BPM
/// ist nicht „langsam" — er ist unbekannt, und Unbekanntes gehört ans Ende einer
/// Liste, nicht an ihren Anfang.
fn vergleiche(a: &Eintrag, b: &Eintrag, nach: Sortierung, absteigend: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    /// Ordnet zwei Optionen: `None` immer hinten, `Some` nach `f`.
    fn opt<T, F: Fn(&T, &T) -> Ordering>(
        a: Option<&T>,
        b: Option<&T>,
        absteigend: bool,
        f: F,
    ) -> Ordering {
        match (a, b) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(x), Some(y)) => {
                let o = f(x, y);
                if absteigend { o.reverse() } else { o }
            }
        }
    }

    let dreh = |o: Ordering| if absteigend { o.reverse() } else { o };

    let haupt = match nach {
        Sortierung::Name => dreh(a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        Sortierung::Titel => opt(a.titel.as_ref(), b.titel.as_ref(), absteigend, |x, y| {
            x.to_lowercase().cmp(&y.to_lowercase())
        }),
        Sortierung::Interpret => opt(
            a.interpret.as_ref(),
            b.interpret.as_ref(),
            absteigend,
            |x, y| x.to_lowercase().cmp(&y.to_lowercase()),
        ),
        // `total_cmp` und nicht `partial_cmp().unwrap()`: Ein NaN aus einer
        // kaputten Analyse darf die Sortierung nicht zum Absturz bringen.
        Sortierung::Bpm => opt(a.bpm.as_ref(), b.bpm.as_ref(), absteigend, |x, y| {
            x.total_cmp(y)
        }),
        Sortierung::Tonart => opt(
            a.camelot.as_ref(),
            b.camelot.as_ref(),
            absteigend,
            |x, y| camelot_ordnung(x).cmp(&camelot_ordnung(y)),
        ),
        Sortierung::Dauer => opt(
            a.dauer_s.as_ref(),
            b.dauer_s.as_ref(),
            absteigend,
            |x, y| x.total_cmp(y),
        ),
        // Bewertung 0 heisst unbewertet und ist kein kleiner Wert:
        // dieselbe Regel wie bei den Optionen oben.
        Sortierung::Bewertung => opt(
            (a.bewertung > 0).then_some(&a.bewertung),
            (b.bewertung > 0).then_some(&b.bewertung),
            absteigend,
            |x, y| x.cmp(y),
        ),
    };

    // Gleichstand nach dem Namen — sonst wechselte die Reihenfolge zweier
    // 128-bpm-Tracks bei jeder Abfrage, und die Liste flackerte.
    if haupt == Ordering::Equal {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.pfad.cmp(&b.pfad))
    } else {
        haupt
    }
}

/// Bringt eine Camelot-Angabe in eine Ordnung, die musikalisch etwas sagt.
///
/// „10A" gehört neben „10B" und nicht zwischen „1A" und „2A" — als Text
/// verglichen käme aber genau das heraus. Also erst die Zahl, dann der
/// Buchstabe.
fn camelot_ordnung(s: &str) -> (u8, u8) {
    let zahl: u8 = s
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0);
    let buchstabe = s.chars().last().map(|c| c as u8).unwrap_or(0);
    (zahl, buchstabe)
}

/// Sucht in der Vorgabe-Ordnung (Dateiname, aufsteigend).
///
/// `#[cfg(test)]`, weil nur Tests sie brauchen: Der Server kennt die gewählte
/// Ordnung und ruft [`suche_sortiert`] direkt. Ohne die Markierung meldet `clippy
/// --all-targets` sie zu Recht als toten Code — dieselbe Entscheidung wie bei
/// `Sequenzer::phase`.
#[cfg(test)]
pub fn suche<'a>(
    bibliothek: &'a Bibliothek,
    begriff: &str,
    playlist: Option<&str>,
    grenze: usize,
) -> Vec<&'a Eintrag> {
    suche_sortiert(
        bibliothek,
        begriff,
        playlist,
        grenze,
        Sortierung::Name,
        false,
    )
}

/// Wie [`suche`], aber mit wählbarer Ordnung.
pub fn suche_sortiert<'a>(
    bibliothek: &'a Bibliothek,
    begriff: &str,
    playlist: Option<&str>,
    grenze: usize,
    nach: Sortierung,
    absteigend: bool,
) -> Vec<&'a Eintrag> {
    let erlaubt: Option<HashSet<&str>> = playlist.map(|name| {
        bibliothek
            .playlists
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.pfade.iter().map(String::as_str).collect())
            .unwrap_or_default()
    });

    let bedingungen = crate::suchabfrage::zerlege(begriff);

    let mut treffer: Vec<&Eintrag> = bibliothek
        .eintraege
        .iter()
        .filter(|e| erlaubt.as_ref().is_none_or(|p| p.contains(e.pfad.as_str())))
        .filter(|e| bedingungen.iter().all(|b| e.erfuellt(b)))
        .collect();

    // Erst sortieren, dann Abschneiden. Andersherum wären es die
    // alphabetisch ersten `grenze` Treffer, nach BPM geordnet — und das ist
    // etwas völlig anderes als die `grenze` langsamsten.
    treffer.sort_by(|a, b| vergleiche(a, b, nach, absteigend));
    treffer.truncate(grenze);
    treffer
}

/// Wie lang ein Name oder ein Schlagwort hoechstens sein darf.
///
/// Dieselbe Zahl wie bei den Playlists, und aus demselben Grund: Ein Name,
/// der die Seitenleiste sprengt, ist kein Name mehr.
const MAX_NAME: usize = 48;

/// Zwoelf: Mehr Schlagworte an einem Track ordnen nichts mehr. Die Grenze steht
/// hier und nicht in der Oberflaeche: Sonst haette der naechste Client eine andere.
pub const MAX_TAGS: usize = 12;

pub const MAX_SMARTKISTEN: usize = 64;

/// Bringt ein Schlagwort in die Form, in der es gespeichert wird.
///
/// Kleingeschrieben und ohne Rand-Leerzeichen: „Warmup", „warmup " und
/// „ warmup" sind dasselbe Schlagwort. Alles andere fuehrte zu drei
/// Eintraegen in der Seitenleiste, die gleich aussehen.
fn saubere_marke(roh: &str) -> Option<String> {
    let s = roh.trim().to_lowercase();
    if s.is_empty() || s.chars().count() > MAX_NAME || s.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(s)
}

/// Setzt die Schlagworte eines Tracks. Eine leere Liste nimmt alle weg.
///
/// Gibt `true` zurueck, wenn sich wirklich etwas geaendert hat — sonst
/// schriebe jeder Klick die ganze Datei neu.
pub fn setze_tags(
    bibliothek: &mut Bibliothek,
    pfad: &str,
    tags: &[String],
) -> Result<bool, String> {
    let vereinheitlicht = vereinheitliche(std::path::Path::new(pfad));

    let mut sauber: Vec<String> = Vec::new();
    for roh in tags {
        let Some(t) = saubere_marke(roh) else {
            return Err(format!(
                "Schlagwort {roh:?} ist leer, zu lang oder enthaelt Steuerzeichen"
            ));
        };
        // Ohne Doppelte, und die Reihenfolge der ersten Nennung bleibt:
        // `dedup` allein wuerde nur direkte Nachbarn erwischen.
        if !sauber.contains(&t) {
            sauber.push(t);
        }
    }
    if sauber.len() > MAX_TAGS {
        return Err(format!("Hoechstens {MAX_TAGS} Schlagworte je Track"));
    }

    let Some(eintrag) = bibliothek
        .eintraege
        .iter_mut()
        .find(|e| e.pfad == vereinheitlicht)
    else {
        return Err("Der Track steht nicht in der Bibliothek".to_string());
    };
    if eintrag.tags == sauber {
        return Ok(false);
    }
    eintrag.tags = sauber;
    Ok(true)
}

/// Alle vergebenen Schlagworte, alphabetisch und ohne Doppelte.
pub fn alle_tags(bibliothek: &Bibliothek) -> Vec<String> {
    let mut raus: Vec<String> = bibliothek
        .eintraege
        .iter()
        .flat_map(|e| e.tags.iter().cloned())
        .collect();
    raus.sort();
    raus.dedup();
    raus
}

/// Legt eine Smart-Kiste an, aendert sie, oder loescht sie mit leerer Abfrage.
pub fn setze_smartkiste(
    bibliothek: &mut Bibliothek,
    name: &str,
    abfrage: &str,
) -> Result<(), String> {
    let Some(sauber) = saubere_marke(name).map(|_| name.trim().to_string()) else {
        return Err("Der Name ist leer, zu lang oder enthaelt Steuerzeichen".to_string());
    };

    let frage = abfrage.trim();
    if frage.is_empty() {
        bibliothek.smartkisten.retain(|k| k.name != sauber);
        return Ok(());
    }
    if frage.chars().count() > 200 {
        return Err("Die Abfrage ist zu lang (hoechstens 200 Zeichen)".to_string());
    }

    match bibliothek.smartkisten.iter_mut().find(|k| k.name == sauber) {
        Some(vorhanden) => vorhanden.abfrage = frage.to_string(),
        None => {
            if bibliothek.smartkisten.len() >= MAX_SMARTKISTEN {
                return Err(format!("Hoechstens {MAX_SMARTKISTEN} Smart-Kisten"));
            }
            bibliothek.smartkisten.push(SmartKiste {
                name: sauber,
                abfrage: frage.to_string(),
            });
        }
    }
    bibliothek.smartkisten.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(())
}

/// Legt eine Playlist an, ändert sie, oder löscht sie mit leerer Liste.
pub fn setze_playlist(
    bibliothek: &mut Bibliothek,
    name: &str,
    pfade: Vec<String>,
) -> Result<(), String> {
    let sauber = playlist_name(name)?;

    if pfade.is_empty() {
        bibliothek.playlists.retain(|p| p.name != sauber);
        return Ok(());
    }

    // Nur Pfade aufnehmen, die es in der Bibliothek gibt. Eine Playlist, die
    // auf nichts zeigt, sieht aus wie ein Fehler des Programms.
    let bekannt: HashSet<&str> = bibliothek
        .eintraege
        .iter()
        .map(|e| e.pfad.as_str())
        .collect();
    let gefiltert: Vec<String> = pfade
        .into_iter()
        .filter(|p| bekannt.contains(p.as_str()))
        .collect();
    if gefiltert.is_empty() {
        return Err("Keiner der Pfade steht in der Bibliothek".to_string());
    }

    match bibliothek.playlists.iter_mut().find(|p| p.name == sauber) {
        Some(vorhanden) => vorhanden.pfade = gefiltert,
        None => bibliothek.playlists.push(Playlist {
            name: sauber.to_string(),
            pfade: gefiltert,
        }),
    }
    bibliothek.playlists.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(())
}

fn playlist_name(name: &str) -> Result<&str, String> {
    let sauber = name.trim();
    if sauber.is_empty() {
        return Err("Der Name darf nicht leer sein".to_string());
    }
    if sauber.chars().count() > 48 {
        return Err("Der Name ist zu lang (höchstens 48 Zeichen)".to_string());
    }
    if sauber.chars().any(|c| c.is_control()) {
        return Err("Der Name enthält Steuerzeichen".to_string());
    }

    Ok(sauber)
}

#[cfg(test)]
mod tests {

    /// Die Meldung nach dem Einlesen nennt nur, was nicht null ist.
    #[test]
    fn die_meldung_nach_dem_einlesen_laesst_die_nullen_weg() {
        let satz = |neu, bekannt, unlesbar, abgeschnitten| {
            Scanergebnis {
                neu,
                bekannt,
                unlesbar,
                gesamt: neu + bekannt,
                abgeschnitten,
            }
            .meldung()
        };
        assert_eq!(satz(18, 0, 0, false), "18 neu");
        assert_eq!(satz(0, 18, 0, false), "18 schon bekannt");
        assert_eq!(satz(3, 9, 0, false), "3 neu, 9 schon bekannt");
        assert_eq!(satz(2, 0, 1, false), "2 neu, 1 nicht lesbar");
        assert_eq!(satz(0, 0, 4, false), "4 nicht lesbar");
        // Ein leerer Ordner sagt das auch: kein leerer Satz.
        assert_eq!(satz(0, 0, 0, false), "0 neu");
        assert_eq!(
            satz(5, 0, 0, true),
            "5 neu (Grenze erreicht, nicht alles eingelesen)"
        );
    }

    /// Zwei Bibliotheken mit zwei Pfaden schreiben zwei Dateien.
    #[test]
    fn jede_bibliothek_schreibt_in_ihre_eigene_datei() {
        let basis = crate::testordner::Testordner::neu("datei-test");
        let a = basis.join("a").join("bibliothek.json");
        let b = basis.join("b").join("bibliothek.json");

        let mut ba = lade_aus(a.clone());
        ba.eintraege.push(Eintrag {
            pfad: "C:/x/a.wav".to_string(),
            ..Default::default()
        });
        let bb = lade_aus(b.clone());
        speichere(&ba).unwrap();
        speichere(&bb).unwrap();

        let wieder_a = lade_aus(a.clone());
        let wieder_b = lade_aus(b.clone());
        assert_eq!(wieder_a.eintraege.len(), 1, "a hat ihren Eintrag");
        assert_eq!(wieder_b.eintraege.len(), 0, "b ist leer geblieben");
        assert_eq!(wieder_a.datei, a, "der Pfad kommt mit");
        // Kontrolle: das Feld steht nicht in der Datei.
        let text = std::fs::read_to_string(&a).unwrap();
        assert!(!text.contains("datei"), "{text}");
        let _ = std::fs::remove_dir_all(&basis);
    }

    use super::*;

    /// Ein Verbatim-Praefix darf keinen zweiten Eintrag erzeugen.
    ///
    /// Mit und ohne das Praefix ist es dieselbe Datei.
    #[test]
    fn zusammenfallende_doppel_verschmelzen_statt_zu_verschwinden() {
        let mut b = Bibliothek::default();
        // Der Eintrag vom Einlesen: Dauer ja, Analyse nein.
        b.eintraege.push(Eintrag {
            pfad: "C:/musik/lied.wav".into(),
            name: "lied".into(),
            dauer_s: Some(638.96),
            tags: vec!["abend".into()],
            ..Default::default()
        });
        // Derselbe Track vom Analysieren: Analyse ja, Dauer nein.
        b.eintraege.push(Eintrag {
            pfad: "C:/musik/lied.wav".into(),
            name: "lied".into(),
            bpm: Some(140.877),
            camelot: Some("8A".into()),
            bewertung: 4,
            tags: vec!["haus".into()],
            ..Default::default()
        });

        // Die echte Funktion, nicht eine Kopie ihrer Schleife.
        let zusammen = verschmelze_doppel(std::mem::take(&mut b.eintraege));

        assert_eq!(zusammen.len(), 1, "die beiden sind ein Track");
        let e = &zusammen[0];
        assert_eq!(e.dauer_s, Some(638.96), "die Dauer aus dem ersten");
        assert_eq!(e.bpm, Some(140.877), "die BPM aus dem zweiten");
        assert_eq!(
            e.camelot.as_deref(),
            Some("8A"),
            "die Tonart aus dem zweiten"
        );
        assert_eq!(e.bewertung, 4, "die Sterne aus dem zweiten");
        assert_eq!(e.tags, vec!["abend".to_string(), "haus".to_string()]);
    }

    #[cfg(windows)] // Laufwerk, Rückstrich und Verbatim-Vorsatz gibt es nur dort
    #[test]
    fn verbatim_praefix_ergibt_denselben_pfad() {
        let normal = vereinheitliche(std::path::Path::new(r"C:\musik\lied.wav"));
        let verbatim = vereinheitliche(std::path::Path::new(r"\\?\C:\musik\lied.wav"));
        assert_eq!(
            normal, verbatim,
            "Verbatim-Praefix erzeugt einen zweiten Bibliothekseintrag"
        );
    }

    #[test]
    fn schlagworte_werden_vereinheitlicht_und_entdoppelt() {
        let mut b = Bibliothek::default();
        b.eintraege.push(Eintrag {
            pfad: vereinheitliche(std::path::Path::new("C:/musik/a.wav")),
            name: "a".into(),
            ..Default::default()
        });
        let pfad = "C:/musik/a.wav";

        // Gross, klein, mit Rand-Leerzeichen und doppelt - alles dasselbe.
        let gesetzt = setze_tags(
            &mut b,
            pfad,
            &["Warmup".into(), " warmup ".into(), "PEAKTIME".into()],
        )
        .unwrap();
        assert!(gesetzt);
        assert_eq!(b.eintraege[0].tags, vec!["warmup", "peaktime"]);

        // Dasselbe noch einmal ist keine Aenderung - sonst schriebe jeder
        // Klick die ganze Datei neu.
        assert!(!setze_tags(&mut b, pfad, &["warmup".into(), "peaktime".into()]).unwrap());

        // Und leer nimmt alles weg.
        assert!(setze_tags(&mut b, pfad, &[]).unwrap());
        assert!(b.eintraege[0].tags.is_empty());
    }

    #[test]
    fn ein_unmoegliches_schlagwort_wird_abgewiesen() {
        let mut b = Bibliothek::default();
        b.eintraege.push(Eintrag {
            pfad: vereinheitliche(std::path::Path::new("C:/musik/a.wav")),
            name: "a".into(),
            ..Default::default()
        });
        let pfad = "C:/musik/a.wav";

        assert!(setze_tags(&mut b, pfad, &["   ".into()]).is_err(), "leer");
        assert!(
            setze_tags(&mut b, pfad, &["a\u{7}b".into()]).is_err(),
            "Steuerzeichen"
        );
        assert!(
            setze_tags(&mut b, pfad, &["x".repeat(49)]).is_err(),
            "zu lang"
        );
        let viele: Vec<String> = (0..MAX_TAGS + 1).map(|i| format!("t{i}")).collect();
        assert!(setze_tags(&mut b, pfad, &viele).is_err(), "zu viele");

        // Und keiner der Fehlversuche darf etwas hinterlassen haben.
        assert!(b.eintraege[0].tags.is_empty());
    }

    #[test]
    fn nach_schlagworten_laesst_sich_suchen() {
        let mut b = Bibliothek::default();
        for (name, tags) in [
            ("a", vec!["warmup"]),
            ("b", vec!["peaktime"]),
            ("c", vec![]),
        ] {
            b.eintraege.push(Eintrag {
                pfad: vereinheitliche(std::path::Path::new(&format!("C:/musik/{name}.wav"))),
                name: name.into(),
                tags: tags.into_iter().map(String::from).collect(),
                ..Default::default()
            });
        }

        let namen = |q: &str| {
            suche(&b, q, None, usize::MAX)
                .into_iter()
                .map(|e| e.name.clone())
                .collect::<Vec<_>>()
        };

        assert_eq!(namen("tag:warmup"), vec!["a"]);
        assert_eq!(namen("tag:WARMUP"), vec!["a"], "Schreibweise ist egal");
        // `tag:keine` findet, was gar keines traegt - dieselbe
        // Sonderbedeutung wie bei `farbe:keine`.
        assert_eq!(namen("tag:keine"), vec!["c"]);
        assert!(namen("tag:gibtsnicht").is_empty());
    }

    #[test]
    fn ein_track_mit_mehreren_schlagworten_wird_von_jedem_gefunden() {
        // Der Unterschied zu Farbe und Bewertung: Ein Track traegt mehrere
        // Schlagworte, und jedes einzelne muss ihn finden.
        let mut b = Bibliothek::default();
        b.eintraege.push(Eintrag {
            pfad: vereinheitliche(std::path::Path::new("C:/musik/a.wav")),
            name: "a".into(),
            tags: vec!["warmup".into(), "vinyl".into(), "peaktime".into()],
            ..Default::default()
        });
        for q in ["tag:warmup", "tag:vinyl", "tag:peaktime"] {
            assert_eq!(suche(&b, q, None, usize::MAX).len(), 1, "{q}");
        }
        // Zwei Bedingungen wirken zusammen, nicht abwechselnd.
        assert_eq!(suche(&b, "tag:warmup tag:vinyl", None, usize::MAX).len(), 1);
        assert_eq!(
            suche(&b, "tag:warmup tag:techno", None, usize::MAX).len(),
            0
        );
    }

    #[test]
    fn alle_schlagworte_stehen_alphabetisch_und_einmal_da() {
        let mut b = Bibliothek::default();
        for tags in [vec!["zeta", "alpha"], vec!["alpha"], vec![]] {
            b.eintraege.push(Eintrag {
                pfad: vereinheitliche(std::path::Path::new(&format!(
                    "C:/musik/{}.wav",
                    b.eintraege.len()
                ))),
                tags: tags.into_iter().map(String::from).collect(),
                ..Default::default()
            });
        }
        assert_eq!(alle_tags(&b), vec!["alpha", "zeta"]);
    }

    #[test]
    fn smartkisten_merken_sich_die_frage_nicht_die_antwort() {
        let mut b = Bibliothek::default();
        setze_smartkiste(&mut b, "Warmup", "bpm:>=120 bpm:<=126 tag:warmup").unwrap();
        assert_eq!(b.smartkisten.len(), 1);
        assert_eq!(b.smartkisten[0].abfrage, "bpm:>=120 bpm:<=126 tag:warmup");

        // Dasselbe noch einmal aendert die Abfrage, legt aber keine zweite an.
        setze_smartkiste(&mut b, "Warmup", "tag:warmup").unwrap();
        assert_eq!(b.smartkisten.len(), 1);
        assert_eq!(b.smartkisten[0].abfrage, "tag:warmup");

        // Eine leere Abfrage loescht.
        setze_smartkiste(&mut b, "Warmup", "  ").unwrap();
        assert!(b.smartkisten.is_empty());

        // Und ein leerer Name geht gar nicht.
        assert!(setze_smartkiste(&mut b, "  ", "tag:x").is_err());
    }

    #[test]
    fn marken_werden_gemerkt_und_wiedergefunden() {
        let mut b = Bibliothek::default();
        let mut cues = [None; ANZAHL_HOTCUES];
        cues[0] = Some(12.5);
        cues[3] = Some(90.0);

        // Ein unbekannter Track bekommt einen Eintrag — anders als bei
        // `merke_analyse`. Eine gesetzte Marke soll nicht still verfallen.
        assert!(merke_hotcues(&mut b, "C:/musik/a.mp3", "a", cues));
        assert_eq!(b.eintraege.len(), 1);
        assert_eq!(hotcues_von(&b, "C:/musik/a.mp3"), cues);

        // Zweimal dasselbe ist keine Änderung — sonst schriebe jeder Klick
        // die ganze Datei neu.
        assert!(!merke_hotcues(&mut b, "C:/musik/a.mp3", "a", cues));

        // Und ein Track, von dem nichts gemerkt ist, hat acht leere Marken.
        assert_eq!(hotcues_von(&b, "C:/musik/b.mp3"), [None; ANZAHL_HOTCUES]);
    }

    #[test]
    fn aeltere_dateien_ohne_marken_bleiben_lesbar() {
        let alt = r#"{"eintraege":[{"pfad":"C:/m/x.mp3","name":"x"}],"playlists":[]}"#;
        let b: Bibliothek = serde_json::from_str(alt).unwrap();
        assert_eq!(b.eintraege.len(), 1);
        assert_eq!(b.eintraege[0].hotcues, [None; ANZAHL_HOTCUES]);
    }

    fn eintrag(name: &str, titel: Option<&str>, interpret: Option<&str>) -> Eintrag {
        Eintrag {
            pfad: format!("C:/musik/{name}.mp3"),
            name: name.to_string(),
            titel: titel.map(str::to_string),
            interpret: interpret.map(str::to_string),
            ..Default::default()
        }
    }

    /// Eine grosse Bibliothek - so gross, wie eine echte werden kann.
    ///
    /// Jeder Eintrag traegt, was ein echter traegt: Titel, Interpret, Album,
    /// Dauer, BPM, Camelot, zwei Schlagworte. Eine Bibliothek aus nackten
    /// Pfaden waere zum Messen wertlos - sie serialisiert um ein Vielfaches
    /// schneller als eine, die jemand benutzt hat.
    fn grosse_bibliothek(n: usize) -> Bibliothek {
        let mut b = Bibliothek::default();
        for i in 0..n {
            b.eintraege.push(Eintrag {
                pfad: format!("C:/musik/ordner{}/track {i:05}.mp3", i % 40),
                name: format!("track {i:05}"),
                titel: Some(format!("Ein Titel mit Worten Nummer {i}")),
                interpret: Some(format!("Interpret {}", i % 300)),
                album: Some(format!("Album {}", i % 500)),
                dauer_s: Some(180.0 + (i % 240) as f64),
                bpm: Some(90.0 + (i % 80) as f64),
                camelot: Some(format!(
                    "{}{}",
                    i % 12 + 1,
                    if i % 2 == 0 { "A" } else { "B" }
                )),
                bewertung: (i % 6) as u8,
                tags: vec!["warmup".to_string(), format!("kiste{}", i % 20)],
                ..Default::default()
            });
        }
        b
    }

    /// Was ein Klick auf einen Stern kostet - gemessen, nicht geschaetzt.
    ///
    /// `#[ignore]`, und zwar aus demselben Grund wie beim Budgettest des
    /// Callbacks: Eine absolute Zeit ist eine Aussage ueber den Rechner. Sie
    /// gehoert in einen Bericht, nicht in eine Zusicherung, die auf einer
    /// belegten Maschine rot wird.
    #[test]
    #[ignore = "Zeitmessung: gehoert in einen Bericht, nicht in eine Zusicherung"]
    fn was_ein_stern_kostet() {
        use std::time::Instant;
        for n in [500usize, 2_000, 10_000] {
            let b = grosse_bibliothek(n);

            let t = Instant::now();
            let (_, text) = als_text(&b).expect("serialisierbar");
            let ser = t.elapsed();

            let t = Instant::now();
            let treffer = suche_sortiert(&b, "", None, usize::MAX, Sortierung::Bpm, false);
            let suche = t.elapsed();

            let t = Instant::now();
            let seite: Vec<Eintrag> = treffer.iter().take(200).map(|e| (*e).clone()).collect();
            let kopie = t.elapsed();

            println!(
                "{n:6} Eintraege: serialisieren {:7.2} ms ({} KiB) | suchen+sortieren {:6.2} ms ({} Treffer) | Seite kopieren {:5.2} ms ({} Zeilen)",
                ser.as_secs_f64() * 1000.0,
                text.len() / 1024,
                suche.as_secs_f64() * 1000.0,
                treffer.len(),
                kopie.as_secs_f64() * 1000.0,
                seite.len(),
            );
        }
    }

    fn beispiel() -> Bibliothek {
        Bibliothek {
            eintraege: vec![
                eintrag("01 rund", Some("Rund um den See"), Some("Nord Funk")),
                eintrag("02 seegang", Some("Seegang"), Some("Wellental")),
                eintrag("03 ohne tags", None, None),
            ],
            playlists: Vec::new(),
            smartkisten: Vec::new(),
            ..Default::default()
        }
    }

    /// Eine Bibliothek mit Zahlenwerten - fuer die Sortierung.
    ///
    /// Absichtlich mit Luecken: "03 ohne" hat weder BPM noch Tonart noch
    /// Dauer noch Bewertung. Genau daran entscheidet sich, ob Unbekanntes
    /// hinten steht.
    fn beispiel_mit_werten() -> Bibliothek {
        let mut b = Bibliothek {
            eintraege: vec![
                eintrag("02 mitte", Some("Mitte"), Some("B")),
                eintrag("01 schnell", Some("Schnell"), Some("C")),
                eintrag("03 ohne", None, None),
                eintrag("04 langsam", Some("Langsam"), Some("A")),
            ],
            playlists: Vec::new(),
            smartkisten: Vec::new(),
            ..Default::default()
        };
        b.eintraege[0].bpm = Some(128.0);
        b.eintraege[0].camelot = Some("9A".to_string());
        b.eintraege[0].dauer_s = Some(200.0);
        b.eintraege[0].bewertung = 3;
        b.eintraege[1].bpm = Some(174.0);
        b.eintraege[1].camelot = Some("10A".to_string());
        b.eintraege[1].dauer_s = Some(120.0);
        b.eintraege[1].bewertung = 5;
        b.eintraege[3].bpm = Some(90.0);
        b.eintraege[3].camelot = Some("2A".to_string());
        b.eintraege[3].dauer_s = Some(400.0);
        b.eintraege[3].bewertung = 1;
        b
    }

    #[test]
    fn nach_bpm_sortiert_aufsteigend_und_absteigend() {
        let b = beispiel_mit_werten();
        let auf = suche_sortiert(&b, "", None, 50, Sortierung::Bpm, false);
        assert_eq!(
            namen(auf),
            vec!["04 langsam", "02 mitte", "01 schnell", "03 ohne"],
            "aufsteigend: 90, 128, 174 - und der ohne BPM ganz hinten"
        );
        let ab = suche_sortiert(&b, "", None, 50, Sortierung::Bpm, true);
        assert_eq!(
            namen(ab),
            vec!["01 schnell", "02 mitte", "04 langsam", "03 ohne"],
            "absteigend dreht die Werte um - der ohne BPM bleibt hinten"
        );
    }

    #[test]
    fn fehlende_werte_stehen_in_beiden_richtungen_hinten() {
        // Das ist die Entscheidung, um die es geht: Ein Track ohne BPM ist
        // nicht langsam, sondern unbekannt.
        let b = beispiel_mit_werten();
        for absteigend in [false, true] {
            for nach in [
                Sortierung::Bpm,
                Sortierung::Tonart,
                Sortierung::Dauer,
                Sortierung::Bewertung,
                Sortierung::Titel,
                Sortierung::Interpret,
            ] {
                let t = suche_sortiert(&b, "", None, 50, nach, absteigend);
                assert_eq!(
                    t.last().map(|e| e.name.as_str()),
                    Some("03 ohne"),
                    "nach {nach:?}, absteigend={absteigend}: der Eintrag ohne Werte muss hinten stehen"
                );
            }
        }
    }

    #[test]
    fn die_tonart_wird_nach_der_zahl_geordnet_nicht_als_text() {
        // "10A" gehoert hinter "9A". Als Text verglichen kaeme "10A" vor
        // "2A" - und das Camelot-Rad waere unbrauchbar.
        let b = beispiel_mit_werten();
        let t = suche_sortiert(&b, "", None, 50, Sortierung::Tonart, false);
        assert_eq!(
            namen(t),
            vec!["04 langsam", "02 mitte", "01 schnell", "03 ohne"],
            "2A, 9A, 10A - in dieser Reihenfolge"
        );
    }

    #[test]
    fn sortiert_wird_vor_dem_abschneiden() {
        // Wer erst abschneidet, zeigt die alphabetisch ersten zwei nach BPM geordnet - und
        // das sind hier "01 schnell" und "02 mitte", nicht die beiden langsamsten.
        let b = beispiel_mit_werten();
        let t = suche_sortiert(&b, "", None, 2, Sortierung::Bpm, false);
        assert_eq!(
            namen(t),
            vec!["04 langsam", "02 mitte"],
            "die zwei LANGSAMSTEN, nicht die zwei alphabetisch ersten"
        );
    }

    #[test]
    fn gleichstand_wird_nach_dem_namen_entschieden() {
        // Sonst wechselte die Reihenfolge zweier 128er bei jeder Abfrage,
        // und die Liste flackerte unter dem Zeiger.
        let mut b = beispiel_mit_werten();
        b.eintraege[1].bpm = Some(128.0);
        let a = namen(suche_sortiert(&b, "", None, 50, Sortierung::Bpm, false));
        let c = namen(suche_sortiert(&b, "", None, 50, Sortierung::Bpm, false));
        assert_eq!(a, c, "zweimal dieselbe Abfrage, zweimal dieselbe Ordnung");
        // 90 kommt zuerst, dann die beiden 128er - und unter denen
        // entscheidet der Name.
        assert_eq!(a[0], "04 langsam", "90 bpm bleibt vorn");
        assert_eq!(
            (a[1].as_str(), a[2].as_str()),
            ("01 schnell", "02 mitte"),
            "bei Gleichstand entscheidet der Name"
        );
    }

    #[test]
    fn die_vorgabe_bleibt_der_dateiname() {
        let b = beispiel_mit_werten();
        assert_eq!(
            namen(suche(&b, "", None, 50)),
            vec!["01 schnell", "02 mitte", "03 ohne", "04 langsam"]
        );
    }

    #[test]
    fn suche_findet_ueber_tags_und_dateinamen() {
        let b = beispiel();
        assert_eq!(suche(&b, "nord", None, 50).len(), 1);
        assert_eq!(suche(&b, "seegang", None, 50).len(), 1);
        // Der Dateiname zählt mit, auch wenn es keine Tags gibt.
        assert_eq!(suche(&b, "ohne tags", None, 50).len(), 1);
    }

    #[test]
    fn woerter_duerfen_in_beliebiger_reihenfolge_stehen() {
        // Genau dafür ist die Suche gebaut: Man tippt, was einem einfällt.
        let b = beispiel();
        assert_eq!(suche(&b, "rund nord", None, 50).len(), 1);
        assert_eq!(suche(&b, "funk see", None, 50).len(), 1);
    }

    #[test]
    fn suche_ignoriert_gross_und_kleinschreibung() {
        let b = beispiel();
        assert_eq!(suche(&b, "NORD FUNK", None, 50).len(), 1);
    }

    #[test]
    fn leere_suche_gibt_alles() {
        let b = beispiel();
        assert_eq!(suche(&b, "", None, 50).len(), 3);
        assert_eq!(suche(&b, "   ", None, 50).len(), 3);
    }

    #[test]
    fn grenze_wird_eingehalten() {
        let b = beispiel();
        assert_eq!(suche(&b, "", None, 2).len(), 2);
    }

    #[test]
    fn playlist_filtert_die_suche() {
        let mut b = beispiel();
        let pfade = vec![b.eintraege[0].pfad.clone(), b.eintraege[1].pfad.clone()];
        setze_playlist(&mut b, "Warmup", pfade).unwrap();
        assert_eq!(suche(&b, "", Some("Warmup"), 50).len(), 2);
        assert_eq!(suche(&b, "nord", Some("Warmup"), 50).len(), 1);
        // Ein Track ausserhalb der Playlist wird nicht gefunden.
        assert_eq!(suche(&b, "ohne", Some("Warmup"), 50).len(), 0);
    }

    #[test]
    fn unbekannte_playlist_findet_nichts() {
        let b = beispiel();
        assert_eq!(suche(&b, "", Some("Gibt es nicht"), 50).len(), 0);
    }

    #[test]
    fn playlist_nimmt_nur_bekannte_pfade() {
        let mut b = beispiel();
        let pfade = vec![
            b.eintraege[0].pfad.clone(),
            "C:/nirgendwo/erfunden.mp3".to_string(),
        ];
        setze_playlist(&mut b, "Warmup", pfade).unwrap();
        assert_eq!(b.playlists[0].pfade.len(), 1);
    }

    #[test]
    fn playlist_ohne_gueltigen_pfad_wird_abgewiesen() {
        let mut b = beispiel();
        let ergebnis = setze_playlist(&mut b, "Leer", vec!["C:/nichts.mp3".to_string()]);
        assert!(ergebnis.is_err());
        assert!(b.playlists.is_empty());
    }

    #[test]
    fn leere_liste_loescht_die_playlist() {
        let mut b = beispiel();
        let pfad = b.eintraege[0].pfad.clone();
        setze_playlist(&mut b, "Warmup", vec![pfad]).unwrap();
        assert_eq!(b.playlists.len(), 1);
        setze_playlist(&mut b, "Warmup", Vec::new()).unwrap();
        assert!(b.playlists.is_empty());
    }

    #[test]
    fn playlistnamen_werden_geprueft() {
        let mut b = beispiel();
        let p = vec![b.eintraege[0].pfad.clone()];
        assert!(setze_playlist(&mut b, "", p.clone()).is_err());
        assert!(setze_playlist(&mut b, "mit\nUmbruch", p.clone()).is_err());
        assert!(setze_playlist(&mut b, &"x".repeat(49), p.clone()).is_err());
        assert!(setze_playlist(&mut b, "Straßen-Set 2", p).is_ok());
    }

    #[test]
    fn analyse_wird_nachgetragen() {
        let mut b = beispiel();
        let pfad = b.eintraege[0].pfad.clone();
        assert!(merke_analyse(&mut b, &pfad, Some(123.45), Some("8A"), None));
        assert_eq!(b.eintraege[0].bpm, Some(123.45));
        assert_eq!(b.eintraege[0].camelot.as_deref(), Some("8A"));
        // Zweimal dasselbe ändert nichts — dann muss auch nicht gespeichert werden.
        assert!(!merke_analyse(
            &mut b,
            &pfad,
            Some(123.45),
            Some("8A"),
            None
        ));
    }

    #[test]
    fn analyse_fuer_unbekannten_pfad_tut_nichts() {
        let mut b = beispiel();
        assert!(!merke_analyse(
            &mut b,
            "C:/nichts.mp3",
            Some(120.0),
            None,
            None
        ));
    }

    /// Das Beatgrid wird nachgetragen und wieder ganz herausgegeben.
    #[test]
    fn gitter_wird_nachgetragen_und_ganz_gelesen() {
        let mut b = beispiel();
        let pfad = b.eintraege[0].pfad.clone();
        assert_eq!(b.eintraege[0].gitter(), None);

        assert!(merke_analyse(
            &mut b,
            &pfad,
            Some(128.0),
            None,
            Some((0.9375, 0.46875, 4))
        ));
        assert_eq!(b.eintraege[0].anker_s, Some(0.9375));
        assert_eq!(b.eintraege[0].intervall_s, Some(0.46875));
        assert_eq!(b.eintraege[0].schlaege_je_takt, Some(4));
        assert_eq!(b.eintraege[0].gitter(), Some((0.9375, 0.46875, 4)));

        // Zweimal dasselbe aendert nichts - sonst schriebe jeder Ladevorgang
        // die ganze Bibliothek auf die Platte.
        assert!(!merke_analyse(
            &mut b,
            &pfad,
            Some(128.0),
            None,
            Some((0.9375, 0.46875, 4))
        ));

        // Ein Aufruf ohne Gitter laesst das gespeicherte stehen.
        assert!(!merke_analyse(&mut b, &pfad, Some(128.0), None, None));
        assert_eq!(b.eintraege[0].gitter(), Some((0.9375, 0.46875, 4)));
    }

    /// Ein halbes oder unsinniges Gitter wird gar nicht erst geschrieben,
    /// und ein von Hand gesetzter Eintrag bekommt keines untergeschoben.
    #[test]
    fn gitter_nur_ganz_und_nie_gegen_handarbeit() {
        let mut b = beispiel();
        let pfad = b.eintraege[0].pfad.clone();

        // Intervall null: kein Gitter. Nicht geschrieben, nichts geaendert.
        assert!(!merke_analyse(
            &mut b,
            &pfad,
            None,
            None,
            Some((1.0, 0.0, 4))
        ));
        assert_eq!(b.eintraege[0].anker_s, None);
        // NaN im Anker ebenso.
        assert!(!merke_analyse(
            &mut b,
            &pfad,
            None,
            None,
            Some((f64::NAN, 0.5, 4))
        ));
        assert_eq!(b.eintraege[0].anker_s, None);

        // Und die Handarbeit: `von_hand` steigt vor allem anderen aus.
        setze_von_hand(&mut b, &pfad, Some(Some(128.0)), None).expect("gueltig");
        assert!(b.eintraege[0].von_hand);
        assert!(!merke_analyse(
            &mut b,
            &pfad,
            Some(174.0),
            None,
            Some((0.1, 60.0 / 174.0, 4))
        ));
        assert_eq!(b.eintraege[0].gitter(), None);
        assert_eq!(b.eintraege[0].bpm, Some(128.0));
    }

    /// Ein halbes Gitter, das jemand von Hand in die Datei geschrieben hat,
    /// gilt als keines - `gitter()` ist der eine Leseweg.
    #[test]
    fn halbes_gitter_aus_der_datei_gilt_als_keines() {
        let mut b = beispiel();
        b.eintraege[0].anker_s = Some(0.5);
        assert_eq!(b.eintraege[0].gitter(), None, "Anker ohne Abstand");
        b.eintraege[0].intervall_s = Some(-1.0);
        assert_eq!(b.eintraege[0].gitter(), None, "negativer Abstand");
        b.eintraege[0].intervall_s = Some(0.5);
        // Schlaege je Takt fehlt: die Vier ist bei Tanzmusik der Normalfall
        // und steht als Rueckfall da, wo Anker und Abstand stimmen.
        assert_eq!(b.eintraege[0].gitter(), Some((0.5, 0.5, 4)));
        b.eintraege[0].schlaege_je_takt = Some(0);
        assert_eq!(
            b.eintraege[0].gitter(),
            Some((0.5, 0.5, 4)),
            "0 ist kein Takt"
        );
        b.eintraege[0].schlaege_je_takt = Some(3);
        assert_eq!(b.eintraege[0].gitter(), Some((0.5, 0.5, 3)));
    }

    /// Eine `bibliothek.json` ohne die drei neuen Felder laedt weiter.
    #[test]
    fn bestand_ohne_gitterfelder_laedt_weiter() {
        // `serde(default)` an der Struktur faengt das.
        let roh = r#"{"eintraege":[{"pfad":"C:/musik/a.wav","name":"a","bpm":128.0}],
                      "playlists":[],"smartkisten":[]}"#;
        let b: Bibliothek = serde_json::from_str(roh).expect("laedt");
        assert_eq!(b.eintraege.len(), 1);
        assert_eq!(b.eintraege[0].bpm, Some(128.0));
        assert_eq!(b.eintraege[0].gitter(), None);

        // Und die Kontrolle: MIT den Feldern kommt es an.
        let mit = r#"{"eintraege":[{"pfad":"C:/musik/a.wav","name":"a","bpm":128.0,
                       "ankerS":0.9375,"intervallS":0.46875,"schlaegeJeTakt":4}],
                      "playlists":[],"smartkisten":[]}"#;
        let b2: Bibliothek = serde_json::from_str(mit).expect("laedt");
        assert_eq!(b2.eintraege[0].gitter(), Some((0.9375, 0.46875, 4)));
    }

    /// Derselbe Ordner, zwei Schreibweisen, eine Kennung.
    #[cfg(windows)] // Laufwerk, Rückstrich und Verbatim-Vorsatz gibt es nur dort
    #[test]
    fn pfade_werden_vereinheitlicht() {
        use std::path::Path;
        let a = vereinheitliche(Path::new("C:/Musik/lied.wav"));
        let b = vereinheitliche(Path::new(r"C:\Musik\lied.wav"));
        assert_eq!(a, b, "Schraegstriche muessen dieselbe Kennung ergeben");

        // Doppelte Trenner und "." fallen ebenfalls weg.
        let c = vereinheitliche(Path::new("C:/Musik//./lied.wav"));
        assert_eq!(a, c, "doppelte Trenner duerfen nichts aendern");
    }

    /// Der Test prueft beide Richtungen: `None` laesst stehen, `Some`
    /// ueberschreibt weiterhin. Ohne den zweiten Teil waere „ergaenzt" auch
    /// von einer Funktion zu haben, die gar nichts mehr schreibt.
    #[test]
    fn merke_analyse_ergaenzt_mit_none_statt_zu_loeschen() {
        let mut b = beispiel();
        let pfad = b.eintraege[0].pfad.clone();

        // Erst beides setzen ...
        assert!(merke_analyse(&mut b, &pfad, Some(128.0), Some("8A"), None));
        assert_eq!(b.eintraege[0].bpm, Some(128.0));
        assert_eq!(b.eintraege[0].camelot.as_deref(), Some("8A"));

        // ... dann nur das Tempo nachtragen: die Tonart bleibt.
        assert!(merke_analyse(&mut b, &pfad, Some(130.0), None, None));
        assert_eq!(b.eintraege[0].bpm, Some(130.0));
        assert_eq!(
            b.eintraege[0].camelot.as_deref(),
            Some("8A"),
            "ein None bei der Tonart darf den alten Wert nicht entfernen \
            "
        );

        // Und die Gegenrichtung: Auch das Tempo bleibt bei None stehen.
        assert!(merke_analyse(&mut b, &pfad, None, Some("9A"), None));
        assert_eq!(b.eintraege[0].bpm, Some(130.0));
        assert_eq!(b.eintraege[0].camelot.as_deref(), Some("9A"));

        // Kontrolle.
        assert!(merke_analyse(&mut b, &pfad, Some(90.0), Some("1A"), None));
        assert_eq!(b.eintraege[0].bpm, Some(90.0));
        assert_eq!(b.eintraege[0].camelot.as_deref(), Some("1A"));

        // Und der Rueckgabewert stimmt weiter: Zweimal dasselbe ist keine
        // Aenderung, ein doppeltes Speichern waere umsonst.
        assert!(!merke_analyse(&mut b, &pfad, Some(90.0), Some("1A"), None));
        assert!(!merke_analyse(&mut b, &pfad, None, None, None));
    }

    /// Der Kettentest, um den es eigentlich geht: ein Eintrag ohne Werte
    /// bekommt sie, ein Eintrag mit Werten behaelt sie.
    ///
    /// Beide Faelle in einem Durchlauf, weil erst der Vergleich etwas sagt:
    /// „Nichts geloescht" waere auch von einer Funktion zu haben, die gar
    /// nichts tut, und „gesetzt" auch von einer, die alles ueberschreibt.
    #[test]
    fn stapel_traegt_nach_und_nimmt_nichts_weg() {
        let mut b = beispiel();
        let leer = b.eintraege[0].pfad.clone();
        let voll = b.eintraege[1].pfad.clone();

        // Eintrag 1 hat schon eine Tonart, Eintrag 0 hat gar nichts.
        assert!(merke_analyse(&mut b, &voll, Some(126.0), Some("8A"), None));

        // Die Stapelanalyse findet fuer beide diesmal keine Tonart.
        assert!(merke_analyse(&mut b, &leer, Some(120.0), None, None));
        assert!(!merke_analyse(&mut b, &voll, Some(126.0), None, None));

        assert_eq!(b.eintraege[0].bpm, Some(120.0));
        assert_eq!(
            b.eintraege[0].camelot, None,
            "wo nichts stand, darf auch nichts erfunden werden"
        );
        assert_eq!(
            b.eintraege[1].camelot.as_deref(),
            Some("8A"),
            "wo etwas stand, muss es stehen bleiben"
        );
    }

    /// Die Auswahl der Stapelanalyse: Tempo oder Tonart fehlt.
    ///
    /// Kontrolle eingebaut: Der Eintrag, dem nichts fehlt, darf nicht in
    /// der Liste stehen. Ohne ihn bestuende der Test auch fuer eine
    /// Funktion, die einfach alles zurueckgibt.
    #[test]
    fn ohne_analyse_findet_genau_die_luecken() {
        let mut b = beispiel();
        // 0: gar nichts. 1: nur BPM.
        b.eintraege[1].bpm = Some(128.0);
        b.eintraege[2].bpm = Some(174.0);
        b.eintraege[2].camelot = Some("10A".to_string());

        let liste = ohne_analyse(&b);
        let pfade: Vec<&str> = liste.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(
            pfade,
            vec![b.eintraege[0].pfad.as_str(), b.eintraege[1].pfad.as_str()],
            "wer nur BPM hat, fehlt die Tonart - und gehoert dazu"
        );
        assert_eq!(liste[0].1, b.eintraege[0].name, "der Name kommt mit");

        // Kontrolle: Sobald dem letzten Luecken-Eintrag nichts mehr fehlt,
        // schrumpft die Liste. Bliebe sie gleich, faende die Funktion nicht
        // die Luecken, sondern einfach alles.
        b.eintraege[1].camelot = Some("5A".to_string());
        assert_eq!(ohne_analyse(&b).len(), 1);
    }

    #[test]
    fn unsinnige_bpm_werden_nicht_uebernommen() {
        let mut b = beispiel();
        let pfad = b.eintraege[0].pfad.clone();
        merke_analyse(&mut b, &pfad, Some(f64::NAN), None, None);
        assert_eq!(b.eintraege[0].bpm, None);
        merke_analyse(&mut b, &pfad, Some(0.0), None, None);
        assert_eq!(b.eintraege[0].bpm, None);
    }

    #[test]
    fn von_hand_gesetztes_ueberlebt_die_analyse() {
        let mut b = beispiel();
        let pfad = b.eintraege[0].pfad.clone();
        assert_eq!(
            setze_von_hand(&mut b, &pfad, Some(Some(128.0)), Some(Some("5A"))),
            Ok(true)
        );
        assert!(b.eintraege[0].von_hand);

        // Die Analyse will etwas anderes eintragen — und kommt nicht durch.
        assert!(!merke_analyse(
            &mut b,
            &pfad,
            Some(174.0),
            Some("11B"),
            None
        ));
        assert_eq!(b.eintraege[0].bpm, Some(128.0));
        assert_eq!(b.eintraege[0].camelot.as_deref(), Some("5A"));

        // Kontrolle: Ohne die Marke schreibt dieselbe Analyse sehr wohl. Ohne
        // sie bewiese der Teil darüber nur, dass merke_analyse gar nichts tut.
        b.eintraege[0].von_hand = false;
        assert!(merke_analyse(&mut b, &pfad, Some(174.0), Some("11B"), None));
        assert_eq!(b.eintraege[0].bpm, Some(174.0));
        assert_eq!(b.eintraege[0].camelot.as_deref(), Some("11B"));
    }

    #[test]
    fn nicht_genanntes_feld_bleibt_stehen() {
        let mut b = beispiel();
        let pfad = b.eintraege[0].pfad.clone();
        setze_von_hand(&mut b, &pfad, Some(Some(128.0)), Some(Some("5A")))
            .expect("gültige Werte müssen durchgehen");

        assert_eq!(
            setze_von_hand(&mut b, &pfad, Some(Some(129.0)), None),
            Ok(true)
        );
        assert_eq!(b.eintraege[0].bpm, Some(129.0));
        assert_eq!(b.eintraege[0].camelot.as_deref(), Some("5A"));

        // Gar nichts genannt: gar keine Änderung, auch nicht an `von_hand`.
        assert_eq!(setze_von_hand(&mut b, &pfad, None, None), Ok(false));
        assert!(b.eintraege[0].von_hand);
        // Und derselbe leere Befehl macht aus einem Analyse-Eintrag keine
        // Handarbeit — sonst genügte ein Klick ins Leere, um ihn stillzulegen.
        let zweiter = b.eintraege[1].pfad.clone();
        merke_analyse(&mut b, &zweiter, Some(120.0), Some("8A"), None);
        assert_eq!(setze_von_hand(&mut b, &zweiter, None, None), Ok(false));
        assert!(!b.eintraege[1].von_hand);
    }

    #[test]
    fn beide_geloescht_gibt_den_eintrag_wieder_frei() {
        let mut b = beispiel();
        let pfad = b.eintraege[0].pfad.clone();
        setze_von_hand(&mut b, &pfad, Some(Some(128.0)), Some(Some("5A")))
            .expect("gültige Werte müssen durchgehen");

        assert_eq!(
            setze_von_hand(&mut b, &pfad, Some(None), Some(None)),
            Ok(true)
        );
        assert_eq!(b.eintraege[0].bpm, None);
        assert_eq!(b.eintraege[0].camelot, None);
        assert!(!b.eintraege[0].von_hand);
        // Und die Analyse greift wieder.
        assert!(merke_analyse(&mut b, &pfad, Some(174.0), Some("11B"), None));
        assert_eq!(b.eintraege[0].bpm, Some(174.0));

        // Nur eines von beiden gelöscht lässt die Marke stehen: Das andere ist
        // ja weiterhin Handarbeit.
        setze_von_hand(&mut b, &pfad, Some(Some(128.0)), Some(Some("5A")))
            .expect("gültige Werte müssen durchgehen");
        assert_eq!(setze_von_hand(&mut b, &pfad, Some(None), None), Ok(true));
        assert!(b.eintraege[0].von_hand);
    }

    #[test]
    fn ungueltige_handeingaben_werden_abgewiesen() {
        let mut b = beispiel();
        let pfad = b.eintraege[0].pfad.clone();
        assert!(setze_von_hand(&mut b, &pfad, Some(Some(0.0)), None).is_err());
        assert!(setze_von_hand(&mut b, &pfad, Some(Some(f64::NAN)), None).is_err());
        assert!(setze_von_hand(&mut b, &pfad, None, Some(Some("13A"))).is_err());
        assert!(setze_von_hand(&mut b, &pfad, None, Some(Some("8C"))).is_err());
        // Nichts davon hat etwas hinterlassen.
        assert_eq!(b.eintraege[0].bpm, None);
        assert!(!b.eintraege[0].von_hand);
        // Auch nicht halb: gültiges Tempo, ungültige Tonart — nichts wird gesetzt.
        assert!(setze_von_hand(&mut b, &pfad, Some(Some(120.0)), Some(Some("x"))).is_err());
        assert_eq!(b.eintraege[0].bpm, None);
        // Ein unbekannter Pfad ist ein Fehler, keine stille Nichttat.
        assert!(setze_von_hand(&mut b, "C:/nichts.mp3", Some(Some(120.0)), None).is_err());
        // Kontrolle: derselbe Aufruf mit gültigen Werten geht durch.
        assert_eq!(
            setze_von_hand(&mut b, &pfad, Some(Some(120.0)), Some(Some("12B"))),
            Ok(true)
        );
    }

    #[test]
    fn camelot_form_wird_streng_geprueft() {
        for gut in ["1A", "8A", "8B", "12B", "10A"] {
            assert!(ist_camelot(gut), "{gut} ist eine gültige Camelot-Angabe");
        }
        for schlecht in [
            "", "A", "0A", "13A", "8C", "8", "08A", "+8A", "8 A", "8a", "1A ", "-1A",
        ] {
            assert!(!ist_camelot(schlecht), "{schlecht:?} ist keine");
        }
    }

    #[test]
    fn alte_bibliothek_ohne_von_hand_laedt() {
        // Genau so sieht eine bibliothek.json von vor diesem Feld aus.
        let alt = r#"{"eintraege":[{"pfad":"C:/musik/a.mp3","name":"a","bpm":120.0}],
                      "playlists":[]}"#;
        let b: Bibliothek = serde_json::from_str(alt).expect("alte Datei muss lesbar bleiben");
        assert_eq!(b.eintraege.len(), 1);
        assert_eq!(b.eintraege[0].bpm, Some(120.0));
        assert!(!b.eintraege[0].von_hand, "fehlendes Feld heisst false");
        // Kontrolle: Steht es drin, wird es auch gelesen.
        let neu = r#"{"eintraege":[{"pfad":"C:/musik/a.mp3","name":"a","vonHand":true}],
                      "playlists":[]}"#;
        let b: Bibliothek = serde_json::from_str(neu).expect("neue Datei muss lesbar sein");
        assert!(b.eintraege[0].von_hand);
    }

    #[test]
    fn endungen_werden_unabhaengig_von_der_schreibweise_erkannt() {
        assert!(ist_audiodatei(Path::new("a.MP3")));
        assert!(ist_audiodatei(Path::new("a.flac")));
        assert!(ist_audiodatei(Path::new("a.Wav")));
        assert!(!ist_audiodatei(Path::new("a.txt")));
        assert!(!ist_audiodatei(Path::new("ohne-endung")));
    }

    #[test]
    fn scan_verlangt_einen_ordner() {
        let mut b = Bibliothek::default();
        assert!(scanne(&mut b, Path::new("C:/gibt/es/nicht")).is_err());
    }

    fn track(
        name: &str,
        interpret: &str,
        bpm: Option<f64>,
        key: Option<&str>,
        sterne: u8,
        farbe: Option<&str>,
    ) -> Eintrag {
        Eintrag {
            pfad: format!("C:/{name}.mp3"),
            name: name.into(),
            interpret: Some(interpret.into()),
            bpm,
            camelot: key.map(str::to_string),
            bewertung: sterne,
            farbe: farbe.map(str::to_string),
            ..Default::default()
        }
    }

    fn sammlung() -> Bibliothek {
        Bibliothek {
            eintraege: vec![
                track(
                    "noch_einmal",
                    "Nord Funk",
                    Some(123.0),
                    Some("8A"),
                    5,
                    Some("rot"),
                ),
                track("um_den_see", "Nord Funk", Some(121.3), Some("9A"), 3, None),
                track(
                    "fensterplatz",
                    "Kalt Blau",
                    Some(160.0),
                    Some("4B"),
                    4,
                    Some("blau"),
                ),
                track("unanalysiert", "Unbekannt", None, None, 0, None),
            ],
            playlists: Vec::new(),
            smartkisten: Vec::new(),
            ..Default::default()
        }
    }

    fn namen(treffer: Vec<&Eintrag>) -> Vec<String> {
        treffer.into_iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn feldsuche_nach_interpret() {
        let b = sammlung();
        let t = namen(suche(&b, "artist:nord", None, usize::MAX));
        assert_eq!(t.len(), 2, "beide Nord-Funk-Titel: {t:?}");
    }

    #[test]
    fn feldsuche_kombiniert_mit_und() {
        let b = sammlung();
        let t = namen(suche(&b, "artist:nord bpm:>122", None, usize::MAX));
        assert_eq!(t, vec!["noch_einmal"], "nur der schnellere: {t:?}");
    }

    #[test]
    fn ein_fehlender_wert_erfuellt_keine_bedingung_darueber() {
        // Der unanalysierte Track koennte passen - aber "koennte" ist beim
        // Auflegen keine brauchbare Antwort.
        let b = sammlung();
        for abfrage in ["bpm:>1", "bpm:<9999", "key:8A", "~key:8A", "artist:x"] {
            let t = namen(suche(&b, abfrage, None, usize::MAX));
            assert!(
                !t.contains(&"unanalysiert".to_string()),
                "{abfrage} darf den unanalysierten Track nicht liefern: {t:?}"
            );
        }
    }

    #[test]
    fn harmonische_nachbarn_erweitern_die_tonartsuche() {
        let b = sammlung();
        let genau = namen(suche(&b, "key:8A", None, usize::MAX));
        assert_eq!(genau, vec!["noch_einmal"]);
        // 9A ist der Nachbar von 8A - mit `~` kommt er dazu.
        let verwandt = namen(suche(&b, "~key:8A", None, usize::MAX));
        assert_eq!(verwandt.len(), 2, "8A und 9A: {verwandt:?}");
    }

    #[test]
    fn nach_sternen_und_farbe_suchen() {
        let b = sammlung();
        assert_eq!(namen(suche(&b, "rating:>=4", None, usize::MAX)).len(), 2);
        assert_eq!(
            namen(suche(&b, "color:rot", None, usize::MAX)),
            vec!["noch_einmal"]
        );
        // Unbewertet ist ein gueltiger Zustand, nach dem man suchen koennen muss.
        assert_eq!(
            namen(suche(&b, "rating:0", None, usize::MAX)),
            vec!["unanalysiert"]
        );
        assert_eq!(namen(suche(&b, "color:keine", None, usize::MAX)).len(), 2);
    }

    #[test]
    fn freier_text_sucht_weiter_wie_bisher() {
        let b = sammlung();
        assert_eq!(
            namen(suche(&b, "fenster", None, usize::MAX)),
            vec!["fensterplatz"]
        );
        // Und eine leere Abfrage liefert alles.
        assert_eq!(suche(&b, "", None, usize::MAX).len(), 4);
    }

    #[test]
    fn suchtext_enthaelt_alle_felder() {
        let e = Eintrag {
            pfad: "C:/x.mp3".into(),
            name: "Datei".into(),
            titel: Some("Titel".into()),
            interpret: Some("Interpret".into()),
            album: Some("Album".into()),
            ..Default::default()
        };
        let t = e.suchtext();
        for teil in ["datei", "titel", "interpret", "album"] {
            assert!(t.contains(teil), "{teil} fehlt in {t}");
        }
    }

    #[test]
    fn bom_kippt_die_bibliothek_nicht() {
        let mit_bom = "\u{feff}{\"eintraege\":[],\"playlists\":[]}";
        let sauber = mit_bom.strip_prefix('\u{feff}').unwrap_or(mit_bom);
        assert!(serde_json::from_str::<Bibliothek>(sauber).is_ok());
        assert!(serde_json::from_str::<Bibliothek>(mit_bom).is_err());
    }

    // ── Eine kaputte Datei ueberschreibt sich nicht selbst

    /// Der Weg vom Tippfehler zum Datenverlust, in einem Test.
    ///
    /// Geprüft wird deshalb nicht nur, dass `speichere` ein `Err` gibt, sondern dass
    /// auf der Platte noch der alte Text steht. Wer meldet und trotzdem schreibt,
    /// bestünde die erste Hälfte.
    #[test]
    fn eine_beschaedigte_bibliothek_wird_nicht_ueberschrieben() {
        let ordner = crate::testordner::Testordner::neu("bib-kaputt");
        let datei = ordner.join("bibliothek.json");

        // Eine echte Bibliothek anlegen - ueber denselben Weg, den die
        // Engine geht.
        let mut heil = lade_aus(datei.clone());
        heil.eintraege.push(Eintrag {
            pfad: "C:/musik/BEHALTEN.wav".to_string(),
            name: "BEHALTEN.wav".to_string(),
            ..Default::default()
        });
        speichere(&heil).expect("die heile Bibliothek muss sich speichern lassen");
        assert!(
            std::fs::read_to_string(&datei)
                .unwrap()
                .contains("BEHALTEN"),
            "Vorbedingung: der Eintrag steht in der Datei"
        );

        // Und jetzt der Tippfehler: ein Komma zu viel. Der Rest der Datei
        // bleibt stehen - genau so sieht ein von Hand verungluecktes JSON
        // aus, und genau so ist die Sammlung noch drin.
        let text = std::fs::read_to_string(&datei).unwrap();
        let kaputt = text.replacen('{', "{,", 1);
        std::fs::write(&datei, &kaputt).unwrap();

        let mut b = lade_aus(datei.clone());
        assert!(
            b.eintraege.is_empty(),
            "eine kaputte Datei ergibt weiterhin eine leere Bibliothek"
        );
        let grund = b
            .lesefehler
            .clone()
            .expect("aber sie weiss jetzt, WARUM sie leer ist");
        assert!(
            grund.contains("beschädigt"),
            "der Grund nennt den Fall: {grund}"
        );

        // Die naechste Kleinigkeit - hier eine Bewertung, in der Engine
        // `merke_analyse` nach dem Laden eines Tracks.
        b.eintraege.push(Eintrag {
            pfad: "C:/musik/neu.wav".to_string(),
            name: "neu.wav".to_string(),
            ..Default::default()
        });
        let fehler = speichere(&b).expect_err("Speichern MUSS abgelehnt werden");
        assert!(
            fehler.contains("beschädigt") && fehler.contains("nicht verlorengeht"),
            "die Meldung nennt den Grund UND sagt, was sie schuetzt: {fehler}"
        );

        // Der Beweis liegt auf der Platte, nicht im Rueckgabewert.
        let nachher = std::fs::read_to_string(&datei).unwrap();
        assert_eq!(nachher, kaputt, "die Datei wurde nicht angefasst");
        assert!(nachher.contains("BEHALTEN"), "und die Sammlung ist noch da");
    }

    /// Die Kontrolle: Die Sperre darf das Speichern nicht generell abwuergen.
    ///
    /// Ohne sie bestünde der Test darüber auch dann, wenn `als_text` ab
    /// sofort immer ablehnte - und die Bibliothek liesse sich nie wieder
    /// schreiben. Zwei Fälle, die beide gehen müssen: die Datei gibt es
    /// noch nicht (erster Start), und sie ist heil.
    #[test]
    fn eine_fehlende_oder_heile_bibliothek_speichert_weiter() {
        let ordner = crate::testordner::Testordner::neu("bib-heil");
        let datei = ordner.join("bibliothek.json");

        // Erster Start: gar keine Datei. Das ist kein Fehler.
        let mut b = lade_aus(datei.clone());
        assert!(
            b.lesefehler.is_none(),
            "eine fehlende Datei ist kein Lesefehler - sonst liesse sich nie eine anlegen"
        );
        b.eintraege.push(Eintrag {
            pfad: "C:/musik/erster.wav".to_string(),
            name: "erster.wav".to_string(),
            ..Default::default()
        });
        speichere(&b).expect("beim ersten Start muss angelegt werden duerfen");

        // Zweiter Start: die Datei ist heil und wird wieder gelesen.
        let mut b2 = lade_aus(datei.clone());
        assert!(b2.lesefehler.is_none(), "eine heile Datei ist kein Fehler");
        assert_eq!(b2.eintraege.len(), 1, "und ihr Inhalt kommt zurueck");
        b2.eintraege.push(Eintrag {
            pfad: "C:/musik/zweiter.wav".to_string(),
            name: "zweiter.wav".to_string(),
            ..Default::default()
        });
        speichere(&b2).expect("und sie laesst sich weiter fortschreiben");
        assert_eq!(
            lade_aus(datei).eintraege.len(),
            2,
            "beide Eintraege stehen in der Datei"
        );
    }

    #[test]
    fn eine_beschaedigte_bibliothek_laedt_ihren_tagesstand() {
        let ordner = crate::testordner::Testordner::neu("bib-tagesstand");
        let datei = ordner.join("bibliothek.json");
        let mut b = lade_aus(datei.clone());
        for name in ["gestern", "heute"] {
            b.eintraege.push(Eintrag {
                pfad: format!("C:/musik/{name}.wav"),
                name: name.to_string(),
                bewertung: 4,
                ..Default::default()
            });
            speichere(&b).unwrap();
        }
        std::fs::write(&datei, [0_u8; 512]).unwrap();

        let mut geladen = lade_aus(datei.clone());
        assert_eq!(geladen.eintraege.len(), 1, "der Stand vor der Änderung");
        assert_eq!(geladen.eintraege[0].bewertung, 4);
        assert_eq!(geladen.datei, datei);
        let hinweis = geladen.hinweis().expect("und er sagt es");
        assert!(
            hinweis
                .starts_with("Die Bibliothek war beschädigt. Geladen ist der Stand zu Beginn des "),
            "{hinweis}"
        );
        geladen.eintraege[0].bewertung = 5;
        speichere(&geladen)
            .expect("der beschädigte Inhalt liegt daneben, also darf gespeichert werden");
        let aufgehoben = std::fs::read_dir(ordner.pfad())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().contains(".beschaedigt-"))
            .expect("die beschädigte Datei ist aufgehoben");
        assert_eq!(std::fs::read(aufgehoben).unwrap(), [0_u8; 512]);
        let wieder = lade_aus(datei);
        assert_eq!(wieder.eintraege[0].bewertung, 5);
        assert!(wieder.hinweis().is_none(), "eine heile Datei sagt nichts");
    }

    /// Ein BOM vorne ist kein Schaden und darf das Speichern nicht sperren.
    ///
    /// Die Zeile, die ihn abschneidet, muss vor der Fehlerbehandlung greifen - sonst
    /// gälte jede von Notepad gespeicherte Bibliothek als beschädigt.
    #[test]
    fn ein_bom_gilt_weiterhin_nicht_als_schaden() {
        let ordner = crate::testordner::Testordner::neu("bib-bom");
        let datei = ordner.join("bibliothek.json");
        let mut b = lade_aus(datei.clone());
        b.eintraege.push(Eintrag {
            pfad: "C:/musik/mit-bom.wav".to_string(),
            name: "mit-bom.wav".to_string(),
            ..Default::default()
        });
        speichere(&b).expect("anlegen");

        let text = std::fs::read_to_string(&datei).unwrap();
        std::fs::write(&datei, format!("\u{feff}{text}")).unwrap();

        let zurueck = lade_aus(datei);
        assert!(
            zurueck.lesefehler.is_none(),
            "ein BOM ist kein Schaden: {:?}",
            zurueck.lesefehler
        );
        assert_eq!(zurueck.eintraege.len(), 1, "und der Inhalt kommt durch");
    }
}

#[cfg(test)]
mod pfad_beim_einlesen {
    use super::*;
    use std::io::Write;

    /// 480 Frames Stille, 16 Bit, Stereo, 48 kHz — gerade genug, dass `symphonia` sie annimmt.
    fn schreibe_wav(pfad: &std::path::Path) {
        let daten: u32 = 480 * 4;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + daten).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&48000u32.to_le_bytes());
        b.extend_from_slice(&(48000u32 * 4).to_le_bytes());
        b.extend_from_slice(&4u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&daten.to_le_bytes());
        b.resize(b.len() + daten as usize, 0);
        std::fs::File::create(pfad).unwrap().write_all(&b).unwrap();
    }

    #[test]
    fn einzelimport_liest_keine_nachbardatei_und_bewahrt_bekannte_metadaten() {
        let ordner = crate::testordner::Testordner::neu("scan-einzeln");
        let pfad = ordner.join("eins.wav");
        schreibe_wav(&pfad);
        schreibe_wav(&ordner.join("nachbar.wav"));
        let mut b = Bibliothek::default();
        assert_eq!(scanne(&mut b, &pfad).unwrap().neu, 1);
        assert_eq!(b.eintraege.len(), 1);
        b.eintraege[0].tags = vec!["behalten".into()];
        let zweiter = scanne(&mut b, &pfad).unwrap();
        assert_eq!(zweiter.bekannt, 1);
        assert_eq!(zweiter.neu, 0);
        assert_eq!(b.eintraege[0].tags, ["behalten"]);
    }

    /// Zwei Dateien, ein Ordner und zwei Dinge, die keine Musik sind, in einem Griff: Was geht, kommt an, und jedes
    /// Stück wird gezählt.
    #[test]
    fn mehrere_auf_einmal_kommen_in_einem_durchgang_an() {
        let ordner = crate::testordner::Testordner::neu("scan-mehrere");
        let [eins, zwei, kaputt, text] =
            ["eins.wav", "zwei.wav", "kaputt.wav", "liste.txt"].map(|n| ordner.join(n));
        let unter = ordner.join("Neue Töne");
        std::fs::create_dir(&unter).unwrap();
        for pfad in [&eins, &zwei, &unter.join("drei.wav")] {
            schreibe_wav(pfad);
        }
        for pfad in [&kaputt, &text] {
            std::fs::write(pfad, b"kein Ton").unwrap();
        }
        let mut b = Bibliothek::default();
        scanne(&mut b, &zwei).unwrap();
        let erg = scanne_alle(&mut b, &[eins, zwei, unter, kaputt, text]).unwrap();
        assert_eq!((erg.neu, erg.bekannt, erg.unlesbar), (2, 1, 2));
        assert_eq!((erg.gesamt, b.eintraege.len()), (3, 3));
        assert_eq!(erg.meldung(), "2 neu, 1 schon bekannt, 2 nicht lesbar");
        // Allein sagt derselbe Pfad, was mit ihm ist.
        assert!(scanne_alle(&mut b, &[ordner.join("liste.txt")]).is_err());
    }

    #[cfg(windows)] // Laufwerk, Rückstrich und Verbatim-Vorsatz gibt es nur dort
    #[test]
    fn einlesen_speichert_den_vereinheitlichten_pfad() {
        let ordner = crate::testordner::Testordner::neu("scan");
        schreibe_wav(&ordner.join("ton.wav"));
        let schraeg = ordner.to_string_lossy().replace('\\', "/");
        assert!(
            schraeg.contains('/'),
            "der Testpfad muss Schraegstriche tragen"
        );
        let mut b = Bibliothek::default();
        let erg = scanne(&mut b, std::path::Path::new(&schraeg)).unwrap();
        assert_eq!(erg.neu, 1, "die WAV muss lesbar sein");
        let gespeichert = b.eintraege[0].pfad.clone();
        let erwartet = vereinheitliche(&ordner.join("ton.wav"));
        let _ = std::fs::remove_dir_all(&ordner);
        assert_eq!(
            gespeichert, erwartet,
            "gespeichert wird der vereinheitlichte Pfad"
        );
        assert!(
            !gespeichert.contains('/'),
            "kein Schraegstrich im Schluessel: {gespeichert}"
        );
    }
}

/// Die titelgebundenen Marken: Modell, Taten, Speichern, Altdatei.
#[cfg(test)]
mod titelmarken_tests {
    use super::*;

    fn mit_titel(pfad: &str, dauer: Option<f64>) -> Bibliothek {
        let mut b = Bibliothek::default();
        b.eintraege.push(Eintrag {
            pfad: vereinheitliche(Path::new(pfad)),
            name: "titel".to_string(),
            dauer_s: dauer,
            ..Default::default()
        });
        b
    }

    fn setzen(s: f64, name: Option<&str>) -> TitelMarkenTat {
        TitelMarkenTat::Setzen {
            id: None,
            s,
            name: name.map(str::to_string),
        }
    }

    #[test]
    fn setzen_benennen_loeschen_und_der_rueckweg_mit_derselben_kennung() {
        let pfad = "C:/musik/titel.wav";
        let mut b = mit_titel(pfad, Some(300.0));
        let erste = titel_marke(&mut b, pfad, setzen(90.5, Some("Drop"))).unwrap();
        let zweite = titel_marke(&mut b, pfad, setzen(12.25, None)).unwrap();
        assert_eq!((erste.id, erste.name.as_str()), (1, "Drop"));
        assert_eq!((zweite.id, zweite.name.as_str()), (2, "Marke 2"));
        // Nach Stelle geordnet, nicht nach Reihenfolge des Setzens.
        let stellen: Vec<f64> = titel_marken_von(&b, &vereinheitliche(Path::new(pfad)))
            .iter()
            .map(|m| m.s)
            .collect();
        assert_eq!(stellen, vec![12.25, 90.5]);

        let benannt = titel_marke(
            &mut b,
            pfad,
            TitelMarkenTat::Benennen {
                id: 2,
                name: "  Intro  ".into(),
            },
        )
        .unwrap();
        assert_eq!(benannt.name, "Intro", "Leerraum am Rand faellt weg");

        let weg = titel_marke(&mut b, pfad, TitelMarkenTat::Loeschen { id: 1 }).unwrap();
        assert_eq!(weg, erste, "die Antwort traegt die geloeschte Marke ganz");
        assert_eq!(b.eintraege[0].marken.len(), 1);

        // Rueckweg: dieselbe Kennung, derselbe Name, dieselbe Stelle.
        let zurueck = titel_marke(
            &mut b,
            pfad,
            TitelMarkenTat::Setzen {
                id: Some(weg.id),
                s: weg.s,
                name: Some(weg.name.clone()),
            },
        )
        .unwrap();
        assert_eq!(zurueck, erste);
        // Eine belegte Kennung wird nicht doppelt vergeben.
        assert!(
            titel_marke(
                &mut b,
                pfad,
                TitelMarkenTat::Setzen {
                    id: Some(1),
                    s: 5.0,
                    name: None
                }
            )
            .is_err()
        );
        // Neue Kennungen wachsen ueber die hoechste hinaus.
        assert_eq!(titel_marke(&mut b, pfad, setzen(1.0, None)).unwrap().id, 3);
    }

    #[test]
    fn ungueltiges_wird_abgewiesen_und_nichts_veraendert() {
        let pfad = "C:/musik/titel.wav";
        let mut b = mit_titel(pfad, Some(60.0));
        for s in [-0.001, f64::NAN, f64::INFINITY, 60.5] {
            assert!(
                titel_marke(&mut b, pfad, setzen(s, None)).is_err(),
                "s = {s}"
            );
        }
        for name in ["", "   ", "a\u{7}b"] {
            assert!(
                titel_marke(&mut b, pfad, setzen(1.0, Some(name))).is_err(),
                "name {name:?}"
            );
        }
        let lang = "x".repeat(MAX_MARKENNAME + 1);
        assert!(titel_marke(&mut b, pfad, setzen(1.0, Some(&lang))).is_err());
        assert!(titel_marke(&mut b, pfad, TitelMarkenTat::Loeschen { id: 7 }).is_err());
        assert!(
            titel_marke(
                &mut b,
                pfad,
                TitelMarkenTat::Benennen {
                    id: 7,
                    name: "x".into()
                }
            )
            .is_err()
        );
        assert!(b.eintraege[0].marken.is_empty());
        // Kontrolle: an der Grenze geht es.
        assert!(
            titel_marke(
                &mut b,
                pfad,
                setzen(60.0, Some(&"y".repeat(MAX_MARKENNAME)))
            )
            .is_ok()
        );
        for i in 1..MAX_TITELMARKEN {
            titel_marke(&mut b, pfad, setzen(i as f64 * 0.1, None)).unwrap();
        }
        assert!(
            titel_marke(&mut b, pfad, setzen(2.0, None)).is_err(),
            "hoechstens {MAX_TITELMARKEN} je Titel"
        );
    }

    #[test]
    fn setzen_legt_einen_fehlenden_titel_an_benennen_nicht() {
        let mut b = Bibliothek::default();
        assert!(
            titel_marke(
                &mut b,
                "C:/musik/neu.wav",
                TitelMarkenTat::Benennen {
                    id: 1,
                    name: "x".into()
                }
            )
            .is_err()
        );
        assert!(b.eintraege.is_empty());
        titel_marke(&mut b, "C:/musik/neu.wav", setzen(3.0, None)).unwrap();
        assert_eq!(b.eintraege.len(), 1);
        assert_eq!(
            b.eintraege[0].pfad,
            vereinheitliche(Path::new("C:/musik/neu.wav"))
        );
        assert_eq!(b.eintraege[0].name, "neu");
        // Hotcues bleiben unberuehrt.
        assert_eq!(b.eintraege[0].hotcues, [None; ANZAHL_HOTCUES]);
    }

    #[test]
    fn ohne_marken_bleibt_die_datei_wie_frueher_und_eine_altdatei_liest_sich() {
        // Der Schluessel steht vereinheitlicht in der Datei, wie ihn `scanne` schreibt.
        let pfad = vereinheitliche(Path::new("C:/a.wav"));
        let alt = serde_json::json!({ "eintraege": [{ "pfad": pfad, "name": "a" }] }).to_string();
        let b: Bibliothek = serde_json::from_str(&alt).unwrap();
        assert!(b.eintraege[0].marken.is_empty());
        let text = serde_json::to_string(&b.eintraege[0]).unwrap();
        assert!(!text.contains("marken"), "{text}");
        // Kontrolle: mit Marke steht es da.
        let mut b = b;
        titel_marke(&mut b, "C:/a.wav", setzen(1.5, Some("Eins"))).unwrap();
        let text = serde_json::to_string(&b.eintraege[0]).unwrap();
        assert!(
            text.contains(r#""marken":[{"id":1,"name":"Eins","s":1.5}]"#),
            "{text}"
        );
    }

    #[test]
    fn die_marke_ueberlebt_speichern_und_neu_laden() {
        let ordner = crate::testordner::Testordner::neu("bib-titelmarken");
        let datei = ordner.join("bibliothek.json");
        let mut b = lade_aus(datei.clone());
        titel_marke(&mut b, "C:/musik/x.wav", setzen(42.125, Some("Break"))).unwrap();
        speichere(&b).unwrap();
        let wieder = lade_aus(datei);
        assert!(wieder.lesefehler.is_none());
        let marken = titel_marken_von(&wieder, &vereinheitliche(Path::new("C:/musik/x.wav")));
        assert_eq!(
            marken,
            vec![TitelMarke {
                id: 1,
                name: "Break".into(),
                s: 42.125
            }]
        );
    }
}
