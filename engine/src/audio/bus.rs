//! Die Brücke vom Master-Callback zu einem zweiten Ausgang.
//!
//! Beide Enden laufen im Echtzeit-Thread — das eine im Callback des Ausgabegeräts,
//! das andere im Callback des Bus-Geräts.
//!
//! Warum es diese Brücke gibt. Zwei Geräte haben zwei Uhren. Der Master rechnet
//! den Busblock ohnehin schon (im selben Frame, im selben
//! `Mixer::rendere_mit_bussen_ereignissen`) — er muss ihn nur hinüberreichen, ohne zu
//! warten.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use rtrb::{Consumer, Producer, RingBuffer};

/// Wie viel der Ring fasst, in Sekunden.
///
/// Grosszügig: Der Ring kostet bei 48 kHz Stereo 96 KB, und ein zu kleiner
/// wäre bei jedem Lastspitzchen voll. Gefüllt wird er trotzdem nie über
/// [`ZIEL_MS`] hinaus — der Leser wirft zurück.
const KAPAZITAET_S: f32 = 0.25;

/// Wie viele Millisekunden im Ring stehen sollen, bevor der zweite Stream
/// zu spielen beginnt — bei Leserblöcken bis 10 ms.
///
/// Zwei Perioden zu 10 ms. Weniger wäre ein Unterlauf bei jedem Jitter, mehr wäre
/// hörbarer Versatz zum Master — und der Kopfhörer soll zum Lautsprecher passen.
const ZIEL_MS: f32 = 20.0;

/// Wie weit der Boden der Reserve über seinem Ziel stehen darf, bevor ein Frame
/// abgetragen wird, in Millisekunden.
///
/// Das Band zwischen Reserve-Ziel und Ziel plus Hysterese ist die Totzone des
/// Reglers: Darin geschieht nichts. Ohne sie schwänge der Regler um das Ziel
/// und zöge abwechselnd einen Frame ab und gäbe einen zu.
const HYSTERESE_MS: u32 = 5;

/// Wie lang das Fenster ist, über das der Boden der Reserve gesucht wird, in
/// Millisekunden.
///
/// Der Momentanwert taugt nicht als Driftmass: Zwischen zwei Leseblöcken
/// schreibt der Master genau einen Block, also schwankt der Vorrat auch bei
/// perfekt gleichen Uhren um eine ganze Blockgrösse. Jede Schwelle innerhalb
/// dieses Bandes schlüge im Takt des Jitters an und nicht bei Drift.
const FENSTER_MS: u32 = 2560;

/// Mindestabstand zweier Ausgleichsframes, in Millisekunden.
///
/// Ein Frame je 80 ms sind 12,5 Frames je Sekunde, bei 48 kHz eine
/// Ausgleichsleistung von 260 ppm.
const AUSGLEICH_TAKT_MS: u32 = 80;

/// Ab welchem Alter das laufende Fenster schon gilt, solange noch keins fertig
/// ist, in Millisekunden.
///
/// Ohne das ginge nach dem Anlaufen 2,56 s lang nichts.
const FRUEHFENSTER_MS: u32 = 500;

/// Wie lang ein zweiter Stream nach seinem Anlauf einschwingt, in Millisekunden
/// gespielter Gerätezeit.
const EINSCHWINGEN_MS: u32 = 500;

/// Die Zeitmasse des Reglers in Frames, einmal aus den Millisekunden oben
/// gerechnet. Im Callback wird nur noch verglichen.
#[derive(Debug, Clone, Copy)]
struct Regelmass {
    hysterese: usize,
    fenster: usize,
    takt: usize,
    frueh: usize,
    einschwingen: usize,
}

impl Regelmass {
    /// Rechnet für die Abtastrate des Geräts. Ganzzahlig, damit 48 000 Hz genau 240,
    /// 122 880, 3840 und 24 000 Frames ergeben.
    fn fuer_rate(abtastrate: u32) -> Self {
        let frames =
            |ms: u32| -> usize { ((u64::from(abtastrate) * u64::from(ms)) / 1000).max(1) as usize };
        Self {
            hysterese: frames(HYSTERESE_MS),
            fenster: frames(FENSTER_MS),
            takt: frames(AUSGLEICH_TAKT_MS),
            frueh: frames(FRUEHFENSTER_MS),
            einschwingen: frames(EINSCHWINGEN_MS),
        }
    }
}

/// Das Wort für „gemeinsamer Stream" beim Cue: Kanal 3 und 4.
///
/// Es steht hier und nicht an der Leitungsstelle, weil `BusWeg::name` es
/// braucht und weil zwei Stellen mit demselben Wort auseinanderlaufen.
pub const CUE_KANALPAAR: &str = "kanal34";

/// Dasselbe für den Booth: Kanal 5 und 6.
///
/// Eine Stufe weiter, nicht dasselbe Paar: Ein Kanalpaar hat einen Namen.
/// Der Booth rutscht nicht auf 3/4, nur weil gerade kein Cue läuft — sonst
/// wechselte die Bedeutung derselben zwei Buchsen mit dem Zustand einer
/// anderen Einstellung, und wer im Set den Cue abschaltet, hätte plötzlich
/// den Monitor auf dem Kopfhörerausgang.
pub const BOOTH_KANALPAAR: &str = "kanal56";

/// Der erste Kanal (0-basiert) des Cue-Paares im gemeinsamen Stream.
pub const CUE_ERSTER_KANAL: usize = 2;

/// Der erste Kanal (0-basiert) des Booth-Paares im gemeinsamen Stream.
pub const BOOTH_ERSTER_KANAL: usize = 4;

#[derive(Debug, Default)]
pub struct BusStand {
    /// Lebenszeichen nur des separaten Bus-Callbacks.
    pub herzschlag: AtomicU64,
    pub block_frames: AtomicU32,
    pub block_min_frames: AtomicU32,
    pub block_max_frames: AtomicU32,
    pub format_bestaetigt: AtomicBool,
    pub neuaufbau_noetig: AtomicBool,
    /// Dieser Strom ist verloren und kommt nur mit einem Neuaufbau wieder. Anlage, Aufnahme und Studio laufen
    /// unterdessen weiter.
    pub ausgefallen: AtomicBool,
    pub unterlauf: AtomicU64,
    pub ueberlauf: AtomicU64,
    /// Frames, die die Brücke ausgeglichen hat, um das Ziel zu halten — je einer,
    /// verworfen oder wiederholt.
    ///
    /// Kein Fehlerzähler, sondern eine Rate.
    pub ausgleich: AtomicU64,
    /// Gemessene Ausgabelatenz des Bus-Geräts in Mikrosekunden.
    ///
    /// Die volle Latenz ist diese Zahl plus das Vorfüllziel; gerechnet wird sie im
    /// Steuer-Pfad, nicht hier.
    pub latenz_us: AtomicU32,
    /// Der letzte Fehlercode dieses Streams (`telemetrie::fehlercode`).
    ///
    /// Ein eigenes Feld und nicht die Telemetrie des Masters: Sonst sähe ein Xrun am
    /// Kopfhörer wie einer an der Anlage aus, und der Wachhund meldete das Falsche.
    pub letzter_fehler: AtomicU32,
    /// Ob cpal für den Audio-Thread dieses Bus-Streams die Echtzeitpriorität
    /// verweigert hat.
    pub echtzeit_verweigert: AtomicBool,
    /// Der Teil von `ueberlauf`, den die Notbremse des Lesers verworfen hat. Den Rest
    /// (`ueberlauf − notbremse`) hat der Sender verworfen, weil der Ring voll war.
    pub notbremse: AtomicU64,
    /// Wächst die Zahl nach dem Anlauf weiter, ist das Bus-Gerät nie angelaufen.
    pub einschwingen: AtomicU64,
    /// Ob der Leser eingeschwungen ist. Der Sender liest es, um seinen
    /// Verwurf dem richtigen Zähler zuzuschreiben.
    pub eingeschwungen: AtomicBool,
    /// Wie viele Frames der Sender höchstens in einem Stück geschrieben hat —
    /// die Blockgrösse des Masters. Der Leser braucht sie am Ende des
    /// Einschwingens: Ein Rückstau ist erst, was über einem Senderblock liegt.
    pub sender_block: AtomicU32,
    /// Ein Aufruf im Takt liegt bei der Blockdauer (10 ms bei 480 Frames); was weit
    /// darüber liegt, ist ein Aussetzer des Geräts und erklärt einen Rückstau im Ring.
    pub luecke_max_us: AtomicU32,
    /// Dieselbe Lücke, aber nur im Betrieb — ab dem Ende des Einschwingens.
    ///
    /// `luecke_max_us` trägt auch den Anlauf: Ein kaltes Gerät ruft seinen
    /// zweiten Block erst eine Lücke nach dem ersten, und dieser eine Wert
    /// überdeckte jeden späteren Aussetzer. Ob das Gerät im Betrieb
    /// ausgesetzt hat, sagt erst diese Zahl; 0 heisst: noch nicht
    /// eingeschwungen oder keine Lücke gemessen.
    pub luecke_max_betrieb_us: AtomicU32,
}

impl BusStand {
    /// Meldet die Lücke vor einem Aufruf des Bus-Geräts in Mikrosekunden: immer in
    /// `luecke_max_us`, im Betrieb — der Leser ist eingeschwungen — auch in
    /// `luecke_max_betrieb_us`. Läuft im Callback des Bus-Geräts: ein Atomic-Load, ein
    /// oder zwei `fetch_max`, nichts sonst. Die Lücke vor dem Aufruf, in dem das
    /// Einschwingen endet, zählt noch zum Anlauf; die danach gehört dem Betrieb.
    #[inline]
    pub fn melde_luecke(&self, mikrosekunden: u32) {
        self.luecke_max_us
            .fetch_max(mikrosekunden, Ordering::Relaxed);
        if self.eingeschwungen.load(Ordering::Relaxed) {
            self.luecke_max_betrieb_us
                .fetch_max(mikrosekunden, Ordering::Relaxed);
        }
    }
}

/// Auf welchem Weg ein Bus zu seinem Gerät kommt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BusWeg {
    /// Kein zweiter Ausgang. Beim Cue sind die PFL-Knöpfe ausgegraut, beim
    /// Booth steht der Pegelregler still.
    #[default]
    Aus,
    /// Ein eigenes Kanalpaar desselben Streams — 3/4 beim Cue, 5/6 beim
    /// Booth. Eine Uhr, kein Ring, keine Zusatzlatenz: der Fall mit einem
    /// Audio-Interface.
    GleicherStream,
    /// Ein eigener cpal-Stream auf einem anderen Gerät, über den Ring
    /// gespeist. Zwei Uhren, also Drift, also zwei Zähler.
    ZweiterStream,
}

