//! Zurück und Vor mit der Änderung in der Quittung, über die Route: Für jede Tat-Art gilt Dokument plus Änderung =
//! neues Dokument, hin wie zurück.

use super::*;
use crate::projekt::aenderung::tests::{abdruck, anwenden};
use crate::projekt::{MusicalTime, Note, PatternRepeat, RoutePort, TrackContent, geraete};
use serde_json::{Value, json};

const SITZUNG: Option<u32> = Some(1986);

/// Ein Projekt auf der Platte und alles, was ein Lauf über die Route braucht.
struct Lauf {
    ordner: crate::testordner::Testordner,
    name: &'static str,
    revision: String,
    /// Gesammelt statt sofort gefallen: Ein Lauf soll alle Mängel nennen.
    maengel: Vec<String>,
}

async fn text_von(antwort: Response) -> (StatusCode, String) {
    let lage = antwort.status();
    let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
        .await
        .expect("Rumpf");
    (lage, String::from_utf8(bytes.to_vec()).expect("Text"))
}

fn baum(p: &Project) -> Value {
    serde_json::to_value(p).expect("darstellbar")
}

/// Der Inhalt ohne die laufende Nummer: Sie steigt bei jedem Schreiben, auch beim Zurücknehmen.
fn inhalt(p: &Project) -> Value {
    let mut q = p.clone();
    q.edit_revision = 0;
    baum(&q)
}

impl Lauf {
    fn neu(name: &'static str, projekt: &Project) -> Self {
        bearbeitung::vergiss(name);
        let ordner =
            crate::testordner::Testordner::neu(&format!("verlauf-{}", name.to_lowercase()));
        let revision = anlegen_fuer_test(&ordner, name, projekt);
        Self {
            ordner,
            name,
            revision,
            maengel: Vec::new(),
        }
    }

    fn projekt(&self) -> Project {
        lies_kanonisch_in(&self.ordner, self.name)
            .expect("lesbar")
            .expect("da")
            .projekt
    }

    async fn quittung(&mut self, was: &str, antwort: Response) -> Option<Value> {
        let (lage, text) = text_von(antwort).await;
        let q: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if lage != StatusCode::OK || q["bearbeitung"] != "gemerkt" {
            self.maengel.push(format!("{was}: {lage} {text}"));
            return None;
        }
        self.revision = q["revision"].as_str().expect("Revision").to_string();
        Some(q)
    }

    /// Eine Tat an `format=bearbeitung`; sie muss ein Schritt sein.
    async fn tat(&mut self, wunsch: Value) -> Option<Value> {
        let antwort =
            bearbeiten_fuer_test(&self.ordner, self.name, &wunsch, &self.revision, SITZUNG);
        self.quittung(&wunsch.to_string(), antwort).await
    }

    /// Eine Bearbeitung über das ganze Dokument, wie das Studio Kette, Bahnen und Tempo schreibt.
    async fn dokument(&mut self, was: &str, aendern: impl FnOnce(&mut Project)) {
        let mut p = self.projekt();
        aendern(&mut p);
        let antwort = antwort_sichern_mit_format(
            &self.ordner,
            self.name,
            &serde_json::to_string(&p).expect("darstellbar"),
            Some(&self.revision),
            ProjektFormat::Kanonisch,
            SITZUNG,
        );
        self.quittung(was, antwort).await;
    }

