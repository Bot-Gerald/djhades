//! Die Buchhaltung des gemeinsamen Livebudgets.
//!
//! Der Sequenzer zählt seine klingenden Stimmen und gibt auf Anweisung des Mixers die unwichtigsten ab. Die Grenze und
//! die Verteilung über alle Sequenzer liegen im Mixer (`audio/engine/livebudget.rs`): Gestohlen wird erst, wenn die
//! Summe aller gerechneten Sequenzer die Grenze überschreitet.
//!
//! Offline-Sequenzer schalten nichts ein, zählen nichts und verlieren nichts. Keine Allokation, keine Freigabe, keine
//! Sperre, keine Panik: feste Felder, geprüfte Zugriffe, eine Kandidatenliste auf dem Stapel.
use super::{Klangart, MAX_POLY_STIMMEN, MAX_STIMMEN, Sequenzer};
use std::cmp::Ordering;

/// Wie viele Stimmeneinheiten ein Ton einer Klangart im Livebudget zählt: seine Kosten je Frame durch die Einheit
/// von 62 ns (`audio/engine/livebudget.rs`), aufgerundet. Eine Gerätestimme trägt ihr Gewicht in ihren Merkmalen
/// (`geraete::Merkmale`, Katalogfeld `gewicht`).
pub(super) fn gewicht(art: Klangart) -> u8 {
    match art {
        Klangart::MetalHat => 2,
        Klangart::Geraet(g) => g.merkmale().gewicht,
        _ => 1,
    }
}

/// Vier Bitebenen tragen die Gewichte 1 bis 15 der Legacy-Spuren: Ebene `k` hält je Spur das Bit `k` ihres Gewichts.
/// Die Summe über die klingenden Spuren ist damit vier Bitzählungen statt einer Schleife über 64 Spuren.
const EBENEN: usize = 4;
const _: () = assert!(super::geraete::GEWICHT_MAX as usize == (1 << EBENEN) - 1);

/// Schreibt das Gewicht einer Spur in die Ebenen. Echtzeit-fest.
#[inline]
fn schreibe_gewicht(ebenen: &mut [u64; EBENEN], i: usize, gewicht: u8) {
    let bit = 1u64.checked_shl(i as u32).unwrap_or(0);
    for (k, ebene) in ebenen.iter_mut().enumerate() {
        if gewicht & (1 << k) != 0 {
            *ebene |= bit;
        } else {
            *ebene &= !bit;
        }
    }
}

/// Die Einheiten der Spuren in `maske`.
#[inline]
fn einheiten(ebenen: &[u64; EBENEN], maske: u64) -> u32 {
    ebenen
        .iter()
        .enumerate()
        .fold(0, |n, (k, ebene)| n + ((maske & ebene).count_ones() << k))
}

/// So lange ist ein frisch angeschlagener Ton vor dem Klau geschützt, auch gegen ältere Töne eines höheren Rangs:
/// Gestohlen würde sonst ausgerechnet der neue statt des alten. 20 ms decken den Einschwingvorgang der
/// Schlagzeugklänge und sind kürzer als ein Sechzehntel bei 300 BPM; danach ordnet das Alter vor dem Pegel, darum
/// verliert auch ein langsam ansteigendes Pad nicht gegen ältere, lautere Töne seines Rangs.
const SCHUTZ_S: f64 = 0.020;

/// Die Halbwertszeit des Pegelhalters einer Legacy-Spur: Der Pegel ist die gehaltene Spitze, die mit 50 ms
/// Halbwertszeit abfällt — ruhiger als der letzte Abtastwert, der bei jedem Nulldurchgang null wäre.
const PEGEL_HALBWERT_S: f64 = 0.050;

/// Unter diesem Betrag (−80 dBFS) braucht der letzte Wert einer abgegebenen Stimme keine Blende: Der Sprung auf null
/// ist unhörbar.
pub(super) const HALTWERT_MIN: f32 = 1.0e-4;

