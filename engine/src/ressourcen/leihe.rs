//! Die sichere Echtzeitleihe.
//!
//! `Deref` einer Leihe läuft im Audiocallback. Ihr `Drop` läuft im Betrieb nicht dort, sondern im
//! Wachhund: Eine Leihe reist im Streamfenster eines Decks und fällt mit ihm als `Abfall::DeckStream` über
//! den Müllring im Steuerpfad (`audio/engine.rs`, dort bei `Abfall`). Er kann im Callback laufen und
//! ist dort harmlos: Solange der Cache lebt, ist die Leihe nie der letzte Halter von Wert oder Anker
//! (siehe unten), es fallen nur zwei Zähler.

#![forbid(unsafe_code)]

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use super::{Resident, Ressourcenschluessel};

/// Ein Test-Haken: läuft, wenn er fällt — also genau an seiner Stelle in der Feldreihenfolge von
/// [`RessourcenLeihe`]: einer vor der Freigabe von `wert`, einer zwischen `wert` und `resident`.
#[cfg(test)]
struct Zwischenhaken(Option<Box<dyn FnOnce() + Send + Sync>>);

#[cfg(test)]
impl Drop for Zwischenhaken {
    fn drop(&mut self) {
        if let Some(haken) = self.0.take() {
            haken();
        }
    }
}

/// Sichere Echtzeitleihe: Der zentrale Cache behält während ihrer gesamten Lebenszeit einen
/// weiteren starken Verweis auf denselben residenten Wert.
///
/// Die Reihenfolge der Felder ist Teil des Vertrags (siehe Moduldoku): Rust gibt sie in
/// Deklarationsreihenfolge frei, also fällt der typisierte Wert vor dem Cacheanker. Wer die Felder
/// umstellt, lässt den Cacheanker vor dem Wert fallen: Der Cache könnte den Eintrag dann entfernen,
/// während die Leihe noch den letzten Verweis auf den Wert hielte.
pub struct RessourcenLeihe<T: Send + Sync + 'static> {
    #[cfg(test)]
    vor_wert: Zwischenhaken,
    /// Reihenfolge ist Vertrag: fällt als erstes, vor `resident`. Danach hält nur noch der
    /// Cacheeintrag den Wert (`Resident::wert`).
    wert: Arc<T>,
    #[cfg(test)]
    zwischen: Zwischenhaken,
    /// Reihenfolge ist Vertrag: fällt nach `wert`. Solange er lebt, gilt der Cacheeintrag als
    /// gepinnt (`Arc::strong_count(&e.resident) > 1`) und bleibt im Cache.
    resident: Arc<Resident>,
}

impl<T: Send + Sync + 'static> fmt::Debug for RessourcenLeihe<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RessourcenLeihe")
            .field("schluessel", &self.schluessel())
            .field("bytes", &self.bytes())
            .finish_non_exhaustive()
    }
}

impl<T: Send + Sync + 'static> Clone for RessourcenLeihe<T> {
    fn clone(&self) -> Self {
        Self::neu(Arc::clone(&self.wert), Arc::clone(&self.resident))
    }
}

impl<T: Send + Sync + 'static> Deref for RessourcenLeihe<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.wert
    }
}

impl<T: Send + Sync + 'static> RessourcenLeihe<T> {
    /// Baut eine Leihe aus dem Wert und seinem residenten Anker. Nur der Cache ruft das
    /// (`RessourcenCache::einsetzen` und `holen`): Der Anker muss zu einem Eintrag gehören, den der
    /// Cache hält. Rust kennt keine Sichtbarkeit „nur der Elternteil, nicht dessen andere Kinder“ —
    /// `pub(super)` ist die engste, die es gibt; ein Aufruf aus einem Geschwistermodul wäre ein
    /// logischer Fehler, kein Speicherfehler.
    pub(super) fn neu(wert: Arc<T>, resident: Arc<Resident>) -> Self {
        Self {
            #[cfg(test)]
            vor_wert: Zwischenhaken(None),
            wert,
            #[cfg(test)]
            zwischen: Zwischenhaken(None),
            resident,
        }
    }

    /// Gibt einen geteilten Griff auf den gepinnten Wert weiter. Die Leihe
    /// selbst muss beim Besitzer liegen bleiben, solange der Wert ausserhalb
    /// des Brokers verwendet wird; so bleibt sein residenter Speicher im
    /// globalen Haushalt sichtbar.
    ///
    /// Der Arc trägt keinen Resident-Anker.
    #[cfg(test)]
    pub fn geteilter_wert(&self) -> Arc<T> {
        Arc::clone(&self.wert)
    }

    pub fn schluessel(&self) -> &Ressourcenschluessel {
        &self.resident.schluessel
    }

    pub fn bytes(&self) -> u64 {
        self.resident.bytes
    }

    /// Lässt die Leihe fallen — mit einem Haken vor der Freigabe von `wert` und einem zwischen
    /// den beiden Ankern, für den Test, der dort Zähler liest und eine Cachebereinigung ausführt.
    /// Verbraucht die Leihe: Nach ihr gibt es keinen Weg mehr, auf einen losgelassenen Anker zu lesen.
    ///
    /// Die Haken sind `'static`, weil sie in der Leihe leben; der Test klont, was er braucht.
    #[cfg(test)]
    pub(super) fn referenzen_freigeben(
        mut self,
        vor_wert: impl FnOnce() + Send + Sync + 'static,
        zwischen: impl FnOnce() + Send + Sync + 'static,
    ) {
        self.vor_wert.0 = Some(Box::new(vor_wert));
        self.zwischen.0 = Some(Box::new(zwischen));
        drop(self);
    }
}
