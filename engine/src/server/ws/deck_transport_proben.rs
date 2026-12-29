//! Die Transportproben der Decks.
//!
//! Was hier anders ist als in den Tests nebenan: nichts davon ist
//! nachgebaut. Der Befehl geht durch den echten Handler (`beantworte`), die
//! Blöcke holt die echte Pumpe (`deck_stream::starte_pumpe`) vom echten Broker,
//! und am Ende des Rings sitzt ein echtes [`Deck`] — dasselbe, das der
//! Audio-Callback ruft, nur ohne Gerät: ein weicher Callback rechnet alle
//! zehn Millisekunden 480 Frames, führt die Befehle des Rings aus und schreibt
//! die Telemetrie, die der Statusbericht liest. Die Fehlerlage ist ein
//! kalter Block mit künstlicher Dekodierzeit (`setze_decode_verzoegerung`):
//! Quelle und Zeit sind bekannt, Messen und Behauptung gehören zusammen.
//!
//! Jede Aussage ist am Inhalt belegt, nicht an der Zahl.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::lade_track;
use super::tests::{antwort, zustand_mit_ring};
use crate::commands::AudioBefehl;
use crate::deck::{Deck, DeckId};
use crate::decode::TrackPuffer;
use crate::ressourcen::lastjobs::{Last, last_steht, warte_bis as warte_haushalt};
use crate::ressourcen::pcm_stream::{
    PCM_BLOCK_FRAMES, hoechste_gleichzeitige_dekodierungen, setze_decode_verzoegerung,
    ueberlappung_nullen,
};
use crate::ressourcen::trace;
use crate::server::deck_stream::{VorabModus, setze_vorab_modus, vorab_modus_zuruecksetzen};
use crate::server::protocol::Event;
use crate::server::state::AppState;
use crate::testordner::Testordner;

const GERAET: f32 = 48_000.0;
const BLOCK: u64 = PCM_BLOCK_FRAMES as u64;
/// Der weiche Callback: eine Periode alle zehn Millisekunden …
const PERIODE: Duration = Duration::from_millis(10);
/// … zu 480 Frames, wie bei den meisten Geräten (10,0 ms bei 48 kHz).
const FRAMES_JE_PERIODE: usize = 480;
/// So lange müssen beide Hüllen eingeschwungen sein, bevor der Inhalt verglichen
/// wird (100 ms; die Hülle des Decks hat 8 ms Zeitkonstante).
const EINSCHWINGEN_FRAMES: u64 = 4_800;

static EINDEUTIG: AtomicU32 = AtomicU32::new(0);

/// Immer nur eine Probe zugleich. Diese Proben rechnen mit der Wanduhr:
/// Dekodierzeiten von 20 bis 120 ms, Perioden von zehn Millisekunden. Liefen sie
/// nebeneinander, stünde ihre eigene Last in der Zeitleiste der jeweils anderen
/// (sechzehn Pumpen, vier Rechenfäden je Probe) — und auf einem Rechner, der
/// nebenbei baut, kommt eine fremde dazu.
static EINZELN: Mutex<()> = Mutex::new(());

// ---------------------------------------------------------------------------
// Quellen
// ---------------------------------------------------------------------------

/// Der Frame `f` der Probequelle. Zwei Zähne mit teilerfremden Perioden (997 und
/// 1009 sind Primzahlen): Die Folge wiederholt sich erst nach 1 006 000 Frames,
/// und eine verschobene Stelle — um einen ganzen Block (32 768) oder um einen
/// einzigen Frame — trifft nie denselben Wert.
fn muster(f: u64) -> i16 {
    (((f % 997) as i32 - 498) * 24 + ((f % 1_009) as i32 - 504) * 8) as i16
}

fn riff(daten: &[u8]) -> Vec<u8> {
    let mut aus = Vec::with_capacity(12 + daten.len());
    aus.extend_from_slice(b"RIFF");
    aus.extend_from_slice(&((4 + daten.len()) as u32).to_le_bytes());
    aus.extend_from_slice(b"WAVE");
    aus.extend_from_slice(daten);
    aus
}

/// Der Frame `f` der Probequelle Nummer `nr`: dasselbe Muster, um `nr` Frames
/// verschoben — jede Nummer hat ihren eigenen Inhalt (und damit ihren eigenen
/// Quellschlüssel), und der Vergleich mit dem residenten Decode derselben Datei
/// bleibt eindeutig.
fn muster_nr(f: u64, nr: u64) -> i16 {
    muster(f + nr * 7_919)
}

/// PCM-WAV, Mono, 16 Bit, 48 kHz.
fn schreibe_wav(pfad: &Path, frames: u64) {
    schreibe_wav_nr(pfad, frames, 0);
}

/// Wie [`schreibe_wav`], mit eigenem Inhalt je `nr`.
fn schreibe_wav_nr(pfad: &Path, frames: u64, nr: u64) {
    let mut daten = Vec::new();
    daten.extend_from_slice(b"fmt ");
    daten.extend_from_slice(&16u32.to_le_bytes());
    daten.extend_from_slice(&1u16.to_le_bytes()); // PCM
    daten.extend_from_slice(&1u16.to_le_bytes()); // Mono
    daten.extend_from_slice(&48_000u32.to_le_bytes());
    daten.extend_from_slice(&96_000u32.to_le_bytes());
    daten.extend_from_slice(&2u16.to_le_bytes());
    daten.extend_from_slice(&16u16.to_le_bytes());
    daten.extend_from_slice(b"data");
    daten.extend_from_slice(&((frames * 2) as u32).to_le_bytes());
    for f in 0..frames {
        daten.extend_from_slice(&muster_nr(f, nr).to_le_bytes());
    }
    std::fs::write(pfad, riff(&daten)).expect("Probe-WAV schreiben");
}

/// FLAC, Mono, 24 Bit — über den Schreiber, den auch der Export benutzt.
fn schreibe_flac(pfad: &Path, frames: u64) {
    let mut schreiber =
        crate::flac::FlacSchreiber::neu(pfad, 1, 48_000, frames).expect("FLAC-Schreiber");
    let mut f = 0;
    while f < frames {
        let bis = (f + 48_000).min(frames);
        let teil: Vec<f32> = (f..bis).map(|i| f32::from(muster(i)) / 32_768.0).collect();
        schreiber.schreibe(&teil).expect("FLAC schreiben");
        f = bis;
    }
    schreiber.sichere().expect("FLAC abschliessen");
}

/// IMA-ADPCM in einer WAV (Format 0x0011), Mono, 4 Bit je Sample.
///
/// Mit Absicht von Hand: Es gibt keinen Encoder im Haus, und der Algorithmus
/// ist der der Spezifikation (Schritt- und Indextabelle, ein Vorhersagewert).
/// Gemessen wird nicht, wie gut er klingt, sondern dass das Deck dieselbe Datei
/// wie der residente Decoder sieht.
fn schreibe_adpcm(pfad: &Path, frames: u64) {
    const SCHRITTE: [i32; 89] = [
        7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60,
        66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371,
        408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878,
        2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845,
        8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086,
        29794, 32767,
    ];
    const INDEX: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];
    const BLOCK_BYTES: usize = 1_024;
    let je_block = (BLOCK_BYTES - 4) * 2 + 1;

    let mut blocks: Vec<u8> = Vec::new();
    let mut f = 0u64;
    let mut index = 0i32;
    while f < frames {
        let s0 = i32::from(muster(f));
        let mut vorhersage = s0;
        blocks.extend_from_slice(&(s0 as i16).to_le_bytes());
        blocks.push(index as u8);
        blocks.push(0);
        let mut codes = Vec::with_capacity((BLOCK_BYTES - 4) * 2);
        for k in 1..=(BLOCK_BYTES - 4) * 2 {
            let probe = i32::from(muster(f + k as u64));
            let schritt = SCHRITTE[index as usize];
            let mut diff = probe - vorhersage;
            let mut code = 0i32;
            if diff < 0 {
                code = 8;
                diff = -diff;
            }
            let mut rest = diff;
            let mut s = schritt;
            if rest >= s {
                code |= 4;
                rest -= s;
            }
            s >>= 1;
            if rest >= s {
                code |= 2;
                rest -= s;
            }
            s >>= 1;
            if rest >= s {
                code |= 1;
            }
            let mut v = schritt >> 3;
            if code & 4 != 0 {
                v += schritt;
            }
            if code & 2 != 0 {
                v += schritt >> 1;
            }
            if code & 1 != 0 {
                v += schritt >> 2;
            }
            vorhersage = (if code & 8 != 0 {
                vorhersage - v
            } else {
                vorhersage + v
            })
            .clamp(-32_768, 32_767);
            index = (index + INDEX[code as usize]).clamp(0, 88);
            codes.push(code as u8);
        }
        for paar in codes.chunks(2) {
            blocks.push(paar[0] | (paar[1] << 4));
        }
        f += je_block as u64;
    }

    let mut daten = Vec::new();
    daten.extend_from_slice(b"fmt ");
    daten.extend_from_slice(&20u32.to_le_bytes());
    daten.extend_from_slice(&0x0011u16.to_le_bytes());
    daten.extend_from_slice(&1u16.to_le_bytes());
    daten.extend_from_slice(&48_000u32.to_le_bytes());
    daten.extend_from_slice(&((48_000 * BLOCK_BYTES / je_block) as u32).to_le_bytes());
    daten.extend_from_slice(&(BLOCK_BYTES as u16).to_le_bytes());
    daten.extend_from_slice(&4u16.to_le_bytes());
    daten.extend_from_slice(&2u16.to_le_bytes());
    daten.extend_from_slice(&(je_block as u16).to_le_bytes());
    daten.extend_from_slice(b"fact");
    daten.extend_from_slice(&4u32.to_le_bytes());
    daten.extend_from_slice(&(frames as u32).to_le_bytes());
    daten.extend_from_slice(b"data");
    daten.extend_from_slice(&(blocks.len() as u32).to_le_bytes());
    daten.extend_from_slice(&blocks);
    std::fs::write(pfad, riff(&daten)).expect("Probe-ADPCM schreiben");
}

/// Der Inhalt sagt nichts über die Position; geprüft werden an dieser Quelle
/// Wartezeit, Lücken und der Weg durch den Paketlauf der Quellenprobe (die Länge
/// steht nirgends im Kopf).
fn schreibe_mp3_stille(pfad: &Path, frames: u64) {
    let rahmen = frames.div_ceil(1_152) as usize;
    let mut daten = Vec::with_capacity(rahmen * 417);
    for _ in 0..rahmen {
        daten.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        daten.extend(std::iter::repeat_n(0u8, 417 - 4));
    }
    std::fs::write(pfad, daten).expect("Probe-MP3 schreiben");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Wav,
    Flac,
    Adpcm,
    Mp3Stille,
}

impl Format {
    fn endung(self) -> &'static str {
        match self {
            Self::Wav | Self::Adpcm => "wav",
            Self::Flac => "flac",
            Self::Mp3Stille => "mp3",
        }
    }

    fn schreibe(self, pfad: &Path, frames: u64) {
        match self {
            Self::Wav => schreibe_wav(pfad, frames),
            Self::Flac => schreibe_flac(pfad, frames),
            Self::Adpcm => schreibe_adpcm(pfad, frames),
            Self::Mp3Stille => schreibe_mp3_stille(pfad, frames),
        }
    }
}

// ---------------------------------------------------------------------------
// Der weiche Callback
// ---------------------------------------------------------------------------

/// Was der weiche Callback je Periode und Deck festhält.
#[derive(Clone, Copy, Debug)]
struct Takt {
    ende: Instant,
    /// `Deck::position()` zu Beginn der Periode.
    pos_vor: u64,
    laeuft: bool,
    /// Größter Betrag der Ausgabe in dieser Periode.
    spitze: f32,
    luecke: u64,
}

/// Ein Fenster, das der weiche Callback angewendet hat: wann, für welches Deck, mit
/// welchen Blöcken (Nummern, nicht Frames).
#[derive(Clone, Debug)]
struct FensterEreignis {
    wann: Instant,
    deck: usize,
    bloecke: Vec<u64>,
}

#[derive(Default)]
struct Messwerte {
    takte: Vec<Vec<Takt>>,
    /// Frames, deren Inhalt nicht zur gemeldeten Position passte.
    abweichungen: Vec<u64>,
    erste_abweichung: Vec<Option<String>>,
    fenster: Vec<FensterEreignis>,
}

type Referenzen = Arc<Mutex<Vec<Option<Arc<TrackPuffer>>>>>;

struct WeicherCallback {
    stopp: Arc<AtomicBool>,
    messwerte: Arc<Mutex<Messwerte>>,
    faden: Option<std::thread::JoinHandle<()>>,
}

impl WeicherCallback {
    fn starte(
        ring: rtrb::Consumer<AudioBefehl>,
        tel: Arc<crate::audio::Telemetrie>,
        decks: usize,
        referenzen: Referenzen,
    ) -> Self {
        let stopp = Arc::new(AtomicBool::new(false));
        let messwerte = Arc::new(Mutex::new(Messwerte {
            takte: vec![Vec::new(); decks],
            abweichungen: vec![0; decks],
            erste_abweichung: vec![None; decks],
            fenster: Vec::new(),
        }));
        let faden = {
            let stopp = Arc::clone(&stopp);
            let messwerte = Arc::clone(&messwerte);
            std::thread::Builder::new()
                .name("weicher-callback".into())
                .spawn(move || lauf(ring, tel, decks, stopp, messwerte, referenzen))
                .expect("weichen Callback starten")
        };
        Self {
            stopp,
            messwerte,
            faden: Some(faden),
        }
    }

    fn sperre(&self) -> std::sync::MutexGuard<'_, Messwerte> {
        self.messwerte
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }
}

impl Drop for WeicherCallback {
    fn drop(&mut self) {
        self.stopp.store(true, Ordering::Relaxed);
        if let Some(faden) = self.faden.take() {
            let _ = faden.join();
        }
    }
}

/// Führt einen Befehl des Rings aus — dieselben Aufrufe wie `engine.rs`.
///
/// Der Probenpult hat nur so viele Decks, wie die Probe verlangt (der echte
/// Callback hat immer sechzehn): `setKanaele` räumt alle Decks ab der neuen
/// Zahl ab, und ein Befehl für ein Deck dahinter trifft hier ins Leere.
fn wende_an(decks: &mut [Deck], befehl: AudioBefehl, fenster: &mut Vec<FensterEreignis>) {
    let Some(deck) = deck_von(&befehl).and_then(|d| decks.get_mut(d.index())) else {
        return;
    };
    match befehl {
        AudioBefehl::DeckStreamLade(_, quelle) => {
            let _alt = deck.lade_stream(quelle);
        }
        AudioBefehl::DeckStreamFenster(d, quelle) => {
            fenster.push(FensterEreignis {
                wann: Instant::now(),
                deck: d.index(),
                bloecke: quelle
                    .bloecke()
                    .into_iter()
                    .map(|von| von / BLOCK)
                    .collect(),
            });
            let _alt = deck.aktualisiere_stream(quelle);
        }
        AudioBefehl::DeckEntlade(_) => {
            let _alt = deck.entlade();
        }
        AudioBefehl::DeckPlay(_) => deck.play(),
        AudioBefehl::DeckPause(_) => deck.pause(),
        AudioBefehl::DeckStop(_) => deck.stop(),
        AudioBefehl::DeckStopBei(_, frame) => deck.stop_bei(frame),
        AudioBefehl::DeckSuche(_, frame) => deck.suche(frame),
        AudioBefehl::DeckSpringeRelativ(_, frames) => deck.springe_relativ(frames),
        AudioBefehl::DeckLoop(_, von, bis) => deck.setze_loop(von, bis),
        AudioBefehl::DeckBeatloop(_, von, bis) => deck.setze_beatloop(von, bis),
        AudioBefehl::DeckLoopAus(_) => deck.loop_aus(),
        // Tempo und Key-Lock (die Stretch-Szene): dieselben zwei Aufrufe wie `Mixer::befehl`.
        AudioBefehl::DeckPitch(_, faktor) => deck.setze_pitch(faktor),
        AudioBefehl::DeckKeylock(_, an) => deck.setze_keylock(an),
        _ => {}
    }
}

