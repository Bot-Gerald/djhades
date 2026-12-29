//! Codec-Randfälle: nicht blockgenaue Seeks, Anfang, Ende, Paketlücken.
//!
//! Nur Tests. Diese Datei baut nichts, was der Betrieb benutzt; sie
//! misst den Ladeweg, den es schon gibt. Deshalb steht sie unter
//! `#[cfg(test)]` und exportiert nichts.

use std::path::{Path, PathBuf};

use crate::decode::lade;
use crate::flac::FlacSchreiber;
use crate::ressourcen::Jobklasse;
use crate::ressourcen::broker::Laufzeitbroker;
use crate::ressourcen::pcm_stream::{
    PCM_BLOCK_FRAMES, PcmQuelle, block_anfordern_mit, decodearbeit, decodearbeit_beobachten,
};
use crate::testordner::Testordner;

const RATE: u32 = 48_000;
const KANAELE: u16 = 2;

/// So lang, dass drei volle Blöcke hineinpassen und der vierte angebrochen
/// bleibt: 3 × 32.768 + 1.234 = 99.538 Frames, 2,07 s bei 48 kHz.
///
/// Der Rest von 1.234 ist der eigentliche Punkt.
const FRAMES: usize = 3 * PCM_BLOCK_FRAMES as usize + 1_234;

/// Ein Muster, in dem jeder Frame seine eigene Position trägt.
///
/// Links eine langsame Sägezahnrampe, rechts ein Sinus mit einer Periode, die kein
/// Teiler der Blockgrösse ist (997 Frames, eine Primzahl). Beides mit Absicht: Eine
/// Rampe allein wiederholt sich nie, wäre aber für den FLAC-Prädiktor trivial; ein
/// Sinus allein ist periodisch, und ein Seek, der um genau eine Periode
/// danebenliegt, fiele nicht auf.
fn muster(frames: usize) -> Vec<f32> {
    let mut pcm = Vec::with_capacity(frames * KANAELE as usize);
    for n in 0..frames {
        let links = ((n % 65_536) as f32 / 65_536.0) * 1.6 - 0.8;
        let rechts = 0.7 * (std::f32::consts::TAU * (n % 997) as f32 / 997.0).sin();
        pcm.push(links);
        pcm.push(rechts);
    }
    pcm
}

/// Schreibt eine WAV mit 24 Bit — dieselbe Auflösung wie der FLAC-Export.
///
/// 24 und nicht 16: Sonst unterschieden sich die beiden Formate schon im
/// Quantisierungsraster, und ein Vergleich zwischen ihnen wäre eine Aussage
/// über die Bittiefe statt über den Seek. Jedes Format wird ohnehin gegen
/// seinen eigenen Volldecode gehalten; die gleiche Tiefe macht die beiden
/// Zahlen nur nebeneinander lesbar.
fn schreibe_wav(pfad: &Path, pcm: &[f32]) {
    use std::io::Write;
    let frames = pcm.len() / KANAELE as usize;
    let block_ausrichtung = u32::from(KANAELE) * 3;
    let daten_bytes = frames as u32 * block_ausrichtung;
    let mut datei = std::fs::File::create(pfad).unwrap();
    datei.write_all(b"RIFF").unwrap();
    datei.write_all(&(36 + daten_bytes).to_le_bytes()).unwrap();
    datei.write_all(b"WAVEfmt ").unwrap();
    datei.write_all(&16u32.to_le_bytes()).unwrap();
    datei.write_all(&1u16.to_le_bytes()).unwrap();
    datei.write_all(&KANAELE.to_le_bytes()).unwrap();
    datei.write_all(&RATE.to_le_bytes()).unwrap();
    datei
        .write_all(&(RATE * block_ausrichtung).to_le_bytes())
        .unwrap();
    datei
        .write_all(&(block_ausrichtung as u16).to_le_bytes())
        .unwrap();
    datei.write_all(&24u16.to_le_bytes()).unwrap();
    datei.write_all(b"data").unwrap();
    datei.write_all(&daten_bytes.to_le_bytes()).unwrap();
    for wert in pcm {
        let ganz =
            ((wert.clamp(-1.0, 1.0) * 8_388_608.0).round() as i32).clamp(-8_388_608, 8_388_607);
        let bytes = ganz.to_le_bytes();
        datei.write_all(&bytes[..3]).unwrap();
    }
    datei.sync_all().unwrap();
}

