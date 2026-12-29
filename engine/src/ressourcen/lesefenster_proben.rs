//! Das Lesefenster des Decks am echten Deck.
//!
//! Was hier anders ist als in den Planproben von `pcm_stream.rs`: Dort wird gerechnet, welche
//! Blöcke gewünscht sind. Hier läuft das Deck — dasselbe `Deck`, das der Audio-Callback ruft, mit
//! seinem Lesekopf, seinen Sprüngen, seiner Schleife und seiner Bereitschaftsprüfung — gegen echte
//! Blöcke aus dem echten Broker, und gemessen wird, was es hört: ob der Sprung ausgeführt wird,
//! ob der Kopf nach dem Wrap weiterläuft, wie viele Frames ohne Quelle gezählt sind.

use std::io::Write;
use std::path::{Path, PathBuf};

use super::Jobklasse;
use super::broker::Laufzeitbroker;
use super::pcm_stream::{
    Framebereich, PCM_BLOCK_FRAMES, PcmQuelle, StreamVorhalt, Vorhalteplan, block_anfordern_mit,
};
use crate::deck::{Deck, DeckStreamQuelle};
use crate::testordner::Testordner;

const GERAET: f32 = 48_000.0;
const BLOCK: u64 = PCM_BLOCK_FRAMES as u64;
/// Acht Blöcke: genug für ein Ziel in Block 6 und einen Block 7 hinter einer Schleife `[0, 7·Block)`.
const BLOECKE: u64 = 8;
/// Die Periode des weichen Callbacks: 480 Frames (10 ms bei 48 kHz).
const PERIODE: usize = 480;

/// Schreibt eine kleine Mono-WAV (16 Bit) mit der Quellrate `rate`.
///
/// Der Inhalt ist ein Zahn mit der Periode 2000 — nicht stumm, damit eine Probe, die den Ton
/// mitliest, ihn auch sieht. Die Quellrate entscheidet, wie weit das Deck liest (Dehnung): 48 kHz
/// reicht durch, 96 kHz liest 120 Frames, 192 kHz und darüber 240.
fn wav(ordner: &Path, rate: u32) -> PathBuf {
    let frames = BLOECKE * BLOCK;
    let pfad = ordner.join(format!("lesefenster-{rate}.wav"));
    let daten_bytes = u32::try_from(frames * 2).expect("klein genug");
    let mut datei = std::fs::File::create(&pfad).expect("Test-WAV anlegen");
    datei.write_all(b"RIFF").unwrap();
    datei.write_all(&(36 + daten_bytes).to_le_bytes()).unwrap();
    datei.write_all(b"WAVEfmt ").unwrap();
    datei.write_all(&16u32.to_le_bytes()).unwrap();
    datei.write_all(&1u16.to_le_bytes()).unwrap();
    datei.write_all(&1u16.to_le_bytes()).unwrap();
    datei.write_all(&rate.to_le_bytes()).unwrap();
    datei.write_all(&(rate * 2).to_le_bytes()).unwrap();
    datei.write_all(&2u16.to_le_bytes()).unwrap();
    datei.write_all(&16u16.to_le_bytes()).unwrap();
    datei.write_all(b"data").unwrap();
    datei.write_all(&daten_bytes.to_le_bytes()).unwrap();
    let mut roh = Vec::with_capacity(frames as usize * 2);
    for frame in 0..frames {
        let sample = ((frame % 2_000) as i16 - 1_000) * 16;
        roh.extend_from_slice(&sample.to_le_bytes());
    }
    datei.write_all(&roh).unwrap();
    datei.sync_all().unwrap();
    pfad
}

/// Ein Deck, sein Vorhalt und ein Broker — und eine idealisierte Pumpe dazwischen.
struct Pult {
    broker: Laufzeitbroker,
    quelle: PcmQuelle,
    vorhalt: StreamVorhalt,
    deck: Deck,
    rate: u32,
    frames: u64,
    /// Die Position des Decks nach jeder Periode: daraus liest die Probe die Rücksprünge.
    spur: Vec<u64>,
}

