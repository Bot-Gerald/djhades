//! Was Seite und Fenster einander sagen, und was sich am Fenster ohne ein Betriebssystem rechnen lässt.
//!
//! Unter Windows (`fenster.rs`) und auf dem Mac (`fenster_mac.rs`) liegt dieselbe Oberfläche im Fenster, also gelten dieselben Worte
//! und dieselben Grenzen. Hier steht nur Rechnung: Die Proben dazu laufen auf jedem Rechner.

use std::time::{Duration, Instant};

#[cfg(any(target_os = "macos", test))]
use crate::einstellungen::Fensterplatz;

// ── Farbe ───────────────────────────────────────────────────────────────────────────────────────────────────────────

/// `--grund` aus `ui/css/index.css` als 0xRRGGBB.
const GRUND_DUNKEL: u32 = 0x141413;
const GRUND_HELL: u32 = 0xcfcdc7;
/// `--platte` und `--schrift` ebenso: die Kopfzeile, an die der Fensterrahmen von Windows anschliesst.
#[cfg(windows)]
const RAHMEN_DUNKEL: (u32, u32) = (0x1c1c1a, 0xdedad0);
#[cfg(windows)]
const RAHMEN_HELL: (u32, u32) = (0xdcdad3, 0x23221f);

pub const fn grund(hell: bool) -> u32 {
    if hell { GRUND_HELL } else { GRUND_DUNKEL }
}

/// Fläche und Schrift des Fensterrahmens.
#[cfg(windows)]
pub const fn rahmen(hell: bool) -> (u32, u32) {
    if hell { RAHMEN_HELL } else { RAHMEN_DUNKEL }
}

/// Das Thema aus einer Nachricht der Seite; `None`, wenn sie von etwas anderem spricht.
pub fn hell_aus(json: &str) -> Option<bool> {
    let nachricht: serde_json::Value = serde_json::from_str(json).ok()?;
    if nachricht["type"] != "hadesThema" {
        return None;
    }
    nachricht["hell"].as_bool()
}

// ── Einwurf ─────────────────────────────────────────────────────────────────────────────────────────────────────────

/// Die Nummer des Wurfs; `None`, wenn die Seite von etwas anderem spricht.
pub fn nummer_aus(json: &str) -> Option<u64> {
    let nachricht: serde_json::Value = serde_json::from_str(json).ok()?;
    if nachricht["type"] != "hadesEinwurf" {
        return None;
    }
    nachricht["nr"].as_u64()
}

pub fn antwort(nr: u64, pfade: &[Option<String>]) -> String {
    serde_json::json!({ "type": "hadesEinwurf", "nr": nr, "pfade": pfade }).to_string()
}

/// Findet zu jedem Namen seinen Ort, in der Reihenfolge der Namen. Zwei gleich benannte Dateien aus zwei Ordnern bekommen jede ihren
/// eigenen; ein Name ohne Ort bleibt leer und hält die anderen nicht auf.
#[cfg(any(target_os = "macos", test))]
pub fn orte_zu(namen: &[String], mut orte: Vec<(String, String)>) -> Vec<Option<String>> {
    namen
        .iter()
        .map(|name| {
            let i = orte.iter().position(|(n, _)| n == name)?;
            Some(orte.remove(i).1)
        })
        .collect()
}

/// Wo eine Datei liegt, erfährt nur unsere Oberfläche. `adresse` endet auf `/`, also vergleicht der Anfang auch den Port ganz.
pub fn eigene_seite(quelle: &str, adresse: &str) -> bool {
    !adresse.is_empty() && quelle.starts_with(adresse)
}

// ── Kopie eines Exports ─────────────────────────────────────────────────────────────────────────────────────────────