/// Schreibt eine FLAC über den Produktionsweg — denselben Schreiber, den der
/// Schnitt-Export ruft.
fn schreibe_flac(pfad: &Path, pcm: &[f32]) {
    let mut schreiber =
        FlacSchreiber::neu(pfad, KANAELE, RATE, pcm.len() as u64).expect("FLAC-Schreiber anlegen");
    schreiber.schreibe(pcm).expect("FLAC kodieren");
    schreiber.sichere().expect("FLAC abschliessen");
}

/// Die Positionen, an denen gesucht wird.
///
/// Sechs davon liegen nicht auf einer Blockgrenze, zwei liegen darauf.
/// Die zwei sind die Kontrolle: Fänden nur die schiefen Positionen einen
/// Fehler, läge er vielleicht an der Messung; fänden die geraden ihn auch,
/// wäre es kein Seek-Problem.
fn seekpositionen(gesamt: u64) -> Vec<u64> {
    let block = u64::from(PCM_BLOCK_FRAMES);
    vec![
        0,              // Anfang
        1,              // ein einziger Frame hinein
        12_345,         // irgendwo im ersten Block
        block - 1,      // ein Frame vor der Grenze
        block,          // genau auf der Grenze (Kontrolle)
        block + 4_711,  // knapp dahinter
        2 * block + 7,  // im dritten Block
        gesamt - 1_000, // so nah am Ende, dass das Fenster übersteht
    ]
}

/// Der Vergleich selbst: Volldecode gegen Streamweg, Frame für Frame.
///
/// Eine Schleife, die nie in ihren Rumpf kommt, besteht jeden Vergleich.
async fn vergleiche_seeks(pfad: &Path, format: &str) -> usize {
    let referenz = lade(pfad).unwrap_or_else(|e| panic!("{format}: Volldecode scheiterte: {e}"));
    let gesamt = referenz.frames() as u64;
    assert!(
        gesamt >= FRAMES as u64 - 2,
        "{format}: der Volldecode liefert {gesamt} statt rund {FRAMES} Frames"
    );

    let quelle = PcmQuelle::dateifassung_im_worker(pfad, &mut || false)
        .unwrap_or_else(|e| panic!("{format}: Quellenprobe scheiterte: {e}"));
    assert_eq!(
        quelle.info().frames,
        Some(gesamt),
        "{format}: Container und Volldecode nennen verschiedene Längen"
    );

    let broker = Laufzeitbroker::speicherschonend();
    let mut verglichen = 0usize;

    for von in seekpositionen(gesamt) {
        let block = block_anfordern_mit(&broker, quelle.clone(), von, Jobklasse::Analyse, None)
            .await
            .unwrap_or_else(|e| panic!("{format}: Block ab {von} kam nicht: {e:?}"));

        let erwartete_laenge = u64::from(PCM_BLOCK_FRAMES).min(gesamt - von);
        assert_eq!(
            u64::from(block.frames()),
            erwartete_laenge,
            "{format}: Fenster ab {von} hat {} statt {erwartete_laenge} Frames",
            block.frames()
        );

        // Der erste, ein paar mittlere und der letzte Frame des Fensters.
        // Nicht alle 32.768: Acht Positionen × acht Formate wären eine halbe
        // Million Vergleiche für dieselbe Aussage.
        let letzte = erwartete_laenge - 1;
        for versatz in [0, 1, 2, 3, 977, 4_096, letzte / 2, letzte] {
            if versatz > letzte {
                continue;
            }
            let frame = von + versatz;
            let (sl, sr) = block
                .frame(frame)
                .unwrap_or_else(|| panic!("{format}: Frame {frame} fehlt im Fenster ab {von}"));
            let (rl, rr) = referenz.frame(frame as usize);
            assert!(
                (sl - rl).abs() < 1e-6 && (sr - rr).abs() < 1e-6,
                "{format}: Frame {frame} (Fenster ab {von}) ist ({sl}, {sr}), \
                 der Volldecode sagt ({rl}, {rr})"
            );
            verglichen += 1;
        }

        // Vor dem Fenster darf nichts stehen. Ein Block, der auch frühere
        // Frames beantwortet, hätte den Seek verschlafen und läse ab null.
        if von > 0 {
            assert!(
                block.frame(von - 1).is_none(),
                "{format}: das Fenster ab {von} beantwortet den Frame davor"
            );
        }
        assert!(
            block.frame(von + erwartete_laenge).is_none(),
            "{format}: das Fenster ab {von} reicht über sein Ende hinaus"
        );
    }

    // Und die Länge steht danach noch genauso da wie davor — ein Seek darf
    // die Quelle nicht umdeuten.
    let danach = PcmQuelle::dateifassung_im_worker(pfad, &mut || false).unwrap();
    assert_eq!(
        danach.info(),
        quelle.info(),
        "{format}: die Quelleninfo hat sich über die Seeks verändert"
    );
    verglichen
}

