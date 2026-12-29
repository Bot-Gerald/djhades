//! Favoriten bleiben als vollständige Referenzdatei erhalten. Alle fachlichen
//! Schreibwege erreichen diese Prüfung unter dem Datei-CAS.

use super::*;
use serde::Deserialize;
use serde_json::json;

const PROTECTION: &str = "favoriteProtection";
pub(super) const DELETE_PROTECTED: &str =
    "Favorit geschuetzt; vor dem Loeschen den Schutz ausdruecklich freigeben";

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Protection {
    #[serde(default)]
    project: bool,
    #[serde(default)]
    pattern_ids: Vec<String>,
}

fn protection(project: &Project) -> Result<Protection, String> {
    let Some(value) = project.extensions.get(PROTECTION) else {
        return Ok(Protection::default());
    };
    let protection: Protection = serde_json::from_value(value.clone())
        .map_err(|e| format!("Favoritenschutz ist ungueltig: {e}"))?;
    if protection
        .pattern_ids
        .iter()
        .any(|id| !project.patterns.iter().any(|pattern| pattern.id.0 == *id))
    {
        return Err("Favoritenschutz nennt eine fehlende Musterkennung".into());
    }
    Ok(protection)
}

/// Auswahl und reine Schutzverwaltung sind keine musikalische Bearbeitung.
/// Jede andere Änderung verzweigt die komplette Fassung: gemeinsame Klänge,
/// Samples, Tempo und Routing gehören ebenfalls zur geschützten Referenz.
fn musical_content(project: &Project) -> Project {
    let mut content = project.clone();
    content.edit_revision = 0;
    content.extensions.remove(PROTECTION);
    // Familie und Bewertung beschreiben die Fassung, ändern aber keinen Klang.
    content.extensions.remove("variantFamily");
    content.extensions.remove("variantRatings");
    if let Some(seq) = content.global_sequencer.as_mut() {
        neutral_selection(&mut seq.state);
    }
    for deck in &mut content.decks {
        if let Some(seq) = deck.sequencer.as_mut() {
            neutral_selection(seq);
        }
    }
    content
}

fn neutral_selection(state: &mut crate::projekt::SequencerState) {
    if let Some(first) = state.pattern_ids.first() {
        state.selected_pattern_id = first.clone();
        state.playing_pattern_id = first.clone();
    }
    state.playing = false;
    // Wie die Auswahl eine Frage des Abspielens: Wer an einem geschützten Favoriten ein Muster anklickt, schaltet
    // die Kette aus — davon entsteht keine Variantendatei. Ihre Glieder (`chain`) bleiben geschützt.
    state.chain_enabled = false;
}

#[derive(Debug)]
pub struct VariantWrite {
    pub name: String,
    pub source: String,
    pub revision: String,
    pub edit_revision: u64,
    pub before: Project,
    pub after: Project,
}

/// Aufruf erst nach erfolgreichem CAS und unter dem Schloss des Originals.
/// Der neue Name wird nochmals mit `neu` geprüft; kein vorhandenes Ziel wird
/// überschrieben. Die Variantengeschichte gehört ausschließlich dem neuen Namen.
pub(super) fn preserve_reference(
    folder: &Path,
    name: &str,
    target: &Path,
    project: &Project,
) -> Result<(), SchreibFehler> {
    preserve_reference_nach(folder, name, target, project, None)
}

