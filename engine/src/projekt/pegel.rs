//! Pegel, Lautheitsziel, Polarität, Zeitlage und Tonhöhe.
//!
//! Steuerpfad. Reine Rechnung auf Zahlen und auf dem Dokument; nichts hier
//! läuft im Audio-Callback, und nichts hier fasst PCM an.
//!
//! ## Der Leitsatz dieses Moduls
//!
//! Ein Vorschlag sagt immer drei Zahlen: gemessen, Ziel, Änderung. Nie nur die
//! Änderung.

use super::bearbeitung::{EditError, EditErrorCode};
use super::{Clip, ObjectId, PitchMode, Project};

/// Der Fuss der Pegelskala in Dezibel — dieselbe Zahl wie `DB_STILL` in
/// `schnitt.rs` und `DB_MIN` in `ui/js/pegel.js`.
pub const GAIN_MIN_DB: f64 = -60.0;

/// Die Decke der Pegelskala. `DB_HOCH` in `schnitt.rs` lässt +6 dB zu; ein
/// Normalisierungsvorschlag darf weiter gehen, weil er von sehr leisem
/// Material kommen kann — aber nicht beliebig weit.
pub const GAIN_MAX_DB: f64 = 24.0;

/// Wie weit ein Clip zeitlich verschoben werden darf, in Millisekunden.
///
/// ±500 ms. Zeitlage ist ein Ausrichtwerkzeug für Layer, kein Weg,
/// einen Clip an eine andere Stelle zu legen — dafür gibt es die Fläche.
/// Eine halbe Sekunde ist bei 60 BPM ein Achtel und damit weit mehr, als
/// irgendein Layer je braucht.
pub const VERSATZ_MAX_MS: f64 = 500.0;

/// Wie weit die Tonhöhe verschoben werden darf, in Halbtönen.
///
/// ±12, also eine Oktave. Der Geschwindigkeitsweg könnte mehr (reines
/// Neuabtasten kennt keine Grenze ausser dem Nyquist-Kriterium), der
/// Dauerweg nicht: Er fährt den Zeitdehner mit dem Kehrwert, und
/// `Wsola::S_MIN`/`S_MAX` liegen bei 0,25 und 4,0. Eine Oktave ist der
/// Faktor 2 und liegt in beiden Richtungen sicher darin.
pub const HALBTOENE_MAX: f64 = 12.0;

/// Ein üblicher Lautheitszielwert für Musik, in LUFS.
///
/// Keine Norm, ein Vorschlagswert. EBU R 128 nennt −23 LUFS für
/// Rundfunk; für Tanzmusik ist das sehr leise, und die Streamingdienste
/// nennen Zahlen zwischen −16 und −13. −14 liegt in der Mitte dieses
/// Bereichs und ist ausdrücklich verstellbar — die Oberfläche bietet ihn
/// an, sie schreibt ihn nicht vor.
pub const ZIEL_LUFS_VORGABE: f64 = -14.0;

/// Ein üblicher Spitzenzielwert in dBTP.
///
/// −1,0 dBTP ist der Wert, den EBU R 128 als „maximum permitted true peak
/// level" nennt; er lässt Luft für die Verzerrung, die ein verlustbehafteter
/// Encoder beim Rückrechnen erzeugt.
pub const ZIEL_DBTP_VORGABE: f64 = -1.0;

/// Alle drei Zahlen in derselben Einheit wie die Messung — LUFS bei
/// [`lautheitsziel`], dBTP bei [`spitzenziel`]. `aenderung_db` ist immer
/// Dezibel, weil eine Verstärkung immer Dezibel ist.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vorschlag {
    pub gemessen: f64,
    pub ziel: f64,
    pub aenderung_db: f64,
    /// Ob [`GAIN_MIN_DB`]/[`GAIN_MAX_DB`] die Änderung beschnitten haben.
    ///
    /// Das muss dastehen. Ein Vorschlag, der sein Ziel nicht erreicht, und einer,
    /// der es erreicht, sehen sonst gleich aus.
    pub geklemmt: bool,
}