/// Ab diesem Betrag (−50 dBFS) fehlt eine abgegebene Stimme hörbar. Leisere Ausklänge zählen für [`Sequenzer::live_gekuerzt`]
/// nicht: Sie vermisst niemand, und die Anzeige dafür schlüge dauernd an.
const HOERBAR_AB: f32 = 3.0e-3;

#[derive(Debug)]
pub(super) struct LiveBudget {
    /// Nur der Callback schaltet ein ([`Sequenzer::live_ein`]). Aus heißt: keine Buchhaltung, kein Klau.
    aktiv: bool,
    /// Legacy-Spuren, deren Klang oder Clip klingt — gesetzt beim Anschlag, gepflegt je gerechnetem Frame.
    active: u64,
    /// Das Gewicht des Klangs je Legacy-Spur ([`gewicht`]) in Bitebenen; ohne Zuweisung 1.
    ebenen: [u64; EBENEN],
    /// Das Gewicht der Spurstufe je Spur ([`super::geraete::spurstufe`]) und welche Stufen gerade rechnen.
    stufen_ebenen: [u64; EBENEN],
    stufen_wach: u64,
    /// Legacy-Spuren, die seit ihrem letzten Klau mindestens einen Frame ausgegeben haben: Nur deren letzter Wert wird
    /// beim Klau gehalten. Ein noch nie gehörter Ton braucht keinen Ausklang.
    rendered: u64,
    /// Der zuletzt ausgegebene Wert je Legacy-Spur — der Haltewert eines Klaus.
    last: [f32; MAX_STIMMEN],
    /// Derselbe Haltewert für die rechte Seite; bei einer Monospur gleich `last`.
    last_r: [f32; MAX_STIMMEN],
    /// Gehaltene Spitze je Legacy-Spur (Opferordnung: leiser zuerst).
    pegel: [f32; MAX_STIMMEN],
    /// Die Uhr beim letzten Anschlag je Legacy-Spur (Opferordnung: älter zuerst; Schutz junger Töne).
    anschlag: [u64; MAX_STIMMEN],
    uhr: u64,
    zuwachs: bool,
    gekuerzt: u64,
    /// Abfall des Pegelhalters je Frame.
    abklingen: f32,
    /// Schutzzeit in Frames.
    schutz: u64,
}

impl LiveBudget {
    pub(super) fn neu(abtastrate: f64) -> Self {
        let rate = abtastrate.max(1.0);
        Self {
            aktiv: false,
            active: 0,
            ebenen: [u64::MAX, 0, 0, 0],
            stufen_ebenen: [0; EBENEN],
            stufen_wach: 0,
            rendered: 0,
            last: [0.0; MAX_STIMMEN],
            last_r: [0.0; MAX_STIMMEN],
            pegel: [0.0; MAX_STIMMEN],
            anschlag: [0; MAX_STIMMEN],
            uhr: 0,
            zuwachs: false,
            gekuerzt: 0,
            abklingen: (0.5f64).powf(1.0 / (PEGEL_HALBWERT_S * rate)) as f32,
            schutz: (SCHUTZ_S * rate) as u64,
        }
    }

    /// Ein gerechneter Frame einer Legacy-Spur: Wert je Seite, Pegel und ob sie danach noch klingt.
    ///
    /// Der Pegel ist der der lauteren Seite.
    #[inline]
    pub(super) fn record_legacy_sample(
        &mut self,
        i: usize,
        value: f32,
        value_r: f32,
        active: bool,
    ) {
        if !self.aktiv {
            return;
        }
        if let (Some(last), Some(last_r), Some(pegel)) = (
            self.last.get_mut(i),
            self.last_r.get_mut(i),
            self.pegel.get_mut(i),
        ) {
            *last = value;
            *last_r = value_r;
            *pegel = value.abs().max(value_r.abs()).max(*pegel * self.abklingen);
        }
        let bit = 1u64.checked_shl(i as u32).unwrap_or(0);
        self.rendered |= bit;
        if active {
            self.active |= bit;
        } else {
            self.active &= !bit;
        }
    }

