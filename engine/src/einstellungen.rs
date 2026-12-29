//! Einstellungen, die einen Neustart überdauern.
//!
//! Steuer-Pfad. Datei-Zugriff — im Callback wäre das verboten.
//!
//! Gerätenamen bleiben für Anzeige und ältere Dateien erhalten. Der
//! Hauptausgang kann zusätzlich die von CPAL gelieferte Endpunkt-ID tragen.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// Die eine Sperre um Lesen-Ändern-Schreiben der Einstellungen, für alle Schreiber dieses Prozesses: die Gerätewahlen
/// (`setDevice`, `setCueDevice`, `setBoothDevice`, `setMicDevice`), die Geräte-IDs beim Start und das Startpult
/// (`pultStartSetzen`). Gehalten wird sie nur für Lesen, Ändern und Schreiben — nie über ein `await` und nie im
/// Callback (Steuerpfad).
static SCHREIBSPERRE: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Einstellungen {
    /// Name des gewünschten Ausgabegeräts, `None` für das Standardgerät.
    ///
    /// Alte Dateien werden weiterhin nach diesem Namen geöffnet. Mit einer
    /// Endpunkt-ID dient er nur der Anzeige; die ID hat Vorrang.
    pub ausgabegeraet: Option<String>,
    /// Native CPAL-ID einschließlich Backend. Fehlt in alten Dateien.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ausgabegeraet_id: Option<String>,
    /// Name des Cue-Geräts für den Kopfhörer, `None` heisst: keins.
    ///
    /// Derselbe Name wie [`Einstellungen::ausgabegeraet`] bedeutet
    /// „Kanal 3/4 desselben Geräts". Gespeichert wird auch hier der Name und
    /// kein Index — aus demselben Grund wie eine Zeile darüber.
    pub cue_geraet: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cue_geraet_id: Option<String>,
    /// Name des Booth-Geräts für den Monitorausgang, `None` heisst: keins.
    ///
    /// Derselbe Name wie [`Einstellungen::ausgabegeraet`] bedeutet hier
    /// „Kanal 5/6 desselben Geräts" — nicht 3/4, das gehört dem Cue, auch
    /// wenn gerade keiner läuft.
    ///
    /// `serde(default)` steht am Typ, eine `einstellungen.json` ohne dieses
    /// Feld liest sich also unverändert.
    pub booth_geraet: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub booth_geraet_id: Option<String>,
    /// Name des Mikrofons, `None` heisst: kein Eingang.
    ///
    /// Steht hier ein Name, den es nicht gibt, sagt die Engine das und nimmt nicht das
    /// nächstbeste.
    ///
    /// `serde(default)` steht am Typ, eine `einstellungen.json` ohne dieses
    /// Feld liest sich also unverändert.
    pub mic_geraet: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_geraet_id: Option<String>,
    /// Name des gesicherten Pults, das die Engine einmal je Lauf lädt, sobald ihre Ausgabe zum ersten Mal
    /// läuft. `None`: keins — die Vorgabe. Gespeichert wird nur der Name; geprüft wird er beim Setzen und beim
    /// Laden.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startpult: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dunkel: bool,
    /// Wo der Hörpegel des Studios steht, in Zehnteldezibel. `None`: noch nie gestellt, dann gilt einmal der Regler des
    /// ersten geöffneten Stücks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_pegel_zehntel: Option<i16>,
    /// Ob „Satt“ an ist: der Bass beim leisen Hören.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub studio_satt: bool,
    /// `None`: noch nie bewegt, dann gilt das Startmaß.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fenster: Option<Fensterplatz>,
}

/// Der Platz des Hauptfensters. Auf dem Mac sind es Punkte von der linken oberen Ecke des Hauptschirms, und „maximiert“
/// heißt, dass es den Schirm füllte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fensterplatz {
    pub links: i32,
    pub oben: i32,
    pub rechts: i32,
    pub unten: i32,
    #[serde(default)]
    pub maximiert: bool,
}

impl Fensterplatz {
    /// Ein Fenster darunter wäre nicht zu bedienen; so ein Eintrag stammt von Hand oder aus einer kaputten Datei.
    const KLEINSTES: (i64, i64) = (400, 300);

    /// Ob man ein Fenster an diesen Platz stellen kann.
    pub fn gilt(&self) -> bool {
        i64::from(self.rechts) - i64::from(self.links) >= Self::KLEINSTES.0
            && i64::from(self.unten) - i64::from(self.oben) >= Self::KLEINSTES.1
    }
}