impl BusWeg {
    /// Das Wort, das über die Leitung geht.
    ///
    /// `paar` ist das Wort für den gemeinsamen Stream — [`CUE_KANALPAAR`]
    /// oder [`BOOTH_KANALPAAR`]. Es kommt von aussen, weil genau das der
    /// Unterschied zwischen den beiden Bussen ist; alles andere ist gleich.
    pub fn name(self, paar: &'static str) -> &'static str {
        match self {
            BusWeg::Aus => "aus",
            BusWeg::GleicherStream => paar,
            BusWeg::ZweiterStream => "zweiterStream",
        }
    }
}

/// Die Schreibseite. Sie liegt im Callback des Ausgabegeräts.
#[derive(Debug)]
pub struct BusSender {
    ring: Producer<f32>,
    stand: Arc<BusStand>,
    /// Ob der allererste Block des Masters schon geschrieben ist. Er geht nicht in
    /// `sender_block` ein — siehe [`BusSender::schreibe`]. Ein `bool` im Sender, kein
    /// Atomic: Nur der Callback des Masters fasst ihn an.
    erster_block_vorbei: bool,
}

impl BusSender {
    /// Schiebt einen fertig gerechneten Busblock in den Ring.
    ///
    /// `block` ist stereo verschachtelt. Ist kein Platz mehr, wird der Frame
    /// verworfen und gezählt — nie gewartet: Dies ist der Echtzeit-Thread
    /// des Masters, und ein wartender Callback reisst die Musik ab.
    #[inline]
    pub fn schreibe(&mut self, block: &[f32]) {
        let (frames, _) = block.as_chunks::<2>();
        // `slots()` vor dem Chunk: `write_chunk_uninit` gäbe bei zu wenig Platz `Err`
        // zurück, und dann fiele der ganze Block statt seines Schwanzes.
        let passt = self.ring.slots() / 2;
        let nehmen = frames.len().min(passt);
        let werte = nehmen * 2;

        let mut geschrieben = 0usize;
        if werte > 0
            && let Some(teil) = block.get(..werte)
            && let Ok(chunk) = self.ring.write_chunk_uninit(werte)
        {
            geschrieben = chunk.fill_from_iter(teil.iter().copied());
        }

        // Ob der Leser eingeschwungen ist — einmal gelesen, für beide
        // Entscheidungen unten.
        let eingeschwungen = self.stand.eingeschwungen.load(Ordering::Relaxed);

        // Der grösste Block des Masters für das Ende des Einschwingens. Der grösste, nicht
        // der letzte: Wechselt der Master seine Blockgrösse, gehört auch der grosse Block
        // zum gewöhnlichen Band.
        if !frames.is_empty() {
            if self.erster_block_vorbei && !eingeschwungen {
                self.stand.sender_block.fetch_max(
                    frames.len().min(u32::MAX as usize) as u32,
                    Ordering::Relaxed,
                );
            }
            self.erster_block_vorbei = true;
        }
        // Gezählt wird in Frames — so steht der Zähler im Technik-Panel. Vor dem Ende des
        // Einschwingens gehört ein voller Ring zum Anlauf (der Master schreibt, bevor das
        // Bus-Gerät zum ersten Mal liest) und steht in `einschwingen`.
        let verworfen = (frames.len() as u64).saturating_sub(geschrieben as u64 / 2);
        if verworfen > 0 {
            let zaehler = if eingeschwungen {
                &self.stand.ueberlauf
            } else {
                &self.stand.einschwingen
            };
            zaehler.fetch_add(verworfen, Ordering::Relaxed);
        }
    }
}

/// Die Leseseite. Sie liegt im Callback des Bus-Geräts.
#[derive(Debug)]
pub struct BusEmpfaenger {
    ring: Consumer<f32>,
    stand: Arc<BusStand>,
    /// Wie viele Frames im Ring stehen sollen, bevor gespielt wird.
    ziel_frames: usize,
    /// Ob schon genug vorgefüllt ist. Nach jedem Unterlauf wieder `false`.
    laeuft: bool,
    /// Kanalzahl des Bus-Geräts. Der Bus selbst ist immer stereo.
    kanaele: usize,
    /// Ob der Gerätepuffer genullt wird.
    stumm: bool,
    /// Die Zeitmasse des Reglers in Frames, für die Rate dieses Geräts.
    mass: Regelmass,
    /// Kleinste Reserve im laufenden Fenster: der Vorrat vor dem Lesen minus der
    /// Block, den dieser Aufruf liest.
    ///
    /// Reserve statt Vorrat, weil der Leser den Block ohnehin braucht. Der Vorrat
    /// vor dem Lesen enthält ihn, die Reserve ist das, was danach übrig bleibt — und
    /// nur das ist Spielraum.
    reserve_min_lauf: usize,
    /// Boden (kleinste Reserve) des abgeschlossenen Fensters, in Frames.
    ///
    /// Nur der Boden, keine Decke. Jitter zieht ihn ausschliesslich nach unten; er
    /// ist der Melder für „das Band ist gestiegen" (Boden über der Totzone: abtragen)
    /// und für „das Band ist zu tief" (Boden unter dem Ziel: wiederholen).
    boden: Option<usize>,
    fenster_alter: usize,
    seit_ausgleich: usize,
    /// Der Vorrat unmittelbar nach dem letzten Lesen — die Bezugsmarke, an der
    /// der nächste Aufruf misst, was der Sender dazwischen geliefert hat.
    /// `None` vor dem ersten Aufruf.
    nach_lesen: Option<usize>,
    /// Der grösste Zuwachs des Vorrats zwischen zwei Aufrufen (der
    /// „Schub") im laufenden und im letzten abgeschlossenen Fenster.
    ///
    /// Er sagt der Notbremse, was der Sender in einem Stück liefern darf, ohne dass sie
    /// anspringt. Er verfällt nach zwei Fenstern, und das ist Absicht.
    schub_lauf: usize,
    schub_alt: usize,
    /// Der grösste Leserblock im laufenden und im letzten abgeschlossenen
    /// Fenster — die Blockgrösse, nach der sich der Bedarf richtet.
    ///
    /// Verfällt wie der Schub, im Gegensatz zu `block_max_frames` (das
    /// bleibt als Anzeige der Lebensdauer-Höchstwert): WASAPI fordert beim
    /// allerersten Aufruf den ganzen, noch leeren Puffer — in cpal 0.18
    /// `max_frames_in_buffer − padding` —, der erste Block kann also doppelt
    /// so gross sein wie alle folgenden. Mit dem Lebensdauer-Maximum stünde
    /// der Vorrat die ganze Sitzung lang auf dem Doppelten (Modell: 34,8 ms
    /// statt 24,8 ms bei 480er-Blöcken und einem ersten Block von 960).
    block_lauf: usize,
    block_alt: usize,
    /// Der zuletzt ausgegebene Frame — die Vorlage für einen wiederholten.
    ///
    /// Zwei Werte, kein `Vec`: Der Bus ist immer stereo, und im Callback
    /// wird nicht alloziert.
    letzter: [f32; 2],
    block_min_frames: u32,
    block_max_frames: u32,
    /// Ob das Einschwingen vorbei ist. Danach zählt jeder Verwurf als Überlauf.
    eingeschwungen: bool,
    gespielt: usize,
    /// Die ersten Frames, die ein Abtrag im Lauf verworfen hat. Die nächsten Frames
    /// aus dem Ring werden linear von ihr auf das neue Signal geblendet, statt um den
    /// ganzen Abtrag zu springen. [`BLENDE_FRAMES`] Frames, also 128 Werte, fest im
    /// Empfänger: keine Allokation im Callback.
    blende_alt: [[f32; 2]; BLENDE_FRAMES],
    /// Wie viele Frames der Blende gemerkt sind; 0 heisst: keine Blende.
    blende_laenge: usize,
    blende_pos: usize,
    /// Nur Tests: schaltet die Blende ab — die Kontrolle, an der der Sprung
    /// sichtbar sein muss.
    #[cfg(test)]
    blende_aus: bool,
    /// Nur Tests: wie viele Blenden begonnen haben.
    #[cfg(test)]
    blenden: u32,
}

/// Über wie viele Frames ein Abtrag im Lauf geblendet wird: 1,3 ms bei 48 kHz. Kurz
/// genug, dass die verworfene Fortsetzung noch dasselbe Signal ist; lang genug,
/// dass aus einem Sprung von 1440 Frames einer Rampe ein Schritt von einem 65stel
/// wird.
const BLENDE_FRAMES: usize = 64;

impl BusEmpfaenger {
    /// Setzt den Stummschalter. Läuft im Steuer-Thread, vor dem ersten Block.
    pub fn mit_stumm(mut self, stumm: bool) -> Self {
        self.stumm = stumm;
        self
    }

    pub fn mit_kanaelen(mut self, kanaele: usize) -> Self {
        self.kanaele = kanaele;
        self
    }

    /// Das Vorfüllziel in Frames — die halbe Antwort auf „wie viel Latenz?".
    pub fn ziel_frames(&self) -> usize {
        self.ziel_frames
    }

    /// Nur für die Tests: Sie stellen einen Vorrat ein und müssen ihn dafür
    /// ablesen können. Im Betrieb fragt das niemand — der Callback rechnet
    /// mit dem Wert, den er in [`Self::fuelle`] ohnehin schon hat.
    #[cfg(test)]
    fn vorrat(&self) -> usize {
        self.ring.slots() / 2
    }

    /// Nur für die Tests, die den Betrieb messen und dafür vom ersten Block an ein
    /// künstliches Band halten: als wäre das Einschwingen vorbei. Sonst trüge dessen
    /// Ende ihr Band als Rückstau ab.
    #[cfg(test)]
    fn schon_eingeschwungen(&mut self) {
        self.eingeschwungen = true;
        self.stand.eingeschwungen.store(true, Ordering::Relaxed);
    }