    /// Ein Schritt im Verlauf. Prüft die Änderung gegen das Dokument auf der Platte und liefert ihren Text, wie er am
    /// Draht steht.
    async fn fahren(&mut self, tat: &str) -> Option<(String, String)> {
        let vorher = baum(&self.projekt());
        let davor = self.revision.clone();
        let antwort = bearbeiten_fuer_test(
            &self.ordner,
            self.name,
            &json!({"tat": tat}),
            &self.revision,
            SITZUNG,
        );
        let (lage, text) = text_von(antwort).await;
        let q: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if lage != StatusCode::OK {
            self.maengel.push(format!("{tat}: {lage} {text}"));
            return None;
        }
        let schritt = q["schritt"].as_str().unwrap_or("?").to_string();
        let was = format!("{tat}: {schritt}");
        self.revision = q["revision"].as_str().expect("Revision").to_string();
        let stand = lies_kanonisch_in(&self.ordner, self.name).unwrap().unwrap();
        let nachher = baum(&stand.projekt);
        let aenderung = &q["aenderung"];
        if stand.revision != self.revision
            || aenderung["vorher"] != json!(davor)
            || aenderung["nachher"] != json!(self.revision)
        {
            self.maengel
                .push(format!("{was}: Revisionen passen nicht: {aenderung}"));
        }
        match anwenden(&vorher, aenderung) {
            Ok(angewendet) if angewendet == nachher => {}
            Ok(_) => self.maengel.push(format!("{was}: ein anderes Dokument")),
            Err(grund) => self.maengel.push(format!("{was}: {grund}")),
        }
        let Some((_, roh)) = text.split_once(",\"aenderung\":") else {
            self.maengel.push(format!("{was}: ohne Änderung"));
            return None;
        };
        let roh = roh.strip_suffix('}').expect("Ende der Quittung");
        Some((
            was,
            format!(
                "{{\"aenderung\":{roh},\"abdruck\":\"{}\"}}",
                abdruck(&nachher)
            ),
        ))
    }

    /// Alles zurück und alles wieder vor. Liefert die Reihe für den Vertrag.
    async fn hin_und_zurueck(mut self, anfang: &Project) -> (String, Vec<String>) {
        let start = self.projekt();
        let start_text = serde_json::to_string(&start).expect("darstellbar");
        let schritte = bearbeitung::stats(self.name, SITZUNG).undo_groups;
        let mut reihe = Vec::new();
        for (tat, soll) in [("rueckgaengig", anfang), ("wiederholen", &start)] {
            for _ in 0..schritte {
                if let Some((was, schritt)) = self.fahren(tat).await {
                    reihe.push(format!(
                        "{{\"was\":{},{}",
                        serde_json::to_string(&was).unwrap(),
                        &schritt[1..]
                    ));
                }
            }
            if inhalt(&self.projekt()) != inhalt(soll) {
                self.maengel
                    .push(format!("{tat}: nicht am erwarteten Ende"));
            }
        }
        bearbeitung::vergiss(self.name);
        let maengel = self
            .maengel
            .iter()
            .map(|m| format!("[{}] {m}", self.name))
            .collect();
        (
            format!(
                "{{\"name\":\"{}\",\"start\":{start_text},\"schritte\":[\n{}\n]}}",
                self.name,
                reihe.join(",\n")
            ),
            maengel,
        )
    }
}

/// Acht Muster, vier alte Stimmen, dazu zwei Beatgeräte mit festem Zufall: Zwei Läufe schreiben dieselben Bytes.
fn sequenzerprojekt(name: &str) -> (Project, String, String) {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    for stimme in 0..4 {
        alle[0][stimme][stimme * 4] = true;
        alle[1][stimme][stimme * 2 + 1] = true;
    }
    let mut p = migration::migrate(
        &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        name,
    )
    .expect("Sequenzerprojekt");
    let mut anlegen = |art: &str, zufall: u32| {
        let e = geraete::tat(
            &mut p,
            &json!({"tat":"geraetAnlegen","art":art,"besitzer":"global"}),
            zufall,
        )
        .expect("Gerät angelegt");
        e.felder["geraet"]["id"].as_str().unwrap().to_string()
    };
    let charon = anlegen("acidbass", 0x0c4a);
    let trommel = anlegen("clubdrums", 0x0c4b);
    // Wie nach dem ersten Sichern: Neue Trommeln kommen breit, und Breite braucht Version 6.
    p.schema_version = p.noetige_schema_version();
    (p, charon, trommel)
}

