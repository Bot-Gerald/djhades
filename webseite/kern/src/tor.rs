//! Die Ausfuhren für den AudioWorklet: Zahlen und Zeiger, sonst nichts. Alles läuft auf einem Faden; darum genügt eine
//! einfache Zelle. Texte gehen als UTF-8 durch [`hades_ablage`], den gemeinsamen Zettel.

use std::cell::UnsafeCell;
use std::sync::Arc;

use crate::audio::dsp::VERZERRER_REGLER;
use crate::audio::geraete::{self, GeraeteStimme, Kurve, kokytos_gut};
use crate::audio::klangbank::{self, BankKennung};
use crate::bahnen::{Bahn, PEGEL, Ziel};
use crate::decode::{GeteilterTrack, TrackPuffer};
use crate::studio::{Anschlag, Ereignis, SPUREN, Studio};

struct Zelle<T>(UnsafeCell<T>);
// SICHERHEIT: wasm32-unknown-unknown hat genau einen Faden.
unsafe impl<T> Sync for Zelle<T> {}

static STUDIO: Zelle<Option<Box<Studio>>> = Zelle(UnsafeCell::new(None));
static ABLAGE: Zelle<Vec<u8>> = Zelle(UnsafeCell::new(Vec::new()));
static TOENE: Zelle<Vec<i16>> = Zelle(UnsafeCell::new(Vec::new()));
/// Die Aufnahme je Spur, für neue Grenzen in derselben Datei.
static CLIPS: Zelle<Vec<(usize, GeteilterTrack)>> = Zelle(UnsafeCell::new(Vec::new()));
static INNEN: Zelle<[f64; 12]> = Zelle(UnsafeCell::new([0.0; 12]));
static GIPFEL: Zelle<[f32; SPUREN + 2]> = Zelle(UnsafeCell::new([0.0; SPUREN + 2]));

#[allow(clippy::mut_from_ref, reason = "ein Faden, siehe Zelle")]
fn mit<T>(zelle: &Zelle<T>) -> &mut T {
    // SICHERHEIT: ein Faden, und kein Ruf hält den Verweis über sein Ende hinaus.
    unsafe { &mut *zelle.0.get() }
}

fn studio() -> Option<&'static mut Studio> {
    mit(&STUDIO).as_deref_mut()
}

fn ablegen(text: impl Into<Vec<u8>>) -> usize {
    let ablage = mit(&ABLAGE);
    *ablage = text.into();
    ablage.len()
}

/// Baut das Studio für diese Rate. Nur einmal rufen.
#[unsafe(no_mangle)]
pub extern "C" fn hades_neu(fs: f32) {
    *mit(&STUDIO) = Some(Box::new(Studio::neu(if fs.is_finite() {
        fs.clamp(8_000.0, 192_000.0)
    } else {
        48_000.0
    })));
}

/// Der gemeinsame Zettel, mindestens `bytes` lang.
#[unsafe(no_mangle)]
pub extern "C" fn hades_ablage(bytes: usize) -> *mut u8 {
    let ablage = mit(&ABLAGE);
    if ablage.len() < bytes {
        ablage.resize(bytes, 0);
    }
    ablage.as_mut_ptr()
}

