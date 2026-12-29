//! Die Hades-Beatgeräte Kerberos, Hypnos, Charon, Lethe, Thanatos, Makaria, Phlegethon, Styx, Threnos und die fünf
//! Instrumente auf Klangbänken Klotho, Misenos, Tisiphone, Asphodelos und Elpenor, dazu Hekate, der große Satz aus drei
//! Bänken, und Kokytos, Schnipsel und Schleifen einer Aufnahme auf Tasten, und Tantalos, der Bass aus einer gespannten
//! Saite, und Empusa, Phasenmodulation mit Biss.
//!
//! Ein Gerät ist eine Gruppe gewöhnlicher Sequenzerspuren, deren Klangart eine
//! der Gerätestimmen ist ([`GeraeteStimme`], `Klangart::Geraet`). Was ein
//! Gerät ist, steht im [`katalog`]; was eine Spur gerade klingt, steht im
//! Laufzeitblock des Sequenzers (`geraet_werte`, eine Zeile mit
//! [`GERAET_PARAM_MAX`] Werten je Spur).

pub mod bausteine;
#[cfg(test)]
mod bild_tests;
mod charon;
mod charon_drive;
#[cfg(test)]
mod charon_drive_tests;
#[cfg(test)]
mod charon_tests;
mod elysion;
#[cfg(test)]
mod elysion_tests;
mod empusa;
mod empusa_katalog;
#[cfg(test)]
mod empusa_tests;
pub mod faecher;
#[cfg(test)]
mod fein_tests;
#[cfg(test)]
mod fundament_tests;
mod grundweite;
pub mod hekate;
mod hekate_katalog;
#[cfg(test)]
mod hekate_tests;
mod innen;
pub mod katalog;
#[cfg(test)]
mod klang_tests;
#[cfg(test)]
mod klangtafel_tests;
pub mod kokytos;
mod kokytos_chor;
pub mod kokytos_gut;
mod kokytos_katalog;
#[cfg(test)]
mod kokytos_tests;
pub mod kokytos_traeger;
#[cfg(test)]
mod kokytos_traeger_tests;
mod lethe;
#[cfg(test)]
mod lethe_tests;
#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod metall_tests;
pub mod metallbank;
mod phlegethon;
mod phlegethon_tafeln;
#[cfg(test)]
mod phlegethon_tests;
#[cfg(test)]
mod presetpegel_tests;
#[cfg(test)]
pub mod probemodell;
mod probenspiel;
#[cfg(test)]
mod probenspiel_tests;
pub mod spurstufe;
mod styx;
#[cfg(test)]
mod styx_tests;
mod tantalos;
mod tantalos_katalog;
#[cfg(test)]
mod tantalos_tests;
#[cfg(test)]
mod tests;
mod thanatos;
#[cfg(test)]
mod thanatos_tests;
mod tonkurve;
mod trommeln;
#[cfg(test)]
mod trommeln_tests;
mod vierer;

pub use grundweite::{grundweite, weite_neuer_spur};
pub use innen::Innen;
pub use katalog::*;
pub use kokytos_katalog::{WIEDERGABE, ist_material};

use super::Stimme;
use charon::Charon;
use elysion::Makaria;
use empusa::Empusa;
use hekate::Hekate;
use kokytos::Kokytos;
use lethe::Lethe;
use metallbank::{Becken, Cowbell, Hat, Metalltabellen};
use phlegethon::Phlegethon;
use probenspiel::Probenspieler;
use styx::{Einschlag, Rauschfahrt, Tonfahrt};
use tantalos::Tantalos;
use thanatos::{Blech, Grollen, Rim as ThRim, Snare as ThSnare, Tom as ThTom};
use trommeln::{Clap, Fell, Kick, Werte, schlagpegel};

/// Wie viele Einträge ein [`GeraeteSatz`] höchstens trägt: ein ganzes Kit
/// (Kerberos hat elf Rollen) in einem Ringeintrag.
pub const SATZ_MAX: usize = 16;

/// So viele Werte am Anfang der Leitung eines Stimmenplatzes beschreibt ein Gerät im Callback.
pub const LEITUNG_VORAB: usize = groesster([
    charon_drive::PLATZ,
    faecher::ZUSTAND_WERTE_MAX,
    phlegethon::PLATZ,
]);

const fn groesster(werte: [usize; 3]) -> usize {
    let mut groesster = werte[0];
    let mut i = 1;
    while i < werte.len() {
        if werte[i] > groesster {
            groesster = werte[i];
        }
        i += 1;
    }
    groesster
}

/// Wie viele Werte am Anfang der Leitung eines Stimmenplatzes die Räume von Thanatos (Clap hinter dem Drive, Grollen)
/// bei einer Rate höchstens belegen. Der Pool beschreibt auch sie vorab.
pub use thanatos::leitung_bedarf as thanatos_leitung_bedarf;

/// Die selbst gerechneten Tafeln der Thanatos-Metallstimmen: einmal je Prozess im Steuerpfad gebaut
/// (`OnceLock`, rund 0,6 MB), danach liest der Callback sie nur.
pub use thanatos::Tafeln as ThanatosTafeln;

/// Holt die Thanatos-Tafeln. Nur im Steuerpfad rufen (beim Bau des Sequenzers): Der erste Ruf rechnet und
/// alloziert; der Callback bekommt die Referenz über [`Metallquelle`].
pub fn thanatos_tafeln() -> &'static ThanatosTafeln {
    thanatos::tafeln()
}

/// Rechnet die Wellentafeln von Phlegethon, einmal je Prozess. Nur im Steuerpfad: Der erste Ruf braucht Rechenzeit
/// auf vier Fäden und rund 22 MB.
pub fn wellentafeln_bereiten() {
    phlegethon_tafeln::tafeln();
}

/// Das Klangmodell, das gerade läuft.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Modell {
    Ruhe,
    Kick(Kick),
    Fell(Fell),
    Clap(Clap),
    Hat(Hat),
    Becken(Becken),
    Cowbell(Cowbell),
    Charon(Charon),
    Lethe(Lethe),
    ThKick(thanatos::Kick),
    ThGrollen(Grollen),
    ThSnare(ThSnare),
    ThTom(ThTom),
    ThRim(ThRim),
    ThClap(thanatos::Clap),
    ThBlech(Blech),
    Makaria(Makaria),
    Wellentafel(Phlegethon),
    StyxRausch(Rauschfahrt),
    StyxTon(Tonfahrt),
    StyxSchlag(Einschlag),
    Probenspiel(Probenspieler),
    Hekate(Hekate),
    Kokytos(Kokytos),
    Tantalos(Tantalos),
    Empusa(Empusa),
    #[cfg(test)]
    Probe(probemodell::Probe),
}