    /// Füllt einen Block des Bus-Geräts.
    ///
    /// Fünf Schritte, in dieser Reihenfolge: Notbremse, vorfüllen, Einschwingen
    /// beenden, Drift abtragen, ausgeben. Alles in Ganzzahlen, ohne Allokation und ohne
    /// Sperre.
    pub fn fuelle(&mut self, aus: &mut [f32]) {
        if self.kanaele == 0 {
            aus.fill(0.0);
            return;
        }
        // Ob der Bus beim Eintritt schon spielte: Nur dann hat jemand die Fortsetzung
        // gehört, die ein Abtrag jetzt verwirft — und nur dann wird geblendet. Beim Anlauf
        // und nach einem Unterlauf beginnt der Ton ohnehin neu.
        let lief = self.laeuft;
        let frames = aus.len() / self.kanaele;
        let block = frames.min(u32::MAX as usize) as u32;
        if block > 0 {
            self.block_min_frames = if self.block_min_frames == 0 {
                block
            } else {
                self.block_min_frames.min(block)
            };
            self.block_max_frames = self.block_max_frames.max(block);
            self.stand
                .block_min_frames
                .store(self.block_min_frames, Ordering::Relaxed);
            self.stand
                .block_max_frames
                .store(self.block_max_frames, Ordering::Relaxed);
        }
        self.stand.block_frames.store(block, Ordering::Relaxed);

        // Was der Leser vor dem Lesen im Ring haben will. Der grösste Leserblock der
        // letzten zwei Fenster ist `block_max`; die Reserve ist das, was nach dem Lesen
        // übrig sein soll — das Ziel abzüglich des Blocks, bei grossen Blöcken aber
        // mindestens ein ganzer Block (siehe [`ZIEL_MS`]).
        if self.nach_lesen.is_some() {
            self.block_lauf = self.block_lauf.max(frames);
        }
        let block_max = self.block_lauf.max(self.block_alt).max(frames);
        let reserve_ziel = self.ziel_frames.saturating_sub(block_max).max(block_max);
        let bedarf = reserve_ziel.saturating_add(block_max);

        let mut vorrat = self.ring.slots() / 2;
        if let Some(nach) = self.nach_lesen {
            self.schub_lauf = self.schub_lauf.max(vorrat.saturating_sub(nach));
        }

        // ── 1. Notbremse ─────────────────────────────────────────────
        // Steht weit mehr im Ring, als der Leser braucht, hat das Bus-Gerät
        // ausgesetzt oder der Master läuft ihm davon. Verworfen wird der
        // älteste Frame, und zwar hier auf der Leseseite: Ein
        // `rtrb::Producer` kann vorne nichts wegnehmen, und der Schreiber ist
        // der Callback des Masters, der auf gar keinen Fall warten darf.
        let schub = self.schub_lauf.max(self.schub_alt);
        let schwelle = bedarf
            .saturating_add(self.mass.hysterese)
            .saturating_add(self.ziel_frames)
            .saturating_add(schub);
        if vorrat > schwelle {
            // Gedeckelt, nicht in einem Zug: Ein Aufruf soll nie fast den ganzen Ring
            // leerräumen. Die Schleife ist durch `weg` und damit durch die Ringkapazität (250
            // ms) beschränkt.
            let weg = vorrat
                .saturating_sub(bedarf)
                .min(self.ziel_frames.saturating_add(block_max));
            let entfernt = self.verwirf(weg, lief);
            // Im Betrieb ein Überlauf (und sein Anteil der Notbremse), im Einschwingen ein
            // Teil des Anlaufs.
            if self.eingeschwungen {
                self.stand.ueberlauf.fetch_add(entfernt, Ordering::Relaxed);
                self.stand.notbremse.fetch_add(entfernt, Ordering::Relaxed);
            } else {
                self.stand
                    .einschwingen
                    .fetch_add(entfernt, Ordering::Relaxed);
            }
            vorrat = self.ring.slots() / 2;
        }

        // ── 2. Vorfüllen ─────────────────────────────────────────────
        // Beim Start und nach jedem Unterlauf wird gewartet, bis der Bedarf
        // steht: die Reserve plus der grössere von diesem und dem grössten
        // bisherigen Block. Ohne das stottert es Block für Block weiter,
        // statt einmal zu stocken; ohne den Block darin begänne ein grosser
        // Block sofort wieder leerzulaufen.
        if !self.laeuft {
            if vorrat < reserve_ziel.saturating_add(frames.max(block_max)) {
                aus.fill(0.0);
                self.nach_lesen = Some(vorrat);
                return;
            }
            self.laeuft = true;
            // Und das Driftfenster fängt von vorn an. Ohne dieses Zurücksetzen glichen die
            // nächsten Blöcke gegen eine Vergangenheit aus.
            self.boden = None;
            self.reserve_min_lauf = usize::MAX;
            self.fenster_alter = 0;
            self.seit_ausgleich = 0;
        }

        // ── 2a. Einschwingen beenden
        // Ein Rückstau ist, was über Bedarf, Totzone und einem Senderblock steht.
        // Abgetragen wird gedeckelt wie bei der Notbremse und bis auf den Bedarf — so
        // viel, wie auch ein frischer Anlauf vorfüllt —, notfalls über mehrere Aufrufe;
        // erst wenn nichts mehr darüber steht, ist Betrieb.
        if !self.eingeschwungen {
            self.gespielt = self.gespielt.saturating_add(frames);
            if self.gespielt >= self.mass.einschwingen {
                let sender = self.stand.sender_block.load(Ordering::Relaxed) as usize;
                let grenze = bedarf
                    .saturating_add(self.mass.hysterese)
                    .saturating_add(sender);
                if vorrat > grenze {
                    let weg = vorrat
                        .saturating_sub(bedarf)
                        .min(self.ziel_frames.saturating_add(block_max));
                    let entfernt = self.verwirf(weg, lief);
                    self.stand
                        .einschwingen
                        .fetch_add(entfernt, Ordering::Relaxed);
                    vorrat = self.ring.slots() / 2;
                    // Ohne Rückstau bleibt es stehen: Dann ist nichts daran veraltet.
                    self.boden = None;
                    self.reserve_min_lauf = usize::MAX;
                    self.fenster_alter = 0;
                    self.seit_ausgleich = 0;
                }
                if vorrat <= grenze {
                    self.eingeschwungen = true;
                    self.stand.eingeschwungen.store(true, Ordering::Relaxed);
                }
            }
        }

        // ── 2b. Drift abtragen, ein Frame nach dem anderen
        let mut wiederhole = self.gleiche_aus(vorrat, frames, reserve_ziel);

        // ── 3. Ausgeben ──────────────────────────────────────────────
        let mut fehlend = 0u64;
        let kanaele = self.kanaele;
        let mut bloecke = aus.chunks_exact_mut(kanaele);
        for frame in &mut bloecke {
            // Der eine wiederholte Frame, ganz am Anfang des Blocks: Er
            // kommt nicht aus dem Ring, also wächst der Vorrat um einen.
            if wiederhole {
                wiederhole = false;
                frame[0] = self.letzter[0];
                if kanaele > 1 {
                    frame[1] = self.letzter[1];
                }
                for kanal in frame.iter_mut().skip(2) {
                    *kanal = 0.0;
                }
                self.stand.ausgleich.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            // Wieder frameweise: erst der Platz, dann die Werte.
            if self.ring.slots() < 2 {
                frame.fill(0.0);
                fehlend += 1;
                // Neu vorfüllen, sobald etwas fehlt — und eine laufende Blende
                // ist hinfällig: Nach der Stille beginnt der Ton neu.
                self.laeuft = false;
                self.blende_laenge = 0;
                self.blende_pos = 0;
                continue;
            }
            let (Ok(l), Ok(r)) = (self.ring.pop(), self.ring.pop()) else {
                frame.fill(0.0);
                fehlend += 1;
                self.laeuft = false;
                self.blende_laenge = 0;
                self.blende_pos = 0;
                continue;
            };
            // Nach einem Abtrag im Lauf: von der verworfenen Fortsetzung auf das neue Signal
            // blenden, statt zu springen.
            let (l, r) = self.blende(l, r);
            frame[0] = l;
            if kanaele > 1 {
                frame[1] = r;
            }
            // Der zuletzt ausgegebene Frame ist die Vorlage, falls der Ausgleich einen
            // wiederholen muss. Gemerkt wird der echte Wert, nicht der genullte: `stumm` nullt
            // erst ganz unten.
            self.letzter = [l, r];
            // Ein Bus-Gerät mit mehr als zwei Kanälen bekommt auf den
            // übrigen Stille — nicht die Summe. Was hier liegt, ist ein
            // Kopfhörer- oder Monitorweg, keine zweite Anlage.
            for kanal in frame.iter_mut().skip(2) {
                *kanal = 0.0;
            }
        }
        bloecke.into_remainder().fill(0.0);

        if fehlend > 0 {
            self.stand.unterlauf.fetch_add(fehlend, Ordering::Relaxed);
        }
        // Die Bezugsmarke für den Schub des nächsten Aufrufs.
        self.nach_lesen = Some(self.ring.slots() / 2);

        // Zuletzt und nur hier, genau wie beim Master: Gerechnet, gezählt und gemessen
        // wird das echte Signal; genullt wird erst, was das Gerät bekommt.
        if self.stumm {
            aus.fill(0.0);
        }
    }

    /// Die Schleife ist durch `frames` und die Ringkapazität beschränkt, und beide
    /// Aufrufer deckeln `frames` auf Ziel plus Leserblock.
    ///
    /// Mit `blenden` (der Bus spielte schon) merkt sie sich die ersten
    /// [`BLENDE_FRAMES`] verworfenen Frames für die Blende — aber nur, solange keine
    /// Blende läuft: Eine laufende behält ihre Fortsetzung, ihr Ziel rückt bloss
    /// weiter. Zwei Abträge vor der nächsten Ausgabe (Notbremse und Ende des
    /// Einschwingens im selben Aufruf) verwerfen aneinanderliegende Frames; die
    /// Fortsetzung wächst dann zusammenhängend weiter, bis sie voll ist.
    fn verwirf(&mut self, frames: usize, blenden: bool) -> u64 {
        let merken = blenden && self.blende_pos == 0;
        #[cfg(test)]
        let merken = merken && !self.blende_aus;
        // Der `break` unten ist nach den SPSC-Regeln von `rtrb` unerreichbar (nur dieser
        // eine Leser bewegt den Kopf) — aber ein Zähler, der eine Zusicherung unterstellt
        // statt zu zählen, meldet im Fehlerfall genau die falsche Zahl.
        let mut entfernt = 0u64;
        for _ in 0..frames {
            let Ok(l) = self.ring.pop() else {
                break;
            };
            let Ok(r) = self.ring.pop() else {
                break;
            };
            if merken && let Some(platz) = self.blende_alt.get_mut(self.blende_laenge) {
                *platz = [l, r];
                self.blende_laenge += 1;
                #[cfg(test)]
                if self.blende_laenge == 1 {
                    self.blenden += 1;
                }
            }
            entfernt += 1;
        }
        entfernt
    }

    /// Der nächste Frame aus dem Ring, geblendet, solange eine Blende läuft: linear von
    /// der verworfenen Fortsetzung auf das neue Signal, mit dem Gewicht `k/(K+1)` für
    /// den k-ten von K Frames — der erste liegt schon einen Schritt beim neuen Signal,
    /// der letzte noch einen davor. Danach gibt sie die Frames unverändert durch.
    /// Rechnet nur, alloziert nicht, panikfrei.
    #[inline]
    fn blende(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.blende_pos >= self.blende_laenge {
            return (l, r);
        }
        let Some(&[alt_l, alt_r]) = self.blende_alt.get(self.blende_pos) else {
            return (l, r);
        };
        self.blende_pos += 1;
        let gewicht = self.blende_pos as f32 / (self.blende_laenge + 1) as f32;
        if self.blende_pos >= self.blende_laenge {
            self.blende_laenge = 0;
            self.blende_pos = 0;
        }
        (alt_l + gewicht * (l - alt_l), alt_r + gewicht * (r - alt_r))
    }

    /// Die Drift abtragen, ein Frame nach dem anderen.
    ///
    /// Der Notbremse oben fehlt die Feinheit: Sie greift erst weit über dem Bedarf und
    /// wirft dann Millisekunden am Stück weg. Dieselbe Drift lässt sich laufend
    /// abtragen, wenn man sie sieht, bevor sie die Wand erreicht: ein Frame je
    /// [`AUSGLEICH_TAKT_MS`].
    fn gleiche_aus(&mut self, vorrat: usize, frames: usize, reserve_ziel: usize) -> bool {
        let reserve = vorrat.saturating_sub(frames);
        self.reserve_min_lauf = self.reserve_min_lauf.min(reserve);
        self.fenster_alter = self.fenster_alter.saturating_add(frames);
        self.seit_ausgleich = self.seit_ausgleich.saturating_add(frames);
        if self.fenster_alter >= self.mass.fenster {
            self.boden = Some(self.reserve_min_lauf);
            self.reserve_min_lauf = usize::MAX;
            self.fenster_alter = self.fenster_alter.saturating_sub(self.mass.fenster);
            // Schub und Leserblock verfallen mit dem Fenster.
            self.schub_alt = self.schub_lauf;
            self.schub_lauf = 0;
            self.block_alt = self.block_lauf;
            self.block_lauf = 0;
        }
        // Vor dem ersten fertigen Fenster gilt das laufende, sobald es `frueh` alt ist.
        // Sein Minimum ist hier nie der Startwert.
        let boden = self
            .boden
            .or_else(|| (self.fenster_alter >= self.mass.frueh).then_some(self.reserve_min_lauf));

        let mut wiederhole = false;
        let mut ausgeglichen = false;
        if let Some(boden) = boden
            && self.seit_ausgleich >= self.mass.takt
        {
            if boden > reserve_ziel.saturating_add(self.mass.hysterese) && vorrat > frames {
                // Genau ein Frame weg statt Millisekunden am Stück.
                //
                // `vorrat > frames` (streng): Der Block muss auch nach dem Abtragen ganz aus
                // dem Ring kommen.
                if self.ring.pop().is_ok() && self.ring.pop().is_ok() {
                    self.stand.ausgleich.fetch_add(1, Ordering::Relaxed);
                }
                ausgeglichen = true;
            } else if boden < reserve_ziel && vorrat >= frames {
                // Ist weniger da, ist es kein Driftfall mehr, sondern ein echter Unterlauf — der
                // wird gezählt und neu vorgefüllt.
                wiederhole = true;
                ausgeglichen = true;
            }
        }
        if ausgeglichen {
            self.seit_ausgleich = self.seit_ausgleich.saturating_sub(self.mass.takt);
        } else {
            self.seit_ausgleich = self.seit_ausgleich.min(self.mass.takt);
        }
        wiederhole
    }
}

/// Legt die beiden Enden der Brücke an. Läuft im Steuer-Thread.
///
/// `abtastrate` ist die gemeinsame Rate: Ein Bus-Gerät mit abweichender Rate
/// wird gar nicht erst genommen — der Ring gliche den Unterschied nicht aus, er
/// liefe bei 44,1 gegen 48 kHz alle 227 ms einmal über oder leer.
pub fn ringe(abtastrate: u32) -> (BusSender, BusEmpfaenger, Arc<BusStand>) {
    let rate = abtastrate.max(1) as f32;
    // Immer geradzahlig: Der Ring trägt Frames, nicht Samples.
    let kapazitaet = (((rate * KAPAZITAET_S) as usize).max(2)) * 2;
    let ziel_frames = ((rate * ZIEL_MS / 1000.0) as usize).max(1);
    let (schreiber, leser) = RingBuffer::<f32>::new(kapazitaet);
    let stand = Arc::new(BusStand::default());
    (
        BusSender {
            ring: schreiber,
            stand: Arc::clone(&stand),
            erster_block_vorbei: false,
        },
        BusEmpfaenger {
            ring: leser,
            stand: Arc::clone(&stand),
            ziel_frames,
            laeuft: false,
            kanaele: 2,
            stumm: false,
            mass: Regelmass::fuer_rate(abtastrate.max(1)),
            reserve_min_lauf: usize::MAX,
            boden: None,
            fenster_alter: 0,
            seit_ausgleich: 0,
            nach_lesen: None,
            schub_lauf: 0,
            schub_alt: 0,
            block_lauf: 0,
            block_alt: 0,
            letzter: [0.0, 0.0],
            block_min_frames: 0,
            block_max_frames: 0,
            eingeschwungen: false,
            gespielt: 0,
            blende_alt: [[0.0; 2]; BLENDE_FRAMES],
            blende_laenge: 0,
            blende_pos: 0,
            #[cfg(test)]
            blende_aus: false,
            #[cfg(test)]
            blenden: 0,
        },
        stand,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busprofil_misst_geraeteframes_statt_stereo_ringwerte() {
        let (_sender, mut empfaenger, stand) = ringe(48_000);
        empfaenger = empfaenger.mit_kanaelen(6);
        for frames in [480usize, 128, 1024, 257] {
            empfaenger.fuelle(&mut vec![0.0; frames * 6]);
        }
        assert_eq!(stand.block_frames.load(Ordering::Relaxed), 257);
        assert_eq!(stand.block_min_frames.load(Ordering::Relaxed), 128);
        assert_eq!(stand.block_max_frames.load(Ordering::Relaxed), 1024);
        assert!(
            !stand.format_bestaetigt.load(Ordering::Relaxed),
            "Ring ohne echten Stream ist kein Hardwarebeleg"
        );
    }

    const SR: u32 = 48_000;

    /// Ein Stereoblock mit erkennbaren Werten: links `n`, rechts `-n`.
    fn block(von: usize, frames: usize) -> Vec<f32> {
        let mut v = Vec::with_capacity(frames * 2);
        for i in von..von + frames {
            v.push(i as f32);
            v.push(-(i as f32));
        }
        v
    }

    /// Was ankommt, kommt unverfälscht an — nach dem Vorfüllen.
    #[test]
    fn nach_dem_vorfuellen_kommt_genau_das_geschriebene() {
        let (mut s, mut e, stand) = ringe(SR);
        let ziel = e.ziel_frames();
        assert_eq!(ziel, 960, "20 ms bei 48 kHz sind 960 Frames");

        // Zu wenig im Ring: Der erste Block ist absichtlich still.
        s.schreibe(&block(0, 100));
        let mut aus = vec![9.0f32; 480 * 2];
        e.fuelle(&mut aus);
        assert!(
            aus.iter().all(|x| *x == 0.0),
            "vor dem Vorfüllen muss der Bus still sein"
        );
        assert_eq!(
            stand.unterlauf.load(Ordering::Relaxed),
            0,
            "Vorfüllen ist kein Unterlauf"
        );

        // Genug im Ring: Jetzt muss genau das Geschriebene kommen.
        s.schreibe(&block(100, ziel));
        e.fuelle(&mut aus);
        for (i, frame) in aus.as_chunks::<2>().0.iter().enumerate() {
            assert_eq!(frame[0], i as f32, "Frame {i} links");
            assert_eq!(frame[1], -(i as f32), "Frame {i} rechts");
        }
        assert_eq!(stand.unterlauf.load(Ordering::Relaxed), 0);
        assert_eq!(stand.ueberlauf.load(Ordering::Relaxed), 0);
    }

    /// Ein leerer Ring gibt Stille und zählt die fehlenden Frames.
    ///
    /// Zwei Fälle, weil sie verschieden sind: Ein Block, der ganz ins
    /// Leere greift, und einer, der mitten drin abreisst. Gezählt wird
    /// beides in Frames, nicht in Samples — der Zähler steht später im
    /// Technik-Panel, und dort will man Frames lesen.
    #[test]
    fn unterlauf_gibt_stille_und_zaehlt() {
        let (mut s, mut e, stand) = ringe(SR);
        let ziel = e.ziel_frames();

        // Erst einmal sauber anlaufen. Ein Block von 480 Frames braucht Reserve plus Block
        // im Ring — 480 + 480 = 960, genau das Ziel.
        s.schreibe(&block(0, ziel));
        let mut aus = vec![0.0f32; 480 * 2];
        e.fuelle(&mut aus);
        assert_eq!(aus[0], 0.0);
        assert_eq!(aus[2], 1.0, "der zweite Frame muss die 1 tragen");
        e.fuelle(&mut aus);
        assert_eq!(aus[0], 480.0, "der zweite Block beginnt bei Frame 480");
        assert_eq!(stand.unterlauf.load(Ordering::Relaxed), 0);
        assert_eq!(e.vorrat(), 0, "jetzt ist der Ring leer");

        // Fall 1: Der Ring ist leer, der Block läuft ganz ins Leere.
        let mut aus = vec![7.0f32; 480 * 2];
        e.fuelle(&mut aus);
        assert!(aus.iter().all(|x| *x == 0.0), "leerer Ring heisst Stille");
        assert_eq!(
            stand.unterlauf.load(Ordering::Relaxed),
            480,
            "ein ganz leerer Block sind 480 fehlende Frames"
        );

        // Fall 2: mitten drin. Nach dem Unterlauf wird neu vorgefüllt, also
        // erst wieder genug schreiben und Blöcke ausgeben, bis der Ring leer
        // ist — und dann nur 100 Frames nachlegen, während 480 gefragt sind.
        s.schreibe(&block(0, ziel));
        let mut aus = vec![0.0f32; 480 * 2];
        e.fuelle(&mut aus);
        e.fuelle(&mut aus);
        let vorher = stand.unterlauf.load(Ordering::Relaxed);
        assert_eq!(vorher, 480, "der Anlauf darf nichts dazuzählen");

        s.schreibe(&block(500, 100));
        let mut aus = vec![0.0f32; 480 * 2];
        e.fuelle(&mut aus);
        let fehlend = stand.unterlauf.load(Ordering::Relaxed) - vorher;
        assert_eq!(
            fehlend, 380,
            "von 480 Frames waren 100 da, gezählt wurden {fehlend} statt 380"
        );
        assert_eq!(aus[0], 500.0, "der Anfang muss das Geschriebene tragen");
        assert_eq!(aus[99 * 2], 599.0, "und der hundertste Frame die 599");
        assert_eq!(aus[100 * 2], 0.0, "ab da muss es still sein");
        let letzter = aus.len() - 2;
        assert_eq!(aus[letzter], 0.0, "das Ende erst recht");
    }

    /// Ein voller Ring verwirft ganze Frames und zählt sie.
    ///
    /// Die Zusicherung dahinter ist die wichtigere: Links und Rechts dürfen
    /// nie auseinanderlaufen. Ein halb geschriebener Frame würde die Seiten
    /// für den Rest der Sitzung vertauschen.
    #[test]
    fn ein_voller_ring_verwirft_ganze_frames() {
        let (mut s, mut e, stand) = ringe(SR);
        // 250 ms bei 48 kHz sind 12 000 Frames. Doppelt so viel schreiben.
        s.schreibe(&block(0, 24_000));
        // Vor dem ersten Lesen gehört ein voller Ring zum Anlauf und steht in
        // `einschwingen`, nicht in `ueberlauf`.
        let verworfen = stand.einschwingen.load(Ordering::Relaxed);
        assert!(
            verworfen >= 11_000,
            "der Ring fasst 12 000 Frames, verworfen wurden nur {verworfen}"
        );
        assert_eq!(
            stand.ueberlauf.load(Ordering::Relaxed),
            0,
            "Anlauf ist kein Überlauf"
        );

        // Und was drinsteht, steht paarweise drin: links positiv, rechts das Negative
        // davon, Frame für Frame. 480 Frames und nicht 4000: Die Notbremse wirft je Aufruf
        // höchstens `ziel + block_max` = 1440 Frames weg, es bleiben 10 560 im Ring.
        let mut aus = vec![0.0f32; 480 * 2];
        e.fuelle(&mut aus);
        assert!(
            aus[0] != 0.0,
            "Kontrolle: es muss überhaupt etwas ausgegeben worden sein"
        );
        for (i, frame) in aus.as_chunks::<2>().0.iter().enumerate() {
            assert_eq!(
                frame[1], -frame[0],
                "Frame {i}: Links und Rechts sind auseinandergelaufen ({frame:?})"
            );
        }
    }

    /// Passt der Block nur halb, bleibt der Schwanz draussen — und die Frames davor
    /// stehen lückenlos hintereinander.
    ///
    /// Der Chunk-Weg nimmt einen zusammenhängenden Anfang oder nichts.
    #[test]
    fn passt_es_nur_halb_faellt_der_schwanz() {
        // Ein kleiner Ring von Hand: sieben Plätze, also drei ganze Frames.
        let (schreiber, leser) = RingBuffer::<f32>::new(7);
        let stand = Arc::new(BusStand::default());
        // Im Betrieb, damit der Verwurf als Überlauf zählt; dieser Test prüft den Chunk,
        // nicht die Zuordnung zum Anlauf.
        stand.eingeschwungen.store(true, Ordering::Relaxed);
        let mut s = BusSender {
            ring: schreiber,
            stand: Arc::clone(&stand),
            erster_block_vorbei: false,
        };
        // Fünf Frames anbieten: 0,1,2 passen, 3 und 4 nicht.
        s.schreibe(&block(0, 5));
        assert_eq!(
            stand.ueberlauf.load(Ordering::Relaxed),
            2,
            "zwei ganze Frames fehlen"
        );

        let mut c = leser;
        let mut drin = Vec::new();
        while let Ok(x) = c.pop() {
            drin.push(x);
        }
        assert_eq!(
            drin,
            vec![0.0, -0.0, 1.0, -1.0, 2.0, -2.0],
            "ein lückenloser Anfang, kein Frame mittendrin ausgelassen"
        );
        assert_eq!(drin.len() % 2, 0, "und immer eine gerade Zahl");
    }

    /// Steht zu viel im Ring, wird der älteste Frame verworfen.
    #[test]
    fn aufholen_verwirft_die_aeltesten() {
        let (mut s, mut e, stand) = ringe(SR);
        let ziel = e.ziel_frames();
        // Weit über dem Bedarf: 3 000 Frames bei Bedarf 960. Die Schwelle der
        // Notbremse liegt bei Bedarf + Totzone + Ziel + Schub = 960 + 240 +
        // 960 + 0 = 2160 (vor dem ersten Lesen ist noch kein Schub gemessen).
        s.schreibe(&block(0, 3_000));
        let mut aus = vec![0.0f32; 480 * 2];
        e.fuelle(&mut aus);

        // Gedeckelt auf `ziel + block_max` je Aufruf: Von den 2040 zu vielen Frames gehen
        // in diesem Aufruf 960 + 480 = 1440 weg. So bleibt die Schleife im Callback
        // beschränkt — auch wenn das Bus-Gerät eine Viertelsekunde lang ausgesetzt hat.
        let weg = stand.einschwingen.load(Ordering::Relaxed);
        assert_eq!(
            weg,
            (ziel + 480) as u64,
            "je Aufruf höchstens Ziel plus Leserblock aufholen"
        );
        assert_eq!(stand.ueberlauf.load(Ordering::Relaxed), 0);
        // Der erste ausgegebene Frame ist der älteste der übrigen — also
        // Nummer 1440. Käme hier 0, wäre gar nichts verworfen worden; käme
        // 2040, wäre der Deckel wirkungslos.
        assert_eq!(
            aus[0], 1440.0,
            "verworfen werden muss der älteste Frame, ausgegeben wurde {}",
            aus[0]
        );
    }

    /// Ein Bus-Gerät mit mehr als zwei Kanälen bekommt Stereo auf 1 und 2.
    #[test]
    fn mehr_als_zwei_kanaele_bekommen_stille_daneben() {
        let (mut s, e, _) = ringe(SR);
        let mut e = e.mit_kanaelen(4);
        let ziel = e.ziel_frames();
        s.schreibe(&block(1, ziel));
        let mut aus = vec![9.0f32; 100 * 4];
        e.fuelle(&mut aus);
        for (i, frame) in aus.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(frame[0], (i + 1) as f32, "Frame {i}, Kanal 1");
            assert_eq!(frame[1], -((i + 1) as f32), "Frame {i}, Kanal 2");
            assert_eq!(frame[2], 0.0, "Frame {i}, Kanal 3 muss still sein");
            assert_eq!(frame[3], 0.0, "Frame {i}, Kanal 4 muss still sein");
        }
    }

    /// Der Stummschalter nullt auch den zweiten Ausgang.
    ///
    /// Die Kontrolle steht im selben Test: Ohne ihn muss dort Signal
    /// stehen. Sonst bewiese die Null nur, dass gar nichts floss.
    #[test]
    fn stumm_nullt_auch_den_bus() {
        for stumm in [false, true] {
            let (mut s, e, _) = ringe(SR);
            let mut e = e.mit_stumm(stumm);
            let ziel = e.ziel_frames();
            s.schreibe(&block(1, ziel));
            let mut aus = vec![0.0f32; 480 * 2];
            e.fuelle(&mut aus);
            let spitze = aus.iter().fold(0.0f32, |x, s| x.max(s.abs()));
            if stumm {
                assert_eq!(spitze, 0.0, "stumm heisst: jedes Sample exakt 0,0");
            } else {
                assert!(spitze > 0.0, "Kontrolle: laut muss Signal ankommen");
            }
        }
    }

    /// Ein Block ohne Kanäle bringt niemanden um.
    #[test]
    fn null_kanaele_stuerzen_nicht_ab() {
        let (_, e, _) = ringe(SR);
        let mut e = e.mit_kanaelen(0);
        let mut aus = vec![3.0f32; 8];
        e.fuelle(&mut aus);
        assert!(aus.iter().all(|x| *x == 0.0));
    }

    /// Die beiden Busse melden verschiedene Wege über die Leitung.
    ///
    /// Die Zusicherung dahinter ist der Grund für [`BOOTH_KANALPAAR`]: Ein Kanalpaar
    /// hat einen Namen.
    #[test]
    fn jeder_bus_nennt_sein_eigenes_kanalpaar() {
        assert_eq!(BusWeg::Aus.name(CUE_KANALPAAR), "aus");
        assert_eq!(BusWeg::Aus.name(BOOTH_KANALPAAR), "aus");
        assert_eq!(BusWeg::GleicherStream.name(CUE_KANALPAAR), "kanal34");
        assert_eq!(BusWeg::GleicherStream.name(BOOTH_KANALPAAR), "kanal56");
        assert_eq!(
            BusWeg::ZweiterStream.name(CUE_KANALPAAR),
            BusWeg::ZweiterStream.name(BOOTH_KANALPAAR),
            "ein eigener Stream heisst bei beiden gleich"
        );
        // Und die zwei Kanalpaare überlappen sich nicht: 2/3 gegen 4/5.
        let cue_paar = [CUE_ERSTER_KANAL, CUE_ERSTER_KANAL + 1];
        let booth_paar = [BOOTH_ERSTER_KANAL, BOOTH_ERSTER_KANAL + 1];
        for k in cue_paar {
            assert!(
                !booth_paar.contains(&k),
                "Cue und Booth dürfen sich Kanal {k} nicht teilen"
            );
        }
    }

    // ── Der Driftausgleich

    /// Fährt `bloecke` Leseblöcke, in denen genau `soll` Frames im Ring
    /// stehen, wenn der Leser hineinsieht.
    ///
    /// Das Band, das der Ausgleich misst, ist damit gesetzt statt geraten —
    /// und nur so lässt sich prüfen, dass er auf das Band reagiert und nicht
    /// auf den Zufall. Zurück kommt der zuletzt ausgegebene Block.
    fn fahre(
        s: &mut BusSender,
        e: &mut BusEmpfaenger,
        bloecke: u32,
        frames: usize,
        soll: usize,
        n: &mut usize,
    ) -> Vec<f32> {
        let mut aus = vec![0.0f32; frames * 2];
        for _ in 0..bloecke {
            let da = e.vorrat();
            if soll > da {
                s.schreibe(&block(*n, soll - da));
                *n += soll - da;
            }
            e.fuelle(&mut aus);
        }
        aus
    }

    fn fenster_bloecke(e: &BusEmpfaenger, frames: usize) -> u32 {
        e.mass.fenster.div_ceil(frames) as u32
    }

    /// Steht das Band still, wird nichts ausgeglichen.
    ///
    /// Die Kontrolle zu den beiden Tests darunter: Ein Ausgleich, der auch ohne Drift
    /// arbeitet, wäre ein Fehler und kein Ausgleich.
    #[test]
    fn bei_stehendem_band_gleicht_der_bus_nichts_aus() {
        let (mut s, mut e, stand) = ringe(SR);
        let ziel = e.ziel_frames();
        let mut n = 0usize;
        let bloecke = 2 * fenster_bloecke(&e, 480);
        let aus = fahre(&mut s, &mut e, bloecke, 480, ziel, &mut n);
        // Kontrolle zur Null: Der Bus ist wirklich gelaufen und hat Ton
        // ausgegeben, er steckt nicht im Vorfüllen fest.
        assert!(e.laeuft, "der Bus muss angelaufen sein");
        assert!(aus[0] != 0.0, "und der letzte Block muss Ton tragen");
        assert_eq!(
            stand.ausgleich.load(Ordering::Relaxed),
            0,
            "auf dem Ziel gibt es nichts abzutragen"
        );
        assert_eq!(stand.unterlauf.load(Ordering::Relaxed), 0);
        assert_eq!(stand.ueberlauf.load(Ordering::Relaxed), 0);
    }

    /// Ein steigendes Band wird Frame für Frame abgetragen.
    ///
    /// Ohne die Deckelung des ungenutzten Takts sammelte sich in den ersten 500 ms, in
    /// denen noch kein Fenster gilt, ein Guthaben von sechs Takten an, und der Regler
    /// zöge danach sieben Frames in sieben aufeinanderfolgenden Aufrufen.
    #[test]
    fn ein_steigendes_band_wird_frameweise_abgetragen() {
        let (mut s, mut e, stand) = ringe(SR);
        let ziel = e.ziel_frames();
        let mut n = 0usize;
        let bloecke = 2 * fenster_bloecke(&e, 480);
        let frueh_block = (e.mass.frueh / 480) as u32;
        let takt_bloecke = (e.mass.takt / 480) as u32;
        assert_eq!((frueh_block, takt_bloecke), (50, 8), "500 ms und 80 ms");

        // 1560 Frames: Die Reserve davor ist 1080, über der Totzone (480 +
        // 240 = 720), aber der Vorrat liegt weit unter der Notbremse (2160 +
        // Schub). Wer hier etwas wegnimmt, tut es wegen des Bandes.
        let mut zeitpunkte = Vec::new();
        let mut vorher = 0u64;
        for block_nr in 1..=bloecke {
            fahre(&mut s, &mut e, 1, 480, ziel + 600, &mut n);
            let jetzt = stand.ausgleich.load(Ordering::Relaxed);
            if jetzt != vorher {
                assert_eq!(jetzt, vorher + 1, "höchstens ein Frame je Aufruf");
                zeitpunkte.push(block_nr);
                vorher = jetzt;
            }
        }

        // Ausgeglichen wird ab dem Frühfenster (Block 50, 500 ms): der erste
        // Frame dort. Der Rest des Taktes (480 Frames) bleibt stehen, also
        // folgt der zweite nach sieben Blöcken (57), danach alle acht: bis
        // Block 512 sind das 1 + (512 − 49) / 8 = 58 Frames.
        assert_eq!(
            zeitpunkte.first().copied(),
            Some(frueh_block),
            "der erste Frame fällt auf das Frühfenster, nicht davor"
        );
        assert_eq!(
            zeitpunkte.len(),
            58,
            "ein Frame je 80 ms ab dem Frühfenster, ohne Ausnahme"
        );
        for paar in zeitpunkte.windows(2) {
            assert!(
                paar[1] - paar[0] >= takt_bloecke - 1,
                "zwei Ausgleichsframes in den Blöcken {} und {}: weniger als ein Takt",
                paar[0],
                paar[1]
            );
        }
        assert_eq!(
            stand.ueberlauf.load(Ordering::Relaxed),
            0,
            "die Notbremse darf dabei nie angesprochen haben"
        );
        assert_eq!(stand.unterlauf.load(Ordering::Relaxed), 0);
    }

    /// Ein fallendes Band wiederholt einen Frame, statt leerzulaufen.
    ///
    /// Und der wiederholte Frame ist wirklich der letzte: Danach geht die
    /// Reihe lückenlos weiter, es fehlt kein Wert.
    #[test]
    fn ein_fallendes_band_wiederholt_den_letzten_frame() {
        let (mut s, mut e, stand) = ringe(SR);
        let ziel = e.ziel_frames();
        let frames = 480usize;
        let mut n = 0usize;
        let frueh_block = e.mass.frueh / frames;
        assert_eq!(frueh_block, 50, "500 ms sind bei 480er-Blöcken 50 Blöcke");

        // Anlaufen braucht Reserve plus Block, also das volle Ziel — darunter
        // füllt der Bus vor und gibt Stille.
        fahre(&mut s, &mut e, 1, frames, ziel, &mut n);
        // Danach liegt der Vorrat tief: 760 vor dem Lesen, die Reserve 280 unter dem
        // Reserve-Ziel 480. Bis das Frühfenster gilt (Block 50), misst der Regler noch und
        // tut nichts.
        let vorletzter = fahre(
            &mut s,
            &mut e,
            (frueh_block - 2) as u32,
            frames,
            ziel - 200,
            &mut n,
        );
        assert_eq!(
            stand.ausgleich.load(Ordering::Relaxed),
            0,
            "solange kein Fenster gilt, war nichts zu tun"
        );
        let letzter_wert = vorletzter[vorletzter.len() - 2];

        // Block 50 ist 500 ms alt: Das laufende Fenster gilt, der Takt ist
        // da, die Reserve liegt unter dem Ziel — und gleicht aus.
        let aus = fahre(&mut s, &mut e, 1, frames, ziel - 200, &mut n);
        assert_eq!(
            stand.ausgleich.load(Ordering::Relaxed),
            1,
            "ein tiefes Band muss genau einen Frame wiederholen"
        );
        assert_eq!(
            stand.unterlauf.load(Ordering::Relaxed),
            0,
            "ein Ausgleich ist kein Unterlauf — es fehlte nichts"
        );
        assert_eq!(
            aus[0], letzter_wert,
            "der erste Frame des Blocks muss den letzten wiederholen"
        );
        assert_eq!(
            aus[2],
            letzter_wert + 1.0,
            "und danach geht die Reihe lückenlos weiter"
        );

        // Und der Takt hält: Der zweite Frame kommt erst nach 80 ms, genau
        // sieben Blöcke später (ein Block Rest bleibt vom ersten Takt).
        fahre(&mut s, &mut e, 6, frames, ziel - 200, &mut n);
        assert_eq!(
            stand.ausgleich.load(Ordering::Relaxed),
            1,
            "innerhalb des Taktes darf nichts dazukommen"
        );
        fahre(&mut s, &mut e, 1, frames, ziel - 200, &mut n);
        assert_eq!(
            stand.ausgleich.load(Ordering::Relaxed),
            2,
            "nach einem Takt folgt der nächste Frame"
        );
        assert_eq!(stand.unterlauf.load(Ordering::Relaxed), 0);
    }
    #[derive(Debug, serde::Serialize)]
    struct ProbeZeitbeleg {
        blockfolge: Vec<usize>,
        senderfolge: Vec<usize>,
        ppm_zehntel: i32,
        vergangene_senkenframes: usize,
        quelluhren_frames_am_ende: u128,
        gelieferte_quellframes: usize,
        callbacks: usize,
        letzter_callback_gekuerzt: bool,
        unterlauf_gesamt: u64,
        ueberlauf_gesamt: u64,
        ausgleich_gesamt: u64,
        unterlauf_nach_anlauf: u64,
        ueberlauf_nach_anlauf: u64,
        ausgleich_nach_anlauf: u64,
        vorrat_min: usize,
        vorrat_max: usize,
        vorrat_min_nach_anlauf: usize,
        vorrat_max_nach_anlauf: usize,
        wiederholte_pcmframes: u64,
        uebersprungene_pcmframes: u64,
        stille_pcmframes: u64,
        pcmframes_nach_anlauf: usize,
        nichtstumme_pcmframes_nach_anlauf: usize,
        stille_pcmframes_nach_anlauf: usize,
        erwartete_stille_nach_anlauf: usize,
        fifo_gepruefte_pcmframes: usize,
        erste_ringwand_senkenframe: Option<usize>,
    }

    /// Die FIFO-Referenz kennt den Unterschied nicht — weg ist weg.
    fn verworfen_b(stand: &BusStand) -> u64 {
        stand.ueberlauf.load(Ordering::Relaxed) + stand.einschwingen.load(Ordering::Relaxed)
    }

    /// Der Producer mit 480-Frame-Blöcken — der Normalfall (Master bei 10 ms).
    fn fahre_quelluhren(blockfolge: &[usize], ppm_zehntel: i32) -> ProbeZeitbeleg {
        fahre_kreuz(&[480], blockfolge, ppm_zehntel, 60)
    }

    /// Der Producer folgt seiner eigenen rationalen Uhr, mit den Blöcken `senderfolge`
    /// (reihum). Die Senke fordert Frames entsprechend ihrer Folge an; niemand fuellt
    /// nach ihrem Bedarf. 60 s sind nur die gemeinsame virtuelle Zeit, keine Messung am
    /// Geraet.
    fn fahre_kreuz(
        senderfolge: &[usize],
        blockfolge: &[usize],
        ppm_zehntel: i32,
        sekunden: usize,
    ) -> ProbeZeitbeleg {
        const SKALA: u128 = 10_000_000;
        let zaehler = (SKALA as i128 + i128::from(ppm_zehntel)) as u128;
        assert!(zaehler > 0);
        assert!(!blockfolge.is_empty() && !senderfolge.is_empty());
        assert!(blockfolge.iter().all(|&n| n > 0 && n <= 1024));
        assert!(senderfolge.iter().all(|&n| n > 0 && n <= 1024));
        assert!(
            sekunden * (SR as usize) < (1 << 24),
            "die Frame-Nummern wären als f32 nicht mehr exakt"
        );
        let dauer = SR as usize * sekunden;
        let anlauf = SR as usize * 2;
        let (mut sender, mut empfaenger, stand) = ringe(SR);
        let mut schreibungen = 0usize;
        let mut beleg = ProbeZeitbeleg {
            blockfolge: blockfolge.to_vec(),
            senderfolge: senderfolge.to_vec(),
            ppm_zehntel,
            vergangene_senkenframes: 0,
            quelluhren_frames_am_ende: dauer as u128 * zaehler / SKALA,
            gelieferte_quellframes: 0,
            callbacks: 0,
            letzter_callback_gekuerzt: false,
            unterlauf_gesamt: 0,
            ueberlauf_gesamt: 0,
            ausgleich_gesamt: 0,
            unterlauf_nach_anlauf: 0,
            ueberlauf_nach_anlauf: 0,
            ausgleich_nach_anlauf: 0,
            vorrat_min: usize::MAX,
            vorrat_max: 0,
            vorrat_min_nach_anlauf: usize::MAX,
            vorrat_max_nach_anlauf: 0,
            wiederholte_pcmframes: 0,
            uebersprungene_pcmframes: 0,
            stille_pcmframes: 0,
            erste_ringwand_senkenframe: None,
            pcmframes_nach_anlauf: 0,
            nichtstumme_pcmframes_nach_anlauf: 0,
            stille_pcmframes_nach_anlauf: 0,
            erwartete_stille_nach_anlauf: 0,
            fifo_gepruefte_pcmframes: 0,
        };
        let mut quell_callback_frame = 0usize;
        let mut naechster_pcmframe = 1usize;
        let mut letzter_pcmframe = None;
        let mut referenz = std::collections::VecDeque::<usize>::new();
        let kapazitaet = ((SR as f32 * KAPAZITAET_S) as usize).max(2);
        let mut letzter_erwarteter_frame = None;
        while beleg.vergangene_senkenframes < dauer {
            let zeit = beleg.vergangene_senkenframes;
            let unter_vor = stand.unterlauf.load(Ordering::Relaxed);
            let ueber_vor = stand.ueberlauf.load(Ordering::Relaxed);
            let ausgleich_vor = stand.ausgleich.load(Ordering::Relaxed);
            // Bei exakt zeitgleichen Callbacks schreibt der Producer zuerst.
            // Die Uhr benutzt Ganzzahlarithmetik, keinen gerundeten Sleep.
            while quell_callback_frame as u128 * SKALA <= zeit as u128 * zaehler {
                assert_eq!(empfaenger.vorrat(), referenz.len());
                let produzent = senderfolge[schreibungen % senderfolge.len()];
                schreibungen += 1;
                let akzeptiert = produzent.min(kapazitaet - referenz.len());
                // Verworfen ist verworfen, im Betrieb (`ueberlauf`) wie im Anlauf — die FIFO zählt
                // beides.
                let ueber_producer_vor = verworfen_b(&stand);
                sender.schreibe(&block(naechster_pcmframe, produzent));
                assert_eq!(
                    verworfen_b(&stand) - ueber_producer_vor,
                    (produzent - akzeptiert) as u64
                );
                referenz.extend(naechster_pcmframe..naechster_pcmframe + akzeptiert);
                naechster_pcmframe += produzent;
                quell_callback_frame += produzent;
                beleg.gelieferte_quellframes += produzent;
            }
            let geplant = blockfolge[beleg.callbacks % blockfolge.len()];
            let frames = geplant.min(dauer - zeit);
            beleg.letzter_callback_gekuerzt = frames != geplant;
            let vorrat = empfaenger.vorrat();
            assert_eq!(vorrat, referenz.len(), "Producer-FIFO vor echtem Lesen");
            beleg.vorrat_min = beleg.vorrat_min.min(vorrat);
            beleg.vorrat_max = beleg.vorrat_max.max(vorrat);
            if zeit >= anlauf {
                beleg.vorrat_min_nach_anlauf = beleg.vorrat_min_nach_anlauf.min(vorrat);
                beleg.vorrat_max_nach_anlauf = beleg.vorrat_max_nach_anlauf.max(vorrat);
            }
            let mut aus = vec![0.0; frames * 2];
            let lief_vorher = empfaenger.laeuft;
            let ueber_nach_schreiben = verworfen_b(&stand);
            empfaenger.fuelle(&mut aus);
            let unter = stand.unterlauf.load(Ordering::Relaxed);
            let ueber = stand.ueberlauf.load(Ordering::Relaxed);
            let ausgleich = stand.ausgleich.load(Ordering::Relaxed);
            assert!(
                ausgleich - ausgleich_vor <= 1,
                "hoechstens ein Korrekturframe pro Callback"
            );
            //FIFO ist keine zweite Reglerentscheidung: konkrete Counter und
            //Headbewegung duerfen nur deren vertragliche Frameoperation erklaeren.
            //Die erwarteten Samples selbst stammen ausschliesslich vom Producer.
            let verworfen = (verworfen_b(&stand) - ueber_nach_schreiben) as usize;
            // Der Deckel der Notbremse je Aufruf.
            assert!(
                verworfen
                    <= empfaenger.ziel_frames()
                        + stand.block_max_frames.load(Ordering::Relaxed) as usize
            );
            for _ in 0..verworfen {
                referenz.pop_front().expect("Echte alte Frames");
            }
            let ring_nachher = empfaenger.vorrat();
            assert!(ring_nachher <= referenz.len());
            let entnommen = referenz.len() - ring_nachher;
            let fehlend = (unter - unter_vor) as usize;
            let korrigiert = (ausgleich - ausgleich_vor) as usize;
            // Ein Anlauf, der nichts entnimmt, ist unmöglich (mindestens ein Frame wird
            // gelesen, wiederholt oder als fehlend gezählt).
            let vorfuellen = !lief_vorher && (entnommen, fehlend, korrigiert) == (0, 0, 0);
            let (weg, wiederholt, echte_ausgabe) = if vorfuellen {
                (0, 0, 0)
            } else {
                assert!(fehlend <= frames);
                assert!(
                    fehlend == 0 || ring_nachher == 0,
                    "Ein echter fehlender Frame setzt in der seriellen Fixture den Ring leer"
                );
                let echte = frames - fehlend;
                if korrigiert == 0 {
                    assert_eq!(entnommen, echte);
                    (0, 0, echte)
                } else if entnommen == echte + 1 {
                    (1, 0, echte)
                } else {
                    assert_eq!(
                        entnommen + 1,
                        echte,
                        "Genau ein wiederholter Frame, keine erfundene Entnahme"
                    );
                    assert_eq!(
                        fehlend, 0,
                        "Wiederholung nur, wenn der Block ganz aus dem Ring kommt"
                    );
                    (0, 1, echte)
                }
            };
            if weg == 1 {
                referenz.pop_front().expect("Ein echter Korrekturframe");
            }
            if zeit >= anlauf {
                beleg.unterlauf_nach_anlauf += unter - unter_vor;
                beleg.ueberlauf_nach_anlauf += ueber - ueber_vor;
                beleg.ausgleich_nach_anlauf += ausgleich - ausgleich_vor;
                if (unter != unter_vor || ueber != ueber_vor)
                    && beleg.erste_ringwand_senkenframe.is_none()
                {
                    beleg.erste_ringwand_senkenframe = Some(zeit);
                }
            }
            for (i, paar) in aus.as_chunks::<2>().0.iter().enumerate() {
                let erwartet = if i < wiederholt {
                    letzter_erwarteter_frame.expect("Wiederholung braucht echten Vorgaenger")
                } else if i < echte_ausgabe {
                    let id = referenz
                        .pop_front()
                        .expect("Vollstaendiger erwarteter Originalframe");
                    letzter_erwarteter_frame = Some(id);
                    id
                } else {
                    0
                };
                assert_eq!(
                    paar[0], erwartet as f32,
                    "Vollstaendige FIFO-Referenz links, Quelle statt Ist-PCM"
                );
                assert_eq!(
                    paar[1],
                    -(erwartet as f32),
                    "Vollstaendige FIFO-Referenz rechts, kein Kanalersatz"
                );
                beleg.fifo_gepruefte_pcmframes += 1;
                if zeit + i >= anlauf {
                    beleg.pcmframes_nach_anlauf += 1;
                    if erwartet == 0 {
                        beleg.erwartete_stille_nach_anlauf += 1;
                    }
                    if paar[0] == 0.0 {
                        beleg.stille_pcmframes_nach_anlauf += 1;
                    } else {
                        beleg.nichtstumme_pcmframes_nach_anlauf += 1;
                    }
                }
                assert!(paar[0].is_finite() && paar[1].is_finite());
                assert_eq!(paar[1], -paar[0], "Originale Stereoframes bleiben zusammen");
                if paar[0] == 0.0 {
                    beleg.stille_pcmframes += 1;
                    continue;
                }
                let id = paar[0] as usize;
                assert_eq!(paar[0], id as f32, "Frame-ID bleibt exakt");
                assert!(
                    id > 0 && id < naechster_pcmframe,
                    "Ausgabe muss aus tatsaechlich geschriebenen Originalframes stammen"
                );
                if let Some(alt) = letzter_pcmframe {
                    assert!(id >= alt, "Kein kohärenter Rueckfall auf alte PCM");
                    if id == alt {
                        beleg.wiederholte_pcmframes += 1;
                    } else {
                        beleg.uebersprungene_pcmframes += (id - alt - 1) as u64;
                    }
                }
                letzter_pcmframe = Some(id);
            }
            assert_eq!(
                referenz.len(),
                empfaenger.vorrat(),
                "FIFO und echter Ring enden kohärent"
            );
            beleg.callbacks += 1;
            beleg.vergangene_senkenframes += frames;
        }
        beleg.unterlauf_gesamt = stand.unterlauf.load(Ordering::Relaxed);
        beleg.ueberlauf_gesamt = stand.ueberlauf.load(Ordering::Relaxed);
        beleg.ausgleich_gesamt = stand.ausgleich.load(Ordering::Relaxed);
        assert_eq!(beleg.vergangene_senkenframes, dauer);
        assert_eq!(beleg.fifo_gepruefte_pcmframes, dauer);
        assert_eq!(beleg.pcmframes_nach_anlauf, dauer - anlauf);
        assert_eq!(
            beleg.stille_pcmframes_nach_anlauf,
            beleg.erwartete_stille_nach_anlauf
        );
        println!(
            "PROBE_CLOCK_CASE {}",
            serde_json::to_string(&beleg).unwrap()
        );
        beleg
    }

    #[test]
    fn zeitbasierte_last_trennt_quelluhr_von_128_480_1024_und_wechselnden_bloecken() {
        //Diagnostik der Zeit-/FIFO-/Counterkonsistenz: 0 ppm als Kontrolle, 35,7 ppm und
        //100 ppm in beide Richtungen.
        for folge in [
            &[128][..],
            &[480][..],
            &[1024][..],
            &[128, 480, 1024, 257][..],
        ] {
            for ppm in [0, 357, -357, 1000, -1000] {
                let beleg = fahre_quelluhren(folge, ppm);
                assert_eq!(beleg.vergangene_senkenframes, SR as usize * 60);
                assert_eq!(
                    beleg.quelluhren_frames_am_ende,
                    SR as u128 * 60 * (10_000_000i128 + i128::from(ppm)) as u128 / 10_000_000
                );
            }
        }
    }

    #[test]
    fn gleiche_uhren_erzeugen_nach_anlauf_keine_unerklaerten_ringwaende() {
        let belege: Vec<_> = [
            &[128][..],
            &[480][..],
            &[1024][..],
            &[128, 480, 1024, 257][..],
        ]
        .into_iter()
        .map(|folge| fahre_quelluhren(folge, 0))
        .collect();
        //Keine Forderung nach gleichen oder null Korrekturzahlen: gemessen werden auch
        //legitime Anlauf-/Bandanpassungen. Ringwaende bei identischen Uhren sind hingegen
        //ein Fehler.
        assert!(
            belege.iter().all(|b| b.unterlauf_nach_anlauf == 0
                && b.ueberlauf_nach_anlauf == 0
                && b.stille_pcmframes_nach_anlauf == 0
                && b.erwartete_stille_nach_anlauf == 0
                && b.nichtstumme_pcmframes_nach_anlauf == SR as usize * 58),
            "Gleiche Uhr, reproduzierbare Ringwand: {belege:#?}"
        );
    }

    // ── Die Kreuzmatrix

    /// Die vier Blockfolgen von Sender und Leser: klein, der Normalfall,
    /// gross und wechselnd.
    const FOLGEN: [&[usize]; 4] = [&[128], &[480], &[1024], &[128, 480, 1024, 257]];

    /// 0, 35,7 ppm und die 100 ppm, die ein Kristall hält — beide Richtungen, in
    /// Zehnteln ppm.
    const PPM_ZEHNTEL: [i32; 5] = [0, 357, -357, 1000, -1000];

    /// Sender × Leser × ppm, 60 s, mit voller FIFO-Referenz: 4 × 4 × 5 = 80
    /// Fälle, und in keinem darf der Ring nach dem Anlauf an eine Wand laufen
    /// (Unterlauf, Überlauf, Stille). Der Regler kennt die Uhr des Senders
    /// nicht und weiss nichts von seiner Blockfolge.
    ///
    /// Was sich erst nach Minuten zeigt, prüfen die beiden Langläufe darunter.
    #[test]
    fn kreuzmatrix_60s_hat_keine_ringwand() {
        let mut groesster = 0usize;
        for sender in FOLGEN {
            for leser in FOLGEN {
                for ppm in PPM_ZEHNTEL {
                    let b = fahre_kreuz(sender, leser, ppm, 60);
                    assert!(
                        b.unterlauf_nach_anlauf == 0
                            && b.ueberlauf_nach_anlauf == 0
                            && b.stille_pcmframes_nach_anlauf == 0
                            && b.erwartete_stille_nach_anlauf == 0,
                        "Ringwand: Sender {sender:?}, Leser {leser:?}, {} ppm: unter {}, über {}, \
                         Stille {}, erste bei Senkenframe {:?}",
                        f64::from(ppm) / 10.0,
                        b.unterlauf_nach_anlauf,
                        b.ueberlauf_nach_anlauf,
                        b.stille_pcmframes_nach_anlauf,
                        b.erste_ringwand_senkenframe
                    );
                    assert_eq!(b.nichtstumme_pcmframes_nach_anlauf, SR as usize * 58);
                    groesster = groesster.max(b.vorrat_max_nach_anlauf);
                }
            }
        }
        // Der Preis: 3300 Frames = 68,8 ms bei Sender gemischt, Leser 1024, +100 ppm. Die
        // Schranke liegt knapp darüber.
        assert!(
            groesster <= 3_400,
            "grösster eingeschwungener Vorrat {groesster} Frames ({:.1} ms)",
            groesster as f64 * 1000.0 / f64::from(SR)
        );
    }

    /// Der Normalfall — Sender und Leser mit 10-ms-Blöcken.
    #[test]
    fn der_standardfall_480_gegen_480_bleibt_bei_20_ms() {
        for ppm in PPM_ZEHNTEL {
            let b = fahre_kreuz(&[480], &[480], ppm, 60);
            assert_eq!(
                (b.vorrat_min_nach_anlauf, b.vorrat_max_nach_anlauf),
                (960, 960),
                "480 gegen 480 bei {} ppm muss auf 960 Frames = 20,0 ms stehen",
                f64::from(ppm) / 10.0
            );
        }
    }

    #[derive(Debug, Default)]
    struct ProbeKurz {
        unterlauf: u64,
        ueberlauf: u64,
        vorrat_max: usize,
        erste_wand_senkenframe: Option<usize>,
    }

    /// Dieselbe Uhr wie `fahre_kreuz`, aber ohne PCM-Referenz: nur die Zähler
    /// und der Vorrat. Damit beliebig lang (die Frame-Nummern müssen nicht als f32
    /// exakt bleiben) und gut zehnmal schneller.
    fn fahre_kurz(
        senderfolge: &[usize],
        blockfolge: &[usize],
        ppm_zehntel: i32,
        sekunden: usize,
    ) -> ProbeKurz {
        const SKALA: u128 = 10_000_000;
        let zaehler = (SKALA as i128 + i128::from(ppm_zehntel)) as u128;
        let dauer = SR as usize * sekunden;
        let anlauf = SR as usize * 2;
        let (mut sender, mut empfaenger, stand) = ringe(SR);
        let quelle = vec![1.0f32; 1024 * 2];
        let mut aus = vec![0.0f32; 1024 * 2];
        let mut kurz = ProbeKurz::default();
        let (mut zeit, mut quell, mut schreibungen, mut callbacks) =
            (0usize, 0usize, 0usize, 0usize);
        while zeit < dauer {
            // Bei exakt zeitgleichen Callbacks schreibt der Producer zuerst.
            while quell as u128 * SKALA <= zeit as u128 * zaehler {
                let n = senderfolge[schreibungen % senderfolge.len()];
                schreibungen += 1;
                sender.schreibe(&quelle[..n * 2]);
                quell += n;
            }
            let frames = blockfolge[callbacks % blockfolge.len()].min(dauer - zeit);
            callbacks += 1;
            let (unter_vor, ueber_vor) = (
                stand.unterlauf.load(Ordering::Relaxed),
                stand.ueberlauf.load(Ordering::Relaxed),
            );
            if zeit >= anlauf {
                kurz.vorrat_max = kurz.vorrat_max.max(empfaenger.vorrat());
            }
            empfaenger.fuelle(&mut aus[..frames * 2]);
            if zeit >= anlauf {
                let unter = stand.unterlauf.load(Ordering::Relaxed) - unter_vor;
                let ueber = stand.ueberlauf.load(Ordering::Relaxed) - ueber_vor;
                kurz.unterlauf += unter;
                kurz.ueberlauf += ueber;
                if (unter != 0 || ueber != 0) && kurz.erste_wand_senkenframe.is_none() {
                    kurz.erste_wand_senkenframe = Some(zeit);
                }
            }
            zeit += frames;
        }
        kurz
    }

    /// Bei gleich grossen Blöcken sinkt der Vorrat in Stufen von einem Sender-Block
    /// (alle 100 s bei 100 ppm); eine Reserve unter einer Stufe überlebt die erste
    /// nicht.
    #[test]
    fn gleiche_blockgroessen_und_wechselnde_bloecke_halten_zehn_minuten_ohne_ringwand() {
        for folge in [&[480][..], &[1024][..], &[128, 480, 1024, 257][..]] {
            for ppm in PPM_ZEHNTEL {
                let k = fahre_kurz(folge, folge, ppm, 600);
                assert!(
                    k.unterlauf == 0 && k.ueberlauf == 0,
                    "Ringwand nach {:?} Frames: Folge {folge:?}, {} ppm: unter {}, über {}",
                    k.erste_wand_senkenframe,
                    f64::from(ppm) / 10.0,
                    k.unterlauf,
                    k.ueberlauf
                );
            }
        }
    }

    /// Die ganze Matrix über 1800 s. 80 Fälle zu je 86,4 Mio. Frames; läuft einige
    /// Minuten, darum `#[ignore]`.
    #[test]
    #[ignore = "Langtest: 80 Fälle zu 1800 s virtueller Zeit, einige Minuten"]
    fn kreuzmatrix_1800s_hat_keine_ringwand() {
        let mut groesster = 0usize;
        let mut wande = Vec::new();
        for sender in FOLGEN {
            for leser in FOLGEN {
                for ppm in PPM_ZEHNTEL {
                    let k = fahre_kurz(sender, leser, ppm, 1800);
                    groesster = groesster.max(k.vorrat_max);
                    if k.unterlauf != 0 || k.ueberlauf != 0 {
                        wande.push(format!(
                            "Sender {sender:?}, Leser {leser:?}, {} ppm: unter {}, über {}, erste bei {:?}",
                            f64::from(ppm) / 10.0,
                            k.unterlauf,
                            k.ueberlauf,
                            k.erste_wand_senkenframe
                        ));
                    }
                }
            }
        }
        println!(
            "1800 s: {} von 80 Fällen mit Wand; grösster eingeschwungener Vorrat {groesster} Frames = {:.1} ms",
            wande.len(),
            groesster as f64 * 1000.0 / f64::from(SR)
        );
        assert!(wande.is_empty(), "Ringwände:\n{}", wande.join("\n"));
    }

    // ── Die Einzelzusicherungen

    /// Die Zeitmasse werden aus Millisekunden in Frames der Rate gerechnet, ganzzahlig.
    #[test]
    fn die_zeitmasse_werden_in_frames_der_rate_gerechnet() {
        let m = Regelmass::fuer_rate(48_000);
        assert_eq!(
            (m.hysterese, m.fenster, m.takt, m.frueh),
            (240, 122_880, 3_840, 24_000)
        );
        let m = Regelmass::fuer_rate(44_100);
        assert_eq!(
            (m.hysterese, m.fenster, m.takt, m.frueh),
            (220, 112_896, 3_528, 22_050)
        );
        let m = Regelmass::fuer_rate(96_000);
        assert_eq!(
            (m.hysterese, m.fenster, m.takt, m.frueh),
            (480, 245_760, 7_680, 48_000)
        );
        // Eine absurde Rate rechnet ohne Null-Fenster und ohne Teilen durch
        // Null — der Callback vergleicht nur, aber ein Fenster von 0 Frames
        // wäre ein Regler, der in jedem Aufruf eine Messung abschliesst.
        let m = Regelmass::fuer_rate(1);
        assert!(m.hysterese >= 1 && m.fenster >= 1 && m.takt >= 1 && m.frueh >= 1);
    }

    #[test]
    fn die_ausgleichsleistung_ist_von_der_blockgroesse_unabhaengig() {
        // (Blockgrösse, Vorrat vor dem Lesen): so hoch, dass die Reserve über
        // der Totzone liegt, und tief genug unter der Notbremse.
        let mut zaehler = Vec::new();
        for (frames, soll) in [(128usize, 1_900usize), (480, 1_560), (1024, 3_000)] {
            let (mut s, mut e, stand) = ringe(SR);
            // Gemessen wird der Betrieb: Das künstliche Band ab dem ersten
            // Block trüge sonst das Ende des Einschwingens als Rückstau ab
            // (bei 128er-Blöcken liegt 1900 über Bedarf + Totzone + Block).
            e.schon_eingeschwungen();
            let mut n = 0usize;
            let bloecke = (SR as usize * 20 / frames) as u32;
            fahre(&mut s, &mut e, bloecke, frames, soll, &mut n);
            assert_eq!(stand.unterlauf.load(Ordering::Relaxed), 0);
            assert_eq!(
                stand.ueberlauf.load(Ordering::Relaxed),
                0,
                "die Notbremse darf nicht dabei sein, sonst misst das den falschen Weg"
            );
            zaehler.push(stand.ausgleich.load(Ordering::Relaxed));
        }
        // 1 + (960 000 − 24 000) / 3840 = 244,75: Das Frühfenster (500 ms) und der Rest
        // des Taktes kosten je nach Blockgrösse höchstens einen Frame mehr oder weniger.
        for z in &zaehler {
            assert!(
                (243..=245).contains(z),
                "20 s ergeben rund 244 Ausgleichsframes, gezählt {zaehler:?}"
            );
        }
    }

    /// Bei Reserve null wird trotzdem wiederholt. Sendet der Master einen Block zu
    /// spät, liegt vor dem Lesen genau der Block im Ring: Reserve null. Das ist die
    /// Stelle, an der der Regler am dringendsten Frames dazugeben muss; ein
    /// wiederholter Frame spart einen aus dem Ring, der Block kommt noch ganz daraus.
    #[test]
    fn bei_reserve_null_wird_trotzdem_wiederholt() {
        let (mut s, mut e, stand) = ringe(SR);
        let ziel = e.ziel_frames();
        let mut n = 0usize;
        // Anlauf mit vollem Ziel, dann steht der Vorrat auf genau einem Block.
        fahre(&mut s, &mut e, 1, 480, ziel, &mut n);
        let frueh_block = (e.mass.frueh / 480) as u32;
        let aus = fahre(&mut s, &mut e, frueh_block - 1, 480, 480, &mut n);
        assert!(aus[0] != 0.0, "der Bus läuft und gibt Ton aus");
        assert_eq!(
            stand.ausgleich.load(Ordering::Relaxed),
            1,
            "bei Reserve null muss der Regler im Frühfenster einen Frame wiederholen"
        );
        assert_eq!(
            stand.unterlauf.load(Ordering::Relaxed),
            0,
            "der wiederholte Frame spart einen — der Block kommt ganz aus dem Ring"
        );
    }

    /// Treibt den Bus vom Sender her: Je Block schreibt der Master 480
    /// Frames, dann liest der Leser 480. Gibt den grössten Vorrat vor dem
    /// Lesen zurück.
    fn sender_getrieben(
        s: &mut BusSender,
        e: &mut BusEmpfaenger,
        bloecke: usize,
        n: &mut usize,
    ) -> usize {
        let mut aus = vec![0.0f32; 480 * 2];
        let mut hoechster = 0;
        for _ in 0..bloecke {
            s.schreibe(&block(*n, 480));
            *n += 480;
            hoechster = hoechster.max(e.vorrat());
            e.fuelle(&mut aus);
        }
        hoechster
    }

    /// Setzt das Bus-Gerät aus, trägt die Notbremse den Rückstau ab — und
    /// zwar nach spätestens zwei Fenstern.
    ///
    /// 100 ms Aussetzer sind zehn Blöcke des Masters auf einmal im Ring. Der Regler
    /// misst den Zuwachs als „Schub" des Senders.
    #[test]
    fn ein_aussetzen_des_busgeraets_wird_von_der_notbremse_abgetragen() {
        let (mut s, mut e, stand) = ringe(SR);
        let mut n = 0usize;
        // Zwölf Sekunden Normalbetrieb: eingeschwungen auf 960, nichts weggeworfen.
        let ruhig = sender_getrieben(&mut s, &mut e, 1_200, &mut n);
        assert_eq!(ruhig, 960, "480 gegen 480 steht auf 20 ms");
        assert_eq!(stand.ueberlauf.load(Ordering::Relaxed), 0);

        // Der Leser setzt 100 ms aus: Der Master hat zehn Blöcke mehr geschrieben.
        s.schreibe(&block(n, 4_800));
        n += 4_800;

        // Nach zwei Fenstern plus ein paar Blöcken (2 × 256 + 10) ist die
        // Notbremse wieder scharf und hat den Rückstau abgetragen.
        let danach = sender_getrieben(&mut s, &mut e, 2 * 256 + 10, &mut n);
        assert!(
            danach >= 5_700,
            "Kontrolle: Der Rückstau muss überhaupt dagewesen sein ({danach})"
        );
        let rest = sender_getrieben(&mut s, &mut e, 1, &mut n);
        assert!(
            rest <= 3_000,
            "nach zwei Fenstern muss die Notbremse gegriffen haben: Vorrat {rest} Frames"
        );
        assert!(
            stand.ueberlauf.load(Ordering::Relaxed) >= 3 * 1_440,
            "die Notbremse wirft je Aufruf höchstens Ziel plus Block (1440) weg"
        );
        // Ein Aussetzer im Betrieb ist ein Überlauf, kein Einschwingen: Das Einschwingen
        // ist seit elf Sekunden vorbei.
        assert_eq!(
            stand.notbremse.load(Ordering::Relaxed),
            stand.ueberlauf.load(Ordering::Relaxed),
            "der Rückstau ging über die Notbremse"
        );
        assert_eq!(
            stand.einschwingen.load(Ordering::Relaxed),
            0,
            "nichts davon darf als Anlauf gelten"
        );
        // Und weiter geht es ohne Unterlauf; der Ausgleich trägt den Rest ab.
        let spaeter = sender_getrieben(&mut s, &mut e, 1_500, &mut n);
        assert!(spaeter <= 1_500, "der Rest wird abgetragen: {spaeter}");
        assert_eq!(stand.unterlauf.load(Ordering::Relaxed), 0);
    }

    /// Ein grosser erster Block hebt den Bedarf nicht für immer. WASAPI fordert
    /// beim allerersten Aufruf den ganzen, noch leeren Puffer (cpal:
    /// `max_frames_in_buffer − padding`), hier 960 statt 480 Frames.
    #[test]
    fn ein_grosser_erster_block_hebt_den_bedarf_nicht_fuer_immer() {
        let (mut s, mut e, stand) = ringe(SR);
        let mut n = 0usize;
        // Der Master hat zwei Perioden geschrieben, der erste Aufruf will 960.
        s.schreibe(&block(n, 960));
        n += 960;
        let mut gross = vec![0.0f32; 960 * 2];
        e.fuelle(&mut gross);
        assert_eq!(
            e.vorrat(),
            960,
            "Vorfüllen: 960 reichen für 960 + 960 nicht"
        );

        let anfang = sender_getrieben(&mut s, &mut e, 10, &mut n);
        assert!(
            anfang <= 1_440,
            "der grosse erste Block hebt den Bedarf nicht: 960 plus ein Senderblock, nicht {anfang}"
        );
        assert!(
            e.block_lauf <= 480,
            "im Gedächtnis steht der Leserblock, nicht der erste: {}",
            e.block_lauf
        );
        sender_getrieben(&mut s, &mut e, 8_980, &mut n);
        let ende = sender_getrieben(&mut s, &mut e, 1, &mut n);
        assert!(
            ende <= 1_250,
            "nach 90 s steht der Vorrat am Rand der Totzone: {ende} Frames"
        );
        assert_eq!(stand.unterlauf.load(Ordering::Relaxed), 0);
        assert_eq!(stand.ueberlauf.load(Ordering::Relaxed), 0);
        assert_eq!(
            stand.einschwingen.load(Ordering::Relaxed),
            0,
            "ohne Rückstau trägt das Einschwingen nichts ab"
        );
    }

    /// In `fuelle` wird nichts alloziert und nichts freigegeben — auf allen Wegen:
    /// Vorfüllen, Anlauf, Normalbetrieb, Abtragen, Wiederholen, Notbremse, Blende,
    /// Unterlauf.
    #[test]
    fn fuelle_alloziert_und_gibt_nichts_frei_auf_allen_wegen() {
        let (mut s, mut e, stand) = ringe(SR);
        let quelle = block(0, 12_000);
        let mut aus = vec![0.0f32; 480 * 2];
        let mut vorrat_vor_dem_lesen = 0usize;

        crate::haufenzaehler::nullen();
        // Läuft `bloecke` Blöcke: je `schreibe` Frames hinein, dann ein Lesen.
        let mut lauf =
            |s: &mut BusSender, e: &mut BusEmpfaenger, bloecke: usize, schreibe: usize| {
                for _ in 0..bloecke {
                    if schreibe > 0 {
                        s.schreibe(&quelle[..schreibe * 2]);
                    }
                    vorrat_vor_dem_lesen = e.vorrat();
                    e.fuelle(&mut aus);
                }
            };

        // Vorfüllen (zu wenig) und Anlauf.
        lauf(&mut s, &mut e, 1, 100);
        lauf(&mut s, &mut e, 1, 900);
        // Ein Rückstau aus dem Anlauf. Das Ende des Einschwingens trägt ihn nach 500 ms
        // ab.
        for _ in 0..5 {
            s.schreibe(&quelle[..480 * 2]);
        }
        // Normalbetrieb, dann ein hohes Band (600 Frames mehr auf einmal,
        // Reserve über der Totzone): Abtragen.
        lauf(&mut s, &mut e, 60, 480);
        lauf(&mut s, &mut e, 1, 480 + 600);
        lauf(&mut s, &mut e, 700, 480);
        let nach_abtragen = stand.ausgleich.load(Ordering::Relaxed);
        // Zwei Blöcke ohne Schreiben drücken den Vorrat auf ein tiefes Band:
        // Wiederholen.
        lauf(&mut s, &mut e, 2, 0);
        lauf(&mut s, &mut e, 700, 480);
        let nach_wiederholen = stand.ausgleich.load(Ordering::Relaxed);
        // Ein Rückstau von 5000 Frames: Die Notbremse greift nach dem Verfall
        // des Schubs.
        lauf(&mut s, &mut e, 1, 5_000);
        lauf(&mut s, &mut e, 900, 480);
        // Der Sender verstummt: Unterlauf.
        lauf(&mut s, &mut e, 6, 0);
        let rufe = crate::haufenzaehler::rufe();
        let freigegeben = crate::haufenzaehler::freigegeben();

        assert_eq!(rufe, 0, "kein einziger Haufenaufruf im Callback");
        assert_eq!(freigegeben, 0, "und nichts freigegeben");
        // Kontrolle: Die Wege sind wirklich gelaufen, sonst bewiese die Null
        // nichts.
        //
        // Die erste hängt am grössten Senderblock vor dem Ende des Einschwingens: Nur
        // was über Bedarf, Totzone und diesem Block steht, gilt dort als Rückstau.
        assert!(
            stand.einschwingen.load(Ordering::Relaxed) > 0 && e.eingeschwungen,
            "das Ende des Einschwingens ist nicht gelaufen"
        );
        assert!(e.blenden > 0, "die Blende ist nicht gelaufen");
        assert!(nach_abtragen > 0, "Abtragen ist nicht gelaufen");
        assert!(
            nach_wiederholen > nach_abtragen,
            "Wiederholen ist nicht gelaufen"
        );
        assert!(
            stand.ueberlauf.load(Ordering::Relaxed) > 0,
            "Notbremse nicht gelaufen"
        );
        assert!(
            stand.unterlauf.load(Ordering::Relaxed) > 0,
            "Unterlauf nicht gelaufen"
        );
        assert!(vorrat_vor_dem_lesen < 480, "der Ring ist am Ende leer");
    }

    /// Ein Eingriff, den das Anlaufmodell sieht: wann (Frames nach dem ersten
    /// Block des Bus-Geräts) und wie viele Frames der Leser verworfen hat.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ProbeEingriff {
        nach_erstem_block: usize,
        frames: u64,
    }

