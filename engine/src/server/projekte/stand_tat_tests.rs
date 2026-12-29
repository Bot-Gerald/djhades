use super::*;
use crate::projekt::TrackContent;
use crate::server::ws::spielwahl::zustand;
use serde_json::{Value, json};

const SITZUNG: Option<u32> = Some(2478);

/// Ein Stück mit einem Charon, auf der Platte.
struct Lauf {
    ordner: crate::testordner::Testordner,
    name: &'static str,
    revision: String,
    charon: String,
}

async fn antwort_von(antwort: Response) -> (StatusCode, Value) {
    let lage = antwort.status();
    let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
        .await
        .expect("Rumpf");
    (lage, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

impl Lauf {
    fn neu(name: &'static str) -> Self {
        let mut alle = vec![vec![vec![false; 16]; 4]; 8];
        alle[0][0][0] = true;
        let mut p = migration::migrate(
            &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
            name,
        )
        .expect("Sequenzerprojekt");
        let e = geraete::tat(
            &mut p,
            &json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
            0x0c4a,
        )
        .expect("Gerät angelegt");
        let ordner = crate::testordner::Testordner::neu(&format!("stand-{}", name.to_lowercase()));
        let revision = anlegen_fuer_test(&ordner, name, &p);
        Self {
            ordner,
            name,
            revision,
            charon: e.felder["geraet"]["id"].as_str().unwrap().to_string(),
        }
    }

    fn projekt(&self) -> Project {
        lies_kanonisch_in(&self.ordner, self.name)
            .expect("lesbar")
            .expect("da")
            .projekt
    }

    /// Eine Tat, die gelingt; ihre Quittung.
    async fn tat(&mut self, wunsch: Value) -> Value {
        let antwort =
            bearbeiten_fuer_test(&self.ordner, self.name, &wunsch, &self.revision, SITZUNG);
        self.gelungen(&wunsch.to_string(), antwort).await
    }

    /// Die Nummer, die das Stück gerade trägt: So nennt die Oberfläche einen Moment.
    fn nummer(&self) -> u64 {
        self.projekt().edit_revision
    }

    /// Der Stand von `nummer`, mit den übrigen Feldern aus `dazu`.
    async fn holen(&mut self, nummer: u64, dazu: Value) -> Value {
        self.tat(hole(nummer, dazu)).await
    }

    async fn absage(&self, wunsch: Value) -> (StatusCode, Value) {
        let antwort =
            bearbeiten_fuer_test(&self.ordner, self.name, &wunsch, &self.revision, SITZUNG);
        antwort_von(antwort).await
    }

    async fn gelungen(&mut self, was: &str, antwort: Response) -> Value {
        let (lage, q) = antwort_von(antwort).await;
        assert_eq!(lage, StatusCode::OK, "{was}: {q}");
        self.revision = q["revision"].as_str().expect("Revision").to_string();
        q
    }

    fn resonanz(&self, wert: f64) -> Value {
        json!({"tat":"geraetWerte","geraet":self.charon,"werte":{"bass":{"filter.resonance":wert}}})
    }

    fn gehoerte_resonanz(&self) -> f64 {
        self.projekt()
            .tracks
            .iter()
            .find_map(|t| match &t.content {
                TrackContent::Instrument { instrument } => {
                    instrument.parameters.get("filter.resonance")?.as_f64()
                }
                _ => None,
            })
            .expect("Resonanz")
    }
}

fn hole(nummer: u64, mut dazu: Value) -> Value {
    dazu["tat"] = json!(TAT);
    dazu["nummer"] = json!(nummer);
    dazu
}

/// Der Ablauf, um den es geht: Der Filter wird in Takt 4 und 8 gestellt, eine Spur in Takt 10 stumm.
#[tokio::test]
async fn ein_takt_von_eben_kommt_feld_fuer_feld_zurueck() {
    let mut l = Lauf::neu("StandHolenTakt");
    let kick = l.projekt().global_sequencer.unwrap().track_ids[0].clone();
    let anfang = l.projekt();
    let w = l.resonanz(0.3);
    l.tat(w).await;
    let nach_takt_4 = l.projekt();
    let w = l.resonanz(0.8);
    l.tat(w).await;
    l.tat(json!({"tat":"seqMix","spuren":{(kick.0.as_str()):{"stumm":true}}}))
        .await;
    let heute = l.projekt();
    let davor = l.revision.clone();

    let q = l
        .holen(nach_takt_4.edit_revision, json!({"vorMs":24_300}))
        .await;
    let inhalt = bearbeitung::inhalt;
    assert_eq!(inhalt(&l.projekt()), inhalt(&nach_takt_4));
    assert_eq!(q["schritte"], 2);
    assert_eq!(q["schritt"], "So war es vor 0:24");
    assert_eq!(q["bearbeitung"], "gemerkt");
    assert_eq!(q["rueckgaengig"], 4);
    assert_eq!(q["aenderung"]["vorher"], json!(davor));
    assert_eq!(q["aenderung"]["nachher"], json!(l.revision));
    assert_eq!(l.nummer(), heute.edit_revision + 1);

    // Der nächste Klick springt woandershin. Er liegt nicht auf dem ersten, er löst ihn ab.
    let q = l.holen(anfang.edit_revision, json!({"vorMs":31_000})).await;
    assert_eq!(inhalt(&l.projekt()), inhalt(&anfang));
    assert_eq!(q["rueckgaengig"], 4);
    let zwischen = l.nummer();

    let q = l.tat(json!({"tat":"rueckgaengig"})).await;
    assert_eq!(q["schritt"], "So war es vor 0:31");
    assert_eq!(
        inhalt(&l.projekt()),
        inhalt(&heute),
        "ein Zurück führt ins Jetzt"
    );

    let q = l.holen(zwischen, json!({})).await;
    assert_eq!(q["schritt"], "So war es");
    assert_eq!(inhalt(&l.projekt()), inhalt(&anfang));
    bearbeitung::vergiss(l.name);
}

/// Er dreht noch weiter: Den Wert mitten im Zug kennt nur die Oberfläche.
#[tokio::test]
async fn ein_wert_mitten_im_zug_kommt_mit() {
    let mut l = Lauf::neu("StandHolenZug");
    let w = l.resonanz(0.2);
    l.tat(w).await;
    let im_zug = l.nummer();
    let w = l.resonanz(0.9);
    l.tat(w).await;
    l.holen(im_zug, json!({})).await;
    assert_eq!(l.gehoerte_resonanz(), 0.2, "Kontrolle");
    let hand = l.resonanz(0.55);
    l.holen(im_zug, json!({"werte":[hand]})).await;
    assert_eq!(l.gehoerte_resonanz(), 0.55);
    l.tat(json!({"tat":"rueckgaengig"})).await;
    assert_eq!(l.gehoerte_resonanz(), 0.9);
    bearbeitung::vergiss(l.name);
}

/// EQ, Filter und Effektregler gehen denselben Weg: Ihr Wert mitten im Zug steht danach in der Spur, und nur er. Eine Fahrt an
/// diesem Regler geht mit aus, wie beim Loslassen.
#[tokio::test]
async fn ein_kanalwert_mitten_im_zug_kommt_mit() {
    use crate::projekt::{AutomationLane, AutomationMode, AutomationPoint, MusicalTime};
    let mut l = Lauf::neu("StandHolenKanal");
    let mut p = l.projekt();
    let bass = p.global_sequencer.as_ref().unwrap().track_ids[3].clone();
    let spur = |p: &Project| {
        p.tracks
            .iter()
            .find(|t| t.id == bass)
            .unwrap()
            .channel
            .clone()
    };
    let echo = crate::projekt::Effect {
        id: ObjectId("effekt:echo".into()),
        kind: crate::projekt::EffectKind::Echo,
        enabled: true,
        bypassed: false,
        mix: 0.2,
        beats: 0.75,
        length: 2.0,
        damping: 0.5,
        parameters: crate::projekt::Parameters::new(),
    };
    p.tracks
        .iter_mut()
        .find(|t| t.id == bass)
        .unwrap()
        .channel
        .effects
        .push(echo);
    for regler in ["mix", "damping"] {
        let id = ObjectId(format!("bahn:{regler}"));
        p.patterns[0].automation_ids.push(id.clone());
        p.automation.push(AutomationLane {
            points: vec![AutomationPoint {
                id: ObjectId(format!("{}:0", id.0)),
                at: MusicalTime::ZERO,
                value: 0.5,
                curve: "linear".into(),
            }],
            id,
            target_id: bass.clone(),
            effect_id: Some(ObjectId("effekt:echo".into())),
            parameter: regler.into(),
            enabled: true,
            mode: AutomationMode::Read,
            rhythmus: None,
        });
    }
    let fahren = |p: &Project| -> Vec<bool> { p.automation.iter().map(|b| b.enabled).collect() };
    p.edit_revision += 1;
    l.revision = schreibe_fuer_test(&l.ordner, l.name, &p, &l.revision);
    let davor = spur(&l.projekt());
    let jetzt = l.nummer();
    l.holen(
        jetzt,
        json!({"werte":[
            {"tat":KANALWERT,"spur":bass,"eq":{"hoch":0.1},"filter":-0.4,"pegelDb":-7.5},
            {"tat":KANALWERT,"spur":bass,"effekt":"effekt:echo","regler":{"mix":0.65},
                "fahrtenAus":["bahn:mix","bahn:damping","fort"]}]}),
    )
    .await;
    let mut soll = davor.clone();
    soll.eq[2] = 0.1;
    soll.filter.position = -0.4;
    soll.gain_db = -7.5;
    soll.effects[0].mix = 0.65;
    assert_eq!(spur(&l.projekt()), soll);
    assert_eq!(fahren(&l.projekt()), [false, true], "nur ihr Regler");
    l.tat(json!({"tat":"rueckgaengig"})).await;
    assert_eq!(spur(&l.projekt()), davor);
    assert_eq!(fahren(&l.projekt()), [true, true]);

    let jetzt = l.nummer();
    for schlecht in [
        json!({"tat":KANALWERT,"spur":"fort","filter":0.1}),
        json!({"tat":KANALWERT,"spur":bass,"effekt":"fort","regler":{"mix":0.1}}),
        json!({"tat":KANALWERT,"spur":bass,"filter":7.0}),
        json!({"tat":KANALWERT,"spur":bass,"filter":"auf"}),
    ] {
        let (lage, q) = l.absage(hole(jetzt, json!({"werte":[schlecht]}))).await;
        assert_eq!(lage, StatusCode::UNPROCESSABLE_ENTITY, "{q}");
    }
    assert_eq!(spur(&l.projekt()), davor);
    bearbeitung::vergiss(l.name);
}

/// Zeit, Rückkopplung und Raumgröße stehen in Feldern des Effekts, eine Schrittzahl ist ganz, und ein Schritt des Takttors ist ein
/// Kode: Jeder Regler landet dort, wo ihn das Klangladen sucht. Was es ablehnt, kommt darum gar nicht erst hinein.
#[tokio::test]
async fn zeit_und_rueckkopplung_eines_echos_kommen_ins_feld_und_nie_ein_effekt_den_das_klangladen_ablehnt()
 {
    use crate::projekt::{Effect, EffectKind, effekt_parameter::default_effekt_parameter};
    let mut l = Lauf::neu("StandHolenEcho");
    let mut p = l.projekt();
    let bass = p.global_sequencer.as_ref().unwrap().track_ids[3].clone();
    let effekt = |id: &str, kind: EffectKind| Effect {
        id: ObjectId(id.into()),
        kind,
        enabled: true,
        bypassed: false,
        mix: 0.3,
        beats: if kind == EffectKind::Echo { 0.75 } else { 1.0 },
        length: 0.5,
        damping: 0.5,
        parameters: default_effekt_parameter(kind),
    };
    p.tracks
        .iter_mut()
        .find(|t| t.id == bass)
        .unwrap()
        .channel
        .effects = vec![
        effekt("fx:echo", EffectKind::Echo),
        effekt("fx:hall", EffectKind::Hall),
        effekt("fx:tor", EffectKind::Gate),
    ];
    p.edit_revision += 1;
    l.revision = schreibe_fuer_test(&l.ordner, l.name, &p, &l.revision);
    let folge = |p: &Project| {
        p.tracks
            .iter()
            .find(|t| t.id == bass)
            .unwrap()
            .channel
            .effects
            .clone()
    };
    let davor = folge(&l.projekt());
    let jetzt = l.nummer();
    let regler =
        |id: &str, werte: Value| json!({"tat":KANALWERT,"spur":bass,"effekt":id,"regler":werte});
    let schritt = (4 << 15) | (50 << 8) | (40 << 1) | 1;
    l.holen(
        jetzt,
        json!({"werte":[
            regler("fx:echo", json!({"length":0.8})),
            regler("fx:echo", json!({"beats":1.5,"damping":0.2})),
            regler("fx:hall", json!({"length":0.9})),
            regler("fx:tor", json!({"stepCount":12,"depth":0.4})),
            regler("fx:tor", json!({"step":schritt}))]}),
    )
    .await;
    let mut soll = davor.clone();
    (soll[0].length, soll[0].beats, soll[0].damping) = (0.8, 1.5, 0.2);
    soll[1].length = 0.9;
    soll[2].parameters.insert("stepCount".into(), json!(12));
    soll[2].parameters.insert("depth".into(), json!(0.4));
    soll[2].parameters.get_mut("steps").unwrap()[4] = json!({"level":0.5,"length":0.4,"tie":true});
    assert_eq!(folge(&l.projekt()), soll);
    // Dieselbe Prüfung wie im Klangladen (`seq_klangladen`).
    crate::server::effektfolgen::gespeicherte_livewerte(&folge(&l.projekt())).expect("es lädt");
    l.tat(json!({"tat":"rueckgaengig"})).await;
    assert_eq!(folge(&l.projekt()), davor);

    let jetzt = l.nummer();
    for (schlecht, grund) in [
        (regler("fx:echo", json!({"cutoffHz":900})), "gehört nicht"),
        (regler("fx:echo", json!({"laune":1})), "laune"),
        (regler("fx:hall", json!({"beats":1})), "gehört nicht"),
        // Acht Schläge bei 120 BPM sind vier Sekunden, der Ring des Echos fasst zwei.
        (regler("fx:echo", json!({"beats":8})), "4.00 s"),
        (regler("fx:tor", json!({"stepCount":12.5})), "stepCount"),
    ] {
        let (lage, q) = l.absage(hole(jetzt, json!({"werte":[schlecht]}))).await;
        assert_eq!(lage, StatusCode::UNPROCESSABLE_ENTITY, "{schlecht}");
        let satz = q["message"].as_str().unwrap();
        assert!(satz.contains(grund), "{satz}");
    }
    assert_eq!(folge(&l.projekt()), davor, "die Datei ist unberührt");
    bearbeitung::vergiss(l.name);
}

#[tokio::test]
async fn ein_regler_der_schon_so_steht_haelt_den_moment_nicht_auf() {
    let mut l = Lauf::neu("StandHolenSchonSo");
    let filter = |wert: f64| json!({"tat":"seqMix","regler":{"clubfilter.position":wert}});
    l.tat(filter(0.3)).await;
    let damals = l.projekt();
    let w = l.resonanz(0.9);
    l.tat(w).await;
    let hand = l.resonanz(0.4);
    l.holen(damals.edit_revision, json!({"werte":[filter(0.3), hand]}))
        .await;
    assert_eq!(l.gehoerte_resonanz(), 0.4, "der Rest kommt trotzdem mit");
    l.holen(damals.edit_revision, json!({"werte":[filter(0.3)]}))
        .await;
    assert_eq!(
        bearbeitung::inhalt(&l.projekt()),
        bearbeitung::inhalt(&damals)
    );
    // Kontrolle: Allein geschickt sagt die Mixtat weiter ab, und eine andere Absage hält den Moment auf.
    let (lage, q) = l.absage(filter(0.3)).await;
    assert_eq!(lage, StatusCode::UNPROCESSABLE_ENTITY, "{q}");
    let fremd = json!({"tat":"seqMix","regler":{"clubfilter.laune":0.3}});
    let (lage, _) = l
        .absage(hole(damals.edit_revision, json!({"werte":[fremd]})))
        .await;
    assert_eq!(lage, StatusCode::UNPROCESSABLE_ENTITY);
    bearbeitung::vergiss(l.name);
}

/// Eine Kette ohne Glied bleibt aus.
#[tokio::test]
async fn das_muster_von_damals_kommt_mit() {
    let mut l = Lauf::neu("StandHolenMuster");
    let ids = zustand(&l.projekt(), None).unwrap().pattern_ids.clone();
    let damals = l.nummer();
    l.tat(
        json!({"tat":"musterWahl","seqDeck":null,"gewaehlt":ids[2],"spielt":ids[2],"kette":false}),
    )
    .await;
    let w = l.resonanz(0.7);
    l.tat(w).await;
    l.holen(damals, json!({"muster":ids[5],"kette":true})).await;
    let wahl = |p: &Project| {
        let z = zustand(p, None).unwrap();
        (
            z.selected_pattern_id.clone(),
            z.playing_pattern_id.clone(),
            z.chain_enabled,
        )
    };
    assert_eq!(wahl(&l.projekt()), (ids[5].clone(), ids[5].clone(), false));
    l.tat(json!({"tat":"rueckgaengig"})).await;
    assert_eq!(wahl(&l.projekt()), (ids[2].clone(), ids[2].clone(), false));
    assert_eq!(l.gehoerte_resonanz(), 0.7);
    bearbeitung::vergiss(l.name);
}

/// Ganz oder gar nicht: Jede Absage lässt Datei und Verlauf, wie sie sind, und nennt den Grund. Und wer den Stand von jetzt
/// holt, schreibt nichts.
#[tokio::test]
async fn eine_absage_aendert_nichts_und_nennt_den_grund() {
    let mut l = Lauf::neu("StandHolenAbsage");
    let anfang = l.nummer();
    let w = l.resonanz(0.3);
    l.tat(w).await;
    let danach = l.nummer();
    let vorher = bearbeitung::stats(l.name, SITZUNG);

    let q = l.holen(danach, json!({"vorMs":100})).await;
    assert_eq!(q["bearbeitung"], "nichts");
    assert_eq!(q["schritt"], Value::Null);
    assert_eq!(bearbeitung::stats(l.name, SITZUNG), vorher);

    for dazu in [
        json!({"werte":[{"tat":"geraetWerte","geraet":"fort","werte":{"bass":{"x":1}}}]}),
        json!({"muster":"fort"}),
    ] {
        let (lage, q) = l.absage(hole(anfang, dazu.clone())).await;
        assert_eq!(lage, StatusCode::UNPROCESSABLE_ENTITY, "{dazu}");
        assert_eq!(q["code"], "notApplicable", "{dazu}");
        let satz = q["message"].as_str().unwrap();
        assert!(
            satz.starts_with("Dieser Takt lässt sich nicht zurückholen: "),
            "{satz}"
        );
    }
    let (lage, _) = l.absage(hole(anfang + 100, json!({}))).await;
    assert_eq!(
        lage,
        StatusCode::UNPROCESSABLE_ENTITY,
        "diese Nummer gab es nie"
    );
    let veraltet = bearbeiten_fuer_test(
        &l.ordner,
        l.name,
        &hole(anfang, json!({})),
        "veraltet",
        SITZUNG,
    );
    let (lage, q) = antwort_von(veraltet).await;
    assert_eq!((lage, &q["konflikt"]), (StatusCode::CONFLICT, &json!(true)));

    // Eine Änderung, die sich nicht umkehren lässt, liegt dazwischen.
    bearbeitung::vergiss(l.name);
    let (lage, q) = l.absage(hole(anfang, json!({}))).await;
    assert_eq!(lage, StatusCode::UNPROCESSABLE_ENTITY);
    let satz = q["message"].as_str().unwrap();
    assert!(satz.contains("nicht zurückrechnen"), "{satz}");
    assert_eq!(
        lies_kanonisch_in(&l.ordner, l.name)
            .unwrap()
            .unwrap()
            .revision,
        l.revision,
        "die Datei ist unberührt"
    );
}

/// Der Rumpf am Draht: Was fehlt oder fremd ist, wird abgelehnt, bevor etwas gelesen ist.
#[test]
fn der_rumpf_wird_geprueft() {
    for gut in [
        json!({"nummer":0}),
        json!({"nummer":7,"vorMs":null,"werte":null,"muster":null,"kette":null}),
        json!({"nummer":7,"vorMs":24000,"werte":[{"tat":"seqMix"},{"tat":"geraetWerte"},{"tat":KANALWERT}],
            "muster":"m","kette":true}),
    ] {
        assert!(wunsch(&gut).is_some(), "{gut}");
    }
    for schlecht in [
        json!({}),
        json!({"nummer":-1}),
        json!({"nummer":1.5}),
        json!({"nummer":1,"vorMs":-1}),
        json!({"nummer":1,"werte":{}}),
        json!({"nummer":1,"werte":[{"tat":"geraetEntfernen"}]}),
        json!({"nummer":1,"muster":3}),
        json!({"nummer":1,"kette":"ja"}),
    ] {
        assert!(wunsch(&schlecht).is_none(), "{schlecht}");
    }
    assert_eq!(titel(None), "So war es");
    assert_eq!(titel(Some(24_300)), "So war es vor 0:24");
    assert_eq!(titel(Some(59_600)), "So war es vor 1:00");
}