/// Der laufende Zustand einer Gerätestimme.
///
/// Echtzeit-Zone. `Copy`, ohne Haufen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeraeteZustand {
    stimme: GeraeteStimme,
    abtastrate: f32,
    modell: Modell,
}

/// Das feste Feld je Stimme: Wächst ein Modell darüber hinaus, baut die Engine nicht.
const _: () = {
    assert!(core::mem::size_of::<Lethe>() <= 376);
    assert!(core::mem::size_of::<GeraeteZustand>() <= 384);
    assert!(core::mem::size_of::<super::Klangzustand>() <= 384);
};

impl GeraeteZustand {
    /// Der Zustand einer frisch gewählten Gerätestimme: still.
    #[inline]
    pub fn neu(stimme: GeraeteStimme, abtastrate: f32) -> Self {
        Self {
            stimme,
            abtastrate: abtastrate.max(1.0),
            modell: Modell::Ruhe,
        }
    }

    /// Welche Gerätestimme hier liegt.
    #[inline]
    pub fn stimme(&self) -> GeraeteStimme {
        self.stimme
    }

    /// Das Gewicht dieses Tons im Livebudget, wenn es im Ton wandert; `None`: Es gilt das der Merkmale.
    #[inline]
    pub fn gewicht_jetzt(&self) -> Option<u8> {
        match &self.modell {
            Modell::Probenspiel(p) => Some(p.gewicht()),
            Modell::Wellentafel(p) => Some(p.gewicht()),
            Modell::Lethe(l) => Some(l.gewicht()),
            Modell::Hekate(h) => Some(h.gewicht()),
            Modell::Kokytos(k) => Some(k.gewicht()),
            Modell::Empusa(e) => Some(e.gewicht()),
            _ => None,
        }
    }

