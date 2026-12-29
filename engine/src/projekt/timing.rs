//! Musikalisches Timing: Quantisierung, Swing, Humanize und Groove.
//!
//! Reine Funktionen auf Notenlisten. Kein Dateizugriff, kein Zustand, kein Zufall
//! aus der Umwelt: Dieselbe Eingabe ergibt dasselbe Ergebnis, heute und nach einem
//! Neustart. Nur so lässt sich „0 / 40 / 100 %" überhaupt nachrechnen.
//!
//! Gerechnet wird in ganzen Ticks.

use serde::{Deserialize, Serialize};

use super::{MusicalTime, Note, ObjectId, PPQ, Project};

/// Kürzeste Dauer, die eine Endquantisierung übrig lässt.
///
/// Eine Note der Länge null wäre kein Ton, sondern ein `NoteOn` mit sofortigem
/// `NoteOff` (`planung/compiler.rs`). „Start und Ende bleiben sinnvoll
/// geordnet" heisst genau das: Das Ende bleibt hinter dem Start.
pub const MIN_DAUER_TICKS: i64 = 1;

/// Ein Notenraster: Nenner wie in der Musik, wahlweise triolisch.
///
/// `nenner = 8` ist das Achtel (480 Ticks), `nenner = 8, triole = true` die
/// Achteltriole (320 Ticks). Nur Zweierpotenzen von 1 bis 64: Ein Raster von
/// einem Fünftel gibt es in dieser Oberfläche nicht, und einen stillschweigend
/// gerundeten Tickwert zu erlauben hiesse, eine Zahl anzunehmen, die niemand
/// nachrechnen kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Raster {
    pub nenner: u32,
    #[serde(default)]
    pub triole: bool,
}

impl Raster {
    /// Die Länge eines Rasterschritts in Ticks.
    ///
    /// Ein Ganzes sind vier Viertel, also `4 * PPQ`. Die Triole teilt drei Schritte auf
    /// die Länge von zweien: `* 2 / 3`.
    pub fn ticks(self) -> Result<i64, String> {
        if !matches!(self.nenner, 1 | 2 | 4 | 8 | 16 | 32 | 64) {
            return Err(format!(
                "Raster {} gibt es nicht - erlaubt sind 1, 2, 4, 8, 16, 32 und 64",
                self.nenner
            ));
        }
        let ganze = i64::from(PPQ) * 4;
        let gerade = ganze / i64::from(self.nenner);
        Ok(if self.triole { gerade * 2 / 3 } else { gerade })
    }
}

/// Was eine Quantisierung tun soll — schon geprüft und in Rechengrössen.
///
/// Entsteht aus [`Quantisierungswunsch`]; von Hand gebaut nur in den Proben.
#[derive(Clone, Debug, PartialEq)]
pub struct Quantisierung {
    /// Das Raster der Einsätze. `None` lässt die Starts, wo sie sind.
    pub start: Option<Raster>,
    /// Das Raster der Enden, getrennt wählbar. `None` lässt die Dauern.
    pub ende: Option<Raster>,
    /// Anteil des Weges zum Raster, 0,0 bis 1,0.
    pub staerke: f64,
    /// Höchster Verschiebeweg in Ticks. `None` heisst: so weit wie nötig.
    pub max_weg_ticks: Option<i64>,
    /// 0,5 ist gerade; 0,66 ist Triolenfeeling. Wirkt nur auf die ungeraden
    /// Rasterschritte und nur auf die Einsätze.
    pub swing: f64,
    /// Streuung des Humanize in Ticks (beidseitig).
    pub humanize_ticks: f64,
    /// Der gespeicherte Würfel. Gleicher Seed, gleiches Ergebnis.
    pub seed: u64,
    /// Wie nah zwei Einsätze liegen müssen, damit sie als ein Akkord gelten
    /// und gemeinsam bewegt werden.
    pub akkord_fenster_ticks: i64,
}

impl Default for Quantisierung {
    fn default() -> Self {
        Self {
            start: None,
            ende: None,
            staerke: 1.0,
            max_weg_ticks: None,
            swing: 0.5,
            humanize_ticks: 0.0,
            seed: 0,
            // 20 Ticks sind 10 ms bei 120 BPM: enger als jeder gegriffene
            // Akkord und weiter als jede Rundung.
            akkord_fenster_ticks: 20,
        }
    }
}

/// Eine Groove-Vorlage: je Rasterschritt ein Versatz in Ticks.
///
/// Korrigierbar, weil es eine Liste ist. Sie entsteht aus einer
/// Anschlagliste ([`groove_aus_einsaetzen`]), und wer einen Wert daneben
/// findet, ändert ihn in `versatz_ticks` — die Vorlage ist Daten, kein
/// Messergebnis, das man nur glauben kann.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Groovevorlage {
    pub raster: Raster,
    pub versatz_ticks: Vec<i64>,
}

