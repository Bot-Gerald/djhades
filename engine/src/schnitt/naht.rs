//! Nähte zwischen den Clips einer Spur: welche ist neutral.
//!
//! Analyse- und Steuerpfad. Reine Rechnung auf Zahlen: kein I/O, keine Datei, nichts im Callback.
//!
//! ## Wozu
//!
//! Wer einen zusammenhängenden Clip teilt — ohne etwas zu verschieben, ohne eine Blende zu wollen —, soll
//! nichts hören. Ohne diese Ableitung bekäme jede Clipkante die 5-ms-Mindesthülle, und an der neuen Naht
//! entstünde ein Pegelloch.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{Clip, SCHLAEGE_JE_TAKT};

/// Wie weit die Quellstelle des rechten Stücks von der Fortsetzung des linken abweichen darf, in
/// Quellsekunden — ein Wert für Fläche und Engine.
///
/// `quelle_start_s` und die Quellspanne stehen auf sechs Stellen: beide Rundungen und die des rechten
/// Stücks zusammen sind höchstens 1,5e-6 s. Ein echter Versatz von einem Sample ist bis 192 kHz größer
/// (5,2 µs) und bleibt als `getrennt` sichtbar.
pub const NAHT_QUELLE_TOL_S: f64 = 2e-6;

/// Das Tempo, wenn der Draht keines liefert (`TEMPO_VORGABE` im Modell).
const TEMPO_VORGABE: f64 = 120.0;
/// Die Grenzen, auf die das Modell das Tempo klemmt (`TEMPO_MIN`, `TEMPO_MAX`).
const TEMPO_MIN: f64 = 20.0;
const TEMPO_MAX: f64 = 300.0;
/// Sechs Nachkommastellen für Takte und Sekunden (`NACHKOMMA`, `NACHKOMMA_S` im Modell).
const STELLEN: f64 = 1e6;

/// Wie die Tonhöhe eines Clips entsteht — das Vokabular der Oberfläche (`tonhoeheModus` im Modell).
/// Eine Absicht, kein Zustand des Klangs: Sie klingt erst, wenn `tonhoeheRendern` sie in eine Datei
/// gebacken hat.
///
/// `Deserialize` steht hier und nicht auf einem Zwilling im Protokoll: Der Typ steht dort, wo die Logik
/// steht, und der Draht leiht ihn sich — wie [`super::Kurve`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TonhoeheModus {
    /// Wie ein Sampler: schneller heisst höher und kürzer. Die Vorgabe.
    #[default]
    Geschwindigkeit,
    /// Die Dauer bleibt, die Tonhöhe wandert allein (Zeitdehner).
    Dauer,
}

/// Was die Oberfläche von einem Clip sagt, soweit es für die Frage zählt, ob seine Naht neutral ist —
/// ungefaltet, so wie das Modell es hält.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beschreibung {
    /// Wo im Quellmaterial das Stück beginnt, in Sekunden — ohne Zeitlage.
    pub quelle_start_s: f64,
    /// Pegel, linear, ohne Polarität.
    pub gain: f32,
    /// Der Tempo-Angleich, wie ihn der Draht schickt; bereinigt wird hier.
    pub dehnung: f64,
    pub polaritaet: bool,
    /// Zeitlage in Millisekunden.
    pub versatz_ms: f64,
    pub tonhoehe_halbtoene: f64,
    pub tonhoehe_modus: TonhoeheModus,
}

/// Ein Stück der Fläche: der Clip, den die Engine rechnet, und — wo die Oberfläche sie schickt — die
/// Beschreibung, aus der sich seine Nähte ableiten. Ohne Beschreibung ist jede Naht des Stücks
/// unbekannt und behält ihre Hülle.
#[derive(Debug, Clone)]
pub struct Stueck {
    pub clip: Clip,
    pub beschreibung: Option<Beschreibung>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nahtklasse {
    /// Zusammenhängende innere Naht: exakt angrenzend, dieselbe Quelle ohne Sprung, gleiche
    /// Behandlung — so entsteht sie beim neutralen Teilen. Keine automatische Hülle.
    Innen,
    /// Lücke, anderer Quellversatz, andere Quelle oder andere Behandlung: jedes Stück behält seine
    /// eigene 5-ms-Hülle.
    Getrennt,
    /// Die Stücke überlappen: Die Überlappung setzt Länge und Kurve.
    Crossfade,
}

/// Was an einer `getrennten` Naht fehlt, in der Reihenfolge der Prüfung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nahtgrund {
    Luecke,
    Quelle,
    Behandlung,
}

