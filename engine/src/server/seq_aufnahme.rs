//! Freie Aufnahme in den Sequenzer — die Quantisierung.
//!
//! Eine gespielte Note wird zu einem gewöhnlichen Schritt: Der
//! Steuer-Pfad rechnet aus dem Frame-Zähler des Sequenzers
//! (`telemetrie.seq_sample`) den nächstliegenden Rasterschritt und erzeugt
//! danach genau die Befehle, die ein Klick auf die Zelle auch erzeugt. Der
//! Callback schreibt nur den Zähler — er quantisiert nichts, er kennt keine
//! Aufnahme.
//!
//! Hier steht davon der Teil, der ohne Engine prüfbar ist: eine reine
//! Funktion und ihr Raster.

use std::sync::atomic::Ordering;

use super::state::AppState;
use crate::audio::{SCHRITTE, Stimme};
use crate::commands::{SeqBefehl, Seqadresse};

/// Die Töne, die ein Schritt des Rasters tragen kann.
///
/// Das ist der Umfang, auf den `Sequenzer::setze_schritt_note` und der
/// Steuerspiegel klemmen — nicht der Umfang der Klaviatur: `seqNoteAn` nimmt
/// den ganzen MIDI-Umfang 0..=127 an. Die Aufnahme verbindet beide, und deshalb
/// steht die Grenze hier.
pub const RASTER_NOTEN: std::ops::RangeInclusive<u8> =
    crate::audio::MIN_NOTE..=crate::audio::MAX_NOTE;

/// Ob die freie Aufnahme diese Note als Schritt schreiben kann.
pub fn aufnehmbar(note: u8) -> bool {
    RASTER_NOTEN.contains(&note)
}

/// Die Absage für eine Note, die bei laufender Aufnahme gespielt wird und in keinen
/// Schritt passt — `None`, wenn sie passt.
///
/// Abgewiesen, nicht geklemmt. Der Satz nennt Ton, Umfang und Grund, damit die
/// Oberfläche ihn zeigen kann, wie er ist.
pub fn absage(note: u8) -> Option<String> {
    if aufnehmbar(note) {
        return None;
    }
    Some(format!(
        "Note {note} liegt nicht zwischen {} und {} - bei laufender Aufnahme nimmt die Klaviatur nur Töne an, die ein Schritt tragen kann",
        RASTER_NOTEN.start(),
        RASTER_NOTEN.end()
    ))
}

/// Das Raster, auf das eine gespielte Note gelegt wird.
///
/// Nur zwei Werte, und das ist Absicht: Bei einem Zeitstempel, der um
/// 10–20 ms ungenau ist (ein Block plus die Übertragung), trägt ein feineres
/// Raster hauptsächlich Messfehler ein. Ein Sechzehntel bei 128 BPM dauert
/// 117 ms — 20 ms davon sind 17 %, und damit trifft 1/16 sicher, solange
/// nicht genau auf der Schrittgrenze gespielt wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Raster {
    /// Jeder der sechzehn Schritte. Die Vorgabe.
    #[default]
    Sechzehntel,
    /// Nur jeder zweite Schritt.
    Achtel,
}

impl Raster {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sechzehntel => "1/16",
            Self::Achtel => "1/8",
        }
    }
    pub fn schritte(self) -> u64 {
        match self {
            Raster::Sechzehntel => 1,
            Raster::Achtel => 2,
        }
    }

    /// Aus dem Namen, wie ihn die Oberfläche schickt. Unbekanntes gibt
    /// `None` — der Steuer-Pfad sagt dann ab,
    /// statt still auf die Vorgabe zurückzufallen.
    pub fn von_name(name: &str) -> Option<Raster> {
        match name {
            "1/16" => Some(Raster::Sechzehntel),
            "1/8" => Some(Raster::Achtel),
            _ => None,
        }
    }

    /// Für Fehlermeldungen.
    pub fn erlaubte_namen() -> &'static str {
        "1/16, 1/8"
    }
}

pub(super) fn stand(raster: Option<Raster>, session_id: u32) -> super::protocol::SeqAufnahmestand {
    super::protocol::SeqAufnahmestand {
        session_id,
        an: raster.is_some(),
        raster: raster.map(Raster::name),
        zeitquelle: "globalesRaster",
        notenbereich: [*RASTER_NOTEN.start(), *RASTER_NOTEN.end()],
        mehrstimmig: false,
    }
}

