//! Welche Klangbank im Arbeitsspeicher wach liegt. Eine Bank ist bis zu 200 MB groß; geladen und wach ist sie nur, solange
//! jemand sie braucht:
//!
//! - Das offene Stück ([`setze_bedarf`]): Eine Spur mit mindestens einer Note spielt sie.
//! - Die Hand ([`wuensche`], [`fasse_an`], [`bleibt_dran`]): eine Spur gewählt, ihr Gerät offen, eine Taste, ein Regler.
//!   Das gilt [`FRIST_S`] lang.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::{
    BANK_ZAHL, BankKennung, LADER, REGISTER, es_laedt, hole, ist_gescheitert, sperre, wuensche,
};
use crate::audio::MAX_STIMMEN;
use crate::commands::SEQ_ADRESSEN;

/// So lange bleibt eine Bank nach dem letzten Ton oder Wunsch wach, auch wenn das Stück sie nicht spielt: Wer zwischen zwei
/// Stücken hin und her geht, wartet nicht.
const FRIST_S: u32 = 60;
/// So lange bleibt die Bank des offenen Stücks wach, wenn nichts klingt und niemand etwas anfasst.
const RUHE_S: u32 = 2 * 3600;
/// So oft sieht die Wache nach und liest von jeder Seite einer wachen Bank einen Wert. Windows lagert aus, was lange
/// niemand liest, und der nächste Zugriff wäre der erste Akkord im Callback.
const ABSTAND: Duration = Duration::from_secs(20);
/// Zwischen dem letzten Block, der eine Bank bekommen kann, und ihrer Freigabe.
const GNADE: Duration = Duration::from_secs(1);

/// Nicht im Speicher.
const FEHLT: u8 = 0;
/// Der Tonfaden darf sie lesen.
const WACH: u8 = 1;
/// Kein neuer Block bekommt sie mehr, ein laufender liest sie zu Ende.
const GEHT: u8 = 2;
/// Im Speicher, aber nicht im Arbeitssatz.
const SCHLAEFT: u8 = 3;

/// Eine Menge von Klangbänken.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bankmenge(u16);

const _: () = assert!(BANK_ZAHL <= u16::BITS as usize);

impl Bankmenge {
    pub fn hat(self, k: BankKennung) -> bool {
        self.0 & (1 << k as u16) != 0
    }

    pub fn mit(self, k: BankKennung) -> Self {
        Self(self.0 | (1 << k as u16))
    }

    pub fn und(self, andere: Self) -> Self {
        Self(self.0 | andere.0)
    }

    pub fn ohne(self, andere: Self) -> Self {
        Self(self.0 & !andere.0)
    }

    pub fn iter(self) -> impl Iterator<Item = BankKennung> {
        BankKennung::ALLE.into_iter().filter(move |k| self.hat(*k))
    }
}

impl FromIterator<BankKennung> for Bankmenge {
    fn from_iter<I: IntoIterator<Item = BankKennung>>(baenke: I) -> Self {
        baenke.into_iter().fold(Self::default(), Self::mit)
    }
}

/// Was ein Sequenzer an Klangbänken braucht (`projekt::geraete::bankbedarf`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bankbedarf {
    /// Was sein Stück spielt: Jede dieser Bänke hat mindestens eine Note.
    pub stueck: Bankmenge,
    /// Je Stimme, was sie in irgendeinem Muster spielen könnte. Das braucht, wer sie anfasst.
    pub je_stimme: Vec<Bankmenge>,
}

/// Wer wach ist und wer es sein will. Atome, damit der Callback ohne Sperre fragen kann.
pub(super) struct Wache {
    /// Geschrieben wird er nur unter [`LADER`].
    stand: [AtomicU8; BANK_ZAHL],
    /// Setzt der Callback, wenn ein Ton aus der Bank klingt; die Runde nimmt es zurück.
    klingt: [AtomicBool; BANK_ZAHL],
    gebraucht: [AtomicU32; BANK_ZAHL],
    /// Erhöht wird unter [`LADER`].
    gehalten: [AtomicU32; BANK_ZAHL],
    /// Bänke, die ein Ton verlangt hat und nicht bekam.
    verlangt: AtomicU16,
    stueck: [AtomicU16; SEQ_ADRESSEN],
    stimmen: [[AtomicU16; MAX_STIMMEN]; SEQ_ADRESSEN],
}