    #[derive(Debug)]
    struct ProbeAnlaufbeleg {
        /// Eingriffe des Lesers mit Zeitpunkt — Notbremse und Ende des
        /// Einschwingens, gleich in welchem Zähler sie stehen.
        eingriffe: Vec<ProbeEingriff>,
        /// Was der Sender bei vollem Ring verwarf (ein später erster Aufruf).
        sender: u64,
        unterlauf: u64,
    }

    /// Der kalte Anlauf eines zweiten Streams als Zeitmodell.
    ///
    /// Zwei gleich schnelle Uhren. Der Master schreibt bei Frame 0 seinen ersten Block
    /// `erster_master` (unter WASAPI den ganzen, noch leeren Puffer) und danach je 480
    /// Frames alle 480 Frames; das Bus-Gerät fordert seinen ersten Block `erster_block`
    /// erst bei Frame `erster` (Geräteanlauf), den zweiten `pause` Frames danach und
    /// von da an 480 je 480 Frames.
    fn fahre_anlauf(
        erster: usize,
        erster_block: usize,
        pause: usize,
        sekunden: usize,
        vorlage: bool,
        erster_master: usize,
        alte_senderregel: bool,
    ) -> (ProbeAnlaufbeleg, BusEmpfaenger, Arc<BusStand>) {
        let (mut s, mut e, stand) = ringe(SR);
        if vorlage {
            e.mass.einschwingen = usize::MAX;
        }
        let dauer = SR as usize * sekunden;
        let mut naechster_master = 0usize;
        let mut naechster_bus = erster;
        let mut n = 0usize;
        let mut aufrufe = 0usize;
        let mut aus_gross = vec![0.0f32; erster_block * 2];
        let mut aus = vec![0.0f32; 480 * 2];
        let mut beleg = ProbeAnlaufbeleg {
            eingriffe: Vec::new(),
            sender: 0,
            unterlauf: 0,
        };
        while naechster_bus < dauer {
            while naechster_master <= naechster_bus {
                let vor = verworfen_b(&stand);
                let groesse = if naechster_master == 0 {
                    erster_master
                } else {
                    480
                };
                s.schreibe(&block_werte(n, groesse));
                if alte_senderregel && naechster_master == 0 {
                    stand
                        .sender_block
                        .fetch_max(groesse as u32, Ordering::Relaxed);
                }
                beleg.sender += verworfen_b(&stand) - vor;
                n += groesse;
                naechster_master += 480;
            }
            let vor = verworfen_b(&stand);
            if aufrufe == 0 {
                e.fuelle(&mut aus_gross);
                if vorlage {
                    e.block_lauf = e.block_lauf.max(erster_block);
                }
            } else {
                e.fuelle(&mut aus);
            }
            let weg = verworfen_b(&stand) - vor;
            if weg > 0 {
                beleg.eingriffe.push(ProbeEingriff {
                    nach_erstem_block: naechster_bus - erster,
                    frames: weg,
                });
            }
            naechster_bus += if aufrufe == 0 { pause } else { 480 };
            aufrufe += 1;
        }
        beleg.unterlauf = stand.unterlauf.load(Ordering::Relaxed);
        (beleg, e, stand)
    }

