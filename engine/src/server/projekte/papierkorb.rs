//! Der Papierkorb der Projekte: Löschen verschiebt nach `projekte/geloescht/`, `POST /projekt-zurueckholen` legt
//! zurück.
//!
//! Umbenennen auf derselben Platte kopiert nichts. Projektliste und Suche lesen nur Dateien direkt im Projektordner; die
//! Prüfung der abgeleiteten Dateien liest die Unterordner mit, was ein gelöschtes Projekt braucht, bleibt also liegen.
//! Bei jedem Löschen geht, was länger als [`TAGE`] Tage hier liegt, und über [`SUMME_MAX`] der älteste zuerst.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;
use crate::projekt::staende;

/// Der Name des Ordners, wie bei den Presets.
const KORB: &str = "geloescht";
const TAGE: u64 = 30;
const TAG_MS: u64 = 86_400_000;
const SUMME_MAX: u64 = 500 * 1024 * 1024;

/// In einem solchen Dokument rechnet die Oberfläche eine Hörprobe oder die Phrase einer neuen Spur (`ui/js/klangprobe.js`)
/// und löscht es gleich wieder: so heißt es, und so beginnt seine Kennung.
const HILFSDOKUMENT: (&str, &str) = ("Klangprobe Hilfsdokument", "klangprobe:");

/// Ob unter diesem Pfad ein Hilfsdokument liegt. Der Name allein beweist nichts: Auch ein Stück darf so heißen.
fn ist_hilfsdokument(name: &str, pfad: &Path) -> bool {
    name.starts_with(HILFSDOKUMENT.0)
        && ablage::load(pfad, name)
            .is_ok_and(|gelesen| gelesen.project.id.0.starts_with(HILFSDOKUMENT.1))
}

/// Entfernt ein Hilfsdokument gleich ganz; falsch, wenn dort ein Stück liegt. Im Papierkorb verdrängte jedes Anhören eines
/// Klangs auf Dauer ein gelöschtes Stück. Frühere Stände hat es nicht: Es lebt nur in dem Lauf, der es anlegt.
pub(super) fn hilfsdokument_weg(name: &str, pfad: &Path) -> Result<bool, String> {
    if !ist_hilfsdokument(name, pfad) {
        return Ok(false);
    }
    let _ = std::fs::remove_file(ablage::previous_path(pfad));
    std::fs::remove_file(pfad).map_err(|e| format!("Hilfsdokument nicht loeschbar: {e}"))?;
    Ok(true)
}

/// `<Name>-<Zeit in ms>`: so heißt ein gelöschtes Projekt im Papierkorb. Geprüft wird beides, denn die Kennung kommt von
/// außen und wird ein Pfad.
fn zerlege(kennung: &str) -> Option<(&str, u64)> {
    let (name, zeit) = kennung.rsplit_once('-')?;
    if !name_erlaubt(name) || !zeit.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((name, zeit.parse().ok()?))
}

fn datei_im_korb(korb: &Path, kennung: &str) -> PathBuf {
    korb.join(format!("{kennung}{ENDUNG}"))
}

/// Ob unter diesem Pfad ein Projekt liegt, und sei es nur sein Vorgängerstand.
pub(super) fn belegt(pfad: &Path) -> bool {
    pfad.exists() || ablage::previous_path(pfad).exists()
}

/// Projekt und Vorgängerstand ziehen zusammen um. Zuerst der Vorgänger: Scheitert das Projekt, geht er zurück, und nichts
/// ist geschehen.
fn umziehen(von: &Path, nach: &Path) -> Result<(), String> {
    let (alt, neu) = (ablage::previous_path(von), ablage::previous_path(nach));
    let mit_vorgaenger = alt.exists();
    if mit_vorgaenger {
        std::fs::rename(&alt, &neu)
            .map_err(|e| format!("Vorgaengerstand nicht verschiebbar: {e}"))?;
    }
    if von.exists()
        && let Err(e) = std::fs::rename(von, nach)
    {
        if mit_vorgaenger {
            let _ = std::fs::rename(&neu, &alt);
        }
        return Err(format!("Projekt nicht verschiebbar: {e}"));
    }
    Ok(())
}

/// Legt ein Projekt samt Vorgänger und früheren Ständen in den Papierkorb und nennt seine Kennung. Gerufen unter dem
/// Schloss des Projekts.
pub(super) fn hineinlegen(ordner: &Path, name: &str, pfad: &Path) -> Result<String, String> {
    let korb = ordner.join(KORB);
    std::fs::create_dir_all(&korb).map_err(|e| format!("Papierkorb nicht anlegbar: {e}"))?;
    let mut zeit = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|seit| u64::try_from(seit.as_millis()).ok())
        .ok_or("die Uhr dieses Rechners geht falsch")?;
    // Zweimal derselbe Name in derselben Millisekunde: Ein Umbenennen ersetzte sonst das frühere.
    while belegt(&datei_im_korb(&korb, &format!("{name}-{zeit}"))) {
        zeit += 1;
    }
    let kennung = format!("{name}-{zeit}");
    umziehen(pfad, &datei_im_korb(&korb, &kennung))?;
    staende::weglegen(pfad, &korb.join(&kennung));
    aufraeumen(&korb, zeit, SUMME_MAX);
    Ok(kennung)
}

