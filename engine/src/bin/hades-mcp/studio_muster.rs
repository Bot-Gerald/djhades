//! Zeilen für das offene Stück: Spur für Spur und Takt für Takt lesen, was dasteht, und genau das ändern, was sich ändern
//! soll.
//!
//! Eine Zeile ist ein Takt aus sechzehn Schritten: `x` Schlag, `X` Akzent, `o` leise, `-` der Ton klingt weiter, `.` nichts.
//! `#` heißt: Hier steht mehr, als ein Zeichen sagen kann — ein Akkord, ein Ton neben dem Raster, eine Ratsche, eine
//! Chance. Der Grund steht daneben (`fein`), und geschrieben bleibt es stehen. Wer an so einen Schritt etwas anderes schreibt,
//! bekommt eine Absage statt eines plattgemachten Taktes.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Map, Value, json};

use crate::sequenzer_muster::{
    VELOCITY_AKZENT, VELOCITY_LEISE, VELOCITY_MAX, VELOCITY_MIN, VELOCITY_NORMAL,
};
use crate::zustand::bereinige;

/// Ein Takt sind sechzehn Schritte, und so viele Takte zeigt und schreibt ein Ruf höchstens.
pub(crate) const JE_TAKT: usize = 16;
pub(crate) const TAKTE_MAX: usize = 16;
/// Ticks je Schritt, wenn das Stück keine Teilung nennt (960 je Viertel).
const SCHRITT_TICKS: i64 = 240;
/// So lang darf ein Ton höchstens werden, in Schritten.
const LAENGE_MAX: f64 = (TAKTE_MAX * JE_TAKT) as f64;
/// Die Tonhöhe, wenn weder Spur noch Klang eine nennen — wie im Raster des Studios.
const GRUNDTON: i64 = 36;

/// Ein Stück mit den Spuren und Mustern des gemeinten Sequenzers, gezählt wie im Studio.
pub(crate) struct Stueck<'a> {
    pub zustand: &'a Value,
    pub spuren: Vec<Spur<'a>>,
    pub muster: Vec<&'a Value>,
    schritt: i64,
}

pub(crate) struct Spur<'a> {
    /// Ab 1, wie im Studio.
    pub nr: usize,
    pub id: &'a str,
    pub name: &'a str,
    geraet: Option<Geraet<'a>>,
    klangart: &'a str,
    /// Ein Einzelschlag kennt keine Länge.
    einzelschlag: bool,
    grundton: i64,
}

struct Geraet<'a> {
    name: &'a str,
    rolle: &'a str,
    /// Trägt es nur diese Spur, heißt sie im Studio wie das Gerät.
    allein: bool,
}

/// Ein Stück Zeit in Schritten: die ganzen Takte, die eine Zeile füllt, und darin, was geändert werden darf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bereich {
    /// Erster und letzter Takt, ab 1.
    pub von: usize,
    pub bis: usize,
    pub ab: usize,
    pub ende: usize,
}

impl Bereich {
    pub(crate) fn takte(von: usize, bis: usize, muster_schritte: usize) -> Self {
        Self {
            von,
            bis,
            ab: (von - 1) * JE_TAKT,
            ende: (bis * JE_TAKT).min(muster_schritte),
        }
    }

    fn anzahl(self) -> usize {
        self.bis - self.von + 1
    }

    fn anfang(self) -> usize {
        (self.von - 1) * JE_TAKT
    }

    /// Liegt die Wahl mitten in einem Takt, nennt das ihren ersten und letzten Schritt darin (ab 1).
    pub(crate) fn schritte_im_takt(self, muster_schritte: usize) -> Option<(usize, usize)> {
        let mitten = !self.ab.is_multiple_of(JE_TAKT)
            || (!self.ende.is_multiple_of(JE_TAKT) && self.ende != muster_schritte);
        mitten.then(|| (self.ab % JE_TAKT + 1, (self.ende - 1) % JE_TAKT + 1))
    }
}

fn tick(note: &Value, feld: &str) -> i64 {
    note[feld]["tick"].as_i64().unwrap_or(0)
}

fn sub(note: &Value, feld: &str) -> u64 {
    note[feld]["subTick"].as_u64().unwrap_or(0)
}

fn tonhoehe(note: &Value) -> i64 {
    note["pitch"].as_i64().unwrap_or(GRUNDTON)
}

fn anschlag(note: &Value) -> i64 {
    note["velocity"]
        .as_i64()
        .unwrap_or(i64::from(VELOCITY_NORMAL))
}

/// Das Zeichen zu einem Anschlag, dieselben Stufen wie am Raster.
fn zeichen(anschlag: i64) -> char {
    match anschlag {
        120.. => 'X',
        ..=75 => 'o',
        _ => 'x',
    }
}

/// Der Anschlag, mit dem ein neues Zeichen schlägt.
fn staerke(zeichen: char) -> i64 {
    i64::from(match zeichen {
        'X' => VELOCITY_AKZENT,
        'o' => VELOCITY_LEISE,
        _ => VELOCITY_NORMAL,
    })
}

enum Zelle<'a> {
    Leer,
    /// Hier beginnt nichts, aber ein Ton von davor klingt noch.
    Klingt,
    Schlag(&'a Value),
    /// Mehr, als ein Zeichen sagt, und warum.
    Fein(Vec<&'a Value>, &'static str),
}

/// Warum ein Zeichen für diese eine Note zu grob wäre.
fn zu_fein(note: &Value, schritt: i64) -> Option<&'static str> {
    let da = |feld: &str| note.get(feld).is_some_and(|w| !w.is_null());
    if tick(note, "start") % schritt != 0 || sub(note, "start") != 0 {
        Some("neben dem Raster")
    } else if note["ratchet"].as_u64().is_some_and(|n| n > 1) {
        Some("Ratsche")
    } else if da("flam") {
        Some("Vorschlag")
    } else if da("chance") {
        Some("Chance")
    } else if da("runde") {
        Some("nicht in jeder Runde")
    } else if da("silbe") {
        Some("Silbe")
    } else {
        None
    }
}