/// Der Pfad des Originals aus der Adresse einer Exportkopie (`/exporte/datei?pfad=…`).
pub fn quellpfad(uri: &str) -> Option<String> {
    let pfad = uri
        .split_once('?')?
        .1
        .split('&')
        .find_map(|teil| teil.strip_prefix("pfad="))?;
    let mut bytes = Vec::new();
    let mut i = 0;
    while i < pfad.len() {
        let (byte, weiter) = match pfad.as_bytes()[i] {
            b'%' => (u8::from_str_radix(pfad.get(i + 1..i + 3)?, 16).ok()?, 3),
            // So schreibt `URLSearchParams` ein Leerzeichen; ein echtes Plus kommt als `%2B`.
            b'+' => (b' ', 1),
            zeichen => (zeichen, 1),
        };
        bytes.push(byte);
        i += weiter;
    }
    String::from_utf8(bytes).ok()
}

/// Die Quittung, auf die `ui/js/export-fenster.js` wartet: `phase` ist `gespeichert`, `abgebrochen` oder `fehler`.
pub fn kopie_meldung(uri: &str, phase: &str, bytes: u64, grund: &str) -> String {
    serde_json::json!({
        "type":"hadesExportKopie", "uri":uri, "phase":phase, "bytes":bytes, "grund":grund,
    })
    .to_string()
}

/// Warum eine Kopie nicht über ihr Original geschrieben wird.
pub const KOPIE_IST_ORIGINAL: &str = "Die Kopie braucht einen anderen Pfad als das Original.";

// ── Eine tote Seite ─────────────────────────────────────────────────────────────────────────────────────────────────

/// So oft lädt sich eine Seite nach einem toten Prozess je [`NEULADEN_FRIST`] selbst neu.
const NEULADEN_HOECHSTENS: usize = 3;
const NEULADEN_FRIST: Duration = Duration::from_secs(60);

/// Wann sich die Seite eines Fensters zuletzt selbst neu geladen hat.
#[derive(Clone, Copy, Debug, Default)]
pub struct Neuladungen([Option<Instant>; NEULADEN_HOECHSTENS]);

impl Neuladungen {
    /// Darf jetzt noch einmal neu geladen werden? Ein Ja zählt gleich mit. Ohne diese Grenze lüde eine Seite, die
    /// beim Laden stirbt, im Sekundentakt neu und nähme dem Audio-Thread die Rechenzeit.
    pub fn erlaubt(&mut self, jetzt: Instant) -> bool {
        let frei = self
            .0
            .iter_mut()
            .find(|z| z.is_none_or(|z| jetzt.saturating_duration_since(z) >= NEULADEN_FRIST));
        let Some(platz) = frei else {
            return false;
        };
        *platz = Some(jetzt);
        true
    }
}

// ── Zoom auf dem Mac ────────────────────────────────────────────────────────────────────────────────────────────────

/// Die Stufen des Seitenzooms in einem Browser von 50 bis 200 Prozent. `ui/js/pult-lupe.js` erkennt genau solche.
#[cfg(any(target_os = "macos", test))]
const ZOOMSTUFEN: [f64; 11] = [
    0.5,
    2.0 / 3.0,
    0.75,
    0.8,
    0.9,
    1.0,
    1.1,
    1.25,
    1.5,
    1.75,
    2.0,
];

/// Eine Stufe größer (`1`), eine kleiner (`-1`) oder die Originalgröße (`0`). Am Rand bleibt es bei der Stufe.
#[cfg(any(target_os = "macos", test))]
pub fn zoomstufe(jetzt: f64, schritt: i32) -> f64 {
    let mut stufen = ZOOMSTUFEN.into_iter();
    let naechste = match schritt {
        0 => Some(1.0),
        1.. => stufen.find(|&s| s > jetzt),
        _ => stufen.rfind(|&s| s < jetzt),
    };
    naechste.unwrap_or(jetzt)
}

// ── Platz und Größe auf dem Mac ─────────────────────────────────────────────────────────────────────────────────────

/// Ein Rechteck in Punkten, wie AppKit es zählt: Der Ursprung liegt unten links am Hauptschirm, `y` wächst nach oben.
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rahmen {
    pub x: f64,
    pub y: f64,
    pub breite: f64,
    pub hoehe: f64,
}

