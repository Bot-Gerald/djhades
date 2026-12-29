//! Nur Tests: was ein Block im Callback getan hat.
//!
//! Die Zahlen stehen je Faden. Im Release gibt es dieses Modul nicht; jede Rufstelle trägt `#[cfg(test)]`.

use std::cell::Cell;
use std::time::Instant;

/// Die Ereignisarten der Tabelle, in der Reihenfolge von [`Blockarbeit::ereignis_ns`].
pub(crate) const EREIGNISARTEN: [&str; 6] =
    ["note-an", "note-aus", "reset", "punkt", "fahrt", "klang"];

/// Die Arbeit eines Blocks ausserhalb des Renderns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Blockarbeit {
    /// Aus dem Ring geholte Befehle.
    pub befehle: u32,
    /// Zeit in `befehle_abholen`.
    pub befehle_ns: u64,
    /// Angewendete Planereignisse je Art ([`EREIGNISARTEN`]).
    pub ereignisse: [u32; EREIGNISARTEN.len()],
    /// Zeit in `wende_ereignis_an` je Art.
    pub ereignis_ns: [u64; EREIGNISARTEN.len()],
    /// Wie oft eine Instanz einen Reglerblock übernahm (`setze_werte` am Gerät).
    pub reglerbloecke: u32,
    /// Die meisten Reglerblöcke, die eine Instanz in einem Frame bekam — die Regel „höchstens einer“.
    pub reglerbloecke_je_instanz_max: u32,
    pub geweckte_kanaele: u32,
    pub paketkopien: u32,
}

impl Blockarbeit {
    pub(crate) fn ereignisse_gesamt(&self) -> u32 {
        self.ereignisse.iter().sum()
    }

    pub(crate) fn ereignis_ns_gesamt(&self) -> u64 {
        self.ereignis_ns.iter().sum()
    }
}

thread_local! {
    static ARBEIT: Cell<Blockarbeit> = const { Cell::new(Blockarbeit {
        befehle: 0,
        befehle_ns: 0,
        ereignisse: [0; EREIGNISARTEN.len()],
        ereignis_ns: [0; EREIGNISARTEN.len()],
        reglerbloecke: 0,
        reglerbloecke_je_instanz_max: 0,
        geweckte_kanaele: 0,
        paketkopien: 0,
    }) };
    static ALTER_WEG: Cell<u8> = const { Cell::new(0) };
}

/// Die Abschnitte eines Frames, deren Takte gezählt werden, solange [`mit_abschnitten`] läuft.
pub(crate) const ABSCHNITTE: [&str; 6] = [
    "Ereignisse",
    "Instanzen",
    "Spuren",
    "Busse",
    "Kanaele",
    "Master+Rest",
];
pub(crate) const A_EREIGNISSE: usize = 0;
pub(crate) const A_INSTANZEN: usize = 1;
pub(crate) const A_SPUREN: usize = 2;
pub(crate) const A_BUSSE: usize = 3;
pub(crate) const A_KANAELE: usize = 4;
pub(crate) const A_MASTER: usize = 5;

thread_local! {
    static TAKTE_AN: Cell<bool> = const { Cell::new(false) };
    static TAKTE: Cell<[u64; ABSCHNITTE.len()]> = const { Cell::new([0; ABSCHNITTE.len()]) };
}

/// Der Zeitstempelzähler des Prozessors — 0, solange niemand Abschnitte misst.
#[inline]
pub(crate) fn takt() -> u64 {
    if !TAKTE_AN.with(Cell::get) {
        return 0;
    }
    #[cfg(target_arch = "x86_64")]
    // SAFETY: `rdtsc` liest nur den Zähler; jeder x86_64-Prozessor hat ihn.
    unsafe {
        core::arch::x86_64::_rdtsc()
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        0
    }
}

/// Schreibt die Takte seit `von` dem Abschnitt gut und gibt den neuen Anfang zurück.
#[inline]
pub(crate) fn abschnitt(k: usize, von: u64) -> u64 {
    if von == 0 {
        return 0;
    }
    let jetzt = takt();
    TAKTE.with(|t| {
        let mut w = t.get();
        if let Some(x) = w.get_mut(k) {
            *x = x.wrapping_add(jetzt.wrapping_sub(von));
        }
        t.set(w);
    });
    jetzt
}

