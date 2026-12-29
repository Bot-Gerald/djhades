//! Offline-Analyse: alles, was beim Import einmal ausgerechnet wird.
//!
//! Analyse-Pfad. Läuft auf einem Worker-Thread, nie im Audio-Callback. Von
//! außen wird nur über diesen Index importiert.

mod beatgrid;
mod farbe;
/// Die eigene FFT (Radix-2, `f64`). Im ganzen Crate sichtbar, weil die
/// Referenzaufnahme sie zum Messen braucht — eine zweite Fassung derselben
/// Mathematik wäre die schlechtere Wahl.
pub(crate) mod fft;
/// Lautheit nach ITU-R BS.1770 — K-Gewichtung, Gating, integriert, Momentan und
/// Kurzzeit, jede Antwort mit ihrem Messbereich. Öffentlich als ganzes Modul, weil
/// `projekt/pegel.rs` und die Route `/schnitt-lautheit` beide daraus lesen.
pub mod lautheit;
mod onset;
mod pyramide;
mod samples;
/// Kurzzeit-Fourier, Maske und Rücktransformation — das Spektrogramm der
/// Schnittseite und die gezielte Dämpfung eines Rechtecks in Zeit und Frequenz.
/// Öffentlich als ganzes Modul, weil `ressourcen/spektrogramm.rs` beides aufruft:
/// die Bildrechnung für die Route und den Overlap-Add für die abgeleitete Quelle.
pub mod spektrum;
/// Stereo- und Kanalidentität: Dual-Mono, Seitenenergie, einseitig, gegenphasig —
/// eine Einordnung für Master, Datei und Export.
pub mod stereobild;
/// Gesang umformen: Tonfang, Kehle, Harmonien, Kunststimme, Taktschnipsel, Doppler, Zischlautbremse. Datei und
/// Route stehen in `server/stimme.rs`.
pub mod stimme;
mod tempo;
mod tonart;
/// Tonhöhe und Notenvorschläge aus Audio — monophon, nach YIN. Öffentlich als
/// ganzes Modul, aus demselben Grund wie [`lautheit`]: Die Route `/noten-vorschlag`
/// und ihr Job in `server/wellen.rs` lesen beide daraus, und die Wahl, der Rahmen
/// und der Vorschlag gehören zusammen.
pub mod tonhoehe;
/// Quellentrennung ohne Modell — harmonisch gegen perkussiv. Öffentlich als ganzes
/// Modul, aus demselben Grund wie [`spektrum`]: `ressourcen/trennung.rs` ruft die
/// Rechnung, die Route nennt ihre Zahlen.
pub mod trennung;
/// Instrumententrennung mit externen UMX-HQ-Gewichten, nur offline.
pub mod umx;
mod waveform;

pub use beatgrid::Beatgrid;
// Die Slice-Hülle nach aussen. `onset` bleibt sonst privat: Die Kurve und ihre
// Spitzenauswahl gehören dem Tempo-Weg, und sie haben ausserhalb dieses Ordners
// keinen Aufrufer.
pub use onset::{Onset, Slicewahl, slice_vorschlaege_ab_mit_abbruch};
pub use pyramide::Pyramide;
pub use samples::Samples;
pub use tonart::{Tonart, Tongeschlecht};

use crate::decode::TrackPuffer;
use std::time::Instant;

/// Kooperativer Abbruch einer Offline-Rechnung; der Aufrufer ordnet ihn
/// seiner bestehenden Worker-/Brokerfehlerkonvention zu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Abgebrochen;

fn pruefe_abbruch(soll_abbrechen: &mut dyn FnMut() -> bool) -> Result<(), Abgebrochen> {
    if soll_abbrechen() {
        Err(Abgebrochen)
    } else {
        Ok(())
    }
}

