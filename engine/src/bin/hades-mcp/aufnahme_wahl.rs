//! Welche Datei des Aufnahmeordners gemeint ist.
//!
//! Drei Werkzeuge nehmen eine Aufnahme beim Namen: `aufnahme` (`inBibliothek`,
//! `aufDeck`; Feld `datei`), `beat_sample` und die sieben Untersuchungswerkzeuge
//! (Feld `aufnahme`).
//!
//! Gross- und Kleinschreibung zählt nicht, wie unter Windows. Ein voller Pfad (mit
//! `/` oder `\`) trifft nur genau diese Datei, und nur, wenn sie im Aufnahmeordner
//! liegt.

use serde_json::{Map, Value, json};

use crate::pult_bibliothek::pfad_gleich;
use crate::zustand::bereinige;
use crate::{Dienst, werkzeug_fehler};

/// Die Endungen, die die Engine als Tondatei liest: dieselbe Liste wie
/// `ENDUNGEN` in `engine/src/bibliothek.rs`. Der Adapter ist ein eigenes
/// Programm ohne Zugriff auf den Code der Engine; ein Test hält beide gleich.
const TON_ENDUNGEN: [&str; 6] = ["mp3", "wav", "flac", "ogg", "m4a", "aac"];

const VORHANDEN_MAX: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ueber {
    /// Ein voller Pfad: genau diese Datei.
    Pfad,
    /// Ein Dateiname mit Endung: genau dieser.
    Dateiname,
    /// Ein Name ohne Endung, den genau eine Datei trägt.
    Name,
    /// Die neueste Datei: `letzte`, oder ohne Angabe, wo das Werkzeug das so hält.
    Neueste,
    /// Ohne Angabe die Aufnahme, die diese Sitzung selbst gestartet und beendet hat.
    EigeneAufnahme,
}

impl Ueber {
    fn wort(self) -> &'static str {
        match self {
            Ueber::Pfad => "pfad",
            Ueber::Dateiname => "dateiname",
            Ueber::Name => "name",
            Ueber::Neueste => "neueste",
            Ueber::EigeneAufnahme => "eigeneAufnahme",
        }
    }
}

/// Eine Datei der Liste, so wie sie verglichen und genannt wird.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Kandidat {
    /// Der volle Pfad, wie die Engine ihn nennt: das, was danach geladen wird.
    pub(crate) pfad: String,
    /// Der Dateiname mit Endung.
    pub(crate) datei: String,
    /// Die Endung, klein geschrieben.
    pub(crate) endung: String,
}

impl Kandidat {
    /// Aus einem Eintrag von `GET /aufnahmen`; `None` ohne Pfad.
    fn aus_eintrag(eintrag: &Value) -> Option<Self> {
        let pfad = eintrag.get("pfad")?.as_str()?;
        let datei = dateiname(pfad);
        if datei.is_empty() {
            return None;
        }
        Some(Self {
            pfad: pfad.to_string(),
            datei: datei.to_string(),
            endung: endung_von(datei).unwrap_or("").to_lowercase(),
        })
    }

    fn json(&self) -> Value {
        json!({ "pfad": self.pfad, "datei": self.datei, "endung": self.endung })
    }
}

/// Der Dateiname am Ende eines Pfades.
pub(crate) fn dateiname(pfad: &str) -> &str {
    pfad.rsplit(['/', '\\']).next().unwrap_or(pfad)
}

/// Die Endung eines Dateinamens (ohne Punkt), wenn er eine hat.
fn endung_von(datei: &str) -> Option<&str> {
    datei
        .rsplit_once('.')
        .map(|(_, endung)| endung)
        .filter(|endung| !endung.is_empty())
}

/// Der Dateiname ohne seine Endung.
fn stamm_von(datei: &str) -> &str {
    match datei.rsplit_once('.') {
        Some((stamm, endung)) if !endung.is_empty() => stamm,
        _ => datei,
    }
}

/// Ob ein Name mit einer Endung endet, die die Engine als Tondatei liest.
fn nennt_ton_endung(name: &str) -> bool {
    endung_von(name).is_some_and(|endung| TON_ENDUNGEN.contains(&endung.to_lowercase().as_str()))
}