/// Die Naht zwischen zwei direkten Nachbarn — dieselben Felder wie im Modell (`naehte` in
/// `ui/js/schnitt-modell.js`), `links` und `rechts` als Index in die Stückliste.
///
/// Im Betrieb liest nur die Kettenbildung `klasse`, `blende`, `links` und `rechts`; die übrigen
/// Felder sind die Messwerte der Ableitung und die Probe der Testvektoren: Sie halten die
/// Zwillingsfunktion Feld für Feld gegen die JS-Referenz, und sie sagen, warum eine Naht getrennt ist.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    dead_code,
    reason = "NAHT: Die Messfelder der Naht sind die Probe der Testvektoren; im Betrieb liest nur die Kettenbildung klasse, blende, links und rechts"
)]
pub struct Naht {
    pub spur: usize,
    pub links: usize,
    pub rechts: usize,
    /// Wo sie liegt: der Beginn des rechten Stücks, in Takten.
    pub takt: f64,
    pub klasse: Nahtklasse,
    pub grund: Option<Nahtgrund>,
    /// Beginn des rechten minus Ende des linken Stücks, in Takten (negativ bei Überlappung).
    pub luecke: f64,
    pub ueberlappung: f64,
    /// Quellstelle des rechten minus Fortsetzung des linken, in Sekunden.
    pub quelle_sprung_s: Option<f64>,
    /// An dieser Naht ist von Hand eine Blende gesetzt: Sie bleibt, was sie ist.
    pub blende: bool,
}

/// Rundet wie `Math.round` in JavaScript: Hälften gehen nach +unendlich. Rust rundet sie von null
/// weg — das unterscheidet sich nur bei negativen Hälften, und genau dort braucht es die Zeile.
fn rund_js(v: f64) -> f64 {
    if v.is_finite() && v < 0.0 && (v - v.trunc()).abs() == 0.5 {
        v.ceil()
    } else {
        v.round()
    }
}

/// Auf die Speichergenauigkeit des Modells: sechs Nachkommastellen (`rund`, `rundS`).
fn rund(x: f64) -> f64 {
    rund_js(x * STELLEN) / STELLEN
}

/// Das Tempo, wie das Modell es klemmt (`tempoSauber`): Unbrauchbares ist die Vorgabe, sonst auf
/// 20 bis 300 geklemmt und gerundet.
fn tempo_sauber(tempo: f64) -> f64 {
    if !tempo.is_finite() || tempo <= 0.0 {
        TEMPO_VORGABE
    } else {
        rund(tempo.clamp(TEMPO_MIN, TEMPO_MAX))
    }
}

/// Wie viele Quellsekunden dieser Clip verbraucht (`clipQuelleSpanneS`): Ohne Dehnung ist eine
/// Quellsekunde eine Flächensekunde; mit Dehnung ist sie `dehnung` Flächensekunden, der Clip
/// verbraucht also entsprechend weniger Quelle.
fn quelle_spanne_s(laenge_takte: f64, tempo: f64, dehnung: f64) -> f64 {
    let sek_je_takt = (60.0 / tempo_sauber(tempo)) * SCHLAEGE_JE_TAKT;
    let laenge = if laenge_takte.is_finite() {
        laenge_takte
    } else {
        0.0
    };
    rund(laenge * sek_je_takt / dehnung)
}

/// Ob zwei Stücke gleich behandelt sind — dieselben fünf Fragen wie `behandlungAnders` im Modell, in
/// derselben Reihenfolge. Ein `NaN` ist nie gleich: Im Zweifel ist die Naht getrennt.
fn behandlung_gleich(a: &Beschreibung, b: &Beschreibung) -> bool {
    a.gain == b.gain
        && crate::schnitt_warp::dehnung_sauber(a.dehnung)
            == crate::schnitt_warp::dehnung_sauber(b.dehnung)
        && a.polaritaet == b.polaritaet
        && a.versatz_ms == b.versatz_ms
        && a.tonhoehe_halbtoene == b.tonhoehe_halbtoene
        && a.tonhoehe_modus == b.tonhoehe_modus
}

/// Die Naht zwischen zwei direkten Nachbarn einer Spur (`a` beginnt nicht nach `b`) — ein Satz für
/// Satz übertragener `nahtZwischen`. `None`, wenn eines der beiden Stücke seine Beschreibung nicht
/// geschickt hat: Dann ist die Naht unbekannt, nicht neutral.
fn naht_zwischen(tempo: f64, a: &Stueck, b: &Stueck, index: (usize, usize)) -> Option<Naht> {
    naht_zwischen_mit_lage(tempo, a, b, index, None)
}

