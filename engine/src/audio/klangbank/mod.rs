//! Die Klangbänke: echte Aufnahmen, aus denen der Probenspieler ([`crate::audio::geraete`], Klangart `bankpoly`) singt und
//! spielt. Hier liegen das Dateiformat ([`bank`]), der Lesekern ([`lesekern`]) und das Register.
//!
//! Warum ein Register und kein Zeiger je Spur: Eine Bank ist bis zu 200 MB gross und für jede Spur dieselbe. Sie
//! wird einmal je Lauf geladen, danach nie verändert und nie gelöscht; der Callback holt sich je Kontrolltakt
//! einen `&'static` mit wenigen atomaren Lesungen ([`bereit`]). So kann im Callback weder etwas frei werden noch
//! ein Zeiger ins Leere zeigen.

mod bank;
mod lesekern;
mod toene;
mod wache;

pub use bank::{Klangbank, STILLE, Zone};
pub use lesekern::{Auftrag, Kerntafel, SCHRITT_MAX, TAKT};
pub use wache::{
    Bankbedarf, Bankmenge, Haltung, bleibt_dran, es_geht_los, fasse_an, lade_fuer, setze_bedarf,
    sieh_nach,
};

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use wache::{WACHE, sekunden};

/// Die Bänke. Die Zahlen stehen als `sample.bank` in Projekten: nur anhängen, nie umordnen; dieselbe Reihenfolge
/// tragen die Stufennamen in `geraete/katalog.rs`.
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

/// So viele Bänke kennt dieser Stand.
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

    /// Die Bank zum Wert des Stufenreglers `sample.bank`. Echtzeit-fest.
    #[inline]
    pub fn aus_regler(wert: f32) -> Self {
        let i = if wert.is_finite() {
            (wert + 0.5).clamp(0.0, 255.0) as usize
        } else {
            0
        };
        Self::ALLE.get(i).copied().unwrap_or(Self::Chor)
    }

    /// Der Ordnername unter `klangbaenke/`. Der Chor heißt `chor-frei`.
    pub fn ordner(self) -> &'static str {
        match self {
            Self::Chor => "chor-frei",
            Self::Geige => "geige",
            Self::Streicher => "streicher",
            Self::Trompete => "trompete",
            Self::Blech => "blech",
            Self::Gitarre => "gitarre",
            Self::Schlagwerk => "schlagwerk",
            Self::Klavier => "klavier",
            Self::Orgel => "orgel",
        }
    }

    /// Der Name in Sätzen.
    pub fn name(self) -> &'static str {
        match self {
            Self::Chor => "Chor",
            Self::Geige => "Solo-Geige",
            Self::Streicher => "Streichersatz",
            Self::Trompete => "Trompete",
            Self::Blech => "Blechsatz",
            Self::Gitarre => "E-Gitarre",
            Self::Schlagwerk => "Schlagwerk",
            Self::Klavier => "Klavier",
            Self::Orgel => "Orgel",
        }
    }
}

static REGISTER: [OnceLock<Klangbank>; BANK_ZAHL] = [const { OnceLock::new() }; BANK_ZAHL];
/// Je Kanalzahl der Bank eine Tafel des Lesekerns (153 KB).
static KERNE: [OnceLock<Kerntafel>; 2] = [const { OnceLock::new() }; 2];
/// Nie im Callback: nur Steuerpfad.
static LADESTAND: [Mutex<Ladestand>; BANK_ZAHL] =
    [const { Mutex::new(Ladestand::Ruht) }; BANK_ZAHL];
