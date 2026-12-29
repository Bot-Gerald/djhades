//! Die Live-Tafel des Schnitts: Zeigen – Hören – Behalten für die Spurregler der Fläche.
//!
//! Je Spur des laufenden Plans ein fester Platz aus Atomics, beim Planbau angelegt. Der Befehl
//! `schnittSpurLive` schreibt hinein; der Renderer-Faden des Schnitts (`schnitt_renderer`, Steuerpfad, nicht
//! der Callback) liest sie je Block und legt Pegel, Panorama, Isolator, Filter und die Hand der Pegelfahrt
//! über eine Rampe auf die Spur. Kein Neubau, kein Job, keine Datei.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::audio::dsp::Filterart;
use crate::schnitt_kette::Kette;

/// Merkbits eines Platzes: welche Werte die Hand gerade führt.
pub const PEGEL: u32 = 1;
pub const PAN: u32 = 1 << 1;
pub const KETTE: u32 = 1 << 2;
pub const HAND: u32 = 1 << 3;

/// Unter diesem Faktor gilt ein Basiskanal als zu: Ein Verhältnis dazu wäre unendlich. Die Spur behält dann ihren
/// eingebrannten Wert, bis der nächste volle Plan kommt (−120 dB, weit unter jeder hörbaren Stufe).
const BASIS_ZU: f32 = 1e-6;

/// Höchstens so weit hebt die Hand eine im Stem eingebrannte Pegelfahrt an: +12 dB.
const HAND_VERHAELTNIS_MAX: f32 = 3.981_072;

/// Unter dieser Lage der eingebrannten Fahrt (−40 dB) rechnet die Hand kein Verhältnis: Dort hält die Spur ihren
/// eingebrannten Pegel, und `schnittSpurLive` sagt es als Satz (`LiveTafel::hand_zu_leise`).
pub const HAND_IST_MIN: f32 = 0.01;

/// Die eingebrannte Lage einer Spur im laufenden Plan — einmal beim Planbau bestimmt, danach unveränderlich.
#[derive(Debug, Clone, Copy)]
pub struct SpurBasis {
    /// Die Spurnummer, unter der die Oberfläche die Spur kennt (`Auftrag::spuren` im Altweg, die Root-Audiospur ohne
    /// Deckbindung im kanonischen Weg). `None`: über die Oberfläche nicht adressierbar (Gruppen, Instrumente).
    pub spur: Option<usize>,
    /// Spurpegel als linearer Faktor, wie er im Plan steckt.
    pub gain: f32,
    /// Panorama −1 … +1, wie es im Plan steckt.
    pub pan: f32,
    /// Die Kette, die im Plan steckt (Altweg: die Kette der Spur; kanonisch: neutral, sonst `kette_gesperrt`).
    pub kette: Kette,
    /// Warum keine Live-Kette über diese Basis gelegt werden darf, sonst `None` — im kanonischen Weg eine Kette, die
    /// schon im Stem steckt, oder klingende Effekte, hinter denen die Live-Kette anders klänge als die behaltene davor
    /// (`schnitt::arrangement`). Der Befehl antwortet dann mit diesem Satz.
    pub kette_gesperrt: Option<&'static str>,
    /// Ob die Spur im Plan eine Pegelfahrt trägt, die eine Hand ersetzen kann (Altweg: `Abspielliste::bahnen`;
    /// kanonisch: der Pegelbericht des Packs).
    pub hat_bahn: bool,
    /// Warum die Spur gar nicht live regelbar ist (eingefroren …), sonst `None`.
    pub gesperrt: Option<&'static str>,
}

