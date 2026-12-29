//! Das Probemodell (nur Tests). Es steht nicht im Katalog; es ist zugleich die Vorlage für Chor, Probenspieler
//! und Synths.

use super::faecher::{Einzug, Faecher, Ring, ZUSTAND_WERTE_MAX};
use super::katalog::Kurve;
use super::spurstufe::{STUFE_WERTE, SpurstufenArt};
use super::{GERAET_PARAM_MAX, Merkmale, ParamDef, Sichtbar, Werte, Wirkung, gewicht_aus_ns};

/// Das Gewicht der Stufe: eine gedachte Messung von 100 ns je Frame.
pub const STUFE_GEWICHT: u8 = gewicht_aus_ns(100);

/// Die Merkmale der Probe: eine gedachte Messung von 150 ns je Frame, sechs Töne, Gate, Stereo, eine Stufe.
pub const MERKMALE: Merkmale = Merkmale {
    gewicht: gewicht_aus_ns(150),
    poly_deckel: 6,
    tonhoehe: true,
    stereo: true,
    leitung: true,
    spurstufe: SpurstufenArt::Probe,
};

const fn regler(
    kennung: &'static str,
    anzeige: &'static str,
    min: f64,
    max: f64,
    vorgabe: f64,
) -> ParamDef {
    ParamDef {
        kennung,
        anzeige,
        einheit: "",
        min,
        max,
        vorgabe,
        kurve: Kurve::Lin,
        mitte: None,
        stufen: None,
        fein: Some(0.01),
        wirkt: Wirkung::Sofort,
        sichtbar: Sichtbar::Instrument,
    }
}

/// Zwei Regler: die Rückkopplung des Tons und die Resonanz der Stufe.
pub static TAFEL: [ParamDef; 2] = [
    regler("probe.rueck", "Rückkopplung", 0.0, 0.9, 0.5),
    regler("probe.resonanz", "Resonanz", 0.0, 1.0, 0.5),
];
const P_RUECK: usize = 0;
const P_RESONANZ: usize = 1;

/// Die Fächer des Tons: zwei Verzögerungen und eine Reihe Resonanzzustände, zusammen 16,5 KiB — weit mehr, als der
/// `Copy`-Teil tragen darf.
const VERZ: usize = 2048;
const REIHE: usize = 128;
const _: () = assert!(2 * VERZ + REIHE <= ZUSTAND_WERTE_MAX);

/// Ein Ton der Probe: Säge in zwei rückgekoppelte Verzögerungen, davor eine Reihe Tiefpässe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Probe {
    einzug: Einzug,
    uhr: u32,
    phase: f32,
    schritt: f32,
    pegel: f32,
    huelle: f32,
    gate: bool,
    fort: f32,
    rueck: f32,
    rueck_ziel: f32,
    saat: u32,
}

impl Probe {
    pub fn neu(fs: f32, note: u8, velocity: u8, werte: &Werte, saat: u32) -> Self {
        let hz = 440.0 * ((f32::from(note) - 69.0) / 12.0).exp2();
        Self {
            einzug: Einzug::FRISCH,
            uhr: 0,
            phase: 0.0,
            schritt: hz / fs,
            pegel: f32::from(velocity) / 127.0 * 0.2,
            huelle: 0.0,
            gate: true,
            fort: (-1.0 / (0.03 * fs)).exp(),
            rueck: werte[P_RUECK],
            rueck_ziel: werte[P_RUECK],
            saat,
        }
    }

    pub fn setze_werte(&mut self, werte: &Werte) {
        self.rueck_ziel = werte[P_RUECK];
    }

    pub fn loslassen(&mut self) {
        self.gate = false;
    }

    pub fn ruht(&self) -> bool {
        !self.gate && self.huelle == 0.0
    }

    /// Die Fächer dieses Tons in der Leitung seines Platzes.
    #[allow(clippy::type_complexity)]
    #[inline]
    fn zerlege(
        leitung: &mut [f32],
    ) -> Option<(&mut [f32; VERZ], &mut [f32; VERZ], &mut [f32; REIHE])> {
        let mut faecher = Faecher::neu(leitung);
        Some((faecher.nimm()?, faecher.nimm()?, faecher.nimm()?))
    }