/// Der Schritt, auf dem eine bei `sample` gespielte Note landet.
///
/// Der Nullpunkt ist ein Parameter, damit die Funktion ohne Engine prüfbar bleibt.
///
/// Gerundet wird auf das nächstliegende Fach, nicht abgerundet: Wer eine Achtel
/// eine Handbreit zu früh spielt, meint sie und nicht den Schritt davor.
pub fn schritt_aus(sample: u64, start: u64, bpm: f32, abtastrate: u32, raster: Raster) -> usize {
    // `is_finite` fängt NaN mit ab: `NaN <= 0.0` ist falsch, und ohne diese
    // Wache käme aus einer Division mit NaN ein Schritt heraus, den niemand
    // gespielt hat.
    if bpm <= 0.0 || !bpm.is_finite() || abtastrate == 0 {
        return 0;
    }
    // Dieselbe Rechnung wie `Sequenzer::samples_pro_schritt` — ein Beat sind
    // vier Sechzehntel.
    let pro_schritt = 60.0 * f64::from(abtastrate) / (f64::from(bpm) * 4.0);
    let pro_fach = pro_schritt * raster.schritte() as f64;
    if pro_fach <= 0.0 || !pro_fach.is_finite() {
        return 0;
    }
    let seit_start = sample.saturating_sub(start) as f64;
    let fach = (seit_start / pro_fach + 0.5) as u64;
    ((fach * raster.schritte()) % SCHRITTE as u64) as usize
}

/// Welcher Frame des Sequenzers gerade zu hören ist.
///
/// Gerechnet ist er um die Ausgabelatenz weiter: 32 bis 112 ms, je nachdem wie viel Vorrat der Ausgang hält, über Bluetooth mehr. Bei
/// 138 BPM dauert ein Sechzehntel 109 ms.
pub fn gehoert(sample: u64, latenz_us: u32, abtastrate: u32) -> u64 {
    sample.saturating_sub(u64::from(latenz_us) * u64::from(abtastrate) / 1_000_000)
}