impl SpurBasis {
    /// Eine Spur, die dem Altweg entspricht: alles live, die Kette ist die eigene.
    pub fn altweg(spur: usize, s: &crate::schnitt::Spur) -> Self {
        Self {
            spur: Some(spur),
            gain: crate::schnitt::db_zu_linear_bounce(s.db),
            pan: if s.pan.is_finite() {
                s.pan.clamp(-1.0, 1.0)
            } else {
                0.0
            },
            kette: s.kette.geheilt(),
            // Der Altweg rechnet die Kette selbst im Renderer und kennt keine Spureffekte; eine eingefrorene Spur weist
            // schon `gesperrt` ab.
            kette_gesperrt: None,
            hat_bahn: crate::schnitt::spurbahn(s).is_some(),
            gesperrt: s
                .eingefroren
                .then_some("Die Spur ist eingefroren: ihr Stem trägt Pegel, Panorama und Kette"),
        }
    }
}

/// Je Spur ein Platz. Alle Felder sind `f32`-Bitmuster in `AtomicU32`.
#[derive(Debug, Default)]
struct Platz {
    bits: AtomicU32,
    gain: AtomicU32,
    pan: AtomicU32,
    hand: AtomicU32,
    baender: [AtomicU32; 3],
    filter: AtomicU32,
    resonanz: AtomicU32,
    art: AtomicU32,
}

/// Was der Renderer für eine Spur rechnet: der Faktor je Kanal über der Basis, die Kette, und ob die Pegelfahrt des
/// Plans für diese Spur schweigt (die Hand führt).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveStand {
    pub faktor_l: f32,
    pub faktor_r: f32,
    pub kette: Kette,
    pub ohne_bahn: bool,
}

/// Die Tafel des laufenden Plans.
pub struct LiveTafel {
    basis: Box<[SpurBasis]>,
    plaetze: Box<[Platz]>,
    /// Zählt jede Schreibung; der Renderer liest die Plätze nur, wenn sie sich bewegt hat.
    version: AtomicU64,
    /// Kanonischer Pack: die eingebrannte Pegelfahrt je Root-Audiospur, für die Hand (Verhältnis zum Ist-Wert).
    pegel: Option<crate::ressourcen::RessourcenLeihe<crate::schnitt::arrangement::ArrangementPack>>,
}

impl std::fmt::Debug for LiveTafel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveTafel")
            .field("spuren", &self.basis.len())
            .field("version", &self.version.load(Ordering::Relaxed))
            .finish()
    }
}

fn lade(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}
fn speichere(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}
fn art_zahl(a: Filterart) -> u32 {
    match a {
        Filterart::Sweep => 0,
        Filterart::Tief => 1,
        Filterart::Hoch => 2,
        Filterart::Band => 3,
    }
}
fn art_aus(z: u32) -> Filterart {
    match z {
        1 => Filterart::Tief,
        2 => Filterart::Hoch,
        3 => Filterart::Band,
        _ => Filterart::Sweep,
    }
}

/// Ein Live-Wert, so wie ihn der Befehl bringt. `None` heisst: dieses Feld fasst der Befehl nicht an.
#[derive(Debug, Clone, Copy, Default)]
pub struct LiveWerte {
    pub gain: Option<f32>,
    pub pan: Option<f32>,
    pub kette: Option<Kette>,
    /// `Some(Some(w))`: die Hand hält `w` (linear, 0 … 1); `Some(None)`: die Hand lässt los.
    pub hand: Option<Option<f32>>,
}

impl LiveTafel {
    /// Eine Tafel ohne Plätze: Pläne, die niemand live regelt (nur die Tests bauen so).
    #[cfg(test)]
    pub fn leer() -> Self {
        Self::neu(Vec::new(), None)
    }

    /// Je Spur des Plans ein Platz; `basis[i]` gehört zu `Abspielclip::spur == i`.
    pub fn neu(
        basis: Vec<SpurBasis>,
        pegel: Option<
            crate::ressourcen::RessourcenLeihe<crate::schnitt::arrangement::ArrangementPack>,
        >,
    ) -> Self {
        let plaetze = basis.iter().map(|_| Platz::default()).collect();
        Self {
            basis: basis.into_boxed_slice(),
            plaetze,
            version: AtomicU64::new(0),
            pegel,
        }
    }