    /// Schlägt an: roher Anschlag 1 bis 127 (die Akzentschwelle [`AKZENT_AB`] gilt am
    /// Rohwert), Werte in Tafelreihenfolge, Saat des Rauschens für diesen Schlag, der
    /// absolute Frame des Schlags und die Tabellen der Metallbank (nur gelesen; die
    /// Metallstimmen rechnen ihre Phasen aus dem Frame). Die Kick addiert sich auf
    /// ihren Restzustand; alle anderen beginnen neu.
    pub fn anschlag(
        &mut self,
        note: u8,
        velocity: u8,
        werte: &[f32; GERAET_PARAM_MAX],
        saat: u32,
        metall: Metallquelle,
    ) {
        let werte = begrenzt(self.stimme, werte);
        let g = schlagpegel(velocity, &werte);
        let fs = self.abtastrate;
        self.modell = match (self.stimme, self.modell) {
            (GeraeteStimme::DrumKick, Modell::Kick(mut k)) => {
                k.anschlag(fs, &werte, g, saat);
                Modell::Kick(k)
            }
            (GeraeteStimme::DrumKick, _) => {
                let mut k = Kick::default();
                k.anschlag(fs, &werte, g, saat);
                Modell::Kick(k)
            }
            (GeraeteStimme::DrumSnare, _) => Modell::Fell(Fell::snare(fs, &werte, g, saat)),
            (GeraeteStimme::DrumTom, _) => Modell::Fell(Fell::tom(fs, &werte, g, saat)),
            (GeraeteStimme::DrumRim, _) => Modell::Fell(Fell::rim(fs, &werte, g, saat)),
            (GeraeteStimme::DrumClap, _) => Modell::Clap(Clap::neu(fs, &werte, g, saat)),
            (GeraeteStimme::DrumHat, _) => match metall.tabellen {
                Some(t) => Modell::Hat(Hat::neu(fs, &werte, g, t, metall.frame)),
                None => Modell::Ruhe,
            },
            (GeraeteStimme::DrumCymbal, _) => match metall.tabellen {
                Some(t) => Modell::Becken(Becken::neu(fs, &werte, g, t, metall.frame)),
                None => Modell::Ruhe,
            },
            (GeraeteStimme::DrumBell, _) => match metall.tabellen {
                Some(t) => Modell::Cowbell(Cowbell::neu(fs, &werte, g, t, metall.frame)),
                None => Modell::Ruhe,
            },
            // Charon behält über einen Neuanschlag Phase, Filter, `fast` und `lag`.
            (GeraeteStimme::AcidLadder, Modell::Charon(mut c)) => {
                c.anschlag(fs, note, velocity, &werte);
                Modell::Charon(c)
            }
            (GeraeteStimme::AcidLadder, _) => {
                let mut c = Charon::neu(fs);
                c.starte_mit(fs, &werte);
                c.anschlag(fs, note, velocity, &werte);
                Modell::Charon(c)
            }
            // Lethe behält wie Charon Phase, Filter und Tonhöhe über einen Neuanschlag, ausser ihre Startphase gilt bei
            // jeder Note; eine neue Instanz nimmt die Saat der Spur für ihr Rauschen.
            (GeraeteStimme::MonoOta, Modell::Lethe(mut l)) if !l.beginnt_neu() => {
                l.tempo(metall.takt);
                l.anschlag(fs, note, velocity, &werte);
                l.starte_lfo(metall.takt, true);
                Modell::Lethe(l)
            }
            (GeraeteStimme::MonoOta, _) => {
                let mut l = Lethe::neu(fs, saat);
                l.starte_mit(fs, &werte);
                l.tempo(metall.takt);
                l.anschlag(fs, note, velocity, &werte);
                l.starte_lfo(metall.takt, true);
                Modell::Lethe(l)
            }
            // Thanatos: Die Kick, der Clap und das Grollen schlagen auf ihren Restzustand an (sie binden,
            // siehe `bindet`); die übrigen Stimmen beginnen neu. Nur die Kick liest die Note.
            (GeraeteStimme::VcoKick, Modell::ThKick(mut k)) => {
                k.anschlag(fs, note, velocity, &werte, saat);
                Modell::ThKick(k)
            }
            (GeraeteStimme::VcoKick, _) => {
                let mut k = thanatos::Kick::default();
                k.anschlag(fs, note, velocity, &werte, saat);
                Modell::ThKick(k)
            }
            (GeraeteStimme::RoomClap, Modell::ThClap(mut c)) => {
                c.anschlag(fs, &werte, velocity, saat);
                Modell::ThClap(c)
            }
            (GeraeteStimme::RoomClap, _) => {
                let mut c = thanatos::Clap::default();
                c.anschlag(fs, &werte, velocity, saat);
                Modell::ThClap(c)
            }
            (GeraeteStimme::KickRumble, Modell::ThGrollen(mut r)) => {
                r.anschlag(fs, &werte, velocity);
                Modell::ThGrollen(r)
            }
            (GeraeteStimme::KickRumble, _) => {
                let mut r = Grollen::default();
                r.anschlag(fs, &werte, velocity);
                Modell::ThGrollen(r)
            }
            (GeraeteStimme::VcoSnare, _) => {
                Modell::ThSnare(ThSnare::neu(fs, &werte, velocity, saat))
            }
            (GeraeteStimme::VcoTom, _) => Modell::ThTom(ThTom::neu(fs, &werte, velocity, saat)),
            (GeraeteStimme::ThreeRim, _) => Modell::ThRim(ThRim::neu(fs, &werte, velocity)),
            (GeraeteStimme::TableHat, _) => match metall.thanatos {
                Some(tf) => Modell::ThBlech(Blech::hat(fs, &werte, velocity, tf)),
                None => Modell::Ruhe,
            },
            (GeraeteStimme::TableCymbal, _) => match metall.thanatos {
                Some(tf) => Modell::ThBlech(Blech::becken(fs, &werte, velocity, tf)),
                None => Modell::Ruhe,
            },
            // Makaria: jede Note eine neue Instanz; die Saat des Schlags gibt die Startphasen.
            (GeraeteStimme::SupersawPoly, _) => {
                let mut e = Makaria::neu(fs, saat);
                e.starte_mit(fs, &werte);
                e.anschlag(fs, note, velocity, &werte);
                Modell::Makaria(e)
            }
            // Phlegethon: Einstimmig schlägt er in den klingenden Ton, mehrstimmig ist jede Note eine neue
            // Instanz.
            (GeraeteStimme::WavePoly, Modell::Wellentafel(mut p)) if p.einstimmig() => {
                p.anschlag(note, velocity, &werte, metall.takt);
                Modell::Wellentafel(p)
            }
            (GeraeteStimme::WavePoly, _) => {
                let mut p = Phlegethon::neu(fs, saat);
                p.anschlag(note, velocity, &werte, metall.takt);
                Modell::Wellentafel(p)
            }
            // Styx: Ein Neuanschlag in die klingende Instanz blendet vom zuletzt ausgegebenen Pegel; Filter, Phasen und
            // Rauschen bleiben. Eine neue Instanz nimmt die Saat des Schlags für ihr Rauschen.
            (GeraeteStimme::FxSweep, Modell::StyxRausch(mut r)) => {
                r.anschlag(fs, note, velocity, &werte, metall.takt);
                Modell::StyxRausch(r)
            }
            (GeraeteStimme::FxSweep, _) => {
                let mut r = Rauschfahrt::neu(fs, saat);
                r.anschlag(fs, note, velocity, &werte, metall.takt);
                Modell::StyxRausch(r)
            }
            (GeraeteStimme::FxTone, Modell::StyxTon(mut t)) => {
                t.anschlag(fs, note, velocity, &werte, metall.takt);
                Modell::StyxTon(t)
            }
            (GeraeteStimme::FxTone, _) => {
                let mut t = Tonfahrt::neu(fs, saat);
                t.anschlag(fs, note, velocity, &werte, metall.takt);
                Modell::StyxTon(t)
            }
            (GeraeteStimme::FxImpact, Modell::StyxSchlag(mut s)) => {
                s.anschlag(fs, note, velocity, &werte);
                Modell::StyxSchlag(s)
            }
            (GeraeteStimme::FxImpact, _) => {
                let mut s = Einschlag::neu(fs, saat);
                s.anschlag(fs, note, velocity, &werte);
                Modell::StyxSchlag(s)
            }
            // Threnos: jede Note eine neue Instanz; die Saat des Schlags verteilt die Sänger.
            (GeraeteStimme::BankPoly, _) => {
                let mut p = Probenspieler::neu(fs, saat);
                p.starte_mit(note, velocity, &werte, metall.takt);
                Modell::Probenspiel(p)
            }
            // Hekate: jede Note eine neue Instanz; Tempo und Lage führen die Schwelle über Takte.
            (GeraeteStimme::TuttiPoly, _) => {
                let mut h = Hekate::neu(fs, saat);
                h.starte_mit(note, velocity, &werte, metall.takt);
                Modell::Hekate(h)
            }
            // Kokytos: jede Note eine neue Instanz; die Aufnahme sieht erst ihr erster Takt.
            (GeraeteStimme::SlicePoly, _) => {
                let mut k = Kokytos::neu(fs, saat);
                k.starte_mit(note, velocity, &werte, metall.takt);
                Modell::Kokytos(k)
            }
            // Tantalos: Jede nicht gebundene Note reißt eine frische Saite an, darum klingen gleiche Noten gleich.
            (GeraeteStimme::TensionString, _) => {
                let mut t = Tantalos::neu(fs);
                t.anschlag(note, velocity, &werte, metall.takt);
                Modell::Tantalos(t)
            }
            // Empusa: jede Note eine neue Instanz; die Saat des Schlags verstreut die äußeren Bahnen.
            (GeraeteStimme::PhasePoly, _) => {
                let mut e = Empusa::neu(fs, saat);
                e.anschlag(note, velocity, &werte, metall.takt);
                Modell::Empusa(e)
            }
            #[cfg(test)]
            (GeraeteStimme::Probe, _) => {
                Modell::Probe(probemodell::Probe::neu(fs, note, velocity, &werte, saat))
            }
        };
    }

    /// Ob ein neuer Schlag an diese laufende Instanz bindet, statt eine neue zu
    /// beginnen: die Kick, solange sie lebt; Charon und Lethe, wenn die vorige Note
    /// noch gehalten ist; alle anderen nie.
    #[inline]
    pub fn bindet(&self, vorige_gehalten: bool) -> bool {
        match self.stimme {
            GeraeteStimme::DrumKick | GeraeteStimme::VcoKick | GeraeteStimme::RoomClap => {
                !self.ruht()
            }
            // Das Grollen der Thanatos-Kick nimmt jeden Schlag auf seinen laufenden Zustand.
            GeraeteStimme::KickRumble => true,
            GeraeteStimme::AcidLadder | GeraeteStimme::MonoOta | GeraeteStimme::TensionString => {
                vorige_gehalten && !self.ruht()
            }
            // Eine Klangbank bindet nur, wenn die Spur gleitet (Regler Gleiten über null); welcher Ton eines Akkords an
            // welchen geht, sucht der Pool ([`Self::bindet_je_ton`]).
            GeraeteStimme::BankPoly => {
                vorige_gehalten && matches!(&self.modell, Modell::Probenspiel(p) if p.gleitet())
            }
            // Phlegethon bindet in der Spielart „gebunden“.
            GeraeteStimme::WavePoly => {
                vorige_gehalten && matches!(&self.modell, Modell::Wellentafel(p) if p.bindet())
            }
            // Empusa gleitet wie eine Klangbank, sobald ihr Regler Gleiten über null steht.
            GeraeteStimme::PhasePoly => {
                vorige_gehalten && matches!(&self.modell, Modell::Empusa(e) if e.gleitet())
            }
            _ => false,
        }
    }