    /// Wie `block`, aber für das Anlaufmodell: Die Werte sind gleichgültig,
    /// nur nicht null (die Frame-Nummer als f32 wird nach 2^24 ungenau, und
    /// das Modell prüft keine Reihenfolge).
    fn block_werte(von: usize, frames: usize) -> Vec<f32> {
        let mut v = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let w = ((von + i) % 1000 + 1) as f32;
            v.push(w);
            v.push(-w);
        }
        v
    }

    /// Die Anlaufmatrix: Wann ruft das Bus-Gerät zum ersten Mal (ms nach dem Master),
    /// wie gross ist sein erster Block, wann der zweite (Frames danach)?
    const PROBE_ERSTER_MS: [usize; 9] = [0, 20, 50, 80, 100, 150, 200, 250, 300];
    const PROBE_ERSTER_BLOCK: [usize; 2] = [480, 1056];
    const PROBE_PAUSE: [usize; 4] = [480, 1056, 2400, 4800];
    const PROBE_ERSTER_MASTER: [usize; 4] = [480, 1056, 2112, 2880];

    /// Mit dem Einschwingen: in keinem der 72 Muster ein Eingriff nach der ersten
    /// Sekunde, kein Überlauf, kein Unterlauf, und der Vorrat steht am Ende im
    /// gewöhnlichen Band (höchstens Bedarf + Totzone + Senderblock).
    ///
    /// Der leere WASAPI-Puffer des Masters ist ein Rückstau aus dem Anlauf, kein
    /// Senderblock.
    #[test]
    fn ein_kalter_anlauf_wirft_im_betrieb_nichts_mehr_weg() {
        let mut vorlage_spaet = 0usize;
        let mut mit_rueckstau = 0usize;
        let mut alte_senderregel_verfehlt = 0usize;
        for erster_master in PROBE_ERSTER_MASTER {
            for erster_ms in PROBE_ERSTER_MS {
                for erster_block in PROBE_ERSTER_BLOCK {
                    for pause in PROBE_PAUSE {
                        let erster = erster_ms * 48 + 137;
                        let fall = format!(
                            "Master {erster_master}, erster {erster_ms} ms, Block {erster_block}, Pause {pause}"
                        );

                        if erster_master == 480 {
                            let (alt, _, _) = fahre_anlauf(
                                erster,
                                erster_block,
                                pause,
                                14,
                                true,
                                erster_master,
                                false,
                            );
                            let spaet: Vec<_> = alt
                                .eingriffe
                                .iter()
                                .filter(|g| g.nach_erstem_block >= SR as usize)
                                .collect();
                            if !spaet.is_empty() {
                                vorlage_spaet += 1;
                                assert!(
                                    spaet.iter().all(|g| g.frames == 1440
                                        && (5 * SR as usize..6 * SR as usize)
                                            .contains(&g.nach_erstem_block)),
                                    "{fall}: die Vorlage greift mit dem Deckel nach zwei Fenstern ein: {spaet:?}"
                                );
                            }
                        }

                        // Und mit dem Einschwingen.
                        let (neu, e, stand) = fahre_anlauf(
                            erster,
                            erster_block,
                            pause,
                            14,
                            false,
                            erster_master,
                            false,
                        );
                        let spaet: Vec<_> = neu
                            .eingriffe
                            .iter()
                            .filter(|g| g.nach_erstem_block >= SR as usize)
                            .collect();
                        assert!(spaet.is_empty(), "{fall}: Eingriff im Betrieb {spaet:?}");
                        assert_eq!(neu.unterlauf, 0, "{fall}: Unterlauf");
                        assert_eq!(
                            stand.ueberlauf.load(Ordering::Relaxed),
                            0,
                            "{fall}: Überlauf"
                        );
                        assert_eq!(stand.notbremse.load(Ordering::Relaxed), 0, "{fall}");
                        assert!(e.eingeschwungen, "{fall}: nicht eingeschwungen");
                        assert!(
                            e.vorrat() <= 960 + 240 + 480,
                            "{fall}: Rückstau übrig, Vorrat {}",
                            e.vorrat()
                        );
                        let leser: u64 = neu.eingriffe.iter().map(|g| g.frames).sum();
                        if leser + neu.sender > 0 {
                            mit_rueckstau += 1;
                        }
                        assert_eq!(
                            stand.einschwingen.load(Ordering::Relaxed),
                            leser + neu.sender,
                            "{fall}: was Leser und Sender verwarfen, steht im Einschwingen"
                        );

                        if erster_master > 1056 {
                            let (alt, e, stand) = fahre_anlauf(
                                erster,
                                erster_block,
                                pause,
                                14,
                                false,
                                erster_master,
                                true,
                            );
                            let leser: u64 = alt.eingriffe.iter().map(|g| g.frames).sum();
                            let verfehlt = alt
                                .eingriffe
                                .iter()
                                .any(|g| g.nach_erstem_block >= SR as usize)
                                || alt.unterlauf != 0
                                || stand.ueberlauf.load(Ordering::Relaxed) != 0
                                || stand.notbremse.load(Ordering::Relaxed) != 0
                                || !e.eingeschwungen
                                || e.vorrat() > 960 + 240 + 480
                                || stand.einschwingen.load(Ordering::Relaxed) != leser + alt.sender;
                            if verfehlt {
                                alte_senderregel_verfehlt += 1;
                            }
                        }
                    }
                }
            }
        }
        // Die Kontrolle greift: Ohne Einschwingen zeigt sich der Fehler, in 47 von 72
        // Mustern.
        assert_eq!(
            vorlage_spaet, 47,
            "Muster mit Eingriff im Betrieb (Vorlage)"
        );
        assert!(
            mit_rueckstau > 0,
            "kein Muster hatte einen Rückstau — das Modell misst nichts"
        );
        assert!(
            alte_senderregel_verfehlt > 0,
            "die Vergleichsregel besteht die erweiterte Matrix — sie misst nichts"
        );
    }