/// WAV: acht Seeks, davon sechs nicht blockgenau — Frame für Frame gleich
/// wie der Volldecode.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wav_trifft_bei_nicht_blockgenauen_seeks_denselben_frame() {
    let ordner = Testordner::neu("codec-wav");
    let pfad = ordner.join("randfaelle.wav");
    schreibe_wav(&pfad, &muster(FRAMES));
    let verglichen = vergleiche_seeks(&pfad, "WAV").await;
    assert!(
        verglichen >= 60,
        "nur {verglichen} Frames verglichen — die Schleife hat kaum gemessen"
    );
}

/// FLAC dasselbe. Das Material schreibt die Engine selbst; ein Seek in einen
/// komprimierten Strom landet auf einer FLAC-Rahmengrenze und muss die Frames davor
/// selbst wegwerfen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn flac_trifft_bei_nicht_blockgenauen_seeks_denselben_frame() {
    let ordner = Testordner::neu("codec-flac");
    let pfad = ordner.join("randfaelle.flac");
    schreibe_flac(&pfad, &muster(FRAMES));
    let verglichen = vergleiche_seeks(&pfad, "FLAC").await;
    assert!(
        verglichen >= 60,
        "nur {verglichen} Frames verglichen — die Schleife hat kaum gemessen"
    );
}

/// Das Ende. Ein Fenster, das hinter dem letzten Frame beginnt, ist leer
/// — und zwar leer, nicht falsch: kein Panic, keine erfundenen Nullen, die
/// wie Stille am Trackende aussähen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hinter_dem_dateiende_kommt_ein_leeres_fenster_und_kein_absturz() {
    let ordner = Testordner::neu("codec-ende");
    let pfad = ordner.join("ende.flac");
    schreibe_flac(&pfad, &muster(FRAMES));

    let quelle = PcmQuelle::dateifassung_im_worker(&pfad, &mut || false).unwrap();
    let gesamt = quelle.info().frames.unwrap();
    let broker = Laufzeitbroker::speicherschonend();

    // Der letzte angebrochene Block: 1.234 Frames, nicht 32.768.
    let rest = gesamt % u64::from(PCM_BLOCK_FRAMES);
    assert_eq!(rest, 1_234, "die Testdatei endet mitten in einem Block");
    let letzter = gesamt - rest;
    let block = block_anfordern_mit(&broker, quelle.clone(), letzter, Jobklasse::Analyse, None)
        .await
        .unwrap();
    assert_eq!(u64::from(block.frames()), rest);
    assert!(block.frame(gesamt - 1).is_some(), "der letzte Frame ist da");
    assert!(
        block.frame(gesamt).is_none(),
        "und einer mehr gibt es nicht"
    );

    // Und dahinter: nichts.
    let dahinter = block_anfordern_mit(&broker, quelle, gesamt + 5, Jobklasse::Analyse, None)
        .await
        .expect("ein Fenster hinter dem Ende ist kein Fehler, sondern leer");
    assert_eq!(dahinter.frames(), 0);
    assert!(dahinter.frame(gesamt + 5).is_none());
}