/// Wo die Einstellungen liegen. Über `HADES_DATEN` umstellbar.
///
/// `pub(crate)`, weil das Startpult die Datei selbst nachliest: Sein Wächter und sein Befehl arbeiten mit
/// ausdrücklichen Pfaden, damit die Tests ohne `HADES_DATEN` auskommen.
pub(crate) fn datei() -> PathBuf {
    crate::orte::daten().join("einstellungen.json")
}

/// Schneidet ein UTF-8-BOM ab.
///
/// Notepad und PowerShell 5.1 schreiben UTF-8 mit Byte-Order-Mark (`EF BB BF`).
/// `serde_json` sieht darin ein ungültiges Zeichen vor dem `{` und weist die ganze
/// Datei ab — wer die Beilage von Hand bearbeitet, verliert still seinen Inhalt.
fn ohne_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Liest die Einstellungen. Eine fehlende oder kaputte Datei ergibt die Vorgabe.
///
/// Eine beschädigte Datei darf den Start nicht verhindern.
pub fn lade() -> Einstellungen {
    lade_aus(&datei())
}

/// Wie [`lade`], aber aus einer ausdrücklich genannten Datei.
///
/// Ein Startpult-Eintrag ohne lesbares Zeichen — leer, nur Leerraum, nur Steuerzeichen, etwa von Hand geleert, um
/// abzuwählen — trägt keinen Namen und gilt als keins, wie ein leerer Gerätename als Standardgerät
/// ([`pruefe_geraetenamen`]). Ein Eintrag mit Zeichen bleibt, wie er steht: geprüft wird er erst beim Laden.
pub fn lade_aus(pfad: &Path) -> Einstellungen {
    let mut einstellungen: Einstellungen = std::fs::read_to_string(pfad)
        .ok()
        .and_then(|t| serde_json::from_str(ohne_bom(&t)).ok())
        .unwrap_or_default();
    einstellungen.startpult = einstellungen
        .startpult
        .filter(|name| name.chars().any(|c| !c.is_control() && !c.is_whitespace()));
    einstellungen.fenster = einstellungen.fenster.filter(Fensterplatz::gilt);
    einstellungen
}

/// Liest die Einstellungen, lässt `aenderung` daran arbeiten und schreibt das Ergebnis. Jeder Schreiber ändert nur seine
/// Felder am Stand dieses Moments; was ein anderer gerade geschrieben hat, bleibt.
///
/// Geschrieben wird nur, wenn sich etwas geändert hat: `Ok(true)` geschrieben, `Ok(false)` nichts zu tun.
pub fn aendere(aenderung: impl FnOnce(&mut Einstellungen)) -> Result<bool, String> {
    aendere_in(&datei(), aenderung)
}

/// Wie [`aendere`], aber an einer ausdrücklich genannten Datei.
pub fn aendere_in(pfad: &Path, aenderung: impl FnOnce(&mut Einstellungen)) -> Result<bool, String> {
    let _sperre = SCHREIBSPERRE.lock().unwrap_or_else(|v| v.into_inner());
    let vorher = lade_aus(pfad);
    let mut neu = vorher.clone();
    aenderung(&mut neu);
    if neu == vorher {
        return Ok(false);
    }
    schreibe(pfad, &neu)?;
    Ok(true)
}

/// Unter derselben Sperre wie [`aendere_in`].
#[cfg(test)]
pub(crate) fn speichere_in(pfad: &Path, einstellungen: &Einstellungen) -> Result<(), String> {
    let _sperre = SCHREIBSPERRE.lock().unwrap_or_else(|v| v.into_inner());
    schreibe(pfad, einstellungen)
}