/// Was eine Runde mit einer Bank tut; in den Tests schreibt es nur mit.
pub(super) trait Haende {
    fn beruehre(&mut self, k: BankKennung);
    fn gib_frei(&mut self, k: BankKennung);
    /// Wartet, bis jeder Tonblock zu Ende ist, der die Bank noch bekommen hat.
    fn warte(&mut self);
}

impl Wache {
    pub(super) const fn neu() -> Self {
        Self {
            stand: [const { AtomicU8::new(FEHLT) }; BANK_ZAHL],
            klingt: [const { AtomicBool::new(false) }; BANK_ZAHL],
            gebraucht: [const { AtomicU32::new(0) }; BANK_ZAHL],
            gehalten: [const { AtomicU32::new(0) }; BANK_ZAHL],
            verlangt: AtomicU16::new(0),
            stueck: [const { AtomicU16::new(0) }; SEQ_ADRESSEN],
            stimmen: [const { [const { AtomicU16::new(0) }; MAX_STIMMEN] }; SEQ_ADRESSEN],
        }
    }

    /// Callback: ob ein Ton diese Bank jetzt lesen darf. Atomare Lesungen; geschrieben wird nur, was sich ändert, so
    /// bleibt die Speicherzeile im Zwischenspeicher aller Kerne.
    #[inline]
    pub(super) fn gib_aus(&self, k: BankKennung) -> bool {
        let (Some(stand), Some(klingt)) = (self.stand.get(k as usize), self.klingt.get(k as usize))
        else {
            return false;
        };
        if stand.load(Ordering::Acquire) != WACH {
            let bit = 1 << k as u16;
            if self.verlangt.load(Ordering::Relaxed) & bit == 0 {
                self.verlangt.fetch_or(bit, Ordering::Relaxed);
            }
            return false;
        }
        if !klingt.load(Ordering::Relaxed) {
            klingt.store(true, Ordering::Relaxed);
        }
        true
    }

    pub(super) fn ist_wach(&self, k: BankKennung) -> bool {
        self.stand[k as usize].load(Ordering::SeqCst) == WACH
    }

    /// Merkt sich, dass sie gebraucht wird, und sagt, ob sie schon wach ist. Erst merken, dann fragen: Die Runde schreibt
    /// erst den Stand und fragt dann nach dem Gebrauch, also sieht immer einer den anderen.
    pub(super) fn merke_gebrauch(&self, k: BankKennung, jetzt: u32) -> bool {
        self.gebraucht[k as usize].store(jetzt, Ordering::SeqCst);
        self.ist_wach(k)
    }

    /// Unter [`LADER`]: Diese geladene Bank ist ab jetzt wach.
    pub(super) fn wecke(
        &self,
        k: BankKennung,
        jetzt: u32,
        halten: bool,
        hole_zurueck: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        self.gebraucht[k as usize].store(jetzt, Ordering::SeqCst);
        if self.stand[k as usize].load(Ordering::SeqCst) == SCHLAEFT {
            hole_zurueck()?;
        }
        if halten {
            self.gehalten[k as usize].fetch_add(1, Ordering::SeqCst);
        }
        self.stand[k as usize].store(WACH, Ordering::SeqCst);
        Ok(())
    }

    fn bleibt(&self, k: BankKennung, jetzt: u32) -> bool {
        let her = jetzt.saturating_sub(self.gebraucht[k as usize].load(Ordering::SeqCst));
        let im_stueck = || {
            self.stueck
                .iter()
                .any(|s| Bankmenge(s.load(Ordering::SeqCst)).hat(k))
        };
        her < FRIST_S
            || self.gehalten[k as usize].load(Ordering::SeqCst) > 0
            || (her < RUHE_S && im_stueck())
    }

