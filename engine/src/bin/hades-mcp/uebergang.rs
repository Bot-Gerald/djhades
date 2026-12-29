//! Der Übergang: ein Regler fährt über Sekunden oder Takte von A nach B.
//!
//! Die Engine kennt keine Zeitgesten: Jeder Live-Regler ist ein absoluter
//! Sollwert ohne Dauer (`setCrossfader { position }`). Eine Überblendung über
//! 16 Takte braucht darum einen Planer — und er sitzt hier, im Adapter, wo es
//! eine Uhr gibt und eine Abbruchmöglichkeit (ein Neustart der Engine ist
//! dafür nicht nötig, und das Protokoll v5 bleibt, wie es ist).
//!
//! Zwei Teile, sauber getrennt:
//!
//! 1. Die Rechnung ist rein und läuft ohne Uhr: [`plane`] macht aus Anfang,
//!    Ende, Dauer und Kurve eine Liste von Schritten (Zeit, Wert);
//!    [`takte_in_sekunden`] macht aus Takten Sekunden; [`plane_uebergang`] prüft
//!    einen Aufruf gegen den Stand der Engine.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::live::{
    Antwort, FADER_MAX_DB, FADER_MIN_DB, Setzung, agent_grenze, crossfader_setzung, deck_arg,
    eq_grenze, im_bereich, kanal_aktiv, sende_robust, zahl_arg,
};
use crate::ws::{Bild, Leitung};
use crate::zustand::{aktive_kanaele, kuerzel, runde, spiegel_zahl};
use crate::{Dienst, Jobstand, schloss, werkzeug_fehler};
use std::collections::HashMap;

pub const RATE_HZ: f64 = 15.0;
/// Kürzer als eine Viertelsekunde ist kein Übergang, sondern ein Schnitt - und
/// der geht mit `mixer_setzen`.
pub const MIN_SEKUNDEN: f64 = 0.25;
/// Länger als zehn Minuten fährt kein Regler ohne Aufsicht.
pub const MAX_SEKUNDEN: f64 = 600.0;
pub const MAX_TAKTE: f64 = 256.0;

/// Der Verlauf zwischen Anfang und Ende.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kurve {
    /// Gleichmässig.
    Linear,
    /// Sanft an- und auslaufend (smoothstep, `3u² − 2u³`).
    Weich,
}

impl Kurve {
    pub fn aus_wort(wort: &str) -> Option<Self> {
        match wort {
            "linear" => Some(Self::Linear),
            "weich" => Some(Self::Weich),
            _ => None,
        }
    }

    pub fn wort(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Weich => "weich",
        }
    }

    /// Der Anteil der Strecke (0 bis 1), der nach dem Anteil `u` der Zeit
    /// (0 bis 1) zurückgelegt ist.
    pub fn form(self, u: f64) -> f64 {
        let u = u.clamp(0.0, 1.0);
        match self {
            Self::Linear => u,
            Self::Weich => u * u * (3.0 - 2.0 * u),
        }
    }
}

/// Ein Sollwert zu einem Zeitpunkt der Fahrt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Schritt {
    /// Sekunden nach dem Start der Fahrt.
    pub t_s: f64,
    pub wert: f64,
}

/// Macht aus Anfang, Ende, Dauer und Kurve die Liste der Schritte.
///
/// Es sind `ceil(dauer · 15)` Schritte, mindestens zwei, gleichmässig in der
/// Zeit verteilt; der letzte trägt genau `nach`, nicht ein gerundetes
/// Beinahe. Mit `mit_start` steht davor ein Schritt bei 0 s auf `von` (wenn der
/// Aufrufer den Anfang ausdrücklich vorgegeben hat: Der Regler soll dort
/// beginnen, nicht dort, wo er gerade steht).
pub fn plane(von: f64, nach: f64, dauer_s: f64, kurve: Kurve, mit_start: bool) -> Vec<Schritt> {
    let anzahl = ((dauer_s * RATE_HZ).ceil().max(2.0)) as usize;
    let mut schritte = Vec::with_capacity(anzahl + 1);
    if mit_start {
        schritte.push(Schritt {
            t_s: 0.0,
            wert: von,
        });
    }
    for i in 1..=anzahl {
        let u = i as f64 / anzahl as f64;
        let wert = if i == anzahl {
            nach
        } else {
            von + (nach - von) * kurve.form(u)
        };
        schritte.push(Schritt {
            t_s: dauer_s * u,
            wert,
        });
    }
    schritte
}

/// Takte in Sekunden, aus dem klingenden Tempo. `None`, wenn das Tempo keine
/// Zahl über null ist.
pub fn takte_in_sekunden(takte: f64, bpm: f64, beats_je_takt: f64) -> Option<f64> {
    (bpm.is_finite() && bpm > 0.0 && takte.is_finite() && beats_je_takt > 0.0)
        .then(|| takte * beats_je_takt * 60.0 / bpm)
}

/// Welcher Regler fährt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Regler {
    Crossfader,
    Kanalfader,
    Filter,
    Eq,
}

impl Regler {
    fn aus_wort(wort: &str) -> Option<Self> {
        match wort {
            "crossfader" => Some(Self::Crossfader),
            "kanalfader" => Some(Self::Kanalfader),
            "filter" => Some(Self::Filter),
            "eq" => Some(Self::Eq),
            _ => None,
        }
    }
}

const REGLER_WOERTER: [&str; 4] = ["crossfader", "kanalfader", "filter", "eq"];
const BAENDER: [(&str, &str); 3] = [("tief", "low"), ("mitte", "mid"), ("hoch", "high")];

/// Eine geprüfte, geplante Fahrt.
#[derive(Debug, Clone)]
pub struct Fahrt {
    pub schluessel: String,
    pub von: f64,
    pub nach: f64,
    pub dauer_s: f64,
    pub kurve: Kurve,
    /// Woher die Dauer kommt, als Satz: „30 s“ oder „16 Takte bei 128 BPM (Deck a)“.
    pub grundlage: String,
    pub schritte: Vec<Schritt>,
    /// Der Befehl mit allem, was nicht fährt (Deck, Kurvenform, Güte …).
    vorlage: Setzung,
    /// Welches Feld der Vorlage der Sollwert ist.
    feld: &'static str,
}

impl Fahrt {
    /// Der Befehl für einen Sollwert.
    pub fn setzung(&self, wert: f64) -> Setzung {
        let mut setzung = self.vorlage.clone();
        if let Some(objekt) = setzung.felder.as_object_mut() {
            objekt.insert(self.feld.to_string(), json!(wert));
        }
        setzung
    }
}