/// Schreibt die Einstellungen; der Aufrufer hält die Sperre.
///
/// Erst in eine Nebendatei, dann umbenennen: Ein Absturz mitten im Schreiben
/// hinterlässt sonst eine halbe Datei, und beim nächsten Start ist die
/// Gerätewahl weg. Umbenennen ist auf demselben Laufwerk atomar.
fn schreibe(pfad: &Path, einstellungen: &Einstellungen) -> Result<(), String> {
    if let Some(ordner) = pfad.parent() {
        std::fs::create_dir_all(ordner)
            .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", ordner.display()))?;
    }
    let text = serde_json::to_string_pretty(einstellungen)
        .map_err(|e| format!("Einstellungen nicht serialisierbar: {e}"))?;
    let neben = nebendatei(pfad);
    if let Err(e) = std::fs::write(&neben, text) {
        let _ = std::fs::remove_file(&neben);
        return Err(format!("Schreiben fehlgeschlagen: {e}"));
    }
    std::fs::rename(&neben, pfad).map_err(|e| {
        let _ = std::fs::remove_file(&neben);
        format!("Umbenennen fehlgeschlagen: {e}")
    })
}

/// Der Name der Nebendatei eines Schreibvorgangs: neben der Datei (das Umbenennen bleibt auf demselben Laufwerk), mit
/// Prozess und Laufnummer eindeutig — `einstellungen.json.<pid>-<n>.neu`.
fn nebendatei(pfad: &Path) -> PathBuf {
    static LAUFNUMMER: AtomicU64 = AtomicU64::new(0);
    let n = LAUFNUMMER.fetch_add(1, Ordering::Relaxed);
    let mut name = pfad
        .file_name()
        .map(std::ffi::OsStr::to_os_string)
        .unwrap_or_default();
    name.push(format!(".{}-{n}.neu", std::process::id()));
    pfad.with_file_name(name)
}

/// Prüft einen Gerätenamen, bevor er gespeichert wird.
///
/// Ein leerer Name bedeutet „Standardgerät" und wird zu `None` — so muss die
/// Oberfläche keinen eigenen Sonderwert erfinden.
pub fn pruefe_geraetenamen(name: Option<&str>) -> Result<Option<String>, String> {
    let Some(roh) = name else {
        return Ok(None);
    };
    let sauber = roh.trim();
    if sauber.is_empty() {
        return Ok(None);
    }
    if sauber.chars().count() > 200 {
        return Err("Der Gerätename ist zu lang (höchstens 200 Zeichen)".to_string());
    }
    if sauber.chars().any(|c| c.is_control()) {
        return Err("Der Gerätename enthält Steuerzeichen".to_string());
    }
    Ok(Some(sauber.to_string()))
}