    /// Ein Anschlag, Klang- oder Clipwechsel einer Legacy-Spur. Ein Anschlag (`neu`) setzt Alter und Pegel zurück und
    /// meldet dem Mixer einen möglichen Zuwachs.
    #[inline]
    pub(super) fn record_legacy_trigger(&mut self, i: usize, active: bool, neu: bool) {
        if !self.aktiv {
            return;
        }
        let bit = 1u64.checked_shl(i as u32).unwrap_or(0);
        if active {
            if self.active & bit == 0 || neu {
                self.zuwachs = true;
            }
            self.active |= bit;
            if neu {
                if let Some(a) = self.anschlag.get_mut(i) {
                    *a = self.uhr;
                }
                if let Some(p) = self.pegel.get_mut(i) {
                    *p = 0.0;
                }
            }
        } else {
            self.active &= !bit;
        }
    }

    /// Der Klang einer Legacy-Spur hat gewechselt: das Gewicht seines Tons und das der Stufe hinter der Spur.
    #[inline]
    pub(super) fn setze_gewicht(&mut self, i: usize, ton: u8, stufe: u8) {
        schreibe_gewicht(
            &mut self.ebenen,
            i,
            ton.clamp(1, super::geraete::GEWICHT_MAX),
        );
        schreibe_gewicht(
            &mut self.stufen_ebenen,
            i,
            stufe.min(super::geraete::GEWICHT_MAX),
        );
    }

    /// Das Gewicht eines Tons der Legacy-Spur `i`.
    #[inline]
    fn gewicht_von(&self, i: usize) -> u8 {
        einheiten(&self.ebenen, 1u64.checked_shl(i as u32).unwrap_or(0)) as u8
    }

    /// Ob die Stufe hinter der Spur gerade rechnet.
    #[inline]
    pub(super) fn stufe(&mut self, i: usize, wach: bool) {
        if !self.aktiv {
            return;
        }
        let bit = 1u64.checked_shl(i as u32).unwrap_or(0);
        if wach {
            self.stufen_wach |= bit;
        } else {
            self.stufen_wach &= !bit;
        }
    }

    #[inline]
    pub(super) fn instanz_gestartet(&mut self) {
        if self.aktiv {
            self.zuwachs = true;
        }
    }

    /// Ein Frame ist gerechnet.
    #[inline]
    pub(super) fn tick(&mut self) {
        if self.aktiv {
            self.uhr = self.uhr.wrapping_add(1);
        }
    }
}

/// Der Rang eines Tons auf einer stummen Spur: Ihn hört gerade niemand.
pub(super) const RANG_STUMM: u8 = 0;
/// Der Rang eines losgelassenen Einzeltons und jeder klingenden Legacy-Spur (siehe [`Kandidat::rang`]).
pub(super) const RANG_LOS: u8 = 7;

/// Ein Opferkandidat. Kleiner heißt: eher abzugeben.
#[derive(Debug, Clone, Copy)]
pub(super) struct Kandidat {
    /// Jünger als die Schutzzeit: kommt erst dran, wenn nichts anderes mehr da ist.
    pub(super) jung: bool,
    /// 0 = Ton einer stummen Spur ([`RANG_STUMM`]). Fremde Töne: 2 = Ausklang, 4 = losgelassener Ton eines mehrstimmigen
    /// Geräts, 7 = losgelassener Einzelton (Kick, Bass) oder Legacy-Ton, 8 = Haltepedal, 9 = gehalten. Töne einer
    /// nachgiebigen Klangart: 1 = Ausklang, 3 = losgelassen, 5 = Haltepedal, 6 = gehalten.
    pub(super) rang: u8,
    /// Gehaltene Spitze (Legacy) bzw. letzter Betrag (Instanz): leiser zuerst.
    pub(super) pegel: f32,
    pub(super) alter: u64,
    pub(super) einheiten: u8,
    /// 0 = Legacy-Spur, 1 = Hauptinstanz, 2 = Ausklanginstanz.
    pub(super) art: u8,
    pub(super) index: u8,
}

impl Kandidat {
    pub(super) const LEER: Self = Self {
        jung: true,
        rang: u8::MAX,
        pegel: f32::INFINITY,
        alter: 0,
        einheiten: 1,
        art: u8::MAX,
        index: u8::MAX,
    };