impl Vorschlag {
    fn aus(gemessen: f64, ziel: f64) -> Self {
        let roh = ziel - gemessen;
        let geklemmt_wert = roh.clamp(GAIN_MIN_DB, GAIN_MAX_DB);
        Self {
            gemessen,
            ziel,
            aenderung_db: geklemmt_wert,
            geklemmt: (geklemmt_wert - roh).abs() > 1e-12,
        }
    }
}

/// Der Weg von einer gemessenen Lautheit zu einem Lautheitsziel.
///
/// Die Rechnung ist eine Subtraktion, und sie ist genau deshalb richtig:
/// `LUFS(g·x) = LUFS(x) + 20 log₁₀ g` — belegt in
/// `analyze::lautheit`, Test (10). Ohne diese Eigenschaft wäre „Ziel minus
/// Messwert" geraten.
pub fn lautheitsziel(gemessen_lufs: f64, ziel_lufs: f64) -> Option<Vorschlag> {
    (gemessen_lufs.is_finite() && ziel_lufs.is_finite())
        .then(|| Vorschlag::aus(gemessen_lufs, ziel_lufs))
}

/// Dasselbe für die Spitze: von gemessenen dBTP auf ein dBTP-Ziel.
///
/// True Peak und nicht Sample Peak. Auf die Abtastspitze zu normalisieren
/// ergibt eine Datei, die im Zahlenraum passt und beim Umrechnen in analoge
/// Spannung oder in MP3 darüber liegt.
pub fn spitzenziel(gemessen_dbtp: f64, ziel_dbtp: f64) -> Option<Vorschlag> {
    (gemessen_dbtp.is_finite() && ziel_dbtp.is_finite())
        .then(|| Vorschlag::aus(gemessen_dbtp, ziel_dbtp))
}

/// Der wirksame Pegel eines Clips: sein linearer Faktor, mal −1 bei
/// umgekehrter Polarität.
///
/// Die eine Stelle, an der aus dem Haken ein Vorzeichen wird. Sie steht hier
/// und nicht im Mischer, weil der Bounce (`schnitt::mische_clip`) und der
/// Abspielkopf (`schnitt_spieler::mische_fenster`) zwei getrennte Schleifen sind:
/// Ein Vorzeichen, das in beiden einzeln stünde, wäre zwei Gelegenheiten, es zu
/// vergessen.
pub fn wirksamer_pegel(gain: f32, polaritaet_umgekehrt: bool) -> f32 {
    if polaritaet_umgekehrt { -gain } else { gain }
}

/// Wo der Clip in seiner Quelle beginnt, wenn er zeitlich versetzt ist.
///
/// Positiver Versatz heisst später. Der Clip bleibt, wo er liegt.
pub fn quellstart_mit_versatz(quelle_start_s: f64, versatz_ms: f64) -> f64 {
    quelle_start_s - versatz_sauber(versatz_ms) / 1000.0
}

/// Der Versatz, auf [`VERSATZ_MAX_MS`] gedeckelt. Nicht Endliches ist 0.
///
/// Eine Stelle für diese Klemmung, wie bei `dehnung_sauber`: Zwei Klemmungen
/// derselben Grösse wären zwei Wahrheiten.
pub fn versatz_sauber(versatz_ms: f64) -> f64 {
    if versatz_ms.is_finite() {
        versatz_ms.clamp(-VERSATZ_MAX_MS, VERSATZ_MAX_MS)
    } else {
        0.0
    }
}

/// Die Halbtöne, auf [`HALBTOENE_MAX`] gedeckelt. Nicht Endliches ist 0.
pub fn halbtoene_sauber(halbtoene: f64) -> f64 {
    if halbtoene.is_finite() {
        halbtoene.clamp(-HALBTOENE_MAX, HALBTOENE_MAX)
    } else {
        0.0
    }
}

/// Das Frequenzverhältnis eines Halbtonversatzes: `2^(n/12)`.
///
/// Zwölf gleichstufige Halbtöne je Oktave — die Rechnung steht im Projekt
/// schon einmal für die Klaviatur des Samplers; hier geht es um Clips, und
/// sie ist zwei Zeilen lang.
pub fn tonhoehe_verhaeltnis(halbtoene: f64) -> f64 {
    2.0_f64.powf(halbtoene_sauber(halbtoene) / 12.0)
}

