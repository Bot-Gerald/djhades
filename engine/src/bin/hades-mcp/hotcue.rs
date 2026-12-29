//! Die Engine setzt und löscht einen Hotcue ohne Rückfrage und schreibt ihn
//! dauerhaft in die Bibliothek. `setHotcue` setzt dabei immer an die
//! aktuelle Position des Decks, nie an eine gewählte.
//!
//! Die Regel für `deck_steuern`.
//!
//! - Einen freien Hotcue belegen darf `spielen`: Es nimmt nichts weg.
//! - Bei einem belegten antwortet der Adapter mit `hotcue_belegt` und einem Satz,
//!   der die vorhandene Stelle nennt — und das Werkzeug, das ihn ersetzen kann.

use serde_json::Value;

use crate::zaehlung::HOTCUE;
use crate::zustand::runde;

/// Wie viele Plätze ein Deck hat (`ANZAHL_HOTCUES` der Engine).
pub const PLAETZE: usize = HOTCUE.anzahl;

/// Was der Statusbericht über die Hotcues eines Decks sagt.
#[derive(Debug, Clone, PartialEq)]
pub enum Hotcues {
    /// Alle acht Plätze sind genannt: die Sekunde im Track, oder `None` (frei).
    Bekannt([Option<f64>; PLAETZE]),
    /// Das Feld fehlt, hat nicht acht Einträge oder enthält Unsinn: Nichts ist sicher.
    Unbekannt,
}

/// Liest die Hotcues aus dem Statusbericht eines Decks.
pub fn hotcues_im_status(deck: &Value) -> Hotcues {
    let Some(liste) = deck.get("hotcues").and_then(Value::as_array) else {
        return Hotcues::Unbekannt;
    };
    if liste.len() != PLAETZE {
        return Hotcues::Unbekannt;
    }
    let mut plaetze = [None; PLAETZE];
    for (platz, wert) in liste.iter().enumerate() {
        match wert {
            Value::Null => {}
            Value::Number(zahl) => match zahl.as_f64() {
                Some(sekunde) if sekunde.is_finite() && sekunde >= 0.0 => {
                    plaetze[platz] = Some(sekunde);
                }
                _ => return Hotcues::Unbekannt,
            },
            _ => return Hotcues::Unbekannt,
        }
    }
    Hotcues::Bekannt(plaetze)
}

/// Bei `Unbekannt` ist es keiner — nichts ist sicher, und der Aufrufer nennt das
/// Unbekannte auf seine Weise.
pub fn anzahl_belegt(hotcues: &Hotcues) -> usize {
    match hotcues {
        Hotcues::Bekannt(plaetze) => plaetze.iter().filter(|s| s.is_some()).count(),
        Hotcues::Unbekannt => 0,
    }
}

/// Was ein Aufruf von `deck_steuern` an einem Hotcue ändern will.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aenderung {
    /// Der Index der Engine, 0 bis 7.
    pub platz: usize,
    /// Löschen (`hotcueLoeschen`) statt Setzen (`hotcueSetzen`).
    pub loeschen: bool,
    pub altes_feld: bool,
}

/// Das Urteil über eine Änderung in `deck_steuern`.
#[derive(Debug, Clone, PartialEq)]
pub enum Urteil {
    /// Es darf gesendet werden: ein Setzen auf einen sicher freien Hotcue.
    Erlaubt,
    /// Es geht nicht über `deck_steuern`. `status` ist `hotcue_belegt`. Der Satz nennt
    /// die Stelle und das Werkzeug `ueberschreiben`; `sekunde` ist die Stelle, wenn sie
    /// bekannt ist.
    Geschuetzt {
        status: &'static str,
        satz: String,
        sekunde: Option<f64>,
    },
}

/// Urteilt über eine Änderung am Hotcue `a.platz` des Decks `deck`.
///
/// Es gibt keinen Parameter für ein Recht und keinen für ein Flag: Was hier
/// nicht `Erlaubt` ist, öffnet nichts ausser dem anderen Werkzeug.
pub fn urteil(a: Aenderung, stand: &Hotcues, deck: &str) -> Urteil {
    let belegt_bei = match stand {
        Hotcues::Bekannt(plaetze) => plaetze.get(a.platz).copied().flatten(),
        Hotcues::Unbekannt => None,
    };
    let sicher_frei = matches!(stand, Hotcues::Bekannt(plaetze) if plaetze.get(a.platz).is_some_and(Option::is_none));
    // Einen freien Hotcue belegen nimmt nichts weg.
    if !a.loeschen && sicher_frei {
        return Urteil::Erlaubt;
    }
    Urteil::Geschuetzt {
        status: if sicher_frei {
            "hotcue_frei"
        } else {
            "hotcue_belegt"
        },
        satz: satz(a, stand, belegt_bei, deck),
        sekunde: belegt_bei,
    }
}

