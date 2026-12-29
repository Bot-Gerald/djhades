//! Das Ergebnis eines Falls der Referenzaufnahme.
//!
//! Ein Fall endet in [`Ergebnis::erwarte_bestanden`] oder — für eine Kontrolle — in
//! [`Ergebnis::erwarte_gefallen`]. Beide legen das Ergebnis als JSON offen: in der
//! Panikmeldung, und mit `HADES_PROBE_ARTEFAKTE=<Ordner>` zusätzlich als kleine Datei
//! dort. Rohdaten legt nichts ab; sie sind mit Seed und Parametern neu erzeugbar.

use serde_json::{Value, json};

use super::vertrag::VERTRAG;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    Bestanden,
    Gefallen,
    NichtAusgefuehrt,
}

impl Status {
    fn text(self) -> &'static str {
        match self {
            Self::Bestanden => "pass",
            Self::Gefallen => "fail",
            Self::NichtAusgefuehrt => "not_run",
        }
    }
}

/// Ein Messwert mit seiner Erwartung.
#[derive(Debug, Clone)]
pub(super) struct Messwert {
    pub(super) name: String,
    /// `None`: nicht gemessen (mit Grund im Hinweis).
    pub(super) ist: Option<f64>,
    pub(super) grenze: Option<f64>,
    /// `<=`, `>=`, `==`, `info` (protokolliert, nicht bewertet).
    pub(super) vergleich: &'static str,
    pub(super) einheit: &'static str,
    pub(super) ok: bool,
    pub(super) hinweis: Option<String>,
}

impl Messwert {
    fn json(&self) -> Value {
        let endlich = |x: f64| x.is_finite().then_some(x);
        json!({
            "name": self.name,
            "ist": self.ist.and_then(endlich),
            "ist_text": self.ist.filter(|x| !x.is_finite()).map(|x| format!("{x}")),
            "vergleich": self.vergleich,
            "grenze": self.grenze.and_then(endlich),
            "einheit": self.einheit,
            "ok": self.ok,
            "hinweis": self.hinweis,
        })
    }
}

/// Ein Fall der Referenzaufnahme.
#[derive(Debug)]
pub(super) struct Ergebnis {
    test_id: &'static str,
    /// Zu welchem Bereich der Fall gehört: `CALLBACK` (der Callback), `CLIP` und `RATE` (der
    /// Exportweg, [`Ergebnis::exportweg`]).
    bereich: &'static str,
    /// Läuft der Fall am Exportweg statt am Callback? Nur die Beschreibung des Prüflings
    /// im JSON hängt daran.
    exportweg: bool,
    /// Läuft der Fall an einem Baustein ohne Callback, Export und Gerät? Dann beschreibt
    /// das JSON ihn so.
    baustein: bool,
    /// Läuft der Fall am Deck (`deck/player.rs`) ohne Callback und Mixer?
    deck: bool,
    fall: String,
    pipeline_id: String,
    rate: u32,
    geraet_kanaele: usize,
    kanaele: usize,
    blockplan: String,
    frames: usize,
    seed: u64,
    quellen: Vec<(String, String)>,
    bloecke: Vec<usize>,
    ereignisse: Vec<(usize, String)>,
    messwerte: Vec<Messwert>,
    hinweise: Vec<String>,
}

impl Ergebnis {
    pub(super) fn neu(test_id: &'static str, fall: &str, pipeline_id: &str) -> Self {
        Self {
            test_id,
            bereich: "CALLBACK",
            exportweg: false,
            baustein: false,
            deck: false,
            fall: fall.to_string(),
            pipeline_id: pipeline_id.to_string(),
            rate: 0,
            geraet_kanaele: 0,
            kanaele: 0,
            blockplan: String::new(),
            frames: 0,
            seed: super::vertrag::SEED,
            quellen: Vec::new(),
            bloecke: Vec::new(),
            ereignisse: Vec::new(),
            messwerte: Vec::new(),
            hinweise: Vec::new(),
        }
    }

    /// Der Fall gehört zu `bereich` und läuft am Exportweg (`schnitt::exportiere_mit_abbruch`),
    /// nicht am Callback: Bereich und Beschreibung des Prüflings stehen so im Ergebnis.
    pub(super) fn exportweg(mut self, bereich: &'static str) -> Self {
        self.bereich = bereich;
        self.exportweg = true;
        self
    }

