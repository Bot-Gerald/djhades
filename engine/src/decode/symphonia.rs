//! Der Decoder auf Basis von symphonia 0.6.1.
//!
//! Version exakt gepinnt. Die API von 0.6: `get_probe().probe()` liefert den Reader
//! direkt, `GenericAudioBufferRef::copy_to_slice_interleaved` füllt den Puffer,
//! `next_packet()` gibt `Result<Option<Packet>>` zurück. symphonia wird unverändert
//! benutzt, dann ist statisches Linken unproblematisch.

#[cfg(test)]
use std::fs::File;
use std::path::Path;

use tracing::warn;

use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::{TimeBase, Timestamp};

use super::TrackPuffer;

/// Obergrenze für einen einzelnen Track im Arbeitsspeicher.
///
/// 500 MiB entsprechen rund 24 Minuten Stereo `f32` bei 48 kHz. Ein 90-Minuten-
/// Mitschnitt würde den Speicher sonst unbemerkt sprengen.
const MAX_BYTES: usize = 500 * 1024 * 1024;

/// Fällt keine Längenangabe an, wird mit dieser Dauer vorreserviert.
const FALLBACK_SEKUNDEN: u64 = 300;

/// Schneidet das Anhaengsel `(os error N)` von einer Systemmeldung ab.
///
/// Windows und std haengen die Fehlernummer an den lesbaren Satz. Fuer
/// jemanden, der eine Datei sucht, ist sie Rauschen; im Log steht sie
/// weiterhin vollstaendig.
#[cfg(test)]
fn ohne_os_nummer(text: &str) -> &str {
    match text.find(" (os error ") {
        Some(i) => text[..i].trim_end(),
        None => text,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DecodeFehler {
    // Ohne das Beschneiden endet jede Meldung auf "(os error 3)" - eine
    // Zahl, die niemandem hilft und den lesbaren Teil verdeckt.
    #[cfg(test)]
    #[error("Datei nicht lesbar: {}", ohne_os_nummer(.0))]
    Datei(String),

    #[error("Format nicht erkannt: {0}")]
    Format(String),

    #[error("Datei enthält keine Audiospur")]
    KeineAudiospur,

    #[error("Codec-Parameter fehlen — die Datei ist vermutlich beschädigt")]
    KeineParameter,

    #[error(
        "Abtastrate oder Kanalzahl fehlen in der Datei. \
         Ohne beides lässt sich die Abspielgeschwindigkeit nicht bestimmen."
    )]
    KeineAbtastrate,

    #[error("Codec wird nicht unterstützt: {0}")]
    Codec(String),

    #[error("Fehler beim Dekodieren: {0}")]
    Dekodieren(String),

    #[error(
        "Track ist zu gross: {0} MiB, erlaubt sind {1} MiB. \
         Kürzere Datei verwenden oder vorher teilen."
    )]
    ZuGross(usize, usize),

    #[error("Datei enthält keine Audiodaten")]
    Leer,

    #[error(
        "Nicht genug Arbeitsspeicher für {0} MiB.          Ein anderes Programm schliessen und noch einmal versuchen."
    )]
    KeinSpeicher(usize),
}

/// Beide Fälle sind `ResetRequired`, und beide sind kein Fehler: Die Datei ist
/// in Ordnung, sie wechselt nur mitten im Strom ihre Codec-Parameter. Was danach
/// kommt, bräuchte einen neu gebauten Decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Abbruch {
    /// Beim Lesen des nächsten Pakets.
    BeimLesen,
    /// Im Decoder selbst.
    BeimDekodieren,
}