fn naht_zwischen_mit_lage(
    tempo: f64,
    a: &Stueck,
    b: &Stueck,
    index: (usize, usize),
    exakte_kante: Option<(crate::projekt::MusicalTime, crate::projekt::MusicalTime)>,
) -> Option<Naht> {
    let (beschr_a, beschr_b) = (a.beschreibung.as_ref()?, b.beschreibung.as_ref()?);
    let (ca, cb) = (&a.clip, &b.clip);
    let (luecke, ueberlappung) = if let Some((ende, start)) = exakte_kante {
        let units = crate::projekt::planung::subtick_einheiten;
        let delta = (units(start) - units(ende)) as f64
            / ((1u64 << 32) as f64 * f64::from(crate::projekt::zeit::PPQ) * 4.0);
        (delta, (-delta).max(0.0))
    } else {
        let ende_a = rund(ca.start_takt + ca.laenge_takte);
        (
            rund(cb.start_takt - ende_a),
            rund(ende_a - cb.start_takt).max(0.0),
        )
    };
    let mut naht = Naht {
        spur: ca.spur,
        links: index.0,
        rechts: index.1,
        takt: cb.start_takt,
        klasse: Nahtklasse::Getrennt,
        grund: None,
        luecke,
        ueberlappung,
        quelle_sprung_s: None,
        blende: false,
    };
    if ueberlappung > 0.0 {
        // Die Überlappung gewinnt, die gesetzten Blenden ruhen.
        naht.klasse = Nahtklasse::Crossfade;
        return Some(naht);
    }
    naht.blende = ca.ausblend_takte > 0.0 || cb.einblend_takte > 0.0;
    if luecke != 0.0 {
        naht.grund = Some(Nahtgrund::Luecke);
        return Some(naht);
    }
    if ca.pfad != cb.pfad {
        naht.grund = Some(Nahtgrund::Quelle);
        return Some(naht);
    }
    let dehnung_a = crate::schnitt_warp::dehnung_sauber(beschr_a.dehnung);
    let fortsetzung = ca.lokaler_warp.as_ref().map_or_else(
        || beschr_a.quelle_start_s + quelle_spanne_s(ca.laenge_takte, tempo, dehnung_a),
        |map| {
            map.quellzeit(
                map.ausgabezeit(beschr_a.quelle_start_s)
                    + ca.laenge_takte * 240.0 / tempo_sauber(tempo),
            )
        },
    );
    let sprung = beschr_b.quelle_start_s - fortsetzung;
    naht.quelle_sprung_s = Some(rund_js(sprung * 1e9) / 1e9);
    // Ein `NaN` im Sprung gilt als Sprung, nicht als Fortsetzung (`NaN > x` wäre falsch).
    if sprung.is_nan() || sprung.abs() > NAHT_QUELLE_TOL_S {
        naht.grund = Some(Nahtgrund::Quelle);
        return Some(naht);
    }
    if ca.lokaler_warp != cb.lokaler_warp || !behandlung_gleich(beschr_a, beschr_b) {
        naht.grund = Some(Nahtgrund::Behandlung);
        return Some(naht);
    }
    naht.klasse = Nahtklasse::Innen;
    Some(naht)
}

/// Alle Nähte der Fläche: je Spur die direkten Nachbarn in der Reihenfolge ihres Beginns — dieselbe
/// Nachbarschaft wie `reihe.windows(2)` in `wirksame_fades`, damit Fläche und Engine über dieselben
/// Paare reden. Gleich beginnende Stücke ordnet die Eingabereihenfolge. Paare, bei denen ein Stück
/// keine Beschreibung hat, fehlen in der Liste: Ihre Naht ist unbekannt.
pub fn naehte(stuecke: &[Stueck], tempo: f64) -> Vec<Naht> {
    naehte_mit_lage(stuecke, tempo, None)
}

fn naehte_mit_lage(
    stuecke: &[Stueck],
    tempo: f64,
    lagen: Option<&[(crate::projekt::MusicalTime, crate::projekt::MusicalTime)]>,
) -> Vec<Naht> {
    let mut je_spur: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, s) in stuecke.iter().enumerate() {
        je_spur.entry(s.clip.spur).or_default().push(i);
    }
    let mut liste = Vec::new();
    for (_, mut reihe) in je_spur {
        reihe.sort_by(|&x, &y| {
            let lage = lagen.map_or_else(
                || {
                    stuecke[x]
                        .clip
                        .start_takt
                        .total_cmp(&stuecke[y].clip.start_takt)
                },
                |p| p[x].0.cmp(&p[y].0),
            );
            lage.then(x.cmp(&y))
        });
        for paar in reihe.windows(2) {
            let naht = if let Some(lagen) = lagen {
                naht_zwischen_mit_lage(
                    tempo,
                    &stuecke[paar[0]],
                    &stuecke[paar[1]],
                    (paar[0], paar[1]),
                    Some((lagen[paar[0]].1, lagen[paar[1]].0)),
                )
            } else {
                naht_zwischen(
                    tempo,
                    &stuecke[paar[0]],
                    &stuecke[paar[1]],
                    (paar[0], paar[1]),
                )
            };
            if let Some(naht) = naht {
                liste.push(naht);
            }
        }
    }
    liste
}