impl Pult {
    async fn neu(datei: &Path) -> Self {
        let quelle = PcmQuelle::dateifassung(datei.to_path_buf())
            .await
            .expect("Streamquelle öffnen");
        let info = quelle.info();
        let frames = info.frames.expect("die Probe-WAV nennt ihre Länge");
        let vorhalt = StreamVorhalt::neu(0, info).expect("Streamvorhalt");
        let mut deck = Deck::neu(GERAET);
        // Erst ein leeres Fenster, wie das Deck vor der ersten Lieferung der Pumpe.
        let leer = DeckStreamQuelle::neu(1, info.abtastrate, frames, vorhalt.momentaufnahme());
        assert!(deck.lade_stream(Box::new(leer)).is_none());
        Self {
            broker: Laufzeitbroker::speicherschonend(),
            quelle,
            vorhalt,
            deck,
            rate: info.abtastrate,
            frames,
            spur: Vec::new(),
        }
    }

    /// Holt, was der Plan wünscht — wahlweise nur, was für „bereit“ am Kopf da sein muss
    /// (`StreamSteuerung::kritische`): der Zustand, in dem die Pumpe im Betrieb das Fenster
    /// zum ersten Mal veröffentlicht, der Rest folgt später.
    async fn erfuelle(&mut self, plan: Vorhalteplan, nur_kritische: bool) {
        let kritisch = self.vorhalt.steuerung_mut().kritische();
        for wunsch in plan.wuensche {
            if nur_kritische && !kritisch.contains(&wunsch.von_frame) {
                continue;
            }
            if !self.vorhalt.wunsch_gilt(wunsch) {
                continue;
            }
            let block = block_anfordern_mit(
                &self.broker,
                self.quelle.clone(),
                wunsch.von_frame,
                Jobklasse::Analyse,
                None,
            )
            .await
            .expect("PCM-Block dekodieren");
            assert!(
                self.vorhalt.block_uebernehmen(wunsch, block),
                "der Slot erwartet den Block noch"
            );
        }
    }

    /// Stellt das Fenster mit allem, was der Vorhalt jetzt hält, ins Deck.
    fn veroeffentliche(&mut self) {
        let fenster =
            DeckStreamQuelle::neu(1, self.rate, self.frames, self.vorhalt.momentaufnahme());
        let _alt = self.deck.aktualisiere_stream(Box::new(fenster));
    }

    /// Eine Runde der Pumpe, wie `server/deck_stream.rs::plane` sie fährt: Cursor aus der Position
    /// des Decks, Plan, Nachforderung fehlender Blöcke — alles sofort erfüllt, dann veröffentlicht.
    async fn pumpe(&mut self) {
        let cursor = self.deck.position();
        let plan = self.vorhalt.steuerung_mut().cursor_fortschreiben(cursor);
        self.vorhalt.plan_uebernehmen(&plan);
        let nachforderung = self.vorhalt.fehlende_neu_anfordern();
        self.erfuelle(plan, false).await;
        self.erfuelle(nachforderung, false).await;
        self.veroeffentliche();
    }

    /// Legt eine Schleife in Deck und Vorhalt (die Pumpe tut beides in `plane`).
    async fn schleife(&mut self, von: u64, bis: u64) {
        self.deck.setze_loop(von, bis);
        let plan = self
            .vorhalt
            .steuerung_mut()
            .setze_schleife(Some(Framebereich::neu(von, bis).expect("gültige Schleife")))
            .expect("Schleife liegt in der Datei");
        self.vorhalt.plan_uebernehmen(&plan);
        self.erfuelle(plan, false).await;
    }

    /// Lässt das Deck `frames` Ausgabeframes spielen — in Perioden zu 480, mit oder ohne Pumpe
    /// nach jeder.
    async fn laufe(&mut self, frames: usize, mit_pumpe: bool) {
        // Die Stelle vor dem ersten Frame gehoert in die Spur: Wrappt der Kopf schon in der ersten
        // Periode (bei 384 kHz kommen 3 840 Quellframes je Periode), stuende sonst kein Rueckgang
        // in ihr.
        if self.spur.is_empty() {
            self.spur.push(self.deck.position());
        }
        let mut offen = frames;
        while offen > 0 {
            let n = offen.min(PERIODE);
            for _ in 0..n {
                self.deck.naechster_frame();
            }
            offen -= n;
            self.spur.push(self.deck.position());
            if mit_pumpe {
                self.pumpe().await;
            }
        }
    }

    /// Wie oft der Kopf zurückgesprungen ist (der Wrap einer Schleife).
    fn ruecksprunge(&self) -> usize {
        self.spur.windows(2).filter(|w| w[1] < w[0]).count()
    }
}