#[cfg(any(target_os = "macos", test))]
impl Rahmen {
    /// Gemerkt wird von oben links, wie unter Windows. `schirm` ist die Höhe des Hauptschirms.
    pub fn aus_platz(platz: &Fensterplatz, schirm: f64) -> Self {
        Self {
            x: f64::from(platz.links),
            y: schirm - f64::from(platz.unten),
            breite: f64::from(platz.rechts) - f64::from(platz.links),
            hoehe: f64::from(platz.unten) - f64::from(platz.oben),
        }
    }

    pub fn als_platz(self, schirm: f64, maximiert: bool) -> Fensterplatz {
        Fensterplatz {
            links: self.x.round() as i32,
            oben: (schirm - self.y - self.hoehe).round() as i32,
            rechts: (self.x + self.breite).round() as i32,
            unten: (schirm - self.y).round() as i32,
            maximiert,
        }
    }

    /// Wie viel von diesem Rechteck in `bereich` zu sehen ist.
    fn sichtbar_in(self, bereich: Self) -> f64 {
        let ueber = |a: f64, al: f64, b: f64, bl: f64| ((a + al).min(b + bl) - a.max(b)).max(0.0);
        ueber(self.x, self.breite, bereich.x, bereich.breite)
            * ueber(self.y, self.hoehe, bereich.y, bereich.hoehe)
    }

    /// Liegt ganz in `bereich`: höchstens so groß wie er, sonst so wenig verschoben wie möglich.
    pub fn hinein(self, bereich: Self) -> Self {
        let breite = self.breite.min(bereich.breite);
        let hoehe = self.hoehe.min(bereich.hoehe);
        Self {
            x: self
                .x
                .min(bereich.x + bereich.breite - breite)
                .max(bereich.x),
            y: self.y.min(bereich.y + bereich.hoehe - hoehe).max(bereich.y),
            breite,
            hoehe,
        }
    }

    /// Mitten in `bereich`. Was dort nicht hineinpasst, füllt ihn ganz: Ein gekürztes Fenster verschenkte nur Fläche.
    pub fn mittig(breite: f64, hoehe: f64, bereich: Self) -> Self {
        if breite > bereich.breite || hoehe > bereich.hoehe {
            return bereich;
        }
        Self {
            x: (bereich.x + (bereich.breite - breite) / 2.0).round(),
            y: (bereich.y + (bereich.hoehe - hoehe) / 2.0).round(),
            breite,
            hoehe,
        }
    }
}