/// Der geprüfte Wunsch aus dem Netz (`PUT /projekt?…&format=timing`).
///
/// Prozentzahlen stehen hier in der Sprache der Oberfläche: `staerke` und
/// `swing` von 0 bis 100, `swing = 50` ist gerade. Umgerechnet wird genau
/// einmal, in [`Quantisierungswunsch::pruefen`].
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Quantisierungswunsch {
    #[serde(default)]
    pub start: Option<Raster>,
    #[serde(default)]
    pub ende: Option<Raster>,
    #[serde(default)]
    pub staerke: Option<f64>,
    #[serde(default)]
    pub max_weg_ticks: Option<i64>,
    #[serde(default)]
    pub swing: Option<f64>,
    #[serde(default)]
    pub humanize_ticks: Option<f64>,
    #[serde(default)]
    pub seed: Option<u64>,
    #[serde(default)]
    pub akkord_fenster_ticks: Option<i64>,
    /// Eine Groove-Vorlage aus einer Anschlagliste, danach angewendet.
    #[serde(default)]
    pub groove: Option<Groovewunsch>,
}

/// Die Anschlagliste, aus der eine Vorlage entsteht — und wie stark sie wirkt.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Groovewunsch {
    pub einsaetze: Vec<i64>,
    pub raster: Raster,
    /// Länge der Vorlage in Rasterschritten (ein Takt zu 4/4 im Sechzehntel
    /// sind 16).
    pub schritte: u32,
    #[serde(default)]
    pub staerke: Option<f64>,
}

fn anteil(wert: Option<f64>, vorgabe: f64, name: &str) -> Result<f64, String> {
    let wert = wert.unwrap_or(vorgabe * 100.0);
    if !wert.is_finite() || !(0.0..=100.0).contains(&wert) {
        return Err(format!("{name} liegt zwischen 0 und 100 Prozent"));
    }
    Ok(wert / 100.0)
}

impl Quantisierungswunsch {
    /// Prüft den Wunsch und rechnet ihn in Ticks und Anteile um.
    pub fn pruefen(&self) -> Result<Quantisierung, String> {
        if let Some(raster) = self.start {
            raster.ticks()?;
        }
        if let Some(raster) = self.ende {
            raster.ticks()?;
        }
        let humanize = self.humanize_ticks.unwrap_or(0.0);
        if !humanize.is_finite() || !(0.0..=i64::from(PPQ) as f64).contains(&humanize) {
            return Err(format!(
                "Humanize liegt zwischen 0 und {PPQ} Ticks (einer Viertelnote)"
            ));
        }
        let fenster = self.akkord_fenster_ticks.unwrap_or(20);
        if !(0..=i64::from(PPQ)).contains(&fenster) {
            return Err(format!(
                "Das Akkordfenster liegt zwischen 0 und {PPQ} Ticks"
            ));
        }
        if let Some(weg) = self.max_weg_ticks
            && weg < 0
        {
            return Err("Der maximale Verschiebeweg ist nicht negativ".into());
        }
        Ok(Quantisierung {
            start: self.start,
            ende: self.ende,
            staerke: anteil(self.staerke, 1.0, "Die Staerke")?,
            max_weg_ticks: self.max_weg_ticks,
            swing: anteil(self.swing, 0.5, "Der Swing")?,
            humanize_ticks: humanize,
            seed: self.seed.unwrap_or(0),
            akkord_fenster_ticks: fenster,
        })
    }
}

/// Ganze Ticks aus einer musikalischen Zeit — der Subtick rundet hinein.
fn ticks_von(zeit: MusicalTime) -> i64 {
    zeit.tick + i64::from(zeit.sub_tick >= 1 << 31)
}

/// Der nächstgelegene Rasterpunkt, Swing eingerechnet.
///
/// Gesucht wird unter vier Kandidaten und nicht per Division: Mit Swing liegen
/// die Punkte nicht gleichmässig, und „durch die Schrittweite teilen und
/// runden" träfe dann den falschen. Vier Schritte reichen, weil der
/// Swing-Versatz nie länger als ein halber Schritt ist.
fn gitterpunkt(position: i64, raster: i64, swing_versatz: i64) -> i64 {
    let index = position.div_euclid(raster);
    let mut bester = punkt(index, raster, swing_versatz);
    for kandidat in [index - 1, index + 1, index + 2] {
        let punkt = punkt(kandidat, raster, swing_versatz);
        if (position - punkt).abs() < (position - bester).abs() {
            bester = punkt;
        }
    }
    bester
}