    /// Eine Runde: Was niemand mehr braucht, wird freigegeben, was wach bleibt, bleibt warm. Gibt zurück, ob noch eine
    /// Bank wach ist.
    pub(super) fn runde(&self, jetzt: u32, lader: &Mutex<()>, haende: &mut impl Haende) -> bool {
        let mut gehen = Bankmenge::default();
        {
            let _einer = sperre(lader);
            for k in BankKennung::ALLE {
                if self.klingt[k as usize].swap(false, Ordering::Relaxed) {
                    self.gebraucht[k as usize].store(jetzt, Ordering::SeqCst);
                }
                if !self.ist_wach(k) || self.bleibt(k, jetzt) {
                    continue;
                }
                self.stand[k as usize].store(GEHT, Ordering::SeqCst);
                if self.bleibt(k, jetzt) {
                    // Ein Wunsch genau dazwischen hat sie noch wach gesehen.
                    self.stand[k as usize].store(WACH, Ordering::SeqCst);
                } else {
                    gehen = gehen.mit(k);
                }
            }
        }
        if gehen != Bankmenge::default() {
            haende.warte();
            let _einer = sperre(lader);
            for k in gehen.iter() {
                let stand = &self.stand[k as usize];
                if stand.load(Ordering::SeqCst) != GEHT {
                    continue;
                }
                if self.klingt[k as usize].load(Ordering::Relaxed) || self.bleibt(k, jetzt) {
                    stand.store(WACH, Ordering::SeqCst);
                } else {
                    stand.store(SCHLAEFT, Ordering::SeqCst);
                    haende.gib_frei(k);
                }
            }
        }
        let mut wach = false;
        for k in BankKennung::ALLE.into_iter().filter(|k| self.ist_wach(*k)) {
            haende.beruehre(k);
            wach = true;
        }
        wach
    }

    /// Welche Bänke wach und welche freigegeben sind.
    fn lage(&self) -> (Bankmenge, Bankmenge) {
        let mit = |was: u8| -> Bankmenge {
            BankKennung::ALLE
                .into_iter()
                .filter(|k| self.stand[*k as usize].load(Ordering::SeqCst) == was)
                .collect()
        };
        (mit(WACH), mit(SCHLAEFT))
    }

    /// Merkt sich den Bedarf eines Sequenzers. Was sein Stück bis eben spielte, gilt als bis eben gebraucht: Es bleibt noch
    /// [`FRIST_S`] wach.
    fn setze_bedarf(&self, adresse: usize, bedarf: &Bankbedarf, jetzt: u32) {
        let (Some(stueck), Some(stimmen)) = (self.stueck.get(adresse), self.stimmen.get(adresse))
        else {
            return;
        };
        let bisher = Bankmenge(stueck.swap(bedarf.stueck.0, Ordering::SeqCst));
        for k in bisher.ohne(bedarf.stueck).iter() {
            self.merke_gebrauch(k, jetzt);
        }
        for (i, ziel) in stimmen.iter().enumerate() {
            let baenke = bedarf.je_stimme.get(i).copied().unwrap_or_default();
            ziel.store(baenke.0, Ordering::Relaxed);
        }
    }

    fn der_stimme(&self, adresse: usize, stimme: usize) -> Bankmenge {
        self.stimmen
            .get(adresse)
            .and_then(|s| s.get(stimme))
            .map_or(Bankmenge::default(), |b| {
                Bankmenge(b.load(Ordering::Relaxed))
            })
    }