    pub fn anzahl(&self) -> usize {
        self.basis.len()
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Der Platz zu einer Spurnummer der Oberfläche.
    pub fn platz_fuer(&self, spur: usize) -> Option<usize> {
        self.basis.iter().position(|b| b.spur == Some(spur))
    }

    /// Prüft und schreibt einen Live-Wert. Gibt `Ok(geaendert)` zurück; ein Satz, wenn die Spur ihn nicht annimmt.
    /// Steuerpfad: wenige atomare Speicherungen, keine Allokation.
    pub fn schreibe(&self, platz: usize, w: &LiveWerte) -> Result<bool, String> {
        let (Some(b), Some(p)) = (self.basis.get(platz), self.plaetze.get(platz)) else {
            return Err("Diese Spur hat im laufenden Plan keinen Live-Platz".into());
        };
        if let Some(grund) = b.gesperrt {
            return Err(grund.into());
        }
        if w.kette.is_some()
            && let Some(grund) = b.kette_gesperrt
        {
            return Err(grund.into());
        }
        if matches!(w.hand, Some(Some(_))) && !b.hat_bahn {
            return Err("Die Hand braucht eine Pegelfahrt auf dieser Spur".into());
        }
        if w.gain.is_some_and(|g| !g.is_finite() || g < 0.0) {
            return Err("Pegel ist keine endliche Zahl".into());
        }
        if w.pan.is_some_and(|pan| !pan.is_finite()) {
            return Err("Panorama ist keine endliche Zahl".into());
        }
        if matches!(w.hand, Some(Some(h)) if !h.is_finite()) {
            return Err("Hand ist keine endliche Zahl".into());
        }
        let vorher = (p.bits.load(Ordering::Relaxed), self.stand_roh(platz));
        let (mut an, mut aus) = (0, 0);
        if let Some(g) = w.gain {
            speichere(&p.gain, g);
            an |= PEGEL;
        }
        if let Some(pan) = w.pan {
            speichere(&p.pan, pan.clamp(-1.0, 1.0));
            an |= PAN;
        }
        if let Some(k) = w.kette {
            let k = k.geheilt();
            for (a, v) in p.baender.iter().zip(k.baender) {
                speichere(a, v);
            }
            speichere(&p.filter, k.filter);
            speichere(&p.resonanz, k.resonanz);
            p.art.store(art_zahl(k.filter_art), Ordering::Relaxed);
            an |= KETTE;
        }
        match w.hand {
            Some(Some(h)) => {
                speichere(&p.hand, h.clamp(0.0, 1.0));
                an |= HAND;
            }
            Some(None) => aus |= HAND,
            None => {}
        }
        // Erst die Werte, dann die Merkbits, zuletzt die Version (`Release`): Der Renderer liest die Version mit
        // `Acquire` und sieht danach beides.
        if an != 0 {
            p.bits.fetch_or(an, Ordering::Relaxed);
        }
        if aus != 0 {
            p.bits.fetch_and(!aus, Ordering::Relaxed);
        }
        let geaendert = vorher != (p.bits.load(Ordering::Relaxed), self.stand_roh(platz));
        if geaendert {
            self.version.fetch_add(1, Ordering::Release);
        }
        Ok(geaendert)
    }

    /// Die Rohwerte eines Platzes zum Vergleich „hat sich etwas bewegt“.
    fn stand_roh(&self, platz: usize) -> [u32; 9] {
        let p = &self.plaetze[platz];
        [
            p.gain.load(Ordering::Relaxed),
            p.pan.load(Ordering::Relaxed),
            p.hand.load(Ordering::Relaxed),
            p.baender[0].load(Ordering::Relaxed),
            p.baender[1].load(Ordering::Relaxed),
            p.baender[2].load(Ordering::Relaxed),
            p.filter.load(Ordering::Relaxed),
            p.resonanz.load(Ordering::Relaxed),
            p.art.load(Ordering::Relaxed),
        ]
    }

    /// Braucht der Renderer die Tafel in jedem Block (auch ohne neue Version)? Ja, solange eine Hand im kanonischen
    /// Weg greift: Ihr Verhältnis zur eingebrannten Fahrt hängt von der Stelle ab.
    pub fn je_block(&self) -> bool {
        self.pegel.is_some()
            && self
                .plaetze
                .iter()
                .any(|p| p.bits.load(Ordering::Relaxed) & HAND != 0)
    }

    /// Die eingebrannte Fahrt einer Root-Spur im Block ab `frame`: der grössere Ist-Wert von Blockanfang und Blockende.
    /// So hebt die Hand in einer Einblendung nie mehr an, als das lautere Ende braucht.
    fn ist_im_block(&self, spur: usize, frame: u64) -> Option<f32> {
        let pack = self.pegel.as_ref()?;
        let an = |f: u64| {
            pack.pegelbericht
                .werte(f)
                .find(|(s, _)| usize::from(*s) == spur)
                .map(|(_, w)| w.ist)
        };
        let ende = frame.saturating_add(crate::audio::schnitt::BLOCK_FRAMES as u64 - 1);
        match (an(frame), an(ende)) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    /// Ob die Hand an Platz `platz` bei `frame` ins Leere griffe: kanonischer Weg, und die eingebrannte Fahrt liegt dort
    /// unter [`HAND_IST_MIN`]. Steuerpfad, nur zum Satz an die Oberfläche.
    pub fn hand_zu_leise(&self, platz: usize, frame: u64) -> bool {
        let Some(spur) = self.basis.get(platz).and_then(|b| b.spur) else {
            return false;
        };
        self.ist_im_block(spur, frame)
            .is_some_and(|ist| ist.is_nan() || ist < HAND_IST_MIN)
    }

    /// Was der Renderer für Platz `i` an der Stelle `frame` rechnet; `None`, wenn die Hand die Spur nicht führt.
    /// Renderer-Faden.
    pub fn stand(&self, i: usize, frame: u64) -> Option<LiveStand> {
        let (b, p) = (self.basis.get(i)?, self.plaetze.get(i)?);
        let bits = p.bits.load(Ordering::Relaxed);
        if bits == 0 {
            return None;
        }
        let gain = if bits & PEGEL != 0 {
            lade(&p.gain)
        } else {
            b.gain
        };
        let pan = if bits & PAN != 0 { lade(&p.pan) } else { b.pan };
        let (bl, br) = crate::schnitt::pan_gains(b.pan);
        let (ll, lr) = crate::schnitt::pan_gains(pan);
        let verhaeltnis = |live: f32, basis: f32| {
            if basis > BASIS_ZU { live / basis } else { 1.0 }
        };
        let mut faktor_l = verhaeltnis(gain * ll, b.gain * bl);
        let mut faktor_r = verhaeltnis(gain * lr, b.gain * br);
        let mut ohne_bahn = false;
        if bits & HAND != 0 {
            let hand = lade(&p.hand);
            match (&self.pegel, b.spur) {
                // Kanonisch: Die Fahrt steckt im Stem. Die Hand ersetzt ihren Ist-Wert an dieser Stelle — begrenzt auf
                // +12 dB und nur über −40 dB; darunter hält die Spur den eingebrannten Pegel.
                (Some(_), Some(spur)) => {
                    if let Some(ist) = self.ist_im_block(spur, frame)
                        && ist >= HAND_IST_MIN
                    {
                        let v = (hand / ist).min(HAND_VERHAELTNIS_MAX);
                        faktor_l *= v;
                        faktor_r *= v;
                    }
                }
                // Altweg: Die Fahrt rechnet der Renderer selbst; sie schweigt, die Hand gilt.
                _ => {
                    ohne_bahn = true;
                    faktor_l *= hand;
                    faktor_r *= hand;
                }
            }
        }
        let kette = if bits & KETTE != 0 {
            Kette {
                baender: [
                    lade(&p.baender[0]),
                    lade(&p.baender[1]),
                    lade(&p.baender[2]),
                ],
                filter_art: art_aus(p.art.load(Ordering::Relaxed)),
                filter: lade(&p.filter),
                resonanz: lade(&p.resonanz),
            }
        } else {
            b.kette
        };
        Some(LiveStand {
            faktor_l,
            faktor_r,
            kette,
            ohne_bahn,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn basis(gain: f32, pan: f32) -> SpurBasis {
        SpurBasis {
            spur: Some(3),
            gain,
            pan,
            kette: Kette::default(),
            kette_gesperrt: None,
            hat_bahn: true,
            gesperrt: None,
        }
    }

    #[test]
    fn ohne_live_wert_rechnet_der_renderer_nichts() {
        let t = LiveTafel::neu(vec![basis(0.5, 0.0)], None);
        assert_eq!(t.stand(0, 0), None);
        assert_eq!(t.version(), 0);
        assert_eq!(t.platz_fuer(3), Some(0));
        assert_eq!(t.platz_fuer(0), None);
    }

    #[test]
    fn der_pegel_wirkt_als_verhaeltnis_zur_basis() {
        let t = LiveTafel::neu(vec![basis(0.5, 0.0)], None);
        let w = LiveWerte {
            gain: Some(0.25),
            ..Default::default()
        };
        assert!(t.schreibe(0, &w).unwrap());
        let s = t.stand(0, 0).unwrap();
        assert!((s.faktor_l - 0.5).abs() < 1e-6 && (s.faktor_r - 0.5).abs() < 1e-6);
        assert!(!s.ohne_bahn);
        // Derselbe Wert noch einmal: keine neue Version, der Renderer bleibt in Ruhe.
        let v = t.version();
        assert!(!t.schreibe(0, &w).unwrap());
        assert_eq!(t.version(), v);
    }

    #[test]
    fn das_panorama_wirkt_je_kanal_und_ein_zugedrehter_kanal_bleibt_unberuehrt() {
        let t = LiveTafel::neu(vec![basis(1.0, 1.0)], None);
        t.schreibe(
            0,
            &LiveWerte {
                pan: Some(0.0),
                ..Default::default()
            },
        )
        .unwrap();
        let s = t.stand(0, 0).unwrap();
        // Basis ganz rechts: links ist zu (gL = 0) und bleibt bei 1, rechts unverändert 1.
        assert_eq!((s.faktor_l, s.faktor_r), (1.0, 1.0));
    }

    #[test]
    fn die_hand_ersetzt_im_altweg_die_fahrt() {
        let t = LiveTafel::neu(vec![basis(1.0, 0.0)], None);
        t.schreibe(
            0,
            &LiveWerte {
                hand: Some(Some(0.3)),
                ..Default::default()
            },
        )
        .unwrap();
        let s = t.stand(0, 0).unwrap();
        assert!(s.ohne_bahn);
        assert!((s.faktor_l - 0.3).abs() < 1e-6);
        t.schreibe(
            0,
            &LiveWerte {
                hand: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            t.stand(0, 0),
            None,
            "losgelassen und sonst nichts: die Fahrt führt wieder"
        );
    }

    #[test]
    fn gesperrte_spuren_und_eingebrannte_ketten_sagen_einen_satz() {
        let mut b = basis(1.0, 0.0);
        b.kette_gesperrt = Some("Die Kette steckt schon im Stem");
        b.hat_bahn = false;
        let mut z = basis(1.0, 0.0);
        z.gesperrt = Some("eingefroren");
        let t = LiveTafel::neu(vec![b, z], None);
        let kette = LiveWerte {
            kette: Some(Kette {
                filter: -0.5,
                ..Kette::default()
            }),
            ..Default::default()
        };
        assert!(t.schreibe(0, &kette).unwrap_err().contains("Stem"));
        let hand = LiveWerte {
            hand: Some(Some(0.5)),
            ..Default::default()
        };
        assert!(t.schreibe(0, &hand).unwrap_err().contains("Pegelfahrt"));
        assert_eq!(
            t.schreibe(1, &LiveWerte::default()).unwrap_err(),
            "eingefroren"
        );
        assert!(t.schreibe(2, &LiveWerte::default()).is_err());
        assert_eq!(t.version(), 0, "abgewiesen heisst: nichts geschrieben");
    }

    #[test]
    fn die_kette_kommt_geheilt_an() {
        let t = LiveTafel::neu(vec![basis(1.0, 0.0)], None);
        t.schreibe(
            0,
            &LiveWerte {
                kette: Some(Kette {
                    baender: [f32::NAN, 0.2, 9.0],
                    filter_art: Filterart::Tief,
                    filter: 0.4,
                    resonanz: 1.2,
                }),
                ..Default::default()
            },
        )
        .unwrap();
        let s = t.stand(0, 0).unwrap();
        assert_eq!(s.kette.baender, [0.5, 0.2, 1.0]);
        assert_eq!(s.kette.filter_art, Filterart::Tief);
        assert_eq!((s.faktor_l, s.faktor_r), (1.0, 1.0));
    }

    /// Erst prüfen, dann speichern: Ein gültiger Pegel zusammen mit einem ungültigen Panorama oder einer
    /// ungültigen Hand lässt den Platz unberührt — kein Wert, kein Merkbit, keine Version.
    #[test]
    fn ein_ungueltiger_wert_laesst_keinen_gueltigen_halb_stehen() {
        let t = LiveTafel::neu(vec![basis(0.5, 0.0)], None);
        for w in [
            LiveWerte {
                gain: Some(0.25),
                pan: Some(f32::NAN),
                ..Default::default()
            },
            LiveWerte {
                gain: Some(0.25),
                hand: Some(Some(f32::INFINITY)),
                ..Default::default()
            },
        ] {
            assert!(t.schreibe(0, &w).is_err());
            assert_eq!(t.version(), 0, "abgewiesen heisst: keine neue Version");
            assert_eq!(t.stand(0, 0), None, "und kein Merkbit");
            assert_eq!(
                lade(&t.plaetze[0].gain).to_bits(),
                0.0f32.to_bits(),
                "und kein Wert im Platz"
            );
        }
        let allein = LiveWerte {
            gain: Some(0.25),
            ..Default::default()
        };
        assert!(t.schreibe(0, &allein).unwrap(), "Kontrolle: allein gilt er");
        assert_eq!(lade(&t.plaetze[0].gain), 0.25);
        assert_eq!(t.version(), 1);
    }

    /// Zwei Schreiber verlieren kein Merkbit: Zwei Fäden setzen auf jedem Platz zugleich verschiedene Felder (Pegel
    /// und Panorama); vor jedem Platz warten sie aufeinander, damit sie sich dort wirklich treffen. Mit `fetch_or`
    /// trägt danach jeder Platz beide Bits; mit Laden und Speichern überschriebe der spätere Speicherer das Bit des
    /// früheren.
    #[test]
    fn zwei_schreiber_verlieren_kein_merkbit() {
        use std::sync::atomic::AtomicUsize;
        const N: usize = 4_000;
        let t = LiveTafel::neu(vec![basis(1.0, 0.0); N], None);
        let bereit = [AtomicUsize::new(0), AtomicUsize::new(0)];
        let schreiber = |ich: usize, w: LiveWerte| {
            for i in 0..N {
                bereit[ich].store(i + 1, Ordering::Release);
                let mut runden = 0u32;
                while bereit[1 - ich].load(Ordering::Acquire) < i + 1 {
                    runden += 1;
                    if runden.is_multiple_of(1024) {
                        std::thread::yield_now();
                    } else {
                        std::hint::spin_loop();
                    }
                }
                t.schreibe(i, &w).unwrap();
            }
        };
        std::thread::scope(|s| {
            s.spawn(|| {
                schreiber(
                    0,
                    LiveWerte {
                        gain: Some(0.5),
                        ..Default::default()
                    },
                )
            });
            s.spawn(|| {
                schreiber(
                    1,
                    LiveWerte {
                        pan: Some(0.5),
                        ..Default::default()
                    },
                )
            });
        });
        let verloren = t
            .plaetze
            .iter()
            .filter(|p| p.bits.load(Ordering::Relaxed) != PEGEL | PAN)
            .count();
        assert_eq!(
            verloren, 0,
            "{verloren} von {N} Plätzen verloren ein Merkbit"
        );
    }
}