/// Eine Länge in Schritten, auf Tausendstel: 0,5 ist ein halber Schritt.
fn in_schritten(note: &Value, schritt: i64) -> f64 {
    let ticks = tick(note, "duration") as f64 + sub(note, "duration") as f64 / f64::from(u32::MAX);
    (ticks / schritt as f64 * 1000.0).round() / 1000.0
}

fn zahl(wert: f64) -> Value {
    if wert.fract() == 0.0 {
        json!(wert as i64)
    } else {
        json!(wert)
    }
}

/// Ein Takt einer Spur, wie ihn die Antwort zeigt.
struct Takt {
    zeile: String,
    felder: Map<String, Value>,
    /// Der genaue Inhalt der feinen Stellen: Zwei Takte sind nur gleich, wenn auch er gleich ist.
    abdruck: Vec<Value>,
    /// Anschlag und Länge in Kürze, in der Reihenfolge von [`IN_KUERZE`]; wo jede Zahl steht, leer.
    kurz: [Option<Spanne>; 2],
}

const IN_KUERZE: [&str; 2] = ["velocity", "laengen"];

impl Takt {
    /// Steht hier dasselbe? Anschlag und Länge in Kürze trennen nicht: Eine vermenschlichte Hat ist in jedem Takt ein wenig
    /// anders, und doch dieselbe Zeile.
    fn gleicht(&self, andere: &Self) -> bool {
        self.zeile == andere.zeile && self.felder == andere.felder && self.abdruck == andere.abdruck
    }
}

/// Der kleinste und der größte Wert, und ob einer mehr sagt als das Zeichen.
#[derive(Clone, Copy)]
struct Spanne {
    von: f64,
    bis: f64,
    zeigen: bool,
}

impl Spanne {
    fn ueber(werte: impl Iterator<Item = Self>) -> Option<Self> {
        werte.reduce(|a, b| Self {
            von: a.von.min(b.von),
            bis: a.bis.max(b.bis),
            zeigen: a.zeigen || b.zeigen,
        })
    }

    /// „96 bis 110“, oder die eine Zahl. Zurückgeschickt heißt der Text: lassen, wie es ist.
    fn wert(self) -> Value {
        if self.von < self.bis {
            json!(format!("{}{BIS}{}", self.von, self.bis))
        } else {
            zahl(self.von)
        }
    }
}

impl<'a> Stueck<'a> {
    /// Der globale Sequenzer eines Dokuments oder der eines Decks.
    pub(crate) fn lies(dokument: &'a Value, deck: Option<&str>) -> Result<Self, String> {
        let (besitzer, zustand) = match deck {
            None => {
                let global = &dokument["globalSequencer"];
                (global, &global["state"])
            }
            Some(deck) => {
                let nummer = crate::ws::deck_index(deck).and_then(|i| u64::try_from(i).ok());
                let besitzer = dokument["decks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|d| nummer.is_some() && d["address"].as_u64() == nummer)
                    .unwrap_or(&Value::Null);
                (besitzer, &besitzer["sequencer"])
            }
        };
        if !besitzer.is_object() || !zustand.is_object() {
            return Err(match deck {
                None => "Das Stück hat keinen globalen Sequenzer".into(),
                Some(deck) => format!("Das Stück hat an Deck {deck} keinen Sequenzer"),
            });
        }
        let nach_id = |liste: &'a Value| -> HashMap<&'a str, &'a Value> {
            let eintraege = liste.as_array().into_iter().flatten();
            eintraege
                .filter_map(|e| Some((e["id"].as_str()?, e)))
                .collect()
        };
        let ids = |feld: &'a Value| feld.as_array().into_iter().flatten();
        let (tracks, patterns) = (nach_id(&dokument["tracks"]), nach_id(&dokument["patterns"]));
        let geraete = geraete(dokument);
        let spuren = ids(&besitzer["trackIds"])
            .filter_map(|id| {
                let id = id.as_str()?;
                Some((id, *tracks.get(id)?))
            })
            .filter(|(_, spur)| spur["content"]["kind"] == "instrument")
            .zip(1..)
            .map(|((id, spur), nr)| {
                let instrument = &spur["content"]["instrument"];
                Spur {
                    nr,
                    id,
                    name: spur["name"].as_str().unwrap_or_default(),
                    geraet: geraete.get(id).map(|&(name, rolle, allein)| Geraet {
                        name,
                        rolle,
                        allein,
                    }),
                    klangart: instrument["name"].as_str().unwrap_or_default(),
                    einzelschlag: instrument["noteMode"] == "oneShot",
                    grundton: instrument["rootNote"]
                        .as_i64()
                        .filter(|t| (0..=127).contains(t))
                        .unwrap_or(GRUNDTON),
                }
            })
            .collect();
        Ok(Self {
            zustand,
            spuren,
            muster: ids(&zustand["patternIds"])
                .filter_map(|id| patterns.get(id.as_str()?).copied())
                .collect(),
            schritt: dokument["ppq"]
                .as_i64()
                .filter(|ppq| *ppq > 0 && ppq % 4 == 0)
                .map_or(SCHRITT_TICKS, |ppq| ppq / 4),
        })
    }

    pub(crate) fn schritte(&self, muster: &Value) -> usize {
        let ticks = tick(muster, "length").max(1);
        usize::try_from((ticks + self.schritt - 1) / self.schritt).unwrap_or(JE_TAKT)
    }

    pub(crate) fn takte(&self, muster: &Value) -> usize {
        self.schritte(muster).div_ceil(JE_TAKT)
    }

    /// `None`: Sie liegt ganz dahinter.
    pub(crate) fn wahl(&self, muster: &Value, (von, bis): (i64, i64)) -> Option<Bereich> {
        let schritte = self.schritte(muster);
        let ab = usize::try_from(von / self.schritt).ok()?;
        let ende = usize::try_from((bis + self.schritt - 1) / self.schritt)
            .ok()?
            .min(schritte);
        (ab < ende).then(|| Bereich {
            von: ab / JE_TAKT + 1,
            bis: ende.div_ceil(JE_TAKT),
            ab,
            ende,
        })
    }