/// Jede Tat des Sequenzers, die ein Schritt ist, je einmal.
async fn sequenzerlauf(name: &'static str) -> (String, Vec<String>) {
    let (anfang, charon, trommel) = sequenzerprojekt(name);
    let mut l = Lauf::neu(name, &anfang);
    let besitzer = anfang.global_sequencer.as_ref().unwrap().id.clone();
    let muster: Vec<ObjectId> = anfang
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .pattern_ids
        .clone();
    let noten = |p: &Project, m: usize| -> Vec<Note> {
        p.patterns
            .iter()
            .find(|x| x.id == muster[m])
            .unwrap()
            .notes
            .to_vec()
    };

    let alt = noten(&anfang, 0);
    let mut hoeher = alt[1].clone();
    hoeher.pitch = 41;
    let mut dazu = alt[1].clone();
    dazu.id = ObjectId("note:dazu".into());
    dazu.start = MusicalTime::ticks(1200);
    l.tat(
        json!({"tat":"notenAendern","ziel":{"muster":muster[0]},"geltung":"quelle",
        "weg":[alt[0].id],"setzen":[hoeher, dazu]}),
    )
    .await;
    let mut liste = noten(&anfang, 1);
    liste.reverse();
    liste.truncate(3);
    l.tat(
        json!({"tat":"notenSetzen","ziel":{"muster":muster[1]},"geltung":"quelle","noten":liste}),
    )
    .await;

    l.tat(
        json!({"tat":"geraetWerte","geraet":charon,"werte":{"bass":{"filter.resonance":0.3}},
        "pegelDb":{"bass":-6.0}}),
    )
    .await;
    l.tat(json!({"tat":"geraetPreset","geraet":charon,"quelle":"werk","kennung":"charon-club-rollend"}))
        .await;
    l.tat(json!({"tat":"geraetUmbenennen","geraet":charon,"name":"Unterlauf"}))
        .await;
    l.tat(json!({"tat":"musterKlang","muster":muster[1],"an":true}))
        .await;
    l.tat(
        json!({"tat":"geraetWerte","geraet":charon,"muster":muster[1],
        "werte":{"bass":{"filter.resonance":0.8}}}),
    )
    .await;
    l.tat(json!({"tat":"geraetEntfernen","geraet":trommel,"spurenBehalten":false}))
        .await;

    l.tat(
        json!({"tat":"seqAbschnitt","aktion":"anlegen","muster":muster[0],"name":"Strophe",
        "start":{"tick":0,"subTick":0},"duration":{"tick":7680,"subTick":0}}),
    )
    .await;

    let bass = anfang.global_sequencer.as_ref().unwrap().track_ids[3].clone();
    let instrument = anfang
        .tracks
        .iter()
        .find(|t| t.id == bass)
        .and_then(|t| match &t.content {
            TrackContent::Instrument { instrument } => Some(instrument.clone()),
            _ => None,
        })
        .expect("Instrumentspur");
    l.tat(json!({"tat":"projektTransaktion","titel":"Bass und Fortsetzung","trocken":false,"operationen":[
        {"aktion":"notenVerschieben","muster":muster[1],"spur":liste[0].track_id,"vonTick":0,"bisTick":3840,"versatzTicks":120},
        {"aktion":"varianteErstellen","muster":muster[1],"name":"Zweite Fassung"},
        {"aktion":"spurAnlegen","besitzer":besitzer,"id":"track:neu","name":"Neu","instrument":instrument},
        {"aktion":"spurKopieren","spur":"track:neu","id":"track:kopie","name":"Neu Kopie"}]}))
        .await;
    l.tat(
        json!({"tat":"projektTransaktion","titel":"Klang abzweigen","trocken":false,"operationen":[
        {"aktion":"musterKopieren","quelle":muster[1],"ziel":muster[2],"modus":"vollstaendig"},
        {"aktion":"klangAbzweigen","muster":muster[2]},
        {"aktion":"bewerten","muster":muster[2],"bewertung":4}]}),
    )
    .await;

    let glieder = [muster[1].clone(), muster[0].clone()];
    l.dokument("Kette setzen und einschalten", |p| {
        let z = &mut p.global_sequencer.as_mut().unwrap().state;
        z.chain = glieder
            .into_iter()
            .map(|pattern_id| PatternRepeat::new(pattern_id, 2))
            .collect();
        z.chain_enabled = true;
    })
    .await;
    l.dokument("Fahrt anlegen", |p| {
        let bahn = serde_json::from_value(json!({"id":"bahn:fahrt","targetId":bass,
            "parameter":"spurPegel","enabled":true,"mode":"read","points":[
                {"id":"punkt:1","at":{"tick":0,"subTick":0},"value":0.5,"curve":"linear"},
                {"id":"punkt:2","at":{"tick":1920,"subTick":0},"value":0.75,"curve":"linear"}]}))
        .expect("Bahn");
        p.automation.push(bahn);
        let m = p.patterns.iter_mut().find(|m| m.id == muster[0]).unwrap();
        m.automation_ids.push(ObjectId("bahn:fahrt".into()));
    })
    .await;
    l.dokument("Fahrt bewegen", |p| {
        let bahn = p
            .automation
            .iter_mut()
            .find(|b| b.id.0 == "bahn:fahrt")
            .unwrap();
        bahn.points[1].value = 0.25;
    })
    .await;
    l.dokument("Tempo", |p| {
        p.global_sequencer.as_mut().unwrap().state.tempo_bpm = 137.5;
    })
    .await;
    l.dokument("Muster umbenennen und verlängern", |p| {
        let m = p.patterns.iter_mut().find(|m| m.id == muster[3]).unwrap();
        m.name = "Übergang".into();
        m.length = MusicalTime::ticks(2 * 3840);
    })
    .await;
    l.dokument("Spur leiser und stumm", |p| {
        let spur = p.tracks.iter_mut().find(|t| t.id == bass).unwrap();
        spur.channel.gain_db = -4.5;
        spur.channel.mute = true;
    })
    .await;
    l.hin_und_zurueck(&anfang).await
}