/// Wie [`preserve_reference`], mit dem Stand der Datei aus einer Lesung unter demselben, noch gehaltenen Schloss.
/// Nur für ein Modell aus der Hauptdatei; sonst `None` und der Weg über `ablage::load`.
pub(super) fn preserve_reference_nach(
    folder: &Path,
    name: &str,
    target: &Path,
    project: &Project,
    bekannt: Option<(&Project, &str)>,
) -> Result<(), SchreibFehler> {
    if !target.exists() && !ablage::previous_path(target).exists() {
        return protection(project)
            .map(|_| ())
            .map_err(SchreibFehler::Platte);
    }
    let geladen;
    let (previous_project, previous_revision): (&Project, Option<String>) = match bekannt {
        Some((vorher, revision)) => (vorher, Some(revision.to_string())),
        None => match ablage::load(target, &target.to_string_lossy()) {
            Ok(previous) => {
                geladen = previous;
                (&geladen.project, geladen.primary_revision.clone())
            }
            // Eine gehaltene Datei ist nicht unlesbar: Ohne den Blick hinein gälte ihr Schutz nicht.
            Err(grund) if ablage::ist_gesperrt(&grund) => return Err(SchreibFehler::Platte(grund)),
            // Ein bereits unlesbares Dokument ohne lesbaren Vorgänger darf über
            // den bestehenden Wiederherstellungsweg ersetzt werden.
            Err(_) => return Ok(()),
        },
    };
    let protection = protection(previous_project).map_err(SchreibFehler::Platte)?;
    if (!protection.project && protection.pattern_ids.is_empty())
        || musical_content(previous_project) == musical_content(project)
    {
        return self::protection(project)
            .map(|_| ())
            .map_err(SchreibFehler::Platte);
    }
    let mut random = [0u8; 8];
    crate::zufall::fuelle(&mut random)
        .map_err(|e| SchreibFehler::Platte(format!("Variantenkennung fehlt: {e}")))?;
    let suffix: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    // Erlaubte Projektnamen sind ASCII; Schneiden kann kein Zeichen zerlegen.
    let prefix = &name[..name.len().min(NAME_MAX - 26)];
    let variant_name = format!("{} Variante {suffix}", prefix.trim_end());
    let mut variant = project.clone();
    variant.name = variant_name.clone();
    variant.id = ObjectId(format!("variant:{suffix}"));
    variant.extensions.remove(PROTECTION);
    let mut family = previous_project
        .extensions
        .get("variantFamily")
        .filter(|value| value.is_object())
        .cloned()
        .unwrap_or_else(|| {
            json!({"id":previous_project.id.0,"root":{
                "project":name,"id":previous_project.id.0,"revision":previous_revision
            }})
        });
    // Eine automatische Schutzkopie erbt die Familie, nicht das Besturteil.
    if let Some(metadata) = family.as_object_mut() {
        metadata.insert("rating".into(), json!(0));
        metadata.insert("kind".into(), json!("variant"));
        metadata.insert("exports".into(), json!([]));
        metadata.insert(
            "parent".into(),
            json!({"project":name,"id":previous_project.id.0,"revision":previous_revision}),
        );
    }
    variant.extensions.insert("variantFamily".into(), family);
    variant.extensions.remove("variantRatings");
    variant.extensions.insert(
        "variantOf".into(),
        json!({
            "project":name,"revision":previous_revision
        }),
    );
    let revision =
        schreibe_kanonisch_geprueft_in(folder, &variant_name, &variant, Some(REVISION_NEU))?;
    // Der Ursprung bleibt unverändert; die erste Änderung ist in der Variante
    // rücknehmbar, sofern der bestehende Bearbeitungsdienst sie unterstützt.
    let mut baseline = previous_project.clone();
    baseline.name = variant.name.clone();
    baseline.id = variant.id.clone();
    baseline.extensions = variant.extensions.clone();
    Err(SchreibFehler::Variante(Box::new(VariantWrite {
        name: variant_name,
        source: name.to_string(),
        revision,
        edit_revision: variant.edit_revision,
        before: baseline,
        after: variant,
    })))
}

/// Eine Umleitung ist eine erfolgreiche Sicherung mit verbindlichem Zielnamen.
/// Die gemeinsamen Antwortzweige melden nur die Variante als geschrieben.
pub(super) fn response(write: VariantWrite, session: Option<u32>) -> Response {
    melde_geschrieben(&write.name, "kanonisch", &write.revision, session);
    let history = merke_bearbeitung(
        &write.name,
        session,
        Some(&write.before),
        Some(&write.after),
        &write.revision,
    );
    let body = json!({"projekt":write.name,"varianteVon":write.source,
        "revision":write.revision,"editRevision":write.edit_revision,
        "bearbeitung":history,"hinweis":"Favorit erhalten; Änderung als neue Variante gespeichert."});
    let mut response = mit_edit_revision(
        json_mit_revision(body.to_string(), &write.revision),
        write.edit_revision,
    );
    if let Ok(value) = header::HeaderValue::from_str(&write.name) {
        response.headers_mut().insert("x-hades-projekt", value);
    }
    response
}