/// Legt jede Kette neutraler Nähte zu einem einzigen Clip zusammen und gibt die Clipliste zurück,
/// die die Engine mischt (siehe die Moduldoku).
///
/// * Ohne Beschreibung ändert sich nichts: Hat kein Stück eine, kommen die Clips unverändert und in
///   derselben Reihenfolge zurück.
/// * Die Reihenfolge der Eingabe bleibt: Eine Kette steht an der Stelle ihres ersten Stücks, die
///   übrigen Stücke entfallen; alle anderen Clips behalten ihren Platz (die Summierreihenfolge der
///   Mischer ist verabredet, `schnitt_spieler`).
pub fn lege_ketten_zusammen(stuecke: Vec<Stueck>, tempo: f64) -> Vec<Clip> {
    lege_ketten_mit_lage(stuecke, tempo, None)
}

/// Kanonische Originalgrenzen vor Instanzbeschnitt, ohne Rundung der alten Sicht.
pub(super) fn lege_kanonische_ketten_zusammen(
    stuecke: Vec<Stueck>,
    tempo: f64,
    lagen: &[(crate::projekt::MusicalTime, crate::projekt::MusicalTime)],
) -> Result<Vec<Clip>, String> {
    if stuecke.len() != lagen.len()
        || lagen
            .iter()
            .any(|(s, e)| !s.valid() || !e.valid() || s >= e)
    {
        return Err("Kanonische Nahtlage ist unvollständig oder ungültig".into());
    }
    Ok(lege_ketten_mit_lage(stuecke, tempo, Some(lagen)))
}