/// Jede Tat des Schnitts, die ein Schritt ist und ohne Audiodatei auskommt.
async fn schnittlauf(name: &'static str) -> (String, Vec<String>) {
    let anfang = migration::migrate(
        &json!({"v":2,"tempo":120,"spuren":[{"name":"A"},{"name":"B"}],"clips":[
            {"id":"a","pfad":"a.wav","spur":0,"startTakt":0,"laengeTakte":4},
            {"id":"b","pfad":"b.wav","spur":1,"startTakt":2,"laengeTakte":2},
            {"id":"c","pfad":"c.wav","spur":1,"startTakt":8,"laengeTakte":2}]}),
        name,
    )
    .expect("Schnittprojekt");
    let mut l = Lauf::neu(name, &anfang);
    let clip = |i: usize| anfang.clips[i].id.0.clone();
    let spur = anfang.tracks[0].id.0.clone();
    l.tat(json!({"tat":"clipTeilen","clip":clip(0),"beiTakt":1.5}))
        .await;
    if let Some(q) = l
        .tat(json!({"tat":"effektAnlegen","spurId":spur,"art":"echo"}))
        .await
    {
        l.tat(json!({"tat":"effektEntfernen","spurId":spur,"effektId":q["effektId"]}))
            .await;
    }
    l.tat(json!({"tat":"pegel","clip":clip(0),"gainDb":-3.0}))
        .await;
    l.tat(json!({"tat":"polaritaet","clip":clip(0),"umgekehrt":true}))
        .await;
    l.tat(json!({"tat":"zeitlage","clip":clip(0),"versatzMs":1.25}))
        .await;
    l.tat(json!({"tat":"tonhoehe","clip":clip(0),"halbtoene":2.0,"modus":"dauer"}))
        .await;
    l.tat(json!({"tat":"clipLoeschen","clip":clip(2)})).await;
    l.tat(json!({"tat":"gruppieren","clips":[clip(1)],"name":"Mitte"}))
        .await;
    // Der Abschnitt ist ein neuer Clip: der einzige mit einem Arrangement darin.
    let abschnitt = l
        .projekt()
        .clips
        .iter()
        .find(|c| matches!(c.content, crate::projekt::ClipContent::Arrangement { .. }))
        .map(|c| c.id.0.clone());
    match abschnitt {
        None => l.maengel.push("gruppieren: kein Abschnitt".into()),
        Some(g) => {
            l.tat(json!({"tat":"verknuepfen","clip":g,"startTakt":12.0}))
                .await;
            l.tat(json!({"tat":"kopieren","clip":g,"startTakt":20.0}))
                .await;
            l.tat(json!({"tat":"trimmen","clip":g,"startTakt":2.0,"laengeTakte":1.0}))
                .await;
            // Auflösen lässt sich nur ein ganzer, unverknüpfter Abschnitt: die eigenständige Kopie bei Takt 20.
            let kopie = l
                .projekt()
                .clips
                .iter()
                .filter(|c| matches!(c.content, crate::projekt::ClipContent::Arrangement { .. }))
                .max_by_key(|c| c.start)
                .map(|c| c.id.0.clone());
            l.tat(json!({"tat":"aufloesen","clip":kopie})).await;
        }
    }
    l.tat(json!({"tat":"zeitEntfernen","vonTakt":14.0,"bisTakt":16.0}))
        .await;
    l.dokument("Weg umlegen", |p| {
        if let Some(r) = p
            .routes
            .iter_mut()
            .find(|r| matches!(r.from, RoutePort::Track(_)))
        {
            r.gain_db = -1.5;
        }
    })
    .await;
    l.hin_und_zurueck(&anfang).await
}

