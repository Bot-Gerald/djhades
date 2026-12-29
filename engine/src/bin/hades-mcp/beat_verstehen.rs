//! `beat_verstehen` (Recht `lesen`): ein Beat so beschrieben, dass ein Modell ihn
//! erklären kann.
//!
//! `sequenzer_lesen` zeigt das Muster als Zeilen. Dieses Werkzeug sagt dazu, was
//! ein Produzent an ihm hört: wo jede Stimme schlägt und wo sie betont, welche
//! Figur das ist (Vier auf den Boden, Backbeat, Offbeat), wie dicht jedes
//! Viertel ist, Swing, Humanize und Rampe, was die Kette tut, welche Stimme ein
//! Sample trägt - und wo der Kopf gerade steht (`sequenzer.schritt`, `klingt`,
//! `glied`, `durchlauf`; bei einer kanonischen Zeitlinie `status.seqPositionen`).
//!
//! Zwei Nebenbereiche, die zum Verstehen gehören: `ablage` nennt die gesicherten
//! Muster (`seqList`), `aufnahmen` die Dateien im Aufnahmeordner der Engine
//! (`GET /aufnahmen`) - das Material, das `beat_sample` auf Stimmen legt.
//!
//! Wie überall: Ein Kennzeichen steht nur, wenn es wahr ist oder von der
//! Ausgangsstellung abweicht.

use serde_json::{Map, Value, json};

use crate::Dienst;
use crate::beat::{bit, schema_seq_deck};
use crate::sequenzer::{
    KETTE_MAX, PEGEL_MIN_DB, SCHRITTE, stand_aus, stimme_name, stimmen_anzahl, stimmen_pegel,
    stimmen_send, zeile_schreiben, ziel_wort,
};
use crate::ws::Bild;
use crate::zaehlung::{GLIED, PLATZ, SCHRITT};
use crate::zustand::{bereinige, runde};

/// Wie viele Namen oder Dateien eine Liste höchstens nennt.
const LISTE_MAX: usize = 30;
/// Ab dieser Stärke gilt ein Schlag als betont (wie `X` in der Zeile).
const AKZENT_AB: u8 = 120;
/// Ticks je Takt einer kanonischen Zeitlinie (960 je Viertel, vier Viertel; `projekt::zeit::PPQ`).
pub(crate) const TICKS_JE_TAKT: f64 = 3840.0;

pub fn schema_verstehen() -> Value {
    json!({
        "type": "object",
        "properties": {
            "bereich": {
                "type": "string",
                "enum": ["beat", "ablage"],
                "description": "beat (Vorgabe): der Beat an der Adresse. ablage: die Namen der \
                                gesicherten Muster."
            },
            "seqDeck": schema_seq_deck()
        }
    })
}

fn ganz(s: &Value, feld: &str) -> Option<u64> {
    s.get(feld).and_then(Value::as_u64)
}

fn zahl(s: &Value, pfad: &str) -> Option<f64> {
    s.pointer(pfad).and_then(Value::as_f64)
}

/// Die Figur einer Zeile, wenn sie eine der bekannten ist.
pub fn figur(an: &[bool; SCHRITTE]) -> Option<&'static str> {
    let gesetzt: Vec<usize> = (0..SCHRITTE).filter(|i| an[*i]).collect();
    match gesetzt.as_slice() {
        [0, 4, 8, 12] => Some("viertel (vier auf den Boden)"),
        [4, 12] => Some("backbeat (auf 2 und 4)"),
        [2, 6, 10, 14] => Some("offbeat (zwischen den Vierteln)"),
        [0, 2, 4, 6, 8, 10, 12, 14] => Some("achtel"),
        alle if alle.len() == SCHRITTE => Some("sechzehntel"),
        _ => None,
    }
}