/// Um welchen Faktor sich die Dauer ändert.
///
/// | Modus | Tonhöhe | Dauer |
/// |---|---|---|
/// | [`PitchMode::Speed`] | `2^(n/12)` | `2^(−n/12)` |
/// | [`PitchMode::PreserveDuration`] | `2^(n/12)` | `1,0` |
pub fn dauer_faktor(halbtoene: f64, modus: PitchMode) -> f64 {
    match modus {
        PitchMode::Speed => 1.0 / tonhoehe_verhaeltnis(halbtoene),
        PitchMode::PreserveDuration => 1.0,
    }
}

/// Eine Tat je Aufruf — die gleiche Bauart wie
/// [`super::bearbeitung::Strukturwunsch`].
#[derive(Debug, Clone, PartialEq)]
pub enum Pegelwunsch {
    /// Der Pegel dieses Clips, in Dezibel.
    Pegel { clip: ObjectId, gain_db: f64 },
    /// Die Phasenumkehr dieses Clips.
    Polaritaet { clip: ObjectId, umgekehrt: bool },
    /// Die Zeitlage dieses Clips, in Millisekunden.
    Zeitlage { clip: ObjectId, versatz_ms: f64 },
    /// Tonhöhe und Tonhöhenmodus — zusammen, weil eine Tonhöhe ohne
    /// ihren Modus nicht sagt, was sie mit der Dauer macht.
    Tonhoehe {
        clip: ObjectId,
        halbtoene: f64,
        modus: PitchMode,
    },
}

impl Pegelwunsch {
    fn clip(&self) -> &ObjectId {
        match self {
            Self::Pegel { clip, .. }
            | Self::Polaritaet { clip, .. }
            | Self::Zeitlage { clip, .. }
            | Self::Tonhoehe { clip, .. } => clip,
        }
    }
}

/// Führt eine Pegeltat aus und gibt ihren Satz für das Protokoll zurück.
///
/// Auf einer Kopie, dann `validate`, dann tauschen — genau wie
/// `bearbeitung::strukturieren`. Ein Dokument, das die Prüfung nicht
/// besteht, wird nicht halb geschrieben.
pub fn pegeln(project: &mut Project, wunsch: &Pegelwunsch) -> Result<String, EditError> {
    let id = wunsch.clip();
    let mut naechste = project.clone();
    let clip = naechste
        .clips
        .iter_mut()
        .find(|c| &c.id == id)
        .ok_or_else(|| {
            EditError::neu(
                EditErrorCode::MissingObject,
                format!("Den Clip {} gibt es nicht", id.0),
            )
        })?;
    let satz = anwenden(clip, wunsch)?;
    naechste.edit_revision = naechste.edit_revision.saturating_add(1);
    naechste
        .validate()
        .map_err(|grund| EditError::neu(EditErrorCode::NotApplicable, grund))?;
    *project = naechste;
    Ok(satz)
}

/// Der Satz einer Pegeltat ist auch die Marke im Verlauf und steht dort neben den
/// Sätzen der übrigen Taten.
fn de(wert: f64, stellen: usize) -> String {
    format!("{wert:.stellen$}")
        .replace('.', ",")
        .replace('-', "−")
}

/// Dasselbe mit Vorzeichen: „+2,00".
fn de_mit_vorzeichen(wert: f64, stellen: usize) -> String {
    format!("{wert:+.stellen$}")
        .replace('.', ",")
        .replace('-', "−")
}