/// Der Vertrag. Jede Tat-Art über die Route, dann alles zurück und alles wieder vor: Nach jedem Schritt führt die
/// Änderung aus der Quittung vom Dokument davor genau zu dem, was danach in der Datei steht.
#[tokio::test]
async fn jede_tat_laesst_sich_aus_der_quittung_nachvollziehen() {
    let laeufe = [
        sequenzerlauf("AenderungSequenzer").await,
        schnittlauf("AenderungSchnitt").await,
    ];
    let maengel: Vec<&String> = laeufe.iter().flat_map(|(_, m)| m).collect();
    let reihen: Vec<&str> = laeufe.iter().map(|(r, _)| r.as_str()).collect();
    let text = format!(
        "{{\"hinweis\":\"Geschrieben von engine/src/server/projekte/verlauf_tests.rs mit HADES_VERTRAG_SCHREIBEN=1\",\
         \"reihen\":[\n{}\n]}}\n",
        reihen.join(",\n")
    );
    let pfad = Path::new(env!("CARGO_MANIFEST_DIR")).join("../proben/vertraege/aenderung.json");
    if std::env::var_os("HADES_VERTRAG_SCHREIBEN").is_some() {
        std::fs::write(&pfad, &text).expect("Vertrag schreiben");
    }
    assert!(
        maengel.is_empty(),
        "{} Mängel:\n{}",
        maengel.len(),
        maengel
            .iter()
            .map(|m| m.chars().take(400).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let datei = std::fs::read_to_string(&pfad).unwrap_or_default();
    assert!(
        datei.replace("\r\n", "\n") == text,
        "proben/vertraege/aenderung.json passt nicht mehr zur Engine. Ist die neue Form gewollt: \
         HADES_VERTRAG_SCHREIBEN=1 cargo test jede_tat_laesst_sich"
    );
}

/// `geraetAnlegen` würfelt seine Kennung und steht darum nicht im Vertrag; die Regel gilt trotzdem.
#[tokio::test]
async fn auch_ein_neues_geraet_laesst_sich_nachvollziehen() {
    let name = "AenderungGeraet";
    let (anfang, _, _) = sequenzerprojekt(name);
    let mut l = Lauf::neu(name, &anfang);
    l.tat(json!({"tat":"geraetAnlegen","art":"supersaw","besitzer":"global"}))
        .await;
    let (_, maengel) = l.hin_und_zurueck(&anfang).await;
    assert!(maengel.is_empty(), "{maengel:#?}");
}

/// Chance, Runde und ein neuer Wurf sind Schritte wie jeder andere: Die Oberfläche rechnet sie aus der Quittung,
/// statt das Projekt neu zu lesen, und Zurück bringt die alte Saat und die alte Schemaversion wieder. Die Trommeln
/// stehen hier in der Mitte, sonst trüge schon ihr Stück Version 6 und die Chance hebe nichts mehr.
#[tokio::test]
async fn chance_und_neuer_wurf_lassen_sich_nachvollziehen() {
    let name = "AenderungWurf";
    let (mut anfang, _, _) = sequenzerprojekt(name);
    if let Some(mix) = &mut anfang.global_sequencer.as_mut().unwrap().state.mix {
        for zug in mix.spuren.values_mut() {
            zug.weite = 0.0;
        }
    }
    anfang.schema_version = anfang.noetige_schema_version();
    assert!(anfang.schema_version < 5);
    let mut l = Lauf::neu(name, &anfang);
    let muster = anfang.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
    let quelle = |p: &Project| p.patterns.iter().find(|m| m.id == muster).unwrap().clone();
    let mut lose = quelle(&anfang).notes[0].clone();
    lose.chance = Some(35);
    lose.runde = Some(crate::projekt::Rundenwahl { a: 2, b: 4 });
    l.tat(
        json!({"tat":"notenAendern","ziel":{"muster":muster},"geltung":"quelle","setzen":[lose]}),
    )
    .await;
    l.tat(json!({"tat":"musterWurf","ziel":{"muster":muster},"geltung":"quelle","saat":7}))
        .await;
    let p = l.projekt();
    let jetzt = quelle(&p);
    assert_eq!((p.schema_version, jetzt.groove.seed), (5, 7));
    assert!(jetzt.notes.contains(&lose));
    let (_, maengel) = l.hin_und_zurueck(&anfang).await;
    assert!(maengel.is_empty(), "{maengel:#?}");
}

/// Zurück nimmt die Bearbeitung, nicht die Ansicht — auch wenn der Schritt das gewählte Muster mitnimmt: Dann steht
/// die Wahl danach auf einem Muster, das es gibt, und das Dokument lässt sich weiter laden.
#[tokio::test]
async fn zurueck_ueber_ein_neues_muster_laesst_die_wahl_nicht_ins_leere_zeigen() {
    let name = "AenderungWahl";
    let (anfang, _, _) = sequenzerprojekt(name);
    let mut l = Lauf::neu(name, &anfang);
    let erstes = anfang.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
    l.tat(
        json!({"tat":"projektTransaktion","titel":"Variante","trocken":false,"operationen":[
        {"aktion":"varianteErstellen","muster":erstes,"name":"Neue Fassung"}]}),
    )
    .await;
    let neu = l
        .projekt()
        .patterns
        .last()
        .map(|m| m.id.clone())
        .expect("Variante");
    let in_der_liste = l
        .projekt()
        .global_sequencer
        .unwrap()
        .state
        .pattern_ids
        .contains(&neu);
    if in_der_liste {
        let q = bearbeiten_fuer_test(
            &l.ordner,
            name,
            &json!({"tat":"musterWahl","gewaehlt":neu,"spielt":neu}),
            &l.revision,
            SITZUNG,
        );
        let (lage, text) = text_von(q).await;
        assert_eq!(lage, StatusCode::OK, "{text}");
        l.revision = serde_json::from_str::<Value>(&text).unwrap()["revision"]
            .as_str()
            .unwrap()
            .to_string();
    }
    let (_, maengel) = l.hin_und_zurueck(&anfang).await;
    let schwer: Vec<&String> = maengel
        .iter()
        // „Wieder vor“ bringt das Muster zurück, nicht die Wahl darauf: Sie gehört keinem Schritt.
        .filter(|m| !m.contains("wiederholen: nicht am erwarteten Ende"))
        .collect();
    assert!(schwer.is_empty(), "{schwer:#?}");
}

/// Die zweite Sitzung der drei Tests unten.
const ANDERE: Option<u32> = Some(1987);

/// Fährt „Zurück“ und liefert, was am Draht steht — auch eine Absage.
async fn zurueck_roh(l: &Lauf) -> (StatusCode, Value) {
    let antwort = bearbeiten_fuer_test(
        &l.ordner,
        l.name,
        &json!({"tat": "rueckgaengig"}),
        &l.revision,
        SITZUNG,
    );
    let (lage, text) = text_von(antwort).await;
    (lage, serde_json::from_str(&text).unwrap_or(json!(text)))
}

fn schritte(l: &Lauf, sitzung: Option<u32>) -> usize {
    bearbeitung::stats(l.name, sitzung).undo_groups
}

/// Eine gerade gehaltene Projektdatei bittet um Wiederholung: 503, denn nur das schickt die Oberfläche von selbst
/// noch einmal. Nie ein Konflikt, und der Schritt bleibt liegen.
#[cfg(windows)]
#[tokio::test]
async fn gehaltene_datei_ist_503_und_kein_konflikt() {
    use std::os::windows::fs::OpenOptionsExt;
    let (anfang, _, _) = sequenzerprojekt("VerlaufGehalten");
    let mut l = Lauf::neu("VerlaufGehalten", &anfang);
    l.dokument("Muster umbenennen", |p| {
        p.patterns[0].name = "Anders".into()
    })
    .await;
    let datei = datei_in(&l.ordner, l.name).unwrap();
    let halte = |teilen: u32| {
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(teilen)
            .open(&datei)
            .unwrap()
    };
    // FILE_SHARE_READ: lesen geht, ersetzen nicht.
    let halter = halte(1);
    let (lage, grund) = zurueck_roh(&l).await;
    assert_eq!(lage, StatusCode::SERVICE_UNAVAILABLE, "{grund}");
    assert_eq!(schritte(&l, SITZUNG), 1, "der Schritt liegt noch da");
    drop(halter);

    lesespeicher::vergiss(&datei);
    let halter = halte(0);
    let erwartet = Some(l.revision.as_str());
    let grund = match schreibe_kanonisch_geprueft_in(&l.ordner, l.name, &anfang, erwartet) {
        Err(SchreibFehler::Platte(grund)) => grund,
        anders => panic!("gesperrt erwartet: {anders:?}"),
    };
    let roh = schreibe_gepruef_in(&l.ordner, l.name, "{}", erwartet);
    assert!(
        matches!(&roh, Err(SchreibFehler::Platte(g)) if *g == grund),
        "auch der alte Schreiber: {roh:?}"
    );
    let sonst = StatusCode::INTERNAL_SERVER_ERROR;
    assert_eq!(
        platten_status(&grund, sonst),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(platten_status("Platte voll", sonst), sonst);
    drop(halter);

    assert!(l.fahren("rueckgaengig").await.is_some(), "jetzt geht er");
    assert_eq!(l.projekt().patterns[0].name, anfang.patterns[0].name);
    assert!(l.maengel.is_empty(), "{:#?}", l.maengel);
    bearbeitung::vergiss(l.name);
}

/// Ein Schritt mit ungültigem Ergebnis hält die älteren nicht auf. Eine Sitzung legt eine Spur an, eine andere
/// legt eine Note darauf.
#[tokio::test]
async fn schritt_mit_ungueltigem_ergebnis_wird_verworfen_und_der_naechste_geht() {
    let (anfang, _, _) = sequenzerprojekt("VerlaufUngueltig");
    let besitzer = anfang.global_sequencer.as_ref().unwrap();
    let (erstes, viertes) = (
        &besitzer.state.pattern_ids[0],
        &besitzer.state.pattern_ids[3],
    );
    let name_von = |p: &Project| {
        let m = p.patterns.iter().find(|m| &m.id == viertes);
        m.expect("Muster").name.clone()
    };
    let mut l = Lauf::neu("VerlaufUngueltig", &anfang);
    l.dokument("Muster umbenennen", |p| {
        let m = p.patterns.iter_mut().find(|m| &m.id == viertes);
        m.expect("Muster").name = "Anders".into();
    })
    .await;
    let instrument = anfang
        .tracks
        .iter()
        .find_map(|t| match &t.content {
            TrackContent::Instrument { instrument } => Some(instrument.clone()),
            _ => None,
        })
        .expect("Instrumentspur");
    l.tat(json!({"tat":"projektTransaktion","titel":"Spur","trocken":false,"operationen":[
        {"aktion":"spurAnlegen","besitzer":besitzer.id,"id":"track:neu","name":"Neu","instrument":instrument}]}))
        .await;
    let mut note = anfang
        .patterns
        .iter()
        .flat_map(|m| m.notes.iter())
        .next()
        .expect("eine Note")
        .clone();
    note.id = ObjectId("note:darauf".into());
    note.track_id = ObjectId("track:neu".into());
    let antwort = bearbeiten_fuer_test(
        &l.ordner,
        l.name,
        &json!({"tat":"notenAendern","ziel":{"muster":erstes},"geltung":"quelle",
            "weg":[],"setzen":[note]}),
        &l.revision,
        ANDERE,
    );
    l.quittung("Note der anderen Sitzung", antwort).await;
    let mut ohne = l.projekt();
    ohne.tracks.retain(|t| t.id.0 != "track:neu");
    let g = ohne.global_sequencer.as_mut().unwrap();
    g.track_ids.retain(|t| t.0 != "track:neu");
    assert!(
        ohne.validate().is_err(),
        "Kontrolle: ohne die Spur wäre das Projekt ungültig"
    );

    let (lage, absage) = zurueck_roh(&l).await;
    assert_eq!(lage, StatusCode::CONFLICT, "{absage}");
    assert_eq!(absage["code"], "objectChanged");
    let satz = absage["message"].as_str().unwrap_or_default();
    assert!(satz.ends_with("Der Schritt entfällt."), "{satz}");
    assert!(
        satz.chars().count() < 120,
        "eine Zeile im Meldeband: {satz}"
    );
    assert_eq!(schritte(&l, SITZUNG), 1, "nur dieser Schritt ist weg");
    assert_eq!(schritte(&l, ANDERE), 1, "die andere Sitzung behält ihren");
    let stand = lies_kanonisch_in(&l.ordner, l.name).unwrap().unwrap();
    assert_eq!(stand.revision, l.revision, "nichts ist geschrieben");

    assert_eq!(name_von(&l.projekt()), "Anders");
    assert!(l.fahren("rueckgaengig").await.is_some(), "der nächste geht");
    let danach = l.projekt();
    assert_eq!(name_von(&danach), name_von(&anfang));
    assert!(danach.tracks.iter().any(|t| t.id.0 == "track:neu"));
    assert!(l.maengel.is_empty(), "{:#?}", l.maengel);
    bearbeitung::vergiss(l.name);
}

/// Fehlt der Ort eines Schritts, kostet das nur diesen Schritt. Eine Sitzung nimmt einem Muster den eigenen Klang,
/// eine andere danach dem letzten.
#[tokio::test]
async fn fehlender_ort_kostet_nur_diesen_schritt() {
    let (anfang, _, _) = sequenzerprojekt("VerlaufOrtFehlt");
    let muster = anfang
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .pattern_ids
        .clone();
    let mut l = Lauf::neu("VerlaufOrtFehlt", &anfang);
    for wunsch in [
        json!({"tat":"musterKlang","muster":muster[0],"an":true}),
        json!({"tat":"musterKlang","muster":muster[1],"an":true}),
        json!({"tat":"musterKlang","muster":muster[0],"aus":true}),
    ] {
        l.tat(wunsch).await;
    }
    let antwort = bearbeiten_fuer_test(
        &l.ordner,
        l.name,
        &json!({"tat":"musterKlang","muster":muster[1],"aus":true}),
        &l.revision,
        ANDERE,
    );
    l.quittung("letzter eigener Klang aus", antwort).await;
    assert!(!l.projekt().extensions.contains_key("musterKlang"));
    assert_eq!((schritte(&l, SITZUNG), schritte(&l, ANDERE)), (3, 1));

    let (lage, absage) = zurueck_roh(&l).await;
    assert_eq!(lage, StatusCode::CONFLICT, "{absage}");
    assert_eq!(absage["code"], "objectChanged");
    assert_eq!((schritte(&l, SITZUNG), schritte(&l, ANDERE)), (2, 1));
    assert!(l.maengel.is_empty(), "{:#?}", l.maengel);
    bearbeitung::vergiss(l.name);
}

/// Ein Fehler der Platte verwirft nichts: Der Schritt bleibt liegen und geht, sobald die Platte wieder will. Den Fehler
/// macht ein Ordner, der an der Stelle des Vorgängers steht.
#[tokio::test]
async fn plattenfehler_laesst_den_schritt_liegen() {
    let (anfang, _, _) = sequenzerprojekt("VerlaufPlatte");
    let mut l = Lauf::neu("VerlaufPlatte", &anfang);
    l.dokument("Muster umbenennen", |p| {
        p.patterns[0].name = "Anders".into()
    })
    .await;
    let vorgaenger = ablage::previous_path(&datei_in(&l.ordner, l.name).unwrap());
    let _ = std::fs::remove_file(&vorgaenger);
    std::fs::create_dir(&vorgaenger).unwrap();

    let (lage, grund) = zurueck_roh(&l).await;
    assert_eq!(lage, StatusCode::INTERNAL_SERVER_ERROR, "{grund}");
    assert_eq!(schritte(&l, SITZUNG), 1, "der Schritt liegt noch da");

    std::fs::remove_dir(&vorgaenger).unwrap();
    assert!(l.fahren("rueckgaengig").await.is_some(), "jetzt geht er");
    assert_eq!(l.projekt().patterns[0].name, anfang.patterns[0].name);
    assert!(l.maengel.is_empty(), "{:#?}", l.maengel);
    bearbeitung::vergiss(l.name);
}