    /// Wie eine Antwort die Spur an dieser Stelle nennt.
    pub(crate) fn nennen(&self, stelle: usize) -> Value {
        let spur = &self.spuren[stelle];
        let mut aus = json!({"nr":spur.nr,"name":bereinige(spur.name, 40)});
        if let Some(geraet) = &spur.geraet {
            aus["geraet"] = json!(bereinige(geraet.name, 40));
        }
        aus
    }

    fn anzeige(spur: &Spur) -> String {
        format!("{} {}", spur.nr, bereinige(spur.name, 40))
    }

    /// Findet eine Spur an ihrer Nummer, ihrer Kennung, ihrem Namen oder dem, was sie spielt („kick“). Trifft ein Wort mehrere,
    /// gilt die eine, die in `muster` spielt: Ein Stück mit drei Trommelgeräten hat drei Kicks, gemeint ist, die man hört. Sonst
    /// wird nicht geraten.
    pub(crate) fn spur(&self, wort: &str, muster: &Value) -> Result<usize, String> {
        let wort = wort.trim();
        let nummer = wort.parse::<usize>().ok();
        if let Some(i) = self
            .spuren
            .iter()
            .position(|s| s.id == wort || nummer == Some(s.nr))
        {
            return Ok(i);
        }
        let klein = wort.to_lowercase();
        let gleich = |text: &str| !klein.is_empty() && text.trim().to_lowercase() == klein;
        let regeln: [&dyn Fn(&Spur) -> bool; 5] = [
            &|s: &Spur| gleich(s.name),
            &|s: &Spur| {
                let geraet = s.geraet.as_ref();
                geraet.is_some_and(|g| g.allein && gleich(g.name))
            },
            &|s: &Spur| s.geraet.as_ref().is_some_and(|g| gleich(g.rolle)),
            &|s: &Spur| gleich(s.klangart),
            &|s: &Spur| !klein.is_empty() && s.name.to_lowercase().contains(&klein),
        ];
        let liste = |spuren: &[&Spur]| -> String {
            let namen = spuren.iter().map(|s| match &s.geraet {
                Some(g) => format!("{} ({})", Self::anzeige(s), bereinige(g.name, 40)),
                None => Self::anzeige(s),
            });
            namen.collect::<Vec<_>>().join(", ")
        };
        for regel in regeln {
            let treffer: Vec<&Spur> = self.spuren.iter().filter(|s| regel(s)).collect();
            match treffer.as_slice() {
                [] => {}
                [eine] => return Ok(eine.nr - 1),
                mehrere => {
                    let mut spielen = mehrere
                        .iter()
                        .filter(|s| noten_der_spur(muster, s.id).next().is_some());
                    return match (spielen.next(), spielen.next()) {
                        (Some(eine), None) => Ok(eine.nr - 1),
                        _ => Err(format!(
                            "{wort:?} passt auf mehrere Spuren: {}. Nenne die Nummer.",
                            liste(mehrere)
                        )),
                    };
                }
            }
        }
        Err(format!(
            "Eine Spur {wort:?} gibt es im Stück nicht. Es sind: {}.",
            liste(&self.spuren.iter().collect::<Vec<_>>())
        ))
    }

