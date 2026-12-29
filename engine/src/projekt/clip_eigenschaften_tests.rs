use super::*;

#[test]
fn clipfarbe_und_stumm_reisen_durch_sicht_und_alte_schreiber() {
    let raw = serde_json::json!({"v":2,"tempo":120,"spuren":[{}],"clips":[{"id":"clip","pfad":"q.wav","spur":0,"startTakt":0,"laengeTakte":2,"db":-3,"stumm":true,"farbe":6}]});
    let mut p = migration::migrate(&raw, "clip-eigenschaften").unwrap();
    assert!(p.clips[0].muted);
    assert_eq!(p.clips[0].color, Some(6));
    assert_eq!(p.clips[0].gain_db, -3.0);
    let mut sicht = migration::export_cut_v2(&p).unwrap();
    assert_eq!(sicht["clips"][0]["stumm"], true);
    assert_eq!(sicht["clips"][0]["farbe"], 6);
    // Ein alter Schreiber darf Felder, die er nicht kennt, nicht zuruecksetzen.
    let clip = sicht["clips"][0].as_object_mut().unwrap();
    clip.remove("stumm");
    clip.remove("farbe");
    migration::merge_cut_v2(&mut p, &sicht, "clip-eigenschaften").unwrap();
    assert!(p.clips[0].muted);
    assert_eq!(p.clips[0].color, Some(6));
    let mut alt = serde_json::to_value(&p).unwrap();
    let clip = alt["clips"][0].as_object_mut().unwrap();
    clip.remove("muted");
    clip.remove("color");
    let geladen: Project = serde_json::from_value(alt).unwrap();
    assert!(!geladen.clips[0].muted);
    assert_eq!(geladen.clips[0].color, None);
}