    /// Ein Aussetzer im Betrieb bleibt ein Überlauf: Das Einschwingen versteckt
    /// nichts, was nach ihm geschieht. Kalter Anlauf wie am Funkkopfhörer, dann acht
    /// Sekunden Betrieb, dann liest das Bus-Gerät 100 ms lang nicht.
    #[test]
    fn ein_aussetzer_nach_dem_einschwingen_zaehlt_als_ueberlauf() {
        let (mut s, mut e, stand) = ringe(SR);
        let mut n = 0usize;
        // 200 ms Master vor dem ersten Aufruf, erster Block 1056.
        s.schreibe(&block(n, 9_600));
        n += 9_600;
        let mut gross = vec![0.0f32; 1056 * 2];
        e.fuelle(&mut gross);
        sender_getrieben(&mut s, &mut e, 800, &mut n);
        let anlauf = stand.einschwingen.load(Ordering::Relaxed);
        assert!(anlauf > 0, "der Anlauf-Rückstau steht im Einschwingen");
        assert_eq!(stand.ueberlauf.load(Ordering::Relaxed), 0);

        // Der Aussetzer: zehn Blöcke des Masters auf einmal.
        s.schreibe(&block(n, 4_800));
        n += 4_800;
        sender_getrieben(&mut s, &mut e, 2 * 256 + 20, &mut n);
        assert!(
            stand.ueberlauf.load(Ordering::Relaxed) >= 1_440,
            "der Aussetzer ist ein Überlauf"
        );
        assert_eq!(
            stand.notbremse.load(Ordering::Relaxed),
            stand.ueberlauf.load(Ordering::Relaxed)
        );
        assert_eq!(
            stand.einschwingen.load(Ordering::Relaxed),
            anlauf,
            "das Einschwingen wächst nach dem Anlauf nicht mehr"
        );
        assert_eq!(stand.unterlauf.load(Ordering::Relaxed), 0);
    }