    pub(super) fn bereich(mut self, bereich: &'static str) -> Self {
        self.bereich = bereich;
        self
    }

    /// Der Fall gehört zu `bereich` und läuft an einem Baustein, ohne Callback, Export
    /// und Gerät: Bereich und Beschreibung des Prüflings stehen so im Ergebnis.
    pub(super) fn baustein(mut self, bereich: &'static str) -> Self {
        self.bereich = bereich;
        self.baustein = true;
        self
    }

    /// Der Fall gehört zu `bereich` und läuft am Deck (`deck/player.rs`: Lesezeiger, Wandlerkern, Dehner),
    /// Frame für Frame, ohne Callback, Mixer, Export und Gerät: Bereich und Beschreibung des Prüflings stehen so im
    /// Ergebnis.
    pub(super) fn deck(mut self, bereich: &'static str) -> Self {
        self.bereich = bereich;
        self.deck = true;
        self
    }

    /// Gerät und Lauf: Rate, Gerätekanäle, aktive Kanäle, Blockplan, Länge, Blockverteilung.
    pub(super) fn lauf(
        &mut self,
        rate: u32,
        geraet_kanaele: usize,
        kanaele: usize,
        blockplan: &str,
        frames: usize,
        bloecke: &[usize],
    ) {
        self.rate = rate;
        self.geraet_kanaele = geraet_kanaele;
        self.kanaele = kanaele;
        self.blockplan = blockplan.to_string();
        self.frames = frames;
        self.bloecke = bloecke.to_vec();
    }

    pub(super) fn quelle(&mut self, name: &str, hash_hex: &str) {
        self.quellen.push((name.to_string(), hash_hex.to_string()));
    }

    pub(super) fn ereignis(&mut self, frame: usize, name: &str) {
        self.ereignisse.push((frame, name.to_string()));
    }

    pub(super) fn hinweis(&mut self, text: impl Into<String>) {
        self.hinweise.push(text.into());
    }

    fn messwert(
        &mut self,
        name: &str,
        ist: f64,
        grenze: Option<f64>,
        vergleich: &'static str,
        einheit: &'static str,
        ok: bool,
    ) {
        self.messwerte.push(Messwert {
            name: name.to_string(),
            ist: Some(ist),
            grenze,
            vergleich,
            einheit,
            ok,
            hinweis: None,
        });
    }

    /// Der Messwert darf höchstens `grenze` sein. Ein NaN besteht nie.
    pub(super) fn pruefe_max(&mut self, name: &str, ist: f64, grenze: f64, einheit: &'static str) {
        self.messwert(name, ist, Some(grenze), "<=", einheit, ist <= grenze);
    }

    /// Der Messwert muss mindestens `grenze` sein.
    pub(super) fn pruefe_min(&mut self, name: &str, ist: f64, grenze: f64, einheit: &'static str) {
        self.messwert(name, ist, Some(grenze), ">=", einheit, ist >= grenze);
    }

    /// Eine Zählung muss genau `soll` sein.
    pub(super) fn pruefe_gleich(&mut self, name: &str, ist: f64, soll: f64, einheit: &'static str) {
        self.messwert(name, ist, Some(soll), "==", einheit, ist == soll);
    }

    /// Eine Aussage, die wahr sein muss; `ist` ist 1 oder 0.
    pub(super) fn pruefe_wahr(&mut self, name: &str, bedingung: bool, hinweis: &str) {
        self.messwerte.push(Messwert {
            name: name.to_string(),
            ist: Some(f64::from(u8::from(bedingung))),
            grenze: Some(1.0),
            vergleich: "==",
            einheit: "",
            ok: bedingung,
            hinweis: Some(hinweis.to_string()),
        });
    }

    /// Ein Wert, der protokolliert und nicht bewertet wird (Betrag und Phase je Stufe).
    pub(super) fn protokoll(&mut self, name: &str, ist: f64, einheit: &'static str) {
        self.messwert(name, ist, None, "info", einheit, true);
    }

