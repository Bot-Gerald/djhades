//! Aufräumen: erst zählen, dann wegnehmen, und ein Weg zurück.
//!
//! Ein Titel, dessen Laufwerk oder oberster Ordner gerade fehlt, bleibt: Eine abgezogene Platte ist kein Grund, ihre Hotcues, Sterne und Listen
//! zu vergessen. Was weggenommen wird, liegt danach neben der Bibliothek (`bibliothek.json.vor-aufraeumen`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::{Bibliothek, Eintrag, als_text, ziel};
use crate::bestandsdatei;

/// Welche Titel keine Datei mehr haben.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Fehlend {
    pub ohne_angaben: Vec<String>,
    /// Titel, an denen etwas Eigenes hängt (siehe [`traegt_eigenes`]) oder die in einer Liste stehen.
    pub mit_angaben: Vec<String>,
    /// Titel, deren Laufwerk oder oberster Ordner gerade fehlt, gezählt je Ort. Sie bleiben.
    pub fern: BTreeMap<String, usize>,
}

fn traegt_eigenes(e: &Eintrag) -> bool {
    e.bewertung > 0
        || e.farbe.is_some()
        || !e.tags.is_empty()
        || e.von_hand
        || e.hotcues.iter().any(Option::is_some)
        || !e.marken.is_empty()
}

/// So viele Ordner von außen her müssen da sein, damit eine fehlende Datei wirklich fehlt. Unter Windows sind es das Laufwerk und der
/// oberste Ordner darauf. Auf Mac und Linux hängt ein Datenträger tiefer im Baum: Dort zählt alles bis zu seinem Einhängepunkt.
fn orte_bis_zum_datentraeger(datei: &Path) -> usize {
    const EINHAENGEPUNKTE: [(&str, usize); 4] = [
        ("/Volumes", 3),
        ("/mnt", 3),
        ("/media", 4),
        ("/run/media", 5),
    ];
    EINHAENGEPUNKTE
        .iter()
        .find(|(ort, _)| datei.starts_with(ort))
        .map_or(2, |&(_, tiefe)| tiefe)
}

/// Ein Einhängepunkt bleibt nach dem Abziehen oft als leerer Ordner stehen; der gilt als nicht da.
fn ist_da(ort: &Path, einhaengepunkt: bool) -> bool {
    ort.exists()
        && !(einhaengepunkt && std::fs::read_dir(ort).is_ok_and(|mut d| d.next().is_none()))
}

/// Auf einer Kopie, ohne das Bibliotheksschloss: Ein Netzlaufwerk, das nicht antwortet, hielte sonst Suche, Sortierung und
/// Listen an.
pub fn sieh_nach(b: &Bibliothek) -> Fehlend {
    let in_listen: HashSet<&str> = b
        .playlists
        .iter()
        .flat_map(|liste| liste.pfade.iter().map(String::as_str))
        .collect();
    // Je Ort einmal fragen: Alle Titel einer Platte teilen sich die Antwort.
    let mut da: HashMap<&Path, bool> = HashMap::new();
    let mut fehlend = Fehlend::default();
    for e in &b.eintraege {
        let datei = Path::new(&e.pfad);
        let ordner: Vec<&Path> = datei
            .ancestors()
            .skip(1)
            .filter(|ort| !ort.as_os_str().is_empty())
            .collect();
        // Von außen: das Laufwerk oder die Freigabe, dann der oberste Ordner darauf.
        let bis = orte_bis_zum_datentraeger(datei);
        let fern = ordner
            .iter()
            .rev()
            .take(bis)
            .enumerate()
            .find(|&(i, &ort)| {
                !*da.entry(ort)
                    .or_insert_with(|| ist_da(ort, bis > 2 && i + 1 == bis))
            });
        if let Some((_, ort)) = fern {
            *fehlend.fern.entry(ort.display().to_string()).or_default() += 1;
        } else if !datei.is_file() {
            if traegt_eigenes(e) || in_listen.contains(e.pfad.as_str()) {
                fehlend.mit_angaben.push(e.pfad.clone());
            } else {
                fehlend.ohne_angaben.push(e.pfad.clone());
            }
        }
    }
    fehlend
}

/// Nimmt Titel heraus, auch aus den Listen: Ein Pfad, der auf nichts zeigt, ist dort genauso wertlos. Sagt, wie viele.
pub fn nimm_heraus(b: &mut Bibliothek, weg: &HashSet<String>) -> usize {
    let vorher = b.eintraege.len();
    b.eintraege.retain(|e| !weg.contains(&e.pfad));
    for liste in &mut b.playlists {
        liste.pfade.retain(|pfad| !weg.contains(pfad));
    }
    vorher - b.eintraege.len()
}

