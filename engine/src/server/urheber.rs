//! Wer hat es gestellt.
//!
//! Der Urheber wird auf dem Steuerpfad geführt. Der Audio-Callback erfährt
//! davon nichts: keine Zeile unter `audio/`, kein Feld im Ringbefehl, keine
//! Allokation und kein Lock im Callback. Geschrieben wird an den Stellen, an
//! denen ein Befehl angenommen und im Ring ist — dieselbe Regel wie beim
//! Spiegel der Mischung.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use serde::{Serialize, Serializer};

use super::protocol::Command;
use crate::deck::{DeckId, MAX_KANAELE};

tokio::task_local! {
    /// Wer in dieser Task gerade handelt.
    static HANDELNDER: Urheber;
}

/// Wer etwas gestellt hat. Auf dem Draht: die Sitzungsnummer als Zahl
/// (`hello.sessionId`), `"engine"` oder `"unbekannt"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urheber {
    /// Eine WebSocket-Verbindung. Sitzungsnummern beginnen bei 1.
    Sitzung(u32),
    /// Die Engine selbst: der Sync-Wächter, ein Trackende, ein aufgegebenes Warten.
    Engine,
    /// Kein ausgewiesener Handelnder — die Engine weiss es nicht.
    Unbekannt,
}

const KODE_ENGINE: u32 = u32::MAX;
const KODE_UNBEKANNT: u32 = u32::MAX - 1;

impl Urheber {
    fn kode(self) -> u32 {
        match self {
            // Null heisst „niemand“ und die zwei obersten Zahlen sind vergeben:
            // Eine Sitzungsnummer dort gäbe sich als etwas anderes aus.
            Self::Sitzung(s) if s == 0 || s >= KODE_UNBEKANNT => KODE_UNBEKANNT,
            Self::Sitzung(s) => s,
            Self::Engine => KODE_ENGINE,
            Self::Unbekannt => KODE_UNBEKANNT,
        }
    }

    fn aus_kode(kode: u32) -> Option<Self> {
        match kode {
            0 => None,
            KODE_ENGINE => Some(Self::Engine),
            KODE_UNBEKANNT => Some(Self::Unbekannt),
            s => Some(Self::Sitzung(s)),
        }
    }
}

impl Serialize for Urheber {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Sitzung(nummer) => s.serialize_u32(*nummer),
            Self::Engine => s.serialize_str("engine"),
            Self::Unbekannt => s.serialize_str("unbekannt"),
        }
    }
}

/// Wer in der laufenden Task handelt; ohne Ausweis [`Urheber::Unbekannt`].
pub fn jetzt() -> Urheber {
    HANDELNDER
        .try_with(|wer| *wer)
        .unwrap_or(Urheber::Unbekannt)
}

/// Lässt eine Verbindung unter ihrer Sitzungsnummer laufen.
pub async fn als_sitzung<F: std::future::Future>(sitzung: u32, arbeit: F) -> F::Output {
    HANDELNDER.scope(Urheber::Sitzung(sitzung), arbeit).await
}

/// Führt ein Stück Steuerpfad unter einem ausgewiesenen Urheber aus.
pub fn als<R>(wer: Urheber, arbeit: impl FnOnce() -> R) -> R {
    HANDELNDER.sync_scope(wer, arbeit)
}

/// Was an einem Deck gestellt wird — die Arten, für die der Bericht einen
/// Urheber nennt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stellart {
    /// Play, Pause, Stop — und was die Engine selbst anhält.
    Lauf = 0,
    /// Seek, Beat-Jump, der Sprung auf einen Hotcue, das Zurückspulen eines Stop.
    Sprung = 1,
    /// Schleife setzen, verlegen, lösen.
    Schleife = 2,
    /// Hotcue setzen oder löschen.
    Hotcue = 3,
    Tempo = 4,
}

const ARTEN: usize = 5;