    pub(super) fn nicht_gemessen(&mut self, name: &str, grund: &str) {
        self.messwerte.push(Messwert {
            name: name.to_string(),
            ist: None,
            grenze: None,
            vergleich: "info",
            einheit: "",
            ok: false,
            hinweis: Some(grund.to_string()),
        });
    }

    /// Der gemessene Wert eines Messwerts. Für Aussagen über ein Ergebnis („an dieser Stelle
    /// ist der Fall grün“).
    pub(super) fn wert(&self, name: &str) -> Option<f64> {
        self.messwerte
            .iter()
            .find(|m| m.name == name)
            .and_then(|m| m.ist)
    }

    pub(super) fn status(&self) -> Status {
        if self.messwerte.is_empty() || self.messwerte.iter().any(|m| m.ist.is_none()) {
            Status::NichtAusgefuehrt
        } else if self.messwerte.iter().all(|m| m.ok) {
            Status::Bestanden
        } else {
            Status::Gefallen
        }
    }

    /// Der Datensatz als JSON.
    pub(super) fn zu_json(&self) -> Value {
        let (min, max) = (
            self.bloecke.iter().min().copied(),
            self.bloecke.iter().max().copied(),
        );
        json!({
            "test_id": self.test_id,
            "bereich": self.bereich,
            "fall": self.fall,
            "pipeline_id": self.pipeline_id,
            "vertrag": VERTRAG,
            "status": self.status().text(),
            "basis_commit": std::env::var("HADES_QUELLCOMMIT").ok(),
            "basis_commit_grund": "im Test nicht bekannt; HADES_QUELLCOMMIT setzen, um ihn zu tragen",
            "exe_ui_manifest": null,
            "exe_ui_manifest_grund": if self.deck {
                "Rust-Test am Deck (deck/player.rs), keine EXE, kein Callback und keine UI beteiligt"
            } else if self.baustein {
                "Rust-Test am Baustein (audio/dsp/wandler.rs), keine EXE und keine UI beteiligt"
            } else if self.exportweg {
                "Rust-Test am Exportweg (schnitt::exportiere_mit_abbruch), keine EXE und keine UI beteiligt"
            } else {
                "Rust-Test am Produktions-Callback, keine EXE und keine UI beteiligt"
            },
            "geraet": {
                "abtastrate_hz": self.rate,
                "geraete_kanaele": self.geraet_kanaele,
                "format": "f32",
                "ausgabe": if self.deck {
                    "kein Gerät; das Deck rechnet Frames im Speicher"
                } else if self.baustein {
                    "kein Gerät; der Baustein rechnet Frames im Speicher"
                } else if self.exportweg {
                    "kein Gerät; Offline-Export in eine kleine Testdatei, die der Test selbst löscht"
                } else {
                    "keine Soundkarte; Ringe und Callback wie im Betrieb"
                },
            },
            "aktive_kanaele": self.kanaele,
            "seed": format!("{:#018x}", self.seed),
            "quellen": self.quellen.iter().map(|(n, h)| json!({"name": n, "hash_fnv1a64": h})).collect::<Vec<_>>(),
            "blockplan": {
                "name": self.blockplan,
                "effektive_bloecke": self.bloecke.len(),
                "kleinster": min,
                "groesster": max,
                "erste": self.bloecke.iter().take(24).collect::<Vec<_>>(),
            },
            "frames": self.frames,
            "ereignisse": self.ereignisse.iter().map(|(f, n)| json!({"frame": f, "name": n})).collect::<Vec<_>>(),
            "messwerte": self.messwerte.iter().map(Messwert::json).collect::<Vec<_>>(),
            "hinweise": self.hinweise,
            "rohdaten": null,
            "rohdaten_grund": "nicht abgelegt: mit Seed, Quellhashes und Parametern jederzeit neu erzeugbar",
        })
    }

    /// Legt das Ergebnis ab, wenn `HADES_PROBE_ARTEFAKTE` einen Ordner nennt.
    fn artefakt_ablegen(&self) {
        if let Ok(ordner) = std::env::var("HADES_PROBE_ARTEFAKTE") {
            self.artefakt_ablegen_in(&ordner);
        }
    }