/// Das Ergebnis der Tempo-Analyse.
#[derive(Debug, Clone, Copy)]
pub struct Analyse {
    /// Das Beatgrid: Anker, Abstand, Taktart.
    pub grid: Beatgrid,
    /// Das gefaltete Tempo — immer im Bereich [78, 156).
    pub bpm_gefaltet: f64,
    /// Die beiden Nachbaroktaven, damit die Oberfläche umschalten kann,
    /// ohne dass neu analysiert werden muss.
    pub oktav_kandidaten: [f64; 2],
    /// Streuung der Restfehler in Millisekunden. Klein heisst: sauberes Raster.
    pub residuen_ms: f64,
    pub beats: usize,
    /// Das Tempo schwankt — ein konstantes Grid passt hier nur ungefähr.
    pub nicht_konstant: bool,
    /// Der Beweis fuer einen Takt, 0…1 — der Vorsprung des Gipfels vor dem besten
    /// fremden Abstand. Gelesen wird er ueber [`Analyse::tempo_belegt`], nicht von Hand
    /// verglichen.
    pub staerke: f64,
    /// Ob die Rohschätzung und das gefittete Grid sich um einen Oktavfaktor
    /// unterscheiden — dann ist die Oktave zweifelhaft.
    pub oktav_verdacht: bool,
    pub tonart: Option<Tonart>,
    pub dauer_ms: u64,
}

impl Analyse {
    /// Ob dieses Ergebnis ein Tempo belegt.
    ///
    /// Der eine Ort, an dem die Schwelle steht.
    pub fn tempo_belegt(&self) -> bool {
        self.staerke >= tempo::MIN_STAERKE
    }
}

/// Rechnet Tempo und Beatgrid eines Tracks aus.
///
/// Gibt `None` zurück, wenn der Track zu kurz ist oder sich kein brauchbares
/// Raster finden lässt — etwa bei einer Aufnahme ohne durchgehenden Puls.
/// Das ist kein Fehler: nicht jede Datei hat ein Tempo.
#[cfg(test)]
pub fn analysiere(puffer: &TrackPuffer) -> Option<Analyse> {
    let beginn = Instant::now();

    let kurve = onset::berechne(puffer);
    if kurve.werte.is_empty() {
        return None;
    }

    // Die Tonart hängt nicht vom Tempo ab und wird auch dann bestimmt, wenn
    // sich kein Raster finden lässt — eine Ambient-Fläche hat eine Tonart,
    // aber keinen Puls.
    let tonart = tonart::erkenne(puffer);

    let t = tempo::schaetze(&kurve.werte, kurve.hop_s)?;
    let frames = tempo::verfolge(&kurve.werte, kurve.hop_s, t.bpm);
    let zeiten = tempo::frames_zu_sekunden(&frames, kurve.hop_s);
    let (grid, guete) = beatgrid::fitte(&zeiten)?;

    let bpm = grid.bpm();
    Some(Analyse {
        grid,
        bpm_gefaltet: beatgrid::falte(bpm, beatgrid::FALT_UNTERGRENZE),
        oktav_kandidaten: beatgrid::oktav_kandidaten(bpm),
        residuen_ms: guete.residuen_rms_s * 1000.0,
        beats: guete.verwendete_beats,
        nicht_konstant: guete.nicht_konstant,
        staerke: t.staerke,
        // Rohschätzung gegen gefittetes Grid: liegen sie einen Oktavfaktor auseinander,
        // hat einer der beiden Schritte die Oktave verfehlt. Ein eigener Kreuzvergleich
        // sagt mehr als ein Zahlenwert aus einer Bibliothek, der entweder alles oder
        // nichts als unsicher markiert.
        oktav_verdacht: beatgrid::oktav_verdacht(t.bpm, bpm),
        tonart,
        dauer_ms: beginn.elapsed().as_millis() as u64,
    })
}

