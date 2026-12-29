//! Atomare Listenänderungen. Aufrufer hält das vorhandene Bibliotheksschloss.
use std::hash::{Hash, Hasher};

use super::{Bibliothek, setze_playlist, setze_tags, vereinheitliche};

/// Undurchsichtiger Inhaltsstand; nicht als Zahl im JSON übertragen.
pub fn listenstand(liste: Option<&[String]>) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    liste.hash(&mut h);
    format!("{:016x}", h.finish())
}

pub fn playliststand(b: &Bibliothek, name: &str) -> String {
    listenstand(
        b.playlists
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.pfade.as_slice()),
    )
}

#[derive(Debug, Clone, Copy, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaylistTat {
    #[default]
    Setzen,
    Dazu,
    Entfernen,
    Loeschen,
    Umbenennen,
}

fn pruefe_stand(ist: &str, erwartet: Option<&str>) -> Result<(), String> {
    if erwartet.is_some_and(|e| e != ist) {
        Err("Bibliothek geändert: Der erwartete Listenstand gilt nicht mehr. Neu lesen; nichts geändert.".into())
    } else {
        Ok(())
    }
}

pub fn tags(
    b: &mut Bibliothek,
    pfad: &str,
    neu: &[String],
    erwartet: Option<&str>,
    dazu: bool,
) -> Result<bool, String> {
    if dazu && erwartet.is_none() {
        return Err("Anhängen braucht den erwarteten Tagstand".into());
    }
    let pfad = vereinheitliche(std::path::Path::new(pfad));
    let alt = b
        .eintraege
        .iter()
        .find(|e| e.pfad.eq_ignore_ascii_case(&pfad))
        .ok_or("Der Track steht nicht in der Bibliothek")?;
    let pfad = alt.pfad.clone();
    pruefe_stand(&listenstand(Some(&alt.tags)), erwartet)?;
    let mut alle = if dazu { alt.tags.clone() } else { Vec::new() };
    alle.extend_from_slice(neu);
    setze_tags(b, &pfad, &alle)
}