    /// Legt das Ergebnis als kleine JSON-Datei in `ordner` ab. Nur das Ergebnis, nie
    /// Rohdaten — die sind mit Seed und Parametern neu erzeugbar.
    fn artefakt_ablegen_in(&self, ordner: &str) {
        let sauber = |s: &str| -> String {
            s.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        };
        let name = format!(
            "{}__{}__{}.json",
            sauber(&self.pipeline_id),
            sauber(self.test_id),
            sauber(&self.fall)
        );
        let pfad = std::path::Path::new(ordner).join(name);
        if let Err(fehler) = std::fs::create_dir_all(ordner).and_then(|()| {
            std::fs::write(
                &pfad,
                serde_json::to_vec_pretty(&self.zu_json()).unwrap_or_default(),
            )
        }) {
            eprintln!(
                "CALLBACK: Ergebnis nicht abgelegt ({}): {fehler}",
                pfad.display()
            );
        }
    }

    pub(super) fn erwarte_bestanden(self) {
        self.artefakt_ablegen();
        let json = serde_json::to_string_pretty(&self.zu_json()).unwrap_or_default();
        assert_eq!(
            self.status(),
            Status::Bestanden,
            "{} {} [{}] ist nicht bestanden:\n{json}",
            self.test_id,
            self.fall,
            self.pipeline_id
        );
        // Mit `--nocapture` bleibt der Beleg sichtbar: ein Satz, nicht das ganze JSON — dazu
        // die protokollierten Werte, die niemand bewertet.
        let protokoll: Vec<String> = self
            .messwerte
            .iter()
            .filter(|m| m.vergleich == "info")
            .filter_map(|m| m.ist.map(|x| format!("{}={x:.6}", m.name)))
            .collect();
        println!(
            "{} {} {} [{}]: bestanden, {} Messwerte; protokolliert: {}",
            self.bereich,
            self.test_id,
            self.fall,
            self.pipeline_id,
            self.messwerte.len(),
            protokoll.join(", ")
        );
    }

    /// Wie [`Ergebnis::erwarte_bestanden`], nur ohne sofort zu panikken: Ein Fall, der nicht
    /// besteht, wandert als JSON in `gefallen`, damit ein Test mehrere Fälle zeigen kann —
    /// alle roten auf einmal statt immer nur den ersten. Der Aufrufer prüft am Ende, dass die
    /// Sammlung leer ist ([`melde_gefallene`]).
    pub(super) fn sammle(self, gefallen: &mut Vec<String>) {
        if self.status() == Status::Bestanden {
            self.erwarte_bestanden();
        } else {
            self.artefakt_ablegen();
            let json = serde_json::to_string_pretty(&self.zu_json()).unwrap_or_default();
            gefallen.push(format!(
                "{} {} {} [{}] ist nicht bestanden:\n{json}",
                self.bereich, self.test_id, self.fall, self.pipeline_id
            ));
        }
    }

    /// Kontrolle: Der Fall muss rot werden, und zwar an den genannten Messwerten. Eine
    /// Kontrolle, die an etwas anderem anschlägt oder gar nicht, belegt nichts.
    pub(super) fn erwarte_gefallen(self, an: &[&str]) {
        self.artefakt_ablegen();
        let json = serde_json::to_string_pretty(&self.zu_json()).unwrap_or_default();
        assert_eq!(
            self.status(),
            Status::Gefallen,
            "{} {} [{}]: Die Kontrolle ist NICHT rot geworden — der Melder hätte den Fehler \
             nicht gefunden:\n{json}",
            self.test_id,
            self.fall,
            self.pipeline_id
        );
        for name in an {
            let m = self
                .messwerte
                .iter()
                .find(|m| m.name == *name)
                .unwrap_or_else(|| panic!("Messwert {name} fehlt:\n{json}"));
            assert!(
                !m.ok,
                "{} {} [{}]: Der Messwert {name} hätte anschlagen müssen, tat es aber nicht \
                 (ist {:?}, Grenze {:?}):\n{json}",
                self.test_id, self.fall, self.pipeline_id, m.ist, m.grenze
            );
        }
        let beleg: Vec<String> = an
            .iter()
            .filter_map(|n| self.messwerte.iter().find(|m| m.name == *n))
            .map(|m| {
                format!(
                    "{} = {:?} {} (Grenze {:?} {})",
                    m.name, m.ist, m.einheit, m.grenze, m.vergleich
                )
            })
            .collect();
        println!(
            "{} {} {} [{}]: Kontrolle ROT wie verlangt — {}",
            self.bereich,
            self.test_id,
            self.fall,
            self.pipeline_id,
            beleg.join("; ")
        );
    }
}