    #[inline]
    pub fn naechstes_stereo(&mut self, leitung: &mut [f32]) -> (f32, f32) {
        let Some((links, rechts, reihe)) = Self::zerlege(leitung) else {
            // Ohne Speicher schweigt der Ton und gibt seinen Platz frei.
            self.gate = false;
            self.huelle = 0.0;
            return (0.0, 0.0);
        };
        if self.einzug.zieht_ein() {
            links.fill(0.0);
            rechts.fill(0.0);
            // Ein Anfangswert je Ton: So hört die Prüfung, ob ein Platz fremden Zustand trägt.
            for (i, z) in reihe.iter_mut().enumerate() {
                *z = ((self.saat.wrapping_add(i as u32) % 97) as f32 - 48.0) * 1e-4;
            }
        }
        self.huelle = if self.gate {
            self.huelle + (1.0 - self.huelle) * 0.01
        } else {
            let h = self.huelle * self.fort;
            if h < 1e-5 { 0.0 } else { h }
        };
        self.rueck += (self.rueck_ziel - self.rueck) * 0.01;
        self.phase += self.schritt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let mut x = (2.0 * self.phase - 1.0) * self.pegel * self.huelle;
        for z in reihe.iter_mut() {
            *z += (x - *z) * 0.7;
            if z.is_subnormal() {
                *z = 0.0;
            }
            x = *z;
        }
        let mut links = Ring::neu(links);
        let mut rechts = Ring::neu(rechts);
        let l = x + links.lies(self.uhr.wrapping_sub(1), 700.5) * self.rueck;
        let r = x + rechts.lies(self.uhr.wrapping_sub(1), 1130.25) * self.rueck;
        links.schreibe(self.uhr, if l.is_subnormal() { 0.0 } else { l });
        rechts.schreibe(self.uhr, if r.is_subnormal() { 0.0 } else { r });
        self.uhr = self.uhr.wrapping_add(1);
        (l * self.huelle, r * self.huelle)
    }
}

const ECHO: usize = 1024;
const _: () = assert!(2 * ECHO <= STUFE_WERTE);

/// Die Stufe der Probe: je Seite ein Echo und eine Kennlinie. Nichtlinear, damit eine Rechnung je Ton andere Werte
/// gäbe als die eine je Spur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Probestufe {
    uhr: u32,
    resonanz: f32,
    ziel: f32,
    /// Frames, bis die Fahne nach dem letzten Eingang durch ist.
    wach: u32,
}

impl Probestufe {
    pub fn neu(_fs: f32, werte: &[f32; GERAET_PARAM_MAX]) -> Self {
        Self {
            uhr: 0,
            resonanz: werte[P_RESONANZ],
            ziel: werte[P_RESONANZ],
            wach: 0,
        }
    }

    pub fn setze_werte(&mut self, werte: &[f32; GERAET_PARAM_MAX]) {
        self.ziel = werte[P_RESONANZ];
        if self.ruht() {
            self.resonanz = self.ziel;
        }
    }

    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32, speicher: &mut [f32]) -> (f32, f32) {
        if links != 0.0 || rechts != 0.0 {
            self.wach = 4 * ECHO as u32;
        } else if self.wach == 0 {
            return (links, rechts);
        } else {
            self.wach -= 1;
        }
        let mut faecher = Faecher::neu(speicher);
        let (Some(l), Some(r)) = (faecher.nimm::<ECHO>(), faecher.nimm::<ECHO>()) else {
            return (links, rechts);
        };
        self.resonanz += (self.ziel - self.resonanz) * 0.01;
        let faktor = self.resonanz * 0.5;
        let aus = (
            Self::seite(l, self.uhr, faktor, links),
            Self::seite(r, self.uhr, faktor, rechts),
        );
        self.uhr = self.uhr.wrapping_add(1);
        if self.wach == 0 {
            // Am Ende der Fahne leer: Der nächste Einsatz hört nichts Altes.
            l.fill(0.0);
            r.fill(0.0);
        }
        aus
    }

    #[inline]
    fn seite(fach: &mut [f32; ECHO], uhr: u32, faktor: f32, x: f32) -> f32 {
        let mut ring = Ring::neu(fach);
        let y = x + ring.lies(uhr.wrapping_sub(1), 333.0) * faktor;
        let y = y / (1.0 + y.abs());
        let y = if y.abs() < 1e-9 { 0.0 } else { y };
        ring.schreibe(uhr, y);
        y
    }

    pub fn ruht(&self) -> bool {
        self.wach == 0
    }

    pub fn saeubere(&mut self) {}
}