/// Das Bild eines Beats für ein Modell. `adresse` ist `global` oder das Deck;
/// das Bild muss schon adressiert sein (`status.sequenzer` ist der gemeinte).
pub fn beat_bild(bild: &Bild, adresse: &str) -> Value {
    let Some(s) = bild.status.get("sequenzer").filter(|s| s.is_object()) else {
        return json!({ "vorhanden": false });
    };
    let anzahl = stimmen_anzahl(bild);
    let stand = stand_aus(s);
    let mut b = Map::new();
    if adresse != "global" {
        b.insert("seqDeck".into(), json!(adresse));
    }
    let laeuft = s.get("laeuft").and_then(Value::as_bool).unwrap_or(false);
    b.insert("laeuft".into(), json!(laeuft));
    let bpm = zahl(s, "/bpm").filter(|x| *x > 0.0);
    b.insert(
        "bpm".into(),
        bpm.map_or(Value::Null, |x| json!(runde(x, 1))),
    );
    if let Some(bpm) = bpm {
        // Ein Takt sind vier Viertel: 240 / bpm Sekunden.
        b.insert("taktS".into(), json!(runde(240.0 / bpm, 3)));
    }
    b.insert("platz".into(), PLATZ.nummer_wert(ganz(s, "platz")));
    b.insert("ziel".into(), json!(ziel_wort(bild)));

    // Wo der Kopf steht - nur solange er läuft.
    if laeuft {
        let mut kopf = Map::new();
        if let Some(schritt) = ganz(s, "schritt").and_then(|n| usize::try_from(n).ok()) {
            kopf.insert("schritt".into(), json!(SCHRITT.nummer(schritt % SCHRITTE)));
        }
        kopf.insert("platz".into(), PLATZ.nummer_wert(ganz(s, "klingt")));
        if ganz(s, "kettenLaenge").unwrap_or(0) > 0 {
            kopf.insert("glied".into(), GLIED.nummer_wert(ganz(s, "glied")));
            kopf.insert(
                "durchlauf".into(),
                json!(ganz(s, "durchlauf").map(|d| d + 1)),
            );
        }
        b.insert("kopf".into(), Value::Object(kopf));
    }
    // Die kanonische Zeitlinie dieser Adresse, wenn eine läuft (0 ist global,
    // 1 bis 16 sind die Decks a bis p - `Seqadresse::index`).
    let nummer = crate::ws::deck_index(adresse).map_or(0, |i| i as u64 + 1);
    if let Some(position) = bild
        .status
        .get("seqPositionen")
        .and_then(Value::as_array)
        .and_then(|liste| {
            liste
                .iter()
                .find(|p| p.get("adresse").and_then(Value::as_u64) == Some(nummer))
        })
        && let Some(tick) = zahl(position, "/position/tick")
    {
        b.insert(
            "zeitlinie".into(),
            json!({
                "tick": tick,
                "takt": (tick / TICKS_JE_TAKT).floor() + 1.0,
                "umlauf": position.get("umlauf").cloned().unwrap_or(Value::Null),
            }),
        );
    }

    // Das Gefühl: Swing, Humanize, Rampe - nur, wo es von der Vorgabe abweicht.
    if let Some(swing) = zahl(s, "/swing").filter(|x| (*x - 0.5).abs() > 0.004) {
        b.insert(
            "swing".into(),
            json!({ "anteil": runde(swing, 3), "prozent": runde((2.0 * swing - 1.0) * 100.0, 0) }),
        );
    }
    let (h_ms, h_vel) = (
        zahl(s, "/humanizeMs").unwrap_or(0.0),
        zahl(s, "/humanizeVelocity").unwrap_or(0.0),
    );
    if h_ms > 0.004 || h_vel > 0.004 {
        b.insert(
            "humanize".into(),
            json!({ "ms": runde(h_ms, 1), "velocity": runde(h_vel, 2) }),
        );
    }
    if s.pointer("/automation/an").and_then(Value::as_bool) == Some(true) {
        let a = &s["automation"];
        b.insert(
            "rampe".into(),
            json!({
                "ziel": a["ziel"],
                "von": zahl(a, "/von").map(|x| runde(x, 2)),
                "bis": zahl(a, "/bis").map(|x| runde(x, 2)),
                "abSchritt": ganz(a, "start").map(|n| n + 1),
                "laenge": a["laenge"],
            }),
        );
    }
    if let Some(db) = bild
        .mischung
        .as_ref()
        .and_then(|m| zahl(m, "/seqGainDb"))
        .filter(|db| db.abs() > 0.05 && adresse == "global")
    {
        b.insert("pegelDb".into(), json!(runde(db, 1)));
    }

    let clips = crate::beat::mask_word(s, "clips", None);
    let mut je_viertel = [0u32; 4];
    let mut irgendein_send = false;
    let mut stimmen = Vec::new();
    for i in 0..anzahl {
        let mut e = Map::new();
        e.insert("stimme".into(), json!(stimme_name(i)));
        if bit(clips, i) {
            let name = s
                .pointer(&format!("/clipNamen/{i}"))
                .and_then(Value::as_str)
                .unwrap_or("?");
            e.insert("sample".into(), json!(bereinige(name, 60)));
            if let Some(a) = s
                .pointer(&format!("/clipAusschnitte/{i}"))
                .filter(|a| a.is_object())
                && let Some(r) = zahl(a, "/abtastrate").filter(|r| *r > 0.0)
            {
                e.insert(
                    "ausschnitt".into(),
                    json!({
                        "abS": zahl(a, "/anfang").map(|f| runde(f / r, 3)),
                        "dauerS": zahl(a, "/laenge").map(|f| runde(f / r, 3)),
                    }),
                );
            }
            // Die Stimmung des Samples in Halbtönen - nur, wenn sie von der Originallage
            // abweicht.
            if let Some(t) =
                crate::beat_sample::clip_tonhoehe(bild, adresse, i).filter(|t| t.abs() > 0.001)
            {
                e.insert("tonhoehe".into(), json!(runde(t, 2)));
            }
        } else {
            let klang = s
                .pointer(&format!("/klaenge/{i}"))
                .and_then(Value::as_str)
                .unwrap_or("?");
            e.insert("klang".into(), json!(bereinige(klang, 20)));
            if let Some(preset) = s.pointer(&format!("/presets/{i}")).and_then(Value::as_str) {
                e.insert("preset".into(), json!(bereinige(preset, 40)));
            }
        }
        if let Some(db) = stimmen_pegel(bild, i) {
            if db <= PEGEL_MIN_DB + 0.05 {
                e.insert("stumm".into(), json!(true));
            } else if db.abs() > 0.05 {
                e.insert("pegelDb".into(), json!(runde(db, 1)));
            }
        }
        if let Some(send) = stimmen_send(bild, i).filter(|x| *x > 0.005) {
            irgendein_send = true;
            e.insert("send".into(), json!(runde(send, 2)));
        }
        if let Some(gruppe) = s
            .pointer(&format!("/choke/{i}"))
            .and_then(Value::as_u64)
            .filter(|g| *g > 0)
        {
            e.insert("choke".into(), json!(gruppe));
        }
        if let Some(stellung) =
            zahl(s, &format!("/kanalzug/seqStimmeFilter/{i}")).filter(|x| x.abs() > 0.004)
        {
            e.insert("filter".into(), json!(runde(stellung, 2)));
        }
        if let Some(eq) = s
            .pointer(&format!("/kanalzug/seqStimmeEq/{i}"))
            .and_then(Value::as_array)
            .filter(|b| {
                b.iter()
                    .any(|x| x.as_f64().is_some_and(|x| (x - 0.5).abs() > 0.004))
            })
        {
            e.insert("eq".into(), json!(eq));
        }
        if let Some(stand) = &stand
            && let (Some(an), Some(velocity)) = (stand.an.get(i), stand.velocity.get(i))
        {
            e.insert("zeile".into(), json!(zeile_schreiben(an, velocity)));
            let schritte: Vec<usize> = (0..SCHRITTE).filter(|k| an[*k]).collect();
            if !schritte.is_empty() {
                e.insert(
                    "schlaege".into(),
                    json!(
                        schritte
                            .iter()
                            .map(|k| SCHRITT.nummer(*k))
                            .collect::<Vec<_>>()
                    ),
                );
                for k in &schritte {
                    je_viertel[k / 4] += 1;
                }
                let betont: Vec<usize> = schritte
                    .iter()
                    .filter(|k| velocity[**k] >= AKZENT_AB)
                    .map(|k| SCHRITT.nummer(*k))
                    .collect();
                if !betont.is_empty() && betont.len() < schritte.len() {
                    e.insert("betont".into(), json!(betont));
                }
                if let Some(wort) = figur(an) {
                    e.insert("figur".into(), json!(wort));
                }
                // Die Tonhöhen, wenn sie nicht alle gleich sind (eine Melodie).
                if let Some(noten) = stand.noten.get(i) {
                    let hoehen: Vec<u8> = schritte.iter().map(|k| noten[*k]).collect();
                    if hoehen.windows(2).any(|w| w[0] != w[1]) {
                        e.insert("noten".into(), json!(hoehen));
                    }
                }
                // Ratschen: nur die Schritte, die mehr als einmal auslösen.
                let ratschen: Map<String, Value> = schritte
                    .iter()
                    .filter_map(|k| {
                        s.pointer(&format!("/ratchets/{i}/{k}"))
                            .and_then(Value::as_u64)
                            .filter(|n| *n > 1)
                            .map(|n| (SCHRITT.nummer(*k).to_string(), json!(n)))
                    })
                    .collect();
                if !ratschen.is_empty() {
                    e.insert("ratschen".into(), Value::Object(ratschen));
                }
            }
        }
        stimmen.push(Value::Object(e));
    }
    b.insert("stimmen".into(), Value::Array(stimmen));
    let gesamt: u32 = je_viertel.iter().sum();
    b.insert(
        "dichte".into(),
        json!({ "schlaege": gesamt, "jeViertel": je_viertel }),
    );
    if let Some(stand) = &stand
        && stand.gates.iter().any(|g| *g != 1)
    {
        b.insert("laengen".into(), json!(stand.gates));
    }
    if irgendein_send {
        let k = &s["kanalzug"];
        b.insert(
            "effektpaar".into(),
            json!({
                "art": k["seqFxTyp"],
                "beats": k["seqFxBeats"],
                "laenge": zahl(k, "/seqFxLaenge").map(|x| runde(x, 2)),
            }),
        );
    }

    // Alle acht Plätze: welche Stimmen in welchem Platz vorkommen.
    if let Some(plaetze) = s.get("belegungPlaetze").and_then(Value::as_array) {
        let belegt: Map<String, Value> = plaetze
            .iter()
            .enumerate()
            .filter_map(|(platz, _wort)| {
                let maske = crate::beat::mask_word(s, "belegungPlaetze", Some(platz))
                    .filter(|m| *m != 0)?;
                let namen: Vec<String> = (0..anzahl)
                    .filter(|i| bit(Some(maske), *i))
                    .map(stimme_name)
                    .collect();
                Some((PLATZ.nummer(platz).to_string(), json!(namen)))
            })
            .collect();
        if belegt.len() > 1 || ganz(s, "kettenLaenge").unwrap_or(0) > 0 {
            b.insert("plaetze".into(), Value::Object(belegt));
        }
    }

    // Die Kette: Paare [platz, wiederholungen] und wie viele Takte ein Umlauf hat.
    let ketten_laenge = ganz(s, "kettenLaenge")
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
        .min(KETTE_MAX);
    if ketten_laenge > 0 {
        let paare: Vec<(Option<u64>, u64)> = s
            .get("kette")
            .and_then(Value::as_array)
            .map(|liste| {
                liste
                    .iter()
                    .take(ketten_laenge)
                    .map(|p| {
                        (
                            p.get(0).and_then(Value::as_u64),
                            p.get(1).and_then(Value::as_u64).unwrap_or(0),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let takte: u64 = paare.iter().map(|(_, n)| n).sum();
        b.insert(
            "kette".into(),
            json!({
                "glieder": paare
                    .iter()
                    .map(|(platz, n)| json!([PLATZ.nummer_wert(*platz), n]))
                    .collect::<Vec<_>>(),
                "takteJeUmlauf": takte,
            }),
        );
    } else {
        b.insert(
            "kette".into(),
            json!("keine: der bearbeitete Platz läuft in Schleife"),
        );
    }
    Value::Object(b)
}

impl Dienst {
    pub(crate) fn beat_verstehen(&self, args: &Value) -> Value {
        let bereich = match args.get("bereich").filter(|b| !b.is_null()) {
            None => "beat",
            Some(Value::String(wort)) if ["beat", "ablage"].contains(&wort.as_str()) => {
                wort.as_str()
            }
            Some(sonst) => {
                return self.live_fehler(
                    &format!("bereich {sonst} gibt es nicht: beat oder ablage (Aufnahmen nennt aufnahmen_finden)."),
                    "ungueltig",
                );
            }
        };
        match bereich {
            "ablage" => {
                let namen = match self.muster_namen() {
                    Ok(namen) => namen,
                    Err(fehler) => return fehler,
                };
                let gesamt = namen.len();
                let mut mehr = json!({
                    "muster": namen.into_iter().take(LISTE_MAX).collect::<Vec<_>>(),
                    "gesamt": gesamt,
                });
                if gesamt > LISTE_MAX {
                    mehr["gekuerzt"] = json!(format!("Die ersten {LISTE_MAX} von {gesamt}."));
                }
                self.werkzeug_ok("", None, "ok", mehr)
            }
            _ => self.an_adresse(args, |dienst, _, adresse| match dienst.leitung_bild() {
                Ok(bild) => dienst.werkzeug_ok("", None, "ok", beat_bild(&bild, adresse)),
                Err(fehler) => fehler,
            }),
        }
    }

    /// Die Aufnahmen im Aufnahmeordner der Engine (`GET /aufnahmen`), neueste
    /// zuerst: die Einträge (`name`, `pfad`, `dauerS`) und der Ordner.
    pub(crate) fn aufnahmen_liste(&self) -> Result<(Vec<Value>, Value), Value> {
        let antwort = match self.motor.hole("/aufnahmen") {
            Ok(antwort) => antwort,
            Err(fehler) => return Err(self.motor_fehler("", &fehler)),
        };
        if antwort.status != 200 {
            return Err(self.live_fehler(
                &format!(
                    "Die Engine nennt die Aufnahmen nicht (Status {}).",
                    antwort.status
                ),
                "abgelehnt",
            ));
        }
        let wert = antwort.wert();
        let eintraege = wert
            .get("aufnahmen")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok((
            eintraege,
            wert.get("ordner").cloned().unwrap_or(Value::Null),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::beat::testbild::*;
    use crate::testhilfe::{bild_mit, rechte_ohne, rufe, rufe_text, sequenzer_leer};
    use crate::{Recht, Rechte};

    fn beat() -> Bild {
        let mut bild = bild_mit(2);
        let mut s = sequenzer_leer(4);
        for k in [0, 4, 8, 12] {
            s["muster"][0][k] = json!(true);
        }
        s["velocity"][0][0] = json!(127);
        for k in [4, 12] {
            s["muster"][1][k] = json!(true);
        }
        for k in [2, 6, 10, 14] {
            s["muster"][2][k] = json!(true);
        }
        s["ratchets"][2][6] = json!(3);
        s["muster"][3][0] = json!(true);
        s["muster"][3][3] = json!(true);
        s["notenStimmen"][3][3] = json!(39);
        s["belegungPlaetze"][0] = json!(15);
        s["belegungPlaetze"][2] = json!(1);
        s["swing"] = json!(0.6);
        s["laeuft"] = json!(true);
        s["schritt"] = json!(6);
        s["clips"] = json!(2);
        s["clipNamen"][1] = json!("snare-take.wav");
        s["clipAusschnitte"][1] = json!({
            "abtastrate": 48000, "anfang": 24000, "laenge": 12000,
            "einblendFrames": 0, "ausblendFrames": 240,
            "einblendKurve": "linear", "ausblendKurve": "linear"
        });
        bild.status["sequenzer"] = s;
        bild
    }

    #[test]
    fn mcp_beats_verstehen_nennt_figuren_betonung_dichte_swing_und_den_kopf() {
        let (dienst, leitung) = mit(beat());
        let (b, fehler) = rufe(&dienst, "beat_verstehen", json!({}));
        assert!(!fehler, "{b}");
        assert_eq!(b["bpm"], 128.0);
        assert_eq!(b["taktS"], 1.875);
        assert_eq!(
            b["kopf"]["schritt"], 7,
            "Schritt 6 der Engine ist Schritt 7 am Pult"
        );
        assert_eq!(b["kopf"]["platz"], 1);
        assert_eq!(b["swing"]["prozent"], 20.0);
        let kick = &b["stimmen"][0];
        assert_eq!(kick["figur"], "viertel (vier auf den Boden)");
        assert_eq!(kick["schlaege"], json!([1, 5, 9, 13]));
        assert_eq!(kick["betont"], json!([1]));
        let snare = &b["stimmen"][1];
        assert_eq!(snare["figur"], "backbeat (auf 2 und 4)");
        assert_eq!(snare["sample"], "snare-take.wav");
        assert_eq!(snare["ausschnitt"], json!({ "abS": 0.5, "dauerS": 0.25 }));
        assert!(
            snare.get("klang").is_none(),
            "ein Sample ersetzt den Klang im Bild"
        );
        assert_eq!(b["stimmen"][2]["ratschen"], json!({ "7": 3 }));
        assert_eq!(b["stimmen"][3]["noten"], json!([36, 39]));
        assert_eq!(b["dichte"]["schlaege"], 12);
        assert_eq!(b["dichte"]["jeViertel"], json!([4, 3, 2, 3]));
        assert_eq!(b["plaetze"]["1"], json!(["kick", "snare", "hihat", "bass"]));
        assert_eq!(b["plaetze"]["3"], json!(["kick"]));
        assert!(b.get("humanize").is_none() && b.get("rampe").is_none());
        assert!(leitung.gesendet().is_empty(), "lesen sendet nichts");
    }

    #[test]
    fn mcp_beats_verstehen_bleibt_bei_acht_vollen_stimmen_knapp() {
        let mut bild = bild_mit(2);
        let mut s = sequenzer_leer(8);
        for i in 0..8 {
            s["muster"][i] = json!(vec![true; 16]);
            s["velocity"][i] = json!(vec![127; 16]);
            s["presets"][i] = json!("hihat-offen-lang");
            s["kanalzug"]["seqStimmeGainDb"][i] = json!(-12.5);
            s["kanalzug"]["seqStimmeSend"][i] = json!(0.25);
            s["ratchets"][i] = json!(vec![2; 16]);
        }
        s["belegungPlaetze"] = json!(vec![255; 8]);
        s["kettenLaenge"] = json!(16);
        s["kette"] = json!(vec![json!([7, 64]); 16]);
        s["laeuft"] = json!(true);
        s["glied"] = json!(3);
        s["durchlauf"] = json!(1);
        bild.status["sequenzer"] = s;
        let (dienst, _) = mit(bild);
        let text = rufe_text(&dienst, "beat_verstehen", json!({}));
        assert!(
            text.chars().count() < 4_000,
            "{} Zeichen",
            text.chars().count()
        );
        let (b, _) = rufe(&dienst, "beat_verstehen", json!({}));
        assert_eq!(b["kette"]["takteJeUmlauf"], 1024);
        assert_eq!(b["kopf"]["glied"], 4);
        assert_eq!(b["stimmen"][0]["figur"], "sechzehntel");
    }

    #[test]
    fn mcp_beats_verstehen_liest_einen_deck_sequenzer_und_die_zeitlinie() {
        let mut bild = bild_mit_deck_sequenzer();
        bild.status["seqPositionen"] = json!([
            { "adresse": 2, "position": { "tick": 7680, "subTick": 0 }, "umlauf": 3 }
        ]);
        let (dienst, _) = mit(bild);
        let (b, fehler) = rufe(&dienst, "beat_verstehen", json!({ "seqDeck": "b" }));
        assert!(!fehler, "{b}");
        assert_eq!(b["seqDeck"], "b");
        assert_eq!(b["bpm"], 140.0);
        assert_eq!(b["zeitlinie"]["takt"], 3.0);
        assert_eq!(b["zeitlinie"]["umlauf"], 3);
        // Kontrolle: Der globale Sequenzer hat diese Zeitlinie nicht.
        let (g, _) = rufe(&dienst, "beat_verstehen", json!({}));
        assert!(g.get("zeitlinie").is_none());
        assert_eq!(g["bpm"], 128.0);
    }

    #[test]
    fn mcp_beats_verstehen_nennt_ablage_und_aufnahmen_und_braucht_nur_lesen() {
        let (dienst, leitung) = mit_rechten(bild_mit(2), Rechte::vorgabe());
        leitung.antwortet(
            "seqList",
            json!({ "type": "musterListe", "id": 1, "namen": ["Intro", "Drop"] }),
        );
        let (a, fehler) = rufe(&dienst, "beat_verstehen", json!({ "bereich": "ablage" }));
        assert!(!fehler, "{a}");
        assert_eq!(a["muster"], json!(["Intro", "Drop"]));
        assert_eq!(arten(&leitung), ["seqList"]);

        // Ohne das Recht lesen geht es nicht.
        let (dienst, _) = mit_rechten(bild_mit(2), rechte_ohne(Recht::Lesen));
        let (r, fehler) = rufe(&dienst, "beat_verstehen", json!({}));
        assert!(fehler);
        assert_eq!(status_von(&r), "recht_fehlt");
    }
}