pub fn playlist(
    b: &mut Bibliothek,
    name: &str,
    pfade: Vec<String>,
    erwartet: Option<&str>,
    tat: PlaylistTat,
    neu: Option<&str>,
) -> Result<(), String> {
    if !matches!(tat, PlaylistTat::Setzen) && erwartet.is_none() {
        return Err("Diese Playlistaktion braucht den erwarteten Listenstand".into());
    }
    let name = super::playlist_name(name)?;
    pruefe_stand(&playliststand(b, name), erwartet)?;
    let alt = b.playlists.iter().find(|p| p.name == name);
    match tat {
        PlaylistTat::Setzen => setze_playlist(b, name, pfade),
        PlaylistTat::Dazu => {
            if pfade.is_empty() {
                return Err("Mindestens ein Pfad zum Anhängen nötig".into());
            }
            let mut alle = alt.map(|p| p.pfade.clone()).unwrap_or_default();
            for p in pfade {
                let p = vereinheitliche(std::path::Path::new(&p));
                let p = b
                    .eintraege
                    .iter()
                    .find(|e| e.pfad.eq_ignore_ascii_case(&p))
                    .ok_or("Ein genannter Pfad steht nicht in der Bibliothek; nichts geändert")?
                    .pfad
                    .clone();
                if !alle.contains(&p) {
                    alle.push(p);
                }
            }
            match b.playlists.iter_mut().find(|p| p.name == name) {
                Some(p) => p.pfade = alle,
                None => b.playlists.push(super::Playlist {
                    name: name.into(),
                    pfade: alle,
                }),
            }
            b.playlists.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(())
        }
        PlaylistTat::Entfernen => {
            let alt = alt.ok_or("Die Playlist gibt es nicht")?;
            let weg: Vec<String> = pfade
                .iter()
                .map(|p| vereinheitliche(std::path::Path::new(p)))
                .collect();
            let rest: Vec<String> = alt
                .pfade
                .iter()
                .filter(|p| !weg.iter().any(|w| w.eq_ignore_ascii_case(p)))
                .cloned()
                .collect();
            if rest.is_empty() {
                return Err("Damit bliebe kein Track; zum Löschen loeschen verwenden".into());
            }
            if rest.len() == alt.pfade.len() {
                return Err("Keiner der genannten Pfade steht in der Playlist".into());
            }
            if let Some(p) = b.playlists.iter_mut().find(|p| p.name == name) {
                p.pfade = rest;
            }
            Ok(())
        }
        PlaylistTat::Loeschen => {
            if alt.is_none() {
                return Err("Die Playlist gibt es nicht".into());
            }
            setze_playlist(b, name, Vec::new())
        }
        PlaylistTat::Umbenennen => {
            alt.ok_or("Die Playlist gibt es nicht")?;
            let neu = super::playlist_name(neu.ok_or("Der neue Name fehlt")?)?;
            if b.playlists.iter().any(|p| p.name == neu) {
                return Err("Der neue Playlistname ist bereits belegt".into());
            }
            if let Some(p) = b.playlists.iter_mut().find(|p| p.name == name) {
                p.name = neu.into();
            }
            b.playlists.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ein_fremder_listenstand_schreibt_nichts_und_append_bewahrt_die_reihenfolge() {
        let mut b = Bibliothek::default();
        for name in ["a", "b", "c"] {
            b.eintraege.push(super::super::Eintrag {
                pfad: name.into(),
                ..Default::default()
            });
        }
        setze_playlist(&mut b, "Set", vec!["b".into(), "a".into()]).unwrap();
        let stand = playliststand(&b, "Set");
        playlist(
            &mut b,
            "Set",
            vec!["c".into()],
            Some(&stand),
            PlaylistTat::Dazu,
            None,
        )
        .unwrap();
        let vorher = b.playlists.clone();
        assert!(
            playlist(
                &mut b,
                "Set",
                vec![],
                Some(&stand),
                PlaylistTat::Loeschen,
                None
            )
            .is_err()
        );
        assert_eq!(b.playlists, vorher);
        assert_eq!(b.playlists[0].pfade, ["b", "a", "c"]);
        let stand = playliststand(&b, "Set");
        for weg in [
            vec!["fremd".into()],
            vec!["a".into(), "b".into(), "c".into()],
        ] {
            assert!(
                playlist(
                    &mut b,
                    "Set",
                    weg,
                    Some(&stand),
                    PlaylistTat::Entfernen,
                    None
                )
                .is_err()
            );
            assert_eq!(b.playlists, vorher);
        }
        playlist(
            &mut b,
            "Set",
            vec![],
            Some(&stand),
            PlaylistTat::Umbenennen,
            Some("Neu"),
        )
        .unwrap();
        assert_eq!(b.playlists.len(), 1);
        assert_eq!(b.playlists[0].name, "Neu");
        assert_eq!(b.playlists[0].pfade, ["b", "a", "c"]);
    }

    #[test]
    fn tags_cas_und_ungueltige_tat_sind_atomar() {
        let mut b = Bibliothek::default();
        b.eintraege.push(super::super::Eintrag {
            pfad: "a".into(),
            tags: vec!["alt".into()],
            ..Default::default()
        });
        let stand = listenstand(Some(&b.eintraege[0].tags));
        tags(&mut b, "a", &["neu".into()], Some(&stand), true).unwrap();
        assert!(tags(&mut b, "a", &[], Some(&stand), false).is_err());
        assert_eq!(b.eintraege[0].tags, ["alt", "neu"]);
        let stand = listenstand(Some(&b.eintraege[0].tags));
        assert!(tags(&mut b, "a", &["".into()], Some(&stand), true).is_err());
        assert_eq!(b.eintraege[0].tags, ["alt", "neu"]);
    }

    #[test]
    fn umbenennen_erhaelt_auch_eine_leere_playlist_und_dangling_pfade() {
        let mut b = Bibliothek::default();
        for (name, pfade) in [
            ("Leer", vec![]),
            ("Alt", vec!["nicht-mehr-im-katalog".into()]),
        ] {
            b.playlists.push(super::super::Playlist {
                name: name.into(),
                pfade: pfade.clone(),
            });
            let stand = playliststand(&b, name);
            let neu = format!("Neu-{name}");
            playlist(
                &mut b,
                name,
                vec![],
                Some(&stand),
                PlaylistTat::Umbenennen,
                Some(&neu),
            )
            .unwrap();
            assert_eq!(
                b.playlists.iter().find(|p| p.name == neu).unwrap().pfade,
                pfade
            );
            assert!(!b.playlists.iter().any(|p| p.name == name));
        }
    }
}