/// Der Gerätekatalog als JSON auf den Zettel; gibt seine Länge. Derselbe Text wie `GET /geraete` im Programm.
#[unsafe(no_mangle)]
pub extern "C" fn hades_katalog() -> usize {
    ablegen(geraete::katalog_json().to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_spuren() -> usize {
    SPUREN
}

/// Klangart nach ihrer Stelle in `klangarten` des Katalogs; eine zu große Zahl macht die Spur frei.
#[unsafe(no_mangle)]
pub extern "C" fn hades_art(spur: usize, art: usize) {
    if let Some(s) = studio() {
        s.setze_art(spur, GeraeteStimme::ALLE.get(art).copied());
    }
}

/// `platz`: die Stelle des Reglers in `parameter` seiner Klangart.
#[unsafe(no_mangle)]
pub extern "C" fn hades_wert(spur: usize, platz: usize, wert: f32) {
    if let Some(s) = studio() {
        s.setze_wert(spur, platz, wert);
    }
}

/// Der Zug einer Spur: Pegel (dB), Pan (−1 bis 1), Anteil in Raum und Echo (0 bis 1), Pumpen (dB) und der Fader des Mischers dahinter (dB).
#[unsafe(no_mangle)]
pub extern "C" fn hades_zug(
    spur: usize,
    pegel_db: f32,
    pan: f32,
    raum: f32,
    echo: f32,
    duck_db: f32,
    fader_db: f32,
) {
    if let Some(s) = studio() {
        s.setze_zug(spur, [pegel_db, pan, raum, echo, duck_db, fader_db]);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_stumm(spur: usize, an: u32) {
    if let Some(s) = studio() {
        s.setze_stumm(spur, an != 0);
    }
}

/// Das Tor des Mischers: Zu spielt die Spur weiter, und ihr Schlag löst das Pumpen weiter aus, nur hört man sie nicht.
#[unsafe(no_mangle)]
pub extern "C" fn hades_tor(spur: usize, offen: u32) {
    if let Some(s) = studio() {
        s.setze_tor(spur, offen != 0);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_gruppe(spur: usize, gruppe: u32) {
    if let Some(s) = studio() {
        s.setze_gruppe(spur, gruppe.min(255) as u8);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_schluessel(spur: u32) {
    if let Some(s) = studio() {
        s.setze_schluessel(spur.min(255) as u8);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_lautstaerke(wert: f32) {
    if let Some(s) = studio() {
        s.setze_lautstaerke(wert);
    }
}

/// Ein Regler von Raum, Echo, Pumpen oder Summe; seine Kennung steht mit `laenge` Bytes auf dem Zettel.
#[unsafe(no_mangle)]
pub extern "C" fn hades_effekt(laenge: usize, wert: f32) -> u32 {
    let ablage = mit(&ABLAGE);
    let kennung = ablage
        .get(..laenge)
        .and_then(|b| std::str::from_utf8(b).ok())
        .unwrap_or("");
    studio()
        .is_some_and(|s| s.setze_effekt(kennung, wert))
        .into()
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_tempo(bpm: f64) {
    if let Some(s) = studio() {
        s.setze_tempo(bpm);
    }
}

/// Der Platz für die Ereignisse des Musters (je 12 Bytes: Tick, Länge, Spur, Note, Stärke, Silbe).
#[unsafe(no_mangle)]
pub extern "C" fn hades_ereignisse() -> *mut Ereignis {
    studio().map_or(std::ptr::null_mut(), |s| s.ereignisse_mut().as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_muster(zahl: usize, ticks: f64) {
    if let Some(s) = studio() {
        s.setze_muster(zahl, ticks);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_starte() {
    hades_starte_bei(0.0);
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_halte() {
    if let Some(s) = studio() {
        s.halte();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_alles_aus() {
    if let Some(s) = studio() {
        s.alles_aus();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_note_an(spur: usize, note: u32, staerke: u32) {
    if let Some(s) = studio() {
        s.note_an(Anschlag {
            spur,
            note: note.min(127) as u8,
            staerke: staerke.min(127) as u8,
            rest: -1,
            silbe: 0,
            laenge: 0,
            stelle: s.stelle(),
        });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_note_aus(spur: usize, note: u32) {
    if let Some(s) = studio() {
        s.note_aus(spur, note.min(127) as u8);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_hand_weg(spur: usize) {
    if let Some(s) = studio() {
        s.hand_weg(spur);
    }
}

/// Ein Regler unter der Hand: gleitet, statt zu springen.
#[unsafe(no_mangle)]
pub extern "C" fn hades_ziehe(spur: usize, platz: usize, wert: f32) {
    if let Some(s) = studio() {
        s.ziehe_wert(spur, platz, wert);
    }
}

// ── Ein ganzes Stück ───────────────────────────────────────────────────────

/// Alles auf Anfang: keine Spuren, keine Töne, kein Nachklang, die Mischung auf den Vorgaben des Programms.
#[unsafe(no_mangle)]
pub extern "C" fn hades_grundstellung() {
    if let Some(s) = studio() {
        s.grundstellung();
    }
}

/// Rechnet die Mischung 0,4 s stumm, damit beim ersten Ton jeder Regler steht. Nach dem Umstellen, vor dem Start.
#[unsafe(no_mangle)]
pub extern "C" fn hades_schwinge_ein() {
    if let Some(s) = studio() {
        s.schwinge_ein();
    }
}

/// Wie [`hades_ereignisse`], für `zahl` Noten.
#[unsafe(no_mangle)]
pub extern "C" fn hades_platz(zahl: usize) -> *mut Ereignis {
    studio().map_or(std::ptr::null_mut(), |s| s.platz_fuer(zahl).as_mut_ptr())
}

/// Der Anfang des Zufalls einer Spur; 0: Er läuft einfach weiter.
#[unsafe(no_mangle)]
pub extern "C" fn hades_saat(spur: usize, saat: u32) {
    if let Some(s) = studio() {
        s.setze_saat(spur, saat);
    }
}

/// Der Isolator einer Spur: Faktoren für Tiefen, Mitten und Höhen; dreimal eins nimmt ihn weg.
#[unsafe(no_mangle)]
pub extern "C" fn hades_eq(spur: usize, tief: f32, mitte: f32, hoch: f32) {
    if let Some(s) = studio()
        && [tief, mitte, hoch].iter().all(|f| f.is_finite())
    {
        s.setze_eq(spur, [tief, mitte, hoch].map(|f| f.clamp(0.0, 4.0)));
    }
}

/// Der Verzerrer einer Spur. Seine neun Regler stehen als f32 auf dem Zettel, in der Reihenfolge der Tafel in `verzerrerkette.rs`:
/// splitHz, bodyDb, biteHz, distortionDb, hardness, asymmetry, toneHz, tightness, mix. Mit `an` 0 geht er weg.
#[unsafe(no_mangle)]
pub extern "C" fn hades_kette(spur: usize, an: u32) {
    let zettel = vom_zettel(VERZERRER_REGLER);
    if let Some(s) = studio() {
        let werte = <[u32; VERZERRER_REGLER]>::try_from(zettel).ok();
        let werte = werte.filter(|_| an != 0).map(|w| w.map(f32::from_bits));
        s.setze_kette(spur, werte.as_ref());
    }
}

/// Ein Regler des Verzerrers unter der Hand; `platz` wie in [`hades_kette`]. Er gleitet.
#[unsafe(no_mangle)]
pub extern "C" fn hades_kettenwert(spur: usize, platz: usize, wert: f32) {
    if let Some(s) = studio() {
        s.setze_kettenwert(spur, platz, wert);
    }
}

/// Fahrten: `worte` Zahlen zu 32 Bit auf dem Zettel, je Bahn Spur, Reglerplatz (255: Pegel), Zahl der Punkte, dann je Punkt Tick (u32) und
/// Wert (f32). Eine Spur, die hier vorkommt, verliert ihre alten; die anderen behalten ihre. Gibt die Zahl der Bahnen.
#[unsafe(no_mangle)]
pub extern "C" fn hades_fahrten(worte: usize) -> usize {
    let zettel = vom_zettel(worte);
    let Some(s) = studio() else { return 0 };
    let mut bahnen = Vec::new();
    let mut rest = zettel.as_slice();
    while let [spur, platz, zahl, dahinter @ ..] = rest {
        let worte = (*zahl as usize).saturating_mul(2).min(dahinter.len());
        let (punkte, danach) = dahinter.split_at(worte);
        rest = danach;
        let punkte = punkte
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[tick, wert]| (*tick, f32::from_bits(*wert)))
            .collect();
        let Some(art) = s.art(*spur as usize) else {
            continue;
        };
        let (platz, log, stufen) = match geraete::tafel(art).get(*platz as usize) {
            Some(r) => (*platz as u8, r.kurve == Kurve::Log, r.stufen.is_some()),
            None if *platz == u32::from(PEGEL) => (PEGEL, false, false),
            None => continue,
        };
        let ziel = Ziel {
            spur: *spur as u8,
            platz,
            log,
            stufen,
        };
        bahnen.extend(Bahn::neu(ziel, punkte));
    }
    let zahl = bahnen.len();
    s.setze_bahnen(bahnen);
    zahl
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_zurueck(spur: usize, platz: usize) {
    if let Some(s) = studio() {
        s.gib_zurueck(spur, platz);
    }
}

/// Nur diese Ticks laufen rund, auch mitten im Lauf; ohne Länge läuft wieder das ganze Stück. `einmal`: Am Ende des Stücks ist Schluss.
#[unsafe(no_mangle)]
pub extern "C" fn hades_kreis(von: f64, bis: f64, einmal: u32) {
    if let Some(s) = studio() {
        s.setze_kreis(von, bis);
        s.setze_einmal(einmal != 0);
    }
}

/// Startet mitten im Stück. Läuft es schon, springt es dorthin.
#[unsafe(no_mangle)]
pub extern "C" fn hades_starte_bei(tick: f64) {
    if let Some(s) = studio() {
        s.starte(tick);
    }
}

/// Ob der Lauf läuft. Ein Stück mit `einmal` hält am Ende von selbst an.
#[unsafe(no_mangle)]
pub extern "C" fn hades_laeuft() -> u32 {
    studio().is_some_and(|s| s.laeuft()).into()
}

/// Echtzeit: rechnet `n` Frames (höchstens 128) und gibt die linke Seite; die rechte gibt [`hades_rechts`].
#[unsafe(no_mangle)]
pub extern "C" fn hades_rechne(n: usize) -> *const f32 {
    let Some(s) = studio() else {
        return std::ptr::null();
    };
    s.rechne(n);
    s.links.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_rechts() -> *const f32 {
    studio().map_or(std::ptr::null(), |s| s.rechts.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_lage() -> f64 {
    studio().map_or(0.0, |s| s.lage())
}

/// Welche Spur im Fenster `platz` (0 bis 5) zu sehen ist; 254 ist die Summe, jede andere zu große Zahl schließt es.
#[unsafe(no_mangle)]
pub extern "C" fn hades_schau(platz: usize, spur: usize) {
    if let Some(s) = studio()
        && let Some(f) = s.fenster.get_mut(platz)
    {
        *f = spur;
    }
}

/// Der Ton des Fensters `platz` in diesem Block: 128 Frames, links und rechts verschachtelt.
#[unsafe(no_mangle)]
pub extern "C" fn hades_gesehen(platz: usize) -> *const f32 {
    studio()
        .and_then(|s| s.gesehen.get(platz))
        .map_or(std::ptr::null(), |f| f.as_ptr().cast())
}

#[unsafe(no_mangle)]
pub extern "C" fn hades_gipfel() -> *const f32 {
    let aus = mit(&GIPFEL);
    if let Some(s) = studio() {
        *aus = std::mem::replace(&mut s.gipfel, [0.0; SPUREN + 2]);
    }
    aus.as_ptr()
}

/// Was das Gerät dieser Spur gerade rechnet, zehn Werte wie im Messbild: Filter, Hülle, Filterhülle, LFO, Ton, Anschläge,
/// Alter, drei eigene. Dahinter die Zahl der klingenden Töne.
#[unsafe(no_mangle)]
pub extern "C" fn hades_innen(spur: usize) -> *const f64 {
    let aus = mit(&INNEN);
    if let Some(s) = studio() {
        let i = s.innen(spur);
        *aus = [
            i.filter_hz.into(),
            i.huelle.into(),
            i.filterhuelle.into(),
            i.lfo.into(),
            i.ton_hz.into(),
            i.anschlaege.into(),
            i.seit_s.into(),
            i.eigen[0].into(),
            i.eigen[1].into(),
            i.eigen[2].into(),
            s.klingende() as f64,
            0.0,
        ];
    }
    aus.as_ptr()
}

/// Rechnet die Wellentafeln von Phlegethon. Braucht Rechenzeit: vor dem ersten Ton rufen, nie mitten im Klingen.
#[unsafe(no_mangle)]
pub extern "C" fn hades_tafeln() {
    geraete::wellentafeln_bereiten();
}

/// Platz für `n` Töne einer Klangbank oder Aufnahme.
#[unsafe(no_mangle)]
pub extern "C" fn hades_toene(n: usize) -> *mut i16 {
    let t = mit(&TOENE);
    *t = vec![0; n];
    t.as_mut_ptr()
}

/// Nimmt die Töne von [`hades_toene`] als Klangbank `bank`; ihr Kopf (`bank.json`) steht mit `kopf` Bytes auf dem Zettel.
/// Gibt 0 oder die Länge des Fehlersatzes, der dann auf dem Zettel steht.
#[unsafe(no_mangle)]
pub extern "C" fn hades_bank(bank: usize, kopf: usize) -> usize {
    let toene = std::mem::take(mit(&TOENE));
    let Some(k) = BankKennung::ALLE.get(bank).copied() else {
        return ablegen("Diese Klangbank gibt es nicht.");
    };
    let text = mit(&ABLAGE).get(..kopf).unwrap_or(&[]).to_vec();
    match klangbank::lege_hin(k, &text, toene) {
        Ok(()) => 0,
        Err(satz) => ablegen(satz),
    }
}

/// Bereitet den Chor für Kokytos vor, wenn seine Bank liegt.
#[unsafe(no_mangle)]
pub extern "C" fn hades_traeger() {
    klangbank::traeger_bereiten();
}

/// Nimmt die Töne von [`hades_toene`] als Aufnahme einer Kokytos-Spur, in gleich viele Schnipsel geteilt, und zerlegt die
/// Stimme darin, wenn `stimme` gesetzt ist. Gibt 0 oder die Länge des Fehlersatzes.
#[unsafe(no_mangle)]
pub extern "C" fn hades_aufnahme(
    spur: usize,
    kanaele: u32,
    rate: u32,
    grenzen: usize,
    stimme: u32,
) -> usize {
    let toene = std::mem::take(mit(&TOENE));
    let kanaele = kanaele.clamp(1, 2) as u16;
    let grenzen = vom_zettel(grenzen);
    let Some(s) = studio() else {
        return ablegen("Das Studio fehlt.");
    };
    let pcm = toene.iter().map(|x| f32::from(*x) / 32_768.0).collect();
    let puffer = Arc::new(TrackPuffer::neu(pcm, kanaele, rate));
    match kokytos_gut::mit_gut(&puffer, &grenzen, s.rate()) {
        Ok(mit_) => {
            let Some(gut) = mit_.schnipselgut() else {
                return ablegen("Die Aufnahme ist leer.");
            };
            if stimme != 0 {
                gut.bereite_stimme();
            }
            s.setze_gut(spur, Arc::clone(gut));
            let clips = mit(&CLIPS);
            clips.retain(|(i, _)| *i != spur);
            clips.push((spur, mit_));
            0
        }
        Err(satz) => ablegen(satz),
    }
}

/// Die ersten `zahl` Zahlen auf dem Zettel.
fn vom_zettel(zahl: usize) -> Vec<u32> {
    mit(&ABLAGE)
        .get(..zahl * 4)
        .unwrap_or(&[])
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect()
}

/// Dieselbe Aufnahme mit anderen Grenzen, solange eine Hand daran zieht: Die Welle und die zerlegte Stimme bleiben. Gibt 1,
/// wenn auf der Spur eine Aufnahme liegt.
#[unsafe(no_mangle)]
pub extern "C" fn hades_grenzen(spur: usize, zahl: usize) -> u32 {
    let grenzen = vom_zettel(zahl);
    let (Some(s), Some((_, clip))) = (studio(), mit(&CLIPS).iter_mut().find(|(i, _)| *i == spur))
    else {
        return 0;
    };
    let Some(neu) = kokytos_gut::mit_grenzen(clip, &grenzen) else {
        return 0;
    };
    if let Some(gut) = neu.schnipselgut() {
        s.setze_gut(spur, Arc::clone(gut));
    }
    *clip = neu;
    1
}

// ── Das Messwerk (eigene Instanz in einem Web Worker) ──────────────────────

use crate::messwerk::{BYTES, Messwerk};

static MESSWERK: Zelle<Option<Box<Messwerk>>> = Zelle(UnsafeCell::new(None));

fn messwerk() -> Option<&'static mut Messwerk> {
    mit(&MESSWERK).as_deref_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn mess_neu(rate: u32) {
    *mit(&MESSWERK) = Some(Box::new(Messwerk::neu(rate)));
}

/// Platz für verschachtelten Stereoton, höchstens 4096 Frames.
#[unsafe(no_mangle)]
pub extern "C" fn mess_ton() -> *mut f32 {
    messwerk().map_or(std::ptr::null_mut(), |m| m.ton.as_mut_ptr())
}

/// Vierzehn f64 zu diesem Ton, siehe [`Messwerk::nimm`].
#[unsafe(no_mangle)]
pub extern "C" fn mess_werte() -> *mut f64 {
    messwerk().map_or(std::ptr::null_mut(), |m| m.werte.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn mess_waehle(platz: usize, kode: u32) {
    if let Some(m) = messwerk() {
        m.waehle(platz, kode);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mess_nimm(platz: usize, frames: usize) {
    if let Some(m) = messwerk() {
        m.nimm(platz, frames.min(4_096));
    }
}

/// Ein Messbild von [`mess_bytes`] Bytes, Aufbau wie `/abgriff` im Programm.
#[unsafe(no_mangle)]
pub extern "C" fn mess_bild(platz: usize, bilder: u32) -> *const u8 {
    let Some(m) = messwerk() else {
        return std::ptr::null();
    };
    m.rechne(platz, bilder);
    m.bild.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn mess_bytes() -> usize {
    BYTES
}
