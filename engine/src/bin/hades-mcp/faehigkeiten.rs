use serde_json::{Value, json};

use crate::{Dienst, Recht};

impl Dienst {
    pub(super) fn read_capabilities(&self, args: &Value) -> Value {
        if args
            .as_object()
            .is_none_or(|fields| fields.keys().any(|field| field != "bereich"))
        {
            return self.live_fehler(
                "faehigkeiten erwartet nur bereich: faehigkeiten.",
                "ungueltig",
            );
        }
        let before = match self.leitung_bild() {
            Ok(picture) => picture,
            Err(error) => return error,
        };
        if before.alter > std::time::Duration::from_secs(2) {
            return self.live_fehler(
                "Der Status ist veraltet; aktive Fähigkeiten sind nicht bestätigt.",
                "veraltet",
            );
        }
        if before.hello.protokoll != crate::ws::PROTOKOLL {
            return self.live_fehler(
                "Engine und Adapter sprechen verschiedene Protokolle.",
                "protokollfehler",
            );
        }
        let targets = match self.motor.hole("/exporte/ziele") {
            Ok(reply) if reply.status == 200 => reply.wert(),
            Ok(reply) => {
                return self.live_fehler(
                    &format!(
                        "Exportziele und Fähigkeiten sind nicht lesbar (HTTP {}).",
                        reply.status
                    ),
                    "abgelehnt",
                );
            }
            Err(error) => return self.motor_fehler("", &error),
        };
        let mut unknown = Vec::new();
        let engine = targets.get("faehigkeiten").filter(|capabilities| {
            capabilities["fassung"] == 1
                && capabilities["protokoll"].as_u64() == Some(u64::from(before.hello.protokoll))
                && capabilities["engineVersion"].as_str() == Some(before.hello.engine_version.as_str())
                && capabilities["grenzen"].is_object()
                && capabilities["renderbudgets"].is_object()
                && capabilities["exportwege"].is_object()
                && capabilities["ressourcen"].is_object()
        }).cloned().unwrap_or_else(|| {
            unknown.push("Die Engine liefert keine passende Fähigkeitsfassung. Ihre Grenzen und Exportwege sind unbekannt; v5 allein genügt nicht.");
            Value::Null
        });
        let stems = match self.motor.hole("/stems-anbieter") {
            Ok(reply) if reply.status == 200 && reply.wert().is_object() => reply.wert(),
            _ => {
                unknown.push(
                    "Aktive Stems-Anbieter sind nicht lesbar; keine Trennfähigkeit bestätigt.",
                );
                Value::Null
            }
        };
        // Ob die Instrumententrennung (UMX-HQ) eingerichtet ist — die Route der Engine liest
        // nur, ob die Dateien da sind; geprüft wird vor jeder Rechnung.
        let instruments = match self.motor.hole("/stems-instrumente-status") {
            Ok(reply) if reply.status == 200 && reply.wert().is_object() => reply.wert(),
            _ => {
                unknown.push(
                    "Die Bereitschaft der Instrumententrennung ist nicht lesbar; keine bestätigt.",
                );
                Value::Null
            }
        };
        // Keine Pfade und keine Dateisummen; den Dateiabgleich rechnet die Oberfläche.
        let runtime = match self.motor.hole("/laufzeit") {
            Ok(reply) if reply.status == 200 && reply.wert().is_object() => {
                let l = reply.wert();
                let m = &l["runtimeManifest"];
                json!({
                    "pid": l["pid"], "engineVersion": l["engineVersion"], "legacy": l["legacy"],
                    "paket": l["runtimeBundle"], "bauprofil": l["buildProfile"],
                    "quellcommit": m["sourceCommit"], "erstellt": m["createdUtc"],
                    "uiNachtrag": m.get("uiPatch").is_some_and(|p| !p.is_null()),
                    "exeImPaket": l["executableInBundle"], "uiImPaket": l["uiDirectoryInBundle"],
                })
            }
            _ => {
                unknown.push("Welche Fassung antwortet, ist nicht lesbar (/laufzeit).");
                Value::Null
            }
        };
        let after = match self.leitung_bild() {
            Ok(picture) => picture,
            Err(error) => return error,
        };
        if before.verbindung != after.verbindung || before.hello.sitzung != after.hello.sitzung {
            return self.live_fehler(
                "Die Engineverbindung wechselte während der Fähigkeitsabfrage; erneut lesen.",
                "verbindung_gewechselt",
            );
        }
        if after.alter > std::time::Duration::from_secs(2) {
            return self.live_fehler(
                "Der Status ist inzwischen veraltet; erneut lesen.",
                "veraltet",
            );
        }
        let rights = if self.beobachter {
            vec![Recht::Lesen.wort()]
        } else {
            self.rechte.liste()
        };
        // Der Beobachter hat keinen Exportweg, auch nicht den Transfer mit Lesebasis.
        let exports: Vec<Value> = self.tools_list()["tools"].as_array().into_iter().flatten()
            .filter(|_| !self.beobachter)
            .filter(|tool| matches!(tool["name"].as_str(), Some("beat_rendern" | "schnitt_export" | "projekt_ausgeben" | "sequenzer_uebergeben")))
            .map(|tool| json!({
                "werkzeug": tool["name"],
                "erlaubt": !self.beobachter && self.rechte.hat(Recht::Exportieren),
                "felder": tool["inputSchema"]["properties"].as_object().map(|fields| fields.keys().collect::<Vec<_>>()),
                "schemaQuelle": "tools/list dieser Adaptersitzung"
            })).collect();
        self.werkzeug_ok("", None, if unknown.is_empty() { "ok" } else { "teilweise" }, json!({
            "protokoll": {"adapter": crate::ws::PROTOKOLL, "engine": before.hello.protokoll},
            "engineVersion": before.hello.engine_version,
            "verbindung": before.verbindung,
            "rechte": rights,
            "beobachter": self.beobachter,
            "engine": engine,
            "adapterGrenzen": {
                "stimmenMaximum": crate::sequenzer::STIMMEN_ENGINE,
                "notenbatch": crate::sequenzer_noten::schema_noten()["properties"]["aenderungen"]["maxItems"],
                "beatRenderTakte": crate::beat_rendern::schema_rendern()["properties"]["takte"],
                "faderMaximumDb": super::FADER_MAX_DB,
                "masterMaximumDb": super::MASTER_MAX_DB,
                "trimMaximumDb": super::TRIM_MAX_DB,
                "eqMaximum": super::EQ_MAX,
                "effektMixMaximum": crate::effekt::MISCHUNG_MAX,
                "effektMixMaximumVerzerrer": crate::effektfolge::VERZERRER_MISCHUNG_MAX,
                "effektMixMaximumBewegung": crate::effektfolge::BEWEGUNG_MISCHUNG_MAX
            },
            "exporte": exports,
            "exportziele": {"beats": targets["beats"], "schnitte": targets["schnitte"], "aufnahmen": targets["aufnahmen"], "vorschau": targets["vorschau"]},
            "stems": stems,
            "stemsInstrumente": instruments,
            "laufzeit": runtime,
            "unbekannt": unknown,
            "hinweis": "Vor Audioexport beide Grenzensätze beachten. Rechte sind keine Ressourcenreservierung; Dateiablage, Deckladen und Anwendung getrennt prüfen."
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{Motor, MotorErgebnis};
    use crate::testhilfe::{Puppenleitung, Puppenmotor, alle_rechte, bild_mit, rechte_ohne, rufe};
    use crate::{Rechte, schloss};
    use std::sync::Arc;
    use std::time::Duration;

    fn targets() -> Value {
        json!({"beats":"C:/test/beats", "schnitte":"C:/test/schnitte", "aufnahmen":"C:/test/takes",
            "faehigkeiten":{"fassung":1,"protokoll":5,"engineVersion":"test", "ressourcen":{"cpuEinheiten":4},
                "grenzen":{"stimmenMaximum":32,"projektPutBytes":16777216,"aktiveEffekteJeRender":32},
                "renderbudgets":{"schnittJobBytes":201326592},
                "exportwege":{"beat":{"format":"wav"},"schnitt":{"stems":true}}}})
    }

    /// Eine `/laufzeit`-Antwort wie aus einem Paket, mit Pfaden.
    fn laufzeit() -> Value {
        json!({"pid":4242,"engineVersion":"test","protocolVersion":5,
            "executable":"C:/geheim/releases/p1/hades-engine.exe","uiDirectory":"C:/geheim/releases/p1/ui",
            "runtimeManifestPath":"C:/geheim/releases/p1/manifest.json",
            "runtimeManifest":{"sourceCommit":"0a1b2c3d","createdUtc":"2026-01-02T03:04:05Z",
                "ui":[{"path":"index.html","sha256":"ab12"}]},
            "legacy":false,"runtimeBundle":"p1","buildProfile":"release","executableBytes":1,
            "executableModifiedUnixMs":2,"executableInBundle":true,"uiDirectoryInBundle":true})
    }

    fn setup(rights: Rechte) -> (Dienst, Arc<Puppenmotor>, Arc<Puppenleitung>) {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet("/exporte/ziele", 200, &targets().to_string());
        motor.antwortet(
            "/stems-anbieter",
            200,
            r#"{"aktiv":false,"anbieter":[{"kennung":"hpss","verfuegbar":true}]}"#,
        );
        motor.antwortet(
            "/stems-instrumente-status",
            200,
            r#"{"anbieter":"umxhq","installiert":false,"aktiv":false}"#,
        );
        motor.antwortet("/laufzeit", 200, &laufzeit().to_string());
        let line = Arc::new(Puppenleitung::neu(bild_mit(2)));
        (
            Dienst::neu(motor.clone(), line.clone(), rights, 4711),
            motor,
            line,
        )
    }

    fn call(service: &Dienst) -> (Value, bool) {
        rufe(service, "zustand", json!({"bereich":"faehigkeiten"}))
    }

    #[test]
    fn mcp_capabilities_schema_bleibt_im_lesenden_zustandswerkzeug() {
        let (service, _, _) = setup(Rechte::vorgabe());
        let tools = service.tools_list();
        let state = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "zustand")
            .unwrap();
        assert_eq!(state["annotations"]["readOnlyHint"], true);
        assert!(
            state["inputSchema"]["properties"]["bereich"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("faehigkeiten"))
        );
        assert_eq!(
            tools["tools"].as_array().unwrap().len(),
            crate::WERKZEUGE.len()
        );
    }

    #[test]
    fn mcp_capabilities_liest_genau_vier_http_wege_und_sendet_keinen_command() {
        let (service, motor, line) = setup(Rechte::vorgabe());
        let (value, error) = call(&service);
        assert!(!error, "{value}");
        assert_eq!(value["status"], "ok");
        assert_eq!(value["rechte"], json!(["lesen"]));
        assert_eq!(value["protokoll"], json!({"adapter":5,"engine":5}));
        assert_eq!(value["engine"]["grenzen"]["stimmenMaximum"], 32);
        assert_eq!(
            value["adapterGrenzen"]["stimmenMaximum"],
            crate::sequenzer::STIMMEN_ENGINE
        );
        assert_eq!(value["adapterGrenzen"]["notenbatch"], 200);
        assert_eq!(value["adapterGrenzen"]["effektMixMaximum"], 0.5);
        assert_eq!(value["adapterGrenzen"]["effektMixMaximumVerzerrer"], 0.8);
        assert_eq!(value["adapterGrenzen"]["effektMixMaximumBewegung"], 1.0);
        assert_eq!(value["exportziele"]["beats"], "C:/test/beats");
        assert_eq!(value["stems"]["aktiv"], false);
        // Die Bereitschaft der Instrumententrennung steht dabei, gelesen, nicht vermutet.
        assert_eq!(value["stemsInstrumente"]["installiert"], false);
        assert!(
            value["exporte"]
                .as_array()
                .unwrap()
                .iter()
                .any(|export| export["werkzeug"] == "sequenzer_uebergeben")
        );
        assert!(
            value["exporte"]
                .as_array()
                .unwrap()
                .iter()
                .all(|export| export["erlaubt"] == false)
        );
        assert_eq!(
            *schloss(&motor.rufe),
            vec![
                ("GET".into(), "/exporte/ziele".into(), String::new()),
                ("GET".into(), "/stems-anbieter".into(), String::new()),
                (
                    "GET".into(),
                    "/stems-instrumente-status".into(),
                    String::new()
                ),
                ("GET".into(), "/laufzeit".into(), String::new()),
            ]
        );
        assert!(line.gesendet().is_empty());
    }

    /// Die Fassung steht dabei — ohne einen Pfad und ohne Dateisummen.
    #[test]
    fn die_antwortende_fassung_steht_ohne_pfade_dabei() {
        let (service, motor, _) = setup(Rechte::vorgabe());
        let (value, error) = call(&service);
        assert!(!error, "{value}");
        let fassung = &value["laufzeit"];
        assert_eq!(fassung["quellcommit"], "0a1b2c3d");
        assert_eq!(fassung["paket"], "p1");
        assert_eq!(fassung["bauprofil"], "release");
        assert_eq!(fassung["uiNachtrag"], false);
        assert_eq!(fassung["uiImPaket"], true);
        let text = fassung.to_string();
        assert!(
            !text.contains("geheim") && !text.contains("sha256"),
            "{text}"
        );
        let mut nachtrag = laufzeit();
        nachtrag["runtimeManifest"]["uiPatch"] = json!({"dateien":["js/index.js"]});
        motor.antwortet("/laufzeit", 200, &nachtrag.to_string());
        assert_eq!(call(&service).0["laufzeit"]["uiNachtrag"], true);
        motor.antwortet("/laufzeit", 404, "nicht gefunden");
        let (value, error) = call(&service);
        assert!(!error, "{value}");
        assert_eq!(value["status"], "teilweise");
        assert!(value["laufzeit"].is_null());
    }

    #[test]
    fn fehlende_trennbereitschaft_ist_unbekannt_statt_bereit() {
        let (service, motor, _) = setup(Rechte::vorgabe());
        motor.antwortet("/stems-instrumente-status", 404, "nicht gefunden");
        let (value, error) = call(&service);
        assert!(!error, "{value}");
        assert_eq!(value["status"], "teilweise");
        assert!(value["stemsInstrumente"].is_null());
        assert_eq!(value["unbekannt"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn mcp_capabilities_ohne_lesen_bleiben_beide_draehte_unberuehrt() {
        let (service, motor, line) = setup(rechte_ohne(Recht::Lesen));
        let (value, error) = call(&service);
        assert!(error);
        assert_eq!(value["status"], "recht_fehlt");
        assert!(schloss(&motor.rufe).is_empty());
        assert!(line.gesendet().is_empty());
    }

    #[test]
    fn mcp_capabilities_exportrecht_und_beobachtersperre_sind_aktiv() {
        let (mut service, _, _) = setup(alle_rechte());
        let (value, error) = call(&service);
        assert!(!error, "{value}");
        assert_eq!(value["rechte"], json!(alle_rechte().liste()));
        assert!(
            value["exporte"]
                .as_array()
                .unwrap()
                .iter()
                .all(|export| export["erlaubt"] == true)
        );
        service.beobachter = true;
        let (value, error) = call(&service);
        assert!(!error, "{value}");
        assert_eq!(value["rechte"], json!(["lesen"]));
        assert_eq!(value["exporte"], json!([]));
    }

    #[test]
    fn mcp_capabilities_altpaket_oder_fremde_fassung_erfinden_keine_grenzen() {
        for capabilities in [
            Value::Null,
            json!({"fassung":2}),
            json!({"fassung":1,"protokoll":6}),
            json!({"fassung":1,"protokoll":5,"engineVersion":"anderes Paket","grenzen":{},"renderbudgets":{},"exportwege":{}}),
        ] {
            let (service, motor, _) = setup(Rechte::vorgabe());
            let mut reply = targets();
            reply["faehigkeiten"] = capabilities;
            motor.antwortet("/exporte/ziele", 200, &reply.to_string());
            let (value, error) = call(&service);
            assert!(!error, "{value}");
            assert_eq!(value["status"], "teilweise");
            assert!(value["engine"].is_null());
            assert_eq!(value["unbekannt"].as_array().unwrap().len(), 1);
        }
    }

    #[test]
    fn mcp_capabilities_stems_absage_ist_unbekannt_statt_verfuegbar() {
        let (service, motor, _) = setup(Rechte::vorgabe());
        motor.antwortet("/stems-anbieter", 404, "nicht gefunden");
        let (value, error) = call(&service);
        assert!(!error, "{value}");
        assert_eq!(value["status"], "teilweise");
        assert!(value["stems"].is_null());
        assert!(value["engine"].is_object());
    }

    #[test]
    fn mcp_capabilities_ungueltig_veraltet_oder_getrennt_starten_keine_http_abfrage() {
        let (service, motor, line) = setup(Rechte::vorgabe());
        let (_, error) = rufe(
            &service,
            "zustand",
            json!({"bereich":"faehigkeiten","aktion":"start"}),
        );
        assert!(error);
        line.aendere(|picture| picture.alter = Duration::from_secs(3));
        let (value, error) = call(&service);
        assert!(error);
        assert_eq!(value["status"], "veraltet");
        line.trenne(crate::ws::LeitungsFehler::Abgerissen);
        assert!(call(&service).1);
        assert!(schloss(&motor.rufe).is_empty());
        assert!(line.gesendet().is_empty());
    }

    struct SwitchingMotor {
        inner: Arc<Puppenmotor>,
        line: Arc<Puppenleitung>,
    }

    impl Motor for SwitchingMotor {
        fn hole(&self, path: &str) -> MotorErgebnis {
            let reply = self.inner.hole(path);
            if path == "/stems-anbieter" {
                self.line.aendere(|picture| picture.verbindung += 1);
            }
            reply
        }

        fn setze(&self, path: &str, body: &str) -> MotorErgebnis {
            self.inner.setze(path, body)
        }
    }

    #[test]
    fn mcp_capabilities_verbindungswechsel_waehrend_http_ist_keine_bestaetigte_auskunft() {
        let (_, motor, line) = setup(Rechte::vorgabe());
        let service = Dienst::neu(
            Arc::new(SwitchingMotor {
                inner: motor,
                line: line.clone(),
            }),
            line,
            Rechte::vorgabe(),
            4711,
        );
        let (value, error) = call(&service);
        assert!(error);
        assert_eq!(value["status"], "verbindung_gewechselt");
        assert!(value.get("engine").is_none());
    }
}