/// Holt ein gelöschtes Projekt zurück und nennt den Namen, unter dem es wieder liegt. `None`: Es liegt hier nicht (mehr).
///
/// Zurückholen überschreibt nie.
fn herausholen(ordner: &Path, kennung: &str) -> Result<Option<String>, String> {
    let Some((name, _)) = zerlege(kennung) else {
        return Ok(None);
    };
    let korb = ordner.join(KORB);
    let quelle = datei_im_korb(&korb, kennung);
    for nummer in 1..=99 {
        let frei = if nummer == 1 {
            name.to_string()
        } else {
            let zusatz = format!(" {nummer}");
            // Ein Name ist reines ASCII, der Schnitt trifft also kein halbes Zeichen.
            let platz = name.len().min(NAME_MAX - zusatz.len());
            format!("{}{zusatz}", name[..platz].trim_end())
        };
        let Some(ziel) = datei_in(ordner, &frei) else {
            return Ok(None);
        };
        let schloss = schloss_fuer(&ziel);
        let _wache = schloss.lock().unwrap_or_else(|e| e.into_inner());
        let _prozess_schloss = ablage::acquire_project_lock(&ziel)?;
        // Unter dem Schloss: Ein zweiter Griff nach demselben Stück findet hier nichts mehr.
        if !belegt(&quelle) {
            return Ok(None);
        }
        if belegt(&ziel) {
            continue;
        }
        umziehen(&quelle, &ziel)?;
        staende::zuruecklegen(&korb.join(kennung), &ziel);
        lesespeicher::vergiss(&ziel);
        return Ok(Some(frei));
    }
    Err(format!("„{name}“ gibt es schon zu oft"))
}

/// Ein gelöschtes Projekt, das zurückkommen kann.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
struct Geloeschtes {
    /// Damit holt `POST /projekt-zurueckholen` es zurück.
    kennung: String,
    name: String,
    zeit_ms: u64,
}

/// Was im Papierkorb liegt, das zuletzt Gelöschte zuerst.
fn liste(ordner: &Path) -> Vec<Geloeschtes> {
    let Ok(eintraege) = std::fs::read_dir(ordner.join(KORB)) else {
        return Vec::new();
    };
    let mut alle: Vec<Geloeschtes> = eintraege
        .flatten()
        .filter_map(|eintrag| {
            let datei = eintrag.file_name().into_string().ok()?;
            let stamm = datei.strip_suffix(".previous").unwrap_or(&datei);
            let kennung = stamm.strip_suffix(ENDUNG)?;
            let (name, zeit_ms) = zerlege(kennung)?;
            Some(Geloeschtes {
                kennung: kennung.into(),
                name: name.into(),
                zeit_ms,
            })
        })
        .collect();
    alle.sort_by(|a, b| {
        b.zeit_ms
            .cmp(&a.zeit_ms)
            .then_with(|| a.kennung.cmp(&b.kennung))
    });
    // Projekt und Vorgängerstand sind zwei Dateien und ein Stück.
    alle.dedup();
    alle
}

/// Nimmt weg, was zu lange hier liegt, und danach den ältesten zuerst, bis höchstens `summe_max` Byte liegen. `eben` ist die
/// Zeit des gerade gelöschten; es bleibt in jedem Fall. Was nicht wie ein gelöschtes Projekt heißt, gehört jemand anderem.
fn aufraeumen(korb: &Path, eben: u64, summe_max: u64) {
    let Ok(eintraege) = std::fs::read_dir(korb) else {
        return;
    };
    let mut alle: BTreeMap<(u64, String), u64> = BTreeMap::new();
    for eintrag in eintraege.flatten() {
        let name = eintrag.file_name().to_string_lossy().into_owned();
        let stamm = name.strip_suffix(".previous").unwrap_or(&name);
        let kennung = stamm.strip_suffix(ENDUNG).unwrap_or(stamm);
        let (Some((_, zeit)), Ok(angaben)) = (zerlege(kennung), eintrag.metadata()) else {
            continue;
        };
        let bytes = if angaben.is_dir() {
            staende::gewicht(&eintrag.path())
        } else {
            angaben.len()
        };
        *alle.entry((zeit, kennung.to_string())).or_default() += bytes;
    }
    let mut summe: u64 = alle.values().sum();
    for ((zeit, kennung), bytes) in &alle {
        if *zeit >= eben || (eben - zeit <= TAGE * TAG_MS && summe <= summe_max) {
            break;
        }
        let datei = datei_im_korb(korb, kennung);
        let _ = std::fs::remove_file(ablage::previous_path(&datei));
        let _ = std::fs::remove_file(&datei);
        staende::leeren(&korb.join(kennung));
        summe -= bytes;
        info!(%kennung, "Papierkorb: Projekt endgueltig entfernt");
    }
}