/// Die Fälle der Fenstermatrix: Quellrate und Tempo, dazu die halbe Fensterbreite, die das Deck
/// dabei fährt (`Deck::berechne_skala`, `halb_gedehnt_stufe`). Rechnung im Kommentar, damit der
/// Leser prüfen kann, dass die Matrix die Grenzen trifft:
///
/// * 48 kHz, Tempo 1,0 — gleiche Rate: Durchreichen, das Fenster ist `pos − 1 ..= pos + 2`.
const FAELLE: [(u32, f64); 5] = [
    (48_000, 1.0),
    (48_000, 1.2),
    (96_000, 1.0),
    (192_000, 1.0),
    (384_000, 1.0),
];

const VERSAETZE: [u64; 14] = [
    0, 1, 2, 40, 63, 64, 100, 119, 120, 121, 238, 239, 240, 1_000,
];

/// Ein Sprung auf ein Ziel nahe an einer Blockgrenze wird ausgeführt, sobald die Planung
/// „bereit“ sagt — bei jeder Dehnung und jedem Abstand hinter dem Blockanfang.
///
/// *`kritisch_bereit()` heißt, dass das Deck springen kann.* Zählte die Planung nur den Block ab `pos
/// − 1` als nötig, wartete ein Deck, das 120 oder 240 Frames zurückliest, auf einen Block, den
/// niemand holt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ein_sprung_nahe_einer_blockgrenze_laeuft_sobald_die_planung_bereit_sagt() {
    let ordner = Testordner::neu("lesefenster-sprung");
    let mut abweichungen: Vec<String> = Vec::new();
    let mut gepruft = 0usize;
    for (rate, pitch) in FAELLE {
        let datei = wav(&ordner, rate);
        for versatz in VERSAETZE {
            gepruft += 1;
            let beschreibung =
                format!("Quelle {rate} Hz, Tempo {pitch}, Ziel Blockanfang + {versatz}");
            let mut p = Pult::neu(&datei).await;
            p.deck.setze_pitch(pitch);
            // Das Deck läuft in Block 0, sein Fenster hält die Blöcke 0 bis 4.
            let plan = p.vorhalt.steuerung_mut().cursor_fortschreiben(0);
            p.vorhalt.plan_uebernehmen(&plan);
            p.erfuelle(plan, false).await;
            p.veroeffentliche();
            p.deck.play();
            p.laufe(600, false).await;
            assert_eq!(
                p.deck.stream_unterlaeufe(),
                0,
                "{beschreibung}: schon der Anlauf hatte eine Lücke"
            );

            // Der Sprung in Block 6: nicht im alten Fenster, also meldet das Deck ihn an und wartet.
            let ziel = 6 * BLOCK + versatz;
            p.deck.suche(ziel);
            p.laufe(1, false).await;
            assert!(
                p.deck.sprung_wartet() >= 1,
                "{beschreibung}: Vorbedingung — der Sprung muss auf seinen Block warten"
            );

            // Die Pumpe plant auf das Ziel und liefert zuerst, was die Planung „kritisch“ nennt.
            let plan = p.vorhalt.steuerung_mut().springen(ziel);
            p.vorhalt.plan_uebernehmen(&plan);
            p.erfuelle(plan, true).await;
            assert!(
                p.vorhalt.kritisch_bereit(),
                "{beschreibung}: die kritischen Blöcke sind geholt, die Planung muss „bereit“ sagen"
            );
            p.veroeffentliche();
            p.laufe(1_000, false).await;

            let wartet = p.deck.sprung_wartet();
            let luecken = p.deck.stream_unterlaeufe();
            if wartet != 0 || luecken != 0 {
                abweichungen.push(format!(
                    "{beschreibung}: der Sprung wartet noch {wartet} Frames, {luecken} Frames ohne \
                     Quelle (Position {})",
                    p.deck.position()
                ));
            }
        }
    }
    assert!(
        abweichungen.is_empty(),
        "{} von {gepruft} Sprüngen liefen nicht, obwohl die Planung „bereit“ sagte:\n{}",
        abweichungen.len(),
        abweichungen.join("\n")
    );
}