/// Die Kandidaten, auf die `passt` zutrifft, in der Reihenfolge der Liste.
fn passend(alle: &[Kandidat], passt: impl Fn(&Kandidat) -> bool) -> Vec<Kandidat> {
    alle.iter().filter(|&k| passt(k)).cloned().collect()
}

/// Namen als Aufzählung in Anführungszeichen: "a.wav", "b.mp3".
fn aufzaehlung<S: AsRef<str>>(namen: impl IntoIterator<Item = S>) -> String {
    namen
        .into_iter()
        .map(|name| format!("{:?}", bereinige(name.as_ref(), 80)))
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Wahl {
    /// Der Wortlaut der Anfrage (ohne Leerraum am Rand); `None` ohne Angabe.
    pub(crate) angefordert: Option<String>,
    pub(crate) datei: Kandidat,
    pub(crate) ueber: Ueber,
}

impl Wahl {
    /// Ohne Angabe: die neueste Datei der Liste (sie steht vorn).
    pub(crate) fn neueste(eintraege: &[Value]) -> Option<Self> {
        Some(Self {
            angefordert: None,
            datei: Kandidat::aus_eintrag(eintraege.first()?)?,
            ueber: Ueber::Neueste,
        })
    }

    /// Ohne Angabe: die eigene, belegte Aufnahme. Gilt der erste ihrer Pfade, der
    /// in der Liste steht (bei `beides` die Summe vor dem Mikrofon), in jeder
    /// Schreibweise desselben Pfades.
    pub(crate) fn eigene(eintraege: &[Value], pfade: &[Value]) -> Option<Self> {
        let alle: Vec<Kandidat> = eintraege.iter().filter_map(Kandidat::aus_eintrag).collect();
        let datei = pfade
            .iter()
            .filter_map(Value::as_str)
            .find_map(|pfad| alle.iter().find(|k| pfad_gleich(&k.pfad, pfad)))?
            .clone();
        Some(Self {
            angefordert: None,
            datei,
            ueber: Ueber::EigeneAufnahme,
        })
    }

    /// Trägt `angefordert` und `aufgeloest` in ein Antwortobjekt ein.
    pub(crate) fn einfuegen(&self, ziel: &mut Map<String, Value>) {
        let mut aufgeloest = self.datei.json();
        aufgeloest["ueber"] = json!(self.ueber.wort());
        ziel.insert("angefordert".into(), json!(self.angefordert));
        ziel.insert("aufgeloest".into(), aufgeloest);
    }

    /// Dasselbe an einer fertigen Werkzeugantwort, auch an einer Absage.
    pub(crate) fn eintragen(&self, antwort: &mut Value) {
        let mut felder = Map::new();
        self.einfuegen(&mut felder);
        for (feld, wert) in felder {
            crate::beat::ergaenze(antwort, &feld, wert);
        }
    }
}

pub(crate) fn mit_wahl(mut antwort: Value, wahl: Option<&Wahl>) -> Value {
    if let Some(wahl) = wahl {
        wahl.eintragen(&mut antwort);
    }
    antwort
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Fehlwahl {
    /// Die Anfrage ist leer.
    Leer,
    /// Keine Datei passt.
    NichtGefunden {
        angefordert: String,
        ueber: Ueber,
        /// Bei einer Anfrage mit Endung: die Dateien desselben Stamms mit
        /// anderer Endung, die nicht genommen werden.
        gleicher_name: Vec<Kandidat>,
        /// Die neuesten Dateien des Ordners (höchstens [`VORHANDEN_MAX`]).
        vorhanden: Vec<String>,
        weitere: usize,
    },
    /// Mehr als eine Datei passt.
    Mehrdeutig {
        angefordert: String,
        kandidaten: Vec<Kandidat>,
    },
}

impl Fehlwahl {
    /// Der Status der Absage.
    pub(crate) fn status(&self) -> &'static str {
        match self {
            Fehlwahl::Leer => "ungueltig",
            Fehlwahl::NichtGefunden { .. } => "nicht_gefunden",
            Fehlwahl::Mehrdeutig { .. } => "mehrdeutig",
        }
    }

    /// Der Satz, den das Modell liest.
    pub(crate) fn satz(&self) -> String {
        match self {
            Fehlwahl::Leer => "Der Name der Aufnahme ist leer: Nenne die Datei mit Endung \
                               (aufnahmen_finden zeigt sie) oder ihren vollen Pfad. Gesendet \
                               wurde nichts."
                .to_string(),
            Fehlwahl::NichtGefunden {
                angefordert,
                ueber,
                gleicher_name,
                vorhanden,
                weitere,
            } => {
                let gesucht = bereinige(angefordert, 160);
                if vorhanden.is_empty() {
                    return "Im Aufnahmeordner der Engine liegt keine Aufnahme. Gesendet wurde \
                            nichts."
                        .to_string();
                }
                if !gleicher_name.is_empty() {
                    return format!(
                        "Eine Aufnahme {gesucht:?} liegt nicht im Aufnahmeordner. Unter demselben \
                         Namen liegen dort {}: Eine andere Endung ist eine andere Datei und wird \
                         nicht an ihrer Stelle genommen. Gesendet wurde nichts.",
                        aufzaehlung(gleicher_name.iter().map(|k| &k.datei))
                    );
                }
                let pfad = if *ueber == Ueber::Pfad {
                    " Ein voller Pfad gilt hier nur, wenn er im Aufnahmeordner liegt."
                } else {
                    ""
                };
                let mehr = if *weitere > 0 {
                    format!(" und {weitere} weitere")
                } else {
                    String::new()
                };
                format!(
                    "Eine Aufnahme {gesucht:?} liegt nicht im Aufnahmeordner.{pfad} Vorhanden \
                     (neueste zuerst): {}{mehr}; aufnahmen_finden nennt alle. Gesendet wurde \
                     nichts.",
                    aufzaehlung(vorhanden)
                )
            }
            Fehlwahl::Mehrdeutig {
                angefordert,
                kandidaten,
            } => format!(
                "Der Name {:?} passt auf {} Aufnahmen (neueste zuerst): {}. Nenne die Datei mit \
                 Endung oder ihren vollen Pfad - geraten wird nicht. Gesendet wurde nichts.",
                bereinige(angefordert, 160),
                kandidaten.len(),
                aufzaehlung(kandidaten.iter().map(|k| &k.datei))
            ),
        }
    }

    fn felder(&self) -> Value {
        match self {
            Fehlwahl::Leer => json!({}),
            Fehlwahl::NichtGefunden {
                angefordert,
                gleicher_name,
                ..
            } => {
                let mut aus = json!({ "angefordert": angefordert });
                if !gleicher_name.is_empty() {
                    aus["kandidaten"] = kandidaten_json(gleicher_name);
                }
                aus
            }
            Fehlwahl::Mehrdeutig {
                angefordert,
                kandidaten,
            } => json!({ "angefordert": angefordert, "kandidaten": kandidaten_json(kandidaten) }),
        }
    }
}

/// Kandidaten, wie sie in einer Absage stehen.
fn kandidaten_json(kandidaten: &[Kandidat]) -> Value {
    Value::Array(kandidaten.iter().map(Kandidat::json).collect())
}

/// Welche Datei der Liste (`GET /aufnahmen`, neueste zuerst) die Anfrage meint.
/// `letzte`: ob das Werkzeug das Wort `letzte` als „die neueste“ kennt.
pub(crate) fn waehle(eintraege: &[Value], anfrage: &str, letzte: bool) -> Result<Wahl, Fehlwahl> {
    let anfrage = anfrage.trim();
    if anfrage.is_empty() {
        return Err(Fehlwahl::Leer);
    }
    let alle: Vec<Kandidat> = eintraege.iter().filter_map(Kandidat::aus_eintrag).collect();
    let klein = anfrage.to_lowercase();
    let (ueber, mut treffer) = if anfrage.contains(['/', '\\']) {
        (
            Ueber::Pfad,
            passend(&alle, |k| pfad_gleich(&k.pfad, anfrage)),
        )
    } else if letzte && klein == "letzte" {
        let erste = eintraege.first().and_then(Kandidat::aus_eintrag);
        (Ueber::Neueste, erste.into_iter().collect())
    } else if nennt_ton_endung(anfrage) {
        (
            Ueber::Dateiname,
            passend(&alle, |k| k.datei.to_lowercase() == klein),
        )
    } else {
        (
            Ueber::Name,
            passend(&alle, |k| stamm_von(&k.datei).to_lowercase() == klein),
        )
    };
    let angefordert = anfrage.to_string();
    match treffer.len() {
        1 => Ok(Wahl {
            angefordert: Some(angefordert),
            datei: treffer.remove(0),
            ueber,
        }),
        0 => {
            // Nennt die Anfrage eine Endung, stehen die Dateien desselben Stamms in der
            // Absage.
            let gleicher_name = if ueber == Ueber::Dateiname {
                let stamm = stamm_von(&klein);
                passend(&alle, |k| stamm_von(&k.datei).to_lowercase() == stamm)
            } else {
                Vec::new()
            };
            Err(Fehlwahl::NichtGefunden {
                angefordert,
                ueber,
                gleicher_name,
                vorhanden: alle
                    .iter()
                    .take(VORHANDEN_MAX)
                    .map(|k| k.datei.clone())
                    .collect(),
                weitere: alle.len().saturating_sub(VORHANDEN_MAX),
            })
        }
        _ => Err(Fehlwahl::Mehrdeutig {
            angefordert,
            kandidaten: treffer,
        }),
    }
}

impl Dienst {
    /// Die Absage zu einer Anfrage, die keine Datei eindeutig trifft.
    pub(crate) fn wahl_absage(&self, fehl: &Fehlwahl) -> Value {
        werkzeug_fehler(
            &fehl.satz(),
            self.mit_kopf("", None, fehl.status(), fehl.felder()),
        )
    }
}

// ── Proben ────────────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Die Einträge von `GET /aufnahmen`: je Endung eine Datei „Titel“ in dieser
    /// Reihenfolge (neueste zuerst), dahinter eine andere.
    pub(crate) fn liste(endungen: &[&str]) -> Vec<Value> {
        let mut alle: Vec<Value> = endungen
            .iter()
            .enumerate()
            .map(|(i, endung)| {
                json!({
                    "name": "Titel", "pfad": format!("C:/auf/Titel.{endung}"),
                    "zeitMs": 100 - i, "bytes": 10
                })
            })
            .collect();
        alle.push(
            json!({ "name": "Anders", "pfad": "C:/auf/Anders.wav", "zeitMs": 1, "bytes": 10 }),
        );
        alle
    }

    /// Der Rumpf von `GET /aufnahmen` zu [`liste`].
    pub(crate) fn rumpf(endungen: &[&str]) -> String {
        json!({ "aufnahmen": liste(endungen), "ordner": "C:/auf", "zustand": "gelesen" })
            .to_string()
    }

    /// Alle sechs Reihenfolgen von WAV, MP3 und FLAC.
    pub(crate) const REIHENFOLGEN: [[&str; 3]; 6] = [
        ["wav", "mp3", "flac"],
        ["wav", "flac", "mp3"],
        ["mp3", "wav", "flac"],
        ["mp3", "flac", "wav"],
        ["flac", "wav", "mp3"],
        ["flac", "mp3", "wav"],
    ];

    #[test]
    fn jede_endung_trifft_nur_ihren_typ_in_jeder_reihenfolge() {
        for reihe in REIHENFOLGEN {
            let eintraege = liste(&reihe);
            for endung in ["wav", "mp3", "flac"] {
                for anfrage in [
                    format!("Titel.{endung}"),
                    format!("titel.{}", endung.to_uppercase()),
                    format!("  Titel.{endung} "),
                ] {
                    let wahl = waehle(&eintraege, &anfrage, true)
                        .unwrap_or_else(|f| panic!("{reihe:?} {anfrage:?}: {f:?}"));
                    assert_eq!(wahl.datei.endung, endung, "{reihe:?} {anfrage:?}");
                    assert_eq!(wahl.datei.pfad, format!("C:/auf/Titel.{endung}"));
                    assert_eq!(wahl.ueber, Ueber::Dateiname);
                    assert_eq!(wahl.angefordert.as_deref(), Some(anfrage.trim()));
                }
            }
        }
    }

    #[test]
    fn ein_name_ohne_endung_mit_mehreren_dateien_wird_abgewiesen() {
        for reihe in REIHENFOLGEN {
            let fehl = waehle(&liste(&reihe), "Titel", true).expect_err("mehrdeutig");
            let Fehlwahl::Mehrdeutig {
                angefordert,
                kandidaten,
            } = &fehl
            else {
                panic!("{fehl:?}");
            };
            assert_eq!(angefordert, "Titel");
            let endungen: Vec<&str> = kandidaten.iter().map(|k| k.endung.as_str()).collect();
            assert_eq!(endungen, reihe, "in der Reihenfolge der Liste");
            assert_eq!(fehl.status(), "mehrdeutig");
            let satz = fehl.satz();
            for endung in reihe {
                assert!(satz.contains(&format!("Titel.{endung}")), "{satz}");
            }
            assert_eq!(
                fehl.felder()["kandidaten"].as_array().map(Vec::len),
                Some(3)
            );
            // Auch zwei von dreien sind schon mehrdeutig.
            assert!(matches!(
                waehle(&liste(&reihe[..2]), "titel", false),
                Err(Fehlwahl::Mehrdeutig { .. })
            ));
        }
        // Kontrolle: Trägt genau eine Datei den Namen, gilt sie.
        for endung in ["wav", "mp3", "flac"] {
            let wahl = waehle(&liste(&[endung]), "Titel", false).expect("eindeutig");
            assert_eq!(wahl.datei.endung, endung);
            assert_eq!(wahl.ueber, Ueber::Name);
        }
        let wahl = waehle(&liste(&REIHENFOLGEN[0]), "anders", false).expect("eindeutig");
        assert_eq!(wahl.datei.datei, "Anders.wav");
    }

    #[test]
    fn eine_fehlende_endung_nimmt_keinen_anderen_typ() {
        for reihe in [["mp3", "flac"], ["flac", "mp3"]] {
            let fehl = waehle(&liste(&reihe), "Titel.wav", false).expect_err("keine WAV");
            assert_eq!(fehl.status(), "nicht_gefunden");
            let Fehlwahl::NichtGefunden { gleicher_name, .. } = &fehl else {
                panic!("{fehl:?}");
            };
            let endungen: Vec<&str> = gleicher_name.iter().map(|k| k.endung.as_str()).collect();
            assert_eq!(endungen, reihe);
            let satz = fehl.satz();
            assert!(
                satz.contains("Titel.mp3") && satz.contains("Titel.flac"),
                "{satz}"
            );
            assert!(satz.contains("andere Datei"), "{satz}");
        }
        // Eine Datei, deren Name auf .wav endet und dahinter MP3 ist, ist keine WAV.
        let schief = [json!({ "name": "Titel.wav", "pfad": "C:/auf/Titel.wav.mp3" })];
        assert!(waehle(&schief, "Titel.wav", false).is_err());
        // Kontrolle: Mit ihrem ganzen Namen ist sie zu haben.
        let wahl = waehle(&schief, "Titel.wav.mp3", false).expect("ganzer Name");
        assert_eq!(wahl.datei.endung, "mp3");
    }

    #[test]
    fn voller_pfad_letzte_und_leeres() {
        let eintraege = liste(&["mp3", "wav", "flac"]);
        let wahl = waehle(&eintraege, "c:\\AUF\\titel.FLAC", false).expect("Pfad");
        assert_eq!(
            wahl.datei.pfad, "C:/auf/Titel.flac",
            "der Pfad der Engine, nicht die Schreibweise der Anfrage"
        );
        assert_eq!(wahl.ueber, Ueber::Pfad);
        let fehl = waehle(&eintraege, "D:/woanders/Titel.wav", false).expect_err("fremd");
        assert!(fehl.satz().contains("voller Pfad"), "{}", fehl.satz());
        // letzte ist die neueste, aber nur, wo das Werkzeug das Wort kennt.
        let wahl = waehle(&eintraege, "Letzte", true).expect("letzte");
        assert_eq!(wahl.datei.datei, "Titel.mp3");
        assert_eq!(wahl.ueber, Ueber::Neueste);
        assert!(waehle(&eintraege, "letzte", false).is_err());
        assert_eq!(waehle(&eintraege, "  ", true), Err(Fehlwahl::Leer));
        let fehl = waehle(&[], "letzte", true).expect_err("leerer Ordner");
        assert!(fehl.satz().contains("keine Aufnahme"), "{}", fehl.satz());
    }

    #[test]
    fn ohne_angabe_neueste_oder_eigene_und_die_antwortfelder() {
        let eintraege = liste(&["flac", "wav", "mp3"]);
        let neueste = Wahl::neueste(&eintraege).expect("neueste");
        let mut felder = Map::new();
        neueste.einfuegen(&mut felder);
        assert_eq!(
            Value::Object(felder),
            json!({
                "angefordert": null,
                "aufgeloest": {
                    "pfad": "C:/auf/Titel.flac", "datei": "Titel.flac", "endung": "flac",
                    "ueber": "neueste"
                }
            })
        );
        // Die eigene Aufnahme: der erste ihrer Pfade, der in der Liste steht.
        let pfade = [json!("C:/auf/fehlt.wav"), json!("C:\\auf\\Titel.wav")];
        let eigene = Wahl::eigene(&eintraege, &pfade).expect("eigene");
        assert_eq!(eigene.datei.pfad, "C:/auf/Titel.wav");
        assert_eq!(eigene.ueber, Ueber::EigeneAufnahme);
        assert!(Wahl::eigene(&eintraege, &pfade[..1]).is_none());
        // Eine fertige Werkzeugantwort bekommt beide Felder, auch in ihren Text.
        let mut antwort = json!({
            "content": [{ "type": "text", "text": "{}" }],
            "structuredContent": { "status": "ok" },
            "isError": false
        });
        let wahl = waehle(&eintraege, "Titel.mp3", false).expect("mp3");
        wahl.eintragen(&mut antwort);
        assert_eq!(antwort["structuredContent"]["aufgeloest"]["endung"], "mp3");
        assert_eq!(antwort["structuredContent"]["status"], "ok");
        let text = antwort["content"][0]["text"].as_str().expect("Text");
        assert!(text.contains("\"angefordert\":\"Titel.mp3\""), "{text}");
        let vorher = antwort.clone();
        assert_eq!(mit_wahl(antwort, None), vorher);
    }

    #[test]
    fn die_endungen_sind_die_der_engine() {
        let engine = include_str!("../../bibliothek.rs");
        let zeile = format!(
            "const ENDUNGEN: [&str; {}] = [{}];",
            TON_ENDUNGEN.len(),
            TON_ENDUNGEN.map(|e| format!("{e:?}")).join(", ")
        );
        assert!(
            engine.contains(&zeile),
            "engine/src/bibliothek.rs nennt andere Endungen als {zeile}"
        );
    }

    #[test]
    fn alle_ton_endungen_und_punkte_im_stamm_bleiben_eindeutig() {
        let eintraege: Vec<Value> = TON_ENDUNGEN
            .iter()
            .map(|endung| {
                // Der Anzeigename darf die Wahl nicht beeinflussen: Geladen wird pfad.
                json!({ "name": "anderer Anzeigename", "pfad": format!("C:/auf/Set.v2.{endung}") })
            })
            .collect();
        for endung in TON_ENDUNGEN {
            let wahl =
                waehle(&eintraege, &format!("set.v2.{endung}"), false).expect("voller Dateiname");
            assert_eq!(wahl.datei.pfad, format!("C:/auf/Set.v2.{endung}"));
            assert_eq!(wahl.datei.endung, endung);
        }
        let fehl = waehle(&eintraege, "Set.v2", false).expect_err("sechs Kandidaten");
        assert_eq!(fehl.status(), "mehrdeutig");
        assert_eq!(
            fehl.felder()["kandidaten"].as_array().map(Vec::len),
            Some(6)
        );
        assert!(waehle(&eintraege, "anderer Anzeigename", false).is_err());
    }

    #[test]
    fn gleiche_dateinamen_brauchen_den_vollen_pfad() {
        let eintraege = [
            json!({ "name": "Titel", "pfad": "C:/auf/a/Titel.wav" }),
            json!({ "name": "Titel", "pfad": "C:/auf/b/Titel.wav" }),
        ];
        for anfrage in ["Titel", "Titel.wav"] {
            let fehl = waehle(&eintraege, anfrage, false).expect_err("mehrdeutig");
            assert_eq!(fehl.status(), "mehrdeutig");
            assert_eq!(
                fehl.felder()["kandidaten"].as_array().map(Vec::len),
                Some(2)
            );
        }
        for (index, ordner) in ["a", "b"].into_iter().enumerate() {
            let anfrage = format!("c:/AUF/{ordner}/titel.WAV");
            let wahl = waehle(&eintraege, &anfrage, false).expect("voller Pfad");
            assert_eq!(wahl.datei.pfad, eintraege[index]["pfad"]);
            assert_eq!(wahl.ueber, Ueber::Pfad);
        }
    }

    #[test]
    fn alle_untersuchungen_weisen_vor_jedem_folgeaufruf_ab() {
        use crate::testhilfe::{Puppenmotor, alle_rechte, dienst_mit, rufe};
        use std::sync::Arc;

        for reihe in REIHENFOLGEN {
            for (anfrage, erwartet, endungen) in [
                ("Titel".to_string(), "mehrdeutig", &reihe[..]),
                (format!("Titel.{}", reihe[0]), "nicht_gefunden", &reihe[1..]),
            ] {
                // Beide Seiten des Vergleichs gehen durch dieselbe Quellenwahl.
                for (werkzeug, args) in [
                    ("datei_untersuchen", json!({ "aufnahme": anfrage })),
                    ("einsaetze", json!({ "aufnahme": anfrage })),
                    ("noten_aus_audio", json!({ "aufnahme": anfrage })),
                    ("spektrum", json!({ "aufnahme": anfrage })),
                    ("stelle_genau", json!({ "aufnahme": anfrage, "beiS": 0.5 })),
                    (
                        "quellen_trennen",
                        json!({ "aktion": "trennen", "aufnahme": anfrage }),
                    ),
                    (
                        "dateien_vergleichen",
                        json!({ "a": { "aufnahme": anfrage }, "b": { "pfad": "C:/m/b.wav" } }),
                    ),
                    (
                        "dateien_vergleichen",
                        json!({ "a": { "pfad": "C:/m/a.wav" }, "b": { "aufnahme": anfrage } }),
                    ),
                ] {
                    let motor = Arc::new(Puppenmotor::default());
                    motor.antwortet("/aufnahmen", 200, &rumpf(endungen));
                    let dienst = dienst_mit(Arc::clone(&motor), alle_rechte());
                    let (antwort, fehler) = rufe(&dienst, werkzeug, args);
                    assert!(fehler, "{werkzeug} {anfrage}: {antwort}");
                    assert_eq!(antwort["status"], erwartet, "{werkzeug}: {antwort}");
                    assert_eq!(antwort["angefordert"], anfrage);
                    assert_eq!(
                        antwort["kandidaten"].as_array().map(Vec::len),
                        Some(endungen.len()),
                        "{werkzeug}: {antwort}"
                    );
                    let rufe = motor.rufe.lock().unwrap();
                    assert_eq!(rufe.len(), 1, "{werkzeug}: {rufe:?}");
                    assert_eq!(rufe[0].0, "GET");
                    assert!(rufe[0].1.starts_with("/aufnahmen"), "{rufe:?}");
                }
            }
        }
    }
}