/// Eine Paketlücke verschiebt die Zeit nicht.
///
/// Mitten in die FLAC-Daten werden 64 Bytes überschrieben. Was danach kommt, darf
/// auf zwei Arten enden — ein benannter [`Streamfehler`] oder ein Block mit einer
/// Lücke —, aber auf keinen Fall so: dass die Frames hinter der Lücke um die
/// Länge der Lücke nach vorn rutschen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ein_beschaedigtes_paket_verschiebt_die_zeit_nicht() {
    let ordner = Testordner::neu("codec-luecke");
    let pcm = muster(FRAMES);
    let heil = ordner.join("heil.flac");
    let kaputt = ordner.join("kaputt.flac");
    schreibe_flac(&heil, &pcm);

    // Dieselben Bytes, 64 davon überschrieben — etwa in der Mitte, also weit
    // hinter STREAMINFO und weit vor dem Dateiende.
    let mut bytes = std::fs::read(&heil).unwrap();
    let mitte = bytes.len() / 2;
    for (i, b) in bytes[mitte..mitte + 64].iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(37).wrapping_add(0xA5);
    }
    std::fs::write(&kaputt, &bytes).unwrap();

    let referenz = lade(&heil).expect("die heile Datei lädt");

    // Ist der Schaden überhaupt einer? Ohne diese Frage misst der Test womöglich
    // zweimal dieselbe heile Datei und bestünde immer.
    match lade(&kaputt) {
        Ok(k) => {
            let bis = referenz.frames().min(k.frames());
            let anders = (0..bis)
                .filter(|i| (referenz.frame(*i).0 - k.frame(*i).0).abs() > 1e-4)
                .count();
            assert!(
                anders > 0,
                "die 64 überschriebenen Bytes haben am Ton nichts geändert — \
                 dann misst dieser Test nichts"
            );
            // `fuelle_luecke` füllt die übersprungenen Pakete mit Stille in Paketlänge. Die
            // Zahl unten ist deshalb eine Zusicherung.
            eprintln!(
                "Schaden sichtbar: {anders} von {bis} Frames weichen ab; \
                 Volldecode heil {} / beschädigt {} Frames",
                referenz.frames(),
                k.frames()
            );
            assert_eq!(
                k.frames(),
                referenz.frames(),
                "die Lücke wird mit Stille in Paketlänge gefüllt - die Zeitachse \
                 des Volldecodes bleibt die der Wiedergabe"
            );
            // Und die Kontrolle zur Zusicherung: Die Abweichung liegt in
            // der Datei und nicht am Anfang. Wäre alles verschoben, wären auch
            // die ersten Frames anders.
            let vorn = (0..1_000)
                .filter(|i| (referenz.frame(*i).0 - k.frame(*i).0).abs() > 1e-4)
                .count();
            assert_eq!(vorn, 0, "vor der Lücke ist Frame für Frame dasselbe");
        }
        Err(e) => eprintln!(
            "beschädigte FLAC: der Volldecode weist sie benannt ab ({e}) — auch das ist \
             kein Absturz"
        ),
    }

    let broker = Laufzeitbroker::speicherschonend();

    // Kontrolle zuerst: Der heile Zwilling trifft.
    let q_heil = PcmQuelle::dateifassung_im_worker(&heil, &mut || false).unwrap();
    let letzter_block = 3 * u64::from(PCM_BLOCK_FRAMES);
    let gut = block_anfordern_mit(&broker, q_heil, letzter_block, Jobklasse::Analyse, None)
        .await
        .expect("der heile Block kommt");
    let (gl, gr) = gut.frame(letzter_block + 500).unwrap();
    let (rl, rr) = referenz.frame((letzter_block + 500) as usize);
    assert!(
        (gl - rl).abs() < 1e-6 && (gr - rr).abs() < 1e-6,
        "die Kontrolle trifft nicht — dann sagt der Rest dieses Tests nichts"
    );

    // Und jetzt die beschädigte Datei. Der Block ganz am Ende liegt hinter
    // der Lücke; wäre die Zeit verrutscht, stünde dort etwas anderes.
    let q_kaputt = match PcmQuelle::dateifassung_im_worker(&kaputt, &mut || false) {
        Ok(q) => q,
        Err(e) => {
            // Auch das ist ein gültiger Ausgang: ein benannter Fehler statt
            // eines Absturzes. Dann ist hier Schluss, und der Test sagt es.
            eprintln!("beschädigte FLAC schon bei der Quellenprobe abgewiesen: {e}");
            return;
        }
    };
    match block_anfordern_mit(&broker, q_kaputt, letzter_block, Jobklasse::Analyse, None).await {
        Ok(block) => {
            let (kl, kr) = block
                .frame(letzter_block + 500)
                .expect("das Fenster beantwortet seinen eigenen Frame");
            assert!(
                (kl - rl).abs() < 1e-3 && (kr - rr).abs() < 1e-3,
                "hinter der Lücke steht ({kl}, {kr}) statt ({rl}, {rr}) — die Zeit ist \
                 verrutscht"
            );
        }
        Err(e) => {
            eprintln!("beschädigte FLAC: benannter Fehler statt Absturz: {e:?}");
        }
    }
}