/// Ein Start nahe an einer Blockgrenze klingt, sobald die Planung „bereit“ sagt — dieselbe
/// Aussage für `play()` auf einem ruhenden Deck statt eines Sprungs auf einem laufenden.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ein_start_nahe_einer_blockgrenze_klingt_sobald_die_planung_bereit_sagt() {
    let ordner = Testordner::neu("lesefenster-start");
    let mut abweichungen: Vec<String> = Vec::new();
    let mut gepruft = 0usize;
    for (rate, pitch) in FAELLE {
        let datei = wav(&ordner, rate);
        for versatz in VERSAETZE {
            gepruft += 1;
            let beschreibung =
                format!("Quelle {rate} Hz, Tempo {pitch}, Start bei Blockanfang + {versatz}");
            let mut p = Pult::neu(&datei).await;
            p.deck.setze_pitch(pitch);
            let ziel = 6 * BLOCK + versatz;
            // Ein ruhendes Deck springt sofort; die Pumpe plant auf den Kopf.
            p.deck.suche(ziel);
            let plan = p.vorhalt.steuerung_mut().springen(ziel);
            p.vorhalt.plan_uebernehmen(&plan);
            p.erfuelle(plan, true).await;
            assert!(
                p.vorhalt.kritisch_bereit(),
                "{beschreibung}: die kritischen Blöcke sind geholt, die Planung muss „bereit“ sagen"
            );
            p.veroeffentliche();
            p.deck.play();
            p.laufe(1_000, false).await;

            let luecken = p.deck.stream_unterlaeufe();
            let weg = p.deck.position().saturating_sub(ziel);
            if luecken != 0 || weg == 0 {
                abweichungen.push(format!(
                    "{beschreibung}: {luecken} Frames ohne Quelle, der Kopf ist {weg} Frames gelaufen"
                ));
            }
        }
    }
    assert!(
        abweichungen.is_empty(),
        "{} von {gepruft} Starts klangen nicht, obwohl die Planung „bereit“ sagte:\n{}",
        abweichungen.len(),
        abweichungen.join("\n")
    );
}

/// Der Kopf läuft über den Wrap einer Schleife, deren Anfang knapp hinter einer Blockgrenze
/// liegt. Das Fenster des Lesekopfs greift nach dem Wrap bis zu 239 Frames hinter `loop_in`
/// zurück, also in den Block davor. Fehlt er, steht der Kopf nach dem Wrap, und das Deck zählt
/// Frames ohne Quelle, bis es nach drei Sekunden anhält.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn der_kopf_laeuft_ueber_den_wrap_einer_schleife_mit_dem_anfang_knapp_hinter_einer_blockgrenze()
 {
    let ordner = Testordner::neu("lesefenster-wrap-hinten");
    let mut abweichungen: Vec<String> = Vec::new();
    let mut gepruft = 0usize;
    for (rate, pitch) in FAELLE {
        let datei = wav(&ordner, rate);
        for versatz in [10u64, 100, 238, 239, 240, 1_000] {
            gepruft += 1;
            let beschreibung =
                format!("Quelle {rate} Hz, Tempo {pitch}, loop_in = Block 1 + {versatz}");
            let von = BLOCK + versatz;
            let bis = 4 * BLOCK + 20_000;
            let mut p = Pult::neu(&datei).await;
            p.deck.setze_pitch(pitch);
            p.schleife(von, bis).await;
            // Der Kopf steht kurz vor dem Ende der Schleife …
            p.deck.suche(bis - 3_000);
            p.pumpe().await;
            p.deck.play();
            // … und läuft über den Wrap und ein Stück dahinter. Die Pumpe fährt mit.
            p.laufe(4_000, true).await;

            let luecken = p.deck.stream_unterlaeufe();
            let spruenge = p.ruecksprunge();
            if luecken != 0 || spruenge < 1 {
                abweichungen.push(format!(
                    "{beschreibung}: {luecken} Frames ohne Quelle, {spruenge} Wrap(s), Position {}",
                    p.deck.position()
                ));
            }
        }
    }
    assert!(
        abweichungen.is_empty(),
        "{} von {gepruft} Schleifen blieben nach dem Wrap stehen:\n{}",
        abweichungen.len(),
        abweichungen.join("\n")
    );
}