    /// Die Lücke im Betrieb steht getrennt vom Anlauf. Ein kaltes Gerät ruft seinen
    /// zweiten Block eine Lücke nach dem ersten.
    #[test]
    fn die_luecke_im_betrieb_steht_getrennt_vom_anlauf() {
        let (mut s, mut e, stand) = ringe(SR);
        let mut n = 0usize;
        stand.melde_luecke(300_000);
        sender_getrieben(&mut s, &mut e, 10, &mut n);
        assert!(!stand.eingeschwungen.load(Ordering::Relaxed));
        stand.melde_luecke(20_000);
        assert_eq!(stand.luecke_max_us.load(Ordering::Relaxed), 300_000);
        assert_eq!(
            stand.luecke_max_betrieb_us.load(Ordering::Relaxed),
            0,
            "der Anlauf ist kein Aussetzer im Betrieb"
        );
        // 500 ms gespielt: Der Leser ist eingeschwungen.
        sender_getrieben(&mut s, &mut e, 60, &mut n);
        assert!(e.eingeschwungen && stand.eingeschwungen.load(Ordering::Relaxed));
        for luecke in [10_417, 62_500, 10_000] {
            stand.melde_luecke(luecke);
        }
        assert_eq!(stand.luecke_max_us.load(Ordering::Relaxed), 300_000);
        assert_eq!(
            stand.luecke_max_betrieb_us.load(Ordering::Relaxed),
            62_500,
            "der Aussetzer im Betrieb steht für sich"
        );
    }