impl Stellart {
    /// Welches Deck und welche Arten ein Befehl stellt. Das Tempo steht hier
    /// nicht: Es wird an der einen Stelle eingetragen, die jeder
    /// Tempofaktor passiert (`AppState::setze_deck_pitch_ziel`) — `setPitch`,
    /// die Sync-Befehle, das Gesamttempo und der Wächter gehen alle dort durch.
    pub fn aus_befehl(befehl: &Command) -> Option<(DeckId, &'static [Stellart])> {
        const LAUF: &[Stellart] = &[Stellart::Lauf];
        // Stop hält an und spult zurück.
        const STOP: &[Stellart] = &[Stellart::Lauf, Stellart::Sprung];
        const SPRUNG: &[Stellart] = &[Stellart::Sprung];
        const SCHLEIFE: &[Stellart] = &[Stellart::Schleife];
        const HOTCUE: &[Stellart] = &[Stellart::Hotcue];
        let (deck, arten) = match befehl {
            Command::Play { deck, .. } | Command::Pause { deck, .. } => (deck, LAUF),
            // Der Cue-Knopf hält an und springt, oder er startet: Lauf und Sprung wie Stop.
            Command::Stop { deck, .. } | Command::Cue { deck, .. } => (deck, STOP),
            Command::Seek { deck, .. }
            | Command::BeatJump { deck, .. }
            | Command::JumpHotcue { deck, .. } => (deck, SPRUNG),
            Command::SetLoop { deck, .. }
            | Command::SetLoopFrames { deck, .. }
            | Command::SetBeatloop { deck, .. }
            | Command::ClearLoop { deck, .. } => (deck, SCHLEIFE),
            Command::SetHotcue { deck, .. } | Command::ClearHotcue { deck, .. } => (deck, HOTCUE),
            _ => return None,
        };
        Some((*deck, arten))
    }
}

/// Wer eine Art an einem Deck zuletzt gestellt hat.
///
/// `nr` zählt jede Stellung dieser Art an diesem Deck. Wer zwei Berichte
/// vergleicht, sieht daran, ob überhaupt jemand gestellt hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gestellt {
    pub von: Urheber,
    pub nr: u32,
    /// Die letzte Verbindung, die gestellt hat — nur genannt, wenn `von`
    /// keine ist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sitzung: Option<u32>,
    /// Der Zählerstand ihrer Stellung.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sitzung_nr: Option<u32>,
}

/// `gestellt` im Deckobjekt des Statusberichts. Steht immer da (auch leer).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckGestellt {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lauf: Option<Gestellt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sprung: Option<Gestellt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schleife: Option<Gestellt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hotcue: Option<Gestellt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tempo: Option<Gestellt>,
}

/// Zwei Zahlen in einem Atomic: oben die laufende Nummer, unten der Kode des
/// Urhebers. So liest der Bericht nie die Nummer des einen neben dem Urheber
/// des anderen.
fn packe(nr: u32, kode: u32) -> u64 {
    (u64::from(nr) << 32) | u64::from(kode)
}

fn entpacke(wert: u64) -> (u32, u32) {
    ((wert >> 32) as u32, wert as u32)
}

struct Zelle {
    /// Die letzte Stellung: Nummer und Urheber.
    letzter: AtomicU64,
    /// Die letzte Stellung einer Verbindung: ihre Nummer und die Sitzung.
    sitzung: AtomicU64,
}

impl Zelle {
    const fn neu() -> Self {
        Self {
            letzter: AtomicU64::new(0),
            sitzung: AtomicU64::new(0),
        }
    }

    fn merke(&self, wer: Urheber) {
        let kode = wer.kode();
        let alt = self
            .letzter
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |alt| {
                Some(packe(entpacke(alt).0.wrapping_add(1), kode))
            })
            .unwrap_or(0);
        if matches!(wer, Urheber::Sitzung(_)) {
            // Stellen zwei Verbindungen zugleich, gewinnt die höhere Nummer —
            // die Nummer steht oben, darum ist es ein Maximum.
            self.sitzung.fetch_max(
                packe(entpacke(alt).0.wrapping_add(1), kode),
                Ordering::AcqRel,
            );
        }
    }

    /// Trägt die Engine ein, wenn sie nicht schon als letzte dasteht. So zählt
    /// eine Beobachtung, die jeder Statusbericht wiederholt, genau einmal.
    fn merke_engine_einmal(&self) {
        let _ = self
            .letzter
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |alt| {
                let (nr, kode) = entpacke(alt);
                (kode != KODE_ENGINE).then(|| packe(nr.wrapping_add(1), KODE_ENGINE))
            });
    }

    fn lies(&self) -> Option<Gestellt> {
        let (nr, kode) = entpacke(self.letzter.load(Ordering::Acquire));
        let von = Urheber::aus_kode(kode)?;
        let (sitzung_nr, sitzung) = entpacke(self.sitzung.load(Ordering::Acquire));
        let davor = !matches!(von, Urheber::Sitzung(_)) && sitzung != 0;
        Some(Gestellt {
            von,
            nr,
            sitzung: davor.then_some(sitzung),
            sitzung_nr: davor.then_some(sitzung_nr),
        })
    }
}