fn beiseite_datei(bibliothek: &Path) -> PathBuf {
    bibliothek.with_extension("json.vor-aufraeumen")
}

pub fn beiseite(b: &Bibliothek) -> Result<Option<Bibliothek>, String> {
    bestandsdatei::lies(&beiseite_datei(&ziel(b))).map_err(|e| e.satz().to_string())
}

/// Legt beiseite, was gleich wegkommt. Was ein früheres Aufräumen genommen hat, bleibt darin.
pub fn lege_beiseite(b: &Bibliothek, weg: &HashSet<String>) -> Result<(), String> {
    let mut voll = b.clone();
    let mut behalten = weg.clone();
    if let Some(frueher) = beiseite(b)? {
        behalten.extend(frueher.eintraege.iter().map(|e| e.pfad.clone()));
        fuege_ein(&mut voll, frueher);
    }
    voll.eintraege.retain(|e| behalten.contains(&e.pfad));
    let (pfad, text) = als_text(&voll)?;
    let pfad = beiseite_datei(&pfad);
    bestandsdatei::lege_an_den_platz(&pfad, text.as_bytes())
        .map_err(|e| format!("{} nicht geschrieben: {e}", pfad.display()))
}

/// Der Weg zurück: setzt ein, was fehlt, jeden Titel in seinen Listen an seine alte Stelle. Sagt, wie viele Titel
/// wiedergekommen sind.
pub fn fuege_ein(b: &mut Bibliothek, alt: Bibliothek) -> usize {
    let platz: HashMap<String, usize> = b
        .eintraege
        .iter()
        .enumerate()
        .map(|(stelle, e)| (e.pfad.clone(), stelle))
        .collect();
    let mut wieder: HashSet<String> = HashSet::new();
    for alter in alt.eintraege {
        match platz.get(&alter.pfad) {
            None => {
                wieder.insert(alter.pfad.clone());
                b.eintraege.push(alter);
            }
            Some(&stelle) if traegt_eigenes(&alter) && !traegt_eigenes(&b.eintraege[stelle]) => {
                wieder.insert(alter.pfad.clone());
                b.eintraege[stelle] = alter;
            }
            Some(_) => {}
        }
    }
    for alte in &alt.playlists {
        let Some(liste) = b.playlists.iter_mut().find(|l| l.name == alte.name) else {
            continue;
        };
        let mut stelle = 0;
        for pfad in &alte.pfade {
            if let Some(da) = liste.pfade.iter().position(|p| p == pfad) {
                stelle = da + 1;
            } else if wieder.contains(pfad) {
                liste.pfade.insert(stelle, pfad.clone());
                stelle += 1;
            }
        }
    }
    wieder.len()
}

#[cfg(test)]
mod tests {
    use super::super::{Playlist, vereinheitliche};
    use super::*;
    use crate::testordner::Testordner;

    fn eintrag(pfad: &str, sterne: u8) -> Eintrag {
        Eintrag {
            pfad: pfad.to_string(),
            bewertung: sterne,
            ..Eintrag::default()
        }
    }

    fn liste(name: &str, pfade: &[&str]) -> Playlist {
        Playlist {
            name: name.to_string(),
            pfade: pfade.iter().map(|p| p.to_string()).collect(),
        }
    }