fn punkt(index: i64, raster: i64, swing_versatz: i64) -> i64 {
    let gerade = index.saturating_mul(raster);
    if index.rem_euclid(2) == 1 {
        gerade.saturating_add(swing_versatz)
    } else {
        gerade
    }
}

/// Der Swing-Versatz eines ungeraden Rasterschritts in Ticks.
///
/// Bei 0,5 ist er null (gerade), bei 2/3 ein Drittel des Schrittes — das
/// Triolenfeeling, bei dem die Zweiergruppe wie „lang-kurz" klingt.
fn swing_versatz(raster: i64, swing: f64) -> i64 {
    ((swing - 0.5) * 2.0 * raster as f64).round() as i64
}

/// Ein Wert aus `[-1, 1)`, der nur von Seed und Schlüssel abhängt.
///
/// Eigener kleiner Würfel statt eines Crates. Er muss nicht gut streuen wie ein
/// Generator für Simulationen — er muss wiederholbar sein.
fn streuung(seed: u64, schluessel: &str) -> f64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed;
    for byte in schluessel.bytes() {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    let mut z = h.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    // 53 Bit sind die Mantisse eines f64: mehr wäre eine Genauigkeit, die
    // hinterher niemand mehr unterscheiden kann.
    (z >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

fn begrenze(delta: i64, max: Option<i64>) -> i64 {
    match max {
        Some(max) => delta.clamp(-max, max),
        None => delta,
    }
}

/// Quantisiert eine Notenliste. Gibt zurück, wie viele Noten sich bewegt haben.
///
/// Die Liste darf in beliebiger Reihenfolge stehen; die Gruppenbildung sortiert
/// sich ihre eigene Sicht und lässt die Liste selbst, wie sie ist.
pub fn quantisiere(noten: &mut [Note], p: &Quantisierung) -> Result<usize, String> {
    let start_raster = p.start.map(Raster::ticks).transpose()?;
    let ende_raster = p.ende.map(Raster::ticks).transpose()?;
    if start_raster.is_none() && ende_raster.is_none() && p.humanize_ticks == 0.0 {
        return Ok(0);
    }

    // Die Basis jeder Note: der gemerkte Ursprung, sonst der heutige Einsatz.
    let basis: Vec<i64> = noten
        .iter()
        .map(|note| ticks_von(note.original_start.unwrap_or(note.start)))
        .collect();
    let mut reihe: Vec<usize> = (0..noten.len()).collect();
    reihe.sort_by(|a, b| {
        basis[*a]
            .cmp(&basis[*b])
            .then_with(|| noten[*a].id.cmp(&noten[*b].id))
    });

    // Je Note der Versatz ihrer Gruppe.
    let mut versatz = vec![0i64; noten.len()];
    let mut i = 0usize;
    while i < reihe.len() {
        let anker = basis[reihe[i]];
        let mut ende = i + 1;
        while ende < reihe.len() && basis[reihe[ende]] - anker <= p.akkord_fenster_ticks {
            ende += 1;
        }
        let gruppe = &reihe[i..ende];
        // Der Schlüssel der Gruppe ist die kleinste Notenkennung darin: Er
        // haengt nicht daran, in welcher Reihenfolge die Liste ankam.
        let schluessel = gruppe
            .iter()
            .map(|index| noten[*index].id.0.as_str())
            .min()
            .unwrap_or("");
        let mut delta = 0i64;
        if let Some(raster) = start_raster {
            let ziel = gitterpunkt(anker, raster, swing_versatz(raster, p.swing));
            delta = begrenze(
                ((ziel - anker) as f64 * p.staerke).round() as i64,
                p.max_weg_ticks,
            );
        }
        if p.humanize_ticks > 0.0 {
            let wurf = (streuung(p.seed, schluessel) * p.humanize_ticks).round() as i64;
            delta = delta.saturating_add(wurf);
        }
        for index in gruppe {
            versatz[*index] = delta;
        }
        i = ende;
    }

    let mut bewegt = 0usize;
    for (index, note) in noten.iter_mut().enumerate() {
        let alt_start = ticks_von(note.start);
        let alt_dauer = ticks_von(note.duration).max(MIN_DAUER_TICKS);
        let ursprung = note.original_start.unwrap_or(note.start);
        // Ohne Startraster und ohne Humanize bleibt der Start, wo er ist.
        // Er wird nicht auf die Basis zurückgesetzt: Eine reine
        // Endquantisierung ist eine Aussage über das Ende, und sie darf keine
        // frühere Startquantisierung wieder aufheben.
        let bewegt_den_start = start_raster.is_some() || p.humanize_ticks > 0.0;
        let neu_start = if bewegt_den_start {
            basis[index].saturating_add(versatz[index]).max(0)
        } else {
            alt_start
        };

        // Das Ende wird an seinem eigenen Raster gemessen — ohne Swing und
        // ohne Humanize: Beides ist ein Gefühl des Anschlags; ein Loslassen,
        // das dem Swing folgt, verlängerte und verkürzte Noten, ohne dass
        // jemand danach gefragt hätte.
        let mut neu_dauer = alt_dauer;
        if let Some(raster) = ende_raster {
            let ende_ist = neu_start.saturating_add(alt_dauer);
            let ziel = gitterpunkt(ende_ist, raster, 0);
            let delta = begrenze(
                ((ziel - ende_ist) as f64 * p.staerke).round() as i64,
                p.max_weg_ticks,
            );
            neu_dauer = (alt_dauer + delta).max(MIN_DAUER_TICKS);
        }

        if neu_start != alt_start || neu_dauer != alt_dauer {
            bewegt += 1;
            note.start = MusicalTime::ticks(neu_start);
            note.duration = MusicalTime::ticks(neu_dauer);
            // Nur eine wirkliche Änderung merkt den Ursprung. Eine Nulltat
            // muss auch Subticks und bislang fehlende Metadaten behalten.
            note.original_start = Some(ursprung);
        }
    }
    Ok(bewegt)
}

/// Baut eine Groove-Vorlage aus einer gespielten Anschlagliste.
///
/// Je Rasterschritt wird der mittlere Abstand zum Raster festgehalten. Schritte
/// ohne Anschlag bleiben null.
pub fn groove_aus_einsaetzen(
    einsaetze: &[i64],
    raster: Raster,
    schritte: u32,
) -> Result<Groovevorlage, String> {
    let breite = raster.ticks()?;
    if !(1..=256).contains(&schritte) {
        return Err("Eine Groove-Vorlage hat zwischen 1 und 256 Schritte".into());
    }
    let schritte = schritte as usize;
    let mut summe = vec![0i64; schritte];
    let mut zahl = vec![0i64; schritte];
    for einsatz in einsaetze {
        let index = (*einsatz as f64 / breite as f64).round() as i64;
        let platz = index.rem_euclid(schritte as i64) as usize;
        summe[platz] += einsatz - index.saturating_mul(breite);
        zahl[platz] += 1;
    }
    let versatz_ticks = summe
        .iter()
        .zip(zahl.iter())
        .map(|(s, n)| if *n == 0 { 0 } else { s / n })
        .collect();
    Ok(Groovevorlage {
        raster,
        versatz_ticks,
    })
}

/// Legt eine Vorlage auf eine Notenliste. Gibt die Zahl bewegter Noten zurück.
pub fn wende_groove_an(
    noten: &mut [Note],
    vorlage: &Groovevorlage,
    staerke: f64,
) -> Result<usize, String> {
    let breite = vorlage.raster.ticks()?;
    if vorlage.versatz_ticks.is_empty() {
        return Err("Eine Groove-Vorlage ohne Schritte legt nichts fest".into());
    }
    let mut bewegt = 0usize;
    for note in noten.iter_mut() {
        let start = ticks_von(note.start);
        let index = (start as f64 / breite as f64).round() as i64;
        let platz = index.rem_euclid(vorlage.versatz_ticks.len() as i64) as usize;
        let delta = (vorlage.versatz_ticks[platz] as f64 * staerke).round() as i64;
        if delta == 0 {
            continue;
        }
        let ursprung = note.original_start.unwrap_or(note.start);
        note.start = MusicalTime::ticks(start.saturating_add(delta).max(0));
        note.original_start = Some(ursprung);
        bewegt += 1;
    }
    Ok(bewegt)
}

/// Quantisiert ein Muster eines kanonischen Projekts.
///
/// Der einzige Weg von aussen: Der Aufrufer (`server/projekte.rs`) liest das
/// Dokument, ruft hier, schreibt es unter demselben Schloss zurück und meldet es
/// dem Bearbeitungsdienst.
pub fn quantisiere_muster(
    projekt: &mut Project,
    muster: &ObjectId,
    wunsch: &Quantisierungswunsch,
) -> Result<usize, String> {
    let parameter = wunsch.pruefen()?;
    let groove = wunsch
        .groove
        .as_ref()
        .map(|g| {
            let vorlage = groove_aus_einsaetzen(&g.einsaetze, g.raster, g.schritte)?;
            let staerke = anteil(g.staerke, 1.0, "Die Groove-Staerke")?;
            Ok::<_, String>((vorlage, staerke))
        })
        .transpose()?;
    let Some(pattern) = projekt.patterns.iter_mut().find(|p| &p.id == muster) else {
        return Err(format!("Muster {} gibt es nicht", muster.0));
    };
    let mut bewegt = quantisiere(&mut pattern.notes, &parameter)?;
    if let Some((vorlage, staerke)) = groove {
        bewegt = bewegt.max(wende_groove_an(&mut pattern.notes, &vorlage, staerke)?);
    }
    Ok(bewegt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{Groove, NoteMode, Pattern};

    fn note(id: &str, start: i64, dauer: i64, pitch: u8) -> Note {
        Note {
            id: ObjectId(id.into()),
            track_id: ObjectId("spur".into()),
            start: MusicalTime::ticks(start),
            duration: MusicalTime::ticks(dauer),
            pitch,
            velocity: 100,
            release_velocity: 0,
            mode: NoteMode::Gate,
            ratchet: 1,
            original_start: None,
            ratchet_shape: None,
            flam: None,
            chance: None,
            runde: None,
            silbe: None,
        }
    }

    fn starts(noten: &[Note]) -> Vec<i64> {
        noten.iter().map(|n| n.start.tick).collect()
    }

    fn achtel() -> Raster {
        Raster {
            nenner: 8,
            triole: false,
        }
    }

    #[test]
    fn raster_rechnet_gerade_und_triolisch_in_ticks() {
        assert_eq!(achtel().ticks().unwrap(), 480);
        assert_eq!(
            Raster {
                nenner: 4,
                triole: false
            }
            .ticks()
            .unwrap(),
            960
        );
        assert_eq!(
            Raster {
                nenner: 16,
                triole: false
            }
            .ticks()
            .unwrap(),
            240
        );
        // Die Achteltriole: drei davon auf die Länge von zwei Achteln.
        assert_eq!(
            Raster {
                nenner: 8,
                triole: true
            }
            .ticks()
            .unwrap(),
            320
        );
        assert_eq!(
            Raster {
                nenner: 4,
                triole: true
            }
            .ticks()
            .unwrap(),
            640
        );
        assert_eq!(
            Raster {
                nenner: 64,
                triole: true
            }
            .ticks()
            .unwrap(),
            40
        );
        assert!(
            Raster {
                nenner: 5,
                triole: false
            }
            .ticks()
            .is_err()
        );
        assert!(
            Raster {
                nenner: 0,
                triole: false
            }
            .ticks()
            .is_err()
        );
    }

    /// 0, 40 und 100 Prozent ergeben rechnerisch passende Ergebnisse — und zwar
    /// nachgerechnet, nicht abgelesen: Die Note steht 70 Ticks vor dem Achtel, also
    /// bleibt sie bei 0 % liegen, geht bei 40 % um 28 Ticks und bei 100 % ganz hin.
    #[test]
    fn null_vierzig_und_hundert_prozent_rechnen_sich_aus() {
        let roh = vec![note("a", 410, 120, 60)];
        let weg = 480 - 410;

        for (prozent, erwartet) in [(0.0, 410), (40.0, 410 + (weg * 2) / 5), (100.0, 480)] {
            let mut noten = roh.clone();
            let p = Quantisierung {
                start: Some(achtel()),
                staerke: prozent / 100.0,
                ..Quantisierung::default()
            };
            quantisiere(&mut noten, &p).unwrap();
            assert_eq!(
                starts(&noten),
                vec![erwartet],
                "bei {prozent} % erwartet {erwartet}"
            );
        }
    }

    /// Wiederholen kriecht nicht. Zweimal 40 % ergibt denselben Stand wie
    /// einmal 40 % — weil beide Male vom gemerkten Ursprung aus gerechnet wird.
    /// Und 0 % danach bringt die Note wirklich zurück.
    #[test]
    fn wiederholte_teilquantisierung_rechnet_vom_ursprung() {
        let mut noten = vec![note("a", 410, 120, 60)];
        let vierzig = Quantisierung {
            start: Some(achtel()),
            staerke: 0.4,
            ..Quantisierung::default()
        };
        quantisiere(&mut noten, &vierzig).unwrap();
        let einmal = starts(&noten);
        quantisiere(&mut noten, &vierzig).unwrap();
        assert_eq!(
            starts(&noten),
            einmal,
            "der zweite Lauf kriecht nicht weiter"
        );
        assert_eq!(noten[0].original_start, Some(MusicalTime::ticks(410)));

        let null = Quantisierung {
            start: Some(achtel()),
            staerke: 0.0,
            ..Quantisierung::default()
        };
        quantisiere(&mut noten, &null).unwrap();
        assert_eq!(starts(&noten), vec![410], "0 % ist der Ursprung");
    }

    /// Der maximale Verschiebeweg deckelt, er verschiebt nicht.
    #[test]
    fn der_maximale_weg_begrenzt_beide_richtungen() {
        let mut noten = vec![note("a", 410, 120, 60), note("b", 1020, 120, 62)];
        let p = Quantisierung {
            start: Some(achtel()),
            max_weg_ticks: Some(30),
            ..Quantisierung::default()
        };
        quantisiere(&mut noten, &p).unwrap();
        // 410 will 70 nach rechts, darf 30: 440. 1020 will 60 nach links
        // (960), darf 30: 990.
        assert_eq!(starts(&noten), vec![440, 990]);
    }

    /// Der Akkord bleibt ein Akkord. Drei Töne, um wenige Ticks versetzt
    /// angeschlagen, bekommen denselben Versatz und behalten ihr Gefälle.
    #[test]
    fn ein_akkord_behaelt_seinen_gemeinsamen_versatz() {
        let mut noten = vec![
            note("c", 407, 120, 64),
            note("a", 400, 120, 60),
            note("b", 404, 120, 62),
        ];
        let p = Quantisierung {
            start: Some(achtel()),
            ..Quantisierung::default()
        };
        quantisiere(&mut noten, &p).unwrap();
        // Anker ist 400 (der früheste), Ziel 480, Versatz +80 für alle drei.
        assert_eq!(starts(&noten), vec![487, 480, 484]);
        let abstaende: Vec<i64> = noten.iter().map(|n| n.start.tick - 480).collect();
        assert_eq!(abstaende, vec![7, 0, 4], "das innere Gefaelle bleibt");
    }

    /// Und die Kontrolle: Ausserhalb des Fensters ist es kein Akkord, und
    /// jede Note geht zu ihrem nächsten Rasterpunkt.
    #[test]
    fn zwei_weit_auseinander_liegende_noten_sind_kein_akkord() {
        let mut noten = vec![note("a", 400, 120, 60), note("b", 460, 120, 62)];
        let p = Quantisierung {
            start: Some(achtel()),
            akkord_fenster_ticks: 20,
            ..Quantisierung::default()
        };
        quantisiere(&mut noten, &p).unwrap();
        assert_eq!(starts(&noten), vec![480, 480]);
        assert_eq!(
            noten[0].start, noten[1].start,
            "beide treffen dasselbe Achtel - aber jede fuer sich"
        );
    }

    /// Swing wirkt nur auf die ungeraden Schritte. Bei 2/3 rutscht das
    /// zweite Achtel jeder Zweiergruppe um ein Drittel nach hinten; das erste
    /// bleibt, wo es ist.
    #[test]
    fn swing_verschiebt_nur_den_zweiten_schritt_der_gruppe() {
        let mut noten = vec![
            note("a", 10, 120, 60),
            note("b", 490, 120, 62),
            note("c", 950, 120, 64),
            note("d", 1450, 120, 65),
        ];
        let p = Quantisierung {
            start: Some(achtel()),
            swing: 2.0 / 3.0,
            ..Quantisierung::default()
        };
        quantisiere(&mut noten, &p).unwrap();
        // Versatz der ungeraden Schritte: (2/3 - 1/2) * 2 * 480 = 160.
        assert_eq!(starts(&noten), vec![0, 640, 960, 1600]);
    }

    /// Kontrolle zum Swing: 50 % ist gerade, und dann liegt alles auf dem
    /// Vielfachen des Rasters.
    #[test]
    fn swing_bei_fuenfzig_prozent_ist_gerade() {
        let mut noten = vec![note("a", 490, 120, 60), note("b", 1450, 120, 62)];
        let p = Quantisierung {
            start: Some(achtel()),
            swing: 0.5,
            ..Quantisierung::default()
        };
        quantisiere(&mut noten, &p).unwrap();
        assert_eq!(starts(&noten), vec![480, 1440]);
    }

    /// Wiederholtes Humanize mit gleichem Seed ist identisch — und mit einem anderen
    /// Seed nicht.
    #[test]
    fn humanize_ist_mit_gleichem_seed_wiederholbar() {
        let roh = vec![
            note("a", 0, 120, 60),
            note("b", 480, 120, 62),
            note("c", 960, 120, 64),
            note("d", 1440, 120, 65),
        ];
        let mit = |seed: u64| {
            let mut noten = roh.clone();
            let p = Quantisierung {
                start: Some(achtel()),
                humanize_ticks: 30.0,
                seed,
                ..Quantisierung::default()
            };
            quantisiere(&mut noten, &p).unwrap();
            starts(&noten)
        };
        let erster = mit(7);
        assert_eq!(erster, mit(7), "gleicher Seed, gleiches Ergebnis");
        assert_ne!(erster, mit(8), "ein anderer Seed wuerfelt anders");
        assert_ne!(
            erster,
            vec![0, 480, 960, 1440],
            "und ohne Wirkung waere Humanize keines"
        );
        for (ist, soll) in erster.iter().zip([0, 480, 960, 1440]) {
            assert!(
                (ist - soll).abs() <= 30,
                "der Wurf bleibt im Rahmen: {ist} gegen {soll}"
            );
        }
    }

    /// Start und Ende bleiben sinnvoll geordnet: Eine Endquantisierung, die die Note
    /// auf null zöge, lässt mindestens einen Tick stehen.
    #[test]
    fn start_und_ende_bleiben_geordnet() {
        let mut noten = vec![note("a", 470, 20, 60), note("b", 960, 500, 62)];
        let p = Quantisierung {
            start: Some(achtel()),
            ende: Some(achtel()),
            ..Quantisierung::default()
        };
        quantisiere(&mut noten, &p).unwrap();
        // a: Start 470 -> 480, Ende 500 -> 480 waere Dauer 0, also 1 Tick.
        // b: Start bleibt 960, Ende 1460 -> 1440, Dauer 480.
        assert_eq!(starts(&noten), vec![480, 960]);
        assert_eq!(noten[0].duration.tick, MIN_DAUER_TICKS);
        assert_eq!(noten[1].duration.tick, 480);
        for n in &noten {
            assert!(
                n.duration.tick >= MIN_DAUER_TICKS,
                "kein Ton der Laenge null"
            );
        }
    }

    /// Getrennte Raster: Der Start rastet auf das Viertel, das Ende aufs
    /// Sechzehntel. Ein Raster allein lässt die andere Seite in Ruhe.
    #[test]
    fn start_und_ende_haben_getrennte_raster() {
        let mut noten = vec![note("a", 250, 130, 60)];
        let nur_start = Quantisierung {
            start: Some(Raster {
                nenner: 4,
                triole: false,
            }),
            ..Quantisierung::default()
        };
        quantisiere(&mut noten, &nur_start).unwrap();
        assert_eq!(starts(&noten), vec![0]);
        assert_eq!(
            noten[0].duration.tick, 130,
            "ohne Endraster bleibt die Dauer"
        );

        let nur_ende = Quantisierung {
            ende: Some(Raster {
                nenner: 16,
                triole: false,
            }),
            ..Quantisierung::default()
        };
        quantisiere(&mut noten, &nur_ende).unwrap();
        assert_eq!(starts(&noten), vec![0], "ohne Startraster bleibt der Start");
        assert_eq!(noten[0].duration.tick, 240, "130 -> naechstes Sechzehntel");
    }

    /// Eine leere Anweisung tut nichts und sagt es: kein Raster, kein
    /// Humanize, keine bewegte Note.
    #[test]
    fn ohne_raster_und_ohne_humanize_bewegt_sich_nichts() {
        let mut noten = vec![note("a", 411, 120, 60)];
        let bewegt = quantisiere(&mut noten, &Quantisierung::default()).unwrap();
        assert_eq!(bewegt, 0);
        assert_eq!(starts(&noten), vec![411]);
        assert_eq!(noten[0].original_start, None, "und nichts wird gemerkt");
    }

    /// Vier Anschläge, zwei davon hinter dem Sechzehntel — die Vorlage hält den
    /// Mittelwert je Schritt.
    #[test]
    fn eine_groove_vorlage_entsteht_aus_der_anschlagliste() {
        let einsaetze = vec![0, 250, 480, 740];
        let vorlage = groove_aus_einsaetzen(
            &einsaetze,
            Raster {
                nenner: 16,
                triole: false,
            },
            4,
        )
        .unwrap();
        assert_eq!(vorlage.versatz_ticks, vec![0, 10, 0, 20]);

        // Korrigierbar: Die Vorlage ist eine Liste, kein Messergebnis.
        let mut korrigiert = vorlage.clone();
        korrigiert.versatz_ticks[1] = 12;
        let mut noten = vec![note("a", 0, 60, 60), note("b", 240, 60, 62)];
        wende_groove_an(&mut noten, &korrigiert, 1.0).unwrap();
        assert_eq!(starts(&noten), vec![0, 252]);

        // Halbe Stärke, halber Weg — und die Kontrolle mit null.
        let mut halb = vec![note("b", 240, 60, 62)];
        wende_groove_an(&mut halb, &korrigiert, 0.5).unwrap();
        assert_eq!(starts(&halb), vec![246]);
        let mut gar_nicht = vec![note("b", 240, 60, 62)];
        assert_eq!(
            wende_groove_an(&mut gar_nicht, &korrigiert, 0.0).unwrap(),
            0
        );
        assert_eq!(starts(&gar_nicht), vec![240]);
    }

    /// Ein Schritt ohne Anschlag erfindet kein Gefühl.
    #[test]
    fn leere_schritte_der_vorlage_bleiben_null() {
        let vorlage = groove_aus_einsaetzen(
            &[0, 250],
            Raster {
                nenner: 16,
                triole: false,
            },
            4,
        )
        .unwrap();
        assert_eq!(vorlage.versatz_ticks, vec![0, 10, 0, 0]);
        assert!(groove_aus_einsaetzen(&[], achtel(), 0).is_err());
        assert!(
            wende_groove_an(
                &mut [],
                &Groovevorlage {
                    raster: achtel(),
                    versatz_ticks: Vec::new()
                },
                1.0
            )
            .is_err()
        );
    }

    /// Der Wunsch aus dem Netz: Prozente herein, Anteile heraus — und jede
    /// unmögliche Zahl wird benannt abgewiesen.
    #[test]
    fn der_wunsch_wird_geprueft_und_umgerechnet() {
        let wunsch: Quantisierungswunsch = serde_json::from_str(
            r#"{"start":{"nenner":8},"staerke":40,"swing":66,"humanizeTicks":12,"seed":9}"#,
        )
        .unwrap();
        let geprueft = wunsch.pruefen().unwrap();
        assert_eq!(geprueft.start, Some(achtel()));
        assert!((geprueft.staerke - 0.4).abs() < 1e-12);
        assert!((geprueft.swing - 0.66).abs() < 1e-12);
        assert_eq!(geprueft.humanize_ticks, 12.0);
        assert_eq!(geprueft.seed, 9);

        // Vorgaben ohne Angabe: volle Stärke, gerader Swing.
        let leer = Quantisierungswunsch::default().pruefen().unwrap();
        assert_eq!(leer.staerke, 1.0);
        assert_eq!(leer.swing, 0.5);

        for schlecht in [
            r#"{"staerke":140}"#,
            r#"{"swing":-1}"#,
            r#"{"start":{"nenner":5}}"#,
            r#"{"humanizeTicks":5000}"#,
            r#"{"maxWegTicks":-3}"#,
            r#"{"akkordFensterTicks":5000}"#,
        ] {
            let wunsch: Quantisierungswunsch = serde_json::from_str(schlecht).unwrap();
            assert!(
                wunsch.pruefen().is_err(),
                "{schlecht} haette abgewiesen werden muessen"
            );
        }
        // Ein unbekanntes Feld ist ein Tippfehler und kein Wunsch.
        assert!(serde_json::from_str::<Quantisierungswunsch>(r#"{"staerkee":40}"#).is_err());
    }

    /// Der Weg über das Dokument — samt Kontrolle auf ein fremdes Muster.
    #[test]
    fn ein_muster_im_projekt_wird_quantisiert() {
        let mut projekt = Project::with_id(ObjectId("p".into()), "Probe".into());
        projekt.patterns.push(Pattern {
            id: ObjectId("p:muster".into()),
            name: "Rolle".into(),
            owner_id: None,
            length: MusicalTime::ticks(3840),
            notes: vec![note("a", 410, 120, 60), note("b", 1450, 120, 62)].into(),
            groove: Groove::default(),
            automation_ids: Vec::new(),
            tempo_bpm: None,
        });
        let wunsch: Quantisierungswunsch =
            serde_json::from_str(r#"{"start":{"nenner":8},"staerke":100}"#).unwrap();
        let bewegt =
            quantisiere_muster(&mut projekt, &ObjectId("p:muster".into()), &wunsch).unwrap();
        assert_eq!(bewegt, 2);
        assert_eq!(starts(&projekt.patterns[0].notes), vec![480, 1440]);
        // Die Werte bleiben im gültigen Bereich (`projekt/validation.rs`): Position nicht
        // negativ, Dauer positiv. Das ganze Dokument kann diese Probe nicht prüfen — ihre
        // Spur „spur" gibt es darin nicht, und ein vollständiges Projekt zu bauen prüfte
        // den Validator, nicht das Timing.
        for note in &projekt.patterns[0].notes {
            assert!(note.start.tick >= 0 && note.duration.tick >= MIN_DAUER_TICKS);
        }

        let fehlt = quantisiere_muster(&mut projekt, &ObjectId("p:fehlt".into()), &wunsch);
        assert!(fehlt.is_err(), "ein unbekanntes Muster wird benannt");
    }
}
