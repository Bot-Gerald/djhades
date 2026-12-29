//! Das Auge: was `zustand` über die Übersicht hinaus zeigt.
//!
//! Der Statusbericht der Engine trägt weit mehr, als die Übersicht nennt. Dieses
//! Modul macht daraus sechs Abschnitte, die `zustand` über `bereich` einzeln zeigt,
//! darunter:
//!
//! - `klang` — je Deck Spitze, RMS, gehaltene Spitze, der Pegel vor dem Fader
//!   und wie viel davon in der Summe ankommt; am Master dazu der Pegel vor und
//!   hinter der Kette, True Peak, die Absenkung des Limiters und das Stereobild.
//! - `wo` — wohin der Ton geht: Ausgabegerät, Cue-Weg, Booth, Mikrofon, Latenzen.

use serde_json::{Map, Value, json};

use crate::live::{analyse_fenster_s, lade_warnungen};
use crate::verlauf::adresse_wort;
use crate::ws::Bild;
use crate::xfade::{Form, Kurve, gains_form};
use crate::zaehlung::PLATZ;
use crate::zustand::{
    TITEL_MAX, aktive_kanaele, bereinige, db_von_linear, db_wert, gerundet, kuerzel, wahr, zahl,
};

/// Unter diesem Pegel (linear, −60 dBFS) gilt ein Kanal als nicht in der Summe:
/// So weit unten endet der Kanalfader der Engine (`MIN_GAIN_DB`), darunter ist
/// „zu“.
pub const SUMME_SCHWELLE: f64 = 1e-3;

/// Ab welcher Rechenlast der Bericht sie nennt (1,0 = das Zeitbudget ist aufgebraucht).
const LAST_AUFFAELLIG: f64 = 0.8;

// ── Wer klingt in der Summe ───────────────────────────────────────────────