    #[inline]
    pub fn daempft(&self) -> bool {
        match &self.modell {
            Modell::Probenspiel(p) => p.daempft(),
            Modell::Empusa(e) => e.daempft(),
            _ => false,
        }
    }

    /// Ein neuer Schlag der Spur dämpft diese klingende Instanz. Echtzeit-fest: ein `powf`.
    #[inline]
    pub fn daempfe(&mut self) {
        match &mut self.modell {
            Modell::Probenspiel(p) => p.daempfe(),
            Modell::Empusa(e) => e.daempfe(),
            _ => {}
        }
    }

    /// Ob beim Binden jeder Ton für sich geht: Die Klangbänke und Empusa führen einen gehaltenen Akkord Stimme für Stimme in
    /// den nächsten, statt die Spur auf einen Ton zu ziehen. Echtzeit-fest: ein Vergleich.
    #[inline]
    pub fn bindet_je_ton(&self) -> bool {
        matches!(
            self.stimme,
            GeraeteStimme::BankPoly | GeraeteStimme::PhasePoly
        )
    }

    /// Ob ein neuer Schlag diese noch klingende Instanz übernimmt, auch ohne zu binden:
    /// Charon ist eine Instanz je Spur, deren Phase, Filter, `fast` und `lag` einen
    /// Neuanschlag überdauern; Lethe ebenso mit Phase, Filter, Tonhöhe und Hüllkurve.
    /// Erst wenn sie ruht, beginnt eine neue Instanz in Ruhe.
    #[inline]
    pub fn uebernimmt(&self) -> bool {
        // Phlegethon ist nur in seinen einstimmigen Spielarten eine Instanz je Spur.
        if let Modell::Wellentafel(p) = &self.modell {
            return p.einstimmig();
        }
        // Lethe mit Startphase bei jeder Note beginnt in Ruhe; diese Instanz klingt über die kurze Rampe aus.
        if let Modell::Lethe(l) = &self.modell {
            return !l.beginnt_neu() && !l.ruht();
        }
        // Tantalos beginnt mit jeder nicht gebundenen Note in Ruhe; die alte Saite klingt über die kurze Rampe aus.
        if matches!(self.modell, Modell::Tantalos(_)) {
            return false;
        }
        // Makaria spielt mehrstimmig: Eine neue Note ist immer eine neue Instanz.
        self.stimme.hat_tonhoehe() && !self.stimme.ist_poly() && !self.ruht()
    }

    /// Ob diese noch klingende Instanz einer neuen Note weicht: im Raster klingt sie dann über die Choke-Rampe aus, statt
    /// im selben Frame von ihrem Pegel auf null zu springen. Das betrifft die mehrstimmigen Klangarten, Lethe mit
    /// Startphase bei jeder Note und Tantalos.
    #[inline]
    pub fn loest_ab(&self) -> bool {
        (self.stimme.ist_poly() || matches!(self.modell, Modell::Lethe(_) | Modell::Tantalos(_)))
            && !self.ruht()
            && !self.uebernimmt()
    }

    /// Bindet einen neuen Schlag an diese Instanz. Für die Kick ist das ihr Anschlag
    /// auf den Restzustand, für Charon das Gleiten zum neuen Ziel ohne neuen
    /// Hauptimpuls.
    #[inline]
    pub fn binde(
        &mut self,
        note: u8,
        velocity: u8,
        werte: &[f32; GERAET_PARAM_MAX],
        saat: u32,
        metall: Metallquelle,
    ) {
        if let (GeraeteStimme::AcidLadder, Modell::Charon(c)) = (self.stimme, &mut self.modell) {
            let werte = begrenzt(GeraeteStimme::AcidLadder, werte);
            c.binde(self.abtastrate, note, velocity, &werte);
            return;
        }
        if let (GeraeteStimme::MonoOta, Modell::Lethe(l)) = (self.stimme, &mut self.modell) {
            let werte = begrenzt(GeraeteStimme::MonoOta, werte);
            l.tempo(metall.takt);
            l.binde(self.abtastrate, note, velocity, &werte);
            l.starte_lfo(metall.takt, false);
            return;
        }
        if let (GeraeteStimme::BankPoly, Modell::Probenspiel(p)) = (self.stimme, &mut self.modell) {
            let werte = begrenzt(GeraeteStimme::BankPoly, werte);
            p.binde(note, velocity, &werte, metall.takt);
            return;
        }
        if let (GeraeteStimme::WavePoly, Modell::Wellentafel(p)) = (self.stimme, &mut self.modell) {
            p.binde(note, &begrenzt(GeraeteStimme::WavePoly, werte), metall.takt);
            return;
        }
        if let Modell::Tantalos(t) = &mut self.modell {
            t.binde(note, velocity, &begrenzt(self.stimme, werte), metall.takt);
            return;
        }
        if let Modell::Empusa(e) = &mut self.modell {
            e.binde(note, velocity, &begrenzt(self.stimme, werte), metall.takt);
            return;
        }
        self.anschlag(note, velocity, werte, saat, metall);
    }

    /// Gate zu: Nur Charon und Lethe haben ein Gate; die Trommeln klingen nach ihrer
    /// eigenen Zeit aus, ein Loslassen wäre dort ein Abschneiden. Die Fahrten von Styx
    /// beginnen ihre Fahne; sein Einschlag ist ein Schlag und hört kein Loslassen.
    #[inline]
    pub fn loslassen(&mut self) {
        match &mut self.modell {
            Modell::Charon(c) => c.loslassen(),
            Modell::Lethe(l) => l.loslassen(),
            Modell::Makaria(e) => e.loslassen(),
            Modell::Wellentafel(p) => p.loslassen(),
            Modell::Probenspiel(p) => p.loslassen(),
            Modell::Hekate(h) => h.loslassen(),
            Modell::Kokytos(k) => k.loslassen(),
            Modell::Tantalos(t) => t.loslassen(),
            Modell::Empusa(e) => e.loslassen(),
            Modell::StyxRausch(r) => r.loslassen(),
            Modell::StyxTon(t) => t.loslassen(),
            #[cfg(test)]
            Modell::Probe(p) => p.loslassen(),
            _ => {}
        }
    }