impl Abbruch {
    fn grund(self) -> &'static str {
        match self {
            Abbruch::BeimLesen => {
                "die Codec-Parameter mitten in der Datei wechseln \
                 (verketteter OGG- oder MP4-Strom)"
            }
            Abbruch::BeimDekodieren => "der Decoder mitten im Strom einen Neuaufbau verlangte",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Weiter {
    /// Nächstes Paket versuchen.
    Naechstes,
    /// Schleife beenden und behalten, was da ist.
    Schluss,
}

/// Ein Fehler beim Lesen des nächsten Pakets.
///
/// `Ok(())` heisst: kein Fehler für den Aufrufer, aber Schluss — der einzige
/// Fall ist `ResetRequired`. Alles andere ist ein echter Lesefehler.
fn beim_lesen(fehler: SymphoniaError, abbruch: &mut Option<Abbruch>) -> Result<(), DecodeFehler> {
    match fehler {
        SymphoniaError::ResetRequired => {
            *abbruch = Some(Abbruch::BeimLesen);
            Ok(())
        }
        e => Err(DecodeFehler::Dekodieren(e.to_string())),
    }
}

/// Ein Fehler im Decoder.
///
/// Eine eigene Funktion und kein `match` in der Schleife, damit die Buchführung
/// prüfbar ist. Ohne sie liesse sich nur der Meldungstext testen, nicht die Frage,
/// ob und an welcher Stelle gezählt wird.
fn beim_dekodieren(
    fehler: SymphoniaError,
    uebersprungen: &mut u64,
    abbruch: &mut Option<Abbruch>,
) -> Result<Weiter, DecodeFehler> {
    match fehler {
        // Ein einzelnes kaputtes Paket bricht nicht den ganzen Track ab.
        SymphoniaError::DecodeError(_) => {
            *uebersprungen += 1;
            Ok(Weiter::Naechstes)
        }
        SymphoniaError::ResetRequired => {
            *abbruch = Some(Abbruch::BeimDekodieren);
            Ok(Weiter::Schluss)
        }
        e => Err(DecodeFehler::Dekodieren(e.to_string())),
    }
}

/// Der Satz für das Tagesprotokoll, wenn dieser Lauf weniger geliefert hat, als
/// in der Datei steht — sonst `None`.
///
/// Nur aus dem, was der Lauf selbst gesehen hat. Die naheliegende Kontrolle
/// wäre, die gelieferten Frames gegen `num_frames` aus dem Container zu halten.
fn teilergebnis(uebersprungen: u64, abbruch: Option<Abbruch>) -> Option<String> {
    if uebersprungen == 0 && abbruch.is_none() {
        return None;
    }
    let mut teile: Vec<String> = Vec::new();
    if let Some(a) = abbruch {
        teile.push(format!("abgebrochen vor dem Dateiende, weil {}", a.grund()));
    }
    if uebersprungen == 1 {
        teile.push("ein beschädigtes Paket wurde übersprungen".to_string());
    } else if uebersprungen > 1 {
        teile.push(format!(
            "{uebersprungen} beschädigte Pakete wurden übersprungen"
        ));
    }
    Some(teile.join("; "))
}

/// Der Frame, an dem dieses Paket beginnt — gezählt ab dem Spuranfang.
///
/// Der Paketkopf ist die einzige Quelle für die Zeit. Ein beschädigtes
/// FLAC-Paket wird nicht immer als Fehler gemeldet: Der Demuxer synchronisiert auf
/// den nächsten Frame-Kopf und liefert ihn wortlos weiter.
fn paket_startframe(
    paket: &Packet,
    start: Timestamp,
    zeitbasis: Option<TimeBase>,
    rate: u32,
) -> u64 {
    let versatz = paket.pts.get().saturating_sub(start.get()).max(0);
    let Some(zeitbasis) = zeitbasis else {
        return versatz as u64;
    };
    match zeitbasis.calc_time(Timestamp::new(versatz)) {
        Some(zeit) => (zeit.as_secs_f64() * f64::from(rate)).round().max(0.0) as u64,
        None => versatz as u64,
    }
}

/// Legt die Stille einer übersprungenen Paketlücke in den Puffer.
///
/// Warum überhaupt Stille und nicht einfach nichts. Wellenform, Beatgrid und Export
/// sprächen sonst über eine andere Zeitachse als die Wiedergabe, die über den
/// Streamweg läuft und dort jeden Frame an seine `pts` legt
/// (`ZeitgerechterStereoPuffer`).
fn fuelle_luecke(
    pcm: &mut Vec<f32>,
    frames: u64,
    kanaele: usize,
    max_bytes: usize,
) -> Result<(), DecodeFehler> {
    let stille = (frames as usize).saturating_mul(kanaele);
    if stille == 0 {
        return Ok(());
    }
    if pcm.len() + stille > max_bytes / size_of::<f32>() {
        return Err(DecodeFehler::ZuGross(
            (pcm.len() + stille) * size_of::<f32>() / 1024 / 1024,
            max_bytes / 1024 / 1024,
        ));
    }
    pcm.try_reserve(stille).map_err(|_| {
        DecodeFehler::KeinSpeicher((pcm.len() + stille) * size_of::<f32>() / 1024 / 1024)
    })?;
    pcm.resize(pcm.len() + stille, 0.0);
    Ok(())
}

/// Reserviert den PCM-Puffer, ohne bei Speichermangel den Prozess zu opfern.
///
/// `Vec::with_capacity` ruft bei einer fehlgeschlagenen Anforderung `abort()` — der
/// ganze Prozess endet, und damit der Audio-Callback. Ein Ladevorgang darf den Ton
/// nicht mitnehmen.
fn reserviere(kapazitaet: usize) -> Result<Vec<f32>, DecodeFehler> {
    let mut puffer: Vec<f32> = Vec::new();
    puffer
        .try_reserve_exact(kapazitaet)
        .map_err(|_| DecodeFehler::KeinSpeicher(kapazitaet * size_of::<f32>() / 1024 / 1024))?;
    Ok(puffer)
}

/// Lädt eine Datei vollständig in den Arbeitsspeicher.
///
/// Läuft auf einem Worker-Thread, nie im WebSocket-Handler und nie im Callback: ein
/// Volldecode dauert je nach Format einige hundert Millisekunden bis über eine
/// Sekunde und würde die Oberfläche einfrieren.
///
/// Warum `#[cfg(test)]`: siehe den Re-Export in `decode/mod.rs`.
#[cfg(test)]
pub fn lade(pfad: &Path) -> Result<TrackPuffer, DecodeFehler> {
    lade_begrenzt(pfad, MAX_BYTES)
}

/// Die wirksame PCM-Grenze eines Ladevorgangs, oder `ZuGross`, wenn nicht einmal ein Sample passt.
///
/// Eine Stelle für beide Ladewege ([`lade_begrenzt`], [`lade_begrenzt_aus`]): Die Prüfung steht vor
/// dem Öffnen der Datei und bleibt in der Fassung aus einer fertigen Quelle wirksam, die ohne den
/// Pfadweg gerufen wird.
fn pcm_grenze(max_bytes: usize) -> Result<usize, DecodeFehler> {
    let max_bytes = max_bytes.min(MAX_BYTES);
    if max_bytes < size_of::<f32>() {
        return Err(DecodeFehler::ZuGross(0, max_bytes / 1024 / 1024));
    }
    Ok(max_bytes)
}

/// Laedt eine Datei vollstaendig, beendet den Decode aber bereits beim
/// angegebenen PCM-Limit. Kleine dauerhafte Ressourcen wie Sequenzer-Clips
/// koennen damit ein deutlich engeres Brokerbudget garantieren als ein Deck.
/// Die Grenze gilt sowohl fuer den Ergebnisvektor als auch fuer ein einzelnes
/// dekodiertes Zwischenpaket.
#[cfg(test)]
pub fn lade_begrenzt(pfad: &Path, max_bytes: usize) -> Result<TrackPuffer, DecodeFehler> {
    let max_bytes = pcm_grenze(max_bytes)?;
    let datei = File::open(pfad).map_err(|e| DecodeFehler::Datei(e.to_string()))?;
    lade_begrenzt_aus(pfad, Box::new(datei), max_bytes)
}

/// Wie [`lade_begrenzt`], aber aus einer fertigen Quelle: Der Decoder liest genau deren Bytes
/// und öffnet keinen Pfad.
///
/// Der Weg für den Export. Er hält jede Quelle mit einem Griff (`GriffQuelle` über den
/// `Quellanker`) und liest Clip für Clip, Stem für Stem und Fahne für Fahne über diesen einen
/// Griff — nie über den Pfad.
pub fn lade_begrenzt_aus(
    pfad: &Path,
    datei: Box<dyn MediaSource>,
    max_bytes: usize,
) -> Result<TrackPuffer, DecodeFehler> {
    let max_bytes = pcm_grenze(max_bytes)?;
    let quelle = MediaSourceStream::new(datei, MediaSourceStreamOptions::default());

    // Die Dateiendung ist nur ein Hinweis; symphonia erkennt das Format am Inhalt.
    let mut hint = Hint::new();
    if let Some(endung) = pfad.extension().and_then(|e| e.to_str()) {
        hint.with_extension(endung);
    }

    // .probe() statt .format() — der 0.5-nach-0.6-Bruch.
    let mut leser = symphonia::default::get_probe()
        .probe(
            &hint,
            quelle,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| DecodeFehler::Format(e.to_string()))?;

    let spur = leser
        .default_track(TrackType::Audio)
        .ok_or(DecodeFehler::KeineAudiospur)?;

    let spur_id = spur.id;
    let enc_delay = spur.delay.unwrap_or(0);
    let enc_padding = spur.padding.unwrap_or(0);
    let frames_hinweis = spur.num_frames;
    // Nur für die Lage der Pakete zueinander. Der Ton selbst kommt Stück für
    // Stück aus dem Decoder; gerechnet wird hier nur, wo ein Paket anfängt.
    let zeitbasis = spur.time_base;
    let start_ts = spur.start_ts;

    let Some(CodecParameters::Audio(audio_params)) = spur.codec_params.clone() else {
        return Err(DecodeFehler::KeineParameter);
    };

    // `gapless` steht in symphonia 0.6 auf `true` und schneidet Encoder-Delay und
    // Padding still weg. Das verschiebt die Sample-Nullposition um typisch 1105
    // Samples (25,06 ms bei 44,1 kHz) und zerstört damit jedes Beatgrid, ohne dass
    // irgendwo ein Fehler auftaucht.
    let mut optionen = AudioDecoderOptions::default();
    optionen.gapless = false; // Default ist true, siehe Kommentar oben
    optionen.verify = false;

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&audio_params, &optionen)
        .map_err(|e| DecodeFehler::Codec(e.to_string()))?;

    // Genau eine grosse Allokation statt Nachwachsen mitten im Decode.
    let abtastrate_hinweis = audio_params.sample_rate.unwrap_or(48_000);
    let kanaele_hinweis = audio_params
        .channels
        .as_ref()
        .map(|c| c.count())
        .unwrap_or(2)
        .max(1);
    let frames_geschaetzt =
        frames_hinweis.unwrap_or(u64::from(abtastrate_hinweis) * FALLBACK_SEKUNDEN);
    let kapazitaet_geschaetzt = (frames_geschaetzt as usize).saturating_mul(kanaele_hinweis);
    if frames_hinweis.is_some()
        && kapazitaet_geschaetzt.saturating_mul(size_of::<f32>()) > max_bytes
    {
        return Err(DecodeFehler::ZuGross(
            kapazitaet_geschaetzt * size_of::<f32>() / 1024 / 1024,
            max_bytes / 1024 / 1024,
        ));
    }

    // Bei VBR ohne verlaessliche Framezahl ist der Fuenf-Minuten-Wert nur eine
    // Reservierungshilfe. Ihn als Ablehnungsgrund zu verwenden wuerde auch ein zwei
    // Sekunden kurzes Sample abweisen.
    let kapazitaet = kapazitaet_geschaetzt.min(max_bytes / size_of::<f32>());

    let mut pcm = reserviere(kapazitaet)?;
    let mut zwischen: Vec<f32> = Vec::new();
    let mut abtastrate = 0u32;
    let mut kanaele = 0u16;

    let mut uebersprungen: u64 = 0;
    let mut abbruch: Option<Abbruch> = None;
    // Wie viele Frames schon im Puffer liegen — die Sollposition des nächsten
    // Pakets. Weicht seine `pts` davon ab, fehlt dazwischen etwas.
    let mut geschrieben: u64 = 0;

    loop {
        let paket = match leser.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break, // sauberes Ende
            Err(e) => {
                // Verkettete OGG- oder MP4-Ströme: die Codec-Parameter können sich geändert haben.
                // Ein blosses reset() reicht dann nicht, der Decoder muss neu gebaut werden.
                beim_lesen(e, &mut abbruch)?;
                break;
            }
        };

        // `track_id` ist ein Feld, keine Methode.
        if paket.track_id != spur_id {
            continue;
        }

        let block = match decoder.decode(&paket) {
            Ok(b) => b,
            Err(e) => match beim_dekodieren(e, &mut uebersprungen, &mut abbruch)? {
                // Nichts nachtragen: Was dieses Paket gehabt hätte, sagt die
                // `pts` des nächsten. Ein Paket, das der Decoder abweist, und
                // eines, das der Demuxer wortlos überspringt, hinterlassen
                // damit dieselbe Lücke — und dieselbe Stille.
                Weiter::Naechstes => continue,
                Weiter::Schluss => break,
            },
        };

        if abtastrate == 0 {
            abtastrate = block.spec().rate();
            kanaele = block.spec().channels().count() as u16;
        }
        // Erst hier steht die Kanalzahl fest.
        let paket_von = paket_startframe(&paket, start_ts, zeitbasis, abtastrate);
        if paket_von > geschrieben {
            fuelle_luecke(
                &mut pcm,
                paket_von - geschrieben,
                kanaele as usize,
                max_bytes,
            )?;
            geschrieben = paket_von;
        }

        let anzahl = block.samples_interleaved();
        if anzahl.saturating_mul(size_of::<f32>()) > max_bytes {
            return Err(DecodeFehler::ZuGross(
                anzahl * size_of::<f32>() / 1024 / 1024,
                max_bytes / 1024 / 1024,
            ));
        }
        if zwischen.len() < anzahl {
            // Erst weich reservieren, dann `resize`.
            let fehlt = anzahl - zwischen.len();
            zwischen
                .try_reserve(fehlt)
                .map_err(|_| DecodeFehler::KeinSpeicher(anzahl * size_of::<f32>() / 1024 / 1024))?;
            zwischen.resize(anzahl, 0.0);
        }
        block.copy_to_slice_interleaved(&mut zwischen[..anzahl]);
        // Was keine Zahl ist, wird Stille, wie beim Fensterweg (`ressourcen/mod.rs`).
        for x in &mut zwischen[..anzahl] {
            if !x.is_finite() {
                *x = 0.0;
            }
        }

        if pcm.len() + anzahl > max_bytes / size_of::<f32>() {
            return Err(DecodeFehler::ZuGross(
                (pcm.len() + anzahl) * size_of::<f32>() / 1024 / 1024,
                max_bytes / 1024 / 1024,
            ));
        }
        // Auch das Nachwachsen faellt weich. Reicht die Kapazität, ist das
        // hier ein Vergleich und sonst nichts; reicht sie nicht, wäre
        // `extend_from_slice` die zweite grosse Allokation — und ohne
        // Frame-Zahl in der Datei sogar die groessere von beiden.
        pcm.try_reserve(anzahl).map_err(|_| {
            DecodeFehler::KeinSpeicher((pcm.len() + anzahl) * size_of::<f32>() / 1024 / 1024)
        })?;
        pcm.extend_from_slice(&zwischen[..anzahl]);
        geschrieben += (anzahl / kanaele.max(1) as usize) as u64;
    }