/// Prüft einen Aufruf von `uebergang` gegen den Stand der Engine und plant die
/// Fahrt. Reine Rechnung: Alles, was sie über die Engine wissen muss, steht im
/// [`Bild`].
pub fn plane_uebergang(args: &Value, bild: &Bild) -> Result<Fahrt, String> {
    let Some(wort) = args.get("regler").and_then(Value::as_str) else {
        return Err(format!(
            "uebergang braucht regler: {}.",
            REGLER_WOERTER.join(", ")
        ));
    };
    let Some(regler) = Regler::aus_wort(wort) else {
        return Err(format!(
            "Der Regler {wort:?} fährt uebergang nicht. Erlaubt sind {}.",
            REGLER_WOERTER.join(", ")
        ));
    };
    let deck = if regler == Regler::Crossfader {
        if args.get("deck").is_some_and(|d| !d.is_null()) {
            return Err(
                "Der Crossfader gehört keinem Deck; deck gilt nur für kanalfader, filter und \
                 eq (für die Takte gibt es taktDeck)."
                    .into(),
            );
        }
        None
    } else {
        let paar = deck_arg(args, "deck")?;
        kanal_aktiv(bild, &paar.0, paar.1)?;
        Some(paar)
    };
    let band = if regler == Regler::Eq {
        let Some(wort) = args.get("band").and_then(Value::as_str) else {
            return Err("Der EQ braucht band: tief, mitte oder hoch.".into());
        };
        let Some((index, paar)) = BAENDER.iter().enumerate().find(|(_, (w, _))| *w == wort) else {
            return Err(format!(
                "Das EQ-Band {wort:?} gibt es nicht: tief, mitte oder hoch."
            ));
        };
        Some((index, *paar))
    } else {
        None
    };

    let nach = zahl_arg(args, "nach")?.ok_or("uebergang braucht nach: den Zielwert.")?;
    let von_vorgabe = zahl_arg(args, "von")?;
    let kurve = match args.get("kurve").and_then(Value::as_str) {
        None => Kurve::Linear,
        Some(wort) => Kurve::aus_wort(wort)
            .ok_or_else(|| format!("kurve ist linear oder weich, nicht {wort:?}."))?,
    };

    // Bereiche: dieselben wie bei mixer_setzen, mit den Grenzen für den Agenten.
    let (name, min, max) = match regler {
        Regler::Crossfader => ("Crossfader".to_string(), -1.0, 1.0),
        Regler::Kanalfader => (
            format!("Kanalfader {}", deck.as_ref().map_or("", |d| d.0.as_str())),
            FADER_MIN_DB,
            FADER_MAX_DB,
        ),
        Regler::Filter => (
            format!("Filter {}", deck.as_ref().map_or("", |d| d.0.as_str())),
            -1.0,
            1.0,
        ),
        Regler::Eq => (
            format!(
                "EQ {} auf {}",
                band.map_or("", |(_, (w, _))| w),
                deck.as_ref().map_or("", |d| d.0.as_str())
            ),
            0.0,
            1.0,
        ),
    };
    let einheit = if regler == Regler::Kanalfader {
        " dB"
    } else {
        ""
    };
    // Die Grenzen für den Agenten gelten für jeden Wert, den er nennt: den Zielwert
    // und einen ausdrücklich vorgegebenen Anfang.
    let pruefe = |wert: f64, was: &str| -> Result<f64, String> {
        let bezeichnung = format!("{name} ({was})");
        let wert = match regler {
            Regler::Kanalfader => agent_grenze(&bezeichnung, wert, FADER_MAX_DB, einheit)?,
            // Am EQ nur absenken, im Übergang wie in mixer_setzen.
            Regler::Eq => eq_grenze(&bezeichnung, wert)?,
            Regler::Crossfader | Regler::Filter => wert,
        };
        im_bereich(&bezeichnung, wert, min, max, einheit)
    };
    let nach = pruefe(nach, "nach")?;

    // Der Anfang: ausdrücklich vorgegeben oder dort, wo der Regler steht.
    let (von, von_ausdruecklich) = match von_vorgabe {
        Some(v) => (pruefe(v, "von")?, true),
        None => {
            let gelesen = match (regler, &deck, band) {
                (Regler::Crossfader, _, _) => bild
                    .mischung
                    .as_ref()
                    .and_then(|m| m.get("crossfader"))
                    .and_then(Value::as_f64),
                (Regler::Kanalfader, Some((_, i)), _) => spiegel_zahl(bild, "deckGainDb", *i),
                (Regler::Filter, Some((_, i)), _) => spiegel_zahl(bild, "filter", *i),
                (Regler::Eq, Some((_, i)), Some((b, _))) => bild
                    .mischung
                    .as_ref()
                    .and_then(|m| m.pointer(&format!("/eq/{i}/{b}")))
                    .and_then(Value::as_f64),
                _ => None,
            };
            let gelesen = gelesen.ok_or(
                "Der Anfangswert des Reglers ist (noch) nicht bekannt - nenne von ausdrücklich.",
            )?;
            (gelesen, false)
        }
    };
    if (von - nach).abs() < 1e-9 {
        return Err(format!(
            "{name}: von und nach sind beide {von}{einheit} - es gäbe nichts zu fahren."
        ));
    }

    // Die Dauer: Sekunden oder Takte, genau eines von beiden.
    let sekunden = zahl_arg(args, "sekunden")?;
    let takte = zahl_arg(args, "takte")?;
    let (dauer_s, grundlage) = match (sekunden, takte) {
        (Some(_), Some(_)) => {
            return Err("uebergang nimmt sekunden oder takte, nicht beides.".into());
        }
        (None, None) => {
            return Err("uebergang braucht eine Dauer: sekunden oder takte.".into());
        }
        (Some(s), None) => (
            im_bereich("sekunden", s, MIN_SEKUNDEN, MAX_SEKUNDEN, " s")?,
            format!("{} s", runde(s, 2)),
        ),
        (None, Some(t)) => {
            let t = im_bereich("takte", t, 0.0, MAX_TAKTE, "")?;
            if t <= 0.0 {
                return Err("takte muss über 0 liegen.".into());
            }
            let (taktdeck, bpm, beats) = taktquelle(args, bild, deck.as_ref().map(|d| d.1))?;
            let s = takte_in_sekunden(t, bpm, beats).ok_or("Das Tempo ergibt keine Dauer.")?;
            if !(MIN_SEKUNDEN..=MAX_SEKUNDEN).contains(&s) {
                return Err(format!(
                    "{t} Takte bei {} BPM sind {} s; erlaubt sind {MIN_SEKUNDEN} bis \
                     {MAX_SEKUNDEN} s.",
                    runde(bpm, 1),
                    runde(s, 1)
                ));
            }
            (
                s,
                format!(
                    "{t} Takte bei {} BPM (Deck {}) = {} s",
                    runde(bpm, 1),
                    kuerzel(taktdeck),
                    runde(s, 1)
                ),
            )
        }
    };

    // Der Befehl, in dem nur der Sollwert wechselt.
    let (vorlage, feld, schluessel) = match (regler, &deck, band) {
        (Regler::Crossfader, _, _) => (
            crossfader_setzung(bild, nach),
            "position",
            "crossfader".to_string(),
        ),
        (Regler::Kanalfader, Some((d, _)), _) => (
            Setzung {
                typ: "setDeckGain",
                felder: json!({ "deck": d, "gainDb": nach }),
            },
            "gainDb",
            format!("kanalfader:{d}"),
        ),
        (Regler::Filter, Some((d, i)), _) => {
            let guete = spiegel_zahl(bild, "guete", *i)
                .filter(|g| (0.5..=4.0).contains(g))
                .unwrap_or(0.707);
            (
                Setzung {
                    typ: "setFilter",
                    felder: json!({ "deck": d, "stellung": nach, "guete": guete }),
                },
                "stellung",
                format!("filter:{d}"),
            )
        }
        (Regler::Eq, Some((d, i)), Some((_, (wort, engine)))) => {
            let isolator = bild
                .mischung
                .as_ref()
                .and_then(|m| m.pointer(&format!("/isolator/{i}")))
                .and_then(Value::as_bool)
                .unwrap_or(true);
            (
                Setzung {
                    typ: "setEq",
                    felder: json!({
                        "deck": d, "band": engine, "wert": nach, "isolator": isolator
                    }),
                },
                "wert",
                format!("eq:{d}:{wort}"),
            )
        }
        // Die Prüfungen oben lassen keine andere Kombination zu.
        _ => return Err("Der Regler ist nicht vollständig bestimmt.".into()),
    };
    Ok(Fahrt {
        schluessel,
        von,
        nach,
        dauer_s,
        kurve,
        grundlage,
        schritte: plane(von, nach, dauer_s, kurve, von_ausdruecklich),
        vorlage,
        feld,
    })
}