/// Prüft das native CPAL-Format ohne Geräte-/COM-Zugriff.
/// IDs werden nicht aus Namen oder Listenpositionen gebaut.
pub fn pruefe_geraete_id(id: Option<&str>) -> Result<Option<String>, String> {
    let Some(roh) = id else {
        return Ok(None);
    };
    if roh.len() > 4096 || roh.chars().any(char::is_control) {
        return Err("Die Geräte-ID ist ungültig".to_string());
    }
    let parsed: cpal::DeviceId = roh
        .parse()
        .map_err(|_| "Die Geräte-ID ist ungültig".to_string())?;
    if parsed.id().is_empty() {
        return Err("Die Geräte-ID ist leer".to_string());
    }
    Ok(Some(parsed.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alte_datei_bleibt_lesbar_und_native_id_bleibt_beim_speichern_erhalten() {
        let alt: Einstellungen =
            serde_json::from_str(r#"{"ausgabegeraet":"Interface","cueGeraet":"Kopfhörer"}"#)
                .unwrap();
        assert!(alt.ausgabegeraet_id.is_none());
        let host = cpal::available_hosts()[0];
        let native = format!("{host}:endpunkt:mit:doppelpunkt");
        let id = pruefe_geraete_id(Some(&native)).unwrap().unwrap();
        let neu = Einstellungen {
            ausgabegeraet_id: Some(id.clone()),
            ..alt
        };
        let gelesen: Einstellungen =
            serde_json::from_str(&serde_json::to_string(&neu).unwrap()).unwrap();
        assert_eq!(gelesen, neu);
        assert_eq!(gelesen.cue_geraet.as_deref(), Some("Kopfhörer"));
        assert_eq!(gelesen.ausgabegeraet_id.as_deref(), Some(id.as_str()));
        assert!(pruefe_geraete_id(Some("ohne_backend")).is_err());
        assert!(pruefe_geraete_id(Some(&format!("{host}:"))).is_err());
        assert!(pruefe_geraete_id(Some(&format!("{host}:weg\n"))).is_err());
    }

    #[test]
    fn leerer_name_bedeutet_standardgeraet() {
        assert_eq!(pruefe_geraetenamen(None).unwrap(), None);
        assert_eq!(pruefe_geraetenamen(Some("")).unwrap(), None);
        assert_eq!(pruefe_geraetenamen(Some("   ")).unwrap(), None);
    }

    #[test]
    fn name_wird_beschnitten() {
        assert_eq!(
            pruefe_geraetenamen(Some("  Lautsprecher (Klinke)  ")).unwrap(),
            Some("Lautsprecher (Klinke)".to_string())
        );
    }

    #[test]
    fn steuerzeichen_werden_abgewiesen() {
        assert!(pruefe_geraetenamen(Some("Gerät\nZwei")).is_err());
    }

    #[test]
    fn zu_lange_namen_werden_abgewiesen() {
        assert!(pruefe_geraetenamen(Some(&"x".repeat(201))).is_err());
        assert!(pruefe_geraetenamen(Some(&"x".repeat(200))).is_ok());
    }

    #[test]
    fn bom_am_anfang_wird_abgeschnitten() {
        // Der Realfall: Jemand bearbeitet die Datei mit Notepad. Ohne diese
        // Behandlung wäre die gespeicherte Gerätewahl danach wortlos weg.
        let mit_bom = "\u{feff}{\"ausgabegeraet\":\"Interface\"}";
        let e: Einstellungen = serde_json::from_str(ohne_bom(mit_bom)).unwrap();
        assert_eq!(e.ausgabegeraet.as_deref(), Some("Interface"));
        // Ohne Behandlung scheitert es — das ist der Beleg, dass der Test greift.
        assert!(serde_json::from_str::<Einstellungen>(mit_bom).is_err());
    }

    #[test]
    fn ohne_bom_laesst_normalen_text_unberuehrt() {
        assert_eq!(ohne_bom("{}"), "{}");
        assert_eq!(ohne_bom(""), "");
    }

    #[test]
    fn vorgabe_ist_standardgeraet() {
        assert_eq!(Einstellungen::default().ausgabegeraet, None);
    }

    #[test]
    fn unbekannte_felder_kippen_das_lesen_nicht() {
        let e: Einstellungen =
            serde_json::from_str(r#"{"ausgabegeraet":"X","irgendwasNeues":42}"#).unwrap();
        assert_eq!(e.ausgabegeraet.as_deref(), Some("X"));
    }

    #[test]
    fn startpult_ueberlebt_lesen_und_schreiben_und_fehlt_ohne_wahl() {
        let ordner = crate::testordner::Testordner::neu("einstellungen-startpult");
        let pfad = ordner.join("einstellungen.json");
        let mit = Einstellungen {
            ausgabegeraet: Some("Interface".to_string()),
            cue_geraet: Some("Kopfhörer".to_string()),
            startpult: Some("Orion".to_string()),
            ..Einstellungen::default()
        };
        speichere_in(&pfad, &mit).unwrap();
        // Kontrolle zur Zusicherung weiter unten: Mit einer Wahl steht der Schlüssel im Text — der Melder
        // „steht nicht drin“ könnte also anschlagen.
        let text = std::fs::read_to_string(&pfad).unwrap();
        assert!(
            text.contains("\"startpult\""),
            "mit Wahl fehlt der Schlüssel: {text}"
        );
        assert_eq!(lade_aus(&pfad), mit);

        let ohne = Einstellungen {
            startpult: None,
            ..mit
        };
        speichere_in(&pfad, &ohne).unwrap();
        let text = std::fs::read_to_string(&pfad).unwrap();
        assert!(
            !text.contains("startpult"),
            "ohne Wahl kein Schlüssel: {text}"
        );
        let gelesen = lade_aus(&pfad);
        assert_eq!(gelesen, ohne);
        assert_eq!(gelesen.ausgabegeraet.as_deref(), Some("Interface"));
        assert_eq!(gelesen.cue_geraet.as_deref(), Some("Kopfhörer"));

        let alt: Einstellungen = serde_json::from_str(r#"{"ausgabegeraet":"X"}"#).unwrap();
        assert_eq!(alt.startpult, None);
        assert_eq!(alt.ausgabegeraet.as_deref(), Some("X"));
        // Und eine fehlende Datei ist die Vorgabe, wie bei `lade`.
        assert_eq!(
            lade_aus(&ordner.join("fehlt.json")),
            Einstellungen::default()
        );
    }

    /// Die übrigen Felder bleiben dabei, wie sie sind.
    #[test]
    fn ein_startpult_eintrag_ohne_namen_gilt_als_keins() {
        let ordner = crate::testordner::Testordner::neu("einstellungen-startpult-leer");
        let pfad = ordner.join("einstellungen.json");
        for leer in ["", "   ", "\x07", "\t\n", "\x07 \x1b"] {
            let text = serde_json::json!({ "ausgabegeraet": "X", "startpult": leer }).to_string();
            std::fs::write(&pfad, text).unwrap();
            let gelesen = lade_aus(&pfad);
            assert_eq!(gelesen.startpult, None, "{leer:?}");
            assert_eq!(
                gelesen.ausgabegeraet.as_deref(),
                Some("X"),
                "{leer:?}: der Rest bleibt"
            );
        }
        // Kontrolle: Ein Eintrag mit Zeichen bleibt stehen — auch mit Leerraum am Rand oder als ungültiger Name; die
        // Prüfung gehört dem Laden.
        for roh in [" Orion ", "../x", "Orion"] {
            let text = serde_json::json!({ "startpult": roh }).to_string();
            std::fs::write(&pfad, text).unwrap();
            assert_eq!(lade_aus(&pfad).startpult.as_deref(), Some(roh), "{roh:?}");
        }
    }

    /// Ein zweiter Schreiber, der mitten in der Änderung des ersten beginnt, liest erst danach — und keine der
    /// beiden Änderungen geht verloren. Kontrolle: Derselbe Ablauf ohne die Sperre verliert die erste; der Melder
    /// „beide stehen in der Datei“ schlägt dort an.
    #[test]
    fn ein_zweiter_schreiber_liest_erst_nach_dem_ersten_und_nichts_geht_verloren() {
        use std::sync::mpsc::channel;
        use std::time::Duration;
        let ordner = crate::testordner::Testordner::neu("einstellungen-sperre");
        let pfad = ordner.join("einstellungen.json");

        // A setzt das Ausgabegerät und startet mitten darin B, der das Startpult setzt.
        let (b_las, a_hoert) = channel::<Option<String>>();
        let mut b = None;
        let geschrieben = aendere_in(&pfad, |e| {
            let pfad_b = pfad.clone();
            b = Some(std::thread::spawn(move || {
                aendere_in(&pfad_b, |e| {
                    let _ = b_las.send(e.ausgabegeraet.clone());
                    e.startpult = Some("Orion".to_string());
                })
            }));
            assert!(
                a_hoert.recv_timeout(Duration::from_millis(300)).is_err(),
                "B las, während A die Sperre hielt"
            );
            e.ausgabegeraet = Some("Interface".to_string());
        });
        assert_eq!(geschrieben, Ok(true));
        let b = b.expect("B gestartet").join().expect("B ohne Panik");
        assert_eq!(b, Ok(true));
        assert_eq!(
            a_hoert.recv().expect("B las danach").as_deref(),
            Some("Interface"),
            "B las den Stand, den A geschrieben hatte"
        );
        let ende = lade_aus(&pfad);
        assert_eq!(ende.ausgabegeraet.as_deref(), Some("Interface"));
        assert_eq!(ende.startpult.as_deref(), Some("Orion"));

        let ohne = ordner.join("ohne-sperre.json");
        let (b_las, a_hoert) = channel::<()>();
        let (a_schrieb, b_wartet) = channel::<()>();
        let ohne_b = ohne.clone();
        let b = std::thread::spawn(move || {
            let mut e = lade_aus(&ohne_b);
            let _ = b_las.send(());
            let _ = b_wartet.recv();
            e.startpult = Some("Orion".to_string());
            schreibe(&ohne_b, &e).expect("B geschrieben");
        });
        let mut e = lade_aus(&ohne);
        a_hoert
            .recv_timeout(Duration::from_secs(5))
            .expect("ohne Sperre liest B sofort");
        e.ausgabegeraet = Some("Interface".to_string());
        schreibe(&ohne, &e).expect("A geschrieben");
        let _ = a_schrieb.send(());
        b.join().expect("B ohne Panik");
        let ende = lade_aus(&ohne);
        assert_eq!(ende.startpult.as_deref(), Some("Orion"));
        assert_eq!(
            ende.ausgabegeraet, None,
            "ohne Sperre ist die Änderung von A weg"
        );
    }

    /// Nach dem Schreiben liegt keine Nebendatei herum, und ohne Änderung wird nicht geschrieben.
    #[test]
    fn jeder_schreibvorgang_hat_seine_eigene_nebendatei() {
        let ordner = crate::testordner::Testordner::neu("einstellungen-nebendatei");
        let pfad = ordner.join("einstellungen.json");
        let eins = nebendatei(&pfad);
        let zwei = nebendatei(&pfad);
        assert_ne!(eins, zwei, "zwei Vorgänge, zwei Nebendateien");
        assert_eq!(eins.parent(), pfad.parent(), "neben der Datei");
        // Ein fester Name der Nebendatei ist belegt — mit ihm schlüge das Schreiben fehl.
        std::fs::create_dir_all(ordner.join("einstellungen.json.neu")).unwrap();
        let gesetzt = aendere_in(&pfad, |e| e.startpult = Some("Orion".to_string()));
        assert_eq!(gesetzt, Ok(true), "gespeichert trotz belegtem altem Namen");
        assert_eq!(lade_aus(&pfad).startpult.as_deref(), Some("Orion"));
        let mut namen: Vec<String> = std::fs::read_dir(ordner.pfad())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        namen.sort();
        assert_eq!(
            namen,
            ["einstellungen.json", "einstellungen.json.neu"],
            "keine Nebendatei bleibt liegen"
        );
        // Dieselbe Wahl noch einmal: nichts zu tun, nichts geschrieben.
        let vorher = std::fs::read(&pfad).unwrap();
        assert_eq!(
            aendere_in(&pfad, |e| e.startpult = Some("Orion".to_string())),
            Ok(false)
        );
        assert_eq!(std::fs::read(&pfad).unwrap(), vorher);
    }

    #[test]
    fn der_fensterplatz_ueberdauert_und_ein_kaputter_gilt_als_keiner() {
        let ordner = crate::testordner::Testordner::neu("einstellungen-fensterplatz");
        let pfad = ordner.join("einstellungen.json");
        let platz = Fensterplatz {
            links: 120,
            oben: 40,
            rechts: 1600,
            unten: 980,
            maximiert: true,
        };
        assert_eq!(
            aendere_in(&pfad, |e| {
                e.ausgabegeraet = Some("Lautsprecher".to_string());
                e.fenster = Some(platz);
            }),
            Ok(true)
        );
        let gelesen = lade_aus(&pfad);
        assert_eq!(gelesen.fenster, Some(platz));
        assert_eq!(gelesen.ausgabegeraet.as_deref(), Some("Lautsprecher"));
        // Dieselbe Lage noch einmal: nichts zu schreiben.
        assert_eq!(aendere_in(&pfad, |e| e.fenster = Some(platz)), Ok(false));
        for kaputt in [
            r#"{"fenster":{"links":0,"oben":0,"rechts":20,"unten":900}}"#,
            r#"{"fenster":{"links":2147483647,"oben":0,"rechts":-2147483648,"unten":900}}"#,
        ] {
            std::fs::write(&pfad, kaputt).unwrap();
            assert_eq!(lade_aus(&pfad).fenster, None, "{kaputt}");
        }
        std::fs::write(&pfad, r#"{"ausgabegeraet":"Lautsprecher"}"#).unwrap();
        assert_eq!(lade_aus(&pfad).fenster, None);
    }

    #[test]
    fn dunkel_steht_in_der_datei_und_ohne_angabe_gilt_hell() {
        let ordner = crate::testordner::Testordner::neu("einstellungen-dunkel");
        let pfad = ordner.join("einstellungen.json");
        std::fs::write(&pfad, r#"{"ausgabegeraet":"Lautsprecher"}"#).unwrap();
        assert!(!lade_aus(&pfad).dunkel);
        assert_eq!(aendere_in(&pfad, |e| e.dunkel = false), Ok(false));
        assert_eq!(aendere_in(&pfad, |e| e.dunkel = true), Ok(true));
        assert!(lade_aus(&pfad).dunkel);
        assert_eq!(aendere_in(&pfad, |e| e.dunkel = true), Ok(false));
        assert_eq!(aendere_in(&pfad, |e| e.dunkel = false), Ok(true));
        let text = std::fs::read_to_string(&pfad).unwrap();
        assert!(
            !text.contains("dunkel") && text.contains("Lautsprecher"),
            "{text}"
        );
    }
}