    /// Übernimmt den Reglerblock der Spur in eine laufende Instanz: Charon, Lethe und
    /// Makaria haben Regler, die sofort wirken. Die Trommeln nehmen die Regler mit der
    /// Wirkung `ausklang` in den klingenden Schlag (Abklingen, die Farbe der Kicks);
    /// alle anderen lesen sie am Anschlag. Eine Trommel erreicht der Block nur auf dem
    /// Weg der Hand (Live-Wert, Rampe, Griff); Fahrten und Sätze hört sie am nächsten
    /// Schlag (`Sequenzer::gib_zeile_an_instanzen`).
    #[inline]
    pub fn setze_werte(&mut self, werte: &[f32; GERAET_PARAM_MAX]) {
        let fs = self.abtastrate;
        let stimme = self.stimme;
        match &mut self.modell {
            Modell::Charon(c) => {
                c.setze_werte(fs, &begrenzt(GeraeteStimme::AcidLadder, werte));
            }
            Modell::Lethe(l) => {
                l.setze_werte(fs, &begrenzt(GeraeteStimme::MonoOta, werte));
            }
            Modell::Makaria(e) => {
                e.setze_werte(fs, &begrenzt(GeraeteStimme::SupersawPoly, werte));
            }
            Modell::Wellentafel(p) => p.setze_werte(&begrenzt(stimme, werte)),
            Modell::Probenspiel(p) => {
                p.setze_werte(&begrenzt(GeraeteStimme::BankPoly, werte));
            }
            Modell::Hekate(h) => h.setze_werte(&begrenzt(GeraeteStimme::TuttiPoly, werte)),
            Modell::Kokytos(k) => k.setze_werte(&begrenzt(GeraeteStimme::SlicePoly, werte)),
            Modell::Tantalos(t) => t.setze_werte(&begrenzt(stimme, werte)),
            Modell::Empusa(e) => e.setze_werte(&begrenzt(stimme, werte)),
            Modell::Kick(k) => k.setze_werte(fs, &begrenzt(stimme, werte)),
            Modell::Fell(f) => f.setze_werte(fs, &begrenzt(stimme, werte)),
            Modell::Clap(c) => c.setze_werte(fs, &begrenzt(stimme, werte)),
            Modell::Hat(h) => h.setze_werte(fs, &begrenzt(stimme, werte)),
            Modell::Becken(b) => b.setze_werte(fs, &begrenzt(stimme, werte)),
            Modell::Cowbell(c) => c.setze_werte(fs, &begrenzt(stimme, werte)),
            Modell::ThKick(k) => k.setze_werte(fs, &begrenzt(stimme, werte)),
            Modell::ThSnare(s) => s.setze_werte(&begrenzt(stimme, werte)),
            Modell::ThTom(t) => t.setze_werte(&begrenzt(stimme, werte)),
            Modell::ThRim(r) => r.setze_werte(&begrenzt(stimme, werte)),
            Modell::ThClap(c) => c.setze_werte(&begrenzt(stimme, werte)),
            Modell::ThBlech(b) => b.setze_werte(fs, &begrenzt(stimme, werte)),
            #[cfg(test)]
            Modell::Probe(p) => p.setze_werte(&begrenzt(stimme, werte)),
            // Die Fahrten von Styx folgen der Hand: Filterlage, Resonanz und Versatz.
            Modell::StyxRausch(r) => r.setze_werte(&begrenzt(stimme, werte)),
            Modell::StyxTon(t) => t.setze_werte(&begrenzt(stimme, werte)),
            Modell::Ruhe | Modell::ThGrollen(_) | Modell::StyxSchlag(_) => {}
        }
    }

    /// Wie [`Self::setze_werte`], mit den Reglern, die gerade die Hand führt (Bit je Platz): Makaria hört Mischung,
    /// Breite und Schichtpegel im gehaltenen Ton nur von ihr, solange die Spur nicht `elysion.mischweg` trägt. Alle
    /// anderen Stimmen rechnen wie ohne sie. Echtzeit-fest.
    #[inline]
    pub fn setze_werte_mit_hand(&mut self, werte: &[f32; GERAET_PARAM_MAX], hand: u64) {
        if let Modell::Makaria(e) = &mut self.modell {
            let werte = begrenzt(GeraeteStimme::SupersawPoly, werte);
            e.setze_werte_mit_hand(self.abtastrate, &werte, hand);
        } else {
            self.setze_werte(werte);
        }
    }

    /// Ein anderes Tempo an die laufende Instanz: Was sie im Takt rechnet, geht mit. Ohne Taktbezug ein Vergleich.
    /// Echtzeit-fest: Grundrechenarten.
    #[inline]
    pub fn setze_tempo(&mut self, takt: Takt) {
        match &mut self.modell {
            Modell::StyxRausch(r) => r.tempo(takt),
            Modell::StyxTon(t) => t.tempo(takt),
            Modell::Lethe(l) => l.tempo(takt),
            Modell::Wellentafel(p) => p.tempo(takt),
            Modell::Probenspiel(p) => p.tempo(takt),
            Modell::Hekate(h) => h.tempo(takt),
            Modell::Kokytos(k) => k.tempo(takt),
            Modell::Tantalos(t) => t.tempo(takt),
            Modell::Empusa(e) => e.tempo(takt),
            _ => {}
        }
    }