/// Eine Reglerfahrt schickt je Statustakt (100 ms) rund ein Dutzend; was darüber
/// hinausgeht, nennt das Ereignis `"unbekannt"` statt es zu verschweigen.
const MISCHUNG_RING: usize = 64;

/// Das Buch der Urheber. Liegt im `AppState`, also im Steuerpfad.
pub struct Urheberbuch {
    decks: [[Zelle; ARTEN]; MAX_KANAELE],
    /// Je Zählerstand der Mischung (`mischung_stand`), wer ihn gestellt hat.
    mischung: [AtomicU32; MISCHUNG_RING],
}

impl Urheberbuch {
    pub fn neu() -> Self {
        Self {
            decks: [const { [const { Zelle::neu() }; ARTEN] }; MAX_KANAELE],
            mischung: [const { AtomicU32::new(0) }; MISCHUNG_RING],
        }
    }

    /// Erst rufen, wenn der Befehl angenommen und im Ring ist.
    pub fn merke(&self, deck: DeckId, art: Stellart, wer: Urheber) {
        self.decks[deck.index()][art as usize].merke(wer);
    }

    pub fn merke_engine_einmal(&self, deck: DeckId, art: Stellart) {
        self.decks[deck.index()][art as usize].merke_engine_einmal();
    }

    pub fn deck(&self, deck: DeckId) -> DeckGestellt {
        let zellen = &self.decks[deck.index()];
        DeckGestellt {
            lauf: zellen[Stellart::Lauf as usize].lies(),
            sprung: zellen[Stellart::Sprung as usize].lies(),
            schleife: zellen[Stellart::Schleife as usize].lies(),
            hotcue: zellen[Stellart::Hotcue as usize].lies(),
            tempo: zellen[Stellart::Tempo as usize].lies(),
        }
    }

    /// Unter dem Schloss der Mischung rufen: `stand` ist der neue Zählerstand.
    pub fn merke_mischung(&self, stand: u32, wer: Urheber) {
        self.mischung[stand as usize % MISCHUNG_RING].store(wer.kode(), Ordering::Release);
    }