    if abtastrate == 0 || kanaele == 0 {
        return Err(DecodeFehler::KeineAbtastrate);
    }
    // Eine Lücke am Dateiende bleibt eine Lücke. Der Track ist dann kürzer — aber
    // nichts darin ist verschoben, und das ist der Unterschied, auf den es hier
    // ankommt.
    if pcm.is_empty() {
        return Err(DecodeFehler::Leer);
    }

    // Gapless von Hand, jetzt wo die wahre Länge feststeht.
    let kanaele_usize = kanaele as usize;
    let roh_frames = pcm.len() / kanaele_usize;
    let start = (enc_delay as usize).min(roh_frames);
    let ende = roh_frames.saturating_sub(enc_padding as usize).max(start);

    // Im vorhandenen Puffer schneiden. Ein Fünf-Minuten-Track sind rund 105 MiB `f32`;
    // eine Kopie verdoppelte die Spitze auf 210 MiB.
    pcm.truncate(ende * kanaele_usize);
    pcm.drain(..start * kanaele_usize);
    let frames = ende - start;

    if frames == 0 {
        return Err(DecodeFehler::Leer);
    }

    // Ein Teilergebnis sagt, dass es eines ist. Der Track wird trotzdem geliefert; die
    // Zeile steht im Tagesprotokoll und nennt die Datei, den Grund und das, was
    // herauskam.
    let hinweis = teilergebnis(uebersprungen, abbruch);
    if let Some(grund) = &hinweis {
        warn!(
            datei = %pfad.display(),
            frames,
            dauer_s = frames as f64 / f64::from(abtastrate),
            "Track unvollständig dekodiert: {grund}. Wellenform, Beatgrid \
             und Dauer gelten nur für das, was ankam."
        );
    }

