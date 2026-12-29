//! Der Speicher grosser Klangmodelle: die Leitung eines Stimmenplatzes in festen Fächern.
//!
//! Ein Klangzustand ist `Copy` und bleibt klein (unter 256 B). Was darüber hinausgeht — Filterbänke, Verzögerungen,
//! Tonzustände eines Chors — liegt in der Leitung des Stimmenplatzes: 64 KiB, vorab angelegt und vorab beschrieben,
//! und sie wandert mit der Stimme, wenn sie beim Stimmenklau in die Ausklangbank zieht. Ein Modell zerlegt sie in
//! jedem Frame neu in seine Fächer; das kostet einen Längenvergleich je Fach und ersetzt verstreute Indexrechnung.
//!
//! Ein Modell füllt seine Fächer genau einmal, im ersten Frame einer neuen Instanz.

/// So viele Werte darf der Zustand eines grossen Modells am Anfang der Leitung belegen (32 KiB). Der Pool beschreibt
/// mindestens so viele vorab (`polyphonie::vorab_laenge`), damit kein Einsatz einen Seitenfehler im Callback auslöst.
pub const ZUSTAND_WERTE_MAX: usize = 8192;

/// Die Leitung eines Stimmenplatzes, Fach für Fach vergeben.
#[derive(Debug)]
pub struct Faecher<'a> {
    rest: &'a mut [f32],
}

impl<'a> Faecher<'a> {
    #[inline]
    pub fn neu(leitung: &'a mut [f32]) -> Self {
        Self { rest: leitung }
    }

    /// Das nächste Fach mit genau `N` Werten; `None`, wenn die Leitung dafür zu kurz ist.
    #[inline]
    pub fn nimm<const N: usize>(&mut self) -> Option<&'a mut [f32; N]> {
        let (fach, rest) = core::mem::take(&mut self.rest).split_first_chunk_mut::<N>()?;
        self.rest = rest;
        Some(fach)
    }
}

/// Eine Verzögerung in einem Fach, Länge eine Zweierpotenz. Geschrieben und gelesen wird nach einer Uhr, die das
/// Modell in seinem `Copy`-Teil führt und die überlaufen darf.
#[derive(Debug)]
pub struct Ring<'a, const N: usize> {
    werte: &'a mut [f32; N],
}

impl<'a, const N: usize> Ring<'a, N> {
    const MASKE: usize = {
        assert!(N.is_power_of_two() && N >= 4);
        N - 1
    };

    #[inline]
    pub fn neu(fach: &'a mut [f32; N]) -> Self {
        Self { werte: fach }
    }

    /// Schreibt den Wert des Frames `uhr`.
    #[inline]
    pub fn schreibe(&mut self, uhr: u32, wert: f32) {
        self.werte[uhr as usize & Self::MASKE] = wert;
    }

    /// Liest `frames` hinter `uhr`, linear zwischen zwei Werten; begrenzt auf 0 bis `N - 2`, nicht Endliches wird 0.
    #[inline]
    pub fn lies(&self, uhr: u32, frames: f32) -> f32 {
        let frames = if frames.is_finite() {
            frames.clamp(0.0, (N - 2) as f32)
        } else {
            0.0
        };
        let ganz = frames as u32;
        let bruch = frames - ganz as f32;
        let a = self.werte[uhr.wrapping_sub(ganz) as usize & Self::MASKE];
        let b = self.werte[uhr.wrapping_sub(ganz + 1) as usize & Self::MASKE];
        a + (b - a) * bruch
    }
}

/// Ob eine Instanz ihre Fächer schon eingerichtet hat. Steht im `Copy`-Teil des Modells, beginnt mit
/// [`Einzug::FRISCH`] und wandert mit der Stimme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Einzug(bool);

impl Einzug {
    pub const FRISCH: Self = Self(false);

    /// `true` genau einmal: Jetzt sind die Fächer zu füllen.
    #[inline]
    pub fn zieht_ein(&mut self) -> bool {
        !core::mem::replace(&mut self.0, true)
    }
}