/// Das Deck, das ein Befehl meint — nur für die Befehle, die `wende_an` ausführt.
fn deck_von(befehl: &AudioBefehl) -> Option<DeckId> {
    match befehl {
        AudioBefehl::DeckStreamLade(d, _)
        | AudioBefehl::DeckStreamFenster(d, _)
        | AudioBefehl::DeckEntlade(d)
        | AudioBefehl::DeckPlay(d)
        | AudioBefehl::DeckPause(d)
        | AudioBefehl::DeckStop(d)
        | AudioBefehl::DeckStopBei(d, _)
        | AudioBefehl::DeckSuche(d, _)
        | AudioBefehl::DeckSpringeRelativ(d, _)
        | AudioBefehl::DeckLoop(d, _, _)
        | AudioBefehl::DeckBeatloop(d, _, _)
        | AudioBefehl::DeckLoopAus(d)
        | AudioBefehl::DeckPitch(d, _)
        | AudioBefehl::DeckKeylock(d, _) => Some(*d),
        _ => None,
    }
}

fn lauf(
    mut ring: rtrb::Consumer<AudioBefehl>,
    tel: Arc<crate::audio::Telemetrie>,
    anzahl: usize,
    stopp: Arc<AtomicBool>,
    messwerte: Arc<Mutex<Messwerte>>,
    referenzen: Referenzen,
) {
    let mut decks: Vec<Deck> = (0..anzahl).map(|_| Deck::neu(GERAET)).collect();
    let mut vorige: Vec<Option<u64>> = vec![None; anzahl];
    let mut seit_luecke: Vec<u64> = vec![0; anzahl];
    let mut naechster = Instant::now();
    let mut fenster_log: Vec<FensterEreignis> = Vec::new();
    while !stopp.load(Ordering::Relaxed) {
        while let Ok(befehl) = ring.pop() {
            wende_an(&mut decks, befehl, &mut fenster_log);
        }
        let refs: Vec<Option<Arc<TrackPuffer>>> = referenzen
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .clone();

        let mut takte = Vec::with_capacity(anzahl);
        let mut abweichungen = vec![0u64; anzahl];
        let mut erste: Vec<Option<String>> = vec![None; anzahl];
        for (i, deck) in decks.iter_mut().enumerate() {
            let pos_vor_periode = deck.position();
            let luecke_vor_periode = deck.stream_unterlaeufe();
            let mut spitze = 0.0_f32;
            for _ in 0..FRAMES_JE_PERIODE {
                let lief = deck.laeuft();
                let pos_vor = deck.position();
                let unterlauf_vor = deck.stream_unterlaeufe();
                let (links, _rechts) = deck.naechster_frame();
                let luecke = deck.stream_unterlaeufe() != unterlauf_vor;
                spitze = spitze.max(links.abs());
                // Eine Unstetigkeit der Position (Befehl, Sprung, offener
                // Sprung) und jede Lücke setzen das Einschwingen zurück.
                let stetig = vorige[i] == Some(pos_vor) && deck.sprung_wartet() == 0;
                // Die Schleifennaht ist ein Sprung wie jeder andere. Der Kopf geht dort
                // rückwärts und blendet 128 Frames lang vom gehaltenen letzten Frame auf den neuen
                // Kopf, statt hinter das Schleifenende zu lesen; für Material, das an der Naht
                // nicht genau periodisch ist, weicht die Blende vom Inhalt der Quelle ab, und das
                // ist gewollt.
                let wickelt = deck.position() < pos_vor;
                if luecke || !lief || !stetig || wickelt {
                    seit_luecke[i] = 0;
                } else {
                    seit_luecke[i] += 1;
                }
                vorige[i] = Some(deck.position());
                if seit_luecke[i] > EINSCHWINGEN_FRAMES
                    && lief
                    && !deck.am_ende()
                    && let Some(referenz) = &refs[i]
                    && pos_vor < referenz.frames() as u64
                {
                    let (soll, _) = referenz.frame(pos_vor as usize);
                    if soll.abs() > 0.02 && (links - soll).abs() > 2e-3 {
                        abweichungen[i] += 1;
                        if erste[i].is_none() {
                            erste[i] = Some(format!(
                                "Deck {i}: an Position {pos_vor} klingt {links}, die Quelle hat {soll}"
                            ));
                        }
                    }
                }
            }
            takte.push(Takt {
                ende: Instant::now(),
                pos_vor: pos_vor_periode,
                laeuft: deck.laeuft(),
                spitze,
                // Ein Ladevorgang setzt den Zähler des Decks zurück.
                luecke: deck.stream_unterlaeufe().saturating_sub(luecke_vor_periode),
            });
            // Das Blockende des echten Callbacks (`Mixer::rendere_mit_bussen_ereignissen`): Die
            // Fehlframes eines Decks gehen erst hier als Delta an die geteilten Zähler — sonst
            // stünde `stream_fehlframes_gesamt` im Bericht auf null.
            deck.zaehler_veroeffentlichen();
            // Die Telemetrie, die der Statusbericht liest (callback.rs, `melde`).
            let z = &tel.decks[i];
            z.hat_track.store(deck.hat_track(), Ordering::Relaxed);
            z.laeuft.store(deck.laeuft(), Ordering::Relaxed);
            z.am_ende.store(deck.am_ende(), Ordering::Relaxed);
            z.position.store(deck.position(), Ordering::Relaxed);
            z.frames.store(deck.frames_u64(), Ordering::Relaxed);
            z.rate.store(deck.track_rate(), Ordering::Relaxed);
            z.stream_unterlaeufe
                .store(deck.stream_unterlaeufe(), Ordering::Relaxed);
            let (von, bis) = deck.loop_grenzen().unwrap_or((0, 0));
            z.loop_an.store(deck.loop_laeuft(), Ordering::Relaxed);
            z.loop_von.store(von, Ordering::Relaxed);
            z.loop_bis.store(bis, Ordering::Relaxed);
        }
        {
            let mut m = messwerte
                .lock()
                .unwrap_or_else(|vergiftet| vergiftet.into_inner());
            for (i, takt) in takte.into_iter().enumerate() {
                m.takte[i].push(takt);
                m.abweichungen[i] += abweichungen[i];
                if m.erste_abweichung[i].is_none() {
                    m.erste_abweichung[i] = erste[i].take();
                }
            }
            m.fenster.append(&mut fenster_log);
        }
        naechster += PERIODE;
        let jetzt = Instant::now();
        if naechster > jetzt {
            std::thread::sleep(naechster - jetzt);
        } else if jetzt - naechster > Duration::from_millis(100) {
            naechster = jetzt;
        }
    }
}

// ---------------------------------------------------------------------------
// Das Pult der Probe
// ---------------------------------------------------------------------------

struct Pult {
    s: Arc<AppState>,
    soft: WeicherCallback,
    referenzen: Referenzen,
    ordner: Testordner,
    dateien: AtomicU32,
    /// Die Nummer dieses Pults — Teil jedes Dateinamens, siehe [`Pult::quelle`].
    nr: u32,
    /// Zuletzt deklariert, damit es nach dem weichen Callback fällt: Die
    /// nächste Probe beginnt erst, wenn dessen Faden beendet ist.
    _einzeln: std::sync::MutexGuard<'static, ()>,
}

impl Pult {
    fn neu(decks: usize) -> Self {
        Self::aufbauen(decks, None)
    }

    fn mit_grenzen(decks: usize, grenzen: crate::ressourcen::Grenzen) -> Self {
        Self::aufbauen(decks, Some(grenzen))
    }