    /// Das nächste Sample ohne Leitung: Charons Drive bleibt aus (für die Prüfvektoren).
    #[cfg(test)]
    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        self.naechstes_mit(&mut [])
    }

    /// Das nächste Sample. `leitung` ist der vorab angelegte Speicher des Stimmenplatzes
    /// (die Pluck-Leitung); Charons Drive legt dort seine Verläufe ab. Ist sie zu kurz,
    /// bleibt der Drive aus.
    #[inline]
    pub fn naechstes_mit(&mut self, leitung: &mut [f32]) -> f32 {
        let fs = self.abtastrate;
        match &mut self.modell {
            Modell::Ruhe => 0.0,
            Modell::Kick(k) => k.naechstes(),
            Modell::Fell(f) => f.naechstes(),
            Modell::Clap(c) => c.naechstes(),
            Modell::Hat(h) => h.naechstes(),
            Modell::Becken(b) => b.naechstes(),
            Modell::Cowbell(c) => c.naechstes(),
            Modell::Charon(c) => c.naechstes(fs, leitung),
            Modell::Lethe(l) => l.naechstes(fs),
            Modell::Tantalos(t) => t.naechstes(leitung).0,
            Modell::ThKick(k) => k.naechstes_mit(leitung),
            Modell::ThGrollen(r) => r.naechstes_mit(leitung),
            Modell::ThSnare(s) => s.naechstes_mit(leitung),
            Modell::ThTom(t) => t.naechstes_mit(leitung),
            Modell::ThRim(r) => r.naechstes_mit(leitung),
            Modell::ThClap(c) => c.naechstes_mit(leitung),
            Modell::ThBlech(b) => b.naechstes(),
            // Monoweg: die Mitte der beiden Seiten.
            Modell::Makaria(e) => {
                let (l, r) = e.naechstes_stereo(fs);
                (l + r) * 0.5
            }
            Modell::StyxRausch(m) => {
                let (l, r) = m.naechstes_stereo(fs);
                (l + r) * 0.5
            }
            Modell::StyxTon(m) => {
                let (l, r) = m.naechstes_stereo(fs);
                (l + r) * 0.5
            }
            Modell::StyxSchlag(m) => {
                let (l, r) = m.naechstes_stereo(fs);
                (l + r) * 0.5
            }
            Modell::Probenspiel(p) => {
                let (l, r) = p.naechstes_stereo(leitung);
                (l + r) * 0.5
            }
            Modell::Wellentafel(p) => {
                let (l, r) = p.naechstes_stereo(leitung);
                (l + r) * 0.5
            }
            Modell::Hekate(h) => {
                let (l, r) = h.naechstes_stereo(leitung);
                (l + r) * 0.5
            }
            Modell::Empusa(e) => {
                let (l, r) = e.naechstes_stereo(leitung);
                (l + r) * 0.5
            }
            // Ohne die Aufnahme der Spur endet der Ton ([`Self::naechstes_stereo_aus`] reicht sie herein).
            Modell::Kokytos(k) => {
                let (l, r) = k.naechstes_stereo(leitung, None);
                (l + r) * 0.5
            }
            #[cfg(test)]
            Modell::Probe(p) => {
                let (l, r) = p.naechstes_stereo(leitung);
                (l + r) * 0.5
            }
        }
    }

    /// Ob diese Stimme zwei verschiedene Seiten liefert.
    ///
    /// An der Stimme und nicht am laufenden Modell: Die Frage stellt die Mischschleife in
    /// jedem Frame, auch solange die Instanz ruht.
    #[inline]
    pub fn ist_stereo(&self) -> bool {
        self.stimme.ist_stereo()
    }

    /// Das nächste Frame als `(links, rechts)`.
    ///
    /// Echtzeit-Zone. Ein Monomodell gibt `(w, w)` aus demselben Aufruf wie
    /// [`Self::naechstes_mit`].
    #[inline]
    pub fn naechstes_stereo_mit(&mut self, leitung: &mut [f32]) -> (f32, f32) {
        // Ein Abgleich am Platz, ohne Ausleihe: Die Arme binden nichts, der Monoweg ruft `self`.
        match self.modell {
            Modell::Ruhe
            | Modell::Kick(_)
            | Modell::Fell(_)
            | Modell::Clap(_)
            | Modell::Hat(_)
            | Modell::Becken(_)
            | Modell::Cowbell(_)
            | Modell::Charon(_)
            | Modell::Lethe(_)
            | Modell::ThKick(_)
            | Modell::ThGrollen(_)
            | Modell::ThSnare(_)
            | Modell::ThTom(_)
            | Modell::ThRim(_)
            | Modell::ThClap(_)
            | Modell::ThBlech(_) => {
                let w = self.naechstes_mit(leitung);
                (w, w)
            }
            // Makaria und Styx tragen ihr eigenes Stereobild.
            Modell::Makaria(_)
            | Modell::StyxRausch(_)
            | Modell::StyxTon(_)
            | Modell::StyxSchlag(_) => {
                let fs = self.abtastrate;
                match &mut self.modell {
                    Modell::Makaria(e) => e.naechstes_stereo(fs),
                    Modell::StyxRausch(m) => m.naechstes_stereo(fs),
                    Modell::StyxTon(m) => m.naechstes_stereo(fs),
                    Modell::StyxSchlag(m) => m.naechstes_stereo(fs),
                    _ => (0.0, 0.0),
                }
            }
            Modell::Probenspiel(_)
            | Modell::Wellentafel(_)
            | Modell::Hekate(_)
            | Modell::Kokytos(_)
            | Modell::Tantalos(_)
            | Modell::Empusa(_) => match &mut self.modell {
                Modell::Empusa(e) => e.naechstes_stereo(leitung),
                Modell::Probenspiel(p) => p.naechstes_stereo(leitung),
                Modell::Wellentafel(p) => p.naechstes_stereo(leitung),
                Modell::Hekate(h) => h.naechstes_stereo(leitung),
                Modell::Kokytos(k) => k.naechstes_stereo(leitung, None),
                Modell::Tantalos(t) => {
                    let (mitte, seite) = t.naechstes(leitung);
                    (mitte - seite, mitte + seite)
                }
                _ => (0.0, 0.0),
            },
            #[cfg(test)]
            Modell::Probe(_) => match &mut self.modell {
                Modell::Probe(p) => p.naechstes_stereo(leitung),
                _ => (0.0, 0.0),
            },
        }
    }

    /// Wie [`Self::naechstes_stereo_mit`], dazu die Aufnahme der Spur: Nur Kokytos liest sie.
    #[inline]
    pub fn naechstes_stereo_aus(
        &mut self,
        leitung: &mut [f32],
        gut: Option<&kokytos_gut::Schnipselgut>,
    ) -> (f32, f32) {
        if let Modell::Kokytos(k) = &mut self.modell {
            return k.naechstes_stereo(leitung, gut);
        }
        self.naechstes_stereo_mit(leitung)
    }

    /// Ob nichts mehr klingt.
    #[inline]
    pub fn ruht(&self) -> bool {
        match &self.modell {
            Modell::Ruhe => true,
            Modell::Kick(k) => !k.lebt(),
            Modell::Fell(f) => !f.lebt(),
            Modell::Clap(c) => !c.lebt(),
            Modell::Hat(h) => !h.lebt(),
            Modell::Becken(b) => !b.lebt(),
            Modell::Cowbell(c) => !c.lebt(),
            Modell::Charon(c) => c.ruht(),
            Modell::Lethe(l) => l.ruht(),
            Modell::ThKick(k) => !k.lebt(),
            Modell::ThGrollen(r) => !r.lebt(),
            Modell::ThSnare(s) => !s.lebt(),
            Modell::ThTom(t) => !t.lebt(),
            Modell::ThRim(r) => !r.lebt(),
            Modell::ThClap(c) => !c.lebt(),
            Modell::ThBlech(b) => !b.lebt(),
            Modell::Makaria(e) => e.ruht(),
            Modell::StyxRausch(m) => m.ruht(),
            Modell::StyxTon(m) => m.ruht(),
            Modell::StyxSchlag(m) => m.ruht(),
            Modell::Probenspiel(p) => p.ruht(),
            Modell::Wellentafel(p) => p.ruht(),
            Modell::Hekate(h) => h.ruht(),
            Modell::Kokytos(k) => k.ruht(),
            Modell::Tantalos(t) => t.ruht(),
            Modell::Empusa(e) => e.ruht(),
            #[cfg(test)]
            Modell::Probe(p) => p.ruht(),
        }
    }

    /// Einmal je Block gegen Denormals.
    pub fn saeubere(&mut self) {
        match &mut self.modell {
            Modell::Ruhe => {}
            Modell::Kick(k) => k.saeubere(),
            Modell::Fell(f) => f.saeubere(),
            Modell::Clap(c) => c.saeubere(),
            Modell::Hat(h) => h.saeubere(),
            Modell::Becken(b) => b.saeubere(),
            Modell::Cowbell(c) => c.saeubere(),
            // Charon setzt kleine Hüllkurven je Frame auf null, damit kein Blocktakt das
            // Ergebnis ändert.
            Modell::Charon(_) => {}
            // Lethe säubert je Frame und hier dasselbe noch einmal (blockunabhängig).
            Modell::Lethe(l) => l.saeubere(),
            Modell::ThKick(k) => k.saeubere(),
            Modell::ThGrollen(r) => r.saeubere(),
            Modell::ThSnare(s) => s.saeubere(),
            Modell::ThTom(t) => t.saeubere(),
            Modell::ThRim(r) => r.saeubere(),
            Modell::ThClap(c) => c.saeubere(),
            Modell::ThBlech(b) => b.saeubere(),
            Modell::Makaria(e) => e.saeubere(),
            Modell::StyxRausch(m) => m.saeubere(),
            Modell::StyxTon(m) => m.saeubere(),
            Modell::StyxSchlag(m) => m.saeubere(),
            // Der Probenspieler, Phlegethon, Hekate, Kokytos, Tantalos und Empusa säubern in jedem Takt.
            Modell::Probenspiel(_)
            | Modell::Wellentafel(_)
            | Modell::Hekate(_)
            | Modell::Kokytos(_)
            | Modell::Tantalos(_)
            | Modell::Empusa(_) => {}
            // Die Probe säubert je Frame.
            #[cfg(test)]
            Modell::Probe(_) => {}
        }
    }

    /// Die Kick dieses Zustands, wenn eine läuft (für die Prüfvektoren).
    #[cfg(test)]
    fn kick(&self) -> Option<&Kick> {
        match &self.modell {
            Modell::Kick(k) => Some(k),
            _ => None,
        }
    }

    /// Charon dieses Zustands, wenn er läuft (für die Prüfvektoren).
    #[cfg(test)]
    fn charon(&self) -> Option<&Charon> {
        match &self.modell {
            Modell::Charon(c) => Some(c),
            _ => None,
        }
    }

    /// Lethe dieses Zustands, wenn er läuft (für die Prüfvektoren).
    #[cfg(test)]
    fn lethe(&self) -> Option<&Lethe> {
        match &self.modell {
            Modell::Lethe(l) => Some(l),
            _ => None,
        }
    }

    /// Der Clap dieses Zustands, wenn einer läuft (für die Prüfvektoren).
    #[cfg(test)]
    fn clap(&self) -> Option<&Clap> {
        match &self.modell {
            Modell::Clap(c) => Some(c),
            _ => None,
        }
    }
}

