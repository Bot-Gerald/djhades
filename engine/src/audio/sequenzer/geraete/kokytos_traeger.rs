//! Die Kehle „Chor“ von Kokytos: Statt der Sägen des Synths singt die Chorbank den Ton, und der Vocoder des Stimmkerns gibt
//! ihr die Worte der Aufnahme ([`Traeger`]).
//!
//! Je Ton lesen Männer und Frauen, wo beide singen, sonst eine Gruppe. Jeder Leser kreist im gehaltenen Teil eines offenen
//! Vokals und beginnt an einer Stelle aus der Saat: Zwei Töne eines Akkords laufen darum nie gleich. Zone und Gewicht
//! stehen am Anschlag fest, danach folgt nur der Leseschritt dem Ton (Tonhöhe, Vibrato).
//!
//! Der Vocoder teilt durch das, was der Chor in jedem Band von selbst singt.

use std::sync::OnceLock;

use super::probenspiel::{Quelle, gruppen_bei, lies_zone, los, misch};
use crate::analyze::stimme::kern::{BAENDER, BLOCK, Tafeln, Traeger};
use crate::audio::klangbank::{self, BankKennung, Klangbank, SCHRITT_MAX, TAKT};

/// Der Vokal, der spricht: „eh“ auf dem Weg der Bank (oo, oh, ah, eh, ee). Zwischen 1 und 3 kHz, wo sich Worte unterscheiden,
/// singt er 2 bis 10 dB kräftiger als „ah“.
const VOKAL: usize = 3;
/// So viele Sekunden der Schleife misst [`bereite`] je Aufnahme.
const MESSEN_S: f64 = 0.5;

const LESER: usize = 2;
// Je Leser.
const L_GEWICHT: usize = 0; // 0: liest nicht
const L_ZONE: usize = 1; // Nummer der Zone, als Bitmuster
const L_STELLE: usize = 2; // Bankframe, ein f64 in zwei Worten
const JE_LESER: usize = 4;
/// So viele Werte der Leitung eines Tons brauchen die Leser.
pub(super) const WERTE: usize = LESER * JE_LESER;

const _: () = assert!(BLOCK == 2 * TAKT);

/// Bandpegel je Zone der Bank (nach ihrer Nummer; nur die Zonen des Trägers sind gefüllt).
static BANDPEGEL: OnceLock<Box<[[f32; BAENDER]]>> = OnceLock::new();

/// Die Zone, mit der `gruppe` die Taste `note` trägt: der Vokal in der lautesten Ebene.
#[inline]
fn zone_bei(bank: &Klangbank, gruppe: usize, note: usize) -> u16 {
    let ebene = bank.ebenen.saturating_sub(1);
    bank.zonennummer(gruppe, bank.art_am_weg(VOKAL), ebene, 0, note)
}

/// Steuerpfad (Ladefaden, vor dem Eintrag der Bank ins Register): misst, wie laut der Chor in jedem Band ist.
pub fn bereite(bank: &Klangbank) {
    BANDPEGEL.get_or_init(|| {
        let tafeln = Tafeln::neu(bank.rate as f32);
        let mut nummern: Vec<u16> = (0..bank.gruppen)
            .flat_map(|g| (0..128).map(move |note| (g, note)))
            .map(|(g, note)| zone_bei(bank, g, note))
            .filter(|n| bank.zone(*n).is_some())
            .collect();
        nummern.sort_unstable();
        nummern.dedup();
        let alle = nummern.last().map_or(0, |n| usize::from(*n) + 1);
        let mut pegel = vec![[0.0f32; BAENDER]; alle];
        for n in nummern {
            if let Some(zone) = bank.zone(n) {
                pegel[usize::from(n)] = zonenpegel(bank, zone, &tafeln);
            }
        }
        pegel.into_boxed_slice()
    });
}

/// Effektivwert je Band über beide Kanäle, ab dem Anfang der Schleife (ohne Schleife: ab dem Einsatz).
fn zonenpegel(bank: &Klangbank, zone: &klangbank::Zone, tafeln: &Tafeln) -> [f32; BAENDER] {
    let ab = zone.schleife_a.max(zone.einsatz) as usize;
    let bis = (ab + (MESSEN_S * bank.rate) as usize).min(zone.ende as usize);
    let k = bank.kanaele;
    let pcm = bank.pcm().get(ab * k..bis * k).unwrap_or(&[]);
    let mut leistung = [0.0f32; BAENDER];
    for kanal in 0..k {
        let x: Vec<f32> = pcm
            .iter()
            .skip(kanal)
            .step_by(k)
            .map(|x| f32::from(*x) * (1.0 / 32_768.0))
            .collect();
        for (l, p) in leistung.iter_mut().zip(tafeln.bandpegel(&x)) {
            *l += p * p / k as f32;
        }
    }
    leistung.map(f32::sqrt)
}