/// Die Form des Crossfaders aus dem Spiegel: dieselben vier Felder (`kurve`,
/// `kurveWert`, `cutIn`, `hamster`), aus denen die Engine die ihre baut
/// (`xfade_form` in server/protocol.rs). `None`, wenn `kurve` fehlt oder ein
/// Wort trägt, das dieser Adapter nicht kennt.
pub fn form_aus_spiegel(mischung: &Value) -> Option<Form> {
    let kurve = match mischung.get("kurve")?.as_str()? {
        "mix" => Kurve::Mix,
        "club" => Kurve::Club,
        "cut" => Kurve::Cut,
        _ => return None,
    };
    let zone = |i: usize| {
        mischung
            .pointer(&format!("/cutIn/{i}"))
            .and_then(Value::as_f64)
            .map_or(0.0, |z| z as f32)
    };
    Some(Form {
        kurve,
        // Fehlt der Wert - oder ist er keine endliche Zahl -, gilt die feste Raste.
        wert: mischung
            .get("kurveWert")
            .and_then(Value::as_f64)
            .map(|w| w as f32)
            .filter(|w| w.is_finite()),
        cut_in: [zone(0), zone(1)],
        hamster: mischung
            .get("hamster")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// Wie weit die Rechnung hier an einer Stützstelle vom Bild der laufenden Engine
/// abweichen darf: mehr als Rundung ist ein anderes Gesetz.
const BILD_TOLERANZ: f64 = 1e-4;

/// Ob die Rechnung an jeder Stützstelle von `kurveBild` das ergibt, was die
/// laufende Engine dort zeichnet. Die Stützstellen liegen gleichmässig über die
/// Reise (`xfade::bild`).
pub fn formel_passt(form: Form, bild: &[Value]) -> bool {
    if bild.len() < 2 {
        return false;
    }
    bild.iter().enumerate().all(|(i, punkt)| {
        let p = i as f32 / (bild.len() - 1) as f32 * 2.0 - 1.0;
        let (a, b) = gains_form(p, form);
        let nah = |seite: usize, wert: f32| {
            punkt
                .get(seite)
                .and_then(Value::as_f64)
                .is_some_and(|soll| (soll - f64::from(wert)).abs() <= BILD_TOLERANZ)
        };
        nah(0, a) && nah(1, b)
    })
}

/// Woraus die Gains des Crossfaders stammen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gainquelle {
    /// Die Formel der Engine, an ihrem Kurvenbild bestätigt (oder ohne Bild).
    Formel,
    /// Zwischen den Stützstellen des Kurvenbilds linear gerechnet: Die Form
    /// fehlt im Spiegel, oder die Formel passt nicht zum Bild. Bei steilen
    /// Kurven ungenau.
    Bild,
}

/// Linear zwischen zwei Stützstellen des Kurvenbilds.
fn gains_aus_bild(bild: &[Value], stellung: f64) -> Option<(f64, f64)> {
    if bild.len() < 2 {
        return None;
    }
    let x = (stellung.clamp(-1.0, 1.0) + 1.0) / 2.0 * (bild.len() - 1) as f64;
    let i = (x.floor() as usize).min(bild.len() - 2);
    let t = x - i as f64;
    let punkt = |k: usize, seite: usize| bild[k].get(seite).and_then(Value::as_f64);
    let dazwischen = |seite: usize| Some(punkt(i, seite)? * (1.0 - t) + punkt(i + 1, seite)? * t);
    Some((dazwischen(0)?, dazwischen(1)?))
}

/// Die beiden Gains des Crossfaders an seiner Stellung, `(a, b)`, und woraus
/// sie stammen. `None`, wenn der Spiegel weder Form noch Bild trägt — dann
/// wird nichts behauptet.
pub fn crossfader_gains(mischung: &Value) -> Option<(f64, f64, Gainquelle)> {
    let stellung = mischung.get("crossfader")?.as_f64()?;
    let bild = mischung.get("kurveBild").and_then(Value::as_array);
    let form =
        form_aus_spiegel(mischung).filter(|form| bild.is_none_or(|bild| formel_passt(*form, bild)));
    match (form, bild) {
        (Some(form), _) => {
            let (a, b) = gains_form(stellung as f32, form);
            Some((f64::from(a), f64::from(b), Gainquelle::Formel))
        }
        (None, Some(bild)) => {
            let (a, b) = gains_aus_bild(bild, stellung)?;
            Some((a, b, Gainquelle::Bild))
        }
        (None, None) => None,
    }
}

/// Was von einem Kanal in der Summe ankommt, linear: sein Pegel hinter dem
/// Fader mal dem Gain seiner Crossfader-Seite. `None`, wenn Spiegel, Form und
/// Kurvenbild fehlen — dann wird nichts behauptet.
pub fn summen_anteil(bild: &Bild, index: usize) -> Option<f64> {
    let m = bild.mischung.as_ref()?;
    let seite = m
        .pointer(&format!("/xfadeSeite/{index}"))
        .and_then(Value::as_str)?;
    let faktor = match seite {
        "durch" => 1.0,
        "a" => crossfader_gains(m)?.0,
        "b" => crossfader_gains(m)?.1,
        _ => return None,
    };
    let spitze = zahl(bild.status["decks"].get(index)?, "/pegel/spitze")?;
    Some(spitze * faktor)
}

/// Der Satz, der `inSumme` und `anteilDb` begleitet: woraus gerechnet ist und
/// was fehlt. Er steht bei ihnen, damit niemand die Näherung für eine Messung hält.
fn summen_satz(bild: &Bild) -> &'static str {
    let quelle = bild
        .mischung
        .as_ref()
        .and_then(crossfader_gains)
        .map(|(_, _, quelle)| quelle);
    match quelle {
        Some(Gainquelle::Bild) => {
            "Kanalpegel hinter dem Fader mal Crossfader-Gain, zwischen 33 Stützstellen des \
             Kurvenbilds interpoliert (bei steiler Kurve nahe der Mitte ungenau); ohne Effekte, \
             Summenregler und Master-Kette; das Meter fällt nach"
        }
        _ => {
            "Kanalpegel hinter dem Fader mal Crossfader-Gain (Formel der Engine nachgerechnet); \
             ohne Effekte, Summenregler und Master-Kette; das Meter fällt nach"
        }
    }
}

/// Ein Deck spielt und hat Signal im Kanal, aber in der Summe kommt nichts an
/// (Fader zu oder Crossfader auf der anderen Seite). Das Kennzeichen der
/// Übersicht: Es steht nur, wenn es wahr ist.
pub fn spielt_ungehoert(bild: &Bild, index: usize) -> bool {
    let Some(d) = bild.status["decks"].get(index) else {
        return false;
    };
    wahr(d, "/laeuft")
        && zahl(d, "/pegel/vorFader/spitze").is_some_and(|v| v > SUMME_SCHWELLE)
        && summen_anteil(bild, index).is_some_and(|a| a <= SUMME_SCHWELLE)
}

/// Der grössere von zwei Kanälen (`[links, rechts]`), linear.
fn groesster(wert: Option<&Value>) -> Option<f64> {
    wert?
        .as_array()?
        .iter()
        .filter_map(Value::as_f64)
        .reduce(f64::max)
}

fn setze(e: &mut Map<String, Value>, name: &str, wert: Value) {
    e.insert(name.to_string(), wert);
}

/// Das Klangbild: je Kanal mit Track oder Signal und am Master.
pub fn klang_bild(bild: &Bild) -> Value {
    let status = &bild.status;
    let mut decks = Vec::new();
    for i in 0..aktive_kanaele(bild) {
        let d = &status["decks"][i];
        let signal = |pfad: &str| zahl(d, pfad).is_some_and(|x| x > 1e-5);
        if !wahr(d, "/hatTrack") && !signal("/pegel/spitze") && !signal("/pegel/vorFader/spitze") {
            continue;
        }
        let mut e = Map::new();
        setze(&mut e, "deck", json!(kuerzel(i)));
        setze(&mut e, "spitzeDb", db_wert(zahl(d, "/pegel/spitze")));
        setze(&mut e, "rmsDb", db_wert(zahl(d, "/pegel/rms")));
        setze(&mut e, "gehaltenDb", db_wert(zahl(d, "/pegel/gehalten")));
        setze(
            &mut e,
            "vorFaderDb",
            db_wert(zahl(d, "/pegel/vorFader/spitze")),
        );
        setze(
            &mut e,
            "vorFaderRmsDb",
            db_wert(zahl(d, "/pegel/vorFader/rms")),
        );
        if let Some(anteil) = summen_anteil(bild, i) {
            setze(&mut e, "inSumme", json!(anteil > SUMME_SCHWELLE));
            setze(&mut e, "anteilDb", db_wert(Some(anteil)));
        }
        decks.push(Value::Object(e));
    }

    let audio = &status["audio"];
    let mut master = Map::new();
    setze(
        &mut master,
        "spitzeDb",
        db_wert(zahl(status, "/master/spitze")),
    );
    setze(&mut master, "rmsDb", db_wert(zahl(status, "/master/rms")));
    setze(
        &mut master,
        "gehaltenDb",
        db_wert(zahl(status, "/master/gehalten")),
    );
    // Vor und hinter der Ausgangsstufe (Limiter, Sättigung): Sample-Peaks.
    if audio.get("masterVorPeak").is_some() {
        setze(
            &mut master,
            "vorKetteDb",
            db_wert(zahl(audio, "/masterVorPeak")),
        );
        setze(
            &mut master,
            "nachKetteDb",
            db_wert(zahl(audio, "/masterNachPeak")),
        );
    }
    if let Some(tp) = audio.pointer("/masterAusgang/truePeak4x") {
        setze(
            &mut master,
            "truePeakDb",
            db_wert(groesster(tp.get("block"))),
        );
        setze(
            &mut master,
            "truePeakGehaltenDb",
            db_wert(groesster(tp.get("gehalten"))),
        );
    }
    // Die Absenkung des Limiters in positiven dB - nur, wenn er arbeitet.
    if let Some(reduktion) = zahl(audio, "/limiterReduktionDb").filter(|r| *r > 0.05) {
        setze(&mut master, "limiterSenktDb", gerundet(Some(reduktion), 1));
    }
    if let Some(modus) = audio.get("masterModus").filter(|m| m.is_string()) {
        setze(&mut master, "modus", modus.clone());
    }
    if let Some(stereo) = audio.get("stereo").filter(|s| s.is_object()) {
        setze(
            &mut master,
            "stereo",
            json!({
                "linksDb": db_wert(zahl(stereo, "/spitzeLinks")),
                "rechtsDb": db_wert(zahl(stereo, "/spitzeRechts")),
                "rmsLinksDb": db_wert(zahl(stereo, "/rmsLinks")),
                "rmsRechtsDb": db_wert(zahl(stereo, "/rmsRechts")),
                // +1 mono, 0 breit, unter 0 gegenphasig; null ohne Signal.
                "korrelation": gerundet(zahl(stereo, "/korrelation"), 2),
            }),
        );
    }
    if wahr(audio, "/monoVorschau") {
        setze(&mut master, "monoVorschau", json!(true));
    }
    let mut klang = Map::new();
    setze(&mut klang, "decks", Value::Array(decks));
    setze(&mut klang, "master", Value::Object(master));
    if let Some(cue) = zahl(status, "/cue/pegel/spitze").and_then(db_von_linear) {
        setze(&mut klang, "kopfhoererDb", json!(cue));
    }
    if wahr(status, "/mic/aktiv") {
        setze(
            &mut klang,
            "mikrofonDb",
            db_wert(zahl(status, "/mic/pegel/spitze")),
        );
    }
    // Der Satz gehört zu inSumme und anteilDb, darum steht er bei ihnen.
    setze(&mut klang, "summeIstNaeherung", json!(summen_satz(bild)));
    Value::Object(klang)
}

// ── wo ────────────────────────────────────────────────────────────────────

fn text(wert: Option<&Value>, pfad: &str, max: usize) -> Option<Value> {
    wert?
        .pointer(pfad)?
        .as_str()
        .map(|t| json!(bereinige(t, max)))
}

/// Ein Nebenausgang (Cue oder Booth): Weg, Gerät, Latenz, Absage.
fn nebenweg(e: Option<&Value>, vorsilbe: &str) -> Map<String, Value> {
    let mut weg = Map::new();
    let wort = e
        .and_then(|e| e.get(format!("{vorsilbe}Weg").as_str()))
        .and_then(Value::as_str)
        .unwrap_or("unbekannt");
    setze(&mut weg, "weg", json!(wort));
    if wort != "aus" && wort != "unbekannt" {
        if let Some(geraet) = text(e, &format!("/{vorsilbe}Aktiv"), 80) {
            setze(&mut weg, "geraet", geraet);
        }
        setze(
            &mut weg,
            "latenzMs",
            gerundet(e.and_then(|e| zahl(e, &format!("/{vorsilbe}LatenzMs"))), 1),
        );
    }
    if let Some(fehler) = text(e, &format!("/{vorsilbe}Fehler"), 160) {
        setze(&mut weg, "fehler", fehler);
    }
    weg
}

/// Wohin der Ton geht. Die Geräteangaben stammen aus der letzten Antwort
/// `einstellungen` (das Werkzeug fragt sie für diesen Abschnitt frisch ab).
pub fn wo_bild(bild: &Bild) -> Value {
    let e = bild.einstellungen.as_ref();
    let status = &bild.status;
    let audio = &status["audio"];
    let mut ausgang = Map::new();
    setze(
        &mut ausgang,
        "geraet",
        text(e, "/aktiv", 80).unwrap_or(Value::Null),
    );
    setze(
        &mut ausgang,
        "abtastrate",
        audio.get("abtastrate").cloned().unwrap_or(Value::Null),
    );
    setze(
        &mut ausgang,
        "kanaele",
        audio.get("kanaele").cloned().unwrap_or(Value::Null),
    );
    setze(
        &mut ausgang,
        "periodeMs",
        gerundet(zahl(audio, "/periodeMs"), 1),
    );
    setze(
        &mut ausgang,
        "latenzMs",
        gerundet(zahl(audio, "/ausgabelatenzMs"), 1),
    );
    // Der Anteil der Ausgangsstufe an der Latenz (Look-ahead), wenn sie einen hat.
    if let Some(vorlauf) = zahl(audio, "/limiterLatenzMs").filter(|v| *v > 0.0) {
        setze(&mut ausgang, "vorlaufMs", gerundet(Some(vorlauf), 1));
    }
    if e.is_some_and(|e| e.get("wunschErfuellt").and_then(Value::as_bool) == Some(false)) {
        setze(
            &mut ausgang,
            "gewuenscht",
            text(e, "/gewuenscht", 80).unwrap_or(Value::Null),
        );
    }
    if bild.hello.stumm {
        setze(&mut ausgang, "stumm", json!(true));
    }

    let mut cue = nebenweg(e, "cue");
    // Welche Decks der Kopfhörer gerade vorhört.
    let vorgehoert: Vec<Value> = (0..aktive_kanaele(bild))
        .filter(|i| {
            bild.mischung
                .as_ref()
                .and_then(|m| m.pointer(&format!("/pfl/{i}")))
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .map(|i| json!(kuerzel(i)))
        .collect();
    if !vorgehoert.is_empty() {
        setze(&mut cue, "hoertVor", Value::Array(vorgehoert));
    }
    if let Some(pegel) = zahl(status, "/cue/pegel/spitze").and_then(db_von_linear) {
        setze(&mut cue, "pegelDb", json!(pegel));
    }

    let mut mikrofon = Map::new();
    let mic = &status["mic"];
    setze(&mut mikrofon, "aktiv", json!(wahr(mic, "/aktiv")));
    if wahr(mic, "/aktiv") {
        if let Some(geraet) = text(Some(mic), "/geraet", 80) {
            setze(&mut mikrofon, "geraet", geraet);
        }
        setze(
            &mut mikrofon,
            "abtastrate",
            mic.get("rate").cloned().unwrap_or(Value::Null),
        );
        setze(
            &mut mikrofon,
            "latenzMs",
            gerundet(zahl(mic, "/latenzMs"), 1),
        );
        setze(
            &mut mikrofon,
            "pegelDb",
            db_wert(zahl(mic, "/pegel/spitze")),
        );
        let ziele: Vec<&str> = [
            ("/mithoerenAnlage", "anlage"),
            ("/mithoerenKopfhoerer", "kopfhoerer"),
        ]
        .into_iter()
        .filter(|(pfad, _)| wahr(mic, pfad))
        .map(|(_, wort)| wort)
        .collect();
        if !ziele.is_empty() {
            setze(&mut mikrofon, "mithoeren", json!(ziele));
        }
    }
    for pfad in ["/fehler", "/mithoerenFehler"] {
        if let Some(fehler) = text(Some(mic), pfad, 160) {
            setze(&mut mikrofon, "fehler", fehler);
        }
    }
    if let Some(fehler) = text(e, "/micFehler", 160) {
        setze(&mut mikrofon, "fehler", fehler);
    }

    let mut wo = Map::new();
    setze(&mut wo, "ausgang", Value::Object(ausgang));
    setze(&mut wo, "kopfhoerer", Value::Object(cue));
    setze(&mut wo, "booth", Value::Object(nebenweg(e, "booth")));
    setze(&mut wo, "mikrofon", Value::Object(mikrofon));
    if e.is_none() {
        // Ohne `einstellungen` kennt der Adapter die Geräte nicht.
        setze(&mut wo, "geraeteUnbekannt", json!(true));
    }
    Value::Object(wo)
}

// ── tracks ────────────────────────────────────────────────────────────────

pub fn tracks_bild(bild: &Bild) -> Value {
    let mut liste = Vec::new();
    for i in 0..aktive_kanaele(bild) {
        let d = &bild.status["decks"][i];
        if !wahr(d, "/hatTrack") {
            continue;
        }
        let mut e = Map::new();
        setze(&mut e, "deck", json!(kuerzel(i)));
        let Some(track) = bild.tracks.get(i).and_then(|t| t.as_ref()) else {
            // Nach einem Abriss kann die Angabe fehlen, bis die Engine sie nachreicht.
            setze(&mut e, "angaben", json!("unbekannt"));
            liste.push(Value::Object(e));
            continue;
        };
        let name = track.get("name").and_then(Value::as_str).unwrap_or("?");
        setze(&mut e, "titel", json!(bereinige(name, TITEL_MAX)));
        setze(&mut e, "dauerS", gerundet(zahl(track, "/dauerS"), 1));
        let analyse = track.get("analyse").filter(|a| a.is_object());
        let staerke = analyse.and_then(|a| zahl(a, "/staerke")).unwrap_or(0.0);
        setze(
            &mut e,
            "bpm",
            gerundet(analyse.and_then(|a| zahl(a, "/bpm")), 1),
        );
        // Dieselbe Schwelle wie beim Laden: Ab 0,12 gilt ein Tempo als belegt.
        setze(
            &mut e,
            "bpmSicher",
            json!(analyse.is_some() && staerke >= 0.12),
        );
        if analyse.is_some() {
            setze(&mut e, "rasterGuete", gerundet(Some(staerke), 2));
        }
        setze(&mut e, "klingtBpm", gerundet(zahl(d, "/effektiveBpm"), 1));
        let tonart = analyse
            .and_then(|a| a.get("tonart"))
            .filter(|t| t.is_object());
        setze(
            &mut e,
            "tonart",
            tonart
                .and_then(|t| t.get("camelot"))
                .cloned()
                .unwrap_or(Value::Null),
        );
        if let Some(name) = tonart.and_then(|t| t.get("name")).filter(|n| n.is_string()) {
            setze(&mut e, "tonartName", name.clone());
        }
        if let Some(takt) = analyse.and_then(|a| a.get("beatsPerBar")) {
            setze(&mut e, "beatsJeTakt", takt.clone());
        }
        // Eine Angabe, keine Warnung: Tempo, Raster und Tonart stammen aus so
        // vielen Sekunden vom Anfang. Steht bei jedem Titel über 90 s.
        if let Some(sekunden) = analyse_fenster_s(track) {
            setze(&mut e, "analyseFensterS", json!(sekunden));
        }
        let warnungen = lade_warnungen(track);
        if !warnungen.is_empty() {
            setze(&mut e, "warnungen", json!(warnungen));
        }
        liste.push(Value::Object(e));
    }
    Value::Array(liste)
}

/// Ob die Analyse des Tracks auf Deck `index` etwas zu warnen hat — das
/// Kennzeichen der Übersicht: kein Tempo, ein unsicheres oder schwankendes Raster,
/// Oktavverdacht, ein Hinweis des Decoders. Das Analysefenster gehört nicht dazu
/// (jeder Titel über 90 s trägt es).
pub fn track_warnt(bild: &Bild, index: usize) -> bool {
    bild.tracks
        .get(index)
        .and_then(|t| t.as_ref())
        .is_some_and(|track| !lade_warnungen(track).is_empty())
}

// ── gesundheit ────────────────────────────────────────────────────────────

/// Die Zähler der Engine, die im Detail stehen, sobald sie über null sind.
const ZAEHLER: [(&str, &str); 12] = [
    ("aussetzer", "/audio/takt/luecken2"),
    (
        "deadlineUeberschreitungen",
        "/audio/takt/deadlineUeberschreitungen",
    ),
    ("verworfeneBefehle", "/audio/verworfeneBefehle"),
    ("geraetefehler", "/audio/fehlerZaehler"),
    ("aufnahmeVerworfen", "/audio/aufnahmeVerworfen"),
    ("kopfhoererUnterlauf", "/cue/unterlauf"),
    ("boothUnterlauf", "/booth/unterlauf"),
    ("mikrofonVerworfen", "/mic/verworfen"),
    ("schnittUnterlauf", "/schnitt/unterlauf"),
    ("planUnterlaeufe", "/ereignisse/planUnterlaeufe"),
    ("planungsfehler", "/ereignisse/planungsfehler"),
    ("spaeteEreignisse", "/ereignisse/spaeteEreignisse"),
];

/// Leer heisst: nichts.
fn akut(bild: &Bild) -> Map<String, Value> {
    let status = &bild.status;
    let audio = &status["audio"];
    let mut a = Map::new();
    if wahr(audio, "/neuaufbau/laeuft") {
        let mut n = Map::new();
        setze(
            &mut n,
            "versuche",
            audio
                .pointer("/neuaufbau/versuche")
                .cloned()
                .unwrap_or(Value::Null),
        );
        if let Some(grund) = text(Some(audio), "/neuaufbau/letzterGrund", 160) {
            setze(&mut n, "grund", grund);
        }
        setze(&mut a, "neuaufbau", Value::Object(n));
    }
    if let Some(last) = zahl(audio, "/last").filter(|l| *l > LAST_AUFFAELLIG) {
        setze(&mut a, "dspLast", gerundet(Some(last), 2));
    }
    let wartet: Vec<Value> = (0..aktive_kanaele(bild))
        .filter(|i| wahr(&status["decks"][*i], "/wartetAufQuelle"))
        .map(|i| json!(kuerzel(i)))
        .collect();
    if !wartet.is_empty() {
        setze(&mut a, "wartetAufMaterial", Value::Array(wartet));
    }
    if wahr(status, "/ereignisse/dienstBeendet") {
        setze(&mut a, "planungBeendet", json!(true));
    }
    if audio
        .pointer("/masterAusgang/ungueltigeSamplesBlock")
        .and_then(Value::as_u64)
        .is_some_and(|n| n > 0)
    {
        setze(&mut a, "ungueltigeSamples", json!(true));
    }
    // Die Absage des Mikrofons steht im Statusbericht selbst (`MikroStatus.fehler`,
    // server/protocol.rs; `mikro_status` in server/state.rs füllt es aus derselben
    // Quelle wie `einstellungen.micFehler`) - sie ist darum immer von jetzt. Die
    // Absagen von Kopfhörer und Booth stehen nur in `einstellungen`.
    for (name, quelle, pfad) in [
        ("aufnahmeFehler", Some(audio), "/aufnahmeFehler"),
        ("mikrofonFehler", status.get("mic"), "/fehler"),
        ("mithoerenFehler", status.get("mic"), "/mithoerenFehler"),
        (
            "kopfhoererFehler",
            bild.einstellungen.as_ref(),
            "/cueFehler",
        ),
        ("boothFehler", bild.einstellungen.as_ref(), "/boothFehler"),
    ] {
        if let Some(satz) = text(quelle, pfad, 160) {
            setze(&mut a, name, satz);
        }
    }
    a
}

/// Für die Übersicht: nur, was jetzt nicht stimmt — sonst `None`, und der
/// Abschnitt fehlt ganz.
pub fn gesundheit_akut(bild: &Bild) -> Option<Value> {
    let a = akut(bild);
    (!a.is_empty()).then_some(Value::Object(a))
}

/// Das Detail: das Akute, dazu jeder Zähler über null. Ist nichts auffällig, steht
/// `ok`.
pub fn gesundheit_bild(bild: &Bild) -> Value {
    let status = &bild.status;
    let mut g = akut(bild);
    let mut zaehler = Map::new();
    for (name, pfad) in ZAEHLER {
        if let Some(n) = status
            .pointer(pfad)
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
        {
            setze(&mut zaehler, name, json!(n));
        }
    }
    let abbrueche: Map<String, Value> = (0..aktive_kanaele(bild))
        .filter_map(|i| {
            status["decks"][i]
                .get("streamAbbrueche")
                .and_then(Value::as_u64)
                .filter(|n| *n > 0)
                .map(|n| (kuerzel(i), json!(n)))
        })
        .collect();
    if !abbrueche.is_empty() {
        setze(&mut zaehler, "streamAbbrueche", Value::Object(abbrueche));
    }
    let auffaellig = !g.is_empty() || !zaehler.is_empty();
    if !zaehler.is_empty() {
        setze(&mut g, "zaehlerSeitStart", Value::Object(zaehler));
        // Der letzte Fehler der Ausgabe bleibt stehen, auch wenn sie sich erholt hat.
        if let Some(satz) = text(Some(&status["audio"]), "/letzterFehler", 160) {
            setze(&mut g, "letzterFehler", satz);
        }
    }
    setze(&mut g, "ok", json!(!auffaellig));
    // Das Profil ist eine Kapazitaetsauskunft, kein Gesundheitsalarm und deshalb nur
    // im Detail. Alte Engines liefern es nicht.
    if let Some(profile) = status
        .pointer("/wellen/leistungsprofil")
        .filter(|p| p.is_object())
    {
        setze(&mut g, "leistungsprofil", profile.clone());
    }
    setze(
        &mut g,
        "dspLast",
        gerundet(zahl(&status["audio"], "/last"), 2),
    );
    Value::Object(g)
}

// ── schnitt ───────────────────────────────────────────────────────────────

/// Ob die Schnittfläche gerade spielt.
pub fn schnitt_laeuft(bild: &Bild) -> bool {
    wahr(&bild.status, "/schnitt/laeuft")
}

/// Der Abspielkopf des Schnitts. Ohne geladene Fläche fehlt `status.schnitt`.
pub fn schnitt_bild(bild: &Bild) -> Value {
    schnitt_bild_mit(bild, true)
}

/// Wie [`schnitt_bild`]; `pegelfahrten: false` lässt die Spuren weg (bis zu
/// sechzehn Zeilen) — die Kurzform einer Übersicht, die an ihre Grenze stösst.
pub fn schnitt_bild_mit(bild: &Bild, pegelfahrten: bool) -> Value {
    let Some(s) = bild.status.get("schnitt").filter(|s| s.is_object()) else {
        return json!({ "geladen": false });
    };
    let rate = zahl(&bild.status, "/audio/abtastrate").filter(|r| *r > 0.0);
    let sekunden = |pfad: &str| gerundet(rate.zip(zahl(s, pfad)).map(|(r, f)| f / r), 1);
    let mut e = Map::new();
    setze(&mut e, "geladen", json!(true));
    setze(&mut e, "laeuft", json!(wahr(s, "/laeuft")));
    setze(&mut e, "takt", gerundet(zahl(s, "/takt"), 2));
    setze(&mut e, "positionS", sekunden("/frame"));
    setze(&mut e, "laengeS", sekunden("/frames"));
    if let Some(schleife) = s.get("loop").filter(|l| l.is_object()) {
        setze(
            &mut e,
            "schleifeTakte",
            json!([
                gerundet(zahl(schleife, "/von"), 2),
                gerundet(zahl(schleife, "/bis"), 2)
            ]),
        );
    }
    // Die Spuren mit Pegelfahrt: was klingt, und wer es schreibt (Fahrt oder Hand).
    let spuren: Vec<Value> = s
        .get("spuren")
        .and_then(Value::as_array)
        .map(|liste| {
            liste
                .iter()
                .map(|spur| {
                    json!({
                        // Gezählt wie auf der Schnittseite, ab 1.
                        "spur": spur.get("spur").and_then(Value::as_u64).map(|n| n + 1),
                        "pegel": gerundet(zahl(spur, "/wert"), 2),
                        "schreiber": spur.get("schreiber").cloned().unwrap_or(Value::Null),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if pegelfahrten && !spuren.is_empty() {
        setze(&mut e, "pegelfahrten", Value::Array(spuren));
    }
    if let Some(n) = s
        .get("unterlauf")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
    {
        setze(&mut e, "unterlauf", json!(n));
    }
    Value::Object(e)
}

// ── studio ────────────────────────────────────────────────────────────────

/// Der Kopf einer laufenden Zeitlinie im Statusbericht (`seqPositionen`).
fn kopf(bild: &Bild, adresse: u64) -> Option<&Value> {
    bild.status
        .get("seqPositionen")?
        .as_array()?
        .iter()
        .find(|p| p.get("adresse").and_then(Value::as_u64) == Some(adresse))
}

/// Ob an der globalen Adresse (255) eine kanonische Zeitlinie läuft: Dann
/// klingt der Sequenzer, auch wenn sein alter Sechzehn-Schritt-Takt steht.
pub fn studio_global_laeuft(bild: &Bild) -> bool {
    kopf(bild, 255).is_some()
}

/// Ob das Studio etwas zu zeigen hat: eine gebundene Zeitlinie oder ein
/// laufender Kopf. Sonst fehlt der Abschnitt in der Übersicht.
pub fn studio_belegt(bild: &Bild) -> bool {
    bild.zeitlinien.iter().any(|z| wahr(z, "/aktiv"))
        || bild
            .status
            .get("seqPositionen")
            .and_then(Value::as_array)
            .is_some_and(|liste| !liste.is_empty())
}

/// Das Studio in zwei Listen von Adressen — die Kurzform einer Übersicht, die
/// an ihre Grenze stösst: `spielt` (der Kopf läuft) und `gebunden` (ein Projekt
/// hängt an der Adresse, steht aber). Projekt, Muster und Kopf nennt
/// `bereich: studio`.
pub fn studio_kurz(bild: &Bild) -> Value {
    let mut spielt: Vec<u64> = bild
        .status
        .get("seqPositionen")
        .and_then(Value::as_array)
        .map(|liste| {
            liste
                .iter()
                .filter_map(|p| p.get("adresse").and_then(Value::as_u64))
                .collect()
        })
        .unwrap_or_default();
    spielt.sort_unstable();
    spielt.dedup();
    let mut gebunden: Vec<u64> = bild
        .zeitlinien
        .iter()
        .filter(|z| wahr(z, "/aktiv"))
        .filter_map(|z| z.get("adresse").and_then(Value::as_u64))
        .filter(|adresse| !spielt.contains(adresse))
        .collect();
    gebunden.sort_unstable();
    gebunden.dedup();
    let woerter =
        |adressen: &[u64]| -> Vec<String> { adressen.iter().map(|a| adresse_wort(*a)).collect() };
    let mut studio = Map::new();
    if !spielt.is_empty() {
        setze(&mut studio, "spielt", json!(woerter(&spielt)));
    }
    if !gebunden.is_empty() {
        setze(&mut studio, "gebunden", json!(woerter(&gebunden)));
    }
    Value::Object(studio)
}

/// Das Sequenzer-Studio: die kanonischen Zeitlinien (Projekt, Muster, ob sie
/// läuft und wo ihr Kopf steht) und die Sequenzer der Decks.
pub fn studio_bild(bild: &Bild) -> Value {
    let status = &bild.status;
    let mut zeitlinien = Vec::new();
    for z in bild.zeitlinien.iter().filter(|z| wahr(z, "/aktiv")) {
        let adresse = z.get("adresse").and_then(Value::as_u64).unwrap_or(255);
        let mut e = Map::new();
        setze(&mut e, "adresse", json!(adresse_wort(adresse)));
        setze(
            &mut e,
            "projekt",
            text(Some(z), "/projekt", 64).unwrap_or(Value::Null),
        );
        if let Some(muster) = text(Some(z), "/muster", 64) {
            setze(&mut e, "muster", muster);
        }
        // `laeuft` kommt aus dem Bericht (der Kopf steht nur dort, solange es
        // klingt), `spielend` aus der Quittung des Befehls.
        let lauf = kopf(bild, adresse);
        setze(&mut e, "laeuft", json!(lauf.is_some()));
        if let Some(lauf) = lauf {
            setze(
                &mut e,
                "tick",
                lauf.pointer("/position/tick")
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            setze(
                &mut e,
                "umlauf",
                lauf.get("umlauf").cloned().unwrap_or(Value::Null),
            );
        }
        for feld in ["quelle", "spuren", "ereignisse", "revision"] {
            if let Some(wert) = z.get(feld).filter(|w| !w.is_null()) {
                setze(&mut e, feld, wert.clone());
            }
        }
        zeitlinien.push(Value::Object(e));
    }
    if let Some(koepfe) = status.get("seqPositionen").and_then(Value::as_array) {
        for lauf in koepfe {
            let Some(adresse) = lauf.get("adresse").and_then(Value::as_u64) else {
                continue;
            };
            let bekannt = bild.zeitlinien.iter().any(|z| {
                wahr(z, "/aktiv") && z.get("adresse").and_then(Value::as_u64) == Some(adresse)
            });
            if !bekannt {
                zeitlinien.push(json!({
                    "adresse": adresse_wort(adresse),
                    "projekt": null,
                    "laeuft": true,
                    "tick": lauf.pointer("/position/tick").cloned().unwrap_or(Value::Null),
                    "umlauf": lauf.get("umlauf").cloned().unwrap_or(Value::Null),
                }));
            }
        }
    }
    let mut decks = Vec::new();
    for i in 0..aktive_kanaele(bild) {
        let d = &status["decks"][i];
        let fuehrt = d.get("inhalt").and_then(Value::as_str) == Some("sequenzer");
        let Some(seq) = d.get("sequenzer").filter(|s| s.is_object()) else {
            if fuehrt {
                decks.push(json!({ "deck": kuerzel(i), "inhalt": "sequenzer" }));
            }
            continue;
        };
        if !fuehrt && !wahr(seq, "/laeuft") {
            continue;
        }
        let mut e = Map::new();
        setze(&mut e, "deck", json!(kuerzel(i)));
        setze(&mut e, "laeuft", json!(wahr(seq, "/laeuft")));
        setze(&mut e, "bpm", gerundet(zahl(seq, "/bpm"), 1));
        // Der Muster-Platz, wie das Pult ihn nennt: 1 bis 8.
        setze(
            &mut e,
            "platz",
            PLATZ.nummer_wert(seq.get("platz").and_then(Value::as_u64)),
        );
        if fuehrt {
            setze(&mut e, "inhalt", json!("sequenzer"));
        }
        decks.push(Value::Object(e));
    }
    let mut studio = Map::new();
    setze(&mut studio, "zeitlinien", Value::Array(zeitlinien));
    if !decks.is_empty() {
        setze(&mut studio, "deckSequenzer", Value::Array(decks));
    }
    Value::Object(studio)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{bild_mit, kurve_mix, lade_deck};
    use crate::xfade;
    use crate::zustand::{Bereich, zustandsbild};

    /// Zwei Decks, beide spielen mit Signal vor und hinter dem Fader, und der
    /// Spiegel trägt das Kurvenbild der Mix-Kurve.
    fn zwei_spielen() -> Bild {
        let mut bild = bild_mit(2);
        for i in 0..2 {
            lade_deck(&mut bild, i, "ton.wav", true);
            bild.status["decks"][i]["pegel"] = json!({
                "spitze": 0.5, "rms": 0.25, "gehalten": 0.8,
                "vorFader": { "spitze": 0.5, "rms": 0.25, "gehalten": 0.8 }
            });
        }
        if let Some(m) = bild.mischung.as_mut() {
            m["kurveBild"] = kurve_mix();
        }
        bild
    }

    fn crossfader(bild: &mut Bild, stellung: f64) {
        if let Some(m) = bild.mischung.as_mut() {
            m["crossfader"] = json!(stellung);
        }
    }

    /// Die drei festen Rasten der Engine, ohne Totzone und ohne Hamster.
    fn raste(kurve: &str) -> Form {
        form_aus_spiegel(&json!({ "kurve": kurve })).expect("bekannte Kurve")
    }

    /// Das Kurvenbild, wie die Engine es schickt: 33 Stützstellen aus ihrer
    /// eigenen Funktion (`xfade::bild`), als JSON wie `bild_als_liste`.
    fn bild_der_engine(form: Form) -> Value {
        Value::Array(
            xfade::bild(form)
                .iter()
                .map(|p| json!([p[0], p[1]]))
                .collect(),
        )
    }

    /// Alle vier Felder des Spiegels kommen in der Form an - und nur sie. Gerechnet wird danach
    /// mit der Funktion der Engine selbst.
    #[test]
    fn mcp_auge_crossfader_form_kommt_vollstaendig_aus_dem_spiegel() {
        let mut geprueft = 0u32;
        for (wort, kurve) in [
            ("mix", Kurve::Mix),
            ("club", Kurve::Club),
            ("cut", Kurve::Cut),
        ] {
            for wert in [
                None,
                Some(0.0f32),
                Some(0.25),
                Some(0.5),
                Some(0.9),
                Some(1.0),
            ] {
                for cut_in in [[0.0f32, 0.0], [0.25, 0.0], [0.1, 0.3], [0.5, 0.5]] {
                    for hamster in [false, true] {
                        let spiegel = json!({
                            "kurve": wort, "kurveWert": wert, "cutIn": cut_in, "hamster": hamster
                        });
                        let hier = form_aus_spiegel(&spiegel).expect("Form");
                        let dort = Form {
                            kurve,
                            wert,
                            cut_in,
                            hamster,
                        };
                        assert_eq!(hier, dort, "{spiegel}");
                        // Und das Bild, das die Engine zeichnet, bestätigt die Rechnung.
                        let bild = bild_der_engine(dort);
                        assert!(formel_passt(hier, bild.as_array().expect("Liste")));
                        geprueft += 1;
                    }
                }
            }
        }
        assert_eq!(geprueft, 3 * 6 * 4 * 2);
        assert_eq!(gains_form(f32::NAN, raste("mix")), (1.0, 1.0));
        // Ein Wort, das der Adapter nicht kennt, ist keine Form.
        assert_eq!(form_aus_spiegel(&json!({ "kurve": "neu" })), None);
        assert_eq!(form_aus_spiegel(&json!({ "crossfader": 0.0 })), None);
    }

    #[test]
    fn mcp_auge_erkennt_die_kurve_einer_aelteren_engine_wieder() {
        let cut = raste("cut");
        let mut bild = bild_der_engine(cut);
        bild[16] = json!([0.707_108_9, 0.707_104_7]);
        assert!(formel_passt(cut, bild.as_array().expect("Liste")));
    }

    #[test]
    fn mcp_auge_crossfader_gains_an_festen_stellungen() {
        // Von Hand nachgerechnet: Mix links (1; 0), Mitte (1; 1), rechts (0; 1); Club
        // Mitte (0,707; 0,707); Hamster links (0; 1).
        assert_eq!(gains_form(-1.0, raste("mix")), (1.0, 0.0));
        assert_eq!(gains_form(0.0, raste("mix")), (1.0, 1.0));
        assert_eq!(gains_form(1.0, raste("mix")), (0.0, 1.0));
        assert_eq!(gains_form(0.5, raste("mix")), (0.5, 1.0));
        // Konstante Leistung: In der Mitte trägt jede Seite 1/Wurzel 2.
        let halb = std::f32::consts::FRAC_1_SQRT_2;
        let (a, b) = gains_form(0.0, raste("club"));
        assert!(
            (a - halb).abs() < 1e-4 && (b - halb).abs() < 1e-4,
            "{a} {b}"
        );
        let hamster = Form {
            hamster: true,
            ..raste("mix")
        };
        assert_eq!(gains_form(-1.0, hamster), (0.0, 1.0));
        // Kurve cut, Crossfader bei +0,03. Vom Rest des Wegs (0,97) bleibt hoch 1000
        // nichts übrig (6·10⁻¹⁴): Seite A ist stumm.
        assert_eq!(gains_form(0.03, raste("cut")), (0.0, 1.0));
        assert_eq!(gains_form(-0.03, raste("cut")), (1.0, 0.0));
        let (a, b) = gains_form(0.0, raste("cut"));
        assert!(
            (a - halb).abs() < 1e-6 && (b - halb).abs() < 1e-6,
            "{a} {b}"
        );
        // Dicht an der Mitte tragen noch beide bei: Die Flanke ist steil, nicht null breit.
        let (a, b) = gains_form(0.0003, raste("cut"));
        assert!(a > 0.3 && a < b, "{a} {b}");

        // Über den Spiegel, wie das Werkzeug ihn liest: Mit der Form rechnet der
        // Adapter die Formel - und Seite A ist bei +0,03 stumm.
        let cut = raste("cut");
        let mut m = json!({
            "kurve": "cut", "kurveWert": null, "cutIn": [0.0, 0.0], "hamster": false,
            "kurveBild": bild_der_engine(cut), "crossfader": 0.03
        });
        assert_eq!(crossfader_gains(&m), Some((0.0, 1.0, Gainquelle::Formel)));
        let nur_bild = json!({ "kurveBild": bild_der_engine(cut), "crossfader": 0.03 });
        let (a, _, quelle) = crossfader_gains(&nur_bild).expect("Bild");
        assert_eq!(quelle, Gainquelle::Bild);
        assert!(
            (a - 0.3677).abs() < 1e-3,
            "die Rechnung nur aus dem Bild: {a}"
        );
        // Kontrolle: Passt die Formel nicht zu dem, was die Engine zeichnet, traut der
        // Adapter dem Bild und sagt es.
        m["kurveBild"][20][0] = json!(0.9);
        assert!(!formel_passt(
            cut,
            m["kurveBild"].as_array().expect("Liste")
        ));
        assert_eq!(crossfader_gains(&m).expect("Bild").2, Gainquelle::Bild);
        // Ohne Bild (ein älterer Spiegel) gilt die Form allein.
        let ohne_bild = json!({ "kurve": "mix", "crossfader": -1.0 });
        assert_eq!(
            crossfader_gains(&ohne_bild),
            Some((1.0, 0.0, Gainquelle::Formel))
        );
        // Das Bild der Testhilfe ist das der Engine.
        assert!(formel_passt(
            raste("mix"),
            kurve_mix().as_array().expect("Liste")
        ));
        // Jenseits der Reise wird geklemmt; ohne Form und ohne Bild wird nichts behauptet.
        let weit = json!({ "kurve": "mix", "crossfader": 7.0 });
        assert_eq!(
            crossfader_gains(&weit),
            Some((0.0, 1.0, Gainquelle::Formel))
        );
        assert_eq!(crossfader_gains(&json!({ "crossfader": 0.0 })), None);
        assert_eq!(
            crossfader_gains(&json!({ "kurveBild": [[1.0, 1.0]], "crossfader": 0.0 })),
            None
        );
    }

    #[test]
    fn mcp_auge_ein_deck_hinter_der_steilen_kurve_ist_nicht_in_der_summe() {
        // Beide Decks spielen, Kurve cut, Crossfader bei +0,03 - eine Haaresbreite
        // rechts der Mitte. Deck a (Seite A) ist stumm, Deck b voll da.
        let mut bild = zwei_spielen();
        let cut = raste("cut");
        if let Some(m) = bild.mischung.as_mut() {
            m["kurve"] = json!("cut");
            m["kurveBild"] = bild_der_engine(cut);
            m["crossfader"] = json!(0.03);
        }
        let k = klang_bild(&bild);
        assert_eq!(k["decks"][0]["inSumme"], false, "{k}");
        assert!(k["decks"][0]["anteilDb"].is_null());
        assert_eq!(k["decks"][1]["inSumme"], true);
        assert_eq!(k["decks"][1]["anteilDb"], -6.0);
        assert!(spielt_ungehoert(&bild, 0) && !spielt_ungehoert(&bild, 1));
        // Die Antwort sagt, woraus gerechnet ist - und dass es eine Näherung bleibt.
        let satz = k["summeIstNaeherung"].as_str().expect("Satz");
        assert!(satz.contains("Formel der Engine"), "{satz}");
        assert!(satz.contains("ohne Effekte"), "{satz}");
        if let Some(m) = bild.mischung.as_mut().and_then(Value::as_object_mut) {
            m.remove("kurve");
        }
        let k = klang_bild(&bild);
        assert_eq!(k["decks"][0]["inSumme"], true, "{k}");
        assert_eq!(k["decks"][0]["anteilDb"], -14.7, "0,5 mal 0,37");
        let satz = k["summeIstNaeherung"].as_str().expect("Satz");
        assert!(satz.contains("interpoliert"), "{satz}");
    }

    #[test]
    fn mcp_auge_crossfader_ganz_links_nimmt_das_rechte_deck_aus_der_summe() {
        let mut bild = zwei_spielen();
        // Mitte: beide in der Summe, mit ihrem Kanalpegel (-6 dB).
        let k = klang_bild(&bild);
        for i in 0..2 {
            assert_eq!(k["decks"][i]["inSumme"], true, "{k}");
            assert_eq!(k["decks"][i]["anteilDb"], -6.0);
        }
        assert!(!spielt_ungehoert(&bild, 0) && !spielt_ungehoert(&bild, 1));
        // Ganz links: Deck b (Seite B) trägt nichts bei, Deck a alles.
        crossfader(&mut bild, -1.0);
        let k = klang_bild(&bild);
        assert_eq!(k["decks"][0]["inSumme"], true);
        assert_eq!(k["decks"][1]["inSumme"], false, "{k}");
        assert!(
            k["decks"][1]["anteilDb"].is_null(),
            "null heisst Stille: {k}"
        );
        // Sein Kanalpegel steht trotzdem da: Im Kanal liegt Signal an.
        assert_eq!(k["decks"][1]["spitzeDb"], -6.0);
        assert!(spielt_ungehoert(&bild, 1) && !spielt_ungehoert(&bild, 0));
        // Die Übersicht sagt es mit einem Kennzeichen - nur bei diesem Deck.
        let alles = zustandsbild(&bild, Bereich::Alles);
        assert_eq!(alles["decks"][1]["nichtInSumme"], true, "{alles}");
        assert!(alles["decks"][0].get("nichtInSumme").is_none(), "{alles}");
        // Ganz rechts ist es umgekehrt.
        crossfader(&mut bild, 1.0);
        let k = klang_bild(&bild);
        assert_eq!(k["decks"][0]["inSumme"], false);
        assert_eq!(k["decks"][1]["inSumme"], true);
        // Ein Kanal, der am Crossfader vorbeigeht (durch), bleibt in der Summe.
        if let Some(m) = bild.mischung.as_mut() {
            m["xfadeSeite"][0] = json!("durch");
        }
        assert_eq!(klang_bild(&bild)["decks"][0]["inSumme"], true);
        // Halb überblendet: Der Anteil ist der Kanalpegel mal dem Gain der Seite.
        crossfader(&mut bild, 0.5);
        if let Some(m) = bild.mischung.as_mut() {
            m["xfadeSeite"][0] = json!("a");
        }
        assert_eq!(
            klang_bild(&bild)["decks"][0]["anteilDb"],
            -12.0,
            "0,5 mal 0,5 sind -12 dB"
        );
    }

    #[test]
    fn mcp_auge_fader_zu_ist_nicht_in_der_summe_und_ohne_kurvenbild_wird_nichts_behauptet() {
        let mut bild = zwei_spielen();
        // Der Kanalfader von Deck a ist zu: hinter dem Fader nichts, davor Signal.
        bild.status["decks"][0]["pegel"]["spitze"] = json!(0.0);
        let k = klang_bild(&bild);
        assert_eq!(k["decks"][0]["inSumme"], false, "{k}");
        assert_eq!(k["decks"][0]["vorFaderDb"], -6.0);
        assert!(spielt_ungehoert(&bild, 0));
        // Ein Deck, das steht, ist nicht "ungehört": Es spielt ja nicht.
        bild.status["decks"][0]["laeuft"] = json!(false);
        assert!(!spielt_ungehoert(&bild, 0));
        // Ohne Kurvenbild rechnet die Form allein - das Bild ist nur die Kontrolle.
        let mut ohne = zwei_spielen();
        if let Some(m) = ohne.mischung.as_mut().and_then(Value::as_object_mut) {
            m.remove("kurveBild");
        }
        assert_eq!(klang_bild(&ohne)["decks"][0]["inSumme"], true);
        // Ohne Form und ohne Bild (ein Spiegel, der beides nicht kennt) fehlen
        // inSumme und anteilDb: Dann wird nichts behauptet.
        if let Some(m) = ohne.mischung.as_mut().and_then(Value::as_object_mut) {
            m.remove("kurve");
        }
        let k = klang_bild(&ohne);
        assert!(k["decks"][0].get("inSumme").is_none(), "{k}");
        assert!(!spielt_ungehoert(&ohne, 0));
        assert!(
            zustandsbild(&ohne, Bereich::Alles)["decks"][0]
                .get("nichtInSumme")
                .is_none()
        );
    }

    #[test]
    fn mcp_auge_klang_nennt_master_kette_true_peak_limiter_und_stereo() {
        let mut bild = zwei_spielen();
        bild.status["master"] = json!({ "spitze": 0.5, "rms": 0.25, "gehalten": 1.0 });
        bild.status["audio"]["masterVorPeak"] = json!(1.0);
        bild.status["audio"]["masterNachPeak"] = json!(0.5);
        bild.status["audio"]["limiterReduktionDb"] = json!(6.04);
        bild.status["audio"]["masterModus"] = json!("transparent");
        bild.status["audio"]["masterAusgang"] = json!({
            "samplePeak": { "block": [0.4, 0.5], "gehalten": [0.9, 1.0] },
            "truePeak4x": { "block": [0.5, 0.25], "gehalten": [1.0, 0.5] }
        });
        bild.status["audio"]["stereo"] = json!({
            "spitzeLinks": 0.5, "spitzeRechts": 0.25, "rmsLinks": 0.25, "rmsRechts": 0.125,
            "korrelation": 0.876, "frames": 4800
        });
        let m = &klang_bild(&bild)["master"];
        assert_eq!(m["spitzeDb"], -6.0);
        assert_eq!(m["rmsDb"], -12.0);
        assert_eq!(m["gehaltenDb"], 0.0);
        assert_eq!(m["vorKetteDb"], 0.0);
        assert_eq!(m["nachKetteDb"], -6.0);
        assert_eq!(m["truePeakDb"], -6.0, "der lautere der beiden Kanäle");
        assert_eq!(m["truePeakGehaltenDb"], 0.0);
        assert_eq!(m["limiterSenktDb"], 6.0);
        assert_eq!(m["modus"], "transparent");
        assert_eq!(m["stereo"]["linksDb"], -6.0);
        assert_eq!(m["stereo"]["rechtsDb"], -12.0);
        assert_eq!(m["stereo"]["korrelation"], 0.88);
        // Kontrolle: Arbeitet der Limiter nicht, steht er nicht da; ohne Signal
        // gibt es keine Korrelation (null), und ein leeres Deck steht nicht in der Liste.
        let ruhe = klang_bild(&bild_mit(2));
        assert!(ruhe["master"].get("limiterSenktDb").is_none(), "{ruhe}");
        assert!(ruhe["master"]["spitzeDb"].is_null());
        assert_eq!(ruhe["decks"], json!([]));
        bild.status["audio"]["stereo"]["korrelation"] = Value::Null;
        assert!(klang_bild(&bild)["master"]["stereo"]["korrelation"].is_null());
    }

    #[test]
    fn mcp_auge_wo_nennt_geraet_wege_und_latenzen() {
        let mut bild = bild_mit(2);
        bild.status["audio"] = json!({
            "abtastrate": 48000, "kanaele": 4, "periodeMs": 10.0, "ausgabelatenzMs": 30.12,
            "limiterLatenzMs": 1.5, "last": 0.01
        });
        bild.status["cue"] = json!({ "pegel": { "spitze": 0.5 }, "unterlauf": 0 });
        bild.status["mic"] = json!({
            "aktiv": true, "geraet": "Mikrofon (USB)", "rate": 44100, "kanaele": 1,
            "pegel": { "spitze": 0.25 }, "latenzMs": 30.06, "mithoerenAnlage": false,
            "mithoerenKopfhoerer": true
        });
        bild.einstellungen = Some(json!({
            "aktiv": "Lautsprecher (Interface)", "wunschErfuellt": true,
            "cueWeg": "kanal34", "cueAktiv": "Lautsprecher (Interface)", "cueLatenzMs": 30.1,
            "boothWeg": "aus", "boothLatenzMs": 0.0
        }));
        if let Some(m) = bild.mischung.as_mut() {
            m["pfl"][1] = json!(true);
        }
        let w = wo_bild(&bild);
        assert_eq!(w["ausgang"]["geraet"], "Lautsprecher (Interface)");
        assert_eq!(w["ausgang"]["abtastrate"], 48000);
        assert_eq!(w["ausgang"]["kanaele"], 4);
        assert_eq!(w["ausgang"]["latenzMs"], 30.1);
        assert_eq!(w["ausgang"]["vorlaufMs"], 1.5);
        assert_eq!(w["ausgang"]["stumm"], true, "die Probe ist stumm");
        assert!(w["ausgang"].get("gewuenscht").is_none());
        assert_eq!(w["kopfhoerer"]["weg"], "kanal34");
        assert_eq!(w["kopfhoerer"]["hoertVor"], json!(["b"]));
        assert_eq!(w["kopfhoerer"]["pegelDb"], -6.0);
        assert_eq!(w["booth"], json!({ "weg": "aus" }));
        assert_eq!(w["mikrofon"]["geraet"], "Mikrofon (USB)");
        assert_eq!(w["mikrofon"]["mithoeren"], json!(["kopfhoerer"]));
        assert_eq!(w["mikrofon"]["pegelDb"], -12.0);
        bild.einstellungen.as_mut().expect("da")["wunschErfuellt"] = json!(false);
        bild.einstellungen.as_mut().expect("da")["gewuenscht"] = json!("Anlage");
        assert_eq!(wo_bild(&bild)["ausgang"]["gewuenscht"], "Anlage");
        // Ohne `einstellungen` sagt der Abschnitt, dass er die Geräte nicht kennt.
        let ohne = wo_bild(&bild_mit(2));
        assert_eq!(ohne["geraeteUnbekannt"], true);
        assert_eq!(ohne["kopfhoerer"]["weg"], "unbekannt");
        assert_eq!(ohne["mikrofon"], json!({ "aktiv": false }));
    }

    #[test]
    fn mcp_auge_tracks_nennt_tonart_tempo_raster_und_warnungen() {
        let mut bild = bild_mit(3);
        lade_deck(&mut bild, 0, "sauber.wav", true);
        bild.status["decks"][0]["effektiveBpm"] = json!(130.56);
        lade_deck(&mut bild, 1, "wacklig.wav", false);
        bild.tracks[1] = Some(json!({
            "name": "wacklig.wav", "dauerS": 100.0,
            "analyse": {
                "bpm": 87.04, "staerke": 0.05, "beatsPerBar": 3, "nichtKonstant": true,
                "oktavVerdacht": true, "tonart": null
            },
            "analyseFensterS": 90, "dekodierHinweis": "Ein Paket war beschädigt."
        }));
        let t = tracks_bild(&bild);
        let liste = t.as_array().expect("Liste");
        assert_eq!(liste.len(), 2, "das leere Deck c steht nicht da: {t}");
        assert_eq!(liste[0]["deck"], "a");
        assert_eq!(liste[0]["tonart"], "8A");
        assert_eq!(liste[0]["tonartName"], "Am");
        assert_eq!(liste[0]["bpm"], 128.0);
        assert_eq!(liste[0]["klingtBpm"], 130.6);
        assert_eq!(liste[0]["bpmSicher"], true);
        assert_eq!(liste[0]["rasterGuete"], 0.5);
        assert!(liste[0].get("warnungen").is_none(), "{}", liste[0]);
        assert_eq!(liste[1]["bpmSicher"], false);
        assert!(liste[1]["tonart"].is_null());
        assert_eq!(liste[1]["beatsJeTakt"], 3);
        let warnungen = liste[1]["warnungen"].as_array().expect("Warnungen");
        assert_eq!(
            warnungen.len(),
            4,
            "unsicher, schwankt, Oktavverdacht, der Hinweis des Decoders: {warnungen:?}"
        );
        // Das Analysefenster steht daneben, als Angabe - nicht unter den Warnungen.
        assert_eq!(liste[1]["analyseFensterS"], 90);
        assert!(liste[0].get("analyseFensterS").is_none(), "{}", liste[0]);
        assert!(track_warnt(&bild, 1) && !track_warnt(&bild, 0));
        // Die Übersicht trägt dafür nur ein Kennzeichen - am Deck, das warnt.
        let alles = zustandsbild(&bild, Bereich::Alles);
        assert_eq!(alles["decks"][1]["analyseWarnt"], true);
        assert!(alles["decks"][0].get("analyseWarnt").is_none());
        // Ein gewöhnlicher TITEL von vier Minuten.
        lade_deck(&mut bild, 2, "gewoehnlich.wav", true);
        bild.tracks[2].as_mut().expect("Track")["analyseFensterS"] = json!(90);
        assert!(!track_warnt(&bild, 2));
        let alles = zustandsbild(&bild, Bereich::Alles);
        assert!(
            alles["decks"][2].get("analyseWarnt").is_none(),
            "{}",
            alles["decks"][2]
        );
        let t = tracks_bild(&bild);
        assert_eq!(t[2]["analyseFensterS"], 90, "die Angabe steht im Detail");
        assert!(t[2].get("warnungen").is_none(), "{}", t[2]);
        // Kontrolle: Derselbe Titel mit einem schwankenden Tempo warnt.
        bild.tracks[2].as_mut().expect("Track")["analyse"]["nichtKonstant"] = json!(true);
        assert!(track_warnt(&bild, 2));
        assert_eq!(
            zustandsbild(&bild, Bereich::Alles)["decks"][2]["analyseWarnt"],
            true
        );
        bild.tracks[2] = None;
        bild.status["decks"][2]["hatTrack"] = json!(false);
        // Fehlen die Trackangaben (nach einem Abriss), steht das da.
        bild.tracks[0] = None;
        assert_eq!(tracks_bild(&bild)[0]["angaben"], "unbekannt");
    }

    #[test]
    fn mcp_auge_gesundheit_nennt_nur_auffaelliges() {
        // Ruhe: im Detail `ok`, in der Übersicht gar nichts.
        let ruhe = bild_mit(2);
        assert_eq!(
            gesundheit_bild(&ruhe),
            json!({ "ok": true, "dspLast": 0.01 })
        );
        assert_eq!(gesundheit_akut(&ruhe), None);
        assert!(
            zustandsbild(&ruhe, Bereich::Alles)
                .get("gesundheit")
                .is_none()
        );
        // Zähler aus der Vergangenheit: im Detail, nicht in der Übersicht.
        let mut alt = bild_mit(2);
        alt.status["audio"]["takt"] = json!({ "luecken2": 3, "deadlineUeberschreitungen": 1 });
        alt.status["audio"]["verworfeneBefehle"] = json!(2);
        alt.status["audio"]["fehlerZaehler"] = json!(1);
        alt.status["audio"]["letzterFehler"] = json!("Das Gerät hat sich umgebaut.");
        alt.status["decks"][1]["streamAbbrueche"] = json!(1);
        let g = gesundheit_bild(&alt);
        assert_eq!(g["ok"], false);
        assert_eq!(
            g["zaehlerSeitStart"],
            json!({
                "aussetzer": 3, "deadlineUeberschreitungen": 1, "verworfeneBefehle": 2,
                "geraetefehler": 1, "streamAbbrueche": { "b": 1 }
            })
        );
        assert_eq!(g["letzterFehler"], "Das Gerät hat sich umgebaut.");
        assert_eq!(gesundheit_akut(&alt), None, "das ist vorbei");
        let mut akut = bild_mit(2);
        akut.status["audio"]["neuaufbau"] =
            json!({ "laeuft": true, "versuche": 2, "letzterGrund": "Gerät weg", "seitMs": 900 });
        akut.status["audio"]["last"] = json!(0.93);
        akut.status["audio"]["aufnahmeFehler"] = json!("Die Platte ist voll.");
        akut.status["decks"][0]["wartetAufQuelle"] = json!(true);
        let a = gesundheit_akut(&akut).expect("auffällig");
        assert_eq!(
            a["neuaufbau"],
            json!({ "versuche": 2, "grund": "Gerät weg" })
        );
        assert_eq!(a["dspLast"], 0.93);
        assert_eq!(a["wartetAufMaterial"], json!(["a"]));
        assert_eq!(a["aufnahmeFehler"], "Die Platte ist voll.");
        assert_eq!(
            zustandsbild(&akut, Bereich::Alles)["gesundheit"],
            a,
            "die Übersicht trägt genau das Akute"
        );
        assert_eq!(gesundheit_bild(&akut)["ok"], false);

        // Die Absagen der Wege. Das Mikrofon nennt seine im Statusbericht selbst
        // (`MikroStatus.fehler` und `mithoerenFehler`), Kopfhörer und Booth in der
        // letzten Antwort `einstellungen` - beides steht in der Übersicht.
        let mut wege = bild_mit(2);
        wege.status["mic"] = json!({
            "aktiv": false, "rate": 0, "kanaele": 0,
            "fehler": "Das Mikrofon „USB“ ist nicht mehr da.",
            "mithoerenFehler": "Der Eingang läuft mit 44100 Hz, die Ausgabe mit 48000 Hz."
        });
        wege.einstellungen = Some(json!({
            "aktiv": "Lautsprecher", "cueWeg": "aus", "boothWeg": "aus",
            "cueFehler": "Der Kopfhörer-Ausgang liess sich nicht öffnen.",
            "boothFehler": "Das Booth-Gerät hat nur zwei Kanäle."
        }));
        let a = gesundheit_akut(&wege).expect("auffällig");
        assert_eq!(a["mikrofonFehler"], "Das Mikrofon „USB“ ist nicht mehr da.");
        assert!(
            a["mithoerenFehler"]
                .as_str()
                .is_some_and(|s| s.contains("44100"))
        );
        assert_eq!(
            a["kopfhoererFehler"],
            "Der Kopfhörer-Ausgang liess sich nicht öffnen."
        );
        assert_eq!(a["boothFehler"], "Das Booth-Gerät hat nur zwei Kanäle.");
        let alles = zustandsbild(&wege, Bereich::Alles);
        assert_eq!(
            alles["gesundheit"], a,
            "auch Kopfhörer und Booth stehen in der Übersicht"
        );
        assert_eq!(gesundheit_bild(&wege)["ok"], false);
        // Kontrolle: Ohne die Sätze steht nichts da - auch nicht, wenn die
        // Einstellungen da sind.
        wege.status["mic"] = json!({ "aktiv": false });
        wege.einstellungen = Some(json!({ "aktiv": "Lautsprecher", "cueWeg": "aus" }));
        assert_eq!(gesundheit_akut(&wege), None);
    }

    #[test]
    fn mcp_health_shows_machine_profile_without_alarm() {
        let mut snapshot = bild_mit(2);
        let profile = json!({
            "logischeThreads": 12, "arbeitsspeicherBytes": 17_179_869_184u64,
            "cpuEinheiten": 6, "analyseLaufend": 2, "exportLaufend": 2
        });
        snapshot.status["wellen"] = json!({ "leistungsprofil": profile });
        let health = gesundheit_bild(&snapshot);
        assert_eq!(health["leistungsprofil"], profile);
        assert_eq!(health["ok"], true);
        assert_eq!(gesundheit_akut(&snapshot), None);
        snapshot.status["wellen"]["leistungsprofil"] = Value::Null;
        assert!(gesundheit_bild(&snapshot).get("leistungsprofil").is_none());
    }

    #[test]
    fn mcp_auge_schnitt_zeigt_kopf_laenge_schleife_und_pegelfahrten() {
        let leer = bild_mit(2);
        assert_eq!(schnitt_bild(&leer), json!({ "geladen": false }));
        assert!(zustandsbild(&leer, Bereich::Alles).get("schnitt").is_none());
        let mut bild = bild_mit(2);
        bild.status["schnitt"] = json!({
            "laeuft": true, "frame": 96000, "takt": 1.2345, "frames": 960000, "unterlauf": 0,
            "epoche": 3, "loop": { "von": 4.0, "bis": 8.0 },
            "spuren": [{ "spur": 0, "wert": 0.5, "soll": 0.2, "schreiber": "fahrt" }]
        });
        let s = schnitt_bild(&bild);
        assert_eq!(
            s,
            json!({
                "geladen": true, "laeuft": true, "takt": 1.23, "positionS": 2.0, "laengeS": 20.0,
                "schleifeTakte": [4.0, 8.0],
                "pegelfahrten": [{ "spur": 1, "pegel": 0.5, "schreiber": "fahrt" }]
            })
        );
        // Läuft die Fläche, steht sie auch in der Übersicht; steht sie, nicht.
        assert_eq!(zustandsbild(&bild, Bereich::Alles)["schnitt"], s);
        bild.status["schnitt"]["laeuft"] = json!(false);
        assert!(zustandsbild(&bild, Bereich::Alles).get("schnitt").is_none());
        assert_eq!(
            zustandsbild(&bild, Bereich::Schnitt)["schnitt"]["laeuft"],
            false
        );
        bild.status["schnitt"]["unterlauf"] = json!(4);
        assert_eq!(schnitt_bild(&bild)["unterlauf"], 4);
    }

    #[test]
    fn mcp_auge_studio_zeigt_die_zeitlinie_die_der_alte_takt_verschweigt() {
        let mut bild = bild_mit(2);
        assert!(!studio_belegt(&bild));
        assert!(zustandsbild(&bild, Bereich::Alles).get("studio").is_none());
        bild.zeitlinien = vec![
            json!({
                "type": "seqZeitlinie", "adresse": 255, "aktiv": true, "spielend": true,
                "projekt": "Beat 1", "muster": "p1", "quelle": "globalSequencer", "spuren": 4,
                "ereignisse": 32, "revision": "3f2a", "transportRevision": 5, "sessionId": 3
            }),
            json!({ "type": "seqZeitlinie", "adresse": 1, "aktiv": false, "quelle": "aus" }),
        ];
        bild.status["seqPositionen"] = json!([
            { "adresse": 255, "position": { "tick": 480, "subTick": 17 }, "umlauf": 3 },
            { "adresse": 4, "position": { "tick": 0, "subTick": 0 }, "umlauf": 0 }
        ]);
        bild.status["decks"][1]["inhalt"] = json!("sequenzer");
        bild.status["decks"][1]["sequenzer"] = json!({ "laeuft": true, "bpm": 126.04, "platz": 2 });
        let s = studio_bild(&bild);
        let z = s["zeitlinien"].as_array().expect("Liste");
        assert_eq!(z.len(), 2, "die freigegebene Adresse b steht nicht da: {s}");
        assert_eq!(z[0]["adresse"], "global");
        assert_eq!(z[0]["projekt"], "Beat 1");
        assert_eq!(z[0]["muster"], "p1");
        assert_eq!(z[0]["laeuft"], true);
        assert_eq!(z[0]["tick"], 480);
        assert_eq!(z[0]["umlauf"], 3);
        assert_eq!(z[0]["spuren"], 4);
        // Ein Kopf ohne Quittung (Adresse 4 = Deck e) läuft trotzdem.
        assert_eq!(z[1]["adresse"], "e");
        assert_eq!(z[1]["laeuft"], true);
        assert!(z[1]["projekt"].is_null());
        assert_eq!(
            s["deckSequenzer"],
            json!([{ "deck": "b", "laeuft": true, "bpm": 126.0, "platz": 3, "inhalt": "sequenzer" }])
        );
        // Die Übersicht: der Abschnitt steht da, und der alte Sequenzer-Abschnitt
        // sagt, dass das Studio läuft.
        let alles = zustandsbild(&bild, Bereich::Alles);
        assert_eq!(alles["studio"], s);
        assert_eq!(alles["sequenzer"]["laeuft"], false, "der alte Takt steht");
        assert_eq!(alles["sequenzer"]["studioLaeuft"], true);
        // Hält er an: Der Kopf fehlt, die Bindung bleibt.
        bild.status["seqPositionen"] = json!([]);
        let s = studio_bild(&bild);
        assert_eq!(s["zeitlinien"][0]["laeuft"], false);
        assert!(s["zeitlinien"][0].get("tick").is_none());
        assert!(
            zustandsbild(&bild, Bereich::Alles)["sequenzer"]
                .get("studioLaeuft")
                .is_none()
        );
    }

    #[test]
    fn mcp_auge_die_abschnitte_bleiben_klein_auch_bei_sechzehn_decks() {
        let mut bild = bild_mit(16);
        for i in 0..16 {
            lade_deck(
                &mut bild,
                i,
                "Ein sehr langer Tracktitel, der auf 40 Zeichen gekuerzt werden muss.wav",
                true,
            );
            bild.status["decks"][i]["pegel"] = json!({
                "spitze": 0.123456, "rms": 0.0456, "gehalten": 0.98765,
                "vorFader": { "spitze": 0.23456, "rms": 0.0567, "gehalten": 0.99 }
            });
            bild.status["decks"][i]["effektiveBpm"] = json!(174.0123);
        }
        if let Some(m) = bild.mischung.as_mut() {
            m["kurveBild"] = kurve_mix();
        }
        for (bereich, grenze) in [
            (Bereich::Klang, 4_500),
            (Bereich::Tracks, 4_500),
            (Bereich::Wo, 1_000),
            (Bereich::Gesundheit, 600),
            (Bereich::Schnitt, 600),
            (Bereich::Studio, 600),
        ] {
            let text = serde_json::to_string(&zustandsbild(&bild, bereich)).expect("JSON");
            let zeichen = text.chars().count();
            assert!(zeichen < grenze, "{bereich:?}: {zeichen} Zeichen");
            eprintln!("zustand {bereich:?}: {zeichen} Zeichen");
        }
    }
}