/// Führt `f` mit laufenden Abschnittszählern aus.
pub(crate) fn mit_abschnitten<R>(f: impl FnOnce() -> R) -> R {
    TAKTE_AN.with(|a| a.set(true));
    TAKTE.with(|t| t.set([0; ABSCHNITTE.len()]));
    let r = f();
    TAKTE_AN.with(|a| a.set(false));
    r
}

/// Liest die Takte je Abschnitt und beginnt sie neu — einmal je Block.
pub(crate) fn nimm_takte() -> [u64; ABSCHNITTE.len()] {
    TAKTE.with(|t| t.replace([0; ABSCHNITTE.len()]))
}

pub(crate) const ALT_PAKETKOPIE: u8 = 1;
pub(crate) const ALT_ALLE_WACH: u8 = 2;
pub(crate) const ALT_JE_EREIGNIS: u8 = 4;
pub(crate) const ALT_ALLES: u8 = ALT_PAKETKOPIE | ALT_ALLE_WACH | ALT_JE_EREIGNIS;

/// Ob dieser Faden einen der Vergleichswege geht.
#[inline]
pub(crate) fn alt(bit: u8) -> bool {
    ALTER_WEG.with(|w| w.get() & bit != 0)
}

pub(crate) fn mit_altem_weg<R>(bits: u8, f: impl FnOnce() -> R) -> R {
    struct Zurueck(u8);
    impl Drop for Zurueck {
        fn drop(&mut self) {
            ALTER_WEG.with(|w| w.set(self.0));
        }
    }
    let _zurueck = Zurueck(ALTER_WEG.with(|w| w.replace(bits)));
    f()
}

/// Liest die Tabelle und beginnt sie neu — einmal je Block.
pub(crate) fn nimm() -> Blockarbeit {
    ARBEIT.with(Cell::take)
}

/// Trägt etwas in die Tabelle ein.
#[inline]
pub(crate) fn trage_ein(f: impl FnOnce(&mut Blockarbeit)) {
    ARBEIT.with(|a| {
        let mut wert = a.get();
        f(&mut wert);
        a.set(wert);
    });
}

/// Die Art eines Planereignisses als Platz in [`EREIGNISARTEN`].
pub(crate) fn ereignisart(event: &crate::projekt::planung::CallbackEvent) -> usize {
    use crate::projekt::planung::{CallbackData, CallbackEventKind};
    match (event.kind, event.data) {
        (CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn, _) => 0,
        (_, CallbackData::Reset { .. }) => 2,
        (_, CallbackData::Automation { .. }) => 3,
        (_, CallbackData::Fahrt { .. }) => 4,
        (_, CallbackData::Klang { .. } | CallbackData::Tempo { .. }) => 5,
        _ => 1,
    }
}

thread_local! {
    static JE_INSTANZ: Cell<[u8; 64]> = const { Cell::new([0; 64]) };
    static GEZAEHLT: Cell<bool> = const { Cell::new(false) };
}

/// Ein Reglerblock an die Instanz auf `platz` — zählt je Frame und Platz mit.
#[inline]
pub(crate) fn reglerblock(platz: usize) {
    GEZAEHLT.with(|g| g.set(true));
    let je = JE_INSTANZ.with(|c| {
        let mut w = c.get();
        let mut n = 0;
        if let Some(x) = w.get_mut(platz) {
            *x = x.saturating_add(1);
            n = *x;
        }
        c.set(w);
        n
    });
    trage_ein(|a| {
        a.reglerbloecke += 1;
        a.reglerbloecke_je_instanz_max = a.reglerbloecke_je_instanz_max.max(u32::from(je));
    });
}

/// Der nächste Frame beginnt: Die Zählung je Instanz fängt neu an. Geschrieben wird nur nach einem Reglerblock, damit
/// die Zählung die Zeitmessung nicht färbt.
#[inline]
pub(crate) fn neuer_frame() {
    if GEZAEHLT.with(|g| g.replace(false)) {
        JE_INSTANZ.with(|c| c.set([0; 64]));
    }
}

/// Trägt ein Ereignis der Art `art` mit seiner Dauer ein.
#[inline]
pub(crate) fn ereignis(art: usize, beginn: Instant) {
    let ns = u64::try_from(beginn.elapsed().as_nanos()).unwrap_or(u64::MAX);
    trage_ein(|a| {
        if let (Some(n), Some(t)) = (a.ereignisse.get_mut(art), a.ereignis_ns.get_mut(art)) {
            *n += 1;
            *t += ns;
        }
    });
}