fn satz(a: Aenderung, stand: &Hotcues, belegt_bei: Option<f64>, deck: &str) -> String {
    let wer = format!("Hotcue {} auf Deck {deck}", HOTCUE.nummer(a.platz));
    let aktion = if a.loeschen {
        "hotcueLoeschen"
    } else {
        "hotcueErsetzen"
    };
    let weg = format!(
        "Hotcues gehören dem Menschen und werden dauerhaft in seiner Bibliothek gespeichert: \
         Das geht nur mit dem Werkzeug ueberschreiben (aktion {aktion}), bei dem der Mensch \
         gefragt wird."
    );
    let alt = if a.altes_feld {
        " Das Feld ersetzen gibt es nicht; es bewirkt nichts."
    } else {
        ""
    };
    if let Some(s) = belegt_bei {
        let sekunde = runde(s, 2);
        return if a.loeschen {
            format!("{wer} liegt bei {sekunde} s. Löschen entfernt ihn. {weg}{alt}")
        } else {
            format!(
                "{wer} ist belegt (bei {sekunde} s). Setzen überschreibt ihn. {weg} Ein freier \
                 Hotcue geht ohne.{alt}"
            )
        };
    }
    if matches!(stand, Hotcues::Unbekannt) {
        return format!(
            "Ob {wer} belegt ist, weiss der Adapter gerade nicht sicher (der Statusbericht nennt \
             die Hotcues nicht oder ist zu alt); er gilt als belegt. {weg}{alt}"
        );
    }
    // Ein sicher freier Hotcue, und es soll gelöscht werden.
    format!(
        "{wer} ist frei: Es gibt nichts zu löschen. (Löschen geht nur mit dem Werkzeug \
         ueberschreiben, aktion hotcueLoeschen.){alt}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn alle_frei() -> Hotcues {
        Hotcues::Bekannt([None; PLAETZE])
    }

    fn platz_zwei_belegt() -> Hotcues {
        let mut p = [None; PLAETZE];
        p[2] = Some(47.2);
        Hotcues::Bekannt(p)
    }

    #[test]
    fn mcp_hotcue_der_status_wird_streng_gelesen() {
        let acht_frei = json!({ "hotcues": [null, null, null, null, null, null, null, null] });
        assert_eq!(hotcues_im_status(&acht_frei), alle_frei());
        let belegt = json!({ "hotcues": [null, null, 47.2, null, null, null, null, null] });
        assert_eq!(hotcues_im_status(&belegt), platz_zwei_belegt());
        // Alles, was nicht genau acht saubere Plätze sind, ist unbekannt - nie "frei".
        for unsinn in [
            json!({}),
            json!({ "hotcues": null }),
            json!({ "hotcues": "viele" }),
            json!({ "hotcues": [null, null, null, null, null, null, null] }),
            json!({ "hotcues": [null, null, null, null, null, null, null, null, null] }),
            json!({ "hotcues": [null, null, "47.2", null, null, null, null, null] }),
            json!({ "hotcues": [null, null, -1.0, null, null, null, null, null] }),
            json!({ "hotcues": [null, null, true, null, null, null, null, null] }),
        ] {
            assert_eq!(
                hotcues_im_status(&unsinn),
                Hotcues::Unbekannt,
                "{unsinn} darf nicht als bekannt gelten"
            );
        }
    }

    /// Die ganze Tabelle, ausgeschrieben: Stand × Aktion × das entfallene Feld.
    /// `E` = erlaubt, `B` = geschützt als `hotcue_belegt`, `F` = `hotcue_frei`.
    #[test]
    fn mcp_hotcue_die_wahrheitstabelle_frei_belegt_unbekannt() {
        let tabelle: [(&str, bool, bool, char); 12] = [
            // Setzen auf einen sicher freien Hotcue: erlaubt.
            ("frei", false, false, 'E'),
            ("frei", false, true, 'E'),
            // Löschen am freien Hotcue: nichts zu löschen, und kein Weg hier.
            ("frei", true, false, 'F'),
            ("frei", true, true, 'F'),
            // Belegt: weder Setzen noch Löschen, mit oder ohne das alte Feld.
            ("belegt", false, false, 'B'),
            ("belegt", false, true, 'B'),
            ("belegt", true, false, 'B'),
            ("belegt", true, true, 'B'),
            // Unbekannt gilt als belegt - beim Setzen wie beim Löschen.
            ("unbekannt", false, false, 'B'),
            ("unbekannt", false, true, 'B'),
            ("unbekannt", true, false, 'B'),
            ("unbekannt", true, true, 'B'),
        ];
        let mut erlaubt = 0;
        for (stand, loeschen, altes_feld, erwartet) in tabelle {
            let stand_wert = match stand {
                "frei" => alle_frei(),
                "belegt" => platz_zwei_belegt(),
                _ => Hotcues::Unbekannt,
            };
            let ergebnis = urteil(
                Aenderung {
                    platz: 2,
                    loeschen,
                    altes_feld,
                },
                &stand_wert,
                "a",
            );
            let ist = match &ergebnis {
                Urteil::Erlaubt => 'E',
                Urteil::Geschuetzt { status, .. } if *status == "hotcue_belegt" => 'B',
                Urteil::Geschuetzt { status, .. } if *status == "hotcue_frei" => 'F',
                Urteil::Geschuetzt { status, .. } => panic!("fremder Status {status}"),
            };
            assert_eq!(
                ist, erwartet,
                "Stand {stand}, loeschen {loeschen}, altes Feld {altes_feld}: {ergebnis:?}"
            );
            erlaubt += usize::from(ist == 'E');
        }
        assert_eq!(
            erlaubt, 2,
            "nur das Setzen auf einen freien Hotcue geht hinaus"
        );
    }

    #[test]
    fn mcp_hotcue_der_satz_nennt_die_stelle_und_das_werkzeug_das_es_kann() {
        let ohne = |loeschen| Aenderung {
            platz: 2,
            loeschen,
            altes_feld: false,
        };
        let Urteil::Geschuetzt { satz, sekunde, .. } =
            urteil(ohne(false), &platz_zwei_belegt(), "a")
        else {
            panic!("belegt muss geschützt sein");
        };
        assert_eq!(sekunde, Some(47.2));
        assert!(
            // Index 2 der Engine ist Hotcue 3 am Pult.
            satz.contains("Hotcue 3 auf Deck a") && satz.contains("47.2 s"),
            "{satz}"
        );
        assert!(
            satz.contains("dauerhaft") && satz.contains("Bibliothek"),
            "der Satz sagt, dass es bleibt: {satz}"
        );
        assert!(
            satz.contains("ueberschreiben") && satz.contains("hotcueErsetzen"),
            "der Satz nennt den Weg: {satz}"
        );
        assert!(
            !satz.contains("ersetzen: true"),
            "das Feld ersetzen ist kein Weg: {satz}"
        );
        // Löschen nennt dieselbe Stelle und seine Aktion.
        let Urteil::Geschuetzt { satz, .. } = urteil(ohne(true), &platz_zwei_belegt(), "a") else {
            panic!("jedes Löschen ist geschützt");
        };
        assert!(
            satz.contains("47.2 s") && satz.contains("Löschen") && satz.contains("hotcueLoeschen"),
            "{satz}"
        );
        // Unbekannt sagt, dass es als belegt gilt; ein freier Hotcue sagt "frei".
        let Urteil::Geschuetzt { satz, sekunde, .. } =
            urteil(ohne(false), &Hotcues::Unbekannt, "b")
        else {
            panic!("unbekannt gilt als belegt");
        };
        assert_eq!(sekunde, None);
        assert!(
            satz.contains("als belegt")
                && satz.contains("Deck b")
                && satz.contains("ueberschreiben"),
            "{satz}"
        );
        let Urteil::Geschuetzt { satz, status, .. } = urteil(ohne(true), &alle_frei(), "a") else {
            panic!("Löschen am freien Hotcue geht nicht hinaus");
        };
        assert_eq!(status, "hotcue_frei");
        assert!(satz.contains("ist frei"), "{satz}");
        // Wer das alte Feld noch sendet, erfährt, dass es nichts bewirkt.
        let Urteil::Geschuetzt { satz, .. } = urteil(
            Aenderung {
                platz: 2,
                loeschen: false,
                altes_feld: true,
            },
            &platz_zwei_belegt(),
            "a",
        ) else {
            panic!("belegt muss geschützt sein");
        };
        assert!(satz.contains("ersetzen gibt es nicht"), "{satz}");
    }

    #[test]
    fn mcp_hotcue_ein_platz_ausserhalb_gilt_nie_als_frei() {
        // Defensiv: Der Planer lässt nur die Indizes 0 bis 7 durch, aber wer 8
        // fragt, bekommt keinen Freibrief.
        let a = Aenderung {
            platz: 8,
            loeschen: false,
            altes_feld: false,
        };
        assert!(matches!(
            urteil(a, &alle_frei(), "a"),
            Urteil::Geschuetzt { .. }
        ));
    }
}