/// Der Schirm, auf dem von `wunsch` am meisten zu sehen ist. Liegt er neben allen, ist es der erste: der Hauptschirm.
#[cfg(any(target_os = "macos", test))]
pub fn schirm_fuer(wunsch: Rahmen, schirme: &[Rahmen]) -> Option<Rahmen> {
    schirme.iter().copied().reduce(|bester, s| {
        if wunsch.sichtbar_in(s) > wunsch.sichtbar_in(bester) {
            s
        } else {
            bester
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_die_themennachricht_der_seite_zaehlt() {
        assert_eq!(hell_aus(r#"{"type":"hadesThema","hell":true}"#), Some(true));
        assert_eq!(
            hell_aus(r#"{"type":"hadesThema","hell":false}"#),
            Some(false)
        );
        for fremd in [
            r#"{"type":"hadesThema"}"#,
            r#"{"type":"hadesThema","hell":"ja"}"#,
            r#"{"type":"anderes","hell":true}"#,
            r#""hadesThema""#,
            "null",
            "kein json",
        ] {
            assert_eq!(hell_aus(fremd), None, "{fremd}");
        }
    }

    #[test]
    fn nur_ein_wurf_mit_nummer_zaehlt() {
        assert_eq!(nummer_aus(r#"{"type":"hadesEinwurf","nr":7}"#), Some(7));
        for fremd in [
            r#"{"type":"hadesEinwurf"}"#,
            r#"{"type":"hadesEinwurf","nr":"7"}"#,
            r#"{"type":"hadesThema","hell":true,"nr":7}"#,
            r#""hadesEinwurf""#,
            "null",
            "kein json",
        ] {
            assert_eq!(nummer_aus(fremd), None, "{fremd}");
        }
    }

    #[test]
    fn die_antwort_traegt_jeden_pfad_unverkuerzt() {
        let pfade = [
            Some(r"D:\Neue Aufnahmen\Übergang Süd 1.wav"),
            None,
            Some(r#"\\nas\ton\„Ruf“.wav"#),
        ];
        let gelesen: serde_json::Value =
            serde_json::from_str(&antwort(7, &pfade.map(|p| p.map(String::from)))).unwrap();
        assert_eq!(gelesen["type"], "hadesEinwurf");
        assert_eq!(gelesen["nr"], 7);
        assert_eq!(gelesen["pfade"], serde_json::json!(pfade));
        assert!(gelesen["pfade"][1].is_null());
        // Kein Ort lesbar: Auch das ist eine Antwort, sonst wartete die Seite.
        assert_eq!(
            antwort(8, &[]),
            r#"{"nr":8,"pfade":[],"type":"hadesEinwurf"}"#
        );
    }

    #[test]
    fn jeder_name_findet_seinen_ort_und_gleiche_namen_je_einen() {
        let namen = ["kick.wav", "fehlt.wav", "kick.wav", "bass.wav"].map(String::from);
        let orte = [
            ("bass.wav", "/a/bass.wav"),
            ("kick.wav", "/a/kick.wav"),
            ("kick.wav", "/b/kick.wav"),
            ("lies.txt", "/b/lies.txt"),
        ]
        .map(|(n, o)| (n.to_string(), o.to_string()));
        assert_eq!(
            orte_zu(&namen, orte.to_vec()),
            [
                Some("/a/kick.wav".to_string()),
                None,
                Some("/b/kick.wav".to_string()),
                Some("/a/bass.wav".to_string()),
            ]
        );
        assert_eq!(orte_zu(&namen[..1], Vec::new()), [None]);
    }

    #[test]
    fn nur_die_eigene_oberflaeche_erfaehrt_einen_ort() {
        let adresse = "http://127.0.0.1:7788/";
        for eigen in [adresse, "http://127.0.0.1:7788/?sampler=global#pult"] {
            assert!(eigene_seite(eigen, adresse), "{eigen}");
        }
        for fremd in [
            "http://127.0.0.1:77881/",
            "http://127.0.0.1:7789/",
            "https://example.com/http://127.0.0.1:7788/",
            "",
        ] {
            assert!(!eigene_seite(fremd, adresse), "{fremd}");
        }
        assert!(
            !eigene_seite("http://127.0.0.1:7788/", ""),
            "noch keine Adresse"
        );
    }

    #[test]
    fn der_quellpfad_kommt_nur_aus_seinem_parameter() {
        assert_eq!(
            quellpfad("http://127.0.0.1:7737/exporte/datei?pfad=C%3A%2Fx%20y.wav&token=abc"),
            Some("C:/x y.wav".into())
        );
        assert_eq!(
            quellpfad("http://127.0.0.1/?token=abc&pfad=%2FTon%2Fa+b%2Bc.wav"),
            Some("/Ton/a b+c.wav".into())
        );
        assert_eq!(quellpfad("http://127.0.0.1/?pfad=%xy"), None);
        assert_eq!(quellpfad("http://127.0.0.1/?token=abc"), None);
    }

    #[test]
    fn die_quittung_nennt_ihre_adresse_und_alles_dazu() {
        let gelesen: serde_json::Value =
            serde_json::from_str(&kopie_meldung("http://x/?pfad=ä", "gespeichert", 9, "")).unwrap();
        assert_eq!(
            gelesen,
            serde_json::json!({"type":"hadesExportKopie","uri":"http://x/?pfad=ä","phase":"gespeichert","bytes":9,"grund":""})
        );
    }

    #[test]
    fn eine_tote_seite_laedt_hoechstens_dreimal_je_minute_neu() {
        let start = Instant::now();
        let nach = |s: u64| start + Duration::from_secs(s);
        let mut n = Neuladungen::default();
        assert!(n.erlaubt(nach(0)));
        assert!(n.erlaubt(nach(10)));
        assert!(n.erlaubt(nach(20)));
        assert!(!n.erlaubt(nach(30)), "der vierte Tod in einer Minute");
        assert!(!n.erlaubt(nach(59)));
        assert!(n.erlaubt(nach(60)), "der erste ist eine Minute her");
        assert!(!n.erlaubt(nach(61)), "die Minute wandert mit");
        assert!(n.erlaubt(nach(70)));
    }

    #[test]
    fn der_zoom_geht_stufe_um_stufe_und_haelt_am_rand() {
        let siebenmal = |schritt| {
            let mut stufe = 1.0;
            [(); 7].map(|()| {
                stufe = zoomstufe(stufe, schritt);
                (stufe * 100.0).round() as i32
            })
        };
        assert_eq!(siebenmal(1), [110, 125, 150, 175, 200, 200, 200]);
        assert_eq!(siebenmal(-1), [90, 80, 75, 67, 50, 50, 50]);
        assert_eq!(zoomstufe(1.75, 0), 1.0);
    }

    const fn rahmen(x: f64, y: f64, breite: f64, hoehe: f64) -> Rahmen {
        Rahmen {
            x,
            y,
            breite,
            hoehe,
        }
    }

    /// Ein MacBook mit 1470 × 956 Punkten: oben die Menüleiste, unten das Dock.
    const SCHIRM: f64 = 956.0;
    const BEREICH: Rahmen = rahmen(0.0, 70.0, 1470.0, 848.0);

    #[test]
    fn der_gemerkte_platz_kommt_genau_zurueck() {
        let da = rahmen(100.0, 120.0, 1200.0, 700.0);
        let platz = da.als_platz(SCHIRM, false);
        assert_eq!(
            (platz.links, platz.oben, platz.rechts, platz.unten),
            (100, 136, 1300, 836)
        );
        assert!(platz.gilt() && !platz.maximiert);
        assert_eq!(Rahmen::aus_platz(&platz, SCHIRM), da);
        // Ein Schirm links vom Hauptschirm hat negative Koordinaten.
        let links = rahmen(-1500.0, -200.0, 800.0, 600.0);
        assert_eq!(
            Rahmen::aus_platz(&links.als_platz(SCHIRM, true), SCHIRM),
            links
        );
    }

    #[test]
    fn ein_fenster_ragt_nie_aus_dem_schirm() {
        // Was hineinpasst, bleibt, wo es ist.
        let da = rahmen(100.0, 120.0, 1200.0, 700.0);
        assert_eq!(da.hinein(BEREICH), da);
        // Zu weit rechts und unter dem Dock: nur so weit verschoben wie nötig.
        assert_eq!(
            rahmen(900.0, 0.0, 800.0, 600.0).hinein(BEREICH),
            rahmen(670.0, 70.0, 800.0, 600.0)
        );
        // Größer als der Schirm: gekürzt.
        assert_eq!(
            rahmen(-50.0, -50.0, 3000.0, 2000.0).hinein(BEREICH),
            BEREICH
        );
    }

    #[test]
    fn das_startmass_steht_mittig_oder_fuellt_den_schirm() {
        assert_eq!(
            Rahmen::mittig(1200.0, 760.0, BEREICH),
            rahmen(135.0, 114.0, 1200.0, 760.0)
        );
        // 1440 × 960 passen auf das MacBook nicht, auch wenn nur die Höhe fehlt.
        assert_eq!(Rahmen::mittig(1440.0, 960.0, BEREICH), BEREICH);
    }

    #[test]
    fn das_fenster_kommt_auf_dem_schirm_wieder_auf_dem_es_lag() {
        let zweiter = rahmen(1470.0, -100.0, 1920.0, 1055.0);
        let schirme = [BEREICH, zweiter];
        assert_eq!(
            schirm_fuer(rahmen(1400.0, 100.0, 800.0, 600.0), &schirme),
            Some(zweiter),
            "das meiste liegt rechts"
        );
        assert_eq!(
            schirm_fuer(rahmen(100.0, 100.0, 800.0, 600.0), &schirme),
            Some(BEREICH)
        );
        assert_eq!(
            schirm_fuer(rahmen(9000.0, 100.0, 800.0, 600.0), &schirme),
            Some(BEREICH)
        );
        assert_eq!(schirm_fuer(BEREICH, &[]), None);
    }
}