/// Auch wahr, solange ein anderes Programm die Datei hält: [`preserve_reference`] sieht dann noch einmal hinein und sagt
/// notfalls ab. „Kein Schutz“ hieße hier überschreiben.
pub(super) fn has_protection(target: &Path) -> bool {
    match ablage::load(target, &target.to_string_lossy()) {
        Ok(loaded) => loaded.project.extensions.contains_key(PROTECTION),
        Err(grund) => ablage::ist_gesperrt(&grund),
    }
}

pub(super) fn may_delete(target: &Path) -> Result<(), String> {
    let loaded = match ablage::load(target, &target.to_string_lossy()) {
        Ok(loaded) => loaded,
        Err(grund) if ablage::ist_gesperrt(&grund) => return Err(grund),
        Err(_) => return Ok(()),
    };
    let protection = protection(&loaded.project)?;
    if protection.project || !protection.pattern_ids.is_empty() {
        return Err(DELETE_PROTECTED.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        migration::decode(
            &json!({"name":"Favorit","sequenzer":{
                "stimmen":4,"musterAlle":vec![vec![vec![false;16];4];8]
            }})
            .to_string(),
            "favoriten-test",
        )
        .unwrap()
    }

    fn protected(project: &mut Project) {
        project.extensions.insert(
            PROTECTION.into(),
            json!({
                "project":false,"patternIds":[project.patterns[4].id.0]
            }),
        );
    }

    #[test]
    fn muster_fuenf_ist_gespeichert_und_schutzverwaltung_ist_kein_klanggriff() {
        let mut p = project();
        let before = musical_content(&p);
        protected(&mut p);
        assert_eq!(protection(&p).unwrap().pattern_ids.len(), 1);
        assert_eq!(before, musical_content(&p));
        p.patterns[4].length.tick *= 2;
        assert_ne!(before, musical_content(&p));
    }

    #[test]
    fn familien_und_bewertungen_sind_metadaten_klangbindungen_bleiben_geschuetzt() {
        let mut p = project();
        let before = musical_content(&p);
        p.extensions.insert(
            "variantFamily".into(),
            json!({"id":"familie","rating":5,"kind":"final","exports":[]}),
        );
        p.extensions
            .insert("variantRatings".into(), json!({"muster":5}));
        assert_eq!(before, musical_content(&p));
        p.extensions
            .insert("patternSounds".into(), json!({"muster":["andere-spur"]}));
        assert_ne!(before, musical_content(&p));
    }

    #[test]
    fn beste_geschuetzte_fassung_bleibt_bewertet_ihre_variante_hat_eine_herkunft() {
        let folder = crate::testordner::Testordner::neu("varianten-familie");
        let mut p = project();
        protected(&mut p);
        let r = schreibe_kanonisch_geprueft_in(&folder, "Beste", &p, Some(REVISION_NEU)).unwrap();
        p.extensions.insert(
            "variantFamily".into(),
            json!({"id":"familie","root":{"project":"Ursprung"},"rating":5,"kind":"final"}),
        );
        let r = schreibe_kanonisch_geprueft_in(&folder, "Beste", &p, Some(&r)).unwrap();
        let original = std::fs::read(datei_in(&folder, "Beste").unwrap()).unwrap();
        p.patterns[0].length.tick *= 2;
        let Err(SchreibFehler::Variante(write)) =
            schreibe_kanonisch_geprueft_in(&folder, "Beste", &p, Some(&r))
        else {
            panic!("Schutzvariante erwartet")
        };
        let variant = lies_kanonisch_in(&folder, &write.name).unwrap().unwrap();
        let family = &variant.projekt.extensions["variantFamily"];
        assert_eq!(family["id"], "familie");
        assert_eq!(family["parent"]["revision"], r);
        assert_eq!(family["parent"]["project"], "Beste");
        assert_eq!(family["rating"], 0);
        assert_eq!(family["kind"], "variant");
        assert_eq!(family["exports"], json!([]));
        assert_eq!(
            std::fs::read(datei_in(&folder, "Beste").unwrap()).unwrap(),
            original
        );
    }

    #[test]
    fn kanonischer_schreibweg_erhaelt_original_und_fuehrt_variante_fort() {
        let folder = crate::testordner::Testordner::neu("favorit-variante");
        let mut p = project();
        protected(&mut p);
        let revision =
            schreibe_kanonisch_geprueft_in(&folder, "Favorit", &p, Some(REVISION_NEU)).unwrap();
        let original = std::fs::read(datei_in(&folder, "Favorit").unwrap()).unwrap();
        let mut changed = p.clone();
        changed.patterns[4].length.tick *= 2;
        // Auch gleichzeitiges Entfernen des Schutzfelds umgeht ihn nicht.
        changed.extensions.remove(PROTECTION);
        let Err(SchreibFehler::Variante(write)) =
            schreibe_kanonisch_geprueft_in(&folder, "Favorit", &changed, Some(&revision))
        else {
            panic!("Variante erwartet")
        };
        assert_eq!(
            std::fs::read(datei_in(&folder, "Favorit").unwrap()).unwrap(),
            original
        );
        let variant = lies_kanonisch_in(&folder, &write.name).unwrap().unwrap();
        assert_ne!(variant.projekt.id, p.id);
        assert_eq!(
            variant.projekt.patterns[4].length,
            changed.patterns[4].length
        );
        assert!(!variant.projekt.extensions.contains_key(PROTECTION));
        assert!(
            schreibe_kanonisch_geprueft_in(
                &folder,
                &write.name,
                &variant.projekt,
                Some(&variant.revision)
            )
            .is_ok()
        );
        assert!(matches!(
            schreibe_kanonisch_geprueft_in(&folder, "Favorit", &changed, Some("veraltet")),
            Err(SchreibFehler::Konflikt { .. })
        ));
    }

    /// Eine gehaltene Datei ist nicht unlesbar. Gälte ihr Schutz solange nicht, löschte oder überschriebe der nächste
    /// Griff den Favoriten, sobald der Virenscanner loslässt.
    #[cfg(windows)]
    #[test]
    fn eine_gehaltene_datei_hebt_den_schutz_nicht_auf() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = crate::testordner::Testordner::neu("favorit-gehalten");
        let mut p = project();
        protected(&mut p);
        schreibe_kanonisch_geprueft_in(&folder, "Gehalten", &p, Some(REVISION_NEU)).unwrap();
        let datei = datei_in(&folder, "Gehalten").unwrap();
        p.patterns[4].length.tick *= 2;
        let halter = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&datei)
            .unwrap();
        assert!(ablage::ist_gesperrt(&may_delete(&datei).unwrap_err()));
        assert!(has_protection(&datei));
        assert!(matches!(
            preserve_reference(&folder, "Gehalten", &datei, &p),
            Err(SchreibFehler::Platte(grund)) if ablage::ist_gesperrt(&grund)
        ));
        drop(halter);
        assert_eq!(may_delete(&datei).unwrap_err(), DELETE_PROTECTED);
        assert!(matches!(
            preserve_reference(&folder, "Gehalten", &datei, &p),
            Err(SchreibFehler::Variante(_))
        ));
    }

    #[test]
    fn alle_dokumentwege_sichern_variante_statt_muster_fuenf_zu_ersetzen() {
        for way in [
            "kanonisch",
            "raster",
            "timing",
            "bearbeitung",
            "legacy",
            "roh",
        ] {
            let folder = crate::testordner::Testordner::neu(&format!("favorit-{way}"));
            let name = format!("Favorit-{way}");
            let mut p = project();
            // Eine bewusst freie Note macht auch die Quantisierung wirksam.
            p.patterns[4].notes.push(crate::projekt::Note {
                id: ObjectId("favorite-note".into()),
                track_id: p.tracks[0].id.clone(),
                start: crate::projekt::MusicalTime {
                    tick: 137,
                    sub_tick: 0,
                },
                duration: crate::projekt::MusicalTime {
                    tick: 240,
                    sub_tick: 0,
                },
                pitch: 36,
                velocity: 100,
                release_velocity: 0,
                mode: crate::projekt::NoteMode::OneShot,
                ratchet: 1,
                original_start: None,
                ratchet_shape: None,
                flam: None,
                chance: None,
                runde: None,
                silbe: None,
            });
            protected(&mut p);
            let revision =
                schreibe_kanonisch_geprueft_in(&folder, &name, &p, Some(REVISION_NEU)).unwrap();
            let original = std::fs::read(datei_in(&folder, &name).unwrap()).unwrap();
            let mut changed = p.clone();
            changed.patterns[4].notes[0].pitch = 39;
            let pattern = &p.patterns[4].id.0;
            let response = match way {
                "kanonisch" | "legacy" => antwort_sichern_mit_format(
                    &folder,
                    &name,
                    &serde_json::to_string(&changed).unwrap(),
                    Some(&revision),
                    if way == "kanonisch" {
                        ProjektFormat::Kanonisch
                    } else {
                        ProjektFormat::Legacy
                    },
                    Some(93),
                ),
                "raster" => antwort_raster_sichern(
                    &folder,
                    &name,
                    &json!({"muster":pattern,"slot":{"muster":[[false,true],[],[],[]]}})
                        .to_string(),
                    Some(&revision),
                    Some(93),
                ),
                "timing" => antwort_timing_sichern(
                    &folder,
                    &name,
                    &json!({"muster":pattern,"start":{"nenner":8},"staerke":100}).to_string(),
                    Some(&revision),
                    Some(93),
                ),
                "bearbeitung" => antwort_bearbeitung_sichern(
                    &folder,
                    &name,
                    &json!({"tat":"notenSetzen","ziel":{"muster":pattern},"geltung":"quelle",
                        "noten":changed.patterns[4].notes})
                    .to_string(),
                    Some(&revision),
                    Some(93),
                ),
                _ => {
                    let Err(SchreibFehler::Variante(write)) = schreibe_gepruef_in(
                        &folder,
                        &name,
                        &serde_json::to_string(&changed).unwrap(),
                        Some(&revision),
                    ) else {
                        panic!("Roher Weg braucht eine Variante")
                    };
                    super::response(*write, Some(93))
                }
            };
            assert_eq!(response.status(), StatusCode::OK, "{way}");
            let variant_name = response.headers()["x-hades-projekt"].to_str().unwrap();
            assert_ne!(variant_name, name);
            assert_eq!(
                std::fs::read(datei_in(&folder, &name).unwrap()).unwrap(),
                original,
                "{way}"
            );
            let variant = lies_kanonisch_in(&folder, variant_name).unwrap().unwrap();
            assert_ne!(variant.projekt.patterns[4], p.patterns[4], "{way}");
            assert!(may_delete(&datei_in(&folder, &name).unwrap()).is_err());
        }
    }

    #[test]
    fn reine_schutzverwaltung_und_auswahl_bleiben_im_original() {
        let folder = crate::testordner::Testordner::neu("favorit-verwaltung");
        let mut p = project();
        let zustand = &mut p.global_sequencer.as_mut().unwrap().state;
        zustand.chain = vec![crate::projekt::PatternRepeat::new(
            zustand.pattern_ids[0].clone(),
            2,
        )];
        zustand.chain_enabled = false;
        let r =
            schreibe_kanonisch_geprueft_in(&folder, "Verwaltung", &p, Some(REVISION_NEU)).unwrap();
        protected(&mut p);
        let r = schreibe_kanonisch_geprueft_in(&folder, "Verwaltung", &p, Some(&r)).unwrap();
        p.global_sequencer
            .as_mut()
            .unwrap()
            .state
            .selected_pattern_id = p.patterns[4].id.clone();
        let r = schreibe_kanonisch_geprueft_in(&folder, "Verwaltung", &p, Some(&r)).unwrap();
        // Der Kettenschalter gehört zur Auswahl, die Glieder der Kette zur geschützten Fassung.
        p.global_sequencer.as_mut().unwrap().state.chain_enabled = true;
        let r = schreibe_kanonisch_geprueft_in(&folder, "Verwaltung", &p, Some(&r)).unwrap();
        let mut andere_kette = p.clone();
        andere_kette.global_sequencer.as_mut().unwrap().state.chain[0].repeats = 3;
        assert_ne!(musical_content(&p), musical_content(&andere_kette));
        p.extensions.remove(PROTECTION);
        assert!(schreibe_kanonisch_geprueft_in(&folder, "Verwaltung", &p, Some(&r)).is_ok());
        assert!(may_delete(&datei_in(&folder, "Verwaltung").unwrap()).is_ok());
        assert_eq!(liste_in(&folder).len(), 1);
    }
}