/// Schreibt eine gespielte Note als gewöhnlichen Schritt ins Muster.
///
/// Erzeugt genau die Befehle, die ein Klick auf die Zelle auch erzeugt —
/// Schritt an, Tonhöhe, Anschlagstärke —, und zieht denselben Spiegel nach.
/// Damit ist das Ergebnis von einem getippten Muster nicht zu unterscheiden:
/// Speichern, Laden, Rendern und das Rückgängigmachen über die Zelle
/// funktionieren, ohne dass sie von der Aufnahme wissen.
pub fn nimm_auf(
    state: &AppState,
    adresse: Seqadresse,
    raster: Raster,
    stimme: Stimme,
    note: u8,
    velocity: u8,
) -> Option<usize> {
    // Nie klemmen: lieber fehlt die Zelle, als dass ein anderer Ton drinsteht als
    // der gespielte.
    if !aufnehmbar(note) {
        return None;
    }
    let griff = state.audio();
    let audio = griff.as_ref()?;
    let t = audio.telemetrie();
    if !t.seq_laeuft.load(Ordering::Relaxed) {
        return None;
    }
    let abtastrate = t.abtastrate.load(Ordering::Relaxed);
    let schritt = schritt_aus(
        gehoert(
            t.seq_sample.load(Ordering::Relaxed),
            t.ausgabelatenz_us.load(Ordering::Relaxed),
            abtastrate,
        ),
        // Der Sequenzer setzt seinen Zähler beim Start auf 0; sein Nullpunkt
        // ist damit 0. Die Funktion kennt trotzdem einen — siehe dort.
        0,
        t.seq_bpm(),
        abtastrate,
        raster,
    );
    let s8 = schritt as u8;
    // Erst senden, dann spiegeln — dieselbe Reihenfolge wie im grossen
    // `match`: Ein verworfener Befehl darf nicht im Spiegel stehen.
    for b in [
        SeqBefehl::Schritt(stimme, s8, true),
        SeqBefehl::SchrittNote(stimme, s8, note),
        SeqBefehl::SchrittVelocity(stimme, s8, velocity),
    ] {
        if !audio.sende(b.an(adresse)) {
            return None;
        }
    }
    // Den Griff auf die Audio-Ausgabe loslassen, bevor die Muster-Schlösser
    // genommen werden: zwei Schlösser gleichzeitig zu halten ist der Anfang
    // jeder Verklemmung.
    drop(griff);
    // In den Spiegel, den die Note gemeint hat: Eine frei gespielte Note geht an
    // denselben Sequenzer wie ihr `seqNoteAn`. Stuende hier `Global`, schriebe eine
    // auf Deck B gespielte Note in das Muster des globalen - hoerbar auf dem falschen
    // Kanal.
    state.seq(adresse).setze_seq_schritt(stimme, schritt, true);
    state.seq(adresse).setze_seq_note(stimme, schritt, note);
    state
        .seq(adresse)
        .setze_seq_velocity(stimme, schritt, velocity);
    Some(schritt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aufnahmestand_gehoert_genau_einer_verbindung() {
        let erste = serde_json::to_value(stand(Some(Raster::Achtel), 41)).unwrap();
        let zweite = serde_json::to_value(stand(None, 42)).unwrap();
        assert_eq!(erste["sessionId"], 41);
        assert_eq!(erste["an"], true);
        assert_eq!(erste["raster"], "1/8");
        assert_eq!(erste["notenbereich"], serde_json::json!([24, 60]));
        assert_eq!(erste["mehrstimmig"], false);
        assert_eq!(zweite["sessionId"], 42);
        assert_eq!(zweite["an"], false);
        assert!(zweite["raster"].is_null());
        let ack = super::super::protocol::Event::SeqAufnahmeBestaetigt {
            id: 7,
            seq_aufnahme: stand(Some(Raster::Sechzehntel), 41),
        };
        let ack = serde_json::to_value(ack).unwrap();
        assert_eq!(ack["type"], "ok");
        assert_eq!(ack["id"], 7);
        assert_eq!(ack["seqAufnahme"]["raster"], "1/16");
    }

    /// Die Schrittlänge in Samples, wie sie der Sequenzer selbst rechnet.
    fn pro_schritt(bpm: f32, rate: u32) -> f64 {
        60.0 * f64::from(rate) / (f64::from(bpm) * 4.0)
    }

    #[test]
    fn genau_auf_dem_schritt_ist_der_schritt() {
        let l = pro_schritt(120.0, 48_000);
        for i in 0..16u64 {
            let s = (i as f64 * l) as u64;
            assert_eq!(
                schritt_aus(s, 0, 120.0, 48_000, Raster::Sechzehntel),
                i as usize,
                "Schritt {i} bei Sample {s}"
            );
        }
    }

    #[test]
    fn kurz_vor_dem_schritt_zaehlt_schon_der_schritt() {
        let l = pro_schritt(120.0, 48_000);
        // Eine Viertel-Schrittdauer zu früh: das ist näher am nächsten Fach
        // nicht — aber drei Viertel zu früh schon.
        let knapp_davor = (4.0 * l - 0.25 * l) as u64;
        assert_eq!(
            schritt_aus(knapp_davor, 0, 120.0, 48_000, Raster::Sechzehntel),
            4,
            "eine Viertel-Schrittdauer zu früh gehört noch auf 4"
        );
        let frueh = (4.0 * l - 0.75 * l) as u64;
        assert_eq!(
            schritt_aus(frueh, 0, 120.0, 48_000, Raster::Sechzehntel),
            3,
            "drei Viertel zu früh gehört auf 3"
        );
    }

    #[test]
    fn die_halbe_schrittdauer_rundet_vorwaerts() {
        let l = pro_schritt(120.0, 48_000);
        let mitte = (2.0 * l + 0.5 * l) as u64;
        assert_eq!(
            schritt_aus(mitte, 0, 120.0, 48_000, Raster::Sechzehntel),
            3,
            "genau in der Mitte zwischen 2 und 3 wird aufgerundet"
        );
    }

    #[test]
    fn ueber_die_taktgrenze_laeuft_es_um() {
        let l = pro_schritt(120.0, 48_000);
        let fast_takt_ende = (15.7 * l) as u64;
        assert_eq!(
            schritt_aus(fast_takt_ende, 0, 120.0, 48_000, Raster::Sechzehntel),
            0
        );
        // Und der dritte Takt zählt wieder von vorn.
        let dritter_takt = (2.0 * 16.0 * l + 5.0 * l) as u64;
        assert_eq!(
            schritt_aus(dritter_takt, 0, 120.0, 48_000, Raster::Sechzehntel),
            5
        );
    }

    #[test]
    fn achtel_treffen_nur_geradzahlige_schritte() {
        let l = pro_schritt(120.0, 48_000);
        assert_eq!(
            schritt_aus((3.0 * l) as u64, 0, 120.0, 48_000, Raster::Achtel),
            4
        );
        // 5 liegt genau zwischen 4 und 6, und die Mitte rundet vorwärts.
        assert_eq!(
            schritt_aus((5.0 * l) as u64, 0, 120.0, 48_000, Raster::Achtel),
            6
        );
        // Alle Ergebnisse sind gerade.
        for i in 0..32u64 {
            let s = schritt_aus(
                (i as f64 * l * 0.5) as u64,
                0,
                120.0,
                48_000,
                Raster::Achtel,
            );
            assert_eq!(s % 2, 0, "Achtelraster traf Schritt {s}");
        }
    }

    #[test]
    fn langsam_und_schnell_treffen_genauso() {
        for bpm in [40.0f32, 220.0] {
            let l = pro_schritt(bpm, 44_100);
            for i in 0..16u64 {
                assert_eq!(
                    schritt_aus((i as f64 * l) as u64, 0, bpm, 44_100, Raster::Sechzehntel),
                    i as usize,
                    "BPM {bpm}, Schritt {i}"
                );
            }
        }
    }

    #[test]
    fn ein_nullpunkt_verschiebt_das_raster() {
        let l = pro_schritt(120.0, 48_000);
        let start = (4.0 * l) as u64;
        // Sechs Schritte nach dem Nullpunkt gespielt.
        let s = start + (6.0 * l) as u64;
        assert_eq!(schritt_aus(s, start, 120.0, 48_000, Raster::Sechzehntel), 6);
        // Vor dem Nullpunkt gibt es keine negative Zeit.
        assert_eq!(schritt_aus(0, start, 120.0, 48_000, Raster::Sechzehntel), 0);
    }

    #[test]
    fn unbrauchbare_werte_geben_null_statt_zu_teilen() {
        assert_eq!(schritt_aus(1000, 0, 0.0, 48_000, Raster::Sechzehntel), 0);
        assert_eq!(schritt_aus(1000, 0, -5.0, 48_000, Raster::Sechzehntel), 0);
        assert_eq!(
            schritt_aus(1000, 0, f32::NAN, 48_000, Raster::Sechzehntel),
            0
        );
        assert_eq!(schritt_aus(1000, 0, 120.0, 0, Raster::Sechzehntel), 0);
    }

    #[test]
    fn das_ergebnis_liegt_immer_im_muster() {
        // Auch weit hinten und bei krummem Tempo: nie ausserhalb 0..16.
        for i in 0..500u64 {
            let s = schritt_aus(i * 4237, 0, 133.7, 48_000, Raster::Sechzehntel);
            assert!(s < SCHRITTE, "Schritt {s} liegt ausserhalb des Musters");
        }
    }

    /// Der Umfang der Aufnahme ist der des Schrittrasters — nicht der der Klaviatur,
    /// die bis 127 reicht.
    ///
    /// Die Zahlen stehen hier als Literale: Weitet jemand das Raster,
    /// faellt dieser Test und fragt, ob die Aufnahme mitgehen soll.
    #[test]
    fn aufnehmbar_ist_genau_was_ein_schritt_traegt() {
        assert_eq!(RASTER_NOTEN, 24..=60, "der Umfang des Schrittrasters");
        for note in 0u8..=255 {
            assert_eq!(aufnehmbar(note), (24..=60).contains(&note), "Note {note}");
            assert_eq!(absage(note).is_none(), aufnehmbar(note), "Note {note}");
        }
    }

    #[test]
    fn die_absage_nennt_ton_umfang_und_grund() {
        assert_eq!(
            absage(84).expect("C6 passt in keinen Schritt"),
            "Note 84 liegt nicht zwischen 24 und 60 - bei laufender Aufnahme nimmt die Klaviatur nur Töne an, die ein Schritt tragen kann"
        );
        // Die Raender: 23 und 61 bekommen sie, 24 und 60 nicht.
        assert!(absage(23).is_some() && absage(61).is_some());
        assert!(absage(24).is_none() && absage(60).is_none());
    }

    #[test]
    fn namen_gehen_hin_und_zurueck() {
        assert_eq!(Raster::von_name("1/16"), Some(Raster::Sechzehntel));
        assert_eq!(Raster::von_name("1/8"), Some(Raster::Achtel));
        assert_eq!(Raster::von_name("1/32"), None);
        assert_eq!(Raster::von_name(""), None);
        // Die Namen der Fehlermeldung sind dieselben, die angenommen werden.
        for n in Raster::erlaubte_namen().split(", ") {
            assert!(Raster::von_name(n).is_some(), "Name {n:?} wird abgewiesen");
        }
        assert_eq!(Raster::default(), Raster::Sechzehntel);
    }
}