    /// Wer die Mischung zwischen zwei Zählerständen gestellt hat, in der
    /// Reihenfolge des Stellens und jeder nur einmal. Unter dem Schloss der
    /// Mischung rufen.
    pub fn mischung_zwischen(&self, gesendet: u32, stand: u32) -> Vec<Urheber> {
        let anzahl = stand.wrapping_sub(gesendet) as usize;
        let mut wer: Vec<Urheber> = Vec::new();
        // Mehr Stellungen, als der Ring hält: Die ältesten sind überschrieben.
        if anzahl > MISCHUNG_RING {
            wer.push(Urheber::Unbekannt);
        }
        for schritt in (0..anzahl.min(MISCHUNG_RING)).rev() {
            let platz = stand.wrapping_sub(schritt as u32) as usize % MISCHUNG_RING;
            let einer = Urheber::aus_kode(self.mischung[platz].load(Ordering::Acquire))
                .unwrap_or(Urheber::Unbekannt);
            if !wer.contains(&einer) {
                wer.push(einer);
            }
        }
        wer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_wer_ohne_ausweis_weiss_die_engine_es_nicht() {
        assert_eq!(jetzt(), Urheber::Unbekannt);
        assert_eq!(
            als(Urheber::Sitzung(7), jetzt),
            Urheber::Sitzung(7),
            "im Rahmen einer Sitzung gilt ihre Nummer"
        );
        assert_eq!(als(Urheber::Engine, jetzt), Urheber::Engine);
        assert_eq!(jetzt(), Urheber::Unbekannt, "der Rahmen endet mit ihm");
    }

    #[test]
    fn rest_wer_der_urheber_steht_als_zahl_oder_wort_auf_dem_draht() {
        let draht = |wer: Urheber| serde_json::to_value(wer).unwrap();
        assert_eq!(draht(Urheber::Sitzung(3)), serde_json::json!(3));
        assert_eq!(draht(Urheber::Engine), serde_json::json!("engine"));
        assert_eq!(draht(Urheber::Unbekannt), serde_json::json!("unbekannt"));
    }

    #[test]
    fn rest_wer_das_buch_nennt_die_sitzung_vor_der_engine() {
        let buch = Urheberbuch::neu();
        let b = DeckId::B;
        assert_eq!(
            buch.deck(b),
            DeckGestellt::default(),
            "niemand hat gestellt"
        );
        assert_eq!(
            serde_json::to_value(buch.deck(b)).unwrap(),
            serde_json::json!({}),
            "ein leeres Objekt, kein fehlendes Feld"
        );

        buch.merke(b, Stellart::Tempo, Urheber::Sitzung(3));
        assert_eq!(
            serde_json::to_value(buch.deck(b)).unwrap(),
            serde_json::json!({ "tempo": { "von": 3, "nr": 1 } })
        );

        // Der Wächter regelt nach: Die Engine steht als letzte da, die Sitzung
        // davor bleibt lesbar.
        buch.merke(b, Stellart::Tempo, Urheber::Engine);
        buch.merke(b, Stellart::Tempo, Urheber::Engine);
        assert_eq!(
            serde_json::to_value(buch.deck(b)).unwrap(),
            serde_json::json!({ "tempo": { "von": "engine", "nr": 3, "sitzung": 3, "sitzungNr": 1 } })
        );
        // Ein anderes Deck und eine andere Art bleiben unberührt.
        assert_eq!(buch.deck(DeckId::A), DeckGestellt::default());
        assert!(buch.deck(b).lauf.is_none());
    }

    #[test]
    fn rest_wer_eine_wiederholte_beobachtung_zaehlt_einmal() {
        let buch = Urheberbuch::neu();
        buch.merke(DeckId::A, Stellart::Lauf, Urheber::Sitzung(2));
        for _ in 0..5 {
            buch.merke_engine_einmal(DeckId::A, Stellart::Lauf);
        }
        let lauf = buch.deck(DeckId::A).lauf.unwrap();
        assert_eq!((lauf.von, lauf.nr), (Urheber::Engine, 2));
        assert_eq!((lauf.sitzung, lauf.sitzung_nr), (Some(2), Some(1)));
        // Stellt danach wieder jemand, zählt die nächste Beobachtung neu.
        buch.merke(DeckId::A, Stellart::Lauf, Urheber::Sitzung(2));
        buch.merke_engine_einmal(DeckId::A, Stellart::Lauf);
        assert_eq!(buch.deck(DeckId::A).lauf.unwrap().nr, 4);
    }

    #[test]
    fn rest_wer_die_mischung_nennt_jeden_der_im_takt_gestellt_hat() {
        let buch = Urheberbuch::neu();
        buch.merke_mischung(1, Urheber::Sitzung(4));
        buch.merke_mischung(2, Urheber::Sitzung(4));
        buch.merke_mischung(3, Urheber::Sitzung(9));
        assert_eq!(buch.mischung_zwischen(0, 2), vec![Urheber::Sitzung(4)]);
        assert_eq!(
            buch.mischung_zwischen(0, 3),
            vec![Urheber::Sitzung(4), Urheber::Sitzung(9)],
            "zwei Verbindungen in einem Takt: beide, in der Reihenfolge des Stellens"
        );
        assert_eq!(buch.mischung_zwischen(2, 3), vec![Urheber::Sitzung(9)]);
        assert!(buch.mischung_zwischen(3, 3).is_empty());
        // Mehr Stellungen, als der Ring hält: Das sagt die Liste.
        for stand in 4..=(4 + MISCHUNG_RING as u32) {
            buch.merke_mischung(stand, Urheber::Sitzung(4));
        }
        assert_eq!(
            buch.mischung_zwischen(3, 4 + MISCHUNG_RING as u32),
            vec![Urheber::Unbekannt, Urheber::Sitzung(4)]
        );
    }
}