/// Tempo und Lage eines Anschlags im Takt: Der Sequenzer kennt beides, ein Gerät mit Reglern im Takt liest es am Anschlag
/// (und das Tempo noch einmal, wenn es sich im Lauf ändert). Ein Takt sind vier Viertel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Takt {
    /// Frames je Takt; 0 heisst unbekannt, dann gelten Sekunden und Hz.
    pub frames: f32,
    pub lage: f64,
}

impl Takt {
    /// Ohne Tempo.
    pub const OHNE: Self = Self {
        frames: 0.0,
        lage: 0.0,
    };

    /// Der Takt beim Tempo `bpm` und der Rate `fs`, `seit` Frames nach dem Anfang des Laufs.
    #[inline]
    pub fn neu(bpm: f64, fs: f64, seit: u64) -> Self {
        let frames = 240.0 * fs / bpm;
        if frames.is_finite() && frames >= 1.0 {
            Self {
                frames: frames as f32,
                lage: seit as f64 / frames,
            }
        } else {
            Self::OHNE
        }
    }
}

/// Was ein Anschlag für die Metallbank braucht: der absolute Frame des Schlags und
/// die Tabellen der Abtastrate, gerechnet im Steuerpfad. Ohne Tabellen
/// ([`Metallquelle::OHNE`]) bleiben die Metallstimmen still; das gilt nur für den
/// allgemeinen Weg `Klangzustand::anschlag`, den der Sequenzer für Gerätestimmen
/// nicht nimmt.
#[derive(Debug, Clone, Copy)]
pub struct Metallquelle {
    pub frame: u64,
    pub takt: Takt,
    pub tabellen: Option<&'static Metalltabellen>,
    /// Die Tafeln der Thanatos-Metallstimmen; ohne sie schweigen Hats, Crash und Ride von Thanatos.
    pub thanatos: Option<&'static ThanatosTafeln>,
}

impl Metallquelle {
    /// Ohne Tabellen: Die Metallstimmen schweigen.
    pub const OHNE: Self = Self {
        frame: 0,
        takt: Takt::OHNE,
        tabellen: None,
        thanatos: None,
    };
}

/// Die Werte einer Spur, begrenzt auf die Tafel; nicht Endliches wird die Vorgabe.
/// Echtzeit-fest: ein Vergleich je Platz der Tafel, dazu je Regler ein `is_finite`
/// und ein `clamp`.
#[inline]
fn begrenzt(stimme: GeraeteStimme, werte: &[f32; GERAET_PARAM_MAX]) -> Werte {
    let mut aus = *werte;
    for (wert, p) in aus.iter_mut().zip(tafel(stimme)) {
        *wert = if wert.is_finite() {
            wert.clamp(p.min as f32, p.max as f32)
        } else {
            p.vorgabe as f32
        };
    }
    aus
}