    /// Fehlt die Platte, fehlt nicht der Titel.
    #[test]
    fn eine_abgezogene_platte_ist_kein_grund_ihre_titel_zu_vergessen() {
        let ordner = Testordner::neu("aufraeumen-orte");
        std::fs::write(ordner.join("da.wav"), b"x").unwrap();
        let hier = |name: &str| vereinheitliche(&ordner.join(name));
        // Unter Windows ein freier Laufwerksbuchstabe, sonst ein Datenträger, der nicht eingehängt ist.
        let (platte, fehlt) = if cfg!(windows) {
            let frei = ('D'..='Z')
                .map(|b| format!("{b}:\\"))
                .find(|w| !Path::new(w).exists())
                .expect("ein freier Laufwerksbuchstabe");
            (frei.clone(), frei)
        } else {
            let platte = format!("/Volumes/hades-fehlt-{}", std::process::id());
            let da = Path::new("/Volumes").exists();
            (
                format!("{platte}/"),
                if da { platte } else { "/Volumes".into() },
            )
        };
        let wurzel = ordner.pfad().ancestors().last().unwrap();
        let ohne_ordner = wurzel.join(format!("hades-fehlt-{}", std::process::id()));
        let b = Bibliothek {
            eintraege: vec![
                eintrag(&hier("da.wav"), 5),
                eintrag(&hier("weg.wav"), 0),
                eintrag(&hier("weg mit Sternen.wav"), 3),
                eintrag(&hier("weg aus der Liste.wav"), 0),
                eintrag(
                    &vereinheitliche(Path::new(&format!("{platte}Musik/a.wav"))),
                    0,
                ),
                eintrag(
                    &vereinheitliche(Path::new(&format!("{platte}Musik/b.wav"))),
                    4,
                ),
                eintrag(&vereinheitliche(&ohne_ordner.join("c.wav")), 0),
            ],
            playlists: vec![liste("Set", &[&hier("weg aus der Liste.wav")])],
            ..Bibliothek::default()
        };

        let fehlend = sieh_nach(&b);
        assert_eq!(fehlend.ohne_angaben, [hier("weg.wav")]);
        assert_eq!(
            fehlend.mit_angaben,
            [hier("weg mit Sternen.wav"), hier("weg aus der Liste.wav")]
        );
        assert_eq!(
            fehlend.fern,
            BTreeMap::from([(fehlt, 2), (ohne_ordner.display().to_string(), 1)])
        );
        let ohne_datei = b
            .eintraege
            .iter()
            .filter(|e| !Path::new(&e.pfad).is_file())
            .count();
        assert_eq!(
            ohne_datei, 6,
            "Kontrolle: Nur nach der Datei gefragt wären es alle sechs"
        );
    }

    #[test]
    fn ein_datentraeger_haengt_auf_mac_und_linux_tiefer_im_baum() {
        for (datei, soll) in [
            ("/Volumes/USB/Musik/a.wav", 3),
            ("/mnt/platte/a.wav", 3),
            ("/media/anna/USB/a.wav", 4),
            ("/run/media/anna/USB/a.wav", 5),
            ("/home/anna/Musik/a.wav", 2),
        ] {
            assert_eq!(orte_bis_zum_datentraeger(Path::new(datei)), soll, "{datei}");
        }
        let ordner = Testordner::neu("aufraeumen-leer");
        assert!(!ist_da(ordner.pfad(), true), "leer stehen geblieben");
        assert!(
            ist_da(ordner.pfad(), false),
            "Kontrolle: ein gewöhnlicher Ordner darf leer sein"
        );
        std::fs::write(ordner.join("a.wav"), b"x").unwrap();
        assert!(ist_da(ordner.pfad(), true), "eingehängt");
    }

    #[test]
    fn aufgeraeumtes_kommt_samt_listenplatz_zurueck() {
        let ordner = Testordner::neu("aufraeumen-zurueck");
        let mut b = Bibliothek {
            eintraege: vec![eintrag("a", 0), eintrag("b", 4), eintrag("c", 0)],
            playlists: vec![liste("Set", &["b", "a", "c"]), liste("Gelöscht", &["c"])],
            datei: ordner.join("bibliothek.json"),
            ..Bibliothek::default()
        };
        assert!(beiseite(&b).unwrap().is_none(), "noch nie aufgeräumt");

        // In zwei Gängen: Der zweite vergisst nicht, was der erste genommen hat.
        for weg in ["b", "c"] {
            let weg = HashSet::from([weg.to_string()]);
            lege_beiseite(&b, &weg).unwrap();
            assert_eq!(nimm_heraus(&mut b, &weg), 1);
        }
        assert_eq!(b.playlists[0].pfade, ["a"]);

        b.eintraege[0].bewertung = 1;
        b.eintraege.push(eintrag("b", 0));
        b.playlists.pop();

        let alt = beiseite(&b).unwrap().unwrap();
        assert_eq!(alt.eintraege.len(), 2, "nur was weg war, nicht „a“");
        assert_eq!(fuege_ein(&mut b, alt.clone()), 2);
        let sterne: BTreeMap<&str, u8> = b
            .eintraege
            .iter()
            .map(|e| (e.pfad.as_str(), e.bewertung))
            .collect();
        assert_eq!(sterne, BTreeMap::from([("a", 1), ("b", 4), ("c", 0)]));
        assert_eq!(b.eintraege.len(), 3, "keiner doppelt");
        assert_eq!(b.playlists.len(), 1);
        assert_eq!(b.playlists[0].pfade, ["b", "a", "c"]);
        assert_eq!(fuege_ein(&mut b, alt), 0, "zweimal ändert nichts mehr");
    }
}