/// Woher die Takte ihre Länge nehmen: das Deck, das gemeint ist (`taktDeck`),
/// sonst das Deck des Reglers, sonst das Sync-Master-Deck, sonst das erste
/// spielende Deck mit erkanntem Tempo. Gibt Deck, klingendes Tempo und Schläge
/// je Takt zurück.
fn taktquelle(
    args: &Value,
    bild: &Bild,
    regler_deck: Option<usize>,
) -> Result<(usize, f64, f64), String> {
    let decks = bild.status["decks"].as_array();
    let bpm_von = |i: usize| -> Option<f64> {
        decks
            .and_then(|d| d.get(i))
            .and_then(|d| d["effektiveBpm"].as_f64())
            .filter(|b| *b > 0.0)
    };
    let gewaehlt = if args.get("taktDeck").is_some_and(|d| !d.is_null()) {
        let (kz, i) = deck_arg(args, "taktDeck")?;
        kanal_aktiv(bild, &kz, i)?;
        Some(i)
    } else if let Some(i) = regler_deck {
        Some(i)
    } else {
        let aktive = aktive_kanaele(bild);
        (0..aktive)
            .find(|i| {
                decks
                    .and_then(|d| d.get(*i))
                    .is_some_and(|d| d["syncMaster"] == true)
            })
            .or_else(|| {
                (0..aktive).find(|i| {
                    bpm_von(*i).is_some()
                        && decks
                            .and_then(|d| d.get(*i))
                            .is_some_and(|d| d["laeuft"] == true)
                })
            })
    };
    let Some(i) = gewaehlt else {
        return Err(
            "Für Takte braucht uebergang ein Deck mit erkanntem Tempo: Nenne taktDeck oder gib \
             sekunden an."
                .into(),
        );
    };
    let Some(bpm) = bpm_von(i) else {
        return Err(format!(
            "Deck {} hat kein erkanntes Tempo (kein Beatgrid); nenne ein anderes taktDeck oder \
             gib sekunden an.",
            kuerzel(i)
        ));
    };
    let beats = bild
        .tracks
        .get(i)
        .and_then(|t| t.as_ref())
        .and_then(|t| t.pointer("/analyse/beatsPerBar"))
        .and_then(Value::as_f64)
        .filter(|b| *b > 0.0)
        .unwrap_or(4.0);
    Ok((i, bpm, beats))
}

// ── Die Fahrt als Job ─────────────────────────────────────────────────────

/// Wie oft der letzte Schritt versucht wird, wenn die Engine ihn mit `ueberlastet`
/// abweist, und wie lange dazwischen gewartet wird: zehn Versuche über knapp zwei
/// Sekunden. Ein Zwischenschritt, den der Ring nicht annimmt, entfällt — der nächste
/// ist ohnehin neuer. Der letzte trägt das Ziel; entfiele er, stünde der Job auf
/// `fertig` und der Regler irgendwo davor.
const ZIEL_VERSUCHE: u32 = 10;
const ZIEL_PAUSE: Duration = Duration::from_millis(200);

enum Ende {
    Fertig,
    Abgebrochen,
    Gescheitert(String),
    /// `fertig` gibt es nur, wenn der Zielwert angenommen ist.
    Unvollstaendig(String),
}

enum Sendung {
    Angenommen,
    Voll,
    /// Eine andere Absage oder ein Fehler des Drahtes: Die Fahrt endet.
    Abgelehnt(String),
}

fn sende_sollwert(leitung: &dyn Leitung, setzung: Setzung) -> Sendung {
    match sende_robust(
        leitung,
        setzung.typ,
        setzung.felder,
        &["ok", "error"],
        Duration::from_secs(2),
        false,
    ) {
        Ok(Antwort::Ok(_)) => Sendung::Angenommen,
        Ok(Antwort::Absage { code, .. }) if code == "ueberlastet" => Sendung::Voll,
        Ok(Antwort::Absage { satz, .. }) => Sendung::Abgelehnt(satz),
        Err(fehler) => Sendung::Abgelehnt(fehler.satz()),
    }
}

/// Wartet bis `faellig`, in Scheiben, damit ein Abbruch nicht warten muss.
fn warte_bis(abbruch: &AtomicBool, faellig: Instant) -> bool {
    loop {
        if abbruch.load(Ordering::SeqCst) {
            return true;
        }
        let jetzt = Instant::now();
        if jetzt >= faellig {
            return false;
        }
        std::thread::sleep((faellig - jetzt).min(Duration::from_millis(20)));
    }
}

enum Schrittausgang {
    Gesendet,
    Uebersprungen,
    /// Die Fahrt ist zu Ende (abgebrochen, gescheitert oder unvollständig).
    Ende(Ende),
}

/// Sendet den Sollwert eines Schrittes. Ein Zwischenschritt, den die Engine mit
/// `ueberlastet` abweist, entfällt; der letzte, der das Ziel trägt, wird bis zu
/// [`ZIEL_VERSUCHE`] Mal versucht — und wenn auch das nicht reicht, endet die Fahrt
/// als `unvollstaendig`, nicht als `fertig`.
fn sende_schritt(
    leitung: &dyn Leitung,
    fahrt: &Fahrt,
    wert: f64,
    letzter: bool,
    abbruch: &AtomicBool,
) -> Schrittausgang {
    let mut versuch = 1u32;
    loop {
        match sende_sollwert(leitung, fahrt.setzung(wert)) {
            Sendung::Angenommen => return Schrittausgang::Gesendet,
            Sendung::Abgelehnt(satz) => {
                return Schrittausgang::Ende(Ende::Gescheitert(satz));
            }
            Sendung::Voll if !letzter => return Schrittausgang::Uebersprungen,
            Sendung::Voll if versuch >= ZIEL_VERSUCHE => {
                return Schrittausgang::Ende(Ende::Unvollstaendig(format!(
                    "Die Engine hat den Zielwert {} nicht angenommen: Ihr Befehlsring war bei \
                     allen {ZIEL_VERSUCHE} Versuchen über rund {} s voll (ueberlastet). Der \
                     Regler steht beim letzten angenommenen Wert (letzterWert); zustand zeigt, \
                     wo er wirklich steht.",
                    runde(fahrt.nach, 3),
                    runde(ZIEL_PAUSE.as_secs_f64() * f64::from(ZIEL_VERSUCHE - 1), 1)
                )));
            }
            Sendung::Voll => {
                versuch += 1;
                if warte_bis(abbruch, Instant::now() + ZIEL_PAUSE) {
                    return Schrittausgang::Ende(Ende::Abgebrochen);
                }
            }
        }
    }
}

/// Die Tafel der Jobs und ihre Laufliste, wie `Dienst` sie führt.
type Tafel = Arc<Mutex<HashMap<String, Jobstand>>>;
type Laufliste = Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>;
type Rampen = Arc<Mutex<HashMap<String, String>>>;