    /// Die Opferordnung: erst alle nicht geschützten, dann Rang, Alter (älter zuerst), Pegel (leiser zuerst) — und für
    /// Gleichstand eine feste Folge, damit derselbe Zustand immer dieselbe Stimme abgibt.
    fn ordnung(a: &Self, b: &Self) -> Ordering {
        a.jung
            .cmp(&b.jung)
            .then(a.rang.cmp(&b.rang))
            .then(b.alter.cmp(&a.alter))
            .then(a.pegel.total_cmp(&b.pegel))
            .then(a.art.cmp(&b.art))
            .then(a.index.cmp(&b.index))
    }
}

impl Sequenzer {
    /// Schaltet die Buchhaltung des Livebudgets ein — nur der Callback (Mixer) tut das. Offline-Sequenzer bleiben aus.
    pub(crate) fn live_ein(&mut self) {
        self.live_budget.aktiv = true;
        // Was schon klingt, prüft das Ende des ersten Frames.
        self.live_budget.zuwachs = true;
    }

    /// Nur Tests: schaltet die Buchhaltung wieder aus — für Messfamilien, die den Sampler ohne das Livebudget
    /// messen (`callback.rs`, `owned_cpu_gate`).
    #[cfg(test)]
    pub(crate) fn live_aus(&mut self) {
        self.live_budget.aktiv = false;
        self.live_budget.zuwachs = false;
    }

    /// Wie viele Stimmeneinheiten dieser Sequenzer gerade rechnet: klingende Legacy-Spuren und belegte Instanzplätze
    /// (Haupt- und Ausklangbank, Stand des letzten Renderdurchlaufs), jede mit ihrem Gewicht, dazu die rechnenden
    /// Stufen hinter den Spuren. Gehaltene Klaureste zählen nicht — sie kosten eine Multiplikation. Ohne Livebetrieb
    /// null.
    #[inline]
    pub(crate) fn live_zahl(&self) -> usize {
        if !self.live_budget.aktiv {
            return 0;
        }
        let b = &self.live_budget;
        (einheiten(&b.ebenen, b.active) + einheiten(&b.stufen_ebenen, b.stufen_wach)) as usize
            + self.instanzstimmen.live_zahl()
    }

    #[inline]
    pub(crate) fn live_zuwachs(&mut self) -> bool {
        std::mem::take(&mut self.live_budget.zuwachs)
    }

    #[inline]
    pub(crate) fn live_gekuerzt(&mut self) -> u64 {
        std::mem::take(&mut self.live_budget.gekuerzt)
    }