    fn zellen<'n>(&self, muster: &'n Value, spur: &Spur, ab: usize, ende: usize) -> Vec<Zelle<'n>> {
        let mut beginnt: Vec<Vec<&'n Value>> = vec![Vec::new(); ende - ab];
        let mut klingt = vec![false; ende - ab];
        for note in noten_der_spur(muster, spur.id) {
            let start = tick(note, "start");
            let Ok(k) = usize::try_from(start.div_euclid(self.schritt)) else {
                continue;
            };
            if (ab..ende).contains(&k) {
                beginnt[k - ab].push(note);
            }
            if !spur.einzelschlag {
                let aus = start + tick(note, "duration") + i64::from(sub(note, "duration") > 0);
                let letzter = usize::try_from((aus - 1).div_euclid(self.schritt)).unwrap_or(0);
                for i in (k + 1).max(ab)..(letzter + 1).min(ende) {
                    klingt[i - ab] = true;
                }
            }
        }
        beginnt
            .into_iter()
            .zip(klingt)
            .map(|(noten, klingt)| {
                let Some(erste) = noten.first().copied() else {
                    return if klingt { Zelle::Klingt } else { Zelle::Leer };
                };
                let grund = if noten.len() == 1 {
                    zu_fein(erste, self.schritt)
                } else if noten
                    .iter()
                    .all(|n| tick(n, "start") == tick(erste, "start"))
                {
                    Some("Akkord")
                } else {
                    Some("mehrere Töne")
                };
                match grund {
                    None => Zelle::Schlag(erste),
                    Some(grund) => Zelle::Fein(noten, grund),
                }
            })
            .collect()
    }

    /// Ein Takt als Zeile und Felder. `zellen` beginnt bei seinem ersten Schritt und reicht darüber hinaus, damit ein gehaltener
    /// Ton über den Taktstrich hinweg gezählt ist. `genau`: Anschlag und Länge je Schritt statt ihrer Spanne.
    fn takt(&self, spur: &Spur, zellen: &[Zelle], schritte: usize, genau: bool) -> Takt {
        let hier = &zellen[..schritte];
        let mut fein: Vec<(&'static str, Vec<usize>)> = Vec::new();
        let mut abdruck = Vec::new();
        let (mut toene, mut laut, mut lang) = (Vec::new(), Vec::new(), Vec::new());
        let zeile = hier
            .iter()
            .enumerate()
            .map(|(i, zelle)| match zelle {
                Zelle::Leer => '.',
                Zelle::Klingt => '-',
                Zelle::Schlag(note) => {
                    let (v, z) = (anschlag(note), zeichen(anschlag(note)));
                    toene.push((i + 1, json!(tonhoehe(note))));
                    laut.push((i + 1, v as f64, v != staerke(z)));
                    if !spur.einzelschlag {
                        let l = in_schritten(note, self.schritt);
                        lang.push((i + 1, l, l != (1 + haelt(&zellen[i + 1..])) as f64));
                    }
                    z
                }
                Zelle::Fein(noten, grund) => {
                    match fein.iter_mut().find(|(g, _)| g == grund) {
                        Some((_, wo)) => wo.push(i + 1),
                        None => fein.push((*grund, vec![i + 1])),
                    }
                    let mut hoehen: Vec<i64> = noten.iter().map(|n| tonhoehe(n)).collect();
                    hoehen.sort_unstable();
                    let ein = hoehen.len() == 1;
                    toene.push((i + 1, if ein { json!(hoehen[0]) } else { json!(hoehen) }));
                    abdruck.extend(noten.iter().map(|n| self.abdruck(n)));
                    '#'
                }
            })
            .collect();
        let mut felder = Map::new();
        // Eine Trommel auf ihrem Grundton: Die Tonhöhe sagt dort nichts.
        let stumm = spur.einzelschlag && toene.iter().all(|(_, t)| *t == json!(spur.grundton));
        if !stumm {
            eintragen(&mut felder, "note", "noten", toene);
        }
        let mut kurz = [None, None];
        for (i, werte) in [laut, lang].into_iter().enumerate() {
            if !genau {
                kurz[i] = Spanne::ueber(werte.into_iter().map(|(_, w, zeigen)| Spanne {
                    von: w,
                    bis: w,
                    zeigen,
                }));
            } else if werte.iter().any(|(_, _, zeigen)| *zeigen) {
                let werte = werte.into_iter().map(|(i, w, _)| (i, zahl(w))).collect();
                eintragen(&mut felder, IN_KUERZE[i], IN_KUERZE[i], werte);
            }
        }
        if let [(grund, _)] = fein.as_slice() {
            felder.insert("fein".into(), json!(grund));
        } else if !fein.is_empty() {
            let wo = fein
                .iter()
                .map(|(grund, wo)| format!("{grund} an {}", aufzaehlung(wo)));
            felder.insert("fein".into(), json!(wo.collect::<Vec<_>>().join("; ")));
        }
        Takt {
            zeile,
            felder,
            abdruck,
            kurz,
        }
    }

    /// Eine Note ohne ihre Kennung und auf den Takt bezogen: Daran erkennt man denselben Takt wieder.
    fn abdruck(&self, note: &Value) -> Value {
        let mut n = note.clone();
        let je_takt = self.schritt * JE_TAKT as i64;
        n["start"]["tick"] = json!(tick(note, "start").rem_euclid(je_takt));
        if let Some(felder) = n.as_object_mut() {
            felder.remove("id");
            felder.remove("originalStart");
        }
        n
    }

    /// Die Spuren eines Bereichs. `nur`: diese Spuren (Stelle in [`Self::spuren`]) mit jeder Zahl, auch wenn sie schweigen; sonst
    /// alle in Kürze, und was schweigt, steht nur mit Namen da.
    pub(crate) fn zeige(
        &self,
        muster: &Value,
        bereich: Bereich,
        nur: Option<&[usize]>,
        gewaehlt: Option<&str>,
    ) -> Map<String, Value> {
        let schritte = self.schritte(muster);
        let mut spuren = Vec::new();
        let mut leer: Vec<(Option<&str>, Vec<String>)> = Vec::new();
        for (i, spur) in self.spuren.iter().enumerate() {
            if nur.is_some_and(|nur| !nur.contains(&i)) {
                continue;
            }
            let geraet = spur.geraet.as_ref().map(|g| g.name);
            let zellen = self.zellen(muster, spur, bereich.anfang(), schritte);
            let hier = &zellen[..(bereich.anzahl() * JE_TAKT).min(zellen.len())];
            if nur.is_none() && hier.iter().all(|z| matches!(z, Zelle::Leer)) {
                match leer.last_mut() {
                    Some((davor, namen)) if geraet.is_some() && *davor == geraet => {
                        namen.push(Self::anzeige(spur));
                    }
                    _ => leer.push((geraet, vec![Self::anzeige(spur)])),
                }
                continue;
            }
            // Gleiche Takte stehen einmal da, auch wenn andere dazwischenliegen: „5 bis 8, 13“.
            let mut gruppen: Vec<(Vec<usize>, Takt)> = Vec::new();
            for (t, takt) in hier.chunks(JE_TAKT).enumerate() {
                let nr = bereich.von + t;
                let takt = self.takt(spur, &zellen[t * JE_TAKT..], takt.len(), nur.is_some());
                match gruppen.iter_mut().find(|(_, davor)| davor.gleicht(&takt)) {
                    Some((wo, davor)) => {
                        wo.push(nr);
                        for (kurz, dazu) in davor.kurz.iter_mut().zip(takt.kurz) {
                            *kurz = Spanne::ueber(kurz.iter().copied().chain(dazu));
                        }
                    }
                    None => gruppen.push((vec![nr], takt)),
                }
            }
            let takte = gruppen.into_iter().map(|(wo, takt)| {
                let mut eintrag = Value::Object(takt.felder);
                eintrag["takt"] = json!(aufzaehlung(&wo));
                eintrag["zeile"] = json!(takt.zeile);
                for (feld, kurz) in IN_KUERZE.into_iter().zip(takt.kurz) {
                    if let Some(kurz) = kurz.filter(|k| k.zeigen) {
                        eintrag[feld] = kurz.wert();
                    }
                }
                eintrag
            });
            let mut eintrag = json!({"nr":spur.nr,"name":bereinige(spur.name, 40),"takte":takte.collect::<Vec<_>>()});
            if let Some(geraet) = geraet {
                eintrag["geraet"] = json!(bereinige(geraet, 40));
            }
            if gewaehlt == Some(spur.id) {
                eintrag["gewaehlt"] = json!(true);
            }
            spuren.push(eintrag);
        }
        let mut aus = Map::new();
        aus.insert("spuren".into(), json!(spuren));
        if !leer.is_empty() {
            let leer = leer.into_iter().map(|(geraet, namen)| match geraet {
                Some(geraet) => format!("{}: {}", bereinige(geraet, 40), namen.join(", ")),
                None => namen.join(", "),
            });
            aus.insert("leer".into(), json!(leer.collect::<Vec<_>>()));
        }
        aus
    }

    /// Jede Note einer Spur im Bereich, genau und mit Kennung: der Weg zu `sequenzer_noten`.
    pub(crate) fn genau(
        &self,
        muster: &Value,
        spur: &Spur,
        bereich: Bereich,
        max: usize,
    ) -> (Vec<Value>, usize) {
        let mut noten: Vec<&Value> = noten_der_spur(muster, spur.id)
            .filter(|n| {
                usize::try_from(tick(n, "start").div_euclid(self.schritt))
                    .is_ok_and(|k| (bereich.ab..bereich.ende).contains(&k))
            })
            .collect();
        noten.sort_by_key(|n| (tick(n, "start"), sub(n, "start"), tonhoehe(n)));
        let zeigen = noten.iter().take(max).map(|n| {
            let start = tick(n, "start");
            let im_takt = start.rem_euclid(self.schritt * JE_TAKT as i64);
            let schritt = im_takt as f64 / self.schritt as f64 + 1.0;
            let mut eintrag = json!({"note":n["id"],"takt":start.div_euclid(self.schritt * JE_TAKT as i64) + 1,
                "schritt":zahl((schritt * 1000.0).round() / 1000.0),"startTicks":start,"dauerTicks":tick(n, "duration"),
                "tonhoehe":n["pitch"],"anschlag":n["velocity"]});
            for (feld, quelle) in [("startSubTicks", "start"), ("dauerSubTicks", "duration")] {
                if sub(n, quelle) > 0 {
                    eintrag[feld] = json!(sub(n, quelle));
                }
            }
            if n["ratchet"].as_u64().is_some_and(|r| r > 1) {
                eintrag["ratchet"] = n["ratchet"].clone();
            }
            for feld in ["chance", "silbe", "flam"] {
                if let Some(wert) = n.get(feld).filter(|w| !w.is_null()) {
                    eintrag[feld] = wert.clone();
                }
            }
            if let (Some(a), Some(b)) = (n.pointer("/runde/a"), n.pointer("/runde/b")) {
                eintrag["runde"] = json!(format!("{a}:{b}"));
            }
            eintrag
        });
        (zeigen.collect(), noten.len())
    }
}