/// Ein Eintrag eines [`GeraeteSatz`]: die Werte einer Spur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeraeteEintrag {
    pub stimme: Stimme,
    pub art: GeraeteStimme,
    /// Der Laufzeitblock in der Reihenfolge der Tafel; freie Plätze sind 0.
    pub werte: [f32; GERAET_PARAM_MAX],
    /// Spurpegel in dB, wenn der Satz ihn mitbringt.
    pub pegel_db: Option<f32>,
    pub saat: u32,
}

impl GeraeteEintrag {
    /// Ein Eintrag mit den Vorgaben der Tafel.
    pub fn vorgabe(stimme: Stimme, art: GeraeteStimme) -> Self {
        Self {
            stimme,
            art,
            werte: vorgaben(art),
            pegel_db: None,
            saat: 0,
        }
    }
}

/// Mehrere Spuren auf einmal: Preset, Laden, Rückgängig. Ein Kit wechselt so in
/// einem Ringeintrag statt Spur für Spur.
///
/// Kommt als `Box` aus dem Steuerpfad und fährt über den Müllring zurück
/// (`Abfall::Geraetesatz`); im Callback wird nichts angelegt und nichts
/// freigegeben.
#[derive(Debug, Clone, PartialEq)]
pub struct GeraeteSatz {
    /// Wie viele der [`Self::eintraege`] gelten, höchstens [`SATZ_MAX`].
    pub n: u8,
    pub eintraege: [GeraeteEintrag; SATZ_MAX],
}

impl GeraeteSatz {
    /// Ein leerer Satz.
    pub fn neu() -> Self {
        Self {
            n: 0,
            eintraege: [GeraeteEintrag::vorgabe(Stimme::Kick, GeraeteStimme::DrumKick); SATZ_MAX],
        }
    }

    /// Hängt einen Eintrag an; `false`, wenn der Satz voll ist.
    pub fn anhaengen(&mut self, eintrag: GeraeteEintrag) -> bool {
        let i = usize::from(self.n);
        if i >= SATZ_MAX {
            return false;
        }
        self.eintraege[i] = eintrag;
        self.n += 1;
        true
    }

    /// Die gültigen Einträge. Echtzeit-fest: begrenzt, ohne Panik.
    #[inline]
    pub fn gueltige(&self) -> &[GeraeteEintrag] {
        let n = usize::from(self.n).min(SATZ_MAX);
        self.eintraege.get(..n).unwrap_or(&[])
    }
}

impl Default for GeraeteSatz {
    fn default() -> Self {
        Self::neu()
    }
}

/// Ein Eintrag eines [`KlangPlatz`]: die Regler einer Gerätespur in einem Muster.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KlangEintrag {
    pub stimme: Stimme,
    /// Für welche Gerätestimme die Werte gelten. Trägt die Zeile der Stimme im Callback eine andere, übergeht der
    /// Platz sie: Eine veraltete Tafel schreibt nie in einen fremden Klang.
    pub art: GeraeteStimme,
    /// Der Laufzeitblock in der Reihenfolge der Tafel; freie Plätze sind 0.
    pub werte: [f32; GERAET_PARAM_MAX],
    /// Der Spurpegel als fertiger Faktor, im Steuerpfad aus dB gerechnet wie bei [`GeraeteEintrag::pegel_db`]
    /// (`10^(dB/20)`, dB auf −60 bis +12 begrenzt) — im Callback steht kein `powf`. `None`: Der Platz setzt keinen
    /// Pegel (der Offline-Zwilling, dort trägt ihn der kanonische Kanal).
    pub pegel: Option<f32>,
}

impl KlangEintrag {
    const LEER: Self = Self {
        stimme: Stimme::Kick,
        art: GeraeteStimme::DrumKick,
        werte: [0.0; GERAET_PARAM_MAX],
        pegel: None,
    };
}

/// Der Klangsatz eines Musters: je Gerätespur des Sequenzers ein [`KlangEintrag`], höchstens
/// [`super::MAX_STIMMEN`]. Fest und ohne Haufen; rund 9 KiB.
#[derive(Debug, Clone, PartialEq)]
pub struct KlangPlatz {
    /// Wie viele der [`Self::eintraege`] gelten.
    pub n: u8,
    pub eintraege: [KlangEintrag; super::MAX_STIMMEN],
}

impl KlangPlatz {
    /// Ein leerer Platz.
    pub fn neu() -> Self {
        Self {
            n: 0,
            eintraege: [KlangEintrag::LEER; super::MAX_STIMMEN],
        }
    }

    /// Hängt einen Eintrag an; `false`, wenn der Platz voll ist.
    pub fn anhaengen(&mut self, eintrag: KlangEintrag) -> bool {
        let i = usize::from(self.n);
        if i >= super::MAX_STIMMEN {
            return false;
        }
        self.eintraege[i] = eintrag;
        self.n += 1;
        true
    }

    /// Die gültigen Einträge. Echtzeit-fest: begrenzt, ohne Panik.
    #[inline]
    pub fn gueltige(&self) -> &[KlangEintrag] {
        let n = usize::from(self.n).min(super::MAX_STIMMEN);
        self.eintraege.get(..n).unwrap_or(&[])
    }
}

impl Default for KlangPlatz {
    fn default() -> Self {
        Self::neu()
    }
}

/// Die Tafel „Klang je Muster“ eines Sequenzers: je Musterplatz (Index in `patternIds` des Besitzers, höchstens 256)
/// ein vollständiger [`KlangPlatz`] — ein Muster ohne eigenen Klang trägt den Grundklang. Das Planereignis
/// `CallbackData::Klang { platz }` am Anfang jedes Musterfensters schlägt den Platz nach.
///
/// Gebaut im Steuerpfad, als `Box` über den Ring; die verdrängte Tafel fährt über den Müllring zurück
/// (`Abfall::KlangTafel`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct KlangTafel {
    pub plaetze: Box<[KlangPlatz]>,
    /// `true`: Beim Eintreffen gilt sofort der Platz, der gerade klingt (der Folger nach einer Tat, ohne neuen
    /// Plan). `false` (Aktivierung): Der Sequenzer vergisst den klingenden Platz; das Aufholen des neuen Plans
    /// setzt ihn im ersten Block.
    pub sofort: bool,
}

impl KlangTafel {
    /// Der Platz `i`, wenn es ihn gibt. Echtzeit-fest.
    #[inline]
    pub fn platz(&self, i: u8) -> Option<&KlangPlatz> {
        self.plaetze.get(usize::from(i))
    }
}