    /// Was dieser Bedarf zu laden verlangt: was das Stück spielt.
    fn neu_verlangt(
        &self,
        adresse: usize,
        bedarf: &Bankbedarf,
        im_selben_stueck: bool,
    ) -> Bankmenge {
        if !im_selben_stueck {
            return bedarf.stueck;
        }
        let nichts = Bankmenge::default();
        let bisher = (0..MAX_STIMMEN).fold(nichts, |m, i| m.und(self.der_stimme(adresse, i)));
        let jetzt = bedarf.je_stimme.iter().fold(nichts, |m, b| m.und(*b));
        bedarf.stueck.und(jetzt.ohne(bisher))
    }
}

/// Der eine Stand dieses Prozesses.
pub(super) static WACHE: Wache = Wache::neu();
/// Der Faden der Wache.
static FADEN: OnceLock<std::thread::Thread> = OnceLock::new();

pub(super) fn sekunden() -> u32 {
    static BEGINN: OnceLock<Instant> = OnceLock::new();
    BEGINN.get_or_init(Instant::now).elapsed().as_secs() as u32
}

/// Steuerpfad: stösst an, was dieser Bedarf verlangt, und kehrt sofort zurück. So früh wie möglich rufen: Das Laden läuft
/// neben allem Weiteren her.
pub fn lade_fuer(adresse: usize, bedarf: &Bankbedarf, im_selben_stueck: bool) {
    for k in WACHE.neu_verlangt(adresse, bedarf, im_selben_stueck).iter() {
        wuensche(k);
    }
}

/// Steuerpfad: Ab jetzt spielt dieser Sequenzer (`Seqadresse::index`) das.
pub fn setze_bedarf(adresse: usize, bedarf: &Bankbedarf) {
    WACHE.setze_bedarf(adresse, bedarf, sekunden());
}

/// Steuerpfad: Jemand nimmt diese Stimme in die Hand (gewählt, ihr Gerät geöffnet). Ihre Bänke werden wach.
pub fn fasse_an(adresse: usize, stimme: usize) {
    for k in WACHE.der_stimme(adresse, stimme).iter() {
        wuensche(k);
    }
}

/// Steuerpfad: Er hat sie noch in der Hand (eine Taste, das Gerät ist weiter offen). Anders als [`fasse_an`] versucht das eine
/// gescheiterte Bank nicht jedes Mal von vorn.
pub fn bleibt_dran(adresse: usize, stimme: usize) {
    let baenke = WACHE.der_stimme(adresse, stimme);
    for k in baenke.iter().filter(|k| !ist_gescheitert(*k)) {
        wuensche(k);
    }
}

/// Geladen wird nacheinander. Das Schlagwerk trägt den ersten Schlag und ist in dreißig Millisekunden da: Es kommt zuerst.
pub(super) fn nach_dringlichkeit(baenke: Bankmenge) -> impl Iterator<Item = BankKennung> {
    let spaeter = baenke.ohne(Bankmenge::default().mit(BankKennung::Schlagwerk));
    baenke.ohne(spaeter).iter().chain(spaeter.iter())
}

/// Steuerpfad: Dieser Sequenzer fängt an zu spielen. Nach langer Ruhe schlafen auch die Bänke des offenen Stücks.
pub fn es_geht_los(adresse: usize) {
    let stueck = WACHE
        .stueck
        .get(adresse)
        .map_or(0, |s| s.load(Ordering::SeqCst));
    for k in nach_dringlichkeit(Bankmenge(stueck)) {
        wuensche(k);
    }
}

/// Steuerpfad, viermal je Sekunde aus dem Wachhund des Tonstroms. Eine gescheiterte bleibt es, bis jemand sie wieder wünscht.
pub fn sieh_nach() {
    if WACHE.verlangt.load(Ordering::Relaxed) == 0 {
        return;
    }
    let verlangt = Bankmenge(WACHE.verlangt.swap(0, Ordering::Relaxed));
    for k in verlangt.iter().filter(|k| !ist_gescheitert(*k)) {
        wuensche(k);
    }
}

/// Hält Bänke wach, solange es lebt. Ein Render liest sie womöglich minutenlang, und eine, die ihm dabei einschliefe, wäre
/// ein Loch in der Datei.
#[derive(Default)]
pub struct Haltung(Bankmenge);

