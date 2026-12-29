//! Das Register der Klangbänke für den Browser: dieselben Bänke, derselbe Lesekern, dasselbe Prüfen wie in der Engine; nur
//! kommt eine Bank aus dem Speicher ([`lege_hin`]) statt von der Platte, und niemand gibt sie wieder frei.
#[path = "../../../../../engine/src/audio/klangbank/bank.rs"]
mod bank;
#[path = "../../../../../engine/src/audio/klangbank/lesekern.rs"]
mod lesekern;
mod toene;

pub use bank::{Klangbank, STILLE, Zone};
pub use lesekern::{Auftrag, Kerntafel, SCHRITT_MAX, TAKT};

use std::sync::OnceLock;

/// Reihenfolge und Zahlen wie in der Engine (`sample.bank`): nur anhängen, nie umordnen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BankKennung {
    Chor = 0,
    Geige = 1,
    Streicher = 2,
    Trompete = 3,
    Blech = 4,
    Gitarre = 5,
    Schlagwerk = 6,
    Klavier = 7,
    Orgel = 8,
}

pub const BANK_ZAHL: usize = 9;

impl BankKennung {
    pub const ALLE: [BankKennung; BANK_ZAHL] = [
        Self::Chor,
        Self::Geige,
        Self::Streicher,
        Self::Trompete,
        Self::Blech,
        Self::Gitarre,
        Self::Schlagwerk,
        Self::Klavier,
        Self::Orgel,
    ];
    #[inline]
    pub fn aus_regler(wert: f32) -> Self {
        let i = if wert.is_finite() {
            (wert + 0.5).clamp(0.0, 255.0) as usize
        } else {
            0
        };
        Self::ALLE.get(i).copied().unwrap_or(Self::Chor)
    }
}

static REGISTER: [OnceLock<Klangbank>; BANK_ZAHL] = [const { OnceLock::new() }; BANK_ZAHL];
static KERNE: [OnceLock<Kerntafel>; 2] = [const { OnceLock::new() }; 2];

/// Legt eine Bank ins Register: `kopf` ist ihre `bank.json`, `pcm` ihre Töne. Danach spielen sie alle Geräte darauf.
pub fn lege_hin(k: BankKennung, kopf: &[u8], pcm: Vec<i16>) -> Result<(), String> {
    let bank = Klangbank::aus_speicher(kopf, pcm)?;
    let kern = KERNE
        .get(bank.kanaele.wrapping_sub(1))
        .ok_or("Eine Klangbank hat einen oder zwei Kanäle.")?;
    kern.get_or_init(|| Kerntafel::bauen(bank.kanaele));
    let _ = REGISTER[k as usize].set(bank);
    Ok(())
}

/// Die Bandpegel des Chors für Kokytos. Sie kosten Rechenzeit und warten darum, bis jemand seine Kehle „Chor“ wählt.
pub fn traeger_bereiten() {
    if let Some((bank, _)) = bereit(BankKennung::Chor) {
        super::geraete::kokytos_traeger::bereite(bank);
    }
}

#[inline]
pub fn bereit(k: BankKennung) -> Option<(&'static Klangbank, &'static Kerntafel)> {
    let bank = REGISTER.get(k as usize)?.get()?;
    let kerne = KERNE.get(bank.kanaele.wrapping_sub(1))?.get()?;
    Some((bank, kerne))
}

/// Die Seite lädt ihre Bänke selbst; hier gibt es nichts anzustoßen.
pub fn wuensche(_k: BankKennung) {}

pub fn fehlsatz(k: BankKennung) -> Option<String> {
    bereit(k)
        .is_none()
        .then(|| "Diese Klangbank ist noch nicht geladen.".into())
}