/// Der Kopf steht am letzten Frame einer Schleife, deren Ende knapp vor einer Blockgrenze
/// liegt oder genau auf ihr. Das Fenster greift bis `bis + 239`. Fehlt der Block
/// dahinter, wartet das Deck vor seinem ersten Frame ohne Ende.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn der_kopf_am_ende_einer_schleife_knapp_vor_einer_blockgrenze_klingt() {
    let ordner = Testordner::neu("lesefenster-wrap-vorn");
    let mut abweichungen: Vec<String> = Vec::new();
    let mut gepruft = 0usize;
    for (rate, pitch) in FAELLE {
        let datei = wav(&ordner, rate);
        // `ende_vor_grenze`: wie viele Frames vor Block 7 die Schleife endet (0 = genau auf ihr).
        for ende_vor_grenze in [0u64, 1, 119, 120, 239, 240, 1_000] {
            gepruft += 1;
            let beschreibung = format!(
                "Quelle {rate} Hz, Tempo {pitch}, Schleifenende {ende_vor_grenze} Frames vor Block 7"
            );
            let von = 0;
            let bis = 7 * BLOCK - ende_vor_grenze;
            let mut p = Pult::neu(&datei).await;
            p.deck.setze_pitch(pitch);
            p.schleife(von, bis).await;
            p.deck.suche(bis - 1);
            p.pumpe().await;
            p.deck.play();
            p.laufe(3_000, true).await;

            let luecken = p.deck.stream_unterlaeufe();
            let spruenge = p.ruecksprunge();
            if luecken != 0 || spruenge < 1 {
                abweichungen.push(format!(
                    "{beschreibung}: {luecken} Frames ohne Quelle, {spruenge} Wrap(s), Position {}",
                    p.deck.position()
                ));
            }
        }
    }
    assert!(
        abweichungen.is_empty(),
        "{} von {gepruft} Schleifen blieben am Ende stehen:\n{}",
        abweichungen.len(),
        abweichungen.join("\n")
    );
}

/// Der Start auf dem Anfang einer Schleife, der genau auf einer Blockgrenze liegt. Selbst beim
/// Durchreichen (gleiche Rate) verlangt „bereit“ ein Frame vor dem Zeiger (`pos − 1`); liegt der
/// Anfang bei `k · Block` mit `k ≥ 1`, ist das der letzte Frame des Blocks davor. Fehlt er, wartet
/// der Start drei Sekunden und hält dann an.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn der_start_am_anfang_einer_schleife_auf_einer_blockgrenze_klingt() {
    let ordner = Testordner::neu("lesefenster-wrap-anfang");
    let mut abweichungen: Vec<String> = Vec::new();
    let mut gepruft = 0usize;
    for (rate, pitch) in FAELLE {
        let datei = wav(&ordner, rate);
        gepruft += 1;
        let beschreibung = format!("Quelle {rate} Hz, Tempo {pitch}, Schleife ab Block 3");
        let mut p = Pult::neu(&datei).await;
        p.deck.setze_pitch(pitch);
        p.schleife(3 * BLOCK, 6 * BLOCK).await;
        p.deck.suche(3 * BLOCK);
        p.pumpe().await;
        p.deck.play();
        p.laufe(2_000, true).await;

        let luecken = p.deck.stream_unterlaeufe();
        let weg = p.deck.position().saturating_sub(3 * BLOCK);
        if luecken != 0 || weg == 0 {
            abweichungen.push(format!(
                "{beschreibung}: {luecken} Frames ohne Quelle, der Kopf ist {weg} Frames gelaufen"
            ));
        }
    }
    assert!(
        abweichungen.is_empty(),
        "{} von {gepruft} Starts auf dem Schleifenanfang klangen nicht:\n{}",
        abweichungen.len(),
        abweichungen.join("\n")
    );
}

/// Die Kontrolle des Melders: Ein linearer Lauf über mehrere Blockgrenzen, ohne Sprung und ohne
/// Schleife, hat bei jeder Dehnung keine Lücke. Ohne diese Probe bewiese eine rote Probe darüber
/// nur, dass der Aufbau irgendetwas zählt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ein_linearer_lauf_ueber_blockgrenzen_hat_bei_jeder_dehnung_keine_luecke() {
    let ordner = Testordner::neu("lesefenster-linear");
    for (rate, pitch) in FAELLE {
        let datei = wav(&ordner, rate);
        let mut p = Pult::neu(&datei).await;
        p.deck.setze_pitch(pitch);
        p.pumpe().await;
        p.deck.play();
        // So viele Ausgabeframes, dass der Kopf rund drei Blöcke weit kommt.
        let schritt = f64::from(rate) / f64::from(GERAET) * pitch;
        let frames = (3.0 * BLOCK as f64 / schritt) as usize;
        p.laufe(frames, true).await;
        assert!(
            p.deck.position() > 2 * BLOCK,
            "Quelle {rate} Hz, Tempo {pitch}: der Kopf ist nur bis {} gekommen",
            p.deck.position()
        );
        assert_eq!(
            p.deck.stream_unterlaeufe(),
            0,
            "Quelle {rate} Hz, Tempo {pitch}: ein linearer Lauf darf keine Lücke haben"
        );
    }
}