#[cfg(test)]
thread_local! {
    /// Proben: Die Bank lädt noch.
    pub(super) static OHNE_BANK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Die Bank mit ihrem Lesekern und den Bandpegeln, sobald alles da ist.
fn quelle() -> Option<(Quelle, &'static [[f32; BAENDER]])> {
    #[cfg(test)]
    if OHNE_BANK.get() {
        return None;
    }
    let pegel = BANDPEGEL.get()?;
    let (bank, kerne) = klangbank::bereit(BankKennung::Chor)?;
    Some((Quelle { bank, kerne }, pegel))
}

/// Ob der Chor jetzt singen kann. Das gilt nur für diesen Augenblick: Jeder Schritt fragt neu, niemand behält die Bank.
#[inline]
pub(super) fn bereit() -> bool {
    quelle().is_some()
}

/// Der Ton `ton` beginnt: Wer singt, und wo jeder in seine Aufnahme einsteigt.
pub(super) fn beginne(z: &mut [f32; WERTE], ton: f32, saat: u32) {
    *z = [0.0; WERTE];
    let Some((q, _)) = quelle() else {
        return;
    };
    let note = (ton + 0.5).clamp(0.0, 127.0) as usize;
    let saat = misch(saat ^ (note as u32).wrapping_mul(0x9E37_79B1));
    for (i, ((gruppe, gewicht), l)) in gruppen_bei(q.bank, ton, 0.0)
        .into_iter()
        .zip(z.as_chunks_mut::<JE_LESER>().0)
        .enumerate()
    {
        let nummer = zone_bei(q.bank, gruppe, note);
        let Some(zone) = q.bank.zone(nummer).filter(|_| gewicht > 0.001) else {
            continue;
        };
        let (a, b) = (f64::from(zone.schleife_a), f64::from(zone.schleife_b));
        // Ohne Schleife trägt die Aufnahme ab ihrem Einsatz.
        let stelle = if b > a {
            a + f64::from(los(saat, i as u32 + 1)) * (b - a)
        } else {
            f64::from(zone.einsatz)
        };
        l[L_GEWICHT] = gewicht;
        l[L_ZONE] = f32::from_bits(u32::from(nummer));
        merke_stelle(l, stelle);
    }
}

#[inline]
fn merke_stelle(l: &mut [f32; JE_LESER], stelle: f64) {
    let b = stelle.to_bits();
    l[L_STELLE] = f32::from_bits((b >> 32) as u32);
    l[L_STELLE + 1] = f32::from_bits(b as u32);
}

#[inline]
fn stelle(l: &[f32; JE_LESER]) -> f64 {
    let b = u64::from(l[L_STELLE].to_bits()) << 32 | u64::from(l[L_STELLE + 1].to_bits());
    f64::from_bits(b)
}

/// Füllt den nächsten Schritt des Trägers auf der Höhe `ton`: [`BLOCK`] Frames und wie laut sie in jedem Band sind.
pub(super) fn schritt(z: &mut [f32; WERTE], ton: f32, fs: f32, traeger: &mut Traeger) {
    traeger.an = 1;
    traeger.l = [0.0; BLOCK];
    traeger.r = [0.0; BLOCK];
    let Some((q, bandpegel)) = quelle() else {
        return;
    };
    let hoehe = f64::from((ton - 60.0) * (1.0 / 12.0)).exp2();
    let mut leistung = [0.0f32; BAENDER];
    for l in z.as_chunks_mut::<JE_LESER>().0 {
        let nummer = l[L_ZONE].to_bits() as u16;
        let (Some(zone), Some(pegel)) = (
            q.bank.zone(nummer).filter(|_| l[L_GEWICHT] > 0.0),
            bandpegel.get(usize::from(nummer)),
        ) else {
            continue;
        };
        let gewicht = l[L_GEWICHT] * zone.pegel;
        // Bankframes je Frame der Aufnahme: So viel höher klingt sie, und so weit wandern ihre Bänder.
        let lage = (zone.basis * hoehe).clamp(1.0e-3, SCHRITT_MAX);
        let je_frame = (lage * q.bank.rate / f64::from(fs)).min(SCHRITT_MAX);
        let mut ort = stelle(l);
        let g = [[gewicht * (1.0 / 32_768.0); 2]; 2];
        for t in 0..BLOCK / TAKT {
            let mut takt = [[0.0f32; 2]; TAKT];
            let weg = [0.0, TAKT as f64];
            lies_zone(q, zone, ort, je_frame, weg, 1.0, g, &mut takt);
            for (i, [l, r]) in takt.into_iter().enumerate() {
                traeger.l[t * TAKT + i] += l;
                traeger.r[t * TAKT + i] += r;
            }
            ort += TAKT as f64 * je_frame;
            if zone.schleife_b > 0 && ort >= f64::from(zone.schleife_b) {
                ort -= f64::from(zone.schleife_b - zone.schleife_a);
            }
        }
        merke_stelle(l, ort);
        let versatz = lage.log2() as f32 * BAENDER_JE_OKTAVE;
        for (k, summe) in leistung.iter_mut().enumerate() {
            let p = (k as f32 - versatz).clamp(0.0, (BAENDER - 1) as f32);
            let i = (p as usize).min(BAENDER - 2);
            let hier = pegel[i] + (pegel[i + 1] - pegel[i]) * (p - i as f32);
            *summe += (gewicht * hier).powi(2);
        }
    }
    traeger.pegel = leistung.map(f32::sqrt);
}

/// 19 Bandschritte zwischen 110 Hz und 10 kHz: 1/log2(10000/110) mal 19.
const BAENDER_JE_OKTAVE: f32 = 2.920_223;
