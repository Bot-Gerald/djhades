//! Wiederanmeldung am eigenen Verlaufsfach.

use crate::testhilfe::{Puppenleitung, Puppenmotor, bild_mit, rufe};
use serde_json::json;
use std::sync::Arc;

#[test]
fn mcp_neustart_verwendet_dasselbe_verlaufsfach_und_ein_zweiter_adapter_ein_eigenes() {
    let motor = Arc::new(Puppenmotor::default());
    motor.antwortet_mit_revision(
        "format=kanonisch",
        200,
        r#"{"globalSequencer":{"id":"global","state":{"patternIds":[]}}}"#,
        "r2",
    );
    motor.antwortet("format=bearbeitung", 200,
        r#"{"revision":"r2","rueckgaengig":1,"wiederholen":0,"verlauf":[{"nr":1,"marke":"Spur angelegt"}]}"#);
    let mut sessions = Vec::new();
    for extra in [vec![], vec![], vec!["--sitzung".into(), "77".into()]] {
        let mut args = vec!["--rechte".into(), "lesen,bearbeiten".into()];
        args.extend(extra);
        let start = crate::argumente_lesen(&args).unwrap().unwrap();
        sessions.push(start.sitzung);
        // Je Iteration entsteht ein neuer Dienst mit neuem Live-Draht, wie beim
        // Neustart. Das Verlaufsfach bleibt an allen HTTP-Wegen dasselbe.
        let service = crate::Dienst::neu(
            motor.clone(),
            Arc::new(Puppenleitung::neu(bild_mit(2))),
            start.rechte,
            start.sitzung,
        );
        let (answer, error) = rufe(
            &service,
            "sequenzer_projekt",
            json!({"aktion":"verlauf","projekt":"Set"}),
        );
        assert!(!error, "{answer}");
        assert_eq!(answer["verlauf"][0]["marke"], "Spur angelegt");
    }
    assert_eq!(sessions[0], sessions[1]);
    assert_ne!(sessions[0], sessions[2]);
    let calls = motor.rufe.lock().unwrap();
    let paths: Vec<_> = calls
        .iter()
        .filter(|(_, path, _)| path.contains("format=bearbeitung"))
        .map(|(_, path, _)| path)
        .collect();
    assert_eq!(paths[0], paths[1]);
    assert!(paths[2].contains("sitzung=77"));
}

#[test]
fn ungueltige_sitzung_sagt_vor_jedem_drahtzugriff_ab() {
    for value in ["0", "-1", "4294967296", "1.5", "fremd", ""] {
        let error = crate::argumente_lesen(&["--sitzung".into(), value.into()])
            .err()
            .unwrap();
        assert!(error.contains("--sitzung braucht"), "{value}: {error}");
    }
    assert!(crate::argumente_lesen(&["--sitzung".into()]).is_err());
    assert_eq!(
        crate::argumente_lesen(&["--sitzung".into(), u32::MAX.to_string()])
            .unwrap()
            .unwrap()
            .sitzung,
        u32::MAX
    );
}