/// Wo eigenes Testmaterial liegt, wenn es welches gibt.
fn testdateien(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../proben/testdateien")
        .join(name)
}

/// Dieselbe Messung für ein Format, das die Engine nicht schreiben kann. Der
/// Vorlauf stellt den Filterspeicher wieder her: Auch verlustbehaftete Codecs
/// müssen nach dem Sprung ihren eigenen Volldecode bitgleich treffen.
async fn vergleiche_verlustbehaftet(pfad: &Path, format: &str) {
    let referenz = lade(pfad).unwrap_or_else(|e| panic!("{format}: Volldecode scheiterte: {e}"));
    let gesamt = referenz.frames() as u64;
    assert!(
        gesamt > u64::from(PCM_BLOCK_FRAMES) * 3,
        "{format}: zu kurz"
    );
    let quelle = PcmQuelle::dateifassung_im_worker(pfad, &mut || false).unwrap();
    let broker = Laufzeitbroker::speicherschonend();
    let block_frames = u64::from(PCM_BLOCK_FRAMES);
    let positionen = [
        0,
        1,
        1_023,
        1_024,
        1_025,
        1_151,
        1_152,
        1_153,
        12_345,
        block_frames - 1,
        block_frames,
        block_frames + 1,
        block_frames + 4_711,
        2 * block_frames - 1,
        2 * block_frames,
        2 * block_frames + 7,
        gesamt / 3 + 13,
        2 * (gesamt / 3) + 29,
        gesamt - 1_000,
        gesamt - 1,
        gesamt,
        gesamt + 1,
    ];
    let mut verglichen = 0u64;
    for von in positionen {
        let block = block_anfordern_mit(&broker, quelle.clone(), von, Jobklasse::Analyse, None)
            .await
            .unwrap_or_else(|e| panic!("{format}: Block ab {von} kam nicht: {e:?}"));
        let erwartet = block_frames.min(gesamt.saturating_sub(von));
        assert_eq!(u64::from(block.frames()), erwartet, "{format}: ab {von}");
        assert_eq!(
            block.von_frame(),
            von,
            "der Vorlauf gehört nicht zum Fenster"
        );
        assert!(block.bytes() <= block_frames * 2 * 4);
        if von > 0 {
            assert!(block.frame(von - 1).is_none());
        }
        assert!(block.frame(von + erwartet).is_none());
        for versatz in 0..erwartet {
            let frame = von + versatz;
            let (sl, sr) = block.frame(frame).unwrap();
            let (rl, rr) = referenz.frame(frame as usize);
            assert_eq!(
                (sl.to_bits(), sr.to_bits()),
                (rl.to_bits(), rr.to_bits()),
                "{format}: Frame {frame} ab {von} ist ({sl}, {sr}), erwartet ({rl}, {rr})"
            );
            verglichen += 1;
        }
    }
    assert!(
        verglichen >= 16 * block_frames,
        "{format}: nur {verglichen} Frames"
    );
    eprintln!(
        "{format}: {} Fenster, {verglichen} Stereo-Frames bitgleich",
        positionen.len()
    );
}