fn noten_der_spur<'n>(muster: &'n Value, spur: &str) -> impl Iterator<Item = &'n Value> {
    let alle = muster["notes"].as_array().into_iter().flatten();
    alle.filter(move |n| n["trackId"].as_str() == Some(spur))
}

/// Die Note dieser Spur, die einer Stelle am nächsten beginnt; von mehreren zugleich die tiefste.
fn naechste<'n>(muster: &'n Value, spur: &str, ziel: i64) -> Option<&'n Value> {
    noten_der_spur(muster, spur).min_by_key(|n| ((tick(n, "start") - ziel).abs(), tonhoehe(n)))
}

/// Je Spur ihr Gerät, ihre Rolle darin und ob es nur diese eine trägt.
fn geraete(dokument: &Value) -> HashMap<&str, (&str, &str, bool)> {
    let mut aus = HashMap::new();
    let liste = dokument.pointer("/extensions/beatgeraete/liste");
    for geraet in liste.and_then(Value::as_array).into_iter().flatten() {
        let rollen: Vec<(&str, &str)> = geraet["rollen"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| Some((r["spur"].as_str()?, r["rolle"].as_str()?)))
            .collect();
        let name = geraet["name"].as_str().unwrap_or_default();
        let allein = rollen.len() == 1;
        aus.extend(
            rollen
                .into_iter()
                .map(|(spur, rolle)| (spur, (name, rolle, allein))),
        );
    }
    aus
}

/// Wie viele Schritte ab hier noch derselbe Ton klingt.
fn haelt(zellen: &[Zelle]) -> usize {
    zellen
        .iter()
        .take_while(|z| matches!(z, Zelle::Klingt))
        .count()
}

/// Überall derselbe Wert: eine Zahl. Sonst je Schritt, wie das Schreiben es nimmt: wenige als Objekt `{"3": 80}`, mehr als Liste,
/// denn sie steht in der Reihenfolge, in der es klingt.
fn eintragen(felder: &mut Map<String, Value>, eins: &str, je: &str, werte: Vec<(usize, Value)>) {
    let Some((_, erster)) = werte.first().cloned() else {
        return;
    };
    let akkord = werte.iter().any(|(_, w)| w.is_array());
    if !akkord && werte.iter().all(|(_, w)| *w == erster) {
        felder.insert(eins.into(), erster);
        return;
    }
    // Eine Liste in der Liste hieße beim Schreiben: Takt für Takt.
    let wert = if akkord || werte.len() < 5 {
        Value::Object(werte.into_iter().map(|(i, w)| (i.to_string(), w)).collect())
    } else {
        let mut liste = vec![Value::Null; werte.last().map_or(0, |(i, _)| *i)];
        for (i, wert) in werte {
            liste[i - 1] = wert;
        }
        Value::Array(liste)
    };
    felder.insert(je.into(), wert);
}

const BIS: &str = " bis ";

/// Nummern in der Reihenfolge, in der sie zählen: „5“, „5 bis 8“, „5 bis 8, 13“.
fn aufzaehlung(nummern: &[usize]) -> String {
    let mut laeufe: Vec<(usize, usize)> = Vec::new();
    for &n in nummern {
        match laeufe.last_mut() {
            Some((_, bis)) if *bis + 1 == n => *bis = n,
            _ => laeufe.push((n, n)),
        }
    }
    let texte = laeufe.into_iter().map(|(von, bis)| {
        if von == bis {
            von.to_string()
        } else {
            format!("{von}{BIS}{bis}")
        }
    });
    texte.collect::<Vec<_>>().join(", ")
}

// ── Schreiben ─────────────────────────────────────────────────────────────

/// Ein Wert für alle Schläge oder je Takt eine Liste aus (Schritt ab 0, Wert); weniger Takte als der Bereich wiederholen sich.
#[derive(Debug, Clone, PartialEq)]
enum Werte {
    Alle(f64),
    JeTakt(Vec<Vec<(usize, f64)>>),
}