/// Fährt die Schritte ab. Läuft im Faden des Jobs.
fn fahre(
    leitung: Arc<dyn Leitung>,
    fahrt: Fahrt,
    abbruch: Arc<AtomicBool>,
    tafel: Tafel,
    laufend: Laufliste,
    rampen: Rampen,
    job: String,
) {
    let start = Instant::now();
    let mut gesendet = 0u32;
    let mut uebersprungen = 0u32;
    let mut letzter_wert = fahrt.von;
    let mut ende = Ende::Fertig;
    let anzahl = fahrt.schritte.len();
    'schritte: for (nr, schritt) in fahrt.schritte.iter().enumerate() {
        let faellig = start + Duration::from_secs_f64(schritt.t_s);
        if warte_bis(&abbruch, faellig) {
            ende = Ende::Abgebrochen;
            break 'schritte;
        }
        // Ist schon der nächste Schritt fällig, wird dieser übergangen: ein
        // verspäteter Wert ist schlechter als der folgende. Der letzte kommt
        // immer.
        if nr + 1 < anzahl {
            let naechster = start + Duration::from_secs_f64(fahrt.schritte[nr + 1].t_s);
            if Instant::now() >= naechster {
                uebersprungen += 1;
                continue;
            }
        }
        match sende_schritt(
            leitung.as_ref(),
            &fahrt,
            schritt.wert,
            nr + 1 == anzahl,
            &abbruch,
        ) {
            Schrittausgang::Gesendet => {
                gesendet += 1;
                letzter_wert = schritt.wert;
            }
            Schrittausgang::Uebersprungen => uebersprungen += 1,
            Schrittausgang::Ende(grund) => {
                ende = grund;
                break 'schritte;
            }
        }
        let anteil = (start.elapsed().as_secs_f64() / fahrt.dauer_s).min(1.0);
        if let Some(stand) = schloss(&tafel).get_mut(&job)
            && stand.status == "laeuft"
        {
            stand.fortschritt = Some(runde(anteil, 2));
            stand.zwischen = Some(json!({ "wert": runde(schritt.wert, 3) }));
        }
    }
    // Erst die Laufliste, dann die Tafel, dann die Rampen - nie zwei
    // Schlösser zugleich (siehe analyse_starten).
    schloss(&laufend).remove(&job);
    {
        let mut tafel = schloss(&tafel);
        if let Some(stand) = tafel.get_mut(&job)
            && stand.status == "laeuft"
        {
            // `ziel` steht neben `letzterWert`, damit man sieht, ob die Fahrt es erreicht
            // hat: bei `fertig` sind beide gleich, bei `unvollstaendig` nicht.
            let zaehlung = json!({
                "letzterWert": runde(letzter_wert, 3),
                "ziel": runde(fahrt.nach, 3),
                "gesendet": gesendet,
                "uebersprungen": uebersprungen,
            });
            match ende {
                Ende::Fertig => {
                    stand.status = "fertig";
                    stand.fortschritt = Some(1.0);
                    stand.ergebnis = Some(zaehlung);
                }
                // `job_abbrechen` hat den Stand schon gesetzt; hierher kommt
                // nur, wer von selbst abbrach.
                Ende::Abgebrochen => {
                    stand.status = "abgebrochen";
                    stand.grund = Some("auf Anforderung abgebrochen".to_string());
                    stand.ergebnis = Some(zaehlung);
                }
                Ende::Gescheitert(satz) => {
                    stand.status = "gescheitert";
                    stand.grund = Some(satz);
                    stand.ergebnis = Some(zaehlung);
                }
                Ende::Unvollstaendig(satz) => {
                    stand.status = "unvollstaendig";
                    stand.grund = Some(satz);
                    stand.ergebnis = Some(zaehlung);
                }
            }
        }
    }
    let mut rampen = schloss(&rampen);
    if rampen.get(&fahrt.schluessel) == Some(&job) {
        rampen.remove(&fahrt.schluessel);
    }
}

impl Dienst {
    /// Plant einen Übergang und startet ihn als Job.
    pub(crate) fn uebergang(&self, args: &Value) -> Value {
        let bild = match self.leitung.bild() {
            Ok(bild) => bild,
            Err(fehler) => return self.leitung_fehler(&fehler),
        };
        let fahrt = match plane_uebergang(args, &bild) {
            Ok(fahrt) => fahrt,
            Err(satz) => return werkzeug_fehler(&satz, self.kopf("", None, "ungueltig")),
        };
        let id = format!("job-{}", self.naechste_nummer());
        let beschreibung = format!(
            "{} von {} nach {} in {}",
            fahrt.schluessel,
            runde(fahrt.von, 3),
            runde(fahrt.nach, 3),
            fahrt.grundlage
        );
        let abbruch = Arc::new(AtomicBool::new(false));
        schloss(&self.jobs).insert(
            id.clone(),
            Jobstand {
                art: "uebergang".to_string(),
                ziel: beschreibung,
                status: "laeuft",
                ergebnis: None,
                grund: None,
                fortschritt: Some(0.0),
                zwischen: None,
            },
        );
        schloss(&self.laufend).insert(id.clone(), Arc::clone(&abbruch));
        let alt = schloss(&self.rampen).insert(fahrt.schluessel.clone(), id.clone());
        if let Some(alt) = alt {
            // Die Flagge nur kurz aus der Laufliste klonen. Erst den Grund in der Tafel
            // festhalten, dann signalisieren: Sonst kann der Worker zwischen Signal und
            // Tafelwechsel als `laeuft` finalisieren und den spezifischen Ablösegrund durch
            // seinen allgemeinen Grund ersetzen.
            let flagge = schloss(&self.laufend).get(&alt).cloned();
            let mut jobs = schloss(&self.jobs);
            if let Some(stand) = jobs.get_mut(&alt)
                && stand.status == "laeuft"
            {
                stand.status = "abgebrochen";
                stand.grund = Some(format!("abgelöst durch {id}"));
                if let Some(flagge) = flagge {
                    flagge.store(true, Ordering::SeqCst);
                }
            }
        }
        let antwort = json!({
            "jobId": id,
            "art": "uebergang",
            "regler": fahrt.schluessel,
            "von": runde(fahrt.von, 3),
            "nach": runde(fahrt.nach, 3),
            "dauerS": runde(fahrt.dauer_s, 2),
            "grundlage": fahrt.grundlage,
            "kurve": fahrt.kurve.wort(),
            "schritte": fahrt.schritte.len(),
            "sollwerteProSekunde": RATE_HZ,
        });
        let leitung = Arc::clone(&self.leitung);
        let tafel = Arc::clone(&self.jobs);
        let laufend = Arc::clone(&self.laufend);
        let rampen = Arc::clone(&self.rampen);
        let job = id.clone();
        let schluessel = fahrt.schluessel.clone();
        let gestartet = std::thread::Builder::new()
            .name(id.clone())
            .spawn(move || fahre(leitung, fahrt, abbruch, tafel, laufend, rampen, job));
        if let Err(grund) = gestartet {
            schloss(&self.jobs).remove(&id);
            schloss(&self.laufend).remove(&id);
            let mut rampen = schloss(&self.rampen);
            if rampen.get(&schluessel) == Some(&id) {
                rampen.remove(&schluessel);
            }
            return werkzeug_fehler(
                &format!("Der Adapter konnte keinen Arbeitsfaden starten: {grund}."),
                self.kopf("", None, "gescheitert"),
            );
        }
        self.werkzeug_ok("", None, "laeuft", antwort)
    }
}

pub fn schema_uebergang() -> Value {
    json!({
        "type": "object",
        "properties": {
            "regler": { "type": "string", "enum": REGLER_WOERTER },
            "deck": {
                "type": "string",
                "description": "Das Deck von kanalfader, filter und eq (a bis p). Nicht beim crossfader."
            },
            "band": { "type": "string", "enum": ["tief", "mitte", "hoch"], "description": "Nur beim eq." },
            "von": {
                "type": "number",
                "description": "Anfangswert. Ohne Angabe beginnt die Fahrt dort, wo der Regler steht."
            },
            "nach": {
                "type": "number",
                "description": "Zielwert. crossfader -1 bis 1; kanalfader -60 bis 0 dB; filter -1 bis 1; eq 0 bis 0,5 (der EQ darf nur absenken)."
            },
            "sekunden": { "type": "number", "description": "Dauer in Sekunden, 0,25 bis 600." },
            "takte": {
                "type": "number",
                "description": "Dauer in Takten statt sekunden, aus dem klingenden Tempo von taktDeck."
            },
            "taktDeck": {
                "type": "string",
                "enum": crate::live::DECKS,
                "description": "Dessen Tempo die Takte misst. Vorgabe: das Deck des Reglers, beim \
                                Crossfader das Sync-Master-Deck, sonst das erste spielende mit Tempo."
            },
            "kurve": {
                "type": "string",
                "enum": ["linear", "weich"],
                "description": "Verlauf, Vorgabe linear. weich läuft sanft an und aus."
            }
        },
        "required": ["regler", "nach"]
    })
}

