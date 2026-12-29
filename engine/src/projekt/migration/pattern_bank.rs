//! Alte Musterbanken verlustfrei vom Kanalzug trennen.

use crate::projekt::Project;
use serde_json::Value;

pub(super) fn promote(project: &mut Project) {
    // Sind beide Orte belegt, wird keiner verworfen. Die eigene Erweiterung
    // gilt; der Altwert bleibt für eine ausdrückliche Bereinigung erhalten.
    if project.extensions.contains_key("seqPatternBank") {
        return;
    }
    let Some(workspace) = project
        .extensions
        .get_mut("seqArbeitsplatz")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    if workspace.get("musterbank").is_some_and(Value::is_array) {
        let bank = workspace.remove("musterbank").expect("zuvor geprüft");
        project.extensions.insert("seqPatternBank".into(), bank);
    }
}

#[cfg(test)]
mod tests {
    use crate::projekt::{ObjectId, Project, migration};
    use serde_json::json;

    #[test]
    fn alte_bank_wird_beim_laden_getrennt_und_beim_naechsten_laden_behalten() {
        let mut project = Project::with_id(ObjectId("bank-alt".into()), "Altbank".into());
        let bank = json!([{"id":"bank:1","pattern":{"notes":[{"pitch":72}]},"favorite":true}]);
        project.extensions.insert(
            "seqArbeitsplatz".into(),
            json!({"kanalzug":{"seqFader":0.75},"musterbank":bank}),
        );
        let loaded = migration::decode(&serde_json::to_string(&project).unwrap(), "bank").unwrap();
        assert_eq!(loaded.extensions["seqPatternBank"], bank);
        assert_eq!(
            loaded.extensions["seqArbeitsplatz"],
            json!({"kanalzug":{"seqFader":0.75}})
        );
        assert_eq!(
            migration::decode(&serde_json::to_string(&loaded).unwrap(), "bank").unwrap(),
            loaded
        );
    }

    #[test]
    fn doppelte_orte_und_unbekannte_formen_werden_nicht_verworfen() {
        for legacy in [json!([{"id":"alt"}]), json!({"unbekannt":true})] {
            let mut project =
                Project::with_id(ObjectId("bank-doppelt".into()), "Doppelbank".into());
            project
                .extensions
                .insert("seqArbeitsplatz".into(), json!({"musterbank":legacy}));
            project
                .extensions
                .insert("seqPatternBank".into(), json!([{"id":"neu"}]));
            let loaded =
                migration::decode(&serde_json::to_string(&project).unwrap(), "bank").unwrap();
            assert_eq!(loaded.extensions, project.extensions);
        }
    }
}