    fn aufbauen(decks: usize, grenzen: Option<crate::ressourcen::Grenzen>) -> Self {
        let einzeln = EINZELN
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        let decks = decks.max(2);
        let (s, ring) = match grenzen {
            Some(grenzen) => {
                crate::server::state::mit_testgrenzen(grenzen, || zustand_mit_ring(4_096))
            }
            None => zustand_mit_ring(4_096),
        };
        let nr = EINDEUTIG.fetch_add(1, Ordering::Relaxed);
        let ordner = Testordner::neu(&format!("deck-transport-{nr}"));
        s.erlaube_wurzel(ordner.to_path_buf());
        let tel = Arc::clone(s.audio().as_ref().expect("Audiogriff").telemetrie());
        // Die Geräterate, die der echte Callback beim Start veröffentlicht:
        // Der Statusbericht rechnet damit die Wartezeit in Millisekunden.
        tel.abtastrate.store(48_000, Ordering::Relaxed);
        if decks > 2 {
            let antwort = antwort(
                &s,
                &format!(r#"{{"type":"setKanaele","id":1,"anzahl":{decks}}}"#),
            );
            assert!(matches!(antwort, Event::Ok { .. }), "{antwort:?}");
        }
        let referenzen: Referenzen = Arc::new(Mutex::new(vec![None; decks]));
        let soft = WeicherCallback::starte(ring, tel, decks, Arc::clone(&referenzen));
        Self {
            s,
            soft,
            referenzen,
            ordner,
            dateien: AtomicU32::new(0),
            nr,
            _einzeln: einzeln,
        }
    }

    /// Schreibt eine neue Quelle in dieses Pult und gibt ihren Pfad zurück.
    ///
    /// Der Dateiname ist im ganzen Prozess eindeutig (Pult-Nummer, Datei-Nummer):
    /// Die künstliche Dekodierzeit hängt am Dateinamen (`setze_decode_verzoegerung`,
    /// weil `cargo test` viele Tests in einem Prozess fährt).
    fn quelle(&self, format: Format, frames: u64) -> PathBuf {
        let nr = self.dateien.fetch_add(1, Ordering::Relaxed);
        let pfad = self
            .ordner
            .join(format!("quelle-{}-{nr}.{}", self.nr, format.endung()));
        format.schreibe(&pfad, frames);
        pfad
    }

    fn wav(&self, frames: u64) -> PathBuf {
        self.quelle(Format::Wav, frames)
    }

    /// Eine WAV mit eigenem Inhalt (`nr`): eigener Quellschlüssel, eigene Blöcke.
    fn wav_nr(&self, frames: u64, nr: u64) -> PathBuf {
        let n = self.dateien.fetch_add(1, Ordering::Relaxed);
        let pfad = self.ordner.join(format!("quelle-{}-{n}.wav", self.nr));
        schreibe_wav_nr(&pfad, frames, nr);
        pfad
    }

    /// Was der Statusbericht über das Warten dieses Decks sagt.
    fn bericht(&self, deck: DeckId) -> crate::server::protocol::StreamBericht {
        self.s.status().expect("Statusbericht").decks[deck.index()]
            .stream
            .clone()
    }

    /// Die erste Periode nach `ab`, in der das Deck läuft und sein Kopf
    /// mindestens `weit` Frames hinter `ziel` steht: der Beginn der
    /// Wiedergabe, auch bei einer Quelle, die nur Stille trägt.
    async fn warte_kopf(
        &self,
        deck: DeckId,
        ab: Instant,
        ziel: u64,
        weit: u64,
        frist: Duration,
    ) -> Option<Takt> {
        let beginn = Instant::now();
        loop {
            if let Some(t) = self
                .takte_nach(deck, ab)
                .into_iter()
                .find(|t| t.laeuft && t.pos_vor >= ziel + weit && t.pos_vor < ziel + 20 * weit)
            {
                return Some(t);
            }
            if beginn.elapsed() > frist {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    fn luecke_nach(&self, deck: DeckId, ab: Instant) -> u64 {
        self.takte_nach(deck, ab).iter().map(|t| t.luecke).sum()
    }

    /// Die Fenster, die der weiche Callback für dieses Deck seit `ab` angewendet
    /// hat, in der Reihenfolge ihrer Anwendung: wann, mit welchen Blöcken (Nummern).
    fn fenster_nach(&self, deck: DeckId, ab: Instant) -> Vec<(Instant, Vec<u64>)> {
        let m = self.soft.sperre();
        m.fenster
            .iter()
            .filter(|f| f.deck == deck.index() && f.wann >= ab)
            .map(|f| (f.wann, f.bloecke.clone()))
            .collect()
    }

    fn luecken_trotz_daten(&self, deck: DeckId, ab: Instant) -> Vec<String> {
        let m = self.soft.sperre();
        let mut fenster: Vec<&FensterEreignis> = m
            .fenster
            .iter()
            .filter(|f| f.deck == deck.index())
            .collect();
        fenster.sort_by_key(|f| f.wann);
        let mut verstoesse = Vec::new();
        for t in m.takte[deck.index()]
            .iter()
            .filter(|t| t.ende > ab && t.luecke > 0)
        {
            let Some(aktuell) = fenster.iter().rev().find(|f| f.wann <= t.ende) else {
                continue;
            };
            let erster = t.pos_vor.saturating_sub(1) / BLOCK;
            let letzter = (t.pos_vor + FRAMES_JE_PERIODE as u64 + 2) / BLOCK;
            if (erster..=letzter).all(|b| aktuell.bloecke.contains(&b)) {
                verstoesse.push(format!(
                    "{} Frames Stille in der Periode ab Position {} (Block {}), obwohl das Fenster \
                     {:?} alle Blöcke von {erster} bis {letzter} trug",
                    t.luecke,
                    t.pos_vor,
                    t.pos_vor / BLOCK,
                    aktuell.bloecke
                ));
            }
        }
        verstoesse
    }

    /// Die Ordnung, in der das Deck seine Blöcke bekam — die Aussage, die ein
    /// kalter Start über die Pumpe macht, ohne die Wanduhr zu fragen:
    ///
    /// 1. Das erste Fenster, das den Block am Kopf trägt, trägt höchstens zwei
    ///    Blöcke (der Block am Kopf, kurz vor einer Grenze sein Nachbar): der minimale
    ///    Zielbereich zuerst.
    /// 2. Das nächste Fenster, das einen weiteren Block trägt, trägt
    ///    höchstens drei Blöcke: Jeder neue Block geht hinaus, solange der Vorrat
    ///    am Kopf knapp ist, statt am Ende der Runde mit allen übrigen.
    fn pruefe_fensterordnung(
        &self,
        deck: DeckId,
        ab: Instant,
        kopfblock: u64,
    ) -> Result<(), String> {
        let fenster = self.fenster_nach(deck, ab);
        let Some(erstes) = fenster.iter().position(|(_, b)| b.contains(&kopfblock)) else {
            return Err(format!(
                "kein Fenster mit dem Block {kopfblock} am Kopf wurde angewendet\n{}",
                self.zeitleiste(deck, ab)
            ));
        };
        let (_, bloecke) = &fenster[erstes];
        if bloecke.len() > 2 {
            return Err(format!(
                "das erste Fenster mit dem Block am Kopf trägt {} Blöcke {bloecke:?}: Der Start hat auf den \
                 Rest des Vorhalts gewartet\n{}",
                bloecke.len(),
                self.zeitleiste(deck, ab)
            ));
        }
        let Some((_, naechste)) = fenster[erstes + 1..]
            .iter()
            .find(|(_, b)| b.len() > bloecke.len())
        else {
            return Ok(());
        };
        if naechste.len() > 3 {
            return Err(format!(
                "das nächste Fenster mit einem weiteren Block trägt {} Blöcke {naechste:?}: Die neuen Blöcke \
                 gehen nicht einzeln hinaus, solange der Vorrat knapp ist\n{}",
                naechste.len(),
                self.zeitleiste(deck, ab)
            ));
        }
        Ok(())
    }

    /// Die Zeitleiste dieses Decks seit `ab` für die Meldung einer fehlgeschlagenen
    /// Probe.
    fn zeitleiste(&self, deck: DeckId, ab: Instant) -> String {
        let m = self.soft.sperre();
        let mut zeilen: Vec<(Instant, String)> = Vec::new();
        for f in m
            .fenster
            .iter()
            .filter(|f| f.deck == deck.index() && f.wann >= ab)
        {
            zeilen.push((f.wann, format!("Fenster mit den Blöcken {:?}", f.bloecke)));
        }
        for t in m.takte[deck.index()]
            .iter()
            .filter(|t| t.ende > ab && t.luecke > 0)
        {
            zeilen.push((
                t.ende,
                format!(
                    "Stille {} Frames (Periode ab Position {}, Block {})",
                    t.luecke,
                    t.pos_vor,
                    t.pos_vor / BLOCK
                ),
            ));
        }
        zeilen.sort_by_key(|z| z.0);
        zeilen
            .iter()
            .map(|(wann, text)| {
                format!(
                    "  +{:>5} ms  {text}",
                    wann.saturating_duration_since(ab).as_millis()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Lädt über den echten Ladeweg (`lade_track`) und merkt sich den
    /// residenten Decode derselben Datei als Referenz für den Inhaltsvergleich.
    async fn lade(&self, deck: DeckId, pfad: &Path) {
        let generation = self.s.neue_deck_generation(deck);
        let e = lade_track(
            &self.s,
            1,
            deck,
            pfad.to_string_lossy().into_owned(),
            generation,
        )
        .await;
        assert!(matches!(e, Event::TrackLoaded { .. }), "{e:?}");
        let referenz = crate::decode::lade(pfad).expect("residenter Decode der Referenz");
        self.referenzen
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()] =
            Some(Arc::new(referenz));
        // Der weiche Callback führt `DeckStreamLade` in seiner nächsten Periode
        // aus und veröffentlicht die Telemetrie danach; erst dann kennt `seek`
        // die Rate des Tracks (wie im Betrieb: `hatTrack` läuft `trackLoaded`
        // um bis zu eine Callback-Periode nach).
        let tel = {
            let griff = self.s.audio();
            Arc::clone(griff.as_ref().expect("Audiogriff").telemetrie())
        };
        let beginn = Instant::now();
        while tel.decks[deck.index()].rate.load(Ordering::Relaxed) == 0 {
            assert!(
                beginn.elapsed() < Duration::from_secs(2),
                "der weiche Callback hat den Track nie übernommen"
            );
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    fn befehl(&self, json: &str) {
        let e = antwort(&self.s, json);
        assert!(matches!(e, Event::Ok { .. }), "{json} -> {e:?}");
    }

    fn seek(&self, deck: DeckId, sekunden: f64) {
        self.befehl(&format!(
            r#"{{"type":"seek","id":2,"deck":"{}","positionS":{sekunden}}}"#,
            deck.kurz()
        ));
    }

    fn play(&self, deck: DeckId) {
        self.befehl(&format!(
            r#"{{"type":"play","id":3,"deck":"{}"}}"#,
            deck.kurz()
        ));
    }

    fn stop(&self, deck: DeckId) {
        self.befehl(&format!(
            r#"{{"type":"stop","id":4,"deck":"{}"}}"#,
            deck.kurz()
        ));
    }

    fn takte_nach(&self, deck: DeckId, ab: Instant) -> Vec<Takt> {
        self.soft.sperre().takte[deck.index()]
            .iter()
            .filter(|t| t.ende > ab)
            .copied()
            .collect()
    }

    /// Die erste Periode nach `ab`, in der etwas zu hören ist.
    async fn warte_klang(&self, deck: DeckId, ab: Instant, frist: Duration) -> Option<Takt> {
        let beginn = Instant::now();
        loop {
            if let Some(t) = self
                .takte_nach(deck, ab)
                .into_iter()
                .find(|t| t.spitze > 0.002)
            {
                return Some(t);
            }
            if beginn.elapsed() > frist {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    /// Wartet, bis die letzte Periode des Decks `bedingung` erfüllt.
    async fn warte_bis(
        &self,
        deck: DeckId,
        frist: Duration,
        bedingung: impl Fn(&Takt) -> bool,
    ) -> bool {
        let beginn = Instant::now();
        loop {
            let erfuellt = self.soft.sperre().takte[deck.index()]
                .last()
                .is_some_and(&bedingung);
            if erfuellt {
                return true;
            }
            if beginn.elapsed() > frist {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn pruefe_inhalt(&self, deck: DeckId, was: &str) {
        let m = self.soft.sperre();
        assert_eq!(
            m.abweichungen[deck.index()],
            0,
            "{was}: der gespielte Inhalt passt nicht zur gemeldeten Position - {}",
            m.erste_abweichung[deck.index()]
                .as_deref()
                .unwrap_or("(keine Angabe)")
        );
    }
}

// ---------------------------------------------------------------------------
// Die Proben
// ---------------------------------------------------------------------------

/// Ein kalter Sprung im Stand wartet nur auf seinen einen Block.
///
/// Pausiertes Deck, das Ziel liegt zehn Sekunden weit weg und ist nicht dekodiert;
/// jeder Block braucht 120 ms. `seek` und `play` kommen unmittelbar nacheinander.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ein_kalter_sprung_im_stand_wartet_nur_auf_seinen_einen_block() {
    const D: u64 = 120;
    let pult = Pult::neu(2);
    let pfad = pult.wav(24 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;
    setze_decode_verzoegerung(&pfad, D);

    let ziel = 480_000_u64; // zehn Sekunden: Block 14, nicht dekodiert
    let t_vor = Instant::now();
    pult.seek(DeckId::A, 10.0);
    pult.play(DeckId::A);
    let t_play = Instant::now();
    let erster = pult
        .warte_klang(DeckId::A, t_play, Duration::from_secs(5))
        .await
        .expect("das Deck hat nie angefangen");
    // Nur gegen ein Hängen; Genaueres sagt die Ordnung unten.
    let wartezeit = erster.ende.duration_since(t_play);
    assert!(
        wartezeit <= Duration::from_millis(10 * D),
        "Start nach {wartezeit:?}: Das Deck hängt (Dekodierzeit je Block {D} ms)"
    );
    assert_eq!(
        erster.pos_vor, ziel,
        "der Start muss genau an der gewünschten Stelle beginnen"
    );

    tokio::time::sleep(Duration::from_millis(900)).await;
    pult.pruefe_inhalt(DeckId::A, "nach dem kalten Sprung");
    let danach = pult.takte_nach(DeckId::A, erster.ende);
    assert!(
        danach.len() > 50,
        "das Deck lief nach dem Start nicht weiter"
    );
    // Die Ordnung: der Zielbereich zuerst, dann Block für Block.
    if let Err(grund) = pult.pruefe_fensterordnung(DeckId::A, t_vor, ziel / BLOCK) {
        panic!("{grund}");
    }
    let verstoesse = pult.luecken_trotz_daten(DeckId::A, erster.ende);
    assert!(
        verstoesse.is_empty(),
        "Stille trotz Daten: {verstoesse:?}\nZeitleiste ab Play:\n{}",
        pult.zeitleiste(DeckId::A, t_play)
    );

    // Der Statusbericht sagt, was geschah.
    let b = pult.bericht(DeckId::A);
    assert!(
        b.lade_generation.is_some(),
        "der Strukturbeweis fehlt: {b:?}"
    );
    assert_eq!(
        b.bereit_anzahl, 1,
        "genau ein Start ist abgeschlossen: {b:?}"
    );
    let ms = b.bereit_nach_ms.expect("die Wartezeit steht im Bericht");
    assert!(
        (D as f64 * 0.6..=D as f64 * 10.0).contains(&ms),
        "die Wartezeit {ms} ms passt nicht zur Dekodierzeit von {D} ms je Block"
    );
    assert!(
        !b.wartet_auf_quelle,
        "das Deck spielt, es wartet nicht mehr"
    );
    assert!(b.pcm_vorrat_frames.is_some(), "der Vorrat fehlt: {b:?}");
}

/// Zwei kritische Blöcke werden gleichzeitig geholt.
///
/// Nacheinander geholt kosteten sie zwei Dekodierzeiten.
///
/// Nacheinander geholte Blöcke überlappen nie, gleichzeitig geholte immer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ein_kalter_start_kurz_vor_einer_blockgrenze_holt_beide_bloecke_gleichzeitig() {
    const D: u64 = 120;
    let pult = Pult::neu(2);
    let pfad = pult.wav(24 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;
    setze_decode_verzoegerung(&pfad, D);
    ueberlappung_nullen(&pfad);

    // 9,52 s = Frame 456 960: 1 792 Frames vor der Grenze zwischen Block 13 und 14.
    // Mit den vier Stützstellen und 2 048 Frames Vorlauf braucht der Kopf beide.
    let ziel = 456_960_u64;
    assert!(
        ziel % BLOCK + 2 + 2_048 >= BLOCK,
        "das Ziel liegt nicht nah genug an der Grenze"
    );
    let t_vor = Instant::now();
    pult.seek(DeckId::A, 9.52);
    pult.play(DeckId::A);
    let t_play = Instant::now();
    let erster = pult
        .warte_klang(DeckId::A, t_play, Duration::from_secs(5))
        .await
        .expect("das Deck hat nie angefangen");
    assert!(
        erster.pos_vor.abs_diff(ziel) <= 1,
        "der Start muss an der gewünschten Stelle beginnen: {} statt {ziel}",
        erster.pos_vor
    );
    assert!(
        hoechste_gleichzeitige_dekodierungen(&pfad) >= 2,
        "die beiden kritischen Blöcke wurden nacheinander geholt: {} zugleich in Arbeit (Zeitleiste ab Play:\n{})",
        hoechste_gleichzeitige_dekodierungen(&pfad),
        pult.zeitleiste(DeckId::A, t_play)
    );

    tokio::time::sleep(Duration::from_millis(900)).await;
    pult.pruefe_inhalt(DeckId::A, "nach dem Start vor der Blockgrenze");
    if let Err(grund) = pult.pruefe_fensterordnung(DeckId::A, t_vor, ziel / BLOCK) {
        panic!("{grund}");
    }
}

/// Der Anfang liegt im Cache — warm —, es fehlt nur das Fenster: Nach dem Ende
/// bereitet die Pumpe den Neustart vor.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn der_neustart_nach_dem_ende_ist_lueckenlos() {
    let pult = Pult::neu(2);
    let pfad = pult.wav(3 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;

    pult.seek(DeckId::A, (3 * BLOCK - 6_000) as f64 / 48_000.0);
    pult.play(DeckId::A);
    assert!(
        pult.warte_bis(DeckId::A, Duration::from_secs(3), |t| !t.laeuft
            && t.pos_vor >= 3 * BLOCK)
            .await,
        "das Deck kam nie am Ende an"
    );
    // Eine Weile am Ende stehen — die Pumpe darf sich auf den Neustart einrichten.
    tokio::time::sleep(Duration::from_millis(700)).await;

    let t = Instant::now();
    pult.seek(DeckId::A, 0.0);
    pult.play(DeckId::A);
    let erster = pult
        .warte_klang(DeckId::A, t, Duration::from_secs(3))
        .await
        .expect("der Neustart hat nie angefangen");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let takte = pult.takte_nach(DeckId::A, t);
    let luecke: u64 = takte.iter().map(|t| t.luecke).sum();
    assert_eq!(
        luecke,
        0,
        "der Neustart nach dem Ende kostet {luecke} Frames Stille \
         (erste Wiedergabe nach {:?})",
        erster.ende.duration_since(t)
    );
    assert_eq!(erster.pos_vor, 0, "der Neustart beginnt am Anfang");
    pult.pruefe_inhalt(DeckId::A, "nach dem Neustart");
}

/// Mehrfaches Seek während des Vorladens endet beim letzten Ziel — und wartet
/// nicht auf die alten. Drei kalte Ziele im Abstand von 30 ms, jeder Block 120
/// ms. Die Pumpe darf die Wunschlisten der ersten beiden nicht zu Ende holen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mehrfaches_seek_waehrend_des_vorladens_endet_beim_letzten_ziel() {
    const D: u64 = 120;
    let pult = Pult::neu(2);
    let pfad = pult.wav(24 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;
    setze_decode_verzoegerung(&pfad, D);

    let t_vor = Instant::now();
    pult.seek(DeckId::A, 6.0);
    tokio::time::sleep(Duration::from_millis(30)).await;
    pult.seek(DeckId::A, 9.0);
    tokio::time::sleep(Duration::from_millis(30)).await;
    pult.seek(DeckId::A, 12.0);
    let t_letzt = Instant::now();
    pult.play(DeckId::A);
    let erster = pult
        .warte_klang(DeckId::A, t_letzt, Duration::from_secs(6))
        .await
        .expect("das Deck hat nie angefangen");
    // Wer erst die Fenster der überholten Ziele holte, brauchte sechs Blöcke je Ziel
    // (720 ms). Die Schranke liegt bei fünf Blöcken — sie trennt das von einem
    // Rechner, der einen Rechenfaden 280 ms lang nicht drankommen ließ, ohne ihn zu
    // verstecken.
    let wartezeit = erster.ende.duration_since(t_letzt);
    assert!(
        wartezeit <= Duration::from_millis(5 * D),
        "nach dem letzten Seek vergingen {wartezeit:?}: Die Pumpe holt erst die Fenster der \
         überholten Ziele (Dekodierzeit je Block {D} ms)\n{}",
        pult.zeitleiste(DeckId::A, t_vor)
    );
    assert_eq!(erster.pos_vor, 576_000, "gespielt wird vom LETZTEN Ziel");
    tokio::time::sleep(Duration::from_millis(600)).await;
    pult.pruefe_inhalt(DeckId::A, "nach dem dritten Seek");
    // Die Ordnung: Das erste Fenster mit dem Block des letzten Ziels trägt den Zielbereich,
    // nicht den Vorhalt eines früheren Ziels (Block 17 = 576 000 Frames).
    if let Err(grund) = pult.pruefe_fensterordnung(DeckId::A, t_vor, 576_000 / BLOCK) {
        panic!("{grund}");
    }
}

/// Ein laufender Seek auf ein kaltes Ziel: Die alte Stelle spielt weiter,
/// und der Sprung kommt an, bevor die Geduld des Decks (250 ms) endet.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ein_laufender_seek_auf_ein_kaltes_ziel_springt_ohne_stille() {
    const D: u64 = 120;
    let pult = Pult::neu(2);
    let pfad = pult.wav(24 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;
    pult.play(DeckId::A);
    tokio::time::sleep(Duration::from_millis(500)).await;
    setze_decode_verzoegerung(&pfad, D);

    let ziel = 480_000_u64;
    let t = Instant::now();
    pult.seek(DeckId::A, 10.0);
    assert!(
        pult.warte_bis(DeckId::A, Duration::from_secs(4), |t| t.pos_vor >= ziel)
            .await,
        "das Deck kam nie am Ziel an"
    );
    let sprung = pult
        .takte_nach(DeckId::A, t)
        .into_iter()
        .find(|t| t.pos_vor >= ziel)
        .expect("eine Periode am Ziel");
    let dauer = sprung.ende.duration_since(t);
    assert!(
        dauer <= Duration::from_millis(10 * D),
        "der Sprung kam nach {dauer:?}: Das Deck hängt (Dekodierzeit je Block {D} ms)"
    );
    tokio::time::sleep(Duration::from_millis(700)).await;
    // Die Ordnung: Der Zielbereich geht zuerst hinaus (Block 14 = 480 000 Frames).
    if let Err(grund) = pult.pruefe_fensterordnung(DeckId::A, t, ziel / BLOCK) {
        panic!("{grund}");
    }
    let verstoesse = pult.luecken_trotz_daten(DeckId::A, t);
    assert!(
        verstoesse.is_empty(),
        "Stille trotz Daten: {verstoesse:?}\nZeitleiste ab dem Seek:\n{}",
        pult.zeitleiste(DeckId::A, t)
    );
    let ziel_fenster = pult
        .fenster_nach(DeckId::A, t)
        .into_iter()
        .find(|(_, b)| b.contains(&(ziel / BLOCK)))
        .expect("das Fenster mit dem Ziel");
    let luecke: u64 = pult.takte_nach(DeckId::A, t).iter().map(|t| t.luecke).sum();
    if ziel_fenster.0.duration_since(t) <= Duration::from_millis(150) {
        assert_eq!(
            luecke,
            0,
            "zwischen Seek und Ziel fehlen {luecke} Frames, obwohl das Fenster mit dem Ziel nach {:?} kam: \
             die alte Stelle spielte nicht weiter\n{}",
            ziel_fenster.0.duration_since(t),
            pult.zeitleiste(DeckId::A, t)
        );
    }
    pult.pruefe_inhalt(DeckId::A, "nach dem laufenden Seek");
}

/// Die Blockarbeit steht im Trace (`ressourcen::trace`, nur im Test-Build).
///
/// Gemessen wird die Stille je Deck nach dem Sprung (`luecke_nach`), in Millisekunden. Die Wartezeit
/// des Sprungs zählt nicht: Die alte Stelle spielt weiter, bis das Ziel bereit ist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn zwei_decks_mit_120_ms_der_erste_sprung_ist_nicht_still() {
    const D: u64 = 120;
    // Zwei Perioden des weichen Callbacks (20 ms) und eine Reserve: Bei vorhandenem Fenster gibt es
    // keinen Grund für mehr.
    const GRENZE_MS: u64 = 50;
    let pult = Pult::neu(2);
    let pfad_a = pult.wav_nr(24 * BLOCK, 0);
    let pfad_b = pult.wav_nr(24 * BLOCK, 1);
    setze_decode_verzoegerung(&pfad_a, D);
    setze_decode_verzoegerung(&pfad_b, D);
    pult.lade(DeckId::A, &pfad_a).await;
    pult.lade(DeckId::B, &pfad_b).await;
    pult.seek(DeckId::A, 1.0);
    pult.seek(DeckId::B, 1.0);
    pult.play(DeckId::A);
    pult.play(DeckId::B);
    // Die Sprung-Phase am Draht wartet zehn und zwei Statusberichte, gut eine Sekunde.
    tokio::time::sleep(Duration::from_millis(1_200)).await;

    trace::beginne();
    let t_sprung = Instant::now();
    pult.seek(DeckId::A, 4.5);
    pult.seek(DeckId::B, 4.55);
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let spur = trace::beende();

    // Kontrolle des Melders: Der Trace ist verdrahtet — ohne Anforderungen hätte er nichts gesehen,
    // und eine Null in der Stille bewiese nichts über seine Hooks.
    let angefordert = spur
        .iter()
        .filter(|(_, text)| text.starts_with("anfordern"))
        .count();
    assert!(
        angefordert >= 2,
        "der Trace sah nur {angefordert} Anforderungen: Er ist nicht verdrahtet\n{}",
        trace::als_text(&spur)
    );
    let still_ms = |deck: DeckId| pult.luecke_nach(deck, t_sprung) * 1_000 / 48_000;
    let (still_a, still_b) = (still_ms(DeckId::A), still_ms(DeckId::B));
    // Zum Nachlesen im Lauf (`--nocapture`), auch wenn die Probe besteht.
    eprintln!(
        "Zyklus 0: Deck A {still_a} ms, Deck B {still_b} ms still\n{}\nZeitleiste A:\n{}\nZeitleiste B:\n{}",
        trace::als_text(&spur),
        pult.zeitleiste(DeckId::A, t_sprung),
        pult.zeitleiste(DeckId::B, t_sprung)
    );
    assert!(
        still_a <= GRENZE_MS && still_b <= GRENZE_MS,
        "nach dem ersten Sprung standen Deck A {still_a} ms und Deck B {still_b} ms still \
         (Grenze {GRENZE_MS} ms)\nZeitleiste A:\n{}\nZeitleiste B:\n{}\nTrace der Blockarbeit seit dem Sprung:\n{}",
        pult.zeitleiste(DeckId::A, t_sprung),
        pult.zeitleiste(DeckId::B, t_sprung),
        trace::als_text(&spur)
    );
    pult.pruefe_inhalt(DeckId::A, "nach dem ersten Sprung (A)");
    pult.pruefe_inhalt(DeckId::B, "nach dem ersten Sprung (B)");
}

/// Stop und Play nach langem Spiel sind lückenlos. Das Fenster steht weit
/// hinten im Track; Stop spult an den Anfang zurück, und der Anfang muss
/// bereitstehen, wenn Play kommt — ohne dass jemand `seek` gesagt hat.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_und_play_nach_langem_spiel_sind_lueckenlos() {
    let pult = Pult::neu(2);
    let pfad = pult.wav(24 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;
    pult.seek(DeckId::A, 8.0);
    pult.play(DeckId::A);
    tokio::time::sleep(Duration::from_millis(900)).await;
    pult.stop(DeckId::A);
    tokio::time::sleep(Duration::from_millis(400)).await;

    let t = Instant::now();
    pult.play(DeckId::A);
    let erster = pult
        .warte_klang(DeckId::A, t, Duration::from_secs(3))
        .await
        .expect("Play nach Stop hat nie angefangen");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let luecke: u64 = pult.takte_nach(DeckId::A, t).iter().map(|t| t.luecke).sum();
    assert_eq!(
        luecke,
        0,
        "Stop und Play kosten {luecke} Frames Stille (erste Wiedergabe nach {:?})",
        erster.ende.duration_since(t)
    );
    assert_eq!(erster.pos_vor, 0, "Stop spult an den Anfang");
    pult.pruefe_inhalt(DeckId::A, "nach Stop und Play");

    // Warm: Der zweite Start (nach Stop) wartete nicht — null Frames.
    let b = pult.bericht(DeckId::A);
    assert_eq!(
        b.bereit_anzahl, 2,
        "zwei Starts: der kalte bei 8 s und der warme nach Stop"
    );
    assert!(
        b.bereit_nach_ms.is_some_and(|ms| ms <= 10.0),
        "ein warmer Start wartet nicht: {:?} ms",
        b.bereit_nach_ms
    );
}

// ---------------------------------------------------------------------------
// Key-Lock und Tempo unter den vier Lastjobs
// ---------------------------------------------------------------------------
//
// Gelesen wird am Zähler, nicht an der Uhr.

/// Das Tempo der Szene: 25 % schneller (`setPitch` mit `prozent: 25`), mit Key-Lock — der Dehner (WSOLA) macht die Zeit.
const STRETCH_TEMPO: f64 = 1.25;
/// So lange läuft das Deck nach dem ersten Klang. Bei Tempo 1,25 rückt der Kopf in dieser Zeit um rund fünf Blöcke
/// vor; ohne Nachschub wäre der Vorrat (vier Blöcke voraus) nach gut zwei Sekunden leer.
const STRETCH_SPIELZEIT: Duration = Duration::from_millis(3_500);
/// Eine Obergrenze und kein Vergleich mit der Szene allein: Der weiche Callback ist ein Faden des Rechners, und ein
/// Aussetzer von einigen zehn Millisekunden sagt nichts über die Reserve.
const STRETCH_START_FRIST: Duration = Duration::from_millis(500);

#[derive(Debug)]
struct StretchMessung {
    /// Von `play` bis zur ersten Periode mit Klang.
    bis_klang: Duration,
    /// Frames Stille ab der ersten Periode mit Klang.
    luecke: u64,
    /// Wie weit der Kopf der Quelle in dieser Zeit gerückt ist (Frames der Datei).
    fortschritt: u64,
    /// Der Mittelwert der Frames der Datei, die der Kopf je Periode weiterrückt: 480 bei Tempo 1,0, 600 bei 1,25.
    je_periode: f64,
    last_begonnen_vorher: usize,
    last_begonnen_nachher: usize,
}

/// Eine Szene: Deck laden, Tempo und Key-Lock setzen, (optional) die vier Lastjobs, `play`, [`STRETCH_SPIELZEIT`] spielen.
/// `Err` heißt: Das Deck hat nie angefangen.
async fn stretch_szene(mit_last: bool) -> Result<StretchMessung, String> {
    let pult = Pult::mit_grenzen(2, crate::ressourcen::Grenzen::speicherschonend());
    let deck = DeckId::A;
    let pfad = pult.wav(16 * BLOCK);
    pult.lade(deck, &pfad).await;
    // Tempo und Key-Lock ändern den Klang: Der Inhaltsvergleich mit dem residenten Decode gilt nur bei 1,0.
    pult.referenzen
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()] = None;
    pult.befehl(&format!(
        r#"{{"type":"setPitch","id":5,"deck":"a","prozent":{}}}"#,
        (STRETCH_TEMPO - 1.0) * 100.0
    ));
    pult.befehl(r#"{"type":"setKeylock","id":6,"deck":"a","an":true}"#);

    // Die Ladearbeit des Decks ist getan, bevor die Last beginnt: Die Last soll gegen den Vorhalt im Lauf antreten,
    // nicht gegen das Laden.
    let broker = pult.s.ressourcen();
    warte_haushalt(|| {
        let b = broker.haushalt().bilanz();
        b.laufend + b.wartend == 0
    })
    .await;
    let last = mit_last.then(|| Last::anmelden(broker));
    let last_begonnen_vorher = match &last {
        Some(last) => {
            // Drei Einheiten darf Nicht-Live belegen (vier, davon eine Reserve).
            last_steht(broker, last, 3).await;
            last.begonnen()
        }
        None => 0,
    };

    let t = Instant::now();
    pult.play(deck);
    let erster = pult
        .warte_klang(deck, t, Duration::from_secs(3))
        .await
        .ok_or_else(|| "das Deck hat nie angefangen".to_string())?;
    tokio::time::sleep(STRETCH_SPIELZEIT).await;
    let takte = pult.takte_nach(deck, erster.ende);
    let letzter = takte.last().ok_or("keine Periode nach dem ersten Klang")?;
    let schritte: Vec<u64> = takte
        .windows(2)
        .map(|w| w[1].pos_vor.saturating_sub(w[0].pos_vor))
        .collect();
    let messung = StretchMessung {
        bis_klang: erster.ende.duration_since(t),
        luecke: takte.iter().map(|t| t.luecke).sum(),
        fortschritt: letzter.pos_vor.saturating_sub(erster.pos_vor),
        je_periode: schritte.iter().sum::<u64>() as f64 / schritte.len().max(1) as f64,
        last_begonnen_vorher,
        last_begonnen_nachher: last.as_ref().map_or(0, Last::begonnen),
    };
    if let Some(last) = last {
        last.beenden().await;
    }
    Ok(messung)
}

/// Das Urteil über die Stretch-Szene: alle Verstöße, leer heißt „PCM ohne Loch unter Last“. Derselbe Melder urteilt
/// über den guten und über den schlechten Fall.
fn stretch_verstoesse(solo: &StretchMessung, last: &Result<StretchMessung, String>) -> Vec<String> {
    let last = match last {
        Ok(last) => last,
        Err(grund) => return vec![format!("bei laufender Last: {grund}")],
    };
    let mut v = Vec::new();
    // Die Szene misst nur, wenn das Tempo und der Nachschub wirklich vorkamen. Verstoß ist, was die Last
    // hinzufügt.
    if !(570.0..=630.0).contains(&last.je_periode) {
        v.push(format!(
            "der Kopf rückt {:.1} Frames je Periode, erwartet 600 bei Tempo {STRETCH_TEMPO}: das Tempo hat nicht gewirkt",
            last.je_periode
        ));
    }
    if last.fortschritt < 4 * BLOCK {
        v.push(format!(
            "der Kopf rückte nur {} Frames: weniger als vier Blöcke Nachschub wurden gebraucht",
            last.fortschritt
        ));
    }
    for (wann, begonnen) in [
        ("nach dem Aufbau", last.last_begonnen_vorher),
        ("am Ende der Messung", last.last_begonnen_nachher),
    ] {
        if begonnen != 3 {
            v.push(format!(
                "{wann} haben {begonnen} Lastjobs begonnen, erwartet 3: die Reserve hielt die vierte Einheit nicht frei"
            ));
        }
    }
    if last.luecke > solo.luecke {
        v.push(format!(
            "{} Frames Stille unter Last (allein {})",
            last.luecke, solo.luecke
        ));
    }
    if last.bis_klang > STRETCH_START_FRIST {
        v.push(format!(
            "der Start brauchte {:?} (allein {:?})",
            last.bis_klang, solo.bis_klang
        ));
    }
    v
}

/// Die vierte Einheit gehört dem hörbaren Abnehmer; der Nachschub des Vorhalts (fünf Blöcke in dreieinhalb Sekunden,
/// jeder durch den einen Slot) kommt rechtzeitig, das Deck zählt null Frames Stille.
///
/// Rot ohne die Reserve: `HADES_MUTANT=live_reserve_aus` — alle vier Lastjobs laufen, der Nachschub bekommt keinen
/// Platz, und der Vorrat ist nach gut zwei Sekunden leer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ein_deck_mit_key_lock_und_tempo_hoert_unter_vier_lastjobs_kein_loch() {
    let solo = stretch_szene(false)
        .await
        .expect("allein muss das Deck anfangen");
    let last = stretch_szene(true).await;
    println!("MESSUNG Stretch allein: {solo:?}");
    println!("MESSUNG Stretch unter vier Lastjobs: {last:?}");
    let verstoesse = stretch_verstoesse(&solo, &last);
    assert!(
        verstoesse.is_empty(),
        "Key-Lock und Tempo halten unter vier Lastjobs nicht: {verstoesse:#?}"
    );
}

/// Kontrolle des Melders: Er findet jeden Verstoß, wenn man ihn ihm hinhält. Ohne diese Probe wäre „keine
/// Verstöße“ eine Null ohne Beleg, dass der Melder treffen könnte.
#[test]
fn der_melder_der_stretch_szene_findet_jeden_verstoss() {
    let gut = || StretchMessung {
        bis_klang: Duration::from_millis(12),
        luecke: 0,
        fortschritt: 210_000,
        je_periode: 600.0,
        last_begonnen_vorher: 3,
        last_begonnen_nachher: 3,
    };
    assert_eq!(
        stretch_verstoesse(&gut(), &Ok(gut())),
        Vec::<String>::new(),
        "Kontrollfall: die gute Messung ist kein Verstoß"
    );
    let schlecht = |aendern: &dyn Fn(&mut StretchMessung)| {
        let mut m = gut();
        aendern(&mut m);
        stretch_verstoesse(&gut(), &Ok(m))
    };
    assert!(!schlecht(&|m| m.luecke = 1).is_empty(), "ein Frame Stille");
    assert!(
        !schlecht(&|m| m.je_periode = 480.0).is_empty(),
        "das Tempo hat nicht gewirkt"
    );
    assert!(
        !schlecht(&|m| m.fortschritt = 100_000).is_empty(),
        "weniger als vier Blöcke Nachschub"
    );
    assert!(
        !schlecht(&|m| m.last_begonnen_vorher = 4).is_empty(),
        "die vierte Einheit wurde belegt"
    );
    assert!(
        !schlecht(&|m| m.last_begonnen_nachher = 4).is_empty(),
        "die Last gab nach"
    );
    assert!(
        !schlecht(&|m| m.bis_klang = Duration::from_millis(600)).is_empty(),
        "Start über 500 ms"
    );
    // Stille, die schon allein da ist, ist kein Verstoß der Last — erst der Zuwachs ist einer.
    let mut laut = gut();
    laut.luecke = 5;
    let mut gleich = gut();
    gleich.luecke = 5;
    assert!(
        stretch_verstoesse(&laut, &Ok(gleich)).is_empty(),
        "gleich viel Stille unter Last wie allein ist kein Zuwachs"
    );
    let mut mehr = gut();
    mehr.luecke = 6;
    assert!(
        !stretch_verstoesse(&laut, &Ok(mehr)).is_empty(),
        "ein Frame mehr Stille unter Last als allein ist ein Verstoß"
    );
    assert_eq!(
        stretch_verstoesse(&gut(), &Err("kein Klang".to_string())).len(),
        1,
        "ein Deck, das nie anfängt, ist ein Verstoß"
    );
}

// ---------------------------------------------------------------------------
// Vier AAC-Decks spät in einem langen Titel
// ---------------------------------------------------------------------------
//
// Ohne warme Decoder dekodierte jeder AAC-Block den Titel vom Anfang: Bei 6:40 kostete jeder Block so viel
// wie 538 Blöcke.

/// So weit hinten spielen die vier Decks: 6:40 — ein kalter Block dekodiert dort den Titel vom Anfang.
const AAC_SPAET_S: f64 = 400.0;
/// So lange spielen sie unter der Last: rund dreizehn Blöcke je Deck, gut dreimal der Vorrat (vier Blöcke voraus).
const AAC_SPIELZEIT: Duration = Duration::from_secs(10);
/// Schutz vor dem Hängen beim Laden (vier Analysen des 90-s-Fensters, eine nach der anderen) und beim Füllen der
/// Vorräte an der kalten Stelle — kein Maß.
const AAC_RUHE_FRIST: Duration = Duration::from_secs(120);

/// Wartet, bis der Haushalt nichts mehr tut: nichts läuft, nichts wartet.
async fn warte_auf_ruhe(broker: &crate::ressourcen::broker::Laufzeitbroker) {
    tokio::time::timeout(AAC_RUHE_FRIST, async {
        loop {
            let b = broker.haushalt().bilanz();
            if b.laufend + b.wartend == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("der Haushalt kam rechtzeitig zur Ruhe");
}

/// Messung (von Hand): Vier AAC-Decks spät in einem langen Titel hören unter den vier Lastjobs kein Loch. Alle
/// vier springen auf 6:40 und füllen ihren Vorrat an der kalten Stelle; dann stehen die Lastjobs, dann spielen alle
/// vier zehn Sekunden — ihr Nachschub geht durch die eine freie Einheit. Gezählt wird die Stille je Deck (Unterläufe
/// des Stroms, in Frames).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Messung von Hand: HADES_PRUEF_LANGES_M4A nennt einen AAC-Titel von mindestens 7 Minuten"]
async fn messung_vier_aac_decks_spaet_im_langen_titel_unter_vier_lastjobs() {
    let Some(material) = std::env::var_os("HADES_PRUEF_LANGES_M4A").map(PathBuf::from) else {
        eprintln!("nicht gemessen: HADES_PRUEF_LANGES_M4A fehlt");
        return;
    };
    let pult = Pult::mit_grenzen(4, crate::ressourcen::Grenzen::speicherschonend());
    let decks: Vec<DeckId> = (0..4)
        .map(|i| DeckId::neu(i).expect("ein Deck dieser Nummer"))
        .collect();
    for (i, &deck) in decks.iter().enumerate() {
        let pfad = pult.ordner.join(format!("lang-{}-{i}.m4a", pult.nr));
        std::fs::copy(&material, &pfad).expect("Kopie des Titels");
        pult.lade(deck, &pfad).await;
        // Kein Inhaltsvergleich: Der Titel hat 44,1 kHz, das Gerät 48 — der Kopf liest zwischen den Frames. Die
        // Bitgleichheit misst `decode::codec_randfaelle` an der Quelle; hier zählt die Stille.
        pult.referenzen
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()] = None;
    }
    let broker = pult.s.ressourcen();
    warte_auf_ruhe(broker).await;
    for &deck in &decks {
        pult.seek(deck, AAC_SPAET_S);
    }
    // Die Vorräte an der kalten Stelle: Die ersten Blöcke jedes Decks dekodieren den Titel vom Anfang.
    let t_fuellen = Instant::now();
    warte_auf_ruhe(broker).await;
    let fuellen = t_fuellen.elapsed();

    let last = Last::anmelden(broker);
    last_steht(broker, &last, 3).await;
    let begonnen_vorher = last.begonnen();
    let t = Instant::now();
    for &deck in &decks {
        pult.play(deck);
    }
    let mut erste = Vec::with_capacity(decks.len());
    for &deck in &decks {
        let erster = pult
            .warte_klang(deck, t, Duration::from_secs(3))
            .await
            .unwrap_or_else(|| panic!("Deck {} hat nie angefangen", deck.kurz()));
        erste.push(erster);
    }
    tokio::time::sleep(AAC_SPIELZEIT).await;
    let begonnen_nachher = last.begonnen();
    let mut zeilen = Vec::with_capacity(decks.len());
    let mut verstoesse = Vec::new();
    for (&deck, erster) in decks.iter().zip(&erste) {
        let takte = pult.takte_nach(deck, erster.ende);
        let luecke: u64 = takte.iter().map(|t| t.luecke).sum();
        let fortschritt = takte
            .last()
            .map_or(0, |l| l.pos_vor.saturating_sub(erster.pos_vor));
        zeilen.push(format!(
            "{}: {luecke} Frames Stille, Kopf +{fortschritt} Frames",
            deck.kurz()
        ));
        if luecke > 0 {
            verstoesse.push(format!("Deck {}: {luecke} Frames Stille", deck.kurz()));
        }
        if fortschritt < 4 * BLOCK {
            verstoesse.push(format!(
                "Deck {}: Kopf nur +{fortschritt} Frames, weniger als vier Blöcke Nachschub",
                deck.kurz()
            ));
        }
    }
    last.beenden().await;
    eprintln!(
        "MESSUNG vier AAC-Decks bei {AAC_SPAET_S} s: Vorräte gefüllt in {fuellen:?}; {} s unter vier Lastjobs \
         ({begonnen_vorher}/{begonnen_nachher} begonnen): {}",
        AAC_SPIELZEIT.as_secs(),
        zeilen.join("; ")
    );
    if (begonnen_vorher, begonnen_nachher) != (3, 3) {
        verstoesse.push(format!(
            "die Last stand nicht die ganze Zeit: {begonnen_vorher}/{begonnen_nachher} begonnen, erwartet 3/3"
        ));
    }
    assert!(
        verstoesse.is_empty(),
        "vier AAC-Decks spät im Titel unter Last: {verstoesse:#?}"
    );
}

/// Eine Quelle, die nie kommt, endet endlich — und eine neue Absicht bleibt
/// möglich.
///
/// Das Deck hält seine Quelle, darum bleibt eine gelöschte Datei lesbar, bis das
/// Deck sie entlädt — das ist die Probe darunter
/// (`eine_geloeschte_datei_spielt_weiter_solange_das_deck_sie_haelt`); eine Quelle,
/// die nicht kommt, ist eine, die haengt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eine_quelle_die_nie_kommt_endet_endlich_und_laesst_eine_neue_absicht_zu() {
    let pult = Pult::neu(2);
    let pfad = pult.wav(24 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;
    setze_decode_verzoegerung(&pfad, 60_000);

    pult.seek(DeckId::A, 10.0);
    pult.play(DeckId::A);
    let t0 = Instant::now();
    assert!(
        pult.warte_klang(DeckId::A, t0, Duration::from_millis(300))
            .await
            .is_none(),
        "ohne Quelle gibt es nichts zu hören"
    );
    let steht = pult
        .warte_bis(DeckId::A, Duration::from_millis(5_500), |t| !t.laeuft)
        .await;
    assert!(
        steht,
        "nach {:?} läuft das Deck immer noch und spielt Stille: Das Warten hat kein Ende",
        t0.elapsed()
    );
    let b = pult.bericht(DeckId::A);
    assert_eq!(
        b.stream_abbrueche, 1,
        "der Abbruch an der Frist fehlt im Bericht: {b:?}"
    );
    assert!(
        !b.wartet_auf_quelle,
        "nach dem Abbruch wartet nichts: {b:?}"
    );
    assert!(
        b.stream_fehlframes_gesamt > 0,
        "die Stille ist gezählt: {b:?}"
    );
    assert_eq!(
        b.stream_luecken_anzahl, 1,
        "eine zusammenhängende Strecke: {b:?}"
    );

    // Die Quelle liefert wieder.
    setze_decode_verzoegerung(&pfad, 0);
    let t1 = Instant::now();
    pult.play(DeckId::A);
    let erster = pult
        .warte_klang(DeckId::A, t1, Duration::from_secs(3))
        .await
        .expect("nach der Rückkehr der Quelle kommt auf Play kein Ton");
    assert_eq!(
        erster.pos_vor, 480_000,
        "es geht an der gewünschten Stelle los"
    );
}

/// Eine gelöschte Datei spielt weiter, solange das Deck sie hält.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eine_geloeschte_datei_spielt_weiter_solange_das_deck_sie_haelt() {
    let pult = Pult::neu(2);
    let pfad = pult.wav(24 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;
    std::fs::remove_file(&pfad).expect("Löschen muss erlaubt bleiben");
    assert!(!pfad.exists(), "Vorbedingung: Der Pfad ist weg");

    pult.seek(DeckId::A, 10.0);
    pult.play(DeckId::A);
    let t = Instant::now();
    let erster = pult
        .warte_klang(DeckId::A, t, Duration::from_secs(3))
        .await
        .expect("das Deck spielt aus der gehaltenen Datei");
    assert_eq!(erster.pos_vor, 480_000, "an der gewünschten Stelle");
    tokio::time::sleep(Duration::from_millis(1_800)).await;
    assert_eq!(
        pult.luecke_nach(DeckId::A, erster.ende),
        0,
        "keine Lücke über mehrere Blockgrenzen"
    );
    pult.pruefe_inhalt(DeckId::A, "aus der gelöschten, gehaltenen Datei");
}

// ---------------------------------------------------------------------------
// Die Quellformate am kalten Start
// ---------------------------------------------------------------------------

/// Ein kalter Start auf einer Quelle dieses Formats — durch den echten Ladeweg, die
/// echte Pumpe, den echten Broker und ein echtes Deck. Der Start kommt binnen des
/// Einzelgrenzwerts (500 ms), beginnt an der gewünschten Stelle, danach fehlt kein
/// Frame, und der Statusbericht nennt die Wartezeit. Wo die Quelle Inhalt hat,
/// stimmt er mit dem Decode derselben Datei überein.
async fn kalter_start_je_format(format: Format, rate: f64, hat_inhalt: bool) {
    const D: u64 = 60;
    let pult = Pult::neu(2);
    let pfad = pult.quelle(format, 24 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;
    setze_decode_verzoegerung(&pfad, D);

    let ziel_s = 10.0;
    let ziel = (ziel_s * rate).round() as u64;
    let t_vor = Instant::now();
    pult.seek(DeckId::A, ziel_s);
    pult.play(DeckId::A);
    let t = Instant::now();
    let erster = pult
        .warte_kopf(DeckId::A, t, ziel, 2_200, Duration::from_secs(5))
        .await
        .unwrap_or_else(|| panic!("{format:?}: das Deck hat nie angefangen"));
    let wartezeit = erster.ende.duration_since(t);
    assert!(
        wartezeit <= Duration::from_millis(2_000),
        "{format:?}: Start nach {wartezeit:?} - das Deck hängt"
    );

    tokio::time::sleep(Duration::from_millis(800)).await;
    // Die Ordnung (der Zielbereich zuerst) und keine Stille bei vollem Fenster.
    if let Err(grund) = pult.pruefe_fensterordnung(DeckId::A, t_vor, ziel / BLOCK) {
        panic!("{format:?}: {grund}");
    }
    let verstoesse = pult.luecken_trotz_daten(DeckId::A, erster.ende);
    assert!(
        verstoesse.is_empty(),
        "{format:?}: Stille trotz Daten: {verstoesse:?}\nZeitleiste ab Play:\n{}",
        pult.zeitleiste(DeckId::A, t)
    );
    if hat_inhalt {
        pult.pruefe_inhalt(DeckId::A, &format!("{format:?} nach dem kalten Start"));
    }
    let b = pult.bericht(DeckId::A);
    assert_eq!(b.bereit_anzahl, 1, "{format:?}: {b:?}");
    assert!(
        b.bereit_nach_ms
            .is_some_and(|ms| (40.0..=2_000.0).contains(&ms)),
        "{format:?}: Wartezeit im Bericht {:?}",
        b.bereit_nach_ms
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn kalter_start_von_wav() {
    kalter_start_je_format(Format::Wav, 48_000.0, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn kalter_start_von_flac() {
    kalter_start_je_format(Format::Flac, 48_000.0, true).await;
}

/// Kalter ADPCM-Start benutzt bei einem falschen erfolgreichen Container-Seek
/// denselben begrenzten Decoder von vorn und beginnt am tatsächlichen Zielframe.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn kalter_start_von_ima_adpcm() {
    kalter_start_je_format(Format::Adpcm, 48_000.0, true).await;
}

/// MP3 mit Rahmen aus lauter Nullen: Der Inhalt sagt nichts über die Position
/// (Stille), geprüft werden Wartezeit, Lücken und der Weg durch den Paketlauf
/// der Quellenprobe. Die Rate der Datei (44,1 kHz) weicht vom Gerät ab.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn kalter_start_von_mp3() {
    kalter_start_je_format(Format::Mp3Stille, 44_100.0, false).await;
}

// ---------------------------------------------------------------------------
// Viele Decks, gleichzeitig kalt
// ---------------------------------------------------------------------------

/// `anzahl` Decks starten gleichzeitig an kalten Stellen. Jedes beginnt an
/// seiner Stelle mit dem richtigen Inhalt, bekommt seinen Zielbereich zuerst
/// (die Fensterordnung), und keinem fehlt ein Frame bei vollem Fenster. Mit
/// `identisch` lesen alle dieselbe Datei — der Decode wird geteilt —, sonst hat
/// jedes seine eigene.
async fn viele_decks_starten_kalt(anzahl: usize, identisch: bool) {
    const D: u64 = 20;
    let deck = |i: usize| DeckId::neu(i as u8).expect("ein Deck dieser Nummer");
    let pult = Pult::neu(anzahl);
    let mut pfade: Vec<PathBuf> = Vec::new();
    for i in 0..anzahl {
        if identisch && i > 0 {
            pfade.push(pfade[0].clone());
        } else {
            pfade.push(pult.wav_nr(16 * BLOCK, if identisch { 0 } else { i as u64 }));
        }
    }
    for (i, pfad) in pfade.iter().enumerate() {
        pult.lade(deck(i), pfad).await;
    }
    let mut einmalig = pfade.clone();
    einmalig.sort();
    einmalig.dedup();
    for pfad in &einmalig {
        setze_decode_verzoegerung(pfad, D);
    }

    let stelle = |i: usize| 10.0 + i as f64 * 0.05;
    let t_vor = Instant::now();
    for i in 0..anzahl {
        pult.seek(deck(i), stelle(i));
    }
    for i in 0..anzahl {
        pult.play(deck(i));
    }
    let t = Instant::now();
    let mut ersten = Vec::new();
    for i in 0..anzahl {
        let ziel = (stelle(i) * 48_000.0).round() as u64;
        let erster = pult
            .warte_klang(deck(i), t, Duration::from_secs(8))
            .await
            .unwrap_or_else(|| panic!("Deck {i} hat nie angefangen"));
        assert_eq!(
            erster.pos_vor, ziel,
            "Deck {i} beginnt nicht an der gewünschten Stelle"
        );
        ersten.push(erster);
    }
    let spaeteste = ersten
        .iter()
        .map(|e| e.ende.duration_since(t))
        .max()
        .expect("mindestens ein Deck");
    assert!(
        spaeteste <= Duration::from_millis(3_000),
        "{anzahl} Decks: das späteste begann nach {spaeteste:?}"
    );

    tokio::time::sleep(Duration::from_millis(900)).await;
    for (i, erster) in ersten.iter().enumerate() {
        let ziel = (stelle(i) * 48_000.0).round() as u64;
        if let Err(grund) = pult.pruefe_fensterordnung(deck(i), t_vor, ziel / BLOCK) {
            panic!("Deck {i}: {grund}");
        }
        // Ein Deck, das kurz vor einer Blockgrenze startet, kann bei sechzehn gleichzeitig
        // kalten Starts den Folgeblock um eine Periode später bekommen, als sein Kopf ihn
        // braucht (wenige Frames am Blockende). Das ist gezählte Stille, kein Fehler des
        // Decks: verlangt wird nur, dass keine bei vollem Fenster steht.
        let verstoesse = pult.luecken_trotz_daten(deck(i), erster.ende);
        assert!(
            verstoesse.is_empty(),
            "Deck {i}: Stille trotz Daten: {verstoesse:?}\nZeitleiste ab Play:\n{}",
            pult.zeitleiste(deck(i), t)
        );
        pult.pruefe_inhalt(deck(i), &format!("Deck {i} nach dem kalten Start"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn acht_decks_mit_verschiedenen_quellen_starten_kalt() {
    viele_decks_starten_kalt(8, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sechzehn_decks_mit_verschiedenen_quellen_starten_kalt() {
    viele_decks_starten_kalt(16, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn acht_decks_mit_derselben_quelle_starten_kalt() {
    viele_decks_starten_kalt(8, true).await;
}

// ---------------------------------------------------------------------------
// Der Folgeblock eines kalten Starts
// ---------------------------------------------------------------------------

/// Ein kalter Start meldet den Folgeblock zugleich mit dem Kopfblock an — auch wenn der Nachbar nicht
/// kritisch ist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ein_kalter_start_meldet_den_folgeblock_zugleich_mit_dem_kopfblock_an() {
    const D: u64 = 120;
    let pult = Pult::neu(2);
    let pfad = pult.wav(24 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;
    setze_decode_verzoegerung(&pfad, D);
    ueberlappung_nullen(&pfad);

    let ziel = 14 * BLOCK - 4_800;
    assert!(
        ziel % BLOCK + 2 + 2_048 < BLOCK,
        "Voraussetzung: der Nachbarblock ist nicht kritisch (das Ziel liegt zu nah an der Grenze)"
    );
    let t_vor = Instant::now();
    pult.seek(DeckId::A, ziel as f64 / 48_000.0);
    pult.play(DeckId::A);
    let t_play = Instant::now();
    let erster = pult
        .warte_klang(DeckId::A, t_play, Duration::from_secs(5))
        .await
        .expect("das Deck hat nie angefangen");
    assert!(
        erster.pos_vor.abs_diff(ziel) <= 1,
        "der Start muss an der gewünschten Stelle beginnen: {} statt {ziel}",
        erster.pos_vor
    );
    // Der Start ist nicht verzögert worden: Der Kopf allein macht „bereit“ (ein Block, nicht zwei).
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert!(
        hoechste_gleichzeitige_dekodierungen(&pfad) >= 2,
        "Kopf- und Folgeblock wurden nacheinander geholt: {} zugleich in Arbeit (Zeitleiste ab Play:\n{})",
        hoechste_gleichzeitige_dekodierungen(&pfad),
        pult.zeitleiste(DeckId::A, t_play)
    );
    pult.pruefe_inhalt(DeckId::A, "nach dem Start vor der Blockgrenze");
    if let Err(grund) = pult.pruefe_fensterordnung(DeckId::A, t_vor, ziel / BLOCK) {
        panic!("{grund}");
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Szene {
    /// Alle Decks stehen und starten zugleich an einer kalten Stelle (Seek, dann Play) — die Phase `kalt`.
    Kalt,
    /// Alle Decks spielen und springen zugleich an eine kalte Stelle (nur Seek) — die Phase `sprung`.
    Sprung,
}

impl Szene {
    fn name(self) -> &'static str {
        match self {
            Self::Kalt => "kalt",
            Self::Sprung => "sprung",
        }
    }
}

fn modus_name(modus: VorabModus) -> &'static str {
    match modus {
        VorabModus::Aus => "AUS (ohne Vorabladen)",
        VorabModus::Immer => "IMMER",
        VorabModus::Frei => "FREI (nur in freie Kapazität)",
    }
}

struct ModusWaechter;

impl Drop for ModusWaechter {
    fn drop(&mut self) {
        vorab_modus_zuruecksetzen();
    }
}

/// Ein Lauf: was die Decks erlebten und was die Spur des Haushalts dazu sagt.
struct Lauf {
    decks: usize,
    /// Der Kopfblock des Ziels (der Folgeblock ist der nächste).
    kopf: u64,
    wartezeit: Vec<Option<u64>>,
    /// Je Deck: Millisekunden Stille nach diesem Start.
    still: Vec<Option<u64>>,
    inhalt_fehler: Vec<String>,
    spur: Vec<(u64, String)>,
    vorher: crate::ressourcen::broker::Brokerbilanz,
    nachher: crate::ressourcen::broker::Brokerbilanz,
}

/// Fährt eine Szene: `decks` Decks, je eine eigene Quelle mit `verzoegerung_ms` künstlicher Dekodierzeit, alle
/// 100 ms vor einer Blockgrenze (der Nachbarblock ist nicht kritisch, nur der Kopf macht „bereit“). Am Ende
/// gilt wieder die Vorgabe.
async fn fahre_szene(
    szene: Szene,
    modus: Option<VorabModus>,
    decks: usize,
    verzoegerung_ms: u64,
) -> Lauf {
    let deck = |i: usize| DeckId::neu(i as u8).expect("ein Deck dieser Nummer");
    let pult = Pult::neu(decks);
    // Erst jetzt, innerhalb von `EINZELN`: Ein anderes Pult hat seine Pumpen beendet. Der Wächter stellt die
    // Vorgabe wieder her, auch wenn eine Zusicherung dieser Probe fällt (er fällt vor dem Pult).
    let _wiederherstellen = ModusWaechter;
    if let Some(modus) = modus {
        setze_vorab_modus(modus);
    }
    let mut pfade: Vec<PathBuf> = Vec::new();
    for i in 0..decks {
        pfade.push(pult.wav_nr(16 * BLOCK, i as u64));
    }
    for (i, pfad) in pfade.iter().enumerate() {
        pult.lade(deck(i), pfad).await;
    }
    for pfad in &pfade {
        setze_decode_verzoegerung(pfad, verzoegerung_ms);
    }
    let ziel = 11 * BLOCK - 4_800;
    assert!(
        ziel % BLOCK + 2 + 2_048 < BLOCK,
        "Voraussetzung: der Nachbarblock ist nicht kritisch"
    );
    let sekunden = ziel as f64 / 48_000.0;
    if szene == Szene::Sprung {
        // Wie der Draht in der Phase `sprung`: Das Deck spielt schon, jeder Zyklus springt es an eine kalte Stelle.
        for i in 0..decks {
            pult.play(deck(i));
        }
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
    let vorher = pult.s.ressourcen().bilanz();
    trace::beginne();
    let t0 = Instant::now();
    for i in 0..decks {
        pult.seek(deck(i), sekunden);
    }
    if szene == Szene::Kalt {
        for i in 0..decks {
            pult.play(deck(i));
        }
    }
    let frist = Instant::now() + Duration::from_secs(6);
    let mut erste: Vec<Option<Takt>> = vec![None; decks];
    while erste.iter().any(Option::is_none) && Instant::now() < frist {
        for (i, platz) in erste.iter_mut().enumerate() {
            if platz.is_some() {
                continue;
            }
            let takte = pult.takte_nach(deck(i), t0);
            *platz = match szene {
                // Der erste hörbare Frame nach dem Start.
                Szene::Kalt => takte.into_iter().find(|t| t.spitze > 0.002),
                Szene::Sprung => takte
                    .into_iter()
                    .find(|t| t.laeuft && t.pos_vor >= ziel && t.pos_vor < ziel + 48_000),
            };
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Gut eine Sekunde Spiel nach dem letzten Start: Die erste Blockgrenze liegt 100 ms hinter dem Start.
    tokio::time::sleep(Duration::from_millis(1_400)).await;
    let spur = trace::beende();
    let nachher = pult.s.ressourcen().bilanz();

    let wartezeit: Vec<Option<u64>> = erste
        .iter()
        .map(|e| e.map(|t| t.ende.duration_since(t0).as_millis() as u64))
        .collect();
    let still: Vec<Option<u64>> = erste
        .iter()
        .enumerate()
        .map(|(i, e)| e.map(|t| pult.luecke_nach(deck(i), t.ende) * 1_000 / 48_000))
        .collect();
    let inhalt_fehler: Vec<String> = {
        let m = pult.soft.sperre();
        (0..decks)
            .filter(|&i| m.abweichungen[i] > 0)
            .map(|i| {
                format!(
                    "Deck {i}: {} Frames, erste: {}",
                    m.abweichungen[i],
                    m.erste_abweichung[i].as_deref().unwrap_or("-")
                )
            })
            .collect()
    };
    Lauf {
        decks,
        kopf: ziel / BLOCK,
        wartezeit,
        still,
        inhalt_fehler,
        spur,
        vorher,
        nachher,
    }
}

/// Die Zahl hinter `marke`: `zahl_nach("job 12 startet", "job ")` ist `Some(12)`.
fn zahl_nach(text: &str, marke: &str) -> Option<u64> {
    let rest = text.split(marke).nth(1)?;
    let ziffern: String = rest.chars().take_while(char::is_ascii_digit).collect();
    ziffern.parse().ok()
}

/// Der Schlüssel in Hex zwischen `von` und `bis`, wie ihn die Zeile „anfordern“ nach dem Block schreibt.
fn hex_zwischen(text: &str, von: char, bis: char) -> Option<u64> {
    let rest = text.split(von).nth(1)?;
    let hex = rest.split(bis).next()?;
    u64::from_str_radix(hex.trim(), 16).ok()
}

/// Die Nummer der Probequelle in einer Zeile „anfordern quelle-<pult>-<n>.wav …“ oder „ergebnis …“.
fn datei_nr(text: &str) -> Option<usize> {
    let name = text.split_whitespace().nth(1)?;
    name.rsplit('-').next()?.strip_suffix(".wav")?.parse().ok()
}

/// Median, 95. Perzentil und größter Wert als Text.
fn median_p95_max(werte: &[u64]) -> String {
    if werte.is_empty() {
        return "-".to_string();
    }
    let mut sortiert = werte.to_vec();
    sortiert.sort_unstable();
    let n = sortiert.len();
    format!(
        "{} / {} / {}",
        sortiert[n / 2],
        sortiert[(n * 95 / 100).min(n - 1)],
        sortiert[n - 1]
    )
}

fn zeige_werte(werte: &[Option<u64>]) -> String {
    let teile: Vec<String> = werte
        .iter()
        .map(|w| w.map_or("-".to_string(), |v| v.to_string()))
        .collect();
    format!("[{}]", teile.join(", "))
}

/// Wie oft ein Vorab in diesem Lauf auf seinen Platz verzichtet hat (die Spurzeilen „vorab verzichtet …“).
fn vorab_verzichtet(lauf: &Lauf) -> usize {
    lauf.spur
        .iter()
        .filter(|(_, t)| t.starts_with("vorab verzichtet"))
        .count()
}

fn vorab_angenommen(lauf: &Lauf) -> usize {
    let zaehle = |anfang: &str| {
        lauf.spur
            .iter()
            .filter(|(_, t)| t.starts_with(anfang))
            .count()
    };
    zaehle("vorab geplant").saturating_sub(zaehle("vorab verzichtet"))
}

/// Eine Anmeldung beim Haushalt, wie die Spur sie zeigt (in der Reihenfolge der Jobnummern).
struct SpurAnmeldung {
    job: u64,
    deck: usize,
    /// `u64::MAX`, wenn der Schlüssel zu keiner Anforderung der Spur gehört.
    block: u64,
    geteilt: bool,
}

/// Liest die Spur eines Laufs.
fn werte_spur_aus(lauf: &Lauf) -> String {
    use std::collections::BTreeMap;
    let spur = &lauf.spur;
    let (kopf, decks) = (lauf.kopf, lauf.decks);
    let folge = kopf + 1;
    let rolle = |block: u64| -> &'static str {
        if block == kopf {
            "Kopf"
        } else if block == folge {
            "Folge"
        } else {
            "andere"
        }
    };

    // Der Schlüssel eines Blocks hängt nur an seiner Stelle: Aus den Anforderungen wird er zum Block.
    let mut schluessel_block: BTreeMap<u64, u64> = BTreeMap::new();
    for (_, text) in spur {
        if text.starts_with("anfordern ")
            && let (Some(schluessel), Some(block)) =
                (hex_zwischen(text, '(', ')'), zahl_nach(text, "Block "))
        {
            schluessel_block.insert(schluessel, block);
        }
    }

    // (a) Die Anmeldungen in der Reihenfolge, in der der Haushalt sie nummerierte.
    let mut anmeldungen: Vec<SpurAnmeldung> = Vec::new();
    for (_, text) in spur {
        let Some(rest) = text.strip_prefix("anmeldung ") else {
            continue;
        };
        let schluessel = rest
            .split(':')
            .next()
            .and_then(|hex| u64::from_str_radix(hex.trim(), 16).ok());
        let (Some(schluessel), Some(job), Some(deck)) = (
            schluessel,
            zahl_nach(text, "job "),
            zahl_nach(text, "bereich deck:"),
        ) else {
            continue;
        };
        anmeldungen.push(SpurAnmeldung {
            job,
            deck: deck as usize,
            block: schluessel_block
                .get(&schluessel)
                .copied()
                .unwrap_or(u64::MAX),
            geteilt: text.contains("(geteilt)"),
        });
    }
    let mut je_deck: Vec<String> = Vec::new();
    let mut fremd_summe = 0usize;
    let mut fremd_anzahl = 0usize;
    let mut fremd_je_deck: Vec<Option<u64>> = Vec::new();
    for d in 0..decks {
        let pos_kopf = anmeldungen
            .iter()
            .position(|a| a.deck == d && a.block == kopf);
        let pos_folge = anmeldungen
            .iter()
            .position(|a| a.deck == d && a.block == folge);
        let fremd = match (pos_kopf, pos_folge) {
            (Some(k), Some(f)) if f > k => {
                let n = anmeldungen[k + 1..f]
                    .iter()
                    .filter(|a| a.deck != d && a.block == kopf)
                    .count();
                fremd_summe += n;
                fremd_anzahl += 1;
                Some(n)
            }
            _ => None,
        };
        fremd_je_deck.push(fremd.map(|n| n as u64));
        je_deck.push(format!(
            "Deck {d}: Kopf Job {:?}, Folge Job {:?}, fremde Köpfe dazwischen {fremd:?}",
            pos_kopf.map(|k| anmeldungen[k].job),
            pos_folge.map(|f| anmeldungen[f].job)
        ));
    }
    let reihenfolge: Vec<String> = anmeldungen
        .iter()
        .take(40)
        .map(|a| {
            format!(
                "{}:{}",
                a.deck,
                if a.block == u64::MAX {
                    "?".to_string()
                } else {
                    a.block.to_string()
                }
            )
        })
        .collect();

    // Anforderungen und Abweisungen je Rolle (b).
    let mut anforderungen: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut ergebnisse: BTreeMap<(&'static str, String), usize> = BTreeMap::new();
    for (_, text) in spur {
        if text.starts_with("anfordern ")
            && let Some(block) = zahl_nach(text, "Block ")
        {
            *anforderungen.entry(rolle(block)).or_default() += 1;
        }
        if let Some(rest) = text.strip_prefix("ergebnis ")
            && let Some(block) = zahl_nach(text, "Block ")
        {
            let ergebnis = rest.split(": ").nth(1).unwrap_or("?");
            if ergebnis != "ok" {
                *ergebnisse
                    .entry((rolle(block), ergebnis.to_string()))
                    .or_default() += 1;
            }
        }
    }

    let zaehle = |anfang: &str| spur.iter().filter(|(_, t)| t.starts_with(anfang)).count();
    let geplant = zaehle("vorab geplant");
    let verzichtet = zaehle("vorab verzichtet");
    let abgeholt_ok = spur
        .iter()
        .filter(|(_, t)| t.starts_with("vorab abgeholt") && t.ends_with(": ok"))
        .count();
    let mut abgeholt_sonst: BTreeMap<String, usize> = BTreeMap::new();
    for (_, t) in spur {
        if t.starts_with("vorab abgeholt") && !t.ends_with(": ok") {
            *abgeholt_sonst
                .entry(t.rsplit(": ").next().unwrap_or("?").to_string())
                .or_default() += 1;
        }
    }
    let verworfen = zaehle("vorab verworfen");
    let verworfen_angemeldet = spur
        .iter()
        .filter(|(_, t)| t.starts_with("vorab verworfen") && t.ends_with("lief noch, angemeldet"))
        .count();

    let mut job_block: BTreeMap<u64, u64> = BTreeMap::new();
    for (_, text) in spur {
        if text.starts_with("job ")
            && text.contains(" dekodiert Block ")
            && let (Some(job), Some(block)) = (zahl_nach(text, "job "), zahl_nach(text, "Block "))
        {
            job_block.insert(job, block);
        }
    }
    let mut abbrueche_lief = 0usize;
    let mut abbrueche_wartete = 0usize;
    let mut abgebrochene_folgen = 0usize;
    let mut haltezeiten_us: Vec<u64> = Vec::new();
    for (i, (t, text)) in spur.iter().enumerate() {
        if !text.starts_with("verbraucher ") {
            continue;
        }
        if text.contains("er wartete, entfernt") {
            abbrueche_wartete += 1;
            continue;
        }
        if !text.contains("er laeuft, Abbruch angefordert") {
            continue;
        }
        abbrueche_lief += 1;
        let Some(job) = zahl_nach(text, ", job ") else {
            continue;
        };
        if job_block.get(&job) == Some(&folge) {
            abgebrochene_folgen += 1;
        }
        let ohne = format!("job {job} endet ohne Ergebnis");
        let fertig = format!("job {job} fertig");
        if let Some((t_ende, _)) = spur[i + 1..]
            .iter()
            .find(|(_, z)| *z == ohne || *z == fertig)
        {
            haltezeiten_us.push(t_ende.saturating_sub(*t));
        }
    }
    let hoechstens_laufend = spur
        .iter()
        .filter(|(_, t)| t.contains(" startet ("))
        .filter_map(|(_, t)| zahl_nach(t, "es laufen jetzt "))
        .max()
        .unwrap_or(0);

    let mut kopf_fertig: Vec<Option<u64>> = vec![None; decks];
    let mut folge_fertig: Vec<Option<u64>> = vec![None; decks];
    for (t, text) in spur {
        if !text.starts_with("ergebnis ") || !text.ends_with(": ok") {
            continue;
        }
        let (Some(d), Some(block)) = (datei_nr(text), zahl_nach(text, "Block ")) else {
            continue;
        };
        let ziel = if block == kopf {
            kopf_fertig.get_mut(d)
        } else if block == folge {
            folge_fertig.get_mut(d)
        } else {
            None
        };
        if let Some(platz) = ziel
            && platz.is_none()
        {
            *platz = Some(t / 1_000);
        }
    }
    let abstand: Vec<Option<u64>> = kopf_fertig
        .iter()
        .zip(&folge_fertig)
        .map(|(k, f)| match (k, f) {
            (Some(k), Some(f)) => Some(f.saturating_sub(*k)),
            _ => None,
        })
        .collect();
    let fremd_mittel = if fremd_anzahl > 0 {
        fremd_summe as f64 / fremd_anzahl as f64
    } else {
        f64::NAN
    };

    format!(
        "  Anforderungen je Rolle: {anforderungen:?}; Anmeldungen {} (geteilt {}); höchstens {hoechstens_laufend} Aufträge zugleich laufend\n\
         \x20 Anfragen ohne Ok (Rolle, Ergebnis): {ergebnisse:?}\n\
         \x20 Vorab: geplant {geplant}, verzichtet {verzichtet}, abgeholt ok {abgeholt_ok}, abgeholt sonst {abgeholt_sonst:?}, verworfen {verworfen} (davon angemeldet und noch laufend {verworfen_angemeldet})\n\
         \x20 Abbrüche: Verbraucher weg bei LAUFENDEM Auftrag {abbrueche_lief} (davon Folgeblock {abgebrochene_folgen}), bei wartendem {abbrueche_wartete}; \
         Worker hielt danach noch (µs, Median/p95/größte) {}\n\
         \x20 fremde Köpfe zwischen Kopf und Folgeblock im Mittel {fremd_mittel:.1} bei {fremd_anzahl} Decks ({}); 0 hieße benachbart angemeldet\n\
         \x20 Kopf fertig je Deck (ms): {}\n\
         \x20 Folgeblock fertig je Deck (ms): {}\n\
         \x20 Abstand Folge minus Kopf (ms; das Deck steht, wenn er über den 100 ms Rest bis zur Grenze liegt): {}\n\
         \x20 Reihenfolge der ersten Anmeldungen (Deck:Block): {}\n\
         {}",
        anmeldungen.len(),
        anmeldungen.iter().filter(|a| a.geteilt).count(),
        median_p95_max(&haltezeiten_us),
        zeige_werte(&fremd_je_deck),
        zeige_werte(&kopf_fertig),
        zeige_werte(&folge_fertig),
        zeige_werte(&abstand),
        reihenfolge.join(" "),
        je_deck
            .iter()
            .map(|z| format!("    {z}\n"))
            .collect::<String>()
    )
}

/// Der Bericht eines Laufs: Wartezeit und Stille je Deck, dazu die Auswertung der Spur.
fn bericht(lauf: &Lauf, szene: Szene, modus: VorabModus, faeden: usize) -> String {
    let wartezeiten: Vec<u64> = lauf.wartezeit.iter().flatten().copied().collect();
    let stillen: Vec<u64> = lauf.still.iter().flatten().copied().collect();
    let mit_stille = stillen.iter().filter(|&&s| s > 50).count();
    let (v, n) = (&lauf.vorher, &lauf.nachher);
    format!(
        "=== DIAGNOSE Deckstart · {} · Vorab {} · {faeden} Executor-Fäden · {} Decks · 120 ms ===\n\
         \x20 Wartezeit je Deck ab dem ersten Befehl (ms): {}\n\
         \x20 Wartezeit Median / p95 / größte: {} ms (angefangen: {} von {})\n\
         \x20 Stille nach dem Start je Deck (ms): {}\n\
         \x20 Stille Median / p95 / größte: {} ms; Decks mit mehr als 50 ms Stille: {mit_stille}; Inhaltsfehler: {:?}\n\
         \x20 Haushalt: Worker gestartet {}, erfolgreich {}, mit Fehler {}, Anfragen abgebrochen {}, überholt {}, Cachetreffer {}\n\
         {}",
        szene.name(),
        modus_name(modus),
        lauf.decks,
        zeige_werte(&lauf.wartezeit),
        median_p95_max(&wartezeiten),
        wartezeiten.len(),
        lauf.decks,
        zeige_werte(&lauf.still),
        median_p95_max(&stillen),
        lauf.inhalt_fehler,
        n.worker_gestartet - v.worker_gestartet,
        n.worker_erfolgreich - v.worker_erfolgreich,
        n.worker_fehler - v.worker_fehler,
        n.anfragen_abgebrochen - v.anfragen_abgebrochen,
        n.anfragen_ueberholt - v.anfragen_ueberholt,
        n.cachetreffer - v.cachetreffer,
        werte_spur_aus(lauf)
    )
}

/// Zwei Decks starten gleichzeitig kalt, 250 ms je Block, und keines setzt nach seinem Start wieder aus.
///
/// Die Wirkung des Vorab, am Deck gemessen: Jedes Deck startet 100 ms vor einer Blockgrenze (der Nachbarblock ist nicht kritisch),
/// beide teilen sich vier Blockplätze. Mit zwei Decks ist freie Kapazität da (zwei Köpfe, zwei Folgeblöcke, vier Plätze): Der
/// Folgeblock wird vorab angemeldet, ohne einem Kopf den Platz zu nehmen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn zwei_decks_mit_250_ms_setzen_nach_ihrem_start_nicht_wieder_aus() {
    const GRENZE_MS: u64 = 70;
    const VERSUCHE: usize = 5;
    let mut lauf = fahre_szene(Szene::Kalt, None, 2, 250).await;
    for _ in 1..VERSUCHE {
        if vorab_verzichtet(&lauf) == 0 {
            break;
        }
        lauf = fahre_szene(Szene::Kalt, None, 2, 250).await;
    }
    let still: Vec<Option<u64>> = lauf.still.clone();
    assert!(
        lauf.wartezeit.iter().all(Option::is_some),
        "nicht jedes Deck hat angefangen: {:?}",
        lauf.wartezeit
    );
    let schlimmste = still.iter().flatten().copied().max().unwrap_or(0);
    assert!(
        schlimmste <= GRENZE_MS,
        "nach ihrem Start standen die Decks {} ms still (Grenze {GRENZE_MS} ms): Der Folgeblock kam nach dem Kopf\n{}",
        zeige_werte(&still),
        werte_spur_aus(&lauf)
    );
    assert!(
        lauf.inhalt_fehler.is_empty(),
        "der Inhalt passt nicht zur Position: {:?}",
        lauf.inhalt_fehler
    );
}

/// Acht Decks starten zugleich kalt, 120 ms je Block, vier Plätze im Haushalt: Die acht Köpfe brauchen zwei
/// Runden (120 und 240 ms). Mit freier Kapazität ([`VorabModus::Frei`]) geht kein Folgeblock vor einen fremden
/// Kopf.
///
/// Der Lauf „mit“ stellt den Modus nicht und prüft die Vorgabe: `HADES_MUTANT=vorab_immer` macht die Probe
/// rot.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn acht_decks_mit_120_ms_warten_nicht_laenger_auf_ihren_start_als_ohne_vorab() {
    const TOLERANZ_MS: u64 = 80;
    const VERSUCHE: usize = 5;
    let ohne = fahre_szene(Szene::Kalt, Some(VorabModus::Aus), 8, 120).await;
    let mut mit = fahre_szene(Szene::Kalt, None, 8, 120).await;
    // Der Wiederholungsschutz der Zwei-Deck-Probe, hier mit der umgekehrten Voraussetzung: Mit der Vorgabe
    // verzichten alle acht Vorab (nach 10 ms laufen vier Köpfe, vier warten). Fragt ein Vorab unter Last, bevor die
    // Pumpen ihre Köpfe angemeldet haben, wird er angenommen und nimmt einem späteren Kopf den Platz — dann fehlt
    // die Voraussetzung der Probe.
    let mut versuche = 1usize;
    for _ in 1..VERSUCHE {
        if vorab_angenommen(&mit) == 0 {
            break;
        }
        versuche += 1;
        mit = fahre_szene(Szene::Kalt, None, 8, 120).await;
    }
    let spaeteste = |lauf: &Lauf| -> u64 {
        assert!(
            lauf.wartezeit.iter().all(Option::is_some),
            "nicht jedes Deck hat angefangen: {:?}",
            lauf.wartezeit
        );
        lauf.wartezeit.iter().flatten().copied().max().unwrap_or(0)
    };
    let (ohne_ms, mit_ms) = (spaeteste(&ohne), spaeteste(&mit));
    // Die Messwerte stehen im Bericht, auch wenn die Probe besteht (mit `--nocapture` sichtbar): Die Streuung über
    // viele Läufe liest man hier, nicht aus „grün“ (ein grüner Wanduhr-Test belegt keinen Determinismus).
    eprintln!(
        "acht Decks D120: Versuche {versuche}, späteste Wartezeit mit Vorab {mit_ms} ms, ohne {ohne_ms} ms, angenommene Vorab im letzten Lauf {}",
        vorab_angenommen(&mit)
    );
    assert!(
        mit_ms <= ohne_ms + TOLERANZ_MS,
        "mit Vorab wartet das späteste Deck {mit_ms} ms, ohne {ohne_ms} ms (Toleranz {TOLERANZ_MS} ms): Der Folgeblock \
         hat einem fremden Kopf den Platz genommen\nmit:  {}\nohne: {}",
        zeige_werte(&mit.wartezeit),
        zeige_werte(&ohne.wartezeit)
    );
    assert!(
        mit.inhalt_fehler.is_empty(),
        "der Inhalt passt nicht zur Position: {:?}",
        mit.inhalt_fehler
    );
}

/// Diagnose, kein Wächter: Wie stehen Kopf- und Folgeblock der Decks im Haushalt, wenn Decks zugleich kalt
/// starten oder springen. Der Test gibt die Auswertung aus und behauptet nichts.
///
/// Er läuft nur, wenn `HADES_PROBE_DIAGNOSE` gesetzt ist (gut zwei Minuten Wanduhr), sonst meldet er sich ab.
#[test]
fn diagnose_sechzehn_decks_anmeldereihenfolge_von_kopf_und_folgeblock() {
    if std::env::var_os("HADES_PROBE_DIAGNOSE").is_none() {
        eprintln!("Diagnose übersprungen: HADES_PROBE_DIAGNOSE ist nicht gesetzt");
        return;
    }
    let umfang: [(usize, &[usize]); 3] = [(16, &[4, 8]), (8, &[8]), (2, &[8])];
    for (decks, faeden_liste) in umfang {
        for &faeden in faeden_liste {
            for szene in [Szene::Kalt, Szene::Sprung] {
                for modus in [VorabModus::Immer, VorabModus::Aus, VorabModus::Frei] {
                    let laufzeit = tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(faeden)
                        .enable_all()
                        .build()
                        .expect("Laufzeit der Diagnose");
                    let lauf = laufzeit.block_on(fahre_szene(szene, Some(modus), decks, 120));
                    eprintln!("{}", bericht(&lauf, szene, modus, faeden));
                }
            }
        }
    }
    vorab_modus_zuruecksetzen();
}

// ---------------------------------------------------------------------------
// Schleife, Hotcue und Quellenwechsel
// ---------------------------------------------------------------------------

/// Eine Schleife über drei Blöcke läuft lückenlos und hält ihre Grenzen.
/// Von 19 000 Frames ab spielt das Deck in die Schleife (20 000 bis 90 000),
/// wickelt zweimal an der Naht — und der Kopf verlässt nie ihren Bereich, kein
/// Frame fehlt, der Inhalt stimmt an jeder Stelle.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eine_schleife_ueber_blockgrenzen_laeuft_lueckenlos_und_haelt_ihre_grenzen() {
    let pult = Pult::neu(2);
    let pfad = pult.wav(6 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;
    let (von, bis) = (20_000_u64, 90_000_u64);
    pult.seek(DeckId::A, (von - 1_000) as f64 / 48_000.0);
    pult.befehl(&format!(
        r#"{{"type":"setLoop","id":5,"deck":"a","vonS":{},"bisS":{}}}"#,
        von as f64 / 48_000.0,
        bis as f64 / 48_000.0
    ));
    pult.play(DeckId::A);
    let t = Instant::now();
    let erster = pult
        .warte_klang(DeckId::A, t, Duration::from_secs(3))
        .await
        .expect("das Deck hat nie angefangen");

    tokio::time::sleep(Duration::from_millis(3_400)).await;
    let takte = pult.takte_nach(DeckId::A, erster.ende);
    let luecke: u64 = takte.iter().map(|t| t.luecke).sum();
    assert_eq!(luecke, 0, "in der Schleife fehlen {luecke} Frames");
    let hoechste = takte.iter().map(|t| t.pos_vor).max().unwrap_or(0);
    let niedrigste = takte.iter().map(|t| t.pos_vor).min().unwrap_or(0);
    assert!(
        hoechste <= bis && niedrigste >= von - 1_500,
        "der Kopf verlässt die Schleife: {niedrigste} bis {hoechste}, erlaubt {von} bis {bis}"
    );
    let wickel = takte
        .windows(2)
        .filter(|p| p[1].pos_vor + 30_000 < p[0].pos_vor)
        .count();
    assert!(wickel >= 2, "nur {wickel} Umbrüche in 3,4 s");
    pult.pruefe_inhalt(DeckId::A, "in der Schleife");
}

/// Ein Hotcue auf eine kalte Stelle springt wie ein Seek.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ein_hotcue_auf_eine_kalte_stelle_springt_ohne_stille() {
    const D: u64 = 100;
    let pult = Pult::neu(2);
    let pfad = pult.wav(40 * BLOCK);
    pult.lade(DeckId::A, &pfad).await;
    pult.play(DeckId::A);
    tokio::time::sleep(Duration::from_millis(500)).await;
    setze_decode_verzoegerung(&pfad, D);
    assert!(pult.s.setze_hotcue(DeckId::A, 0, Some(20.0)));

    let ziel = 960_000_u64;
    let t = Instant::now();
    pult.befehl(r#"{"type":"jumpHotcue","id":6,"deck":"a","index":0}"#);
    assert!(
        pult.warte_bis(DeckId::A, Duration::from_secs(4), |t| t.pos_vor >= ziel)
            .await,
        "das Deck kam nie am Cue an"
    );
    let sprung = pult
        .takte_nach(DeckId::A, t)
        .into_iter()
        .find(|t| t.pos_vor >= ziel)
        .expect("eine Periode am Cue");
    let dauer = sprung.ende.duration_since(t);
    assert!(
        dauer <= Duration::from_millis(10 * D),
        "der Hotcue kam nach {dauer:?}: Das Deck hängt"
    );
    tokio::time::sleep(Duration::from_millis(800)).await;
    // Die Ordnung (der Zielbereich zuerst) und keine Stille bei vollem Fenster.
    if let Err(grund) = pult.pruefe_fensterordnung(DeckId::A, t, ziel / BLOCK) {
        panic!("{grund}");
    }
    let verstoesse = pult.luecken_trotz_daten(DeckId::A, t);
    assert!(
        verstoesse.is_empty(),
        "Stille trotz Daten: {verstoesse:?}\nZeitleiste ab dem Hotcue:\n{}",
        pult.zeitleiste(DeckId::A, t)
    );
    let cue_fenster = pult
        .fenster_nach(DeckId::A, t)
        .into_iter()
        .find(|(_, b)| b.contains(&(ziel / BLOCK)))
        .expect("das Fenster mit dem Cue");
    if cue_fenster.0.duration_since(t) <= Duration::from_millis(150) {
        assert_eq!(
            pult.luecke_nach(DeckId::A, t),
            0,
            "zwischen Hotcue und Ziel fehlen Frames, obwohl das Fenster mit dem Cue nach {:?} kam\n{}",
            cue_fenster.0.duration_since(t),
            pult.zeitleiste(DeckId::A, t)
        );
    }
    pult.pruefe_inhalt(DeckId::A, "nach dem Hotcue");
}

/// Eine andere Quelle während des Vorladens ersetzt die alte ganz. Das Deck
/// wartet auf einen langsamen Block der Quelle X; währenddessen kommt Y. Die
/// Pumpe von X endet (kein Block von X darf in Y landen), Y spielt ab dem
/// Anfang ohne Lücke, und der Inhalt ist der von Y.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eine_neue_quelle_waehrend_des_vorladens_ersetzt_die_alte_ganz() {
    let pult = Pult::neu(2);
    let x = pult.wav_nr(24 * BLOCK, 1);
    let y = pult.wav_nr(24 * BLOCK, 2);
    pult.lade(DeckId::A, &x).await;
    setze_decode_verzoegerung(&x, 400);
    pult.seek(DeckId::A, 10.0);
    pult.play(DeckId::A);
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        pult.bericht(DeckId::A).wartet_auf_quelle,
        "X wartet auf seinen Block"
    );

    pult.lade(DeckId::A, &y).await;
    // Der weiche Callback führt `DeckStreamLade` in seiner nächsten Periode aus.
    tokio::time::sleep(Duration::from_millis(60)).await;
    let b = pult.bericht(DeckId::A);
    assert_eq!(
        b.bereit_anzahl, 0,
        "die Wartezeiten beginnen mit der Quelle von vorn: {b:?}"
    );
    assert!(!b.wartet_auf_quelle, "Y wartet auf nichts: {b:?}");
    pult.play(DeckId::A);
    let t = Instant::now();
    let erster = pult
        .warte_klang(DeckId::A, t, Duration::from_secs(3))
        .await
        .expect("Y hat nie angefangen");
    assert_eq!(erster.pos_vor, 0, "Y beginnt am Anfang");
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(pult.luecke_nach(DeckId::A, erster.ende), 0, "Y hat Lücken");
    pult.pruefe_inhalt(DeckId::A, "nach dem Quellenwechsel");
}

/// Ein fremder Schreibgriff ist vor dem Laden offen: Das Laden wird abgelehnt.
/// Schliesst das andere Programm, laedt dieselbe Datei.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ein_fremder_schreibgriff_vor_dem_laden_lehnt_das_laden_ab() {
    let pult = Pult::neu(2);
    let x = pult.wav_nr(8 * BLOCK, 1);
    let fremd = std::fs::OpenOptions::new().write(true).open(&x).unwrap();

    let generation = pult.s.neue_deck_generation(DeckId::A);
    let beginn = Instant::now();
    let e = lade_track(
        &pult.s,
        1,
        DeckId::A,
        x.to_string_lossy().into_owned(),
        generation,
    )
    .await;
    let gewartet = beginn.elapsed();
    let Event::Error { code, message, .. } = &e else {
        panic!("das Laden haette abgelehnt werden muessen: {e:?}");
    };
    assert!(
        matches!(code, crate::server::protocol::ErrorCode::LadeFehler),
        "{e:?}"
    );
    assert_eq!(
        message,
        "Die Datei wird gerade von einem anderen Programm geschrieben. \
         Laden, wenn es fertig ist.",
        "der Satz fuer den Menschen, ohne Brokerpraefix"
    );
    assert!(
        gewartet >= Duration::from_millis(1_400),
        "dreimal 500 ms Wiederholung vor der Ablehnung, gewartet wurde nur {gewartet:?}"
    );

    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(pult.s.deck_pfad(DeckId::A), None);
    let tel = {
        let griff = pult.s.audio();
        Arc::clone(griff.as_ref().expect("Audiogriff").telemetrie())
    };
    assert_eq!(
        tel.decks[DeckId::A.index()].rate.load(Ordering::Relaxed),
        0,
        "das Deck hat keinen Track uebernommen"
    );

    // Schliesst das andere Programm, ist alles wie sonst.
    drop(fremd);
    pult.lade(DeckId::A, &x).await;
    assert!(pult.s.deck_pfad(DeckId::A).is_some());
}

/// Solange die Quelle geladen ist, schreibt niemand in sie — und danach wieder:
/// Das Deck haelt seine Datei mit `READ|DELETE`. Ein anderes Programm, das sie zum
/// Schreiben oeffnen will, bekommt einen Sharing-Fehler; lesen darf es. Laedt das
/// Deck eine andere Quelle, wird die Datei frei.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn die_geladene_datei_ist_gegen_fremdes_schreiben_gesperrt_und_danach_frei() {
    let pult = Pult::neu(2);
    let x = pult.wav_nr(8 * BLOCK, 1);
    let y = pult.wav_nr(8 * BLOCK, 2);
    pult.lade(DeckId::A, &x).await;

    let versuch = std::fs::OpenOptions::new().write(true).open(&x);
    assert_eq!(
        versuch
            .expect_err("Schreiben waehrend die Quelle geladen ist muss scheitern")
            .raw_os_error(),
        Some(32),
        "ERROR_SHARING_VIOLATION"
    );
    assert!(
        std::fs::read(&x).is_ok(),
        "lesen darf jedes andere Programm"
    );

    pult.lade(DeckId::A, &y).await;
    let beginn = Instant::now();
    loop {
        if std::fs::OpenOptions::new().write(true).open(&x).is_ok() {
            break;
        }
        assert!(
            beginn.elapsed() < Duration::from_secs(2),
            "die Datei der ersetzten Quelle blieb gesperrt"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Das Ersetzen per rename waehrend des Spielens ist erlaubt: Ein anderes Programm
/// ersetzt die geladene Datei durch eine gleich lange mit anderem Inhalt. Das Deck
/// liest die alte Fassung zu Ende — kalte Bloecke weit hinter dem Kopf, die erst
/// nach dem Ersetzen dekodiert werden, kommen aus dem Griff und nie aus der neuen
/// Datei: keine Luecke, und der gespielte Inhalt ist Frame fuer Frame der der alten
/// Datei (`abweichungen == 0`).
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn das_ersetzen_per_rename_waehrend_des_spielens_aendert_den_ton_nicht() {
    let pult = Pult::neu(2);
    let frames = 24 * BLOCK;
    let x = pult.wav_nr(frames, 1);
    pult.lade(DeckId::A, &x).await;

    let alt = std::fs::read(&x).unwrap();
    let ersatz = x.with_extension("neu");
    schreibe_wav_nr(&ersatz, frames, 2);
    std::fs::rename(&ersatz, &x).expect("das Ersetzen per rename muss erlaubt bleiben");
    assert_ne!(
        std::fs::read(&x).unwrap(),
        alt,
        "Vorbedingung: Der Pfad traegt jetzt die neue Datei"
    );

    // Ab fuenf Sekunden (Block 7): lauter kalte Bloecke, erst nach dem Ersetzen.
    pult.seek(DeckId::A, 5.0);
    pult.play(DeckId::A);
    let t = Instant::now();
    let erster = pult
        .warte_klang(DeckId::A, t, Duration::from_secs(3))
        .await
        .expect("das Deck hat nie angefangen");
    tokio::time::sleep(Duration::from_millis(2_200)).await;
    assert_eq!(
        pult.luecke_nach(DeckId::A, erster.ende),
        0,
        "keine Luecke ueber mehrere Blockgrenzen"
    );
    pult.pruefe_inhalt(DeckId::A, "nach dem Ersetzen per rename");
}

// ---------------------------------------------------------------------------
// Die Quellformate — eine Sonde
// ---------------------------------------------------------------------------

/// Sieht der residente Decoder diese Quelle überhaupt? Die Sonden trennen
/// „der Generator schreibt eine ungültige Datei" von „das Deck macht etwas
/// falsch", bevor eine Wartezeit an ihr gemessen wird.
fn sonde(format: Format, frames: u64) {
    let ordner = Testordner::neu(&format!(
        "deck-transport-sonde-{}",
        EINDEUTIG.fetch_add(1, Ordering::Relaxed)
    ));
    let pfad = ordner.join(format!("sonde.{}", format.endung()));
    format.schreibe(&pfad, frames);
    let referenz = crate::decode::lade(&pfad)
        .unwrap_or_else(|e| panic!("{format:?}: der residente Decoder lehnt die Datei ab: {e}"));
    assert!(
        referenz.frames() as u64 >= frames.saturating_sub(2_304),
        "{format:?}: {} Frames statt {frames}",
        referenz.frames()
    );
}

#[test]
fn sonde_flac() {
    sonde(Format::Flac, 100_000);
}

#[test]
fn sonde_adpcm() {
    sonde(Format::Adpcm, 100_000);
}

#[test]
fn sonde_mp3() {
    sonde(Format::Mp3Stille, 100_000);
}

#[test]
fn adpcm_kalte_fenster_und_bloecke_sind_resident_byte_und_samplegleich() {
    let o = Testordner::neu("adpcm-kalter-fenstervergleich");
    let pfad = o.join("blockquelle.wav");
    schreibe_adpcm(&pfad, 24 * BLOCK);
    let referenz = crate::decode::lade(&pfad).unwrap();
    let sicht = crate::analyze::Samples::aus(&referenz);
    for von in [1u64, 2040, 2041, 480_017] {
        let actual =
            crate::ressourcen::wellenfenster::samples_fenster(&pfad, von, 4096, &mut || false)
                .unwrap();
        assert_eq!(
            actual,
            sicht.fenster(von, 4096),
            "ADPCM-Detailwelle an Originalframe {von}"
        );
        let block =
            crate::ressourcen::pcm_stream::dekodiere_block(&pfad, von, &mut || false).unwrap();
        assert_eq!(
            block.frames(),
            crate::ressourcen::pcm_stream::PCM_BLOCK_FRAMES
        );
        assert_eq!(
            block.bytes(),
            crate::ressourcen::pcm_stream::PCM_BLOCK_BYTES_MAX
        );
        for i in 0..u64::from(block.frames()) {
            let erwartet = referenz.frame((von + i) as usize);
            assert_eq!(
                block.frame(von + i),
                Some(erwartet),
                "ADPCM-Fenster darf die Zeit nicht verschieben: {}",
                von + i
            );
        }
    }
    let mut pakete = 0;
    let abbruch = crate::ressourcen::pcm_stream::dekodiere_block(&pfad, 480_017, &mut || {
        pakete += 1;
        pakete > 8
    });
    assert!(
        matches!(
            abbruch,
            Err(crate::ressourcen::pcm_stream::Streamfehler::Abgebrochen)
        ),
        "sequentieller Rückfall bleibt kooperativ abbrechbar"
    );
}