// ── Proben ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{
        Puppenleitung, alle_rechte, bild_mit, dienst_mit_leitung, lade_deck, rechte_ohne, rufe,
    };

    #[test]
    fn mcp_uebergang_plan_hat_die_richtige_zahl_an_schritten_und_trifft_das_ziel_genau() {
        let schritte = plane(-1.0, 1.0, 2.0, Kurve::Linear, false);
        assert_eq!(schritte.len(), 30, "15 je Sekunde, zwei Sekunden");
        assert_eq!(schritte[29].wert, 1.0, "der letzte trägt genau das Ziel");
        assert!((schritte[29].t_s - 2.0).abs() < 1e-12);
        assert!((schritte[0].t_s - 2.0 / 30.0).abs() < 1e-12);
        assert!(schritte[0].wert > -1.0, "der erste Schritt bewegt schon");
        for paar in schritte.windows(2) {
            assert!(paar[1].t_s > paar[0].t_s, "die Zeit läuft vorwärts");
            assert!(paar[1].wert >= paar[0].wert, "linear steigend");
        }
        // Mit Anfang: ein Schritt bei null auf von.
        let mit = plane(-1.0, 1.0, 2.0, Kurve::Linear, true);
        assert_eq!(mit.len(), 31);
        assert_eq!(
            mit[0],
            Schritt {
                t_s: 0.0,
                wert: -1.0
            }
        );
        // Kurze Dauer: mindestens zwei Schritte.
        assert_eq!(plane(0.0, 1.0, 0.05, Kurve::Linear, false).len(), 2);
        // Fallend.
        let fall = plane(0.0, -12.0, 1.0, Kurve::Linear, false);
        assert_eq!(fall.last().expect("Schritt").wert, -12.0);
        assert!(fall.windows(2).all(|p| p[1].wert <= p[0].wert));
    }

    #[test]
    fn mcp_uebergang_weiche_kurve_laeuft_sanft_an_und_aus() {
        let weich = plane(0.0, 1.0, 2.0, Kurve::Weich, false);
        let linear = plane(0.0, 1.0, 2.0, Kurve::Linear, false);
        assert_eq!(weich.last().expect("Schritt").wert, 1.0);
        assert!(weich[0].wert < linear[0].wert, "weich beginnt langsamer");
        assert!(
            weich[28].wert > linear[28].wert,
            "weich kommt am Ende langsamer an: {} gegen {}",
            weich[28].wert,
            linear[28].wert
        );
        assert!(
            (Kurve::Weich.form(0.5) - 0.5).abs() < 1e-12,
            "die Mitte bleibt die Mitte"
        );
        assert_eq!(Kurve::Weich.form(0.0), 0.0);
        assert_eq!(Kurve::Weich.form(1.0), 1.0);
        assert_eq!(Kurve::Weich.form(2.0), 1.0, "über 1 wird festgehalten");
        assert!(
            weich.windows(2).all(|p| p[1].wert >= p[0].wert),
            "nie zurück"
        );
        assert_eq!(Kurve::aus_wort("weich"), Some(Kurve::Weich));
        assert_eq!(Kurve::aus_wort("zickzack"), None);
    }

    #[test]
    fn mcp_uebergang_takte_werden_aus_dem_klingenden_tempo_zu_sekunden() {
        // 16 Takte zu vier Schlägen bei 128 BPM: 64 Schläge zu je 60/128 s.
        assert_eq!(takte_in_sekunden(16.0, 128.0, 4.0), Some(30.0));
        assert_eq!(takte_in_sekunden(8.0, 120.0, 4.0), Some(16.0));
        assert_eq!(
            takte_in_sekunden(4.0, 90.0, 3.0),
            Some(8.0),
            "Dreivierteltakt"
        );
        assert_eq!(takte_in_sekunden(4.0, 0.0, 4.0), None);
        assert_eq!(takte_in_sekunden(4.0, f64::NAN, 4.0), None);
        assert_eq!(takte_in_sekunden(4.0, 128.0, 0.0), None);
    }

    /// Ein Bild mit zwei geladenen Decks; A klingt mit 128 BPM.
    fn zwei_decks() -> Bild {
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "a.wav", true);
        lade_deck(&mut bild, 1, "b.wav", false);
        bild.status["decks"][0]["effektiveBpm"] = json!(128.0);
        bild
    }

    #[test]
    fn mcp_uebergang_aufruf_wird_geprueft_und_geplant() {
        let bild = zwei_decks();
        // Der Crossfader von dort, wo er steht (0), nach +1 in 2 Sekunden.
        let f = plane_uebergang(
            &json!({ "regler": "crossfader", "nach": 1.0, "sekunden": 2.0 }),
            &bild,
        )
        .expect("gültig");
        assert_eq!(f.von, 0.0);
        assert_eq!(f.nach, 1.0);
        assert_eq!(f.schluessel, "crossfader");
        assert_eq!(
            f.schritte.len(),
            30,
            "ohne von beginnt es dort, wo er steht"
        );
        assert_eq!(f.setzung(0.5).typ, "setCrossfader");
        assert_eq!(f.setzung(0.5).felder["position"], 0.5);
        assert_eq!(f.setzung(0.5).felder["kurve"], "mix");

        // Mit von: ein Schritt bei null.
        let f = plane_uebergang(
            &json!({ "regler": "crossfader", "von": -1.0, "nach": 1.0, "sekunden": 2.0 }),
            &bild,
        )
        .expect("gültig");
        assert_eq!(f.schritte.len(), 31);
        assert_eq!(f.schritte[0].wert, -1.0);

        // Takte: 8 Takte bei 128 BPM (Deck a) = 15 s.
        let f = plane_uebergang(
            &json!({ "regler": "kanalfader", "deck": "a", "von": 0.0, "nach": -30.0, "takte": 8 }),
            &bild,
        )
        .expect("gültig");
        assert!((f.dauer_s - 15.0).abs() < 1e-9, "{}", f.dauer_s);
        assert!(f.grundlage.contains("128"), "{}", f.grundlage);
        assert_eq!(f.setzung(-5.0).felder["gainDb"], -5.0);
        assert_eq!(f.setzung(-5.0).felder["deck"], "a");

        // EQ: das Band wird übersetzt, der Isolator-Zustand kommt aus dem Spiegel.
        let f = plane_uebergang(
            &json!({ "regler": "eq", "deck": "b", "band": "tief", "nach": 0.0, "sekunden": 4 }),
            &bild,
        )
        .expect("gültig");
        assert_eq!(f.setzung(0.2).felder["band"], "low");
        assert_eq!(f.setzung(0.2).felder["isolator"], true);
        assert_eq!(f.schluessel, "eq:b:tief");
        let f = plane_uebergang(
            &json!({ "regler": "filter", "deck": "a", "nach": 0.8, "sekunden": 3 }),
            &bild,
        )
        .expect("gültig");
        assert_eq!(f.setzung(0.1).typ, "setFilter");
        assert_eq!(f.setzung(0.1).felder["stellung"], 0.1);
        assert_eq!(f.setzung(0.1).felder["guete"], 0.707);
    }

    #[test]
    fn mcp_uebergang_der_eq_faehrt_nur_nach_unten() {
        // Gilt für den Zielwert und für einen ausdrücklich genannten Anfang.
        let bild = zwei_decks();
        let fehler = |args: Value| plane_uebergang(&args, &bild).expect_err("muss scheitern");
        for nach in [0.51, 0.8, 1.0] {
            let f = fehler(
                json!({ "regler": "eq", "deck": "a", "band": "tief", "nach": nach, "sekunden": 4 }),
            );
            assert!(
                f.contains("absenken")
                    && f.contains("(nach)")
                    && f.contains("Gesendet wurde nichts"),
                "Ziel {nach}: {f}"
            );
        }
        // Ein ausdrücklicher Anfang über der Neutralstellung ist ein Wert, den der Agent genannt hat.
        let f = fehler(
            json!({ "regler": "eq", "deck": "a", "band": "hoch", "von": 0.8, "nach": 0.2, "sekunden": 4 }),
        );
        assert!(f.contains("absenken") && f.contains("(von)"), "{f}");

        // Kontrolle: bis genau zur Neutralstellung geht es, in beiden Richtungen.
        for (von, nach) in [(0.5, 0.0), (0.0, 0.5), (0.2, 0.4)] {
            let f = plane_uebergang(
                &json!({ "regler": "eq", "deck": "a", "band": "tief", "von": von, "nach": nach, "sekunden": 4 }),
                &bild,
            )
            .unwrap_or_else(|satz| panic!("{von} nach {nach} ist erlaubt: {satz}"));
            assert_eq!((f.von, f.nach), (von, nach));
        }

        // Steht der Regler beim Start schon über der Neutralstellung.
        let mut angehoben = zwei_decks();
        angehoben.mischung.as_mut().expect("Mischung")["eq"][0][0] = json!(0.8);
        let f = plane_uebergang(
            &json!({ "regler": "eq", "deck": "a", "band": "tief", "nach": 0.3, "sekunden": 4 }),
            &angehoben,
        )
        .expect("von 0,8 nach 0,3 senkt nur");
        assert_eq!((f.von, f.nach), (0.8, 0.3));
        // Anheben darüber hinaus bleibt verboten, auch von dort aus.
        let f = plane_uebergang(
            &json!({ "regler": "eq", "deck": "a", "band": "tief", "nach": 0.9, "sekunden": 4 }),
            &angehoben,
        )
        .expect_err("0,9 hebt an");
        assert!(f.contains("absenken"), "{f}");
    }

    #[test]
    fn mcp_uebergang_die_grenze_am_kanalfader_gilt_auch_fuer_den_anfang() {
        // Wird sie aus `pruefe` genommen, würde ein Anfang von +3 dB gesendet.
        let bild = zwei_decks();
        let fehler = |args: Value| plane_uebergang(&args, &bild).expect_err("muss scheitern");
        let f = fehler(
            json!({ "regler": "kanalfader", "deck": "a", "von": 3.0, "nach": -20.0, "sekunden": 4 }),
        );
        assert!(
            f.contains("Grenze") && f.contains("höchstens 0") && f.contains("(von)"),
            "{f}"
        );
        // Knapp darüber ebenso, und unter dem Boden der Engine ist es ein Bereichsfehler.
        assert!(
            fehler(json!({ "regler": "kanalfader", "deck": "a", "von": 0.1, "nach": -20.0, "sekunden": 4 }))
                .contains("(von)")
        );
        assert!(
            fehler(json!({ "regler": "kanalfader", "deck": "a", "von": -61.0, "nach": -20.0, "sekunden": 4 }))
                .contains("ausserhalb")
        );
        // Kontrolle: genau 0 dB als Anfang geht - und das Ziel hat dieselbe Grenze.
        let f = plane_uebergang(
            &json!({ "regler": "kanalfader", "deck": "a", "von": 0.0, "nach": -20.0, "sekunden": 4 }),
            &bild,
        )
        .expect("0 dB als Anfang ist erlaubt");
        assert_eq!(f.von, 0.0);
        assert!(
            fehler(json!({ "regler": "kanalfader", "deck": "a", "von": -20.0, "nach": 0.1, "sekunden": 4 }))
                .contains("(nach)")
        );
    }

    #[test]
    fn mcp_uebergang_lehnt_unsinn_ab_und_hat_eine_grenze_fuer_den_agenten() {
        let bild = zwei_decks();
        let fehler = |args: Value| plane_uebergang(&args, &bild).expect_err("muss scheitern");
        // Ziel über der Grenze für den Kanalfader.
        let f = fehler(json!({ "regler": "kanalfader", "deck": "a", "nach": 3.0, "sekunden": 4 }));
        assert!(f.contains("Grenze") && f.contains("höchstens 0"), "{f}");
        // Bereichsfehler.
        assert!(
            fehler(json!({ "regler": "crossfader", "nach": 2.0, "sekunden": 4 }))
                .contains("ausserhalb")
        );
        assert!(
            fehler(
                json!({ "regler": "eq", "deck": "a", "band": "tief", "nach": -0.5, "sekunden": 4 })
            )
            .contains("ausserhalb")
        );
        // Fehlendes.
        assert!(fehler(json!({ "nach": 1.0, "sekunden": 4 })).contains("regler"));
        assert!(
            fehler(json!({ "regler": "zauber", "nach": 1.0, "sekunden": 4 })).contains("zauber")
        );
        assert!(fehler(json!({ "regler": "crossfader", "sekunden": 4 })).contains("nach"));
        assert!(
            fehler(json!({ "regler": "kanalfader", "nach": -6.0, "sekunden": 4 })).contains("deck")
        );
        assert!(
            fehler(json!({ "regler": "eq", "deck": "a", "nach": 0.0, "sekunden": 4 }))
                .contains("band")
        );
        assert!(
            fehler(
                json!({ "regler": "eq", "deck": "a", "band": "bass", "nach": 0.0, "sekunden": 4 })
            )
            .contains("bass")
        );
        // Der Crossfader hat kein Deck.
        assert!(
            fehler(json!({ "regler": "crossfader", "deck": "a", "nach": 1.0, "sekunden": 4 }))
                .contains("Crossfader")
        );
        // Kanal, den es nicht gibt (nur zwei laufen).
        assert!(
            fehler(json!({ "regler": "kanalfader", "deck": "c", "nach": -6.0, "sekunden": 4 }))
                .contains("läuft nicht")
        );
        // Dauer.
        assert!(fehler(json!({ "regler": "crossfader", "nach": 1.0 })).contains("Dauer"));
        assert!(
            fehler(json!({ "regler": "crossfader", "nach": 1.0, "sekunden": 4, "takte": 4 }))
                .contains("nicht beides")
        );
        assert!(
            fehler(json!({ "regler": "crossfader", "nach": 1.0, "sekunden": 0.1 }))
                .contains("ausserhalb")
        );
        assert!(
            fehler(json!({ "regler": "crossfader", "nach": 1.0, "sekunden": 9000 }))
                .contains("ausserhalb")
        );
        assert!(
            fehler(json!({ "regler": "crossfader", "nach": 1.0, "takte": 0 })).contains("über 0")
        );
        assert!(
            fehler(
                json!({ "regler": "crossfader", "nach": 1.0, "sekunden": 4, "kurve": "kantig" })
            )
            .contains("kantig")
        );
        // Nichts zu fahren.
        assert!(
            fehler(json!({ "regler": "crossfader", "von": 0.5, "nach": 0.5, "sekunden": 4 }))
                .contains("nichts zu fahren")
        );
        // Takte ohne Tempo: Deck b hat keines.
        let f = fehler(json!({ "regler": "kanalfader", "deck": "b", "nach": -9.0, "takte": 4 }));
        assert!(f.contains("kein erkanntes Tempo"), "{f}");
        // Der Crossfader ohne taktDeck nimmt das spielende Deck mit Tempo (A).
        let ok = plane_uebergang(
            &json!({ "regler": "crossfader", "nach": 1.0, "takte": 8 }),
            &bild,
        )
        .expect("gültig");
        assert!((ok.dauer_s - 15.0).abs() < 1e-9);
        // Kontrolle: Dieselbe Frage ohne spielendes Deck mit Tempo scheitert.
        let still = bild_mit(2);
        let f = plane_uebergang(
            &json!({ "regler": "crossfader", "nach": 1.0, "takte": 8 }),
            &still,
        )
        .expect_err("kein Deck mit Tempo");
        assert!(f.contains("taktDeck"), "{f}");
    }

    fn warte_auf_ende(dienst: &Dienst, id: &str, sekunden: u64) -> Value {
        let ende = Instant::now() + Duration::from_secs(sekunden);
        loop {
            let (stand, _) = rufe(dienst, "job_status", json!({ "jobId": id }));
            if stand["status"] != "laeuft" || Instant::now() > ende {
                return stand;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn mcp_uebergang_job_faehrt_den_crossfader_und_endet_exakt_am_ziel() {
        let leitung = Arc::new(Puppenleitung::neu(zwei_decks()));
        let dienst = dienst_mit_leitung(Arc::clone(&leitung), alle_rechte());
        let (start, fehler) = rufe(
            &dienst,
            "uebergang",
            json!({ "regler": "crossfader", "von": -1.0, "nach": 1.0, "sekunden": 0.5 }),
        );
        assert!(!fehler, "{start}");
        assert_eq!(start["status"], "laeuft");
        assert_eq!(start["art"], "uebergang");
        let id = start["jobId"].as_str().expect("jobId").to_string();
        let stand = warte_auf_ende(&dienst, &id, 5);
        assert_eq!(stand["status"], "fertig", "{stand}");
        assert_eq!(stand["fortschritt"], 1.0);
        assert_eq!(stand["ergebnis"]["letzterWert"], 1.0);
        let gesendet = leitung.gesendet();
        let positionen: Vec<f64> = gesendet
            .iter()
            .filter(|(typ, _)| typ == "setCrossfader")
            .map(|(_, f)| f["position"].as_f64().expect("Zahl"))
            .collect();
        assert!(positionen.len() >= 3, "es wurde gefahren: {positionen:?}");
        assert_eq!(positionen[0], -1.0, "beginnt dort, wo von es verlangt");
        assert_eq!(
            *positionen.last().expect("Wert"),
            1.0,
            "endet genau am Ziel"
        );
        assert!(
            positionen.windows(2).all(|p| p[1] >= p[0]),
            "nie zurück: {positionen:?}"
        );
        assert!(
            gesendet.iter().all(|(typ, _)| typ == "setCrossfader"),
            "sonst wurde nichts gesendet"
        );
    }

    #[test]
    fn mcp_uebergang_job_laesst_sich_abbrechen_und_faehrt_dann_nicht_weiter() {
        let leitung = Arc::new(Puppenleitung::neu(zwei_decks()));
        let dienst = dienst_mit_leitung(Arc::clone(&leitung), alle_rechte());
        let (start, _) = rufe(
            &dienst,
            "uebergang",
            json!({ "regler": "kanalfader", "deck": "a", "von": 0.0, "nach": -40.0, "sekunden": 30 }),
        );
        let id = start["jobId"].as_str().expect("jobId").to_string();
        std::thread::sleep(Duration::from_millis(250));
        let (ab, fehler) = rufe(&dienst, "job_abbrechen", json!({ "jobId": id }));
        assert!(!fehler, "{ab}");
        assert_eq!(ab["status"], "abgebrochen");
        std::thread::sleep(Duration::from_millis(150));
        let anzahl = leitung.gesendet().len();
        assert!(anzahl >= 1, "es wurde angefangen");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            leitung.gesendet().len(),
            anzahl,
            "nach dem Abbruch kommt nichts mehr"
        );
        let (spaeter, _) = rufe(&dienst, "job_status", json!({ "jobId": id }));
        assert_eq!(spaeter["status"], "abgebrochen");
        assert!(spaeter["zwischenstand"]["wert"].is_number(), "{spaeter}");
        assert!(spaeter["fortschritt"].as_f64().expect("Zahl") < 0.2);
    }

    #[test]
    fn mcp_uebergang_ein_neuer_auf_demselben_regler_loest_den_alten_ab() {
        let leitung = Arc::new(Puppenleitung::neu(zwei_decks()));
        let dienst = dienst_mit_leitung(Arc::clone(&leitung), alle_rechte());
        let (erster, _) = rufe(
            &dienst,
            "uebergang",
            json!({ "regler": "crossfader", "von": -1.0, "nach": 1.0, "sekunden": 30 }),
        );
        let alt = erster["jobId"].as_str().expect("jobId").to_string();
        let (zweiter, fehler) = rufe(
            &dienst,
            "uebergang",
            json!({ "regler": "crossfader", "von": 1.0, "nach": -1.0, "sekunden": 30 }),
        );
        assert!(!fehler, "{zweiter}");
        let neu = zweiter["jobId"].as_str().expect("jobId").to_string();
        let (stand_alt, _) = rufe(&dienst, "job_status", json!({ "jobId": alt }));
        assert_eq!(stand_alt["status"], "abgebrochen");
        assert!(
            stand_alt["grund"].as_str().expect("Grund").contains(&neu),
            "{stand_alt}"
        );
        let (stand_neu, _) = rufe(&dienst, "job_status", json!({ "jobId": neu }));
        assert_eq!(stand_neu["status"], "laeuft");

        let (dritter, _) = rufe(
            &dienst,
            "uebergang",
            json!({ "regler": "filter", "deck": "a", "nach": 0.5, "sekunden": 30 }),
        );
        let (stand_neu, _) = rufe(&dienst, "job_status", json!({ "jobId": neu }));
        assert_eq!(stand_neu["status"], "laeuft", "{dritter}");
        // Aufräumen: alle Fahrten beenden, damit kein Faden weiterfährt.
        for id in [&neu, dritter["jobId"].as_str().expect("jobId")] {
            rufe(&dienst, "job_abbrechen", json!({ "jobId": id }));
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    #[test]
    fn mcp_uebergang_scheitert_die_engine_steht_der_job_als_gescheitert() {
        let leitung = Arc::new(Puppenleitung::neu(zwei_decks()));
        leitung.antwortet(
            "setCrossfader",
            json!({ "type": "error", "id": 1, "code": "badRequest", "message": "Crossfader kaputt" }),
        );
        let dienst = dienst_mit_leitung(Arc::clone(&leitung), alle_rechte());
        let (start, _) = rufe(
            &dienst,
            "uebergang",
            json!({ "regler": "crossfader", "von": -1.0, "nach": 1.0, "sekunden": 2 }),
        );
        let id = start["jobId"].as_str().expect("jobId").to_string();
        let stand = warte_auf_ende(&dienst, &id, 5);
        assert_eq!(stand["status"], "gescheitert", "{stand}");
        assert!(
            stand["grund"]
                .as_str()
                .expect("Grund")
                .contains("Crossfader kaputt"),
            "{stand}"
        );
        assert_eq!(leitung.gesendet().len(), 1);
    }

    /// Die kürzeste erlaubte Fahrt des Crossfaders von -1 nach 1: fünf Schritte
    /// (der Anfang und vier weitere), der letzte trägt das Ziel.
    fn kurze_fahrt(dienst: &Dienst) -> String {
        let (start, fehler) = rufe(
            dienst,
            "uebergang",
            json!({ "regler": "crossfader", "von": -1.0, "nach": 1.0, "sekunden": 0.25 }),
        );
        assert!(!fehler, "{start}");
        start["jobId"].as_str().expect("jobId").to_string()
    }

    /// Die Antwort der Engine, wenn ihr Befehlsring voll ist.
    fn ring_voll() -> Value {
        json!({ "type": "error", "id": 1, "code": "ueberlastet", "message": "Befehlsring voll" })
    }

    fn versuche_auf(leitung: &Puppenleitung, wert: f64) -> usize {
        leitung
            .gesendet()
            .iter()
            .filter(|(typ, f)| typ == "setCrossfader" && f["position"].as_f64() == Some(wert))
            .count()
    }

    #[test]
    fn mcp_uebergang_der_letzte_schritt_wird_wiederholt_bis_die_engine_ihn_annimmt() {
        // Begrenzt: zehn Versuche, über höchstens zwei Sekunden.
        assert_eq!(ZIEL_VERSUCHE, 10);
        assert!(ZIEL_PAUSE * (ZIEL_VERSUCHE - 1) <= Duration::from_secs(2));
        let leitung = Arc::new(Puppenleitung::neu(zwei_decks()));
        // Der Ring ist bei den ersten neun Versuchen auf das Ziel voll; die
        // Zwischenschritte gehen durch.
        let mut abgewiesen = 0u32;
        leitung.lehnt_ab(move |typ, felder| {
            if typ == "setCrossfader" && felder["position"].as_f64() == Some(1.0) {
                abgewiesen += 1;
                if abgewiesen < ZIEL_VERSUCHE {
                    return Some(ring_voll());
                }
            }
            None
        });
        let dienst = dienst_mit_leitung(Arc::clone(&leitung), alle_rechte());
        let id = kurze_fahrt(&dienst);
        let stand = warte_auf_ende(&dienst, &id, 10);
        assert_eq!(stand["status"], "fertig", "{stand}");
        assert_eq!(stand["fortschritt"], 1.0);
        assert_eq!(stand["ergebnis"]["letzterWert"], 1.0, "{stand}");
        assert_eq!(stand["ergebnis"]["ziel"], 1.0, "{stand}");
        assert_eq!(
            versuche_auf(&leitung, 1.0),
            ZIEL_VERSUCHE as usize,
            "neun Absagen und eine Annahme"
        );
        // Und die Engine steht wirklich dort: Der Spiegel trägt das Ziel.
        let bild = leitung.bild().expect("Bild");
        assert_eq!(bild.mischung.as_ref().expect("Spiegel")["crossfader"], 1.0);
    }

    #[test]
    fn mcp_uebergang_nimmt_die_engine_das_ziel_nie_an_endet_der_job_unvollstaendig() {
        let leitung = Arc::new(Puppenleitung::neu(zwei_decks()));
        leitung.lehnt_ab(|typ, felder| {
            (typ == "setCrossfader" && felder["position"].as_f64() == Some(1.0)).then(ring_voll)
        });
        let dienst = dienst_mit_leitung(Arc::clone(&leitung), alle_rechte());
        let id = kurze_fahrt(&dienst);
        let stand = warte_auf_ende(&dienst, &id, 10);
        // Nie `fertig`, wenn das Ziel nicht angenommen ist.
        assert_eq!(stand["status"], "unvollstaendig", "{stand}");
        let grund = stand["grund"].as_str().expect("Grund");
        assert!(
            grund.contains("Zielwert 1 "),
            "der Satz nennt das Ziel: {grund}"
        );
        assert!(grund.contains("ueberlastet"), "und den Grund: {grund}");
        assert_eq!(stand["ergebnis"]["ziel"], 1.0, "{stand}");
        let letzter = stand["ergebnis"]["letzterWert"].as_f64().expect("Zahl");
        assert!(
            letzter < 1.0,
            "der Regler steht vor dem Ziel, nicht darauf: {stand}"
        );
        assert_eq!(
            versuche_auf(&leitung, 1.0),
            ZIEL_VERSUCHE as usize,
            "genau so oft versucht, dann Schluss"
        );
        // Die Fahrt hat nach dem Ende nichts mehr gesendet.
        let anzahl = leitung.gesendet().len();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(leitung.gesendet().len(), anzahl);
    }

    #[test]
    fn mcp_uebergang_ein_zwischenschritt_den_der_ring_nicht_annimmt_entfaellt_ohne_wiederholung() {
        // Kontrolle zu den beiden Tests davor: Nur der letzte Schritt wird
        // wiederholt. Hier weist der Ring alles ausser dem Ziel ab.
        let leitung = Arc::new(Puppenleitung::neu(zwei_decks()));
        leitung.lehnt_ab(|typ, felder| {
            (typ == "setCrossfader" && felder["position"].as_f64() != Some(1.0)).then(ring_voll)
        });
        let dienst = dienst_mit_leitung(Arc::clone(&leitung), alle_rechte());
        let id = kurze_fahrt(&dienst);
        let stand = warte_auf_ende(&dienst, &id, 10);
        assert_eq!(stand["status"], "fertig", "{stand}");
        assert_eq!(stand["ergebnis"]["letzterWert"], 1.0, "{stand}");
        assert_eq!(
            stand["ergebnis"]["gesendet"], 1,
            "nur das Ziel kam an: {stand}"
        );
        assert!(
            stand["ergebnis"]["uebersprungen"].as_u64().expect("Zahl") >= 1,
            "die Zwischenschritte entfielen: {stand}"
        );
        // Würde er wiederholt, wären es um die vierzig Befehle.
        let alle = leitung.gesendet().len();
        assert!(alle <= 5, "{alle} Befehle");
        assert_eq!(versuche_auf(&leitung, 1.0), 1, "das Ziel ging gleich durch");
    }

    #[test]
    fn mcp_uebergang_ein_abbruch_beendet_auch_die_wiederholung_des_ziels() {
        let leitung = Arc::new(Puppenleitung::neu(zwei_decks()));
        leitung.lehnt_ab(|typ, felder| {
            (typ == "setCrossfader" && felder["position"].as_f64() == Some(1.0)).then(ring_voll)
        });
        let dienst = dienst_mit_leitung(Arc::clone(&leitung), alle_rechte());
        let id = kurze_fahrt(&dienst);
        // Warten, bis die Fahrt am Ziel angekommen ist und es wiederholt.
        let frist = Instant::now() + Duration::from_secs(5);
        while versuche_auf(&leitung, 1.0) < 2 {
            assert!(Instant::now() < frist, "die Fahrt kam nie zum Ziel");
            std::thread::sleep(Duration::from_millis(10));
        }
        let (ab, fehler) = rufe(&dienst, "job_abbrechen", json!({ "jobId": id }));
        assert!(!fehler, "{ab}");
        assert_eq!(ab["status"], "abgebrochen");
        std::thread::sleep(Duration::from_millis(100));
        let versuche = versuche_auf(&leitung, 1.0);
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(
            versuche_auf(&leitung, 1.0),
            versuche,
            "nach dem Abbruch kommt kein Versuch mehr"
        );
        assert!(
            versuche < ZIEL_VERSUCHE as usize,
            "der Abbruch kam vor dem Ende der Versuche: {versuche}"
        );
        let (spaeter, _) = rufe(&dienst, "job_status", json!({ "jobId": id }));
        assert_eq!(spaeter["status"], "abgebrochen", "{spaeter}");
    }

    #[test]
    fn mcp_uebergang_ohne_das_recht_spielen_wird_nichts_gesendet() {
        let leitung = Arc::new(Puppenleitung::neu(zwei_decks()));
        let ohne = rechte_ohne(crate::Recht::Spielen);
        let dienst = dienst_mit_leitung(Arc::clone(&leitung), ohne);
        let (struktur, fehler) = rufe(
            &dienst,
            "uebergang",
            json!({ "regler": "crossfader", "nach": 1.0, "sekunden": 2 }),
        );
        assert!(fehler);
        assert_eq!(struktur["status"], "recht_fehlt");
        assert_eq!(struktur["recht"], "spielen");
        assert!(leitung.gesendet().is_empty());
    }
}