/// `GET /projekte-geloescht` — was zurückkommen kann.
pub(in crate::server) async fn geloeschte(
    State(state): State<Arc<AppState>>,
    Query(a): Query<ListeAnfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return nichts();
    }
    let ordner = ordner();
    let gelesen = state
        .ressourcen()
        .ausfuehren(projekt_io_bedarf(), move |_| {
            serde_json::to_string(&serde_json::json!({ "geloescht": liste(&ordner) }))
        })
        .await;
    match gelesen {
        Ok(text) => json(text),
        Err(fehler) => {
            error!(%fehler, "Papierkorb nicht gelesen");
            (StatusCode::INTERNAL_SERVER_ERROR, "Papierkorb nicht lesbar").into_response()
        }
    }
}

/// `POST /projekt-zurueckholen?name=<Kennung>` — die Kennung steht in der Antwort von `DELETE /projekt` und in
/// `GET /projekte-geloescht`.
pub(in crate::server) async fn zurueckholen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<NameAnfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return nichts();
    }
    let (ordner, kennung) = (ordner(), a.name);
    let ergebnis = state
        .ressourcen()
        .ausfuehren(projekt_io_bedarf(), move |_| {
            Ok::<_, String>(herausholen(&ordner, &kennung))
        })
        .await;
    match ergebnis {
        Ok(Ok(Some(name))) => {
            info!(%name, "Projekt zurueckgeholt");
            json(serde_json::json!({ "name": name }).to_string())
        }
        Ok(Ok(None)) => nichts(),
        Ok(Err(grund)) => {
            error!(%grund, "Projekt nicht zurueckgeholt");
            (StatusCode::INTERNAL_SERVER_ERROR, grund).into_response()
        }
        Err(fehler) => {
            warn!(%fehler, "Zurueckholen abgebrochen");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Zurueckholen abgebrochen - bitte noch einmal",
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testordner::Testordner;

    fn text(pfad: &Path) -> String {
        std::fs::read_to_string(pfad).unwrap()
    }

    /// Ein Fehlklick kostet nichts, und das Zurückholen kostet auch nichts.
    #[test]
    fn ein_geloeschtes_projekt_kommt_zurueck_und_ueberschreibt_nie() {
        let o = Testordner::neu("papierkorb");
        let pfad = datei_in(o.pfad(), "Mein Set").unwrap();
        std::fs::write(&pfad, "erstes").unwrap();
        std::fs::write(ablage::previous_path(&pfad), "davor").unwrap();
        let staende = o.join("staende").join("Mein Set");
        std::fs::create_dir_all(&staende).unwrap();
        std::fs::write(staende.join("77.projekt.json"), "gestern").unwrap();

        let kennung = loesche_geprueft_in(o.pfad(), "Mein Set").unwrap().unwrap();
        assert!(!belegt(&pfad) && !staende.exists());
        assert!(liste_in(o.pfad()).is_empty(), "die Liste nennt es nicht");

        std::fs::write(&pfad, "zweites").unwrap();
        let name = herausholen(o.pfad(), &kennung).unwrap();
        assert_eq!(name.as_deref(), Some("Mein Set 2"));
        let zurueck = datei_in(o.pfad(), "Mein Set 2").unwrap();
        assert_eq!(text(&pfad), "zweites", "das neue Stück bleibt");
        assert_eq!(text(&zurueck), "erstes");
        assert_eq!(text(&ablage::previous_path(&zurueck)), "davor");
        assert_eq!(
            text(&o.join("staende").join("Mein Set 2").join("77.projekt.json")),
            "gestern",
            "auch die früheren Stände sind wieder da"
        );
        assert_eq!(herausholen(o.pfad(), &kennung).unwrap(), None, "einmal");

        // Ist der Name frei, kommt es unter seinem eigenen zurück.
        let kennung = loesche_geprueft_in(o.pfad(), "Mein Set").unwrap().unwrap();
        let name = herausholen(o.pfad(), &kennung).unwrap();
        assert_eq!(name.as_deref(), Some("Mein Set"));
    }

    /// Eine Hörprobe ist kein Stück: Ihr Dokument verdrängte im Papierkorb sonst echte. Kontrolle: Ein Stück, das genauso
    /// heißt, kommt hinein.
    #[test]
    fn ein_hilfsdokument_kommt_nicht_in_den_papierkorb() {
        let o = Testordner::neu("papierkorb-hilfe");
        let name = format!("{} 2", HILFSDOKUMENT.0);
        let pfad = datei_in(o.pfad(), &name).unwrap();
        let lege = |kennung: &str| {
            let projekt = Project::with_id(ObjectId(kennung.into()), name.clone());
            ablage::save_locked(&pfad, &projekt).unwrap();
        };
        lege("klangprobe:1");
        lege("klangprobe:1");
        assert_eq!(
            loesche_geprueft_in(o.pfad(), &name).unwrap().as_deref(),
            Some("")
        );
        assert!(!belegt(&pfad), "auch der Vorgänger ist weg");
        assert!(!o.join(KORB).exists());

        lege("projekt:1");
        let kennung = loesche_geprueft_in(o.pfad(), &name).unwrap().unwrap();
        assert!(datei_im_korb(&o.join(KORB), &kennung).exists());
    }

    #[test]
    fn der_papierkorb_nennt_jedes_geloeschte_einmal() {
        let o = Testordner::neu("papierkorb-liste");
        assert!(liste(o.pfad()).is_empty(), "ohne Papierkorb");
        let korb = o.join(KORB);
        // Der Ordner der früheren Stände gehört zum Stück und ist keines.
        std::fs::create_dir_all(korb.join("Nacht-77")).unwrap();
        for datei in [
            "Nacht-77.projekt.json",
            "Nacht-77.projekt.json.previous",
            "Nur davor-55.projekt.json.previous",
            "Tag-99.projekt.json",
            "Von Hand.projekt.json",
            "notiz.txt",
        ] {
            std::fs::write(korb.join(datei), "x").unwrap();
        }
        let da = liste(o.pfad());
        let namen: Vec<_> = da
            .iter()
            .map(|g| (g.kennung.as_str(), g.name.as_str(), g.zeit_ms))
            .collect();
        assert_eq!(
            namen,
            [
                ("Tag-99", "Tag", 99),
                ("Nacht-77", "Nacht", 77),
                ("Nur davor-55", "Nur davor", 55)
            ]
        );
        for g in &da {
            let name = herausholen(o.pfad(), &g.kennung).unwrap();
            assert_eq!(name.as_deref(), Some(g.name.as_str()));
        }
        assert!(liste(o.pfad()).is_empty(), "alles ist zurück");
    }

    /// Die Kennung kommt von außen und wird ein Pfad: Nur, was das Löschen selbst vergeben hat, ist eine.
    #[test]
    fn eine_fremde_kennung_ist_kein_pfad() {
        let o = Testordner::neu("papierkorb-kennung");
        assert_eq!(zerlege("Mein Set-77"), Some(("Mein Set", 77)));
        for fremd in [
            "../Mein Set-77",
            r"..\x-1",
            "Mein Set",
            "Mein Set-",
            "x-+5",
            "-5",
            "",
        ] {
            assert_eq!(zerlege(fremd), None, "{fremd}");
            assert_eq!(herausholen(o.pfad(), fremd).unwrap(), None, "{fremd}");
        }
    }

    #[test]
    fn der_papierkorb_raeumt_nur_eigenes_und_den_aeltesten_zuerst() {
        let o = Testordner::neu("papierkorb-alt");
        let eben = 100 * TAG_MS;
        let lege = |name: String| std::fs::write(o.join(name), "xx").unwrap();
        let liegt = || {
            let mut namen: Vec<String> = std::fs::read_dir(o.pfad())
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            namen.sort();
            namen
        };
        let alt = eben - (TAGE + 1) * TAG_MS;
        let frisch = eben - (TAGE - 1) * TAG_MS;
        lege(format!("Alt-{alt}{ENDUNG}"));
        lege(format!("Alt-{alt}{ENDUNG}.previous"));
        lege(format!("Frisch-{frisch}{ENDUNG}"));
        lege(format!("Neu-{eben}{ENDUNG}"));
        let fremd = "Von Hand.projekt.json".to_string();
        lege(fremd.clone());

        aufraeumen(o.pfad(), eben, SUMME_MAX);
        let frisch = format!("Frisch-{frisch}{ENDUNG}");
        let neu = format!("Neu-{eben}{ENDUNG}");
        assert_eq!(liegt(), [frisch.as_str(), neu.as_str(), fremd.as_str()]);

        // Über der Obergrenze geht der älteste; das gerade gelöschte bleibt, auch wenn es allein darüber liegt.
        aufraeumen(o.pfad(), eben, 1);
        assert_eq!(liegt(), [neu.as_str(), fremd.as_str()]);
    }
}