    /// Eine Stufe hinter der Spur gibt nichts ab: Sie endet mit ihrer Spur.
    ///
    /// Die Ordnung: Töne stummer Spuren zuerst, geschützte junge Töne zuletzt, dazwischen Ausklänge vor losgelassenen
    /// und Legacy-Tönen vor Haltepedal vor gehaltenen, innerhalb davon älter vor jünger und leiser vor lauter. Jede
    /// abgegebene Stimme klingt über ihren gehaltenen letzten Wert in acht Millisekunden weich aus
    /// (`store_live_tail`).
    pub(crate) fn live_abgeben(&mut self, k: usize) -> usize {
        if k == 0 || !self.live_budget.aktiv {
            return 0;
        }
        let mut kandidaten = [Kandidat::LEER; MAX_STIMMEN + 2 * MAX_POLY_STIMMEN];
        let mut n = 0;
        let uhr = self.live_budget.uhr;
        let schutz = self.live_budget.schutz;
        let stumm = self.mix.stumme_spuren();
        let mut bits = self.live_budget.active;
        while bits != 0 {
            let i = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let alter = uhr.wrapping_sub(self.live_budget.anschlag.get(i).copied().unwrap_or(uhr));
            let still = stumm & 1u64.checked_shl(i as u32).unwrap_or(0) != 0;
            if let Some(platz) = kandidaten.get_mut(n) {
                *platz = Kandidat {
                    jung: !still && alter < schutz,
                    rang: if still { RANG_STUMM } else { RANG_LOS },
                    pegel: self.live_budget.pegel.get(i).copied().unwrap_or(0.0),
                    alter,
                    einheiten: self.live_budget.gewicht_von(i),
                    art: 0,
                    index: i as u8,
                };
                n += 1;
            }
        }
        n = self
            .instanzstimmen
            .live_kandidaten(&mut kandidaten, n, schutz, stumm);
        let liste = match kandidaten.get_mut(..n) {
            Some(liste) => liste,
            None => return 0,
        };
        liste.sort_unstable_by(Kandidat::ordnung);
        let mut frei = 0;
        for kandidat in liste.iter() {
            if frei >= k {
                break;
            }
            let index = usize::from(kandidat.index);
            let (spur, ok) = match kandidat.art {
                0 => (Some(index), self.legacy_abgeben(index)),
                art => (
                    self.instanzstimmen.live_spur(art == 1, index),
                    self.instanzstimmen.live_abgeben(art == 1, index),
                ),
            };
            if ok {
                frei += usize::from(kandidat.einheiten);
                if kandidat.pegel >= HOERBAR_AB {
                    self.live_budget.gekuerzt |=
                        spur.map_or(0, |i| 1u64.checked_shl(i as u32).unwrap_or(0));
                }
            }
        }
        // Erst nach allen Abgaben: Die Kandidaten tragen Platznummern, die ein Verdichten verschöbe.
        self.instanzstimmen.verdichten();
        frei
    }