    /// Ein Block aus einer Rampe: links `n · 10⁻⁴`, rechts das Negative —
    /// ein Signal, an dem jeder ausgelassene Frame als Schritt sichtbar ist.
    fn rampe(von: usize, frames: usize) -> Vec<f32> {
        let mut v = Vec::with_capacity(frames * 2);
        for i in von..von + frames {
            let w = i as f32 * 1.0e-4;
            v.push(w);
            v.push(-w);
        }
        v
    }

    /// Fährt `bloecke` Aufrufe zu 480 Frames, schreibt davor je `schreibe`
    /// Frames der Rampe und gibt den grössten Schritt zwischen zwei
    /// ausgegebenen Frames (links) zurück; `vorher` trägt den letzten Frame
    /// über die Aufrufe.
    fn rampenlauf(
        s: &mut BusSender,
        e: &mut BusEmpfaenger,
        bloecke: usize,
        schreibe: usize,
        n: &mut usize,
        vorher: &mut f32,
    ) -> f32 {
        let mut aus = vec![0.0f32; 480 * 2];
        let mut groesster = 0.0f32;
        for _ in 0..bloecke {
            if schreibe > 0 {
                s.schreibe(&rampe(*n, schreibe));
                *n += schreibe;
            }
            e.fuelle(&mut aus);
            for frame in aus.as_chunks::<2>().0 {
                groesster = groesster.max((frame[0] - *vorher).abs());
                *vorher = frame[0];
            }
        }
        groesster
    }

    /// Ein Abtrag im Lauf blendet, statt zu springen. Zwei Abträge, während der Bus
    /// spielt: das Ende des Einschwingens (ein Rückstau von fünf Masterblöcken aus dem
    /// Anlauf) und die Notbremse nach einem Aussetzer von 100 ms im Betrieb. Gespielt
    /// wird eine Rampe mit 10⁻⁴ je Frame; ein Abtrag von 1440 Frames ist ohne Blende
    /// ein Sprung von 0,144 — die Kontrolle muss ihn zeigen.
    #[test]
    fn abtragen_im_lauf_blendet_statt_zu_springen() {
        let mut schritte = Vec::new();
        for blende in [true, false] {
            let (mut s, mut e, stand) = ringe(SR);
            e.blende_aus = !blende;
            let mut n = 0usize;
            let mut vorher = 0.0f32;
            let mut groesster = 0.0f32;
            // Anlauf, dann ein Rückstau aus fünf Masterblöcken: Das Ende des
            // Einschwingens trägt ihn nach 500 ms ab, während der Bus spielt.
            for (bloecke, schreibe) in [(1, 100), (1, 900)] {
                groesster = groesster.max(rampenlauf(
                    &mut s,
                    &mut e,
                    bloecke,
                    schreibe,
                    &mut n,
                    &mut vorher,
                ));
            }
            for _ in 0..5 {
                s.schreibe(&rampe(n, 480));
                n += 480;
            }
            groesster = groesster.max(rampenlauf(&mut s, &mut e, 760, 480, &mut n, &mut vorher));
            assert!(
                e.eingeschwungen && stand.einschwingen.load(Ordering::Relaxed) > 0,
                "Kontrolle: das Ende des Einschwingens hat abgetragen"
            );
            // Ein Aussetzer: zehn Masterblöcke auf einmal. Die Notbremse trägt
            // sie zwei Fenster später ab, mitten im Betrieb.
            s.schreibe(&rampe(n, 4_800));
            n += 4_800;
            groesster = groesster.max(rampenlauf(
                &mut s,
                &mut e,
                2 * 256 + 20,
                480,
                &mut n,
                &mut vorher,
            ));
            assert!(
                stand.notbremse.load(Ordering::Relaxed) > 0,
                "Kontrolle: die Notbremse hat im Betrieb abgetragen"
            );
            assert_eq!(stand.unterlauf.load(Ordering::Relaxed), 0);
            if blende {
                assert!(e.blenden >= 2, "nur {} Blenden", e.blenden);
            } else {
                assert_eq!(e.blenden, 0);
            }
            schritte.push(groesster);
        }
        assert!(
            schritte[0] < 0.01,
            "mit Blende springt der Bus noch um {}",
            schritte[0]
        );
        assert!(
            schritte[1] > 0.1,
            "Kontrolle: ohne Blende muss der Sprung sichtbar sein ({})",
            schritte[1]
        );
    }
}