impl Werte {
    fn am(&self, takt: usize, schritt: usize) -> Option<f64> {
        match self {
            Self::Alle(wert) => Some(*wert),
            Self::JeTakt(takte) => takte[takt % takte.len()]
                .iter()
                .rev()
                .find(|(i, _)| *i == schritt)
                .map(|(_, wert)| *wert),
        }
    }

    fn takte(&self) -> usize {
        match self {
            Self::Alle(_) => 1,
            Self::JeTakt(takte) => takte.len(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Wunsch {
    pub spur: usize,
    zeilen: Option<Vec<Vec<char>>>,
    velocity: Option<Werte>,
    noten: Option<Werte>,
    laengen: Option<Werte>,
    leeren: bool,
}

const FELDER: [&str; 6] = ["zeile", "velocity", "note", "noten", "laengen", "leeren"];

/// Eine Zeile oder mehrere: ein Text aus 16 Zeichen je Takt oder eine Liste davon.
fn zeilen_lesen(roh: &Value) -> Result<Vec<Vec<char>>, String> {
    let texte: Vec<&str> = match roh {
        Value::String(text) => vec![text],
        Value::Array(liste) => liste
            .iter()
            .map(|t| {
                t.as_str()
                    .ok_or("zeile ist ein Text oder eine Liste von Texten".to_string())
            })
            .collect::<Result<_, _>>()?,
        _ => return Err("zeile ist ein Text oder eine Liste von Texten".into()),
    };
    let mut zeilen = Vec::new();
    for text in texte {
        let alle: Vec<char> = text
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '|')
            .collect();
        if alle.is_empty() || !alle.len().is_multiple_of(JE_TAKT) {
            return Err(format!(
                "Eine Zeile hat {JE_TAKT} Zeichen je Takt, nicht {}: {text:?}",
                alle.len()
            ));
        }
        if let Some(i) = alle.iter().position(|c| !".xXo-#".contains(*c)) {
            return Err(format!(
                "Das Zeichen {:?} an Schritt {} kennt die Zeile nicht: . nichts, x Schlag, X Akzent, o leise, - klingt weiter, # lassen",
                alle[i],
                i % JE_TAKT + 1
            ));
        }
        zeilen.extend(alle.chunks(JE_TAKT).map(<[char]>::to_vec));
    }
    if zeilen.is_empty() {
        return Err("zeile ist leer".into());
    }
    Ok(zeilen)
}

/// Eine Zahl, je Schritt eine (Liste oder `{"3": 80}`), oder je Takt so etwas.
fn werte_lesen(roh: &Value, feld: &str, erlaubt: (f64, f64), ganz: bool) -> Result<Werte, String> {
    let (min, max) = erlaubt;
    let wert = |roh: &Value| -> Result<f64, String> {
        roh.as_f64()
            .filter(|w| (min..=max).contains(w) && (!ganz || w.fract() == 0.0))
            .ok_or_else(|| {
                format!(
                    "{feld}: {roh} ist keine {} von {min} bis {max}",
                    if ganz { "ganze Zahl" } else { "Zahl" }
                )
            })
    };
    let takt = |roh: &Value| -> Result<Vec<(usize, f64)>, String> {
        match roh {
            Value::Null => Ok(Vec::new()),
            Value::Array(liste) if liste.len() <= JE_TAKT => liste
                .iter()
                .enumerate()
                .filter(|(_, w)| !w.is_null())
                .map(|(i, w)| Ok((i, wert(w)?)))
                .collect(),
            // Einen Akkord zeigt die Antwort als Liste an seinem `#`; zurückgeschickt heißt er: lassen.
            Value::Object(karte) => karte
                .iter()
                .filter(|(_, w)| !w.is_array())
                .map(|(k, w)| {
                    let schritt = crate::zaehlung::SCHRITT.index_aus_text(k, feld)?;
                    Ok((schritt, wert(w)?))
                })
                .collect(),
            _ => Err(format!(
                "{feld} ist eine Zahl, eine Liste je Schritt oder ein Objekt wie {{\"3\": 80}}"
            )),
        }
    };
    Ok(match roh {
        Value::Number(_) => Werte::Alle(wert(roh)?),
        Value::Array(liste) if liste.iter().any(|t| t.is_array() || t.is_object()) => {
            Werte::JeTakt(liste.iter().map(takt).collect::<Result<_, _>>()?)
        }
        _ => Werte::JeTakt(vec![takt(roh)?]),
    })
}

impl Wunsch {
    /// Liest den Wunsch einer Spur; `laengen` von oben gilt, wo sie keine eigenen nennt.
    pub(crate) fn lies(spur: usize, roh: &Value, laengen: Option<&Value>) -> Result<Self, String> {
        let objekt = roh
            .as_object()
            .ok_or_else(|| format!("erwartet wird ein Objekt mit {}", FELDER.join(", ")))?;
        // `fein` steht in der Antwort neben `#`; zurückgeschickt sagt es nichts Neues.
        let fremd = objekt
            .keys()
            .find(|k| *k != "fein" && !FELDER.contains(&k.as_str()));
        if let Some(fremd) = fremd {
            return Err(if fremd.starts_with("takt") {
                format!("{fremd:?} gehört neben stimmen: takte gilt für alle Spuren des Rufs")
            } else {
                format!(
                    "{fremd:?} gibt es nicht. Erlaubt sind {}",
                    FELDER.join(", ")
                )
            });
        }
        // Eine Spanne („96 bis 110“) zeigt die Übersicht; zurückgeschickt heißt sie: lassen.
        let spanne = |w: &Value| w.as_str().is_some_and(|t| t.contains(BIS));
        let feld = |name: &str| {
            objekt
                .get(name)
                .filter(|w| !w.is_null() && (name == "zeile" || !spanne(w)))
        };
        let toene = (0.0, 127.0);
        let anschlaege = (VELOCITY_MIN as f64, VELOCITY_MAX as f64);
        if feld("note").is_some() && feld("noten").is_some() {
            return Err("note gilt für alle Schläge, noten je Schritt: nenne eines".into());
        }
        let noten = match (feld("note"), feld("noten")) {
            (Some(n), _) if !n.is_number() => return Err("note ist eine Zahl".into()),
            (Some(n), _) | (None, Some(n)) => Some(werte_lesen(n, "noten", toene, true)?),
            (None, None) => None,
        };
        let wunsch = Self {
            spur,
            zeilen: feld("zeile").map(zeilen_lesen).transpose()?,
            velocity: feld("velocity")
                .map(|v| werte_lesen(v, "velocity", anschlaege, true))
                .transpose()?,
            noten,
            laengen: feld("laengen")
                .or(laengen)
                .map(|l| werte_lesen(l, "laengen", (0.05, LAENGE_MAX), false))
                .transpose()?,
            leeren: match feld("leeren") {
                None => false,
                Some(Value::Bool(ja)) => *ja,
                Some(_) => return Err("leeren ist true oder false".into()),
            },
        };
        let etwas = wunsch.zeilen.is_some()
            || wunsch.velocity.is_some()
            || wunsch.noten.is_some()
            || wunsch.laengen.is_some()
            || wunsch.leeren;
        if !etwas {
            return Err(format!("nichts zu tun. Nenne {}", FELDER.join(", ")));
        }
        Ok(wunsch)
    }

    pub(crate) fn takte(&self) -> usize {
        let werte = [&self.velocity, &self.noten, &self.laengen];
        let werte = werte.into_iter().flatten().map(Werte::takte);
        let zeilen = self.zeilen.as_ref().map(Vec::len);
        werte.chain(zeilen).max().unwrap_or(1)
    }

    fn passt(&self, anzahl: usize) -> Result<(), String> {
        let werte = [
            ("velocity", &self.velocity),
            ("noten", &self.noten),
            ("laengen", &self.laengen),
        ];
        let laengen = werte
            .into_iter()
            .filter_map(|(name, w)| Some((name, w.as_ref()?.takte())))
            .chain(self.zeilen.as_ref().map(|z| ("zeile", z.len())));
        for (name, n) in laengen {
            if !anzahl.is_multiple_of(n) {
                return Err(format!(
                    "{name} beschreibt {n} Takte, gemeint sind {anzahl}: Eine Liste gilt Takt für Takt und wiederholt sich nur, \
                     wenn sie aufgeht"
                ));
            }
        }
        Ok(())
    }
}

/// `weg` und `setzen` einer Tat `notenAendern`.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Aenderung {
    pub weg: Vec<String>,
    pub setzen: Vec<Value>,
}

impl Aenderung {
    pub(crate) fn leer(&self) -> bool {
        self.weg.is_empty() && self.setzen.is_empty()
    }

    /// Das Muster danach, wie die Engine es schreibt.
    pub(crate) fn auf(&self, muster: &Value) -> Value {
        let weg: HashSet<&str> = self.weg.iter().map(String::as_str).collect();
        let mut neu: HashMap<&str, &Value> = self
            .setzen
            .iter()
            .filter_map(|n| Some((n["id"].as_str()?, n)))
            .collect();
        let mut noten: Vec<Value> = muster["notes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|n| !n["id"].as_str().is_some_and(|id| weg.contains(id)))
            .map(|n| {
                n["id"]
                    .as_str()
                    .and_then(|id| neu.remove(id))
                    .unwrap_or(n)
                    .clone()
            })
            .collect();
        noten.extend(
            self.setzen
                .iter()
                .filter(|n| n["id"].as_str().is_some_and(|id| neu.contains_key(id)))
                .cloned(),
        );
        let mut aus = muster.clone();
        aus["notes"] = json!(noten);
        aus
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Absage {
    Ungueltig(String),
    /// Hier stünde danach weniger als jetzt: je Stelle Spur, Takt, Schritt und Grund.
    Feiner(Vec<Value>),
}

/// Ein Schlag, wie er danach dasteht.
struct Schlag<'a> {
    alt: Option<&'a Value>,
    anschlag: i64,
    ton: i64,
    /// Neue Länge in Ticks; `None`: bleibt.
    dauer: Option<i64>,
}

impl Stueck<'_> {
    /// Rechnet die Wünsche gegen das, was dasteht. Alles oder nichts: Passt eine Stelle nicht, geht nichts hinaus.
    pub(crate) fn plane(
        &self,
        muster: &Value,
        bereich: Bereich,
        wuensche: &[Wunsch],
        mut neue_id: impl FnMut() -> String,
    ) -> Result<Aenderung, Absage> {
        let mut aenderung = Aenderung::default();
        let mut feiner = Vec::new();
        let mut ids: HashSet<String> = muster["notes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n["id"].as_str().map(str::to_string))
            .collect();
        for wunsch in wuensche {
            let spur = &self.spuren[wunsch.spur];
            let sagt =
                |satz: String| Absage::Ungueltig(format!("Spur {}: {satz}.", Self::anzeige(spur)));
            wunsch.passt(bereich.anzahl()).map_err(sagt)?;
            let mut zellen = self.zellen(muster, spur, bereich.anfang(), bereich.ende);
            let lage = |i: usize| (i / JE_TAKT, i % JE_TAKT);
            let gewaehlt = |i: usize| i + bereich.anfang() >= bereich.ab;
            if wunsch.leeren {
                for i in (0..zellen.len()).filter(|i| gewaehlt(*i)) {
                    let noten = match std::mem::replace(&mut zellen[i], Zelle::Leer) {
                        Zelle::Schlag(note) => vec![note],
                        Zelle::Fein(noten, _) => noten,
                        Zelle::Leer | Zelle::Klingt => Vec::new(),
                    };
                    let ids = noten.iter().filter_map(|n| n["id"].as_str());
                    aenderung.weg.extend(ids.map(str::to_string));
                }
            }
            let zeile = |i: usize| -> Option<char> {
                let (takt, schritt) = lage(i);
                let zeilen = wunsch.zeilen.as_ref()?;
                let c = zeilen[takt % zeilen.len()][schritt];
                // Ein Einzelschlag hält nichts.
                Some(if c == '-' && spur.einzelschlag {
                    '.'
                } else {
                    c
                })
            };
            let mut schlaege: BTreeMap<usize, Schlag> = BTreeMap::new();
            for (i, zelle) in zellen.iter().enumerate().filter(|(i, _)| gewaehlt(*i)) {
                match (zelle, zeile(i)) {
                    (_, Some('#')) => {}
                    (Zelle::Fein(_, grund), Some(_)) => {
                        let (takt, schritt) = lage(i);
                        feiner.push(json!({"spur":spur.nr,"name":bereinige(spur.name, 40),"takt":bereich.von + takt,
                            "schritt":schritt + 1,"grund":grund}));
                    }
                    (Zelle::Schlag(note), Some('.' | '-')) => {
                        aenderung
                            .weg
                            .extend(note["id"].as_str().map(str::to_string));
                    }
                    (Zelle::Schlag(note), zeichen_soll) => {
                        let v = anschlag(note);
                        let gleich = zeichen_soll.is_none_or(|c| c == zeichen(v));
                        schlaege.insert(
                            i,
                            Schlag {
                                alt: Some(note),
                                anschlag: if gleich {
                                    v
                                } else {
                                    zeichen_soll.map_or(v, staerke)
                                },
                                ton: tonhoehe(note),
                                dauer: None,
                            },
                        );
                    }
                    (Zelle::Leer | Zelle::Klingt, Some(c @ ('x' | 'X' | 'o'))) => {
                        let vorbild = self.vorbild(muster, spur, i + bereich.anfang());
                        schlaege.insert(
                            i,
                            Schlag {
                                alt: None,
                                anschlag: staerke(c),
                                ton: vorbild.0,
                                dauer: Some(vorbild.1),
                            },
                        );
                    }
                    _ => {}
                }
            }
            // Wie lange ein Ton klingt, sagen die Striche dahinter. Stehen da so viele wie bisher, bleibt seine genaue Länge.
            if wunsch.zeilen.is_some() && !spur.einzelschlag {
                for (i, schlag) in &mut schlaege {
                    let soll = (i + 1..zellen.len())
                        .take_while(|k| zeile(*k) == Some('-'))
                        .count();
                    let ist = schlag.alt.map_or(0, |_| haelt(&zellen[i + 1..]));
                    if soll != ist {
                        schlag.dauer = Some((1 + soll as i64) * self.schritt);
                    }
                }
            }
            for (name, werte) in [
                ("velocity", &wunsch.velocity),
                ("noten", &wunsch.noten),
                ("laengen", &wunsch.laengen),
            ] {
                let Some(werte) = werte else { continue };
                for i in (0..zellen.len()).filter(|i| gewaehlt(*i)) {
                    let (takt, schritt) = lage(i);
                    let Some(wert) = werte.am(takt, schritt) else {
                        continue;
                    };
                    let Some(schlag) = schlaege.get_mut(&i) else {
                        // An einer feinen Stelle bleibt alles, und was sich über Takte wiederholt, gilt, wo ein Schlag steht.
                        if matches!(werte, Werte::Alle(_))
                            || matches!(zellen[i], Zelle::Fein(..))
                            || werte.takte() < bereich.anzahl()
                        {
                            continue;
                        }
                        return Err(sagt(format!(
                            "{name} nennt Schritt {} in Takt {}, dort steht aber kein Schlag",
                            schritt + 1,
                            bereich.von + takt
                        )));
                    };
                    match name {
                        "velocity" => schlag.anschlag = wert as i64,
                        "noten" => schlag.ton = wert as i64,
                        _ => {
                            let bleibt = schlag.dauer.is_none()
                                && schlag
                                    .alt
                                    .is_some_and(|n| in_schritten(n, self.schritt) == wert);
                            if !bleibt {
                                let ticks = (wert * self.schritt as f64).round().max(1.0);
                                schlag.dauer = Some(ticks as i64);
                            }
                        }
                    }
                }
            }
            for (i, schlag) in schlaege {
                let mut note = match schlag.alt {
                    Some(alt) => alt.clone(),
                    None => {
                        let mut id = neue_id();
                        while !ids.insert(id.clone()) {
                            id = neue_id();
                        }
                        let start = (i + bereich.anfang()) as i64 * self.schritt;
                        let modus = if spur.einzelschlag { "oneShot" } else { "gate" };
                        json!({"id":id,"trackId":spur.id,"start":{"tick":start,"subTick":0},"duration":{"tick":self.schritt,"subTick":0},
                            "pitch":schlag.ton,"velocity":schlag.anschlag,"releaseVelocity":64,"mode":modus,"ratchet":1,"originalStart":null})
                    }
                };
                if anschlag(&note) != schlag.anschlag {
                    note["velocity"] = json!(schlag.anschlag);
                }
                if tonhoehe(&note) != schlag.ton {
                    note["pitch"] = json!(schlag.ton);
                }
                if let Some(ticks) = schlag.dauer {
                    note["duration"] = json!({"tick":ticks,"subTick":0});
                }
                if schlag.alt != Some(&note) {
                    aenderung.setzen.push(note);
                }
            }
        }
        if feiner.is_empty() {
            Ok(aenderung)
        } else {
            Err(Absage::Feiner(feiner))
        }
    }

    /// Tonhöhe und Länge für einen neuen Schlag: die des nächsten Tons dieser Spur, in diesem Muster oder sonst in einem.
    /// Länger als ein Schritt wird ein neuer Schlag nur, wenn die Zeile ihn hält.
    fn vorbild(&self, muster: &Value, spur: &Spur, schritt: usize) -> (i64, i64) {
        let ziel = schritt as i64 * self.schritt;
        let hier = naechste(muster, spur.id, ziel);
        let anderswo = || self.muster.iter().find_map(|m| naechste(m, spur.id, ziel));
        hier.or_else(anderswo)
            .map_or((spur.grundton, self.schritt), |note| {
                let dauer = tick(note, "duration").clamp(1, self.schritt);
                (tonhoehe(note), dauer)
            })
    }
}

#[cfg(test)]
#[path = "studio_muster_tests.rs"]
pub(crate) mod tests;