    /// Eine Legacy-Spur gibt ihren Ton ab: letzter Wert als weiche Blende, Klang auf seine ruhende Vorlage, Clip
    /// angehalten (der Puffer bleibt liegen), der abgelöste Klang einer laufenden Wechselrampe mit.
    fn legacy_abgeben(&mut self, i: usize) -> bool {
        let bit = 1u64.checked_shl(i as u32).unwrap_or(0);
        if let (Some(k), Some(v), Some(alt), Some(rampe), Some(clip)) = (
            self.spur.klaenge.get_mut(i),
            self.spur.klang_vorlagen.get(i),
            self.spur.verklingend.get_mut(i),
            self.spur.verklingend_rampe.get_mut(i),
            self.spur.clips.get_mut(i),
        ) {
            if self.live_budget.rendered & bit != 0 {
                let wert = self.live_budget.last.get(i).copied().unwrap_or(0.0);
                let wert_r = self.live_budget.last_r.get(i).copied().unwrap_or(0.0);
                if wert.abs().max(wert_r.abs()) >= HALTWERT_MIN {
                    self.instanzstimmen.store_live_tail(i, wert, wert_r);
                }
            }
            *k = *v;
            *alt = super::Klangzustand::Stumm;
            *rampe = 0.0;
            clip.silence_for_live_budget();
            self.live_budget.rendered &= !bit;
            self.live_budget.active &= !bit;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::sequenzer::{Klangart, Klangzustand, NotenDauer, NotenInstanzId, Stimme};

    fn live(spuren: usize) -> Sequenzer {
        let mut seq = Sequenzer::neu_mit_spuren(spuren, 48_000.0);
        // Alle Spuren rechnen mit (die Vorgabe sind vier) — sonst klänge eine Spur ab der fünften nie.
        seq.setze_stimmen_zahl(spuren as u8);
        seq.live_ein();
        seq
    }

    /// Ein Klangwechsel vor dem nächsten Frame: Die alte Belegung verschwindet aus der Zahl, die neue Instanz zählt,
    /// und nichts wird abgegeben.
    #[test]
    fn klangwechsel_vor_dem_frame_zaehlt_ohne_geisterstimme() {
        let mut seq = live(16);
        seq.setze_klang(Stimme::Kick, Klangart::Pad);
        seq.setze_klang(Stimme::Snare, Klangart::Pad);
        seq.schlage_an(Stimme::Kick, 36, 1.0, 0);
        seq.schlage_an(Stimme::Snare, 40, 1.0, 0);
        seq.naechstes();
        assert_eq!(seq.live_zahl(), 2);
        assert!(seq.live_zuwachs(), "zwei Anschläge melden Zuwachs");
        assert!(!seq.live_zuwachs(), "die Frage ist beantwortet");
        seq.setze_klang(Stimme::Kick, Klangart::Bass);
        seq.setze_klang(Stimme::Bass, Klangart::Pad);
        assert!(seq.spur.klaenge[0].ruht(), "alter Hauptplatz ist frei");
        assert_eq!(seq.live_zahl(), 1, "keine Geisterstimme");
        crate::haufenzaehler::nullen();
        let neu = seq.starte_instanz(
            Stimme::Bass,
            NotenInstanzId::legacy(3),
            60,
            100,
            NotenDauer::Gate,
        );
        seq.naechstes();
        let heap = (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben(),
        );
        assert_eq!(heap, (0, 0));
        assert!(neu.is_some());
        assert!(seq.live_zuwachs(), "eine Instanz meldet Zuwachs");
        assert_eq!(seq.live_zahl(), 2);
        assert!(!seq.spur.klaenge[1].ruht(), "unbeteiligte Stimme klingt");
    }

    /// Der PCM-Besitz bleibt am Clip, und im Callback fällt kein Byte.
    #[test]
    fn abgabe_blendet_weich_und_behaelt_den_besitz_ohne_heap() {
        let mut seq = live(16);
        seq.spur.klaenge.fill(Klangzustand::Stumm);
        seq.spur.klang_vorlagen.fill(Klangzustand::Stumm);
        let clip = std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
            vec![0.25; 48_000].into_boxed_slice(),
            1,
            48_000,
            48_000,
        ));
        assert!(
            seq.spur.clips[0]
                .setze(Some(clip.clone()), 48_000.0)
                .is_none()
        );
        // Der Sequenzer multipliziert die Summe zusätzlich mit seinem Grundpegel 0,8. Für diese Blendprobe gilt 1.
        seq.gain = 1.0;
        seq.schlage_an(Stimme::Kick, 36, 1.0, 0);
        for _ in 0..1000 {
            seq.naechstes();
        }
        let vorher = seq.naechstes();
        assert_eq!(vorher, 0.25);
        let mut werte = Vec::with_capacity(1001);
        crate::haufenzaehler::nullen();
        assert_eq!(seq.live_abgeben(1), 1);
        for _ in 0..1001 {
            werte.push(seq.naechstes());
        }
        let heap = (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben(),
        );
        assert_eq!(heap, (0, 0));
        assert_eq!(werte[0], vorher, "erste Probe hält den letzten Ausgang");
        // Die steilste Stelle der weichen Blende ist das 1,5-Fache der linearen: 1,5 · 0,25 / 384 = 0,00098 je Frame.
        let sprung = werte
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(sprung < 0.0015, "zu große Stufe: {sprung}");
        assert_eq!(*werte.last().unwrap(), 0.0);
        // Der Knick: grösste zweite Differenz der Blende gegen eine lineare Rampe derselben Länge.
        let laenge = werte.iter().position(|w| *w == 0.0).unwrap_or(werte.len());
        let knick = werte[..=laenge.min(werte.len() - 1)]
            .windows(3)
            .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
            .fold(0.0f32, f32::max);
        let linear_knick = vorher / laenge.max(1) as f32;
        assert!(
            knick < linear_knick * 0.1,
            "die Blende knickt mit {knick} (linear wären {linear_knick})"
        );
        assert_eq!(seq.live_zahl(), 0);
        assert_eq!(
            std::sync::Arc::strong_count(&clip),
            2,
            "PCM-Besitz bleibt stehen"
        );
    }