fn anwenden(clip: &mut Clip, wunsch: &Pegelwunsch) -> Result<String, EditError> {
    let name = clip.name.clone();
    match wunsch {
        Pegelwunsch::Pegel { gain_db, .. } => {
            if !gain_db.is_finite() {
                return Err(EditError::neu(
                    EditErrorCode::NotApplicable,
                    "Ein Pegel muss eine Zahl sein",
                ));
            }
            let vorher = clip.gain_db;
            clip.gain_db = gain_db.clamp(GAIN_MIN_DB, GAIN_MAX_DB);
            Ok(format!(
                "Pegel von „{name}“: {} dB → {} dB",
                de(vorher, 2),
                de(clip.gain_db, 2)
            ))
        }
        Pegelwunsch::Polaritaet { umgekehrt, .. } => {
            clip.polarity = *umgekehrt;
            Ok(format!(
                "Polarität von „{name}“: {}",
                if *umgekehrt { "umgekehrt" } else { "normal" }
            ))
        }
        Pegelwunsch::Zeitlage { versatz_ms, .. } => {
            let vorher = clip.offset_ms;
            clip.offset_ms = versatz_sauber(*versatz_ms);
            Ok(format!(
                "Zeitlage von „{name}“: {} ms → {} ms",
                de(vorher, 3),
                de(clip.offset_ms, 3)
            ))
        }
        Pegelwunsch::Tonhoehe {
            halbtoene, modus, ..
        } => {
            clip.pitch_semitones = halbtoene_sauber(*halbtoene);
            clip.pitch_mode = *modus;
            // Der Dauerfaktor steht im Satz, und das ist kein Zierrat:
            // Er ist die ganze Zusage, die die zwei Modi unterscheidet. Wer
            // „+2,00 Halbtöne" liest, weiss nicht, ob sein Clip kürzer
            // wird; wer „Dauer ×0,891" liest, weiss es.
            Ok(format!(
                "Tonhöhe von „{name}“: {} Halbtöne, {} (Dauer ×{})",
                de_mit_vorzeichen(clip.pitch_semitones, 2),
                match modus {
                    PitchMode::Speed => "Geschwindigkeit",
                    PitchMode::PreserveDuration => "Dauer halten",
                },
                de(dauer_faktor(clip.pitch_semitones, *modus), 3)
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::lautheit;
    use std::f64::consts::TAU;

    /// Ein Schnittprojekt mit zwei Audioclips.
    fn projekt(name: &str) -> Project {
        crate::projekt::migration::migrate(
            &serde_json::json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": [{ "name": "A" }, { "name": "B" }],
                "clips": [
                    { "id": "eins", "pfad": "a.wav", "spur": 0, "startTakt": 0.0, "laengeTakte": 2.0 },
                    { "id": "zwei", "pfad": "b.wav", "spur": 1, "startTakt": 0.0, "laengeTakte": 2.0 }
                ]
            }),
            name,
        )
        .expect("Testprojekt")
    }

    fn erster(p: &Project) -> ObjectId {
        p.clips[0].id.clone()
    }

    /// Misst einen verschachtelten Stereopuffer — `lautheit::aus_track`
    /// liest aus einem `TrackPuffer`, hier liegt schon ein Vektor.
    fn miss(pcm: &[f32], rate: u32) -> lautheit::Lautheit {
        let mut messer = lautheit::Lautheitsmesser::neu(rate, 0);
        for i in 0..pcm.len() / 2 {
            messer.schritt(pcm[i * 2], pcm[i * 2 + 1]);
        }
        messer.fertig()
    }

    /// Linearer Faktor aus Dezibel — `10^(dB/20)`, wie überall.
    fn linear(db: f64) -> f32 {
        10.0_f64.powf(db / 20.0) as f32
    }

    fn sinus(hz: f64, sekunden: f64, rate: u32, amplitude: f32) -> Vec<f32> {
        let n = (sekunden * f64::from(rate)).round() as usize;
        let mut pcm = Vec::with_capacity(n * 2);
        for i in 0..n {
            let x = amplitude * (TAU * hz * i as f64 / f64::from(rate)).sin() as f32;
            pcm.push(x);
            pcm.push(x);
        }
        pcm
    }

    /// (1) Ein Vorschlag nennt drei Zahlen, nicht eine.
    #[test]
    fn ein_vorschlag_nennt_messwert_ziel_und_aenderung() {
        let v = lautheitsziel(-18.2, -14.0).expect("messbar");
        assert_eq!(v.gemessen, -18.2);
        assert_eq!(v.ziel, -14.0);
        assert!((v.aenderung_db - 4.2).abs() < 1e-12);
        assert!(!v.geklemmt);
        // Kontrolle: ein unmessbarer Wert ergibt keinen Vorschlag.
        assert_eq!(lautheitsziel(f64::NEG_INFINITY, -14.0), None);
    }

    /// (2) Ein Vorschlag, der sein Ziel nicht erreicht, sagt das.
    #[test]
    fn ein_geklemmter_vorschlag_ist_als_solcher_erkennbar() {
        let v = spitzenziel(-90.0, -1.0).expect("messbar");
        assert_eq!(v.aenderung_db, GAIN_MAX_DB);
        assert!(v.geklemmt, "89 dB gehen nicht, und das muss dastehen");
        let knapp = spitzenziel(-24.0, -1.0).expect("messbar");
        assert!((knapp.aenderung_db - 23.0).abs() < 1e-12);
        assert!(!knapp.geklemmt);
    }

    /// (3) Die Spitzennormalisierung trifft ihr dBTP-Ziel — gemessen mit derselben
    /// True-Peak-Messung, die der Master fährt.
    #[test]
    fn peak_normalisierung_trifft_minus_ein_dbtp_auf_null_komma_eins() {
        let rate = 48_000;
        // Ein Sinus bei fs/4 mit 45° Phase: seine Rekonstruktionsspitze
        // liegt deutlich ueber der Abtastspitze. Genau dafuer ist dBTP da.
        let mut pcm = Vec::new();
        for n in 0..(rate as usize) {
            let x = (0.5 * (TAU * n as f64 / 4.0 + std::f64::consts::FRAC_PI_4).sin()) as f32;
            pcm.push(x);
            pcm.push(x * 0.5);
        }
        let vorher = miss(&pcm, rate).true_peak_dbtp;
        let v = spitzenziel(vorher, ZIEL_DBTP_VORGABE).expect("messbar");
        assert!(!v.geklemmt);
        let g = linear(v.aenderung_db);
        let laut: Vec<f32> = pcm.iter().map(|x| x * g).collect();
        let nachher = miss(&laut, rate).true_peak_dbtp;
        assert!(
            (nachher - ZIEL_DBTP_VORGABE).abs() < 0.1,
            "{vorher:.4} dBTP -> {nachher:.4} dBTP, Ziel {ZIEL_DBTP_VORGABE}"
        );
        assert!((vorher - ZIEL_DBTP_VORGABE).abs() > 1.0);
    }

    /// (4) Das Lautheitsziel trifft ebenso — und zwar in LUFS.
    #[test]
    fn lautheitsziel_trifft_sein_lufs_ziel() {
        let rate = 44_100;
        let mut pcm = sinus(220.0, 4.0, rate, 0.2);
        pcm.extend(sinus(880.0, 4.0, rate, 0.05));
        let vorher = miss(&pcm, rate).integriert_lufs.expect("messbar");
        let v = lautheitsziel(vorher, ZIEL_LUFS_VORGABE).expect("messbar");
        let g = linear(v.aenderung_db);
        let laut: Vec<f32> = pcm.iter().map(|x| x * g).collect();
        let nachher = miss(&laut, rate).integriert_lufs.expect("messbar");
        assert!(
            (nachher - ZIEL_LUFS_VORGABE).abs() < 0.05,
            "{vorher:.4} -> {nachher:.4} LUFS"
        );
    }

    /// (5) Polarität und Zeitlage, die zwei Rechnungen dahinter.
    ///
    /// Der Basslayervergleich selbst steht als Bounce in `schnitt.rs`
    /// (`polaritaet_und_zeitlage_loeschen_und_addieren_zwei_basslayer`) — dort
    /// kommt geräuschvoller Ton durch den echten Mischer. Hier steht, was der Mischer
    /// davon überhaupt zu sehen bekommt: ein Vorzeichen und ein anderer Lesestart.
    #[test]
    fn polaritaet_ist_ein_vorzeichen_und_zeitlage_ein_lesestart() {
        assert_eq!(wirksamer_pegel(0.8, false), 0.8);
        assert_eq!(wirksamer_pegel(0.8, true), -0.8);
        // Zweimal umgekehrt ist wieder normal — die Oberfläche schickt
        // einen Haken, keine Multiplikation.
        assert_eq!(wirksamer_pegel(wirksamer_pegel(0.8, true), true), 0.8);

        // Eine halbe Periode bei 60 Hz sind 8,3333 ms.
        let halbe_periode_ms = 1000.0 / 60.0 / 2.0;
        let start = quellstart_mit_versatz(1.0, halbe_periode_ms);
        assert!((start - (1.0 - halbe_periode_ms / 1000.0)).abs() < 1e-12);
        assert!(start < 1.0, "positiver Versatz liest frueher");
        assert!(quellstart_mit_versatz(1.0, -halbe_periode_ms) > 1.0);
        // Ohne Versatz aendert sich nichts.
        assert_eq!(quellstart_mit_versatz(0.75, 0.0), 0.75);
    }

    /// (6) Die Zeitlage klemmt an einer Stelle, und nur dort.
    #[test]
    fn versatz_rechnet_und_klemmt() {
        assert_eq!(versatz_sauber(f64::NAN), 0.0);
        assert_eq!(versatz_sauber(9e9), VERSATZ_MAX_MS);
        assert_eq!(versatz_sauber(-9e9), -VERSATZ_MAX_MS);
        // Kontrolle: innerhalb des Fensters bleibt der Wert stehen.
        assert_eq!(versatz_sauber(-12.5), -12.5);
    }

    /// (7) Die zwei Tonhöhenwege sagen, was sie mit der Dauer tun.
    #[test]
    fn tonhoehe_sagt_je_nach_modus_dauer_oder_geschwindigkeit() {
        assert!((tonhoehe_verhaeltnis(12.0) - 2.0).abs() < 1e-12);
        assert!((tonhoehe_verhaeltnis(-12.0) - 0.5).abs() < 1e-12);
        assert!((dauer_faktor(2.0, PitchMode::Speed) - 0.890898718140339).abs() < 1e-12);
        assert_eq!(dauer_faktor(2.0, PitchMode::PreserveDuration), 1.0);
        // Kontrolle: ohne Versatz sind beide Modi dasselbe — nichts.
        assert_eq!(dauer_faktor(0.0, PitchMode::Speed), 1.0);
        assert_eq!(tonhoehe_verhaeltnis(0.0), 1.0);
        // Und die Klemmung: eine Oktave ist das Ende der Fahne.
        assert_eq!(halbtoene_sauber(99.0), HALBTOENE_MAX);
        assert_eq!(halbtoene_sauber(f64::NAN), 0.0);
        assert_eq!(halbtoene_sauber(-3.5), -3.5);
    }

    #[test]
    fn ein_dokument_ohne_die_neuen_felder_bleibt_lesbar() {
        let p = projekt("vorgabe");
        let clip = &p.clips[0];
        assert!(!clip.polarity);
        assert_eq!(clip.offset_ms, 0.0);
        assert_eq!(clip.pitch_semitones, 0.0);
        assert_eq!(clip.pitch_mode, PitchMode::Speed);
        // Und ein kanonisches Dokument ohne diese vier Felder laedt.
        let mut roh = serde_json::to_value(&p).expect("darstellbar");
        for c in roh["clips"].as_array_mut().expect("Liste") {
            let o = c.as_object_mut().expect("Objekt");
            o.remove("polarity");
            o.remove("offsetMs");
            o.remove("pitchSemitones");
            o.remove("pitchMode");
        }
        let zurueck: Project = serde_json::from_value(roh).expect("ohne die vier Felder lesbar");
        assert!(!zurueck.clips[0].polarity);
        assert_eq!(zurueck.clips[0].pitch_mode, PitchMode::Speed);
    }

    /// (8) Jede Tat setzt genau ihr Feld und lässt die anderen stehen.
    #[test]
    fn jede_tat_setzt_genau_ihr_feld() {
        let mut p = projekt("taten");
        let id = erster(&p);
        let satz = pegeln(
            &mut p,
            &Pegelwunsch::Pegel {
                clip: id.clone(),
                gain_db: -3.5,
            },
        )
        .expect("Pegel");
        // Der Satz ist die Marke im Verlauf: deutsches Komma, echtes Minus.
        assert!(satz.contains("−3,50 dB"), "{satz}");
        assert_eq!(p.clips[0].gain_db, -3.5);
        assert!(!p.clips[0].polarity);

        pegeln(
            &mut p,
            &Pegelwunsch::Polaritaet {
                clip: id.clone(),
                umgekehrt: true,
            },
        )
        .expect("Polaritaet");
        assert!(p.clips[0].polarity);
        assert_eq!(p.clips[0].gain_db, -3.5, "der Pegel bleibt stehen");

        pegeln(
            &mut p,
            &Pegelwunsch::Zeitlage {
                clip: id.clone(),
                versatz_ms: -8.25,
            },
        )
        .expect("Zeitlage");
        assert_eq!(p.clips[0].offset_ms, -8.25);

        pegeln(
            &mut p,
            &Pegelwunsch::Tonhoehe {
                clip: id.clone(),
                halbtoene: 2.0,
                modus: PitchMode::PreserveDuration,
            },
        )
        .expect("Tonhoehe");
        assert_eq!(p.clips[0].pitch_semitones, 2.0);
        assert_eq!(p.clips[0].pitch_mode, PitchMode::PreserveDuration);
        // Der zweite Clip hat nichts abbekommen.
        assert_eq!(p.clips[1].gain_db, 0.0);
        assert!(!p.clips[1].polarity);
        p.validate().expect("und das Dokument ist gueltig");
    }

    /// (9) Eine Tat auf einen Clip, den es nicht gibt, wird benannt.
    #[test]
    fn eine_tat_ohne_clip_wird_benannt() {
        let mut p = projekt("fehlt");
        let fehler = pegeln(
            &mut p,
            &Pegelwunsch::Pegel {
                clip: ObjectId("gibt-es-nicht".into()),
                gain_db: 0.0,
            },
        )
        .expect_err("Absage");
        assert_eq!(fehler.code, EditErrorCode::MissingObject);
        assert!(fehler.message.contains("gibt-es-nicht"));
        // Kontrolle: mit der richtigen Kennung geht derselbe Griff durch.
        let id = erster(&p);
        assert!(
            pegeln(
                &mut p,
                &Pegelwunsch::Pegel {
                    clip: id,
                    gain_db: 0.0
                }
            )
            .is_ok()
        );
    }

    /// (10) Unbrauchbare Zahlen kommen nicht ins Dokument.
    ///
    /// Ein `NaN` in einem `f64` macht `serde_json` beim Schreiben zum Fehler. Die
    /// Absage steht deshalb hier und nicht erst dort.
    #[test]
    fn unbrauchbare_zahlen_werden_abgewiesen_oder_geklemmt() {
        let mut p = projekt("unbrauchbar");
        let id = erster(&p);
        assert!(
            pegeln(
                &mut p,
                &Pegelwunsch::Pegel {
                    clip: id.clone(),
                    gain_db: f64::NAN
                }
            )
            .is_err()
        );
        pegeln(
            &mut p,
            &Pegelwunsch::Zeitlage {
                clip: id.clone(),
                versatz_ms: f64::INFINITY,
            },
        )
        .expect("geklemmt statt abgewiesen");
        assert_eq!(p.clips[0].offset_ms, 0.0);
        pegeln(
            &mut p,
            &Pegelwunsch::Tonhoehe {
                clip: id,
                halbtoene: 99.0,
                modus: PitchMode::Speed,
            },
        )
        .expect("geklemmt");
        assert_eq!(p.clips[0].pitch_semitones, HALBTOENE_MAX);
        assert!(
            serde_json::to_vec(&p).is_ok(),
            "das Dokument bleibt sicherbar"
        );
    }

    /// (11) Eine Pegeltat ist genau ein Rückgängig-Schritt — und der Bearbeitungsdienst
    /// erkennt sie, ohne dass er von ihr wüsste.
    #[test]
    fn eine_pegeltat_ist_ein_rueckgaengig_schritt() {
        use crate::projekt::bearbeitung;
        let alt = projekt("undo");
        let mut neu = alt.clone();
        let id = erster(&neu);
        pegeln(
            &mut neu,
            &Pegelwunsch::Pegel {
                clip: id,
                gain_db: -4.0,
            },
        )
        .expect("Pegel");

        let transaktion = bearbeitung::difference(&alt, &neu).expect("der Dienst kennt das");
        assert_eq!(transaktion.forward.len(), 1, "genau ein Schritt");
        let mut zurueck = neu.clone();
        bearbeitung::apply(&mut zurueck, &transaktion.backward).expect("anwendbar");
        assert_eq!(zurueck.clips[0].gain_db, alt.clips[0].gain_db);
        assert_eq!(zurueck.clips[0].gain_db, 0.0);
    }
}
