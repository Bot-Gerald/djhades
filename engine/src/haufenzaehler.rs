//! Ein Allokator, der im Test mitzählt — nur für Messungen.
//!
//! Warum es ihn gibt. Der Speicher liegt in neunzehn `Box<[T]>` im
//! `Spurspeicher`, und darunter hängen weitere Puffer, die man beim Aufzählen
//! übersieht: die Ringpuffer des Echos (`[Vec<f32>; 2]`), die Kämme und Allpässe
//! des Halls, die Verzögerungsleitung des Plucks. Eine Summe von Hand ist eine
//! Summe der Felder, an die man gedacht hat.
//!
//! Deshalb zählt hier der Allokator selbst.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static BYTES: Cell<u64> = const { Cell::new(0) };
    static RUFE: Cell<u64> = const { Cell::new(0) };
    static FREI: Cell<u64> = const { Cell::new(0) };
}

/// Reicht jede Anforderung an den System-Allokator durch und zählt sie mit.
pub struct Zaehlend;

// SAFETY: Jede Methode reicht unverändert an `System` weiter; gezählt wird
// nur nebenher in einem `Cell`. Die Zusicherungen von `GlobalAlloc` hängen
// damit an denen von `System`, und die gelten.
unsafe impl GlobalAlloc for Zaehlend {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // `try_with` und nicht `with`: Während des Abbaus eines Threads ist
        // das TLS schon weg, und ein `with` würde dort in Panik geraten —
        // im Allokator, also an der denkbar schlechtesten Stelle.
        let _ = BYTES.try_with(|b| b.set(b.get() + layout.size() as u64));
        let _ = RUFE.try_with(|r| r.set(r.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // Eigens weitergereicht: Die Vorgabe von `GlobalAlloc` ist `alloc` plus
        // Nullschreiben und beruehrt damit jede Seite. Der System-Allokator fordert
        // genullten Speicher beim Betriebssystem an; ohne diese Methode haette der
        // Testprozess einen anderen Arbeitssatz als die ausgelieferte Engine.
        let _ = BYTES.try_with(|b| b.set(b.get() + layout.size() as u64));
        let _ = RUFE.try_with(|r| r.set(r.get() + 1));
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // Gezaehlt wird auch das Freigeben: Laesst der Callback einen Befehl fallen, statt
        // seinen Haufeninhalt herauszugeben, faellt es nur hier auf.
        let _ = FREI.try_with(|f| f.set(f.get() + layout.size() as u64));
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, neu: usize) -> *mut u8 {
        // Auch gleich grosse/schrumpfende Reallokationen sind Haufenaufrufe.
        let _ = RUFE.try_with(|r| r.set(r.get() + 1));
        // Nur der Zuwachs zählt: Ein `Vec`, der von 8 auf 16 wächst, hat
        // nicht 24 Byte genommen, sondern 8 dazu.
        let _ = BYTES.try_with(|b| b.set(b.get() + (neu.saturating_sub(layout.size())) as u64));
        unsafe { System.realloc(ptr, layout, neu) }
    }
}

/// Setzt den Zähler dieses Threads zurück.
pub fn nullen() {
    let _ = BYTES.try_with(|b| b.set(0));
    let _ = RUFE.try_with(|r| r.set(0));
    let _ = FREI.try_with(|f| f.set(0));
}

pub fn gezaehlt() -> u64 {
    BYTES.try_with(Cell::get).unwrap_or(0)
}

pub fn rufe() -> u64 {
    RUFE.try_with(Cell::get).unwrap_or(0)
}

/// Die Zahl, mit der sich "im Callback wird nichts freigegeben" belegen laesst —
/// und nur so.
pub fn freigegeben() -> u64 {
    FREI.try_with(Cell::get).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Kontrolle zum Messgerät. Ein Zähler, der immer null meldet,
    /// belegte jede Behauptung — und keine.
    #[test]
    fn der_zaehler_zaehlt_wirklich() {
        nullen();
        let leer = gezaehlt();
        let v: Vec<u8> = Vec::with_capacity(4096);
        let danach = gezaehlt();
        // Der Vektor muss gebraucht werden, sonst darf ihn der Uebersetzer
        // wegwerfen.
        assert_eq!(v.capacity(), 4096);
        assert_eq!(leer, 0, "nullen() hat nicht genullt");
        assert!(
            danach >= 4096,
            "4096 Byte angefordert, gezaehlt wurden {danach}"
        );
        assert!(rufe() >= 1, "kein einziger Ruf gezaehlt");
    }

    /// Die Kontrolle zum Freigabe-Zaehler.
    #[test]
    fn der_freigabe_zaehler_zaehlt_wirklich() {
        let v: Vec<u8> = Vec::with_capacity(8192);
        assert_eq!(v.capacity(), 8192);
        nullen();
        let leer = freigegeben();
        drop(v);
        let danach = freigegeben();
        assert_eq!(leer, 0, "nullen() hat den Freigabe-Zaehler nicht genullt");
        assert!(
            danach >= 8192,
            "8192 Byte freigegeben, gezaehlt wurden {danach}"
        );
    }
    // Die wirklichen Methoden des Testallokators werden direkt aufgerufen:
    // dieselbe Zaehlend/System-Bahn wie im Callback, kein Vec-Kapazitaetsmodell.
    // Alle Layouts sind positiv/8-ausgerichtet; nach positivem realloc ist
    // ausschliesslich der neue Zeiger gueltig (GlobalAlloc::realloc).
    #[inline(never)]
    fn pruefe_wirklichen_realloc(neu: usize) {
        use std::hint::black_box;
        let alt = Layout::from_size_align(64, 8).unwrap();
        let ziel = Layout::from_size_align(neu, 8).unwrap();
        let zaehler = Zaehlend;
        // SAFETY: positives gueltiges Layout; derselbe Allokator gibt frei.
        let vorher = unsafe { zaehler.alloc(alt) };
        assert!(
            !vorher.is_null(),
            "wirklicher kleiner System.alloc fehlgeschlagen"
        );
        // SAFETY: alle 64 Bytes gehoeren dem frischen eigenen Block.
        unsafe { vorher.write_bytes(0x5a, alt.size()) };
        nullen();
        // SAFETY: eigener live Block mit dessen Original-Layout; neue Groesse
        // ist positiv und weit unter isize::MAX. black_box erhaelt die Echtprobe.
        let nachher = unsafe { zaehler.realloc(black_box(vorher), alt, black_box(neu)) };
        let gemessen = (gezaehlt(), rufe(), freigegeben());
        if nachher.is_null() {
            // SAFETY: bei null bleibt nach GlobalAlloc der Originalblock gueltig.
            unsafe { zaehler.dealloc(vorher, alt) };
            panic!("wirklicher kleiner System.realloc fehlgeschlagen");
        }
        // SAFETY: nur der neue Zeiger wird gelesen, nur der garantiert erhaltene
        // initialisierte Praefix 0..min(alt.size(),neu), nie neue uninitialisierte Bytes.
        let praefix_gilt = unsafe { std::slice::from_raw_parts(nachher, alt.size().min(neu)) }
            .iter()
            .all(|&b| b == 0x5a);
        // SAFETY: der neue eigene Block wird genau einmal mit dem neuen Layout
        // freigegeben; auch ein nachfolgender Assertfehler laesst keinen Block liegen.
        unsafe { zaehler.dealloc(nachher, ziel) };
        assert!(
            praefix_gilt,
            "System.realloc muss den garantierten Praefix erhalten"
        );
        assert_eq!(gemessen.0, neu.saturating_sub(alt.size()) as u64);
        assert_eq!(
            gemessen.1, 1,
            "auch realloc ohne Zuwachs muss Zeroheap widerlegen"
        );
        // Realloc wird unabhaengig vom System-Inplace-/Umzugspfad durch Rufe erkannt und nicht als
        // Freigabe von Bytes gezaehlt.
        assert_eq!(gemessen.2, 0);
        assert_eq!(freigegeben(), neu as u64);
    }

    #[test]
    fn wirklicher_realloc_gleichgross_ist_keine_zeroheap_nullmessung() {
        pruefe_wirklichen_realloc(64);
    }

    #[test]
    fn wirklicher_realloc_schrumpfend_ist_keine_zeroheap_nullmessung() {
        pruefe_wirklichen_realloc(32);
    }

    #[test]
    fn wirklicher_realloc_wachsend_zaehlt_aufruf_und_originalen_zuwachs() {
        pruefe_wirklichen_realloc(128);
    }
}