    /// Die Opferordnung.
    ///
    /// 1. Rang:
    ///
    /// Unter drei gehaltenen Pad-Instanzen und einer losgelassenen geht die losgelassene.
    /// Pegel: Unter zwei gleich alten Legacy-Tönen geht der leisere.
    #[test]
    fn opferordnung_alter_pegel_und_schutz() {
        let instanz = |seq: &mut Sequenzer, i: usize, velocity: u8| {
            seq.starte_instanz(
                Stimme::von_index(i),
                NotenInstanzId::legacy(i),
                48,
                velocity,
                NotenDauer::Gate,
            )
        };
        // 1. Rang.
        let mut seq = live(16);
        for i in 0..4 {
            seq.setze_klang(Stimme::von_index(i), Klangart::Pad);
            assert!(instanz(&mut seq, i, 100).is_some());
        }
        for _ in 0..4_800 {
            seq.naechstes();
        }
        assert!(seq.beende_instanz(NotenInstanzId::legacy(2)));
        seq.naechstes();
        assert_eq!(seq.live_zahl(), 4);
        assert!(instanz(&mut seq, 3, 0).is_none());
        seq.naechstes();
        assert_eq!(seq.live_zahl(), 4, "ungültiger Anschlag zählt nicht");
        assert_eq!(seq.live_abgeben(1), 1);
        for i in [0, 1, 3] {
            assert!(
                seq.instanzstimmen
                    .instanz_belegt_fuer_test(NotenInstanzId::legacy(i)),
                "gehaltene Instanz {i} bleibt"
            );
        }
        assert!(
            !seq.instanzstimmen
                .instanz_belegt_fuer_test(NotenInstanzId::legacy(2)),
            "die losgelassene geht zuerst"
        );

        // 2. Pegel.
        let mut seq = live(16);
        seq.setze_klang(Stimme::von_index(4), Klangart::Bass);
        seq.setze_klang(Stimme::von_index(5), Klangart::Bass);
        seq.schlage_an(Stimme::von_index(4), 40, 1.0, 48_000);
        seq.schlage_an(Stimme::von_index(5), 40, 0.1, 48_000);
        for _ in 0..4_800 {
            seq.naechstes();
        }
        assert_eq!(seq.live_abgeben(1), 1);
        assert!(
            seq.spur.klaenge[5].ruht() && !seq.spur.klaenge[4].ruht(),
            "der leisere Legacy-Ton geht"
        );

        // 3. Schutz.
        let mut seq = live(16);
        seq.setze_klang(Stimme::von_index(0), Klangart::Pad);
        seq.setze_klang(Stimme::von_index(1), Klangart::Pad);
        seq.schlage_an(Stimme::von_index(0), 48, 1.0, 96_000);
        for _ in 0..4_800 {
            seq.naechstes();
        }
        seq.schlage_an(Stimme::von_index(1), 48, 0.2, 96_000);
        seq.naechstes();
        assert_eq!(seq.live_zahl(), 2);
        assert_eq!(seq.live_abgeben(1), 1);
        assert!(
            seq.spur.klaenge[0].ruht() && !seq.spur.klaenge[1].ruht(),
            "der junge, leise Ton ist geschützt — es geht der alte, laute"
        );
        assert_eq!(seq.live_abgeben(5), 1, "zuletzt auch der junge");
        assert_eq!(seq.live_zahl(), 0);
    }

    #[test]
    fn der_chor_weicht_kick_und_bass() {
        use crate::audio::sequenzer::geraete::GeraeteStimme;
        let mut seq = live(16);
        seq.setze_klang(Stimme::von_index(0), Klangart::Kick);
        seq.setze_klang(Stimme::von_index(1), Klangart::Pad);
        seq.setze_klang(
            Stimme::von_index(2),
            Klangart::Geraet(GeraeteStimme::BankPoly),
        );
        crate::audio::klangbank::wuensche(crate::audio::klangbank::BankKennung::Chor);
        let an = |seq: &mut Sequenzer, spur: usize, id: usize, note: u8| {
            seq.starte_instanz(
                Stimme::von_index(spur),
                NotenInstanzId::legacy(id),
                note,
                100,
                NotenDauer::Gate,
            )
            .is_some()
        };
        seq.schlage_an(Stimme::von_index(0), 36, 1.0, 48_000);
        assert!(an(&mut seq, 1, 1, 40));
        for _ in 0..1_200 {
            seq.naechstes();
        }
        assert!(seq.beende_instanz(NotenInstanzId::legacy(1)));
        for (id, note) in [(20, 57), (21, 60), (22, 64)] {
            assert!(an(&mut seq, 2, id, note));
        }
        for _ in 0..64 {
            seq.naechstes();
        }
        assert!(seq.live_zahl() >= 11, "{}", seq.live_zahl());
        // Drei Chortöne zu je drei Einheiten: Neun Einheiten holt sich das Budget allein beim Chor.
        assert_eq!(seq.live_abgeben(9), 9);
        for id in [20, 21, 22] {
            assert!(
                !seq.instanzstimmen
                    .instanz_belegt_fuer_test(NotenInstanzId::legacy(id))
            );
        }
        assert!(
            seq.instanzstimmen
                .instanz_belegt_fuer_test(NotenInstanzId::legacy(1)),
            "der losgelassene fremde Ton bleibt"
        );
        assert!(!seq.spur.klaenge[0].ruht(), "die Kick bleibt");
    }