/// Immer nur eine Bank zugleich von der Platte: Zwei Leser nebeneinander wären beide langsamer. Wer eine Bank weckt oder
/// freigibt, hat diese Sperre auch.
static LADER: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Eq)]
enum Ladestand {
    Ruht,
    Laedt,
    Gescheitert(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BankZustand {
    /// Noch nicht gebraucht; auf der Platte vorhanden.
    Ruht,
    Laedt,
    Bereit,
    /// Mit dem Satz, der es erklärt.
    Fehlt(String),
}

/// Callback: die Bank und ihr Lesekern, sobald sie wach ist. Nur atomare Lesungen, keine Sperre. Für einen Takt: Wer
/// den Verweis länger behielte, läse irgendwann eine freigegebene Bank.
#[inline]
pub fn bereit(k: BankKennung) -> Option<(&'static Klangbank, &'static Kerntafel)> {
    if !WACHE.gib_aus(k) {
        return None;
    }
    let bank = REGISTER.get(k as usize)?.get()?;
    let kerne = KERNE.get(bank.kanaele.wrapping_sub(1))?.get()?;
    Some((bank, kerne))
}

fn sperre<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Der Ordner einer Bank, wenn er an einem der Suchorte liegt, sonst der Satz dazu.
fn finde(k: BankKennung) -> Result<PathBuf, String> {
    crate::orte::klangbaenke()
        .into_iter()
        .map(|o| o.join(k.ordner()))
        .find(|p| p.join("bank.json").is_file())
        .ok_or_else(|| {
            format!(
                "Die Klangbank „{}“ fehlt. Erwartet wird der Ordner {}.",
                k.name(),
                crate::orte::klangbaenke_hin().join(k.ordner()).display()
            )
        })
}

#[cfg(not(test))]
fn lade(k: BankKennung) -> Result<Klangbank, String> {
    let ordner = finde(k)?;
    Klangbank::laden(&ordner).map_err(|satz| {
        format!(
            "Die Klangbank „{}“ lässt sich nicht laden: {satz}",
            k.name()
        )
    })
}

/// Tests lesen nie die Platte: Jede Bank ist eine Prüfbank. Ausnahme ist die Messung von Hand mit `HADES_KLANGBAENKE`.
#[cfg(test)]
fn lade(k: BankKennung) -> Result<Klangbank, String> {
    if std::env::var_os("HADES_KLANGBAENKE").is_some() {
        return Klangbank::laden(&finde(k)?);
    }
    Ok(pruefbank_fuer(k))
}

/// Ein Sägezahn auf C4 (MIDI 60), 48 kHz, stereo, bandbegrenzt auf 20 Teiltöne, mit Schleife über ganze Perioden;
/// Schlagwerk und Gitarre ohne Schleife wie ihre Aufnahmen, die Gitarre mit Loslass-Aufnahme (derselbe Ton).
#[cfg(test)]
pub fn pruefbank_fuer(k: BankKennung) -> Klangbank {
    let schleife = u32::from(!matches!(k, BankKennung::Schlagwerk | BankKennung::Gitarre));
    // 367 Frames sind zwei Perioden von 261,6 Hz auf 0,03 Prozent genau.
    const FRAMES: usize = 367 * 130;
    let pcm = (0..FRAMES)
        .flat_map(|i| {
            let phase = std::f64::consts::TAU * 2.0 * (i % 367) as f64 / 367.0;
            let x: f64 = (1..=20)
                .map(|n| (phase * f64::from(n)).sin() / f64::from(n))
                .sum();
            let w = (x * 9_000.0) as i16;
            [w, w]
        })
        .collect();
    let zone = Zone {
        basis: 1.0,
        start: 0,
        einsatz: 200,
        schleife_a: 367 * 20 * schleife,
        schleife_b: 367 * 120 * schleife,
        ende: FRAMES as u32,
        pegel: 1.0,
        hoch: 0,
        tief: 0,
        note: 60,
    };
    let mut bank = Klangbank::pruefbank(pcm, 2, zone);
    bank.loslassen = (k == BankKennung::Gitarre).then_some(0);
    bank
}

/// Der eine Weg in den Speicher und in den Arbeitssatz; wartet, bis die Bank da ist. Mit `halten` gilt sie als gehalten,
/// bevor die Wache sie das nächste Mal ansieht. Die Bank selbst gibt nur [`bereit`] heraus, und nur eine wache.
fn hole(k: BankKennung, halten: bool) -> Result<(), String> {
    let fach = &REGISTER[k as usize];
    let _einer = sperre(&LADER);
    if let Some(bank) = fach.get() {
        let zurueck = || {
            // SICHERHEIT: `wecke` ruft das nur für eine schlafende Bank und macht sie erst danach wach.
            unsafe { bank.toene().hole_zurueck() }
                .map_err(|e| format!("Die Klangbank „{}“ kommt nicht zurück: {e}.", k.name()))
        };
        WACHE
            .wecke(k, sekunden(), halten, zurueck)
            .map_err(|satz| gescheitert(k, satz))?;
        *sperre(&LADESTAND[k as usize]) = Ladestand::Ruht;
        wache::rufe();
        return Ok(());
    }
    *sperre(&LADESTAND[k as usize]) = Ladestand::Laedt;
    let start = std::time::Instant::now();
    let ergebnis = lade(k);
    match ergebnis {
        Ok(bank) => {
            // Der Lesekern vor der Bank: `bereit` sieht nie eine Bank ohne Kern.
            KERNE[bank.kanaele - 1].get_or_init(|| Kerntafel::bauen(bank.kanaele));
            // Ebenso, wie laut der Chor in jedem Band ist: Kokytos spricht durch ihn. Rund 60 ms.
            if k == BankKennung::Chor {
                crate::audio::geraete::kokytos_traeger::bereite(&bank);
            }
            let bank = fach.get_or_init(|| bank);
            *sperre(&LADESTAND[k as usize]) = Ladestand::Ruht;
            // Eben gelesen, also ganz im Arbeitssatz.
            WACHE.wecke(k, sekunden(), halten, || Ok(()))?;
            wache::rufe();
            tracing::info!(
                bank = k.ordner(),
                mib = bank.mib() as u32,
                ms = start.elapsed().as_millis() as u64,
                "Klangbank geladen"
            );
            Ok(())
        }
        Err(satz) => Err(gescheitert(k, satz)),
    }
}

/// Merkt sich, warum diese Bank nicht da ist.
fn gescheitert(k: BankKennung, satz: String) -> String {
    tracing::warn!(bank = k.ordner(), "{satz}");
    *sperre(&LADESTAND[k as usize]) = Ladestand::Gescheitert(satz.clone());
    satz
}

/// Proben warten auf ihre Bank.
#[cfg(test)]
pub fn sorge_fuer(k: BankKennung) -> Result<(), String> {
    hole(k, false)
}

#[cfg(test)]
thread_local! {
    pub static WUNSCHZETTEL: std::cell::Cell<Bankmenge> = std::cell::Cell::default();
}

/// Steuerpfad: Diese Bank wird gebraucht. Kehrt sofort zurück; geladen oder geweckt wird in einem eigenen Faden, höchstens
/// einmal zugleich. Eine gescheiterte Bank versucht es beim nächsten Ruf erneut (der Ordner kann nachgelegt worden sein).
pub fn wuensche(k: BankKennung) {
    #[cfg(test)]
    WUNSCHZETTEL.set(WUNSCHZETTEL.get().mit(k));
    if WACHE.merke_gebrauch(k, sekunden()) {
        return;
    }
    // Tests laden auf der Stelle und warten auch auf eine Bank, die gerade ein anderer Testfaden lädt; sonst spielte der
    // zweite von zwei gleichzeitigen Tests still.
    #[cfg(test)]
    let _ = sorge_fuer(k);
    #[cfg(not(test))]
    {
        {
            let mut stand = sperre(&LADESTAND[k as usize]);
            if *stand == Ladestand::Laedt {
                return;
            }
            *stand = Ladestand::Laedt;
        }
        let faden = std::thread::Builder::new()
            .name(format!("klangbank-{}", k.ordner()))
            .spawn(move || {
                let _ = hole(k, false);
            });
        if let Err(e) = faden {
            *sperre(&LADESTAND[k as usize]) =
                Ladestand::Gescheitert(format!("Der Ladefaden startet nicht: {e}."));
        }
    }
}

/// Ob gerade noch eine Bank unterwegs ist.
fn es_laedt() -> bool {
    LADESTAND.iter().any(|l| *sperre(l) == Ladestand::Laedt)
}

fn ist_gescheitert(k: BankKennung) -> bool {
    matches!(*sperre(&LADESTAND[k as usize]), Ladestand::Gescheitert(_))
}

/// Steuerpfad: der Stand einer Bank, ohne sie zu laden.
pub fn zustand(k: BankKennung) -> BankZustand {
    match &*sperre(&LADESTAND[k as usize]) {
        Ladestand::Gescheitert(satz) => BankZustand::Fehlt(satz.clone()),
        _ if REGISTER[k as usize].get().is_some() => BankZustand::Bereit,
        Ladestand::Laedt => BankZustand::Laedt,
        Ladestand::Ruht => match finde(k) {
            Ok(_) => BankZustand::Ruht,
            Err(satz) => BankZustand::Fehlt(satz),
        },
    }
}

/// Steuerpfad: der Satz, wenn diese Bank fehlt oder sich nicht laden liess, sonst `None` (auch während sie lädt).
pub fn fehlsatz(k: BankKennung) -> Option<String> {
    match zustand(k) {
        BankZustand::Fehlt(satz) => Some(satz),
        // Gerade angestossen: Ob der Ordner überhaupt da ist, lässt sich schon sagen.
        BankZustand::Laedt => finde(k).err(),
        BankZustand::Ruht | BankZustand::Bereit => None,
    }
}

/// `GET /klangbaenke`: je Bank Nummer, Name, Zustand (`ruht`, `laedt`, `bereit`, `fehlt`) und der Satz dazu. `wach` sagt, ob
/// sie im Arbeitssatz liegt; eine freigegebene bleibt `bereit`.
pub fn als_json() -> serde_json::Value {
    let baenke: Vec<serde_json::Value> = BankKennung::ALLE
        .iter()
        .map(|k| {
            let (wort, satz) = match zustand(*k) {
                BankZustand::Ruht => ("ruht", None),
                BankZustand::Laedt => (
                    "laedt",
                    Some(format!("Die Klangbank „{}“ wird geladen.", k.name())),
                ),
                BankZustand::Bereit => ("bereit", None),
                BankZustand::Fehlt(satz) => ("fehlt", Some(satz)),
            };
            let bank = REGISTER[*k as usize].get();
            serde_json::json!({
                "nummer": *k as u8,
                "kennung": k.ordner(),
                "name": k.name(),
                "zustand": wort,
                "satz": satz,
                "mib": bank.map(|b| b.mib().round()),
                "wach": WACHE.ist_wach(*k),
            })
        })
        .collect();
    serde_json::json!({ "baenke": baenke })
}