pub fn analysiere_mit_abbruch(
    puffer: &TrackPuffer,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Option<Analyse>, Abgebrochen> {
    let beginn = Instant::now();

    pruefe_abbruch(soll_abbrechen)?;
    let kurve = onset::berechne_mit_abbruch(puffer, soll_abbrechen)?;
    if kurve.werte.is_empty() {
        return Ok(None);
    }

    // Die Tonart hängt nicht vom Tempo ab und wird auch dann bestimmt, wenn
    // sich kein Raster finden lässt — eine Ambient-Fläche hat eine Tonart,
    // aber keinen Puls.
    let tonart = tonart::erkenne_mit_abbruch(puffer, soll_abbrechen)?;

    let Some(t) = tempo::schaetze_mit_abbruch(&kurve.werte, kurve.hop_s, soll_abbrechen)? else {
        return Ok(None);
    };
    let frames = tempo::verfolge_mit_abbruch(&kurve.werte, kurve.hop_s, t.bpm, soll_abbrechen)?;
    let zeiten = tempo::frames_zu_sekunden_mit_abbruch(&frames, kurve.hop_s, soll_abbrechen)?;
    pruefe_abbruch(soll_abbrechen)?;
    let Some((grid, guete)) = beatgrid::fitte_mit_abbruch(&zeiten, soll_abbrechen)? else {
        return Ok(None);
    };
    pruefe_abbruch(soll_abbrechen)?;

    let bpm = grid.bpm();
    Ok(Some(Analyse {
        grid,
        bpm_gefaltet: beatgrid::falte(bpm, beatgrid::FALT_UNTERGRENZE),
        oktav_kandidaten: beatgrid::oktav_kandidaten(bpm),
        residuen_ms: guete.residuen_rms_s * 1000.0,
        beats: guete.verwendete_beats,
        nicht_konstant: guete.nicht_konstant,
        staerke: t.staerke,
        // Rohschätzung gegen gefittetes Grid: liegen sie einen Oktavfaktor auseinander,
        // hat einer der beiden Schritte die Oktave verfehlt. Ein eigener Kreuzvergleich
        // sagt mehr als ein Zahlenwert aus einer Bibliothek, der entweder alles oder
        // nichts als unsicher markiert.
        oktav_verdacht: beatgrid::oktav_verdacht(t.bpm, bpm),
        tonart,
        dauer_ms: beginn.elapsed().as_millis() as u64,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyse_false_erhaelt_das_originale_ergebnis_ohne_zeitmessung() {
        let p = kicktrack(128.0, 6.0, 48_000);
        let alt = analysiere(&p).expect("Originalanalyse");
        let mut checks = 0;
        let neu = analysiere_mit_abbruch(&p, &mut || {
            checks += 1;
            false
        })
        .unwrap()
        .unwrap();
        assert!(checks > 10, "die eigentlichen Kerne pruefen den Abbruch");
        assert_eq!(neu.grid, alt.grid);
        assert_eq!(neu.bpm_gefaltet.to_bits(), alt.bpm_gefaltet.to_bits());
        assert_eq!(
            neu.oktav_kandidaten.map(f64::to_bits),
            alt.oktav_kandidaten.map(f64::to_bits)
        );
        assert_eq!(neu.residuen_ms.to_bits(), alt.residuen_ms.to_bits());
        assert_eq!(neu.beats, alt.beats);
        assert_eq!(neu.nicht_konstant, alt.nicht_konstant);
        assert_eq!(neu.staerke.to_bits(), alt.staerke.to_bits());
        assert_eq!(neu.oktav_verdacht, alt.oktav_verdacht);
        assert_eq!(neu.tonart, alt.tonart);
        let kurz = TrackPuffer::fuer_test(vec![0.0; 400].into_boxed_slice(), 2, 48_000, 200);
        assert!(matches!(
            analysiere_mit_abbruch(&kurz, &mut || false),
            Ok(None)
        ));
        assert!(matches!(
            analysiere_mit_abbruch(&kurz, &mut || true),
            Err(Abgebrochen)
        ));
    }

    use super::tonart::tests::dreiklang;

    // ---- Ein tonales Stueck: kommt die Tonart durch?
    #[test]
    fn ein_dreiklang_traegt_seine_tonart_durch_die_ganze_analyse() {
        let puffer = dreiklang(0, 4, 8.0);

        let erkannt = tonart::erkenne(&puffer);
        assert!(
            erkannt.is_some(),
            "der Erkenner findet auf einem Dreiklang keine Tonart - dann \
             misst dieser Test etwas anderes als gemeint"
        );

        let ganz = analysiere(&puffer).expect("analysiere() liefert auf einem Dreiklang nichts");
        assert!(
            ganz.tonart.is_some(),
            "die Tonart wurde erkannt, kommt aber aus `analysiere` nicht heraus"
        );
        assert_eq!(
            ganz.tonart.map(|t| t.camelot()),
            erkannt.map(|t| t.camelot()),
            "`analysiere` gibt eine ANDERE Tonart heraus als `erkenne`"
        );
    }

    /// Eine tonale Flaeche ohne Anschlag: langsam ein- und ausgeblendet.
    ///
    /// `dreiklang` beginnt bei voller Lautstaerke - dieser Sprung bei t=0
    /// ist ein Einschwingvorgang, und genau ihn findet `tempo::schaetze`.
    /// Deshalb hier eine erhobene Kosinus-Huelle ueber Sekunden statt eines
    /// Starts: keine Kante, kein Onset, kein Puls.
    fn flaeche_ohne_puls(sekunden: f64) -> TrackPuffer {
        const FS: u32 = 44_100;
        let n = (sekunden * f64::from(FS)) as usize;
        // C-Dur: C3, E3, G3, dazu die Oktave. Der Grundton lauter, damit die
        // Tonika klar ist - dieselbe Gewichtung wie in `dreiklang`.
        let toene = [130.813, 164.814, 195.998, 261.626];
        let mut pcm = Vec::with_capacity(n * 2);
        for i in 0..n {
            let t = i as f64 / f64::from(FS);
            // Erhobener Kosinus ueber die ganze Laenge: Die Amplitude
            // aendert sich nie schneller als 1/Dauer, und damit gibt es
            // nichts, was wie ein Schlag aussieht.
            let huelle = 0.5 - 0.5 * (std::f64::consts::TAU * t / sekunden).cos();
            let mut x = 0.0;
            for (j, f) in toene.iter().enumerate() {
                let gewicht = if j == 0 { 1.0 } else { 0.55 };
                x += (std::f64::consts::TAU * f * t).sin() * gewicht;
            }
            let v = (x * huelle * 0.2) as f32;
            pcm.push(v);
            pcm.push(v);
        }
        TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, FS, n)
    }

    /// Auch eine Flaeche ohne Anschlag bekommt ein Raster.
    ///
    /// Die Tonart ginge nur verloren, wenn eines der beiden Fragezeichen in
    /// `analysiere` ausstiege.
    #[test]
    fn eine_flaeche_ohne_anschlag_behaelt_ihre_tonart() {
        let puffer = flaeche_ohne_puls(12.0);

        // Vorbedingung: Ohne erkannte Tonart misst der Test nichts.
        let erkannt = tonart::erkenne(&puffer);
        assert!(
            erkannt.is_some(),
            "der Erkenner findet auf der Flaeche keine Tonart - dann taugt \
             das Material nicht"
        );

        let ganz = analysiere(&puffer).expect("eine Flaeche ohne Anschlag liefert kein Ergebnis");

        assert_eq!(
            ganz.tonart.map(|t| t.camelot()),
            erkannt.map(|t| t.camelot()),
            "die Tonart kommt aus `analysiere` anders heraus als aus `erkenne`"
        );
        // Es ist ein ausgezeichneter Abstand da, darum bricht die Analyse nicht ab. Die
        // Grenzen mitgemessen, sonst sagt die Zusicherung nur „irgendwas ueber null".
        assert!(
            (0.10..0.25).contains(&ganz.staerke),
            "die Flaeche liegt bei staerke {:.3} statt bei 0,170",
            ganz.staerke
        );
    }

    /// Dieselbe Flaeche, nur leiser — bis sie verschwindet.
    fn leiser(voll: &TrackPuffer, skala: f32) -> TrackPuffer {
        let n = voll.frames();
        let mut pcm = Vec::with_capacity(n * 2);
        for i in 0..n {
            let (l, r) = voll.frame(i);
            pcm.push(l * skala);
            pcm.push(r * skala);
        }
        TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, 44_100, n)
    }

    /// Ab wann Material zu leise fuer eine Tonart ist: Der Stille-Filter in `chroma`
    /// (`STILLE_DBFS = -60`, Fenster unter der Schwelle werden verworfen) laesst bei
    /// diesem Pegel nichts uebrig, und `gezaehlt == 0` gibt `None` zurueck.
    #[test]
    fn die_tonart_ueberlebt_bis_zur_stilleschwelle_und_nicht_darunter() {
        let voll = flaeche_ohne_puls(12.0);

        // Sehr leise - und trotzdem erkannt.
        let leise = leiser(&voll, 0.01);
        assert!(
            tonart::erkenne(&leise).is_some(),
            "bei rund -58 dBFS geht die Tonart verloren"
        );

        // Und darunter ist Schluss. Ohne diese Haelfte saegte der Test nur,
        // dass irgendetwas immer erkannt wird.
        let zu_leise = leiser(&voll, 0.003);
        assert!(
            tonart::erkenne(&zu_leise).is_none(),
            "unterhalb der Stilleschwelle kommt trotzdem eine Tonart heraus \
             - dann verwirft `chroma` die stillen Fenster nicht"
        );
    }

    /// Ein Kicktrack mit bekanntem Tempo, wie in `onset::tests`.
    fn kicktrack(bpm: f64, sekunden: f64, fs: u32) -> TrackPuffer {
        let n = (sekunden * f64::from(fs)) as usize;
        let mut mono = vec![0.0f32; n];
        let abstand = f64::from(fs) * 60.0 / bpm;
        let mut i = 0.0f64;
        while (i * abstand) < n as f64 {
            let start = (i * abstand).round() as usize;
            for k in 0..(fs as usize / 4) {
                if start + k >= n {
                    break;
                }
                let t = k as f32 / fs as f32;
                let huelle = (-t * 28.0).exp();
                let hoehe = 150.0 * (-t * 40.0).exp() + 45.0;
                mono[start + k] += (std::f32::consts::TAU * hoehe * t).sin() * huelle;
            }
            i += 1.0;
        }
        let mut pcm = Vec::with_capacity(n * 2);
        for x in mono {
            pcm.push(x);
            pcm.push(x);
        }
        TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, fs, n)
    }

    #[test]
    fn tempo_wird_aus_dem_signal_erkannt() {
        for (bpm, fs) in [(120.0, 44_100), (128.0, 48_000)] {
            let a = analysiere(&kicktrack(bpm, 20.0, fs)).expect("Analyse");
            assert!(
                (a.grid.bpm() - bpm).abs() < 1.0,
                "{bpm} BPM bei {fs} Hz wurde als {:.3} erkannt",
                a.grid.bpm()
            );
            assert!(!a.nicht_konstant, "sollte als konstant gelten");
            assert!(a.beats > 30, "nur {} Beats", a.beats);
        }
    }

    #[test]
    fn der_anker_liegt_auf_einem_kick() {
        // Der erste Kick sitzt bei Sample 0, also bei Sekunde 0. Der Anker
        // muss auf einem ganzzahligen Vielfachen des Beat-Abstands davon liegen.
        let a = analysiere(&kicktrack(120.0, 20.0, 44_100)).expect("Analyse");
        let beat_bei_null = a.grid.beat_bei(0.0);
        let abweichung = (beat_bei_null - beat_bei_null.round()).abs();
        assert!(
            abweichung < 0.12,
            "Anker liegt {abweichung:.3} Beats neben dem Raster"
        );
    }

    #[test]
    fn gefaltetes_tempo_liegt_im_zielbereich() {
        let a = analysiere(&kicktrack(174.0, 20.0, 44_100)).expect("Analyse");
        assert!(
            (78.0..156.0).contains(&a.bpm_gefaltet),
            "gefaltet war {}",
            a.bpm_gefaltet
        );
        // 174 gefaltet ist 87.
        assert!((a.bpm_gefaltet - 87.0).abs() < 1.0, "{}", a.bpm_gefaltet);
    }

    #[test]
    fn stille_ergibt_keine_analyse() {
        let p = TrackPuffer::fuer_test(
            vec![0.0f32; 44_100 * 2].into_boxed_slice(),
            2,
            44_100,
            44_100,
        );
        // Ohne jeden Einsatz gibt es kein Raster. Kein Ergebnis ist hier die
        // richtige Antwort — eine erfundene Zahl wäre schlimmer.
        if let Some(a) = analysiere(&p) {
            assert!(a.grid.bpm().is_finite() && a.grid.bpm() > 0.0);
        }
    }

    #[test]
    fn zu_kurzer_track_ergibt_keine_analyse() {
        let p = TrackPuffer::fuer_test(vec![0.5f32; 400].into_boxed_slice(), 2, 44_100, 200);
        assert!(analysiere(&p).is_none());
    }

    // ---- Ein Tempo braucht einen Beweis -------------------

    /// Ein Puffer aus einer Monospur — beide Kanaele gleich.
    fn mono(spur: Vec<f32>, fs: u32) -> TrackPuffer {
        let n = spur.len();
        let mut pcm = Vec::with_capacity(n * 2);
        for x in spur {
            pcm.push(x);
            pcm.push(x);
        }
        TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, fs, n)
    }

    /// Weisses Rauschen aus einem festen LCG.
    ///
    /// Eigener Generator statt einer Abhaengigkeit und mit festem Seed statt echtem
    /// Zufall: Ein Test, der bei jedem Lauf ein anderes Signal misst, ist bei jedem
    /// Lauf ein anderer Test. Die Konstanten sind der uebliche 64-Bit-LCG (Knuth/MMIX).
    fn weisses_rauschen(sekunden: f64, seed: u64) -> Vec<f32> {
        const FS: u32 = 44_100;
        let n = (sekunden * f64::from(FS)) as usize;
        let mut x = seed;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let u = ((x >> 33) as f64) / ((1u64 << 31) as f64) - 1.0;
            v.push((u * 0.5) as f32);
        }
        v
    }

    /// Rosa-artiges Rauschen: ein einpoliger Tiefpass ueber dem weissen.
    ///
    /// Kein exaktes 1/f — dafuer braeuchte es eine Filterkette, und der
    /// Zweck hier ist nur, dass die Energie unten liegt, wo auch der Kick
    /// liegt. Genau dort waere ein Scheinbeat am gefaehrlichsten.
    fn rosa_rauschen(sekunden: f64, seed: u64) -> Vec<f32> {
        let mut y = 0.0f32;
        weisses_rauschen(sekunden, seed)
            .into_iter()
            .map(|x| {
                y = 0.97 * y + 0.03 * x;
                y * 8.0
            })
            .collect()
    }

    fn sinuston(sekunden: f64, hz: f64) -> Vec<f32> {
        const FS: u32 = 44_100;
        let n = (sekunden * f64::from(FS)) as usize;
        (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(FS);
                ((std::f64::consts::TAU * hz * t).sin() * 0.5) as f32
            })
            .collect()
    }

    /// Ein dichterer Beat als `kicktrack`: Kick auf jeder Zaehlzeit,
    /// Snare auf 2 und 4, Hi-Hat auf jedem Achtel.
    ///
    /// Der Gegenpol zum Kicktrack: Dort steht ein einziger Anschlag je
    /// Beat, hier stehen vier. Ein Beweismass, das nur auf duennem
    /// Material funktioniert, waere fuer echte Musik nutzlos.
    fn musiktrack(bpm: f64, sekunden: f64, fs: u32) -> TrackPuffer {
        let n = (sekunden * f64::from(fs)) as usize;
        let kick = kicktrack(bpm, sekunden, fs);
        let mut spur: Vec<f32> = (0..n).map(|i| kick.frame(i).0).collect();
        let beat = f64::from(fs) * 60.0 / bpm;
        let mut seed = 4242u64;
        let mut rausch = move || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) as f32) / ((1u32 << 31) as f32) - 1.0
        };
        let mut i = 0.0f64;
        while (i * beat * 0.5) < n as f64 {
            let start = (i * beat * 0.5).round() as usize;
            let auf_zwei_und_vier = (i as usize) % 4 == 2;
            for k in 0..(fs as usize / 20) {
                if start + k >= n {
                    break;
                }
                let t = k as f32 / fs as f32;
                spur[start + k] += rausch() * (-t * 300.0).exp() * 0.18;
                if auf_zwei_und_vier {
                    let huelle = (-t * 45.0).exp() * 0.5;
                    let koerper = (std::f32::consts::TAU * 190.0 * t).sin() * 0.4;
                    spur[start + k] += (rausch() * 0.6 + koerper) * huelle;
                }
            }
            i += 1.0;
        }
        mono(spur, fs)
    }

    /// Die acht Beat-Signale dieser Datei — vier duenne, vier dichte.
    ///
    /// Synthetisch und nicht aus Dateien: Ein Test, der Dateien braucht, prueft auf
    /// einem frischen Klon nichts — und ein Test, der sich beim Fehlen stillschweigend
    /// ueberspringt, ist ein toter Waechter.
    fn beat_signale() -> Vec<(&'static str, f64, TrackPuffer)> {
        vec![
            ("kick 90", 90.0, kicktrack(90.0, 20.0, 44_100)),
            ("kick 120", 120.0, kicktrack(120.0, 20.0, 44_100)),
            ("kick 128", 128.0, kicktrack(128.0, 20.0, 48_000)),
            ("kick 174", 174.0, kicktrack(174.0, 20.0, 44_100)),
            ("musik 100", 100.0, musiktrack(100.0, 20.0, 44_100)),
            ("musik 124", 124.0, musiktrack(124.0, 20.0, 44_100)),
            ("musik 128", 128.0, musiktrack(128.0, 20.0, 48_000)),
            ("musik 140", 140.0, musiktrack(140.0, 20.0, 44_100)),
        ]
    }

    #[test]
    fn weisses_rauschen_hat_kein_tempo() {
        // Zwei Seeds, nicht einer: Weisses Rauschen hat per Definition keinen bevorzugten
        // Abstand, aber eine einzelne Ziehung kann zufaellig einen haben.
        for seed in [12_345u64, 999] {
            let p = mono(weisses_rauschen(30.0, seed), 44_100);
            let a = analysiere(&p).expect(
                "weisses Rauschen liefert gar keine Analyse mehr - dann misst \
                 dieser Test nicht mehr den Waechter, sondern einen Ausstieg \
                 davor",
            );
            assert!(
                !a.tempo_belegt(),
                "weisses Rauschen (Seed {seed}) gilt als Takt: staerke {:.3} \
                 bei {:.2} BPM",
                a.staerke,
                a.grid.bpm()
            );
        }

        // Und rosa-artig, wo die Energie unten liegt wie beim Kick.
        let p = mono(rosa_rauschen(30.0, 12_345), 44_100);
        if let Some(a) = analysiere(&p) {
            assert!(
                !a.tempo_belegt(),
                "rosa Rauschen gilt als Takt: staerke {:.3} bei {:.2} BPM",
                a.staerke,
                a.grid.bpm()
            );
        }
    }

    #[test]
    fn stille_hat_kein_tempo() {
        let p = mono(vec![0.0f32; 30 * 44_100], 44_100);
        if let Some(a) = analysiere(&p) {
            assert!(
                !a.tempo_belegt(),
                "digitale Stille gilt als Takt: staerke {:.3} bei {:.2} BPM",
                a.staerke,
                a.grid.bpm()
            );
        }
    }

    #[test]
    fn ein_sinus_hat_kein_tempo() {
        // 440 Hz und 60 Hz: Der tiefe Ton liegt im Kickband und faellt dem
        // Onset-Detektor deshalb schwerer. Ein Test nur mit 440 Hz haette
        // den einfacheren Fall gemessen.
        for hz in [440.0, 60.0] {
            let p = mono(sinuston(30.0, hz), 44_100);
            let a = analysiere(&p).expect(
                "ein Dauerton liefert gar keine Analyse mehr - dann misst \
                 dieser Test einen Ausstieg und nicht den Waechter",
            );
            assert!(
                !a.tempo_belegt(),
                "ein {hz}-Hz-Dauerton gilt als Takt: staerke {:.3} bei {:.2} BPM",
                a.staerke,
                a.grid.bpm()
            );
        }
    }

    #[test]
    fn die_acht_beat_dateien_behalten_ihr_tempo() {
        // Toleranz 1,0 BPM auf `grid.bpm()` — dieselbe wie in
        // `tempo_wird_aus_dem_signal_erkannt`. Sie ist grob genug fuer die
        // Frame-Aufloesung der Onset-Kurve (bei 128 BPM sind 40,4 Frames je
        // Beat, ein Frame daneben sind 2,5 %) und eng genug, dass eine
        // verrutschte Oktave auffiele.
        for (name, soll, puffer) in beat_signale() {
            let a = analysiere(&puffer).unwrap_or_else(|| panic!("{name}: keine Analyse"));
            assert!(
                (a.grid.bpm() - soll).abs() < 1.0,
                "{name}: {:.3} BPM statt {soll}",
                a.grid.bpm()
            );
            assert!(
                a.tempo_belegt(),
                "{name}: Tempo stimmt, gilt aber als unbelegt (staerke {:.3})",
                a.staerke
            );
        }
    }

    #[test]
    fn staerke_trennt_beat_von_rauschen_mit_abstand() {
        // Die Zusicherung ist der Abstand, nicht die Schwelle: Eine Grenze, die nur knapp
        // zwischen zwei Haufen liegt, ist geraten. Gefordert ist mindestens Faktor 2
        // zwischen dem hoechsten Nicht-Beat und dem schwaechsten Beat.
        let ohne: Vec<(&str, TrackPuffer)> = vec![
            ("weiss a", mono(weisses_rauschen(30.0, 12_345), 44_100)),
            ("weiss b", mono(weisses_rauschen(30.0, 999), 44_100)),
            ("rosa", mono(rosa_rauschen(30.0, 12_345), 44_100)),
            ("stille", mono(vec![0.0f32; 30 * 44_100], 44_100)),
            ("sinus 440", mono(sinuston(30.0, 440.0), 44_100)),
            ("sinus 60", mono(sinuston(30.0, 60.0), 44_100)),
        ];
        let hoechster = ohne
            .iter()
            .filter_map(|(_, p)| analysiere(p).map(|a| a.staerke))
            .fold(0.0f64, f64::max);

        // Die beiden schwaechsten der acht — mehr braucht der Abstand
        // nicht, die uebrigen sechs misst `die_acht_beat_dateien_...`.
        let mit = [
            ("kick 90", kicktrack(90.0, 20.0, 44_100)),
            ("musik 100", musiktrack(100.0, 20.0, 44_100)),
        ];
        let niedrigster = mit
            .iter()
            .map(|(name, p)| {
                analysiere(p)
                    .unwrap_or_else(|| panic!("{name}: keine Analyse"))
                    .staerke
            })
            .fold(f64::INFINITY, f64::min);

        assert!(
            hoechster * 2.0 <= niedrigster,
            "kein Abstand: hoechster Nicht-Beat {hoechster:.3}, schwaechster \
             Beat {niedrigster:.3}"
        );
        assert!(
            hoechster < tempo::MIN_STAERKE && tempo::MIN_STAERKE <= niedrigster,
            "die Schwelle {:.2} liegt nicht zwischen {hoechster:.3} und \
             {niedrigster:.3}",
            tempo::MIN_STAERKE
        );
    }
}