fn lege_ketten_mit_lage(
    stuecke: Vec<Stueck>,
    tempo: f64,
    lagen: Option<&[(crate::projekt::MusicalTime, crate::projekt::MusicalTime)]>,
) -> Vec<Clip> {
    if stuecke.iter().all(|s| s.beschreibung.is_none()) {
        return stuecke.into_iter().map(|s| s.clip).collect();
    }
    let n = stuecke.len();
    let mut nachfolger: Vec<Option<usize>> = vec![None; n];
    let mut hat_vorgaenger = vec![false; n];
    let nahtliste = if lagen.is_some() {
        naehte_mit_lage(&stuecke, tempo, lagen)
    } else {
        naehte(&stuecke, tempo)
    };
    for naht in nahtliste {
        if naht.klasse == Nahtklasse::Innen && !naht.blende {
            nachfolger[naht.links] = Some(naht.rechts);
            hat_vorgaenger[naht.rechts] = true;
        }
    }
    let mut clips = Vec::with_capacity(n);
    for i in 0..n {
        if hat_vorgaenger[i] {
            continue;
        }
        let mut kette = stuecke[i].clip.clone();
        let mut letztes = i;
        while let Some(naechstes) = nachfolger[letztes] {
            letztes = naechstes;
        }
        if letztes != i {
            let ende = &stuecke[letztes].clip;
            kette.laenge_takte = (ende.start_takt + ende.laenge_takte) - kette.start_takt;
            kette.ausblend_takte = ende.ausblend_takte;
            kette.ausblend_kurve = ende.ausblend_kurve;
        }
        clips.push(kette);
    }
    clips
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn kanonische_naht_erhaelt_halbe_dezimalstelle_und_echte_subtickluecken() {
        let a = Stueck {
            clip: Clip {
                pfad: "neutral.wav".into(),
                start_takt: 5500.0 / 3840.0,
                laenge_takte: 350.0 / 3840.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,
                lokaler_warp: None,
            },
            beschreibung: Some(Beschreibung {
                quelle_start_s: 0.0,
                gain: 1.0,
                dehnung: 1.0,
                polaritaet: false,
                versatz_ms: 0.0,
                tonhoehe_halbtoene: 0.0,
                tonhoehe_modus: TonhoeheModus::Geschwindigkeit,
            }),
        };
        let mut b = a.clone();
        b.clip.start_takt = 5850.0 / 3840.0;
        b.clip.quelle_start_s = 350.0 / 960.0 * 0.5;
        b.beschreibung.as_mut().unwrap().quelle_start_s = b.clip.quelle_start_s;
        let t = crate::projekt::MusicalTime::ticks;
        let lagen = [(t(5500), t(5850)), (t(5850), t(6200))];
        let clips =
            lege_kanonische_ketten_zusammen(vec![a.clone(), b.clone()], 120.0, &lagen).unwrap();
        assert_eq!(
            clips.len(),
            1,
            "eine echte Tickkante darf nicht zur künstlichen Überlappung werden"
        );
        assert_eq!(clips[0].quelle_start_s, 0.0);
        for start in [
            crate::projekt::MusicalTime {
                tick: 5850,
                sub_tick: 1,
            },
            crate::projekt::MusicalTime {
                tick: 5849,
                sub_tick: u32::MAX,
            },
        ] {
            let getrennt = [(t(5500), t(5850)), (start, t(6200))];
            assert_eq!(
                lege_kanonische_ketten_zusammen(vec![a.clone(), b.clone()], 120.0, &getrennt)
                    .unwrap()
                    .len(),
                2,
                "eine echte Lücke oder Überlappung von einem Subtick bleibt getrennt"
            );
        }
        assert!(lege_kanonische_ketten_zusammen(vec![a, b], 120.0, &[]).is_err());
    }

    /// Die Testvektoren des Nahtvertrags: 16 Fälle, jede Klasse und jeder Grund, von Hand gesetzt
    /// und gegen die JS-Referenz geprüft. Sie liegen im Repository und gehen mit dem Test zusammen in
    /// die Datei — ein Vektor, der sich ändert, ändert diesen Test.
    const VEKTOREN: &str = include_str!("../../../proben/vertraege/naht.json");

    fn zahl(v: &serde_json::Value, feld: &str) -> f64 {
        v[feld]
            .as_f64()
            .unwrap_or_else(|| panic!("Feld {feld} fehlt oder ist keine Zahl: {v}"))
    }

    /// Ein Stück aus einem Vektorclip — so, wie die Oberfläche es beschreibt.
    fn stueck_aus_vektor(c: &serde_json::Value) -> Stueck {
        let gain = zahl(c, "gain") as f32;
        let dehnung = zahl(c, "dehnung");
        let quelle_start_s = zahl(c, "quelleStartS");
        Stueck {
            clip: Clip {
                pfad: PathBuf::from(c["pfad"].as_str().expect("pfad")),
                start_takt: zahl(c, "startTakt"),
                laenge_takte: zahl(c, "laengeTakte"),
                quelle_start_s,
                gain,
                spur: zahl(c, "spur") as usize,
                einblend_takte: zahl(c, "einblendTakte"),
                ausblend_takte: zahl(c, "ausblendTakte"),
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung,

                lokaler_warp: None,
            },
            beschreibung: Some(Beschreibung {
                quelle_start_s,
                gain,
                dehnung,
                polaritaet: c["polaritaet"].as_bool().expect("polaritaet"),
                versatz_ms: zahl(c, "versatzMs"),
                tonhoehe_halbtoene: zahl(c, "tonhoeheHalbtoene"),
                tonhoehe_modus: match c["tonhoeheModus"].as_str().expect("tonhoeheModus") {
                    "dauer" => TonhoeheModus::Dauer,
                    "geschwindigkeit" => TonhoeheModus::Geschwindigkeit,
                    anderes => panic!("unbekannter Modus {anderes}"),
                },
            }),
        }
    }

    fn klasse_aus(text: &str) -> Nahtklasse {
        match text {
            "innen" => Nahtklasse::Innen,
            "getrennt" => Nahtklasse::Getrennt,
            "crossfade" => Nahtklasse::Crossfade,
            anderes => panic!("unbekannte Klasse {anderes}"),
        }
    }

    fn grund_aus(wert: &serde_json::Value) -> Option<Nahtgrund> {
        wert.as_str().map(|g| match g {
            "luecke" => Nahtgrund::Luecke,
            "quelle" => Nahtgrund::Quelle,
            "behandlung" => Nahtgrund::Behandlung,
            anderes => panic!("unbekannter Grund {anderes}"),
        })
    }

    /// Die Zwillingsfunktion leitet aus den Clips der 16 Vektoren dieselben Nähte ab wie die
    /// JS-Referenz: Klasse, Grund, Lücke, Überlappung, Quellsprung und Blende — auch dort, wo die Clips
    /// in vertauschter Reihenfolge stehen und wo zwei Spuren zugleich liegen.
    ///
    /// Kontrolle im Aufbau: Der Test zählt, welche Klassen und Gründe er gesehen hat — er hat jede
    /// Klasse (innen, getrennt, crossfade) und jeden Grund (Lücke, Quelle, Behandlung) mindestens
    /// einmal bestätigt; ein Vektorsatz, der nur `innen` enthielte, bewiese nichts.
    #[test]
    fn die_16_vektoren_ergeben_in_rust_dieselben_naehte_wie_im_modell() {
        let wurzel: serde_json::Value = serde_json::from_str(VEKTOREN).expect("Vektordatei");
        let faelle = wurzel["faelle"].as_array().expect("faelle");
        assert_eq!(faelle.len(), 16, "der Vertrag hat 16 Vektoren");
        assert!(
            (zahl(&wurzel, "quelleTolS") - NAHT_QUELLE_TOL_S).abs() < 1e-15,
            "die Toleranz der Vektoren ist die der Engine"
        );
        let (mut klassen, mut gruende) = (
            std::collections::HashSet::new(),
            std::collections::HashSet::new(),
        );
        for fall in faelle {
            let name = fall["name"].as_str().unwrap_or("?");
            let clips = fall["clips"].as_array().expect("clips");
            let stuecke: Vec<Stueck> = clips.iter().map(stueck_aus_vektor).collect();
            let index_von = |id: &str| -> usize {
                clips
                    .iter()
                    .position(|c| c["id"].as_str() == Some(id))
                    .unwrap_or_else(|| panic!("{name}: Clip {id} fehlt"))
            };
            let ist = naehte(&stuecke, zahl(fall, "tempo"));
            let soll = fall["naehte"].as_array().expect("naehte");
            assert_eq!(ist.len(), soll.len(), "{name}: Zahl der Nähte");
            for (naht, erwartet) in ist.iter().zip(soll) {
                assert_eq!(naht.spur, zahl(erwartet, "spur") as usize, "{name}: Spur");
                assert_eq!(
                    naht.links,
                    index_von(erwartet["links"].as_str().unwrap()),
                    "{name}: links"
                );
                assert_eq!(
                    naht.rechts,
                    index_von(erwartet["rechts"].as_str().unwrap()),
                    "{name}: rechts"
                );
                assert!(
                    (naht.takt - zahl(erwartet, "takt")).abs() < 1e-9,
                    "{name}: Takt"
                );
                assert_eq!(
                    naht.klasse,
                    klasse_aus(erwartet["klasse"].as_str().unwrap()),
                    "{name}: Klasse"
                );
                assert_eq!(naht.grund, grund_aus(&erwartet["grund"]), "{name}: Grund");
                assert!(
                    (naht.luecke - zahl(erwartet, "luecke")).abs() < 1e-9,
                    "{name}: Lücke {} statt {}",
                    naht.luecke,
                    zahl(erwartet, "luecke")
                );
                assert!(
                    (naht.ueberlappung - zahl(erwartet, "ueberlappung")).abs() < 1e-9,
                    "{name}: Überlappung"
                );
                match (naht.quelle_sprung_s, erwartet["quelleSprungS"].as_f64()) {
                    (None, None) => {}
                    (Some(ist), Some(soll)) => assert!(
                        (ist - soll).abs() < 1e-9,
                        "{name}: Quellsprung {ist} statt {soll}"
                    ),
                    (ist, soll) => panic!("{name}: Quellsprung {ist:?} statt {soll:?}"),
                }
                assert_eq!(
                    naht.blende,
                    erwartet["blende"].as_bool().unwrap(),
                    "{name}: Blende"
                );
                klassen.insert(format!("{:?}", naht.klasse));
                if let Some(g) = naht.grund {
                    gruende.insert(format!("{g:?}"));
                }
            }
        }
        assert_eq!(klassen.len(), 3, "gesehene Klassen: {klassen:?}");
        assert_eq!(gruende.len(), 3, "gesehene Gründe: {gruende:?}");
    }

    /// Eine Beschreibung mit den Vorgaben — für die kleinen Fälle unten.
    fn beschreibung() -> Beschreibung {
        Beschreibung {
            quelle_start_s: 0.0,
            gain: 1.0,
            dehnung: 1.0,
            polaritaet: false,
            versatz_ms: 0.0,
            tonhoehe_halbtoene: 0.0,
            tonhoehe_modus: TonhoeheModus::Geschwindigkeit,
        }
    }

    /// Ein Stück bei Tempo 120 (zwei Sekunden je Takt): `start` und `laenge` in Takten, die Quelle
    /// beginnt bei `quelle_s`.
    fn stueck(pfad: &str, spur: usize, start: f64, laenge: f64, quelle_s: f64) -> Stueck {
        Stueck {
            clip: Clip {
                pfad: PathBuf::from(pfad),
                start_takt: start,
                laenge_takte: laenge,
                quelle_start_s: quelle_s,
                gain: 1.0,
                spur,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            },
            beschreibung: Some(Beschreibung {
                quelle_start_s: quelle_s,
                ..beschreibung()
            }),
        }
    }

    /// Ohne Beschreibung ändert sich nichts — kein Bit, keine Reihenfolge: Das ist die Zusicherung
    /// „wirkungslos, bis die Fläche es einschaltet". Auch ein einzelnes Stück ohne Beschreibung neben
    /// beschriebenen lässt seine Naht unbekannt.
    #[test]
    fn ohne_beschreibung_kommen_die_clips_unveraendert_und_in_derselben_reihenfolge_zurueck() {
        let mut a = stueck("q.wav", 0, 0.0, 1.0, 0.0);
        let mut b = stueck("q.wav", 0, 1.0, 1.0, 2.0);
        a.beschreibung = None;
        b.beschreibung = None;
        let eingang = vec![b.clone(), a.clone()];
        let ausgang = lege_ketten_zusammen(eingang.clone(), 120.0);
        assert_eq!(ausgang.len(), 2);
        for (soll, ist) in eingang.iter().zip(&ausgang) {
            assert_eq!(format!("{:?}", soll.clip), format!("{ist:?}"));
        }
        // Kontrolle: Mit Beschreibung wären dieselben beiden Stücke eine Kette.
        let mut a2 = a;
        let mut b2 = b;
        a2.beschreibung = Some(beschreibung());
        b2.beschreibung = Some(Beschreibung {
            quelle_start_s: 2.0,
            ..beschreibung()
        });
        assert_eq!(
            lege_ketten_zusammen(vec![a2.clone(), b2.clone()], 120.0).len(),
            1
        );
        // Und nur einer beschreibt: unbekannt, keine Kette.
        b2.beschreibung = None;
        assert_eq!(lege_ketten_zusammen(vec![a2, b2], 120.0).len(), 2);
    }

    /// Eine Kette wird ein Clip, zwei und drei Stücke, in beliebiger Eingabereihenfolge; alles andere
    /// behält Platz und Reihenfolge: Die Kette steht an der Stelle ihres ersten Stücks.
    #[test]
    fn eine_kette_wird_ein_clip_und_die_uebrigen_behalten_ihren_platz() {
        // Spur 0: drei Stücke einer Quelle, exakt angrenzend (Tempo 120: ein Takt = 2 s).
        // Spur 1: ein fremder Clip dazwischen in der Eingabe.
        let drei = [
            stueck("q.wav", 0, 1.0, 0.5, 2.0),
            stueck("q.wav", 0, 1.5, 0.25, 3.0),
            stueck("q.wav", 0, 1.75, 1.25, 3.5),
        ];
        let fremd = stueck("andere.wav", 1, 0.0, 4.0, 0.0);
        let eingang = vec![
            drei[2].clone(),
            fremd.clone(),
            drei[0].clone(),
            drei[1].clone(),
        ];
        let ausgang = lege_ketten_zusammen(eingang, 120.0);
        assert_eq!(
            ausgang.len(),
            2,
            "die Kette ist ein Clip, der fremde bleibt"
        );
        // Die Kette steht an der Stelle ihres ersten Stücks in der Eingabe (Index 2 → Platz 1).
        assert_eq!(ausgang[0].pfad, PathBuf::from("andere.wav"));
        let kette = &ausgang[1];
        assert_eq!(kette.pfad, PathBuf::from("q.wav"));
        assert_eq!(kette.start_takt, 1.0);
        assert!(
            (kette.laenge_takte - 2.0).abs() < 1e-12,
            "Länge {} statt 2 Takten",
            kette.laenge_takte
        );
        assert_eq!(kette.quelle_start_s, 2.0, "die Quelle des ersten Stücks");
    }

    /// Eine Kette trägt die Außenkanten: Einblende (und Kurve) des ersten, Ausblende (und Kurve) des
    /// letzten Stücks — und nur sie.
    #[test]
    fn eine_kette_traegt_die_aussenkanten_ihrer_stuecke() {
        let mut a = stueck("q.wav", 0, 0.0, 1.0, 0.0);
        let mut b = stueck("q.wav", 0, 1.0, 1.0, 2.0);
        a.clip.einblend_takte = 0.25;
        a.clip.einblend_kurve = Some(super::super::Kurve::SKurve);
        b.clip.ausblend_takte = 0.5;
        b.clip.ausblend_kurve = Some(super::super::Kurve::EqualPower);
        let aus = lege_ketten_zusammen(vec![a, b], 120.0);
        assert_eq!(aus.len(), 1);
        assert_eq!(aus[0].einblend_takte, 0.25);
        assert_eq!(aus[0].einblend_kurve, Some(super::super::Kurve::SKurve));
        assert_eq!(aus[0].ausblend_takte, 0.5);
        assert_eq!(aus[0].ausblend_kurve, Some(super::super::Kurve::EqualPower));
    }

    /// Die Kontrollen ohne neutrale Naht: Jede einzelne Abweichung hält die Stücke auseinander —
    /// echt getrennte Quellen, ein absichtlicher Fade, eine andere Tonhöhe, ein anderer Pegel, eine
    /// andere Polarität, eine andere Zeitlage, ein Quellversatz von einem Sample, eine Lücke und eine
    /// Überlappung. Und der Kontrollfall: ohne jede Abweichung ist es eine Kette — sonst bewiese keine
    /// der Kontrollen etwas.
    #[test]
    fn jede_abweichung_haelt_die_stuecke_auseinander_und_nur_die_kontrolle_wird_eine_kette() {
        // (Name, Änderung am rechten Stück) — jedes Mal ein frisches Paar, das ohne Änderung neutral ist.
        type Aenderung = fn(&mut Stueck);
        let faelle: [(&str, Aenderung); 11] = [
            ("Kontrolle", |_| {}),
            ("andere Quelle", |s| {
                s.clip.pfad = PathBuf::from("anders.wav")
            }),
            ("gesetzte Einblende", |s| s.clip.einblend_takte = 0.1),
            ("andere Tonhöhe", |s| {
                s.beschreibung.as_mut().unwrap().tonhoehe_halbtoene = 1.0;
            }),
            ("anderer Tonhöhenmodus", |s| {
                s.beschreibung.as_mut().unwrap().tonhoehe_modus = TonhoeheModus::Dauer;
            }),
            ("anderer Pegel", |s| {
                s.beschreibung.as_mut().unwrap().gain = 0.5
            }),
            ("andere Polarität", |s| {
                s.beschreibung.as_mut().unwrap().polaritaet = true;
            }),
            ("andere Zeitlage", |s| {
                s.beschreibung.as_mut().unwrap().versatz_ms = 3.0;
            }),
            ("Quellversatz um ein Sample", |s| {
                let b = s.beschreibung.as_mut().unwrap();
                b.quelle_start_s += 1.0 / 48_000.0;
                s.clip.quelle_start_s = b.quelle_start_s;
            }),
            ("Lücke", |s| s.clip.start_takt += 0.001),
            ("Überlappung", |s| s.clip.start_takt -= 0.01),
        ];
        let mut ketten = Vec::new();
        for (name, aendere) in faelle {
            let a = stueck("q.wav", 0, 0.0, 1.0, 0.0);
            let mut b = stueck("q.wav", 0, 1.0, 1.0, 2.0);
            aendere(&mut b);
            let n = lege_ketten_zusammen(vec![a, b], 120.0).len();
            if n == 1 {
                ketten.push(name);
            }
        }
        assert_eq!(
            ketten,
            vec!["Kontrolle"],
            "nur der Kontrollfall ohne Abweichung wird eine Kette"
        );
    }

    /// Ein absichtlicher Fade an der Naht — Ausblende links oder Einblende rechts — hält die Kette
    /// auseinander; ein Fade an einer Außenkante nicht.
    #[test]
    fn eine_blende_an_der_naht_haelt_auseinander_eine_an_der_aussenkante_nicht() {
        let mut a = stueck("q.wav", 0, 0.0, 1.0, 0.0);
        let b = stueck("q.wav", 0, 1.0, 1.0, 2.0);
        a.clip.ausblend_takte = 0.2;
        assert_eq!(lege_ketten_zusammen(vec![a, b.clone()], 120.0).len(), 2);
        let mut a2 = stueck("q.wav", 0, 0.0, 1.0, 0.0);
        a2.clip.einblend_takte = 0.2; // linke Außenkante
        let mut b2 = b;
        b2.clip.ausblend_takte = 0.2; // rechte Außenkante
        assert_eq!(lege_ketten_zusammen(vec![a2, b2], 120.0).len(), 1);
    }

    /// Mit Tempo-Angleich läuft die Quelle gedehnt durch: Die Fortsetzung des linken Stücks ist
    /// seine Länge in Quellsekunden geteilt durch die Dehnung — wer die Dehnung vergäße, sähe einen
    /// Sprung und trennte die Naht.
    #[test]
    fn mit_tempo_angleich_laeuft_die_quelle_gedehnt_durch() {
        let mut a = stueck("w.wav", 0, 0.0, 3.3, 0.25);
        let mut b = stueck("w.wav", 0, 3.3, 4.7, 6.637099);
        for s in [&mut a, &mut b] {
            s.clip.dehnung = 1.033333;
            s.beschreibung.as_mut().unwrap().dehnung = 1.033333;
        }
        assert_eq!(
            lege_ketten_zusammen(vec![a.clone(), b.clone()], 120.0).len(),
            1,
            "gedehnt ist die Quelle ohne Sprung durchgelaufen"
        );
        // Kontrolle: Ohne die Dehnung in der Rechnung läge der Sprung bei 0,2 s.
        for s in [&mut a, &mut b] {
            s.beschreibung.as_mut().unwrap().dehnung = 1.0;
            s.clip.dehnung = 1.0;
        }
        assert_eq!(
            lege_ketten_zusammen(vec![a, b], 120.0).len(),
            2,
            "ungedehnt gerechnet ist es ein Quellsprung"
        );
    }

    /// Die Rundung des Modells: Hälften gehen nach +unendlich wie in JavaScript, sechs Stellen.
    #[test]
    fn die_rundung_ist_die_des_modells() {
        assert_eq!(rund_js(2.5), 3.0);
        assert_eq!(rund_js(-2.5), -2.0, "JS: Math.round(-2.5) ist -2");
        assert_eq!(rund_js(-2.6), -3.0);
        assert_eq!(
            rund(6.249_99),
            6.249_99,
            "eine sechsstellige Zahl bleibt, wie sie ist"
        );
        assert_eq!(
            rund(1.000_000_4),
            1.0,
            "unter einer halben Stelle fällt die Zahl herunter"
        );
        assert_eq!(tempo_sauber(f64::NAN), 120.0);
        assert_eq!(tempo_sauber(10.0), 20.0);
        assert_eq!(tempo_sauber(1_000.0), 300.0);
        assert_eq!(tempo_sauber(133.5), 133.5);
    }
}