/// Der Schluss eines Tests, der mit [`Ergebnis::sammle`] gearbeitet hat.
pub(super) fn melde_gefallene(gefallen: &[String]) {
    assert!(
        gefallen.is_empty(),
        "{} Fall/Fälle nicht bestanden:\n\n{}",
        gefallen.len(),
        gefallen.join("\n\n")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fall() -> Ergebnis {
        Ergebnis::neu("TEST-00", "selbsttest", "CALLBACK-CB-G2-TRANSPARENT-48000")
    }

    #[test]
    fn der_status_folgt_den_messwerten() {
        let mut e = fall();
        assert_eq!(
            e.status(),
            Status::NichtAusgefuehrt,
            "ohne Messwert nie bestanden"
        );
        e.pruefe_max("a", 1.0, 2.0, "");
        assert_eq!(e.status(), Status::Bestanden);
        e.pruefe_min("b", 1.0, 0.5, "");
        e.pruefe_gleich("c", 3.0, 3.0, "Stück");
        e.pruefe_wahr("d", true, "gilt");
        e.protokoll("info", 7.0, "dB");
        assert_eq!(e.status(), Status::Bestanden);
        e.pruefe_max("e", 3.0, 2.0, "");
        assert_eq!(e.status(), Status::Gefallen);
    }

    /// Ein fehlender Messwert wird nie als Erfolg gewertet — auch nicht neben lauter grünen.
    #[test]
    fn ein_fehlender_messwert_ist_nicht_ausgefuehrt() {
        let mut e = fall();
        e.pruefe_max("a", 1.0, 2.0, "");
        e.nicht_gemessen("b", "Abgriff nicht erreichbar");
        assert_eq!(e.status(), Status::NichtAusgefuehrt);
        let j = e.zu_json();
        assert_eq!(j["status"], "not_run");
        assert!(j["messwerte"][1]["ist"].is_null());
        assert_eq!(j["messwerte"][1]["hinweis"], "Abgriff nicht erreichbar");
    }

    #[test]
    fn wert_liest_den_gemessenen_wert_und_kennt_den_fehlenden() {
        let mut e = fall();
        e.pruefe_max("a", 1.5, 2.0, "");
        e.nicht_gemessen("b", "kein Abgriff");
        assert_eq!(e.wert("a"), Some(1.5));
        assert_eq!(e.wert("b"), None);
        assert_eq!(e.wert("gibt_es_nicht"), None);
    }

    /// Ein NaN besteht keine Schranke — in keine Richtung.
    #[test]
    fn ein_nan_besteht_nie() {
        let mut e = fall();
        e.pruefe_max("nan_max", f64::NAN, 1.0, "");
        e.pruefe_min("nan_min", f64::NAN, -1.0, "");
        assert_eq!(e.status(), Status::Gefallen);
        let j = e.zu_json();
        assert!(j["messwerte"][0]["ist"].is_null());
        assert_eq!(j["messwerte"][0]["ist_text"], "NaN");
    }

    #[test]
    fn das_json_traegt_pipeline_vertrag_seed_und_ereignisse() {
        let mut e = fall();
        e.lauf(48_000, 2, 4, "fest-480", 1_000, &[480, 480, 40]);
        e.quelle("Q01", "00000000deadbeef");
        e.ereignis(500, "Fader auf -12 dB");
        e.pruefe_max("rest", 0.0, 1e-6, "");
        let j = e.zu_json();
        assert_eq!(j["pipeline_id"], "CALLBACK-CB-G2-TRANSPARENT-48000");
        assert_eq!(j["bereich"], "CALLBACK");
        assert!(j["vertrag"].as_str().unwrap().contains("v1"));
        assert_eq!(j["seed"], "0x4841444553415530");
        assert_eq!(j["blockplan"]["effektive_bloecke"], 3);
        assert_eq!(j["blockplan"]["kleinster"], 40);
        assert_eq!(j["blockplan"]["groesster"], 480);
        assert_eq!(j["quellen"][0]["hash_fnv1a64"], "00000000deadbeef");
        assert_eq!(j["ereignisse"][0]["frame"], 500);
        assert_eq!(j["geraet"]["abtastrate_hz"], 48_000);
        // Was der Test nicht kennt, steht als null mit Grund da und nicht als Erfolg.
        assert!(j["exe_ui_manifest"].is_null());
        assert!(
            j["exe_ui_manifest_grund"]
                .as_str()
                .unwrap()
                .contains("keine EXE")
        );
        assert!(j["rohdaten"].is_null());
    }

    /// Kontrolle der Kontrolle: `erwarte_gefallen` selbst muss anschlagen, wenn der Fall
    /// grün ist — sonst wäre jede Kontrolle wertlos.
    #[test]
    #[should_panic(expected = "NICHT rot geworden")]
    fn eine_gegenprobe_die_nicht_rot_wird_faellt_selbst() {
        let mut e = fall();
        e.pruefe_max("rest", 0.0, 1e-6, "");
        e.erwarte_gefallen(&["rest"]);
    }

    /// … und sie muss am genannten Messwert anschlagen, nicht an irgendeinem.
    #[test]
    #[should_panic(expected = "hätte anschlagen müssen")]
    fn eine_gegenprobe_an_der_falschen_stelle_faellt_selbst() {
        let mut e = fall();
        e.pruefe_max("anderer", 9.0, 1.0, "");
        e.pruefe_max("rest", 0.0, 1e-6, "");
        e.erwarte_gefallen(&["rest"]);
    }

    #[test]
    #[should_panic(expected = "ist nicht bestanden")]
    fn ein_roter_fall_faellt_mit_dem_ganzen_ergebnis() {
        let mut e = fall();
        e.pruefe_max("rest", 1.0, 1e-6, "");
        e.erwarte_bestanden();
    }

    /// Das Fehlerartefakt ist eine kleine JSON-Datei, die sich lesen lässt und das Ergebnis
    /// vollständig trägt: Pipeline-ID, Seed, Messwerte, Status. Der Ordner ist ein
    /// Testordner, der sich selbst wegräumt.
    #[test]
    fn das_artefakt_ist_eine_kleine_lesbare_json_datei() {
        let ordner = crate::testordner::Testordner::neu("artefakt");
        let mut e = fall();
        e.quelle("Q01", "00000000deadbeef");
        e.pruefe_max("rest", 1.0, 1e-6, "");
        e.artefakt_ablegen_in(ordner.to_str().expect("Pfad ist Text"));
        let dateien: Vec<_> = std::fs::read_dir(ordner.pfad())
            .expect("Ordner lesbar")
            .map(|d| d.expect("Eintrag").path())
            .collect();
        assert_eq!(dateien.len(), 1, "genau eine Datei: {dateien:?}");
        let name = dateien[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            name,
            "CALLBACK-CB-G2-TRANSPARENT-48000__TEST-00__selbsttest.json"
        );
        let inhalt = std::fs::read(&dateien[0]).expect("Datei lesbar");
        assert!(
            inhalt.len() < 16 * 1024,
            "ein Artefakt ist klein: {} Byte",
            inhalt.len()
        );
        let json: Value = serde_json::from_slice(&inhalt).expect("gültiges JSON");
        assert_eq!(json["status"], "fail");
        assert_eq!(json["pipeline_id"], "CALLBACK-CB-G2-TRANSPARENT-48000");
        assert_eq!(json["messwerte"][0]["name"], "rest");
        assert_eq!(json["quellen"][0]["hash_fnv1a64"], "00000000deadbeef");
    }

    #[test]
    fn eine_richtige_gegenprobe_besteht() {
        let mut e = fall();
        e.pruefe_max("rest", 1.0, 1e-6, "");
        e.pruefe_max("daneben", 0.0, 1.0, "");
        e.erwarte_gefallen(&["rest"]);
    }
}