    /// Vier Töne klingen: ein gehaltener Bass auf einer stummen Spur, ein losgelassener Flächenton (mehrstimmiges
    /// Gerät), ein gehaltener Chorton und eine Kick. Der Reihe nach gehen der stumme, der losgelassene, der Chor; die
    /// Kick bleibt.
    #[test]
    fn stumme_und_losgelassene_toene_gehen_vor_dem_gehaltenen_chor() {
        use crate::audio::sequenzer::geraete::GeraeteStimme;
        crate::audio::klangbank::wuensche(crate::audio::klangbank::BankKennung::Chor);
        let mut seq = live(16);
        seq.setze_klang(Stimme::von_index(0), Klangart::Kick);
        for (spur, art) in [
            (1, GeraeteStimme::MonoOta),
            (2, GeraeteStimme::SupersawPoly),
            (3, GeraeteStimme::BankPoly),
        ] {
            seq.setze_klang(Stimme::von_index(spur), Klangart::Geraet(art));
        }
        let kennung = NotenInstanzId::legacy;
        for (spur, note) in [(1, 36), (2, 60), (3, 57)] {
            assert!(
                seq.starte_instanz(
                    Stimme::von_index(spur),
                    kennung(spur),
                    note,
                    100,
                    NotenDauer::Gate
                )
                .is_some()
            );
        }
        for _ in 0..1_200 {
            seq.naechstes();
        }
        seq.schlage_an(Stimme::von_index(0), 36, 1.0, 48_000);
        assert!(seq.beende_instanz(kennung(2)));
        seq.mix_befehl(crate::audio::sequenzer::MixBefehl::Tor(
            Stimme::von_index(1),
            false,
        ));
        for _ in 0..1_200 {
            seq.naechstes();
        }
        let da =
            |seq: &Sequenzer, i: usize| seq.instanzstimmen.instanz_belegt_fuer_test(kennung(i));
        assert_eq!([1, 2, 3].map(|i| da(&seq, i)), [true; 3], "alle klingen");
        for rest in [[false, true, true], [false, false, true], [false; 3]] {
            assert!(seq.live_abgeben(1) > 0);
            assert_eq!([1, 2, 3].map(|i| da(&seq, i)), rest);
        }
        assert!(!seq.spur.klaenge[0].ruht(), "die Kick bleibt");
    }

    /// Ohne Livebetrieb zählt und stiehlt nichts — der Offline-Weg und jeder selbständige Sequenzer.
    #[test]
    fn offline_zaehlt_und_stiehlt_nicht() {
        let mut seq = Sequenzer::neu_mit_spuren(16, 48_000.0);
        seq.setze_klang(Stimme::Kick, Klangart::Pad);
        seq.schlage_an(Stimme::Kick, 36, 1.0, 0);
        seq.naechstes();
        assert_eq!(seq.live_zahl(), 0);
        assert!(!seq.live_zuwachs());
        assert_eq!(seq.live_abgeben(4), 0);
        assert!(!seq.spur.klaenge[0].ruht());
    }
}