impl Haltung {
    /// Lädt oder weckt die Bank, wartet darauf und hält sie.
    pub fn nimm(&mut self, k: BankKennung) -> Result<(), String> {
        if !self.0.hat(k) {
            hole(k, true)?;
            self.0 = self.0.mit(k);
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn menge(&self) -> Bankmenge {
        self.0
    }
}

impl Drop for Haltung {
    fn drop(&mut self) {
        for k in self.0.iter() {
            WACHE.gehalten[k as usize].fetch_sub(1, Ordering::SeqCst);
        }
    }
}

struct Echt {
    /// Wer dazwischen gerufen wird, fasst keine Seite an.
    faellig: bool,
}

impl Haende for Echt {
    fn beruehre(&mut self, k: BankKennung) {
        if self.faellig
            && let Some(bank) = REGISTER[k as usize].get()
        {
            bank.toene().beruehre();
        }
    }

    fn gib_frei(&mut self, k: BankKennung) {
        if let Some(bank) = REGISTER[k as usize].get() {
            // SICHERHEIT: Das ruft nur [`Wache::runde`], unter `LADER` und nach [`GNADE`]: Niemand liest die Bank mehr, und bis
            // [`Wache::wecke`] sie zurückgeholt hat, bekommt sie keiner.
            unsafe { bank.toene().gib_frei() };
        }
    }

    fn warte(&mut self) {
        std::thread::sleep(GNADE);
    }
}

/// Nach jedem Laden und Wecken, unter [`LADER`]: Die Wache sieht nach. Ihr Faden beginnt mit der ersten Bank und schläft ganz,
/// solange keine wach ist. Tests brauchen ihn nicht.
pub(super) fn rufe() {
    if cfg!(test) {
        return;
    }
    if let Some(faden) = FADEN.get() {
        faden.unpark();
        return;
    }
    let gestartet = std::thread::Builder::new()
        .name("klangbank-wache".to_owned())
        .spawn(|| {
            let (mut gemeldet, mut naechste) = (None, Instant::now());
            loop {
                let faellig = Instant::now() >= naechste;
                if faellig {
                    naechste = Instant::now() + ABSTAND;
                }
                let wach = WACHE.runde(sekunden(), &LADER, &mut Echt { faellig });
                melde(&mut gemeldet);
                if wach {
                    std::thread::park_timeout(naechste.saturating_duration_since(Instant::now()));
                } else {
                    std::thread::park();
                }
            }
        });
    match gestartet {
        Ok(f) => {
            let _ = FADEN.set(f.thread().clone());
        }
        Err(e) => tracing::warn!("Die Wache der Klangbänke startet nicht: {e}."),
    }
}

/// Eine Zeile ins Protokoll, wenn sich etwas geändert hat und gerade nichts mehr lädt.
fn melde(gemeldet: &mut Option<(Bankmenge, Bankmenge)>) {
    let lage = WACHE.lage();
    if *gemeldet == Some(lage) || es_laedt() {
        return;
    }
    *gemeldet = Some(lage);
    let mb = |k: BankKennung| {
        REGISTER[k as usize]
            .get()
            .map_or(0, |b| b.mib().round() as u32)
    };
    let summe = |menge: Bankmenge| menge.iter().map(mb).sum::<u32>();
    let liste = |menge: Bankmenge| {
        let namen: Vec<String> = menge
            .iter()
            .map(|k| format!("{} {}", k.ordner(), mb(k)))
            .collect();
        if namen.is_empty() {
            "keine".to_owned()
        } else {
            namen.join(", ")
        }
    };
    let (wach, frei) = lage;
    tracing::info!(
        "Klangbänke: geladen {} MB, davon wach {} MB ({}), freigegeben {} MB ({})",
        summe(wach) + summe(frei),
        summe(wach),
        liste(wach),
        summe(frei),
        liste(frei)
    );
}

#[cfg(test)]
#[path = "wache_tests.rs"]
mod tests;