/// Fehlendes, unversioniertes Material ist im normalen Quellklon erlaubt.
fn verlustbehaftetes_material(name: &str) -> Option<PathBuf> {
    let pfad = testdateien(name);
    if pfad.try_exists().expect("Codec-Testmaterial prüfen") {
        Some(pfad)
    } else {
        assert!(
            std::env::var_os("HADES_CODEC_MATERIAL_PFLICHT").as_deref()
                != Some(std::ffi::OsStr::new("1")),
            "Codec-Probe braucht {}",
            pfad.display()
        );
        eprintln!(
            "übersprungen: Codec-Testmaterial fehlt unter {}",
            pfad.display()
        );
        None
    }
}

/// MP3: synthetischer Ersatz, 60 s, 320 kbit/s CBR, 44,1 kHz Stereo.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mp3_trifft_bei_nicht_blockgenauen_seeks_denselben_frame() {
    let Some(pfad) = verlustbehaftetes_material("codec_60s_320.mp3") else {
        return;
    };
    vergleiche_verlustbehaftet(&pfad, "MP3").await;
}

/// AAC: synthetischer Ersatz, 60 s, 256 kbit/s AAC-LC in MP4, 44,1 kHz Stereo.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn aac_trifft_bei_nicht_blockgenauen_seeks_denselben_frame() {
    let Some(pfad) = verlustbehaftetes_material("codec_60s_256.m4a") else {
        return;
    };
    vergleiche_verlustbehaftet(&pfad, "AAC").await;
}

/// Eine eigene Kopie des Materials unter eigenem Namen: Die Zählung der Decodierarbeit
/// (`pcm_stream::decodearbeit`) geht je Dateiname, und andere Proben lesen dieselbe Datei parallel.
fn eigene_kopie(pfad: &Path, ordner: &Testordner, name: &str) -> PathBuf {
    let kopie = ordner.join(name);
    std::fs::copy(pfad, &kopie).expect("Codecmaterial kopieren");
    kopie
}