    Ok(TrackPuffer::neu(
        pcm.into_boxed_slice(),
        kanaele,
        abtastrate,
        frames,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eine Stereo-WAV mit 48 kHz. `art` ist 1 für ganze Zahlen und 3 für Gleitkommawerte.
    fn schreibe_wav(name: &str, art: u16, bytes_je_wert: u16, daten: &[u8]) -> std::path::PathBuf {
        let pfad =
            std::env::temp_dir().join(format!("hades-decode-{name}-{}.wav", std::process::id()));
        let je_frame = 2 * bytes_je_wert;
        let laenge = daten.len() as u32;
        let mut datei = Vec::with_capacity(44 + daten.len());
        datei.extend(b"RIFF");
        datei.extend((36 + laenge).to_le_bytes());
        datei.extend(b"WAVEfmt ");
        datei.extend(16u32.to_le_bytes());
        datei.extend(art.to_le_bytes());
        datei.extend(2u16.to_le_bytes());
        datei.extend(48_000u32.to_le_bytes());
        datei.extend((48_000 * u32::from(je_frame)).to_le_bytes());
        datei.extend(je_frame.to_le_bytes());
        datei.extend((8 * bytes_je_wert).to_le_bytes());
        datei.extend(b"data");
        datei.extend(laenge.to_le_bytes());
        datei.extend(daten);
        std::fs::write(&pfad, datei).unwrap();
        pfad
    }

    fn test_wav(frames: usize) -> std::path::PathBuf {
        schreibe_wav("grenze", 1, 2, &vec![0; frames * 4])
    }

    /// Eine Gleitkomma-Datei mit kaputten Werten: Sie werden Stille, alles andere bleibt Bit für Bit, auch über der
    /// Aussteuerung.
    #[test]
    fn was_keine_zahl_ist_wird_stille() {
        let werte = [
            (0.25f32, -0.5f32),
            (f32::NAN, 0.5),
            (f32::INFINITY, f32::NEG_INFINITY),
            (1.5, -0.25),
        ];
        let daten: Vec<u8> = werte
            .iter()
            .flat_map(|(l, r)| [l.to_le_bytes(), r.to_le_bytes()].concat())
            .collect();
        let pfad = schreibe_wav("krank", 3, 4, &daten);
        let puffer = lade_begrenzt(&pfad, 64 * 1024).expect("eine lesbare Datei");
        let _ = std::fs::remove_file(pfad);
        let gelesen: Vec<_> = (0..puffer.frames()).map(|i| puffer.frame(i)).collect();
        assert_eq!(
            gelesen,
            [(0.25, -0.5), (0.0, 0.5), (0.0, 0.0), (1.5, -0.25)]
        );
    }

    /// Eine Anforderung, die kein Rechner erfüllen kann, muss ein `Err` geben —
    /// keinen Prozessabbruch. Ohne diesen Test stünde der Pfad ungeprüft da,
    /// und er soll genau dann tragen, wenn es darauf ankommt.
    ///
    /// `usize::MAX / 8` Elemente à 4 Byte sind mehr Adressraum, als es gibt.
    #[test]
    fn eine_unmoegliche_reservierung_meldet_statt_abzubrechen() {
        let fehler = reserviere(usize::MAX / 8).unwrap_err();
        assert!(
            matches!(fehler, DecodeFehler::KeinSpeicher(_)),
            "erwartet KeinSpeicher, bekommen: {fehler:?}"
        );
    }

    /// Und die Kontrolle: Was passt, kommt auch durch — mit der verlangten Kapazität,
    /// damit im Decode nichts nachwachsen muss.
    #[test]
    fn eine_normale_reservierung_gelingt_mit_voller_kapazitaet() {
        let puffer = reserviere(48_000 * 2).expect("100 000 Elemente müssen gehen");
        assert!(puffer.capacity() >= 48_000 * 2);
        assert_eq!(puffer.len(), 0);
    }

    #[test]
    fn begrenzter_decode_weist_pcm_vor_der_grossen_allokation_ab() {
        let pfad = test_wav(4_096);
        let fehler = lade_begrenzt(&pfad, 4 * 1024).unwrap_err();
        assert!(matches!(fehler, DecodeFehler::ZuGross(..)));

        let puffer = lade_begrenzt(&pfad, 64 * 1024).expect("passender Grenzwert");
        assert_eq!(puffer.frames(), 4_096);
        assert!(puffer.bytes() <= 64 * 1024);
        let _ = std::fs::remove_file(pfad);
    }

    /// Die Paketlücke wird zu Stille in Paketlänge.
    ///
    /// Geprüft wird die Buchführung, nicht der Decoder: wie viele Werte
    /// dazukommen, dass sie null sind, dass eine Lücke von null Frames nichts
    /// tut und dass auch die Stille an der Speichergrenze abgewiesen wird —
    /// sonst wäre sie der eine Weg, an [`MAX_BYTES`] vorbeizukommen.
    #[test]
    fn eine_paketluecke_wird_zu_stille_in_paketlaenge() {
        let mut pcm = vec![0.5f32; 8];
        fuelle_luecke(&mut pcm, 3, 2, MAX_BYTES).expect("drei Frames Stereo");
        assert_eq!(pcm.len(), 8 + 6, "drei Frames zu zwei Kanaelen");
        assert!(
            pcm[8..].iter().all(|wert| *wert == 0.0),
            "und zwar Stille: {:?}",
            &pcm[8..]
        );
        assert_eq!(pcm[..8], [0.5f32; 8], "das Vorherige bleibt unberuehrt");

        // Kontrolle: keine Lücke, kein Wachstum.
        let vorher = pcm.len();
        fuelle_luecke(&mut pcm, 0, 2, MAX_BYTES).expect("nichts zu tun");
        assert_eq!(pcm.len(), vorher);

        let zu_gross = fuelle_luecke(&mut pcm, 1_000_000, 2, 4 * 1024).unwrap_err();
        assert!(
            matches!(zu_gross, DecodeFehler::ZuGross(..)),
            "auch Stille zaehlt gegen die Grenze: {zu_gross:?}"
        );
    }

    // ── Ein Teilergebnis sagt, dass es eines ist
    //
    // Geprüft wird die Buchführung, nicht der Decoder: welcher Fehler was auslöst, was
    // dabei gezählt wird und welcher Satz herauskommt. Eine Datei, die symphonia zu
    // einem `DecodeError` bringt, liegt nicht vor - darum stehen die Fehler hier von
    // Hand da.

    /// Ein beschädigtes Paket wird gezählt, und es geht weiter.
    #[test]
    fn ein_kaputtes_paket_wird_gezaehlt_und_uebersprungen() {
        let mut n = 0;
        let mut abbruch = None;
        let weiter = beim_dekodieren(SymphoniaError::DecodeError("kaputt"), &mut n, &mut abbruch)
            .expect("ein kaputtes Paket ist kein Ladefehler");
        assert_eq!(
            weiter,
            Weiter::Naechstes,
            "das naechste Paket wird versucht"
        );
        assert_eq!(n, 1, "und es wird gezaehlt");
        assert_eq!(abbruch, None, "abgebrochen wurde nichts");

        // Zweimal zählt zweimal - ein Zähler, der bei eins stehen bleibt,
        // bestünde die Zeile darüber auch.
        beim_dekodieren(
            SymphoniaError::DecodeError("auch kaputt"),
            &mut n,
            &mut abbruch,
        )
        .expect("kein Ladefehler");
        assert_eq!(n, 2, "jedes Paket zaehlt einzeln");
    }

    /// `ResetRequired` beendet die Schleife und hinterlässt den Grund.
    #[test]
    fn ein_reset_beendet_die_schleife_und_merkt_sich_wo() {
        let mut n = 0;
        let mut abbruch = None;
        let weiter = beim_dekodieren(SymphoniaError::ResetRequired, &mut n, &mut abbruch)
            .expect("ein Parameterwechsel ist kein Ladefehler");
        assert_eq!(weiter, Weiter::Schluss, "hier ist Schluss");
        assert_eq!(
            abbruch,
            Some(Abbruch::BeimDekodieren),
            "und zwar im Decoder"
        );
        assert_eq!(n, 0, "uebersprungen wurde dabei nichts");

        // Dasselbe eine Ebene höher, beim Lesen - mit eigener Herkunft.
        let mut abbruch2 = None;
        beim_lesen(SymphoniaError::ResetRequired, &mut abbruch2).expect("kein Ladefehler");
        assert_eq!(abbruch2, Some(Abbruch::BeimLesen), "und zwar beim Lesen");
        assert_ne!(
            Abbruch::BeimLesen.grund(),
            Abbruch::BeimDekodieren.grund(),
            "zwei Herkuenfte, zwei Saetze - sonst waere die Unterscheidung sinnlos"
        );
    }

    /// Die Kontrolle: nicht jeder Fehler wird geschluckt.
    ///
    /// Ohne sie bestünden die beiden Tests darüber auch dann, wenn die Funktionen jeden
    /// Fehler in ein `Ok` verwandelten - und ein Track, der gar nicht lesbar ist, käme
    /// als stiller Halbtrack zurück.
    #[test]
    fn ein_echter_fehler_verlaesst_die_funktion() {
        let mut n = 0;
        let mut abbruch = None;
        let fehler = beim_dekodieren(SymphoniaError::Unsupported("Codec"), &mut n, &mut abbruch)
            .expect_err("ein nicht unterstuetzter Codec ist ein Ladefehler");
        assert!(
            matches!(fehler, DecodeFehler::Dekodieren(_)),
            "erwartet Dekodieren, bekam {fehler:?}"
        );
        assert_eq!(
            (n, abbruch),
            (0, None),
            "und die Buchfuehrung bleibt unberuehrt"
        );

        let mut abbruch2 = None;
        let fehler2 = beim_lesen(SymphoniaError::Unsupported("Container"), &mut abbruch2)
            .expect_err("auch beim Lesen");
        assert!(matches!(fehler2, DecodeFehler::Dekodieren(_)));
        assert_eq!(abbruch2, None, "ein echter Fehler ist kein Abbruchgrund");
    }

    /// Das Schweigen ist die wichtigere Hälfte. Ein Melder, der immer
    /// meldet, ist so nutzlos wie einer, der nie meldet: Bei jedem sauberen
    /// Track stünde eine Warnung im Protokoll, und nach dem dritten Mal
    /// liest sie niemand mehr.
    #[test]
    fn der_satz_fuers_protokoll_schweigt_bei_einem_glatten_lauf() {
        assert_eq!(teilergebnis(0, None), None, "glatter Lauf, kein Wort");

        let nur_abbruch = teilergebnis(0, Some(Abbruch::BeimLesen)).expect("ein Abbruch meldet");
        assert!(
            nur_abbruch.contains("vor dem Dateiende"),
            "der Satz sagt, was fehlt: {nur_abbruch}"
        );
        assert!(
            !nur_abbruch.contains("übersprungen"),
            "ohne uebersprungene Pakete steht davon nichts da: {nur_abbruch}"
        );

        let eines = teilergebnis(1, None).expect("ein Paket meldet");
        assert!(
            eines.contains("ein beschädigtes Paket"),
            "Einzahl bleibt Einzahl: {eines}"
        );

        let viele = teilergebnis(7, None).expect("sieben Pakete melden");
        assert!(viele.contains("7 beschädigte Pakete"), "Mehrzahl: {viele}");

        // Und beides zusammen steht auch zusammen im Satz.
        let beides = teilergebnis(2, Some(Abbruch::BeimDekodieren)).expect("beides meldet");
        assert!(
            beides.contains("vor dem Dateiende") && beides.contains("2 beschädigte Pakete"),
            "beide Haelften: {beides}"
        );
    }
}