/// Ein Deck liest einen Titel von vorn bis hinten: warm, linear und bitgleich.
///
/// Die Quellenkopie hat warme Decoder wie die eines Decks ([`PcmQuelle::mit_anker`]). Jeder Block
/// wird über den Broker angefordert, der Reihe nach, und Frame für Frame bitgleich gegen den
/// residenten Volldecode gehalten.
async fn fortlaufend_warm(pfad: &Path, format: &str, frames_je_paket: u64) {
    let ordner = Testordner::neu(&format!("codec-warm-{format}"));
    let endung = pfad.extension().and_then(|e| e.to_str()).unwrap_or("bin");
    let pfad = eigene_kopie(pfad, &ordner, &format!("fortlaufend.{endung}"));
    let referenz = lade(&pfad).unwrap_or_else(|e| panic!("{format}: Volldecode scheiterte: {e}"));
    let gesamt = referenz.frames() as u64;
    let block_frames = u64::from(PCM_BLOCK_FRAMES);
    let bloecke = gesamt.div_ceil(block_frames);
    let quelle = PcmQuelle::dateifassung_im_worker(&pfad, &mut || false)
        .unwrap()
        .mit_warmen_decodern();
    let broker = Laufzeitbroker::speicherschonend();
    decodearbeit_beobachten(&pfad);
    let mut verglichen = 0u64;
    for k in 0..bloecke {
        let von = k * block_frames;
        let block = block_anfordern_mit(&broker, quelle.clone(), von, Jobklasse::Analyse, None)
            .await
            .unwrap_or_else(|e| panic!("{format}: Block {k} kam nicht: {e:?}"));
        assert_eq!(
            u64::from(block.frames()),
            block_frames.min(gesamt - von),
            "{format}: Block {k}"
        );
        for frame in von..von + u64::from(block.frames()) {
            let (sl, sr) = block.frame(frame).unwrap();
            let (rl, rr) = referenz.frame(frame as usize);
            assert_eq!(
                (sl.to_bits(), sr.to_bits()),
                (rl.to_bits(), rr.to_bits()),
                "{format}: Frame {frame} in Block {k} ist ({sl}, {sr}), erwartet ({rl}, {rr})"
            );
            verglichen += 1;
        }
    }
    assert_eq!(verglichen, gesamt, "{format}: jeder Frame verglichen");
    let arbeit = decodearbeit(&pfad);
    assert_eq!(
        (arbeit.oeffnungen, arbeit.warm),
        (1, bloecke - 1),
        "{format}: nur der erste Block öffnet: {arbeit:?}"
    );
    let pakete_der_datei = gesamt.div_ceil(frames_je_paket);
    assert!(
        arbeit.pakete <= pakete_der_datei + 2 * bloecke + 8,
        "{format}: {} Pakete dekodiert, die Datei hat rund {pakete_der_datei} - nicht linear",
        arbeit.pakete
    );
    eprintln!(
        "{format}: {bloecke} Blöcke fortlaufend, {verglichen} Stereo-Frames bitgleich, {} Pakete \
         dekodiert (Datei rund {pakete_der_datei}), {} Öffnung",
        arbeit.pakete, arbeit.oeffnungen
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn aac_fortlaufend_dekodiert_warm_linear_und_bitgleich() {
    let Some(pfad) = verlustbehaftetes_material("codec_60s_256.m4a") else {
        return;
    };
    fortlaufend_warm(&pfad, "AAC", 1_024).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mp3_fortlaufend_dekodiert_warm_linear_und_bitgleich() {
    let Some(pfad) = verlustbehaftetes_material("codec_60s_320.mp3") else {
        return;
    };
    fortlaufend_warm(&pfad, "MP3", 1_152).await;
}

/// Ein Sprung nach vorn liest bei AAC nur die Strecke, nicht den Weg vom Anfang. Block 0, dann
/// Block 40: Der warme Decoder hinter Block 0 dekodiert bis Block 40 weiter.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn aac_sprung_nach_vorn_dekodiert_nur_die_strecke() {
    let Some(material) = verlustbehaftetes_material("codec_60s_256.m4a") else {
        return;
    };
    let ordner = Testordner::neu("codec-warm-sprung");
    let pfad = eigene_kopie(&material, &ordner, "sprung.m4a");
    let referenz = lade(&pfad).unwrap();
    let block_frames = u64::from(PCM_BLOCK_FRAMES);
    let ziel = 40 * block_frames;
    assert!(
        referenz.frames() as u64 > ziel + block_frames,
        "Material zu kurz"
    );
    let quelle = PcmQuelle::dateifassung_im_worker(&pfad, &mut || false)
        .unwrap()
        .mit_warmen_decodern();
    let broker = Laufzeitbroker::speicherschonend();
    decodearbeit_beobachten(&pfad);
    block_anfordern_mit(&broker, quelle.clone(), 0, Jobklasse::Analyse, None)
        .await
        .unwrap();
    let block = block_anfordern_mit(&broker, quelle, ziel, Jobklasse::Analyse, None)
        .await
        .unwrap();
    for frame in ziel..ziel + block_frames {
        let (sl, sr) = block.frame(frame).unwrap();
        let (rl, rr) = referenz.frame(frame as usize);
        assert_eq!(
            (sl.to_bits(), sr.to_bits()),
            (rl.to_bits(), rr.to_bits()),
            "Frame {frame}"
        );
    }
    let arbeit = decodearbeit(&pfad);
    assert_eq!((arbeit.oeffnungen, arbeit.warm), (1, 1), "{arbeit:?}");
    let pakete_bis_ziel = (ziel + block_frames).div_ceil(1_024);
    assert!(
        arbeit.pakete <= pakete_bis_ziel + 16,
        "{} Pakete für den Sprung, rund {pakete_bis_ziel} reichen",
        arbeit.pakete
    );
}

/// Messung (manuell): der letzte Block eines langen AAC-Titels, kalt gegen warm.
/// `HADES_PRUEF_LANGES_M4A` nennt die Datei (nicht im Repository); ohne sie meldet die Probe,
/// dass sie nichts gemessen hat. Gemessen wird im Bau, in dem sie läuft — der Debug-Bau ist die
/// obere Schranke des Release-Baus.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Messung von Hand: HADES_PRUEF_LANGES_M4A nennt einen AAC-Titel von mindestens 7 Minuten"]
async fn messung_letzter_block_eines_langen_aac_titels_kalt_gegen_warm() {
    let Some(material) = std::env::var_os("HADES_PRUEF_LANGES_M4A").map(PathBuf::from) else {
        eprintln!("nicht gemessen: HADES_PRUEF_LANGES_M4A fehlt");
        return;
    };
    let ordner = Testordner::neu("codec-warm-messung");
    let pfad = eigene_kopie(&material, &ordner, "lang.m4a");
    let quelle = PcmQuelle::dateifassung_im_worker(&pfad, &mut || false).unwrap();
    let gesamt = quelle.info().frames.expect("Länge");
    let rate = f64::from(quelle.info().abtastrate);
    assert!(gesamt as f64 / rate >= 7.0 * 60.0, "kürzer als 7 Minuten");
    let block_frames = u64::from(PCM_BLOCK_FRAMES);
    let bloecke = gesamt.div_ceil(block_frames);
    let letzter = (bloecke - 1) * block_frames;
    let broker = Laufzeitbroker::speicherschonend();

    // Kalt: der letzte Block allein, ohne warme Decoder — der Weg vom Dateianfang.
    let start = std::time::Instant::now();
    let kalt = block_anfordern_mit(&broker, quelle.clone(), letzter, Jobklasse::Analyse, None)
        .await
        .unwrap();
    let kalt_dauer = start.elapsed();

    // Warm: von vorn bis hinten, gemessen wird der letzte Block.
    let warme = quelle.mit_warmen_decodern();
    let neu = Laufzeitbroker::speicherschonend();
    let mut warm_dauer = std::time::Duration::ZERO;
    let mut groesste = std::time::Duration::ZERO;
    for k in 0..bloecke {
        let start = std::time::Instant::now();
        let block = block_anfordern_mit(
            &neu,
            warme.clone(),
            k * block_frames,
            Jobklasse::Analyse,
            None,
        )
        .await
        .unwrap();
        let dauer = start.elapsed();
        groesste = groesste.max(dauer);
        if k == bloecke - 1 {
            warm_dauer = dauer;
            for frame in letzter..letzter + u64::from(block.frames()) {
                assert_eq!(
                    block.frame(frame).map(|(l, r)| (l.to_bits(), r.to_bits())),
                    kalt.frame(frame).map(|(l, r)| (l.to_bits(), r.to_bits())),
                    "Frame {frame}"
                );
            }
        }
    }
    let spielzeit_ms = block_frames as f64 / rate * 1000.0;
    eprintln!(
        "AAC {:.1} min, {bloecke} Blöcke: letzter Block kalt {:.1} ms, warm {:.1} ms; langsamster \
         warmer Block {:.1} ms; ein Block spielt {spielzeit_ms:.0} ms",
        gesamt as f64 / rate / 60.0,
        kalt_dauer.as_secs_f64() * 1000.0,
        warm_dauer.as_secs_f64() * 1000.0,
        groesste.as_secs_f64() * 1000.0
    );
    assert!(warm_dauer < kalt_dauer, "warm ist nicht schneller als kalt");
}
