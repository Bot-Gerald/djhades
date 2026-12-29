//! Die Schnittfläche als Ton — der Offline-Bounce.
//!
//! Analyse-Pfad. Dekodiert Dateien, alloziert nach Belieben und schreibt auf
//! die Platte. Nichts davon darf je aus dem Audio-Callback gerufen werden; der
//! Callback sieht das Ergebnis nur als fertige WAV, die wie jeder andere Track
//! geladen wird.
//!
//! ## Warum Bounce und nicht ein Spieler
//!
//! Der Bounce ist der Export: Er schreibt die Datei. Das Abspielen der laufenden
//! Fläche übernimmt `schnitt_spieler`.

use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// Nur für [`Kurve`], und nur `Deserialize`. Der Rechenpfad serialisiert
// nichts; die Ableitung auf einem Enum ohne Felder ist der Preis dafür, dass die
// drei Kurvennamen im Projekt genau einmal stehen — dort, wo auch ihre Formel
// steht.
use serde::Deserialize;

use crate::decode;
use crate::ressourcen::dateifassung::Fassungsfehler;
use crate::ressourcen::quellanker::{GriffQuelle, Quellenhaltung};

// Nähte und Ketten: welche Naht zwischen zwei Clips neutral ist, und die Kette neutraler Nähte als
// ein Clip. Eine eigene Datei, weil es Rechnung auf Zahlen ist und mit dem Mischen nichts teilt;
// `wirksame_fades` bleibt unverändert, weil die Engine die Kette als einen Clip liest.
pub(crate) mod arrangement;
pub(crate) mod endpruefung;
mod exportdateien;
pub(crate) mod exportfamilie;
mod exportinfo;
pub(crate) mod exportplatz;
mod quellfenster;
mod stream_export;
pub(crate) mod stream_pcm;
pub(crate) use exportdateien::ExportDateien;
pub(crate) use exportplatz::pruefe as pruefe_stream_platz;
use quellfenster::Exportquelle;
pub(crate) mod gruppenbus;
mod naht;
pub use naht::{Beschreibung, Stueck, TonhoeheModus, lege_ketten_zusammen};

/// Schläge je Takt.
///
/// Gesetzt, nicht gemessen — genau wie in `ui/js/schnitt-modell.js`
/// (`SCHLAEGE_JE_TAKT`). Das Protokoll kennt keine Taktart, und eine zu erfinden
/// wäre ein Feld auf Vorrat.
pub const SCHLAEGE_JE_TAKT: f64 = 4.0;

/// Wie lang die Ausklinghülle an jeder Clipkante ist, in Millisekunden.
///
/// Ein harter Schnitt mitten in einer Schwingung ist ein Sprung im Signal, und ein
/// Sprung ist ein Knacken.
///
/// Fünf Millisekunden sind der übliche Wert gegen Knackser: lang genug,
/// um bei 20 Hz noch eine Zehntelperiode zu überstreichen, kurz genug, um
/// einen Anschlag nicht hörbar weich zu machen (bei 44,1 kHz sind es 220
/// Samples).
pub const HUELLE_MS: f64 = 5.0;

/// Der Fuss des Faders — hier ist exakte Stille, nicht fast Stille.
///
/// `10^(-60/20)` sind 0,001, und 0,001 ist nicht null: Wer einen Fader ganz
/// herunterzieht, hört bei einem Rauschteppich mit 0 dBFS noch etwas, und
/// beim Zusammenzählen von sechzehn solchen Spuren wieder mehr. Ein Fader
/// mit einem Fuss, der nicht schliesst, ist kaputt.
pub const DB_STILL: f32 = -60.0;

// Die obere Klemme für Spurfader und Summenregler — dieselbe Zahl wie `DB_MAX`
// in `ui/js/pegel.js`, +6 dB. Hier ist es dieselbe Konstante, wieder ausgeführt —
// eine Zahl, kein Zwilling.
pub use crate::audio::schnitt::DB_HOCH;

/// Die obere Klemme für den Pegel eines Clips — +24 dB.
///
/// Die Zahl gehört der Pegelskala des Dokuments (`projekt::pegel::GAIN_MAX_DB`): Die
/// Pegel-Klappe schreibt einen Normalisierungsvorschlag bis +24 dB, weil er von sehr leisem
/// Material kommen kann (−30 LUFS auf −14 LUFS sind +16 dB). Hier steht sie nicht ein zweites
/// Mal, sondern wird aus ihr gelesen.
pub const DB_CLIP_HOCH: f32 = crate::projekt::pegel::GAIN_MAX_DB as f32;

/// Unter diesem Betrag wird ein Hüllkurvenwert zu exakt 0 — die Denormalbremse.
///
/// Am Ende eines langen Ausfades wird `signal · g` sonst denormal, und
/// denormale Zahlen bremsen die Fliesskommaeinheit um ein Vielfaches.
/// Offline gibt das keinen Aussetzer, sondern einen spürbar langsameren
/// Bounce — teuer genug, um eine Zeile dagegen zu schreiben.
pub const DENORMAL: f32 = 1e-9;

/// Dezibel zu linearem Faktor — die Fassung des Bounce.
///
/// Wiederverwendet, nicht neu geschrieben. Die Formel `10^(dB/20)` steht im Projekt genau
/// einmal, in `audio/dsp/gain.rs`, und wird von hier nur gerufen (`pub(crate) mod dsp` in
/// `audio/mod.rs`, `pub use gain::db_zu_linear` in `dsp/mod.rs`).
pub fn db_zu_linear_bounce(db: f32) -> f32 {
    if !db.is_finite() {
        return 1.0;
    }
    if db <= DB_STILL {
        return 0.0;
    }
    crate::audio::dsp::db_zu_linear(db.min(DB_HOCH))
}

/// Der Pegel eines Clips, linear, in seinen Grenzen. Nicht Endliches ergibt 1,0.
///
/// Der Draht trägt den Clippegel linear (`SchnittClip::gain`; die Oberfläche rechnet ihn aus ihrem
/// Dezibelwert), und seine Polarität ist das Vorzeichen (`projekt::pegel::wirksamer_pegel`).
pub fn clip_gain_sauber(gain: f32) -> f32 {
    if !gain.is_finite() {
        return 1.0;
    }
    let decke = crate::audio::dsp::db_zu_linear(DB_CLIP_HOCH);
    gain.clamp(-decke, decke)
}

/// Panorama zu den beiden Kanalfaktoren — eine Balance mit neutraler Mitte.
///
/// ## Die Formel
///
/// `gL = 1 − max(p, 0)`, `gR = 1 + min(p, 0)`, mit `p` auf −1 … +1 geklemmt. Die zugewandte
/// Seite steht immer auf 1, die abgewandte fällt linear.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let p = if pan.is_finite() { pan } else { 0.0 }.clamp(-1.0, 1.0);
    (1.0 - p.max(0.0), 1.0 + p.min(0.0))
}

/// Ein Clip auf der Fläche.
///
/// Die Felder heissen wie im Modell der Oberfläche (`schnitt-modell.js`),
/// damit ein Leser beide Seiten nebeneinanderlegen kann.
#[derive(Debug, Clone)]
pub struct Clip {
    /// Die Quelldatei.
    pub pfad: PathBuf,
    /// Wann er klingt, in Takten ab Flächenbeginn.
    pub start_takt: f64,
    /// Wie lang er klingt, in Takten.
    pub laenge_takte: f64,
    /// Wo im Quellmaterial er beginnt, in Sekunden.
    ///
    /// Getrennt von `start_takt`: Das eine sagt, wann er klingt, das
    /// andere, was von ihm klingt.
    pub quelle_start_s: f64,
    /// Pegel, linear. 1,0 ist unverändert.
    pub gain: f32,
    /// Auf welcher Spur er liegt — der Index in `Auftrag::spuren`.
    ///
    /// Zeigt er über die Liste hinaus, gilt für ihn keine Spurstufe. Das
    /// ist kein Fehlerfall, sondern derselbe Grundsatz wie bei einer
    /// fehlenden Liste: Was nicht da ist, dämpft nicht.
    pub spur: usize,
    /// Die Einblende an seiner linken Kante, in Takten.
    ///
    /// Takte und nicht Sekunden, wie im Modell der Oberfläche: Die ganze
    /// Fläche misst in Takten, und eine Blende soll beim Tempowechsel
    /// musikalisch bleiben.
    ///
    /// 0 heisst nicht „hart".
    pub einblend_takte: f64,
    /// Dasselbe an der rechten Kante.
    pub ausblend_takte: f64,
    /// Die Kurvenform der linken Kante — `None` heisst automatisch.
    ///
    /// Und automatisch heisst nicht „linear", sondern hängt von der Art der Kante ab:
    /// [`Kurve::Linear`] an der freien, [`Kurve::EqualPower`] an der überlappten. Ein
    /// Vorgabewert `Linear` liesse jeden Auftrag ohne dieses Feld an seinen
    /// Überlappungen still um 3 dB einbrechen.
    pub einblend_kurve: Option<Kurve>,
    /// Dasselbe an der rechten Kante — es ruht, solange dort überlappt wird.
    pub ausblend_kurve: Option<Kurve>,
    /// Der Tempo-Angleich dieses Clips: das Verhältnis von Ausgabelänge zu
    /// Quelllänge, `clip_bpm / projekt_bpm`.
    ///
    /// Alles außerhalb von ±8 % heißt nichts tun — die eine Regel steht in
    /// [`crate::schnitt_warp::dehnung_sauber`], und die Oberfläche sagt an der Kachel,
    /// dass dieser Clip zu weit weg ist.
    ///
    /// Nicht in Takten und nicht in Sekunden, sondern ein Verhältnis:
    /// Der Clip bleibt so lang, wie er auf der Fläche liegt; was sich
    /// dehnt, ist seine Quelle.
    pub dehnung: f64,
    /// Vollständiger Kontext bleibt beim Teilen unverändert und teilt denselben Quellcache.
    pub lokaler_warp: Option<std::sync::Arc<crate::schnitt_warp::WarpAbbildung>>,
}

/// Eine Spur, so weit der Bounce sie kennt.
///
/// Die zwei Schalter, der Pegel und das Panorama. Name und Farbe sind Ansicht und
/// stehen deshalb nicht hier.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spur {
    /// Der eigene Schalter dieser Spur.
    pub stumm: bool,
    /// Der Filter über die ganze Fläche. Additiv: mehrere dürfen solo stehen.
    pub solo: bool,
    /// Der Pegel dieser Spur, in Dezibel. 0 ist unverändert.
    ///
    /// Dezibel und nicht linear, anders als bei `Clip::gain`: Der Fader ist ein
    /// Bedienelement, und ein Kanalzug wird in Dezibel abgelesen.
    pub db: f32,
    /// Wo diese Spur im Stereobild steht. −1 links, 0 Mitte, +1 rechts.
    ///
    /// Dimensionslos und nicht in Grad: Es ist eine Reglerstellung, keine
    /// Richtung. Die Umrechnung in die beiden Kanalfaktoren macht
    /// [`pan_gains`], ebenfalls einmal je Spur — die Stufe ändert sich über den Bounce
    /// nicht, und was sich nicht ändert, gehört nicht in die Sampleschleife.
    pub pan: f32,
    /// Isolator und Filter dieser Spur.
    ///
    /// Der einzige Wert hier, der am Ende keine Multiplikation ist: Pegel und Panorama
    /// sind Faktoren, eine Kette ist ein Filterzustand.
    pub kette: crate::schnitt_kette::Kette,
    /// Eingefroren: Die Spur klingt nur über ihren Stem, und der trägt Pegel,
    /// Panorama, Kette und Automation schon eingebacken. Mute und Solo gelten weiter: Wer
    /// eine eingefrorene Spur stummschaltet, meint sie. Der Faderfuss (`db` = −60) dagegen
    /// macht sie nicht stumm — der Pegel steckt im Stem, nicht im Fader.
    pub eingefroren: bool,
    /// Die Pegelfahrt dieser Spur: ein Faktor von 0 bis 1 über die Zeit, auf jedem Clip der Spur, vor dem
    /// Panorama — im Bounce, im Stem und im Abspielkopf aus derselben Funktion ([`spurbahn`]). Die Vorgabe ist
    /// keine Fahrt und ändert kein Bit.
    pub pegelbahn: Pegelbahn,
}

// ── Die Pegelfahrt einer Spur

/// Fest, damit [`Spur`] `Copy` bleibt (Aufträge, Tests und der Renderer der Laufzeitlinie kopieren sie): 256
/// Punkte kosten 4 KiB je Spur. Mehr ist an der Leitung ein Fehler mit Satz, nicht still abgeschnitten.
pub const BAHN_PUNKTE_MAX: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BahnPunkt {
    pub takt: f64,
    pub wert: f32,
    pub kurve: crate::projekt::automation::Kurve,
}

/// Wie lange der Istwert braucht, um vom einen Schreiber zum anderen zu gleiten, in Frames: 960 sind 20 ms bei 48
/// kHz. Eine feste Zahl und keine Zeit, damit [`Pegelbahn::faktor_bei`] — die eine Zeile für Bounce und Abspielkopf — nur
/// den Takt der Fläche braucht; beide Wege rechnen in derselben Rate. Linear: Bei einem Sprung des Sollwerts von 1 auf
/// 0,25 ändert sich der Faktor um höchstens 0,0008 je Frame.
pub const HAND_RAMPE_FRAMES: f64 = 960.0;

/// Wer den Pegel einer Spur zu einem Zeitpunkt schreibt — genau einer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PegelSchreiber {
    /// Die Punkte der Bahn bestimmen. Der Ruhezustand.
    Fahrt,
    /// Die Hand bestimmt — in ihrer Strecke ([`PegelHand`]).
    Hand,
}

impl PegelSchreiber {
    /// Das Wort für den Statusbericht und das Protokoll.
    pub fn wort(self) -> &'static str {
        match self {
            Self::Fahrt => "fahrt",
            Self::Hand => "hand",
        }
    }
}

/// Die Hand an der Pegelfahrt einer Spur: eine Strecke, in der sie schreibt.
///
/// In der Strecke `[von, bis)` gilt der Wert der Hand statt der Fahrt; vor ihr und hinter ihr die Fahrt. `bis` fehlt,
/// solange die Hand noch hält.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PegelHand {
    /// Der Wert, den die Hand hält — linearer Faktor, 0 bis 1 (wie die Fahrt).
    pub wert: f32,
    /// Wo die Strecke beginnt, in Takten ab Flächenanfang.
    pub von: f64,
    /// Wo sie endet; `None`, solange die Hand noch hält.
    pub bis: Option<f64>,
}

impl PegelHand {
    /// Baut die Strecke — und weist ab, was keine ist, mit Satz: eine Zahl, die nicht endlich ist, ein Anfang vor
    /// der Fläche, ein Ende, das nicht hinter dem Anfang liegt. Der Wert wird auf 0 bis 1 geklemmt (eine Skala, eine
    /// Klemme, wie bei [`Pegelbahn::neu`]).
    pub fn neu(wert: f64, von: f64, bis: Option<f64>) -> Result<Self, &'static str> {
        if !(wert.is_finite() && von.is_finite() && bis.is_none_or(f64::is_finite)) {
            return Err("die Hand an der Pegelfahrt hat eine Zahl, die nicht endlich ist");
        }
        if von < 0.0 {
            return Err("die Hand an der Pegelfahrt beginnt vor der Fläche");
        }
        if bis.is_some_and(|b| b <= von) {
            return Err("die Hand an der Pegelfahrt endet nicht hinter ihrem Anfang");
        }
        Ok(Self {
            wert: (wert as f32).clamp(0.0, 1.0),
            von,
            bis,
        })
    }
}

/// Was zu einem Frame klingt: der Istwert (der Faktor, mit dem multipliziert wird), der Sollwert des
/// Schreibers und der Schreiber selbst. Der Sollwert springt, wenn der Schreiber wechselt; der Istwert nicht — er
/// gleitet über [`HAND_RAMPE_FRAMES`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wirksam {
    pub ist: f32,
    pub soll: f32,
    pub schreiber: PegelSchreiber,
}

/// Der Anteil, den eine Rampe der Länge `rampe` ab `ab` bei `n` erreicht: 0 davor, 1 danach, dazwischen linear.
#[inline]
fn rampe_ab(n: f64, ab: f64, rampe: f64) -> f64 {
    if rampe > 0.0 {
        ((n - ab) / rampe).clamp(0.0, 1.0)
    } else if n >= ab {
        1.0
    } else {
        0.0
    }
}

pub(crate) fn hand_wirksam(
    fahrt: f32,
    frame: usize,
    je_takt: f64,
    hand: Option<PegelHand>,
) -> Wirksam {
    let n = frame as f64;
    let Some(h) = hand else {
        return Wirksam {
            ist: fahrt,
            soll: fahrt,
            schreiber: PegelSchreiber::Fahrt,
        };
    };
    #[cfg(test)]
    let (rampe, hand_gewinnt) = match HAND_MUTANT.with(std::cell::Cell::get) {
        1 => (0.0, true),
        2 => (HAND_RAMPE_FRAMES, false),
        _ => (HAND_RAMPE_FRAMES, true),
    };
    #[cfg(not(test))]
    let (rampe, hand_gewinnt) = (HAND_RAMPE_FRAMES, true);
    let von = h.von * je_takt;
    let bis = h.bis.map(|b| b * je_takt);
    let schreibt = hand_gewinnt && n >= von && bis.is_none_or(|b| n < b);
    let hinein = rampe_ab(n, von, rampe);
    let heraus = bis.map_or(0.0, |b| rampe_ab(n, b, rampe));
    let anteil = if hand_gewinnt {
        (hinein * (1.0 - heraus)) as f32
    } else {
        0.0
    };
    Wirksam {
        ist: fahrt + (h.wert - fahrt) * anteil,
        soll: if schreibt { h.wert } else { fahrt },
        schreiber: if schreibt {
            PegelSchreiber::Hand
        } else {
            PegelSchreiber::Fahrt
        },
    }
}

#[cfg(test)]
thread_local! {
    /// 1 = die Rampe fehlt (der Istwert springt an den Rändern), 2 = die Fahrt gewinnt gegen die Hand (die Priorität
    /// ist vertauscht).
    pub(crate) static HAND_MUTANT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Die Pegelfahrt einer Spur: der Faktor, mit dem die Spur zu jeder Zeit der Fläche multipliziert wird — auf jedem
/// Clip der Spur, vor dem Panorama, im Bounce, im Stem und im Abspielkopf aus derselben Funktion
/// ([`Pegelbahn::faktor_bei`]).
///
/// Der Wert ist der lineare Faktor des Spurpegels, wie bei Kanalfader und Send: 1,0 ändert nichts, 0 ist Stille. Er
/// ist auf 0 bis 1 geklemmt, wie die Bahn der Oberfläche (`autoWertSauber`) — die Fahrt senkt, sie hebt nicht; der
/// Fader der Spur hebt bis +6 dB.
#[derive(Clone, Copy)]
pub struct Pegelbahn {
    anzahl: u16,
    /// Aufsteigend nach Takt, ohne zwei Punkte auf demselben Takt; gültig sind die ersten `anzahl`.
    punkte: [BahnPunkt; BAHN_PUNKTE_MAX],
    /// Die Hand in der Fahrt: eine Strecke, in der sie schreibt. Die Vorgabe ist keine Hand und ändert kein Bit: Ohne
    /// sie rechnet [`Pegelbahn::faktor_bei`] die Fahrt allein.
    hand: Option<PegelHand>,
}

impl Default for Pegelbahn {
    /// Keine Fahrt.
    fn default() -> Self {
        Self {
            anzahl: 0,
            punkte: [BahnPunkt {
                takt: 0.0,
                wert: 1.0,
                kurve: crate::projekt::automation::Kurve::Linear,
            }; BAHN_PUNKTE_MAX],
            hand: None,
        }
    }
}

impl PartialEq for Pegelbahn {
    fn eq(&self, anderes: &Self) -> bool {
        self.punkte() == anderes.punkte() && self.hand == anderes.hand
    }
}

impl std::fmt::Debug for Pegelbahn {
    /// Nur die gültigen Punkte — 256 Einträge in jeder Fehlermeldung wären keine.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.punkte()).finish()
    }
}

impl Pegelbahn {
    /// Baut die Fahrt aus ihren Punkten: nach Takt geordnet, auf demselben Takt gewinnt der letzte (wie
    /// `projekt::automation::geordnet`), die Werte auf 0 bis 1 geklemmt. Abgewiesen wird, was keine Fahrt ist — nicht
    /// stumm verworfen: keine Punkte, mehr als [`BAHN_PUNKTE_MAX`], ein Takt oder Wert, der keine endliche Zahl ist.
    pub fn neu(punkte: impl IntoIterator<Item = BahnPunkt>) -> Result<Self, &'static str> {
        let mut alle: Vec<BahnPunkt> = Vec::new();
        for p in punkte {
            if !(p.takt.is_finite() && p.wert.is_finite()) {
                return Err("ein Punkt der Pegelfahrt ist keine endliche Zahl");
            }
            if alle.len() == BAHN_PUNKTE_MAX {
                return Err("die Pegelfahrt hat zu viele Punkte (höchstens 256)");
            }
            alle.push(BahnPunkt {
                wert: p.wert.clamp(0.0, 1.0),
                ..p
            });
        }
        if alle.is_empty() {
            return Err("die Pegelfahrt hat keinen Punkt");
        }
        // Stabil: Bei gleichem Takt bleibt die Reihenfolge der Eingabe, und der letzte gewinnt.
        alle.sort_by(|a, b| a.takt.total_cmp(&b.takt));
        let mut bahn = Self::default();
        let mut n = 0usize;
        for p in alle {
            if n > 0 && bahn.punkte[n - 1].takt == p.takt {
                bahn.punkte[n - 1] = p;
            } else {
                bahn.punkte[n] = p;
                n += 1;
            }
        }
        bahn.anzahl = n as u16;
        Ok(bahn)
    }

    /// Die gültigen Punkte.
    pub fn punkte(&self) -> &[BahnPunkt] {
        &self.punkte[..usize::from(self.anzahl)]
    }

    /// Ob es keine Fahrt ist (die Vorgabe jeder Spur).
    pub fn ist_leer(&self) -> bool {
        self.anzahl == 0
    }

    /// Der Faktor zur Zeit `takt` (in Takten ab Flächenanfang) — dieselbe Rechnung wie
    /// `projekt::automation::wert_zur_zeit`: der Rand vor dem ersten und hinter dem letzten Punkt, dazwischen die Kurve
    /// des linken Punkts. Eine leere Fahrt ist 1. Allokiert nicht; eine binäre Suche je Aufruf.
    pub fn faktor(&self, takt: f64) -> f32 {
        let p = self.punkte();
        let Some(erster) = p.first() else {
            return 1.0;
        };
        // Der erste Punkt, der hinter `takt` liegt (`takt` selbst gehört zum linken Stück, wie im Dokument).
        let i = p.partition_point(|x| x.takt <= takt);
        if i == 0 {
            return erster.wert;
        }
        if i == p.len() {
            return p[i - 1].wert;
        }
        let (links, rechts) = (&p[i - 1], &p[i]);
        let anteil = (takt - links.takt) / (rechts.takt - links.takt);
        links
            .kurve
            .mische(f64::from(links.wert), f64::from(rechts.wert), anteil) as f32
    }

    /// Der Faktor am Ausgabeframe `frame` der Fläche (absolut, ab Flächenanfang) bei `je_takt` Frames je Takt — die
    /// eine Zeile, die Bounce und Abspielkopf gleich lesen (`mische_clip`, `schnitt_spieler::mische_fenster`). Mit
    /// Hand ist es der Istwert von [`Pegelbahn::wirksam`]; ohne sie die Fahrt allein, Bit für Bit.
    #[inline]
    pub fn faktor_bei(&self, frame: usize, je_takt: f64) -> f32 {
        self.wirksam(frame, je_takt).ist
    }

    /// Die Hand dieser Fahrt, falls eine in ihr schreibt. Nur im Testbau: Im Betrieb liest sie nichts außer
    /// [`Pegelbahn::wirksam`] (aus dem Feld selbst); als `pub fn` stünde sie in der Binärdatei als toter Code — die
    /// Tests des Drahts lesen sie.
    #[cfg(test)]
    pub fn hand(&self) -> Option<PegelHand> {
        self.hand
    }

    /// Dieselbe Fahrt mit einer Hand. Die Strecke ersetzt eine frühere: Es gibt zu jeder Zeit genau eine Hand.
    pub fn mit_hand(mut self, hand: PegelHand) -> Self {
        self.hand = Some(hand);
        self
    }

    /// Wer schreibt, und was klingt am Frame `frame` — die eine Funktion hinter [`Pegelbahn::faktor_bei`] und hinter
    /// dem Statusfeld.
    ///
    /// * Genau ein Schreiber: In der Strecke der Hand (`von ≤ n < bis`) schreibt die Hand, sonst die Fahrt. Der
    ///   Sollwert ist der Wert dieses Schreibers.
    #[inline]
    pub fn wirksam(&self, frame: usize, je_takt: f64) -> Wirksam {
        hand_wirksam(
            self.faktor(frame as f64 / je_takt),
            frame,
            je_takt,
            self.hand,
        )
    }

    /// Die Fahrt aus einer Spur des Dokuments: nur `spurPegel`, nur eine eingeschaltete Spur mit Punkten. Die Zeit
    /// des Dokuments steht in Vierteln, der Takt hat vier ([`SCHLAEGE_JE_TAKT`]).
    #[cfg(test)]
    pub fn aus_lane(lane: &crate::projekt::AutomationLane) -> Option<Self> {
        if !lane.enabled || lane.parameter != "spurPegel" {
            return None;
        }
        Self::neu(lane.points.iter().map(|p| BahnPunkt {
            takt: p.at.quarters() / SCHLAEGE_JE_TAKT,
            wert: p.value as f32,
            kurve: crate::projekt::automation::Kurve::aus(&p.curve),
        }))
        .ok()
    }
}

/// Die Fahrt, die auf diese Spur wirkt — die eine Stelle für Bounce, Stems und Abspielkopf (wie [`spurstufe`]):
/// keine, wo die Spur keine hat, und keine auf einer eingefrorenen Spur — der Stem trägt die Fahrt schon
/// eingebacken, und sie ein zweites Mal anzuwenden hieße, sie doppelt zu hören.
pub fn spurbahn(spur: &Spur) -> Option<&Pegelbahn> {
    (!spur.eingefroren && !spur.pegelbahn.ist_leer()).then_some(&spur.pegelbahn)
}

/// Die Spurstufe einer Spur als `(Pegel, links, rechts)`, fertig gerechnet — `db` und `pan` einmal
/// je Spur, nicht je Sample. Eine eingefrorene Spur bekommt die neutrale Stufe `(1, 1, 1)`: Ihr
/// Stem trägt Pegel und Panorama schon — gleich, wo Fader und Panorama der Spur stehen.
///
/// Die eine Stelle für Bounce und Abspielkopf: `schnitt::rendere_teil_mit_quelllimit` und
/// `schnitt_spieler::uebersetze` rechnen beide hier, damit Datei und Vorschau dieselbe Stufe hören.
pub fn spurstufe(spur: &Spur) -> (f32, f32, f32) {
    if spur.eingefroren {
        return (1.0, 1.0, 1.0);
    }
    let (gl, gr) = pan_gains(spur.pan);
    (db_zu_linear_bounce(spur.db), gl, gr)
}

/// Ob Clips dieser Spur überhaupt klingen dürfen: nicht stumm, vom Solo durchgelassen und der Fader
/// nicht am Fuß (`db` = −60 ist exakte Stille). Eine eingefrorene Spur ignoriert den Fader: Ihr Pegel
/// steckt im Stem (siehe [`Spur::eingefroren`]), und eine neutrale Stufe ist nie stumm.
///
/// Die eine Entscheidung für Bounce, Export, Stems, Budget, Pfadprüfung und Abspielkopf.
pub fn spur_klingt(spur: &Spur, irgendwo_solo: bool) -> bool {
    hoerbar(spur, irgendwo_solo) && (spur.eingefroren || db_zu_linear_bounce(spur.db) > 0.0)
}

/// Die fertig gerechnete Spurstufe eines Clips — drei Faktoren, sonst nichts.
///
/// Ein Bündel und keine drei Einzelwerte, aus demselben Grund wie bei [`Mass`].
/// Eine Reihe gleichartiger Zahlen an der Aufrufstelle lässt sich vertauschen, ein
/// benanntes Feld nicht — und `gl`/`gr` zu vertauschen wäre ein Fehler, den man nur
/// mit Kopfhörern findet.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stufe {
    /// Der Pegel der Spur, linear.
    g: f32,
    /// Panoramafaktor für den linken Kanal.
    gl: f32,
    /// Panoramafaktor für den rechten Kanal.
    gr: f32,
}

impl Stufe {
    /// Keine Spurstufe.
    ///
    /// Fehlt die Liste im Auftrag oder zeigt `clip.spur` über sie hinaus, wird nichts
    /// gerechnet.
    const NEUTRAL: Self = Self {
        g: 1.0,
        gl: 1.0,
        gr: 1.0,
    };
}

/// Die eine Wahrheit über Hörbarkeit — der Zwilling von `hoerbar()` in
/// `ui/js/schnitt-modell.js`.
///
/// Mute schlägt Solo.
///
/// Die Regel steht im Projekt zweimal, hier und im JS-Modell.
pub fn hoerbar(spur: &Spur, irgendwo_solo: bool) -> bool {
    !spur.stumm && (!irgendwo_solo || spur.solo)
}

#[derive(Debug, Clone)]
pub struct Auftrag {
    /// Das Tempo der Fläche, in Schlägen je Minute.
    pub tempo: f64,
    /// Die Abtastrate der Ausgabe.
    pub abtastrate: u32,
    pub clips: Vec<Clip>,
    /// Die Spurstufe, Index für Index.
    ///
    /// Eine leere Liste heisst keine Spurstufe, nicht eine neutrale. Die leere Liste bleibt
    /// trotzdem leer: Eine fehlende Spur hat auch keine Kette und keine Pegelbahn.
    pub spuren: Vec<Spur>,
    /// Der Summenregler, in Dezibel. 0 ist unverändert.
    ///
    /// Ein Skalar und kein Objekt — es gibt genau einen Master, und ein Namensraum
    /// für ein einziges Feld wäre Vorrat.
    pub master_db: f32,
}

#[derive(Debug)]
pub enum SchnittFehler {
    /// Kein Clip auf der Fläche — es gäbe nichts zu hören.
    Leer,
    /// Ein Tempo, mit dem sich kein Takt ausrechnen lässt.
    Tempo(f64),
    /// Eine Quelldatei liess sich nicht lesen.
    Quelle {
        pfad: PathBuf,
        grund: decode::DecodeFehler,
    },
    /// Die Fläche wäre länger als erlaubt.
    ZuLang {
        sekunden: f64,
    },
    Quelleninfo {
        pfad: PathBuf,
        grund: String,
    },
    Warp {
        pfad: PathBuf,
        grund: String,
    },
    Speicherbudget {
        benoetigt: u64,
        erlaubt: u64,
    },
    /// Eine neuere Nutzerabsicht hat den laufenden Export ersetzt.
    Abgebrochen,
    /// Es liegt etwas da, aber nichts davon ist hörbar.
    ///
    /// Ein eigener Fehler statt einer leeren Datei. Wer alles stumm
    /// geschaltet oder ein Solo auf einer leeren Spur stehen hat, bekäme
    /// sonst eine Datei voller Nullen und die Meldung „fertig" — und
    /// suchte den Fehler in seinen Lautsprechern.
    AllesStumm,
    Datei(std::io::Error),
    /// Ruecknahme oder Entfernung eigener Tempdateien ist gescheitert.
    /// Die Pfade bleiben im Fehler, statt einen sauberen Abbruch zu behaupten.
    Bereinigung {
        grund: String,
        reste: Vec<String>,
    },
}

impl std::fmt::Display for SchnittFehler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Leer => write!(f, "die Fläche ist leer"),
            Self::Tempo(t) => write!(f, "unbrauchbares Tempo: {t}"),
            Self::Quelle { pfad, grund } => {
                write!(f, "{} lässt sich nicht lesen: {grund:?}", pfad.display())
            }
            Self::ZuLang { sekunden } => {
                write!(f, "die Fläche wäre {sekunden:.0} s lang")
            }
            Self::Quelleninfo { pfad, grund } => {
                write!(f, "{} lässt sich nicht vermessen: {grund}", pfad.display())
            }
            Self::Warp { pfad, grund } => write!(f, "{}: {grund}", pfad.display()),
            Self::Speicherbudget { benoetigt, erlaubt } => write!(
                f,
                "der Export braucht im Vollpuffer-Pfad mindestens {:.0} MiB und \
                 überschreitet das feste Limit von {:.0} MiB; einen kürzeren Bereich \
                 exportieren oder Tempo-Angleich/Klangketten einzeln vorrechnen",
                *benoetigt as f64 / 1_048_576.0,
                *erlaubt as f64 / 1_048_576.0,
            ),
            Self::Abgebrochen => write!(f, "Export abgebrochen"),
            Self::AllesStumm => write!(f, "alles stumm oder nichts im Solo"),
            Self::Datei(e) if e.kind() == std::io::ErrorKind::StorageFull => write!(
                f,
                "[PLATTE_VOLL] Datentraeger voll: {e}; Export nicht abgeschlossen. Platz schaffen und erneut exportieren."
            ),
            Self::Datei(e) => write!(f, "schreiben ging schief: {e}"),
            Self::Bereinigung { grund, reste } => write!(
                f,
                "{grund}; Exportbereinigung fehlgeschlagen: {}",
                reste.join("; ")
            ),
        }
    }
}

/// So lang darf ein Bounce höchstens werden.
///
/// Eine Stunde Stereo in `f32` bei 48 kHz sind rund 1,3 GiB im Speicher.
/// Die Grenze steht hier, damit ein Tippfehler im Tempo (2 statt 200) nicht
/// den Arbeitsspeicher aufbraucht: Bei Tempo 2 wäre ein Takt zwei Minuten
/// lang, und die Fläche der Oberfläche darf 512 Takte haben.
pub const MAX_SEKUNDEN: f64 = 3600.0;

/// Der Renderer arbeitet mit einem vollständigen Ausgabepuffer. Deshalb wird seine
/// gesamte bekannte Spitze vor der ersten grossen Allokation berechnet und ein zu
/// grosser Auftrag abgewiesen. Eine Reservierung beim Broker ohne diese Prüfung
/// wäre nur Buchhaltung: `Vec` könnte sie weiterhin überschreiten.
pub const EXPORT_JOB_MAX_BYTES: u64 = 192 * 1024 * 1024;

/// Was der eigene Mixer des Mastermix belegt (Decks, Lesekopf-Ringe, Effektpuffer, Schnittpool) — geschätzt, nicht
/// gemessen. Der Mixer entsteht im Renderthread, einmal je Export, und fällt mit der Funktion.
const MASTERMIX_MIXER_BYTES: u64 = 32 * 1024 * 1024;

/// Raum für Decoder-/Encoderzustände, Pfade, Cliplisten und Containerpakete. Die
/// grossen, aus den Quelldauern berechenbaren Puffer werden zusätzlich einzeln
/// bilanziert.
const EXPORT_FESTE_RESERVE_BYTES: u64 = 16 * 1024 * 1024;

/// `rate * 60 / tempo` sind die Samples eines Schlages; mal vier ein Takt.
/// Die eine Umrechnung, an der die ganze Fläche hängt — dieselbe wie
/// `sekundenInTakte` in der Oberfläche, nur andersherum.
pub fn samples_je_takt(tempo: f64, abtastrate: u32) -> Option<f64> {
    if !tempo.is_finite() || tempo <= 0.0 || abtastrate == 0 {
        return None;
    }
    let s = f64::from(abtastrate) * 60.0 * SCHLAEGE_JE_TAKT / tempo;
    if s.is_finite() && s > 0.0 {
        Some(s)
    } else {
        None
    }
}

/// Halb offenes Ausgabeende: echte Teilframes aufrunden, Rechenstaub an
/// einer bereits ganzzahligen Dateigrenze nicht als zusätzliches Frame zählen.
pub(crate) fn schlussframe(ende: f64) -> usize {
    let ganz = ende.round();
    let rundungsfehler = 8.0 * f64::EPSILON * ende.abs().max(1.0);
    let ende = if ganz > 0.0 && (ende - ganz).abs() <= rundungsfehler {
        ganz
    } else {
        ende.ceil()
    };
    ende.max(0.0) as usize
}

/// Wie viele Schritte ein Muster des Sequenzers hat — muss zu
/// `SEQ_SCHRITTE` in `ui/js/protocol.js` passen.
///
/// Steht hier als Obergrenze und nicht als Vorgabe: Der Aufrufer sagt, wie
/// fein sein Raster ist; was darüber liegt, ist kein Muster mehr, das der
/// Sequenzer spielen könnte.
pub const PATTERN_SCHRITTE_MAX: usize = 64;

/// Macht aus Einsatzzeiten ein Sequenzermuster — „als Pattern aus den Einsätzen".
///
/// Ein Takt, `schritte` Schritte, und alles darüber faltet. Eine
/// Drumaufnahme von vier Takten ergibt damit ein Muster, das genau so
/// klingt wie ihr erster Takt — und das ist die Absicht: Der Sequenzer
/// spielt einen Takt in Schleife, ein Muster über vier wäre keines.
pub fn pattern_aus_einsaetzen(
    einsaetze_s: &[f64],
    tempo: f64,
    schritte: usize,
) -> Option<Vec<bool>> {
    if !tempo.is_finite() || tempo <= 0.0 || schritte == 0 || schritte > PATTERN_SCHRITTE_MAX {
        return None;
    }
    // Ein Takt in Sekunden: vier Schläge zu `60/tempo`.
    let takt_s = SCHLAEGE_JE_TAKT * 60.0 / tempo;
    let schritt_s = takt_s / schritte as f64;
    if !schritt_s.is_finite() || schritt_s <= 0.0 {
        return None;
    }
    let mut muster = vec![false; schritte];
    for &s in einsaetze_s {
        if !s.is_finite() || s < 0.0 {
            continue;
        }
        let k = (s / schritt_s).round();
        if !k.is_finite() || k < 0.0 {
            continue;
        }
        muster[(k as usize) % schritte] = true;
    }
    Some(muster)
}

/// Das Ergebnis eines Bounce.
#[derive(Debug)]
pub struct Gemischt {
    /// Verschachtelte Stereo-Samples: L, R, L, R …
    ///
    /// Ungekappt: Werte über ±1 bleiben stehen. Begrenzt wird erst am Formatpfad
    /// eines Ganzzahlformats, nie in dieser Float-Stufe.
    pub pcm: Vec<f32>,
    pub frames: usize,
    /// Der höchste Betrag nach dem Master und vor jeder Begrenzung.
    ///
    /// Der Master gehört dazu: Eine Spitze vor ihm wäre eine Auskunft über eine Datei,
    /// die niemand bekommt. Gemessen wird, ob die geschriebene WAV übersteuert.
    pub spitze: f32,
}

/// Ein Ausschnitt der Fläche, in Takten ab ihrem Anfang.
///
/// Geklemmt, nicht geprüft. Was ausserhalb der Fläche liegt, wird auf sie
/// zurückgerückt; `bis <= von` ergibt null Frames und damit dieselbe Meldung wie
/// eine leere Fläche.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bereich {
    pub von_takt: f64,
    pub bis_takt: f64,
}

/// Was von der Fläche gerendert wird — der Bereich und die Spurauswahl.
///
/// Getrennt vom [`Auftrag`] und nicht darin. Der Auftrag beschreibt, was auf
/// der Fläche liegt; die Wahl beschreibt, welchen Teil davon dieser eine Durchlauf
/// schreibt.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Wahl {
    /// Der Ausschnitt. `None` heisst die ganze Fläche.
    pub bereich: Option<Bereich>,
    /// Nur diese eine Spur klingt (Stem). `None` heisst alle.
    ///
    /// Die Entscheidung steht in `rendere_teil_mit_quelllimit` an der Stelle, die den
    /// Master anwendet — und gilt damit auch für die Fahne eines Stems.
    pub nur_spur: Option<usize>,
}

impl Wahl {
    /// Die ganze Fläche, alle Spuren.
    #[cfg(test)]
    pub const GANZ: Self = Self {
        bereich: None,
        nur_spur: None,
    };

    /// Der Ausgabepuffer als `(versatz, frames)` in Frames.
    ///
    /// Gerundet mit derselben Formel wie `lage_in_samples` (`* je_takt`,
    /// dann `round`), damit eine Bereichsgrenze auf einer Clipkante
    /// dieselbe ganze Zahl trifft wie die Clipkante selbst. Ein Sample
    /// Unterschied wäre hörbar genau dort, wo man ihn nicht sucht.
    fn fenster(&self, frames: usize, je_takt: f64) -> (usize, usize) {
        let Some(b) = self.bereich else {
            return (0, frames);
        };
        // `f64 as usize` sättigt in Rust seit 1.45 — ein `1e300` wird
        // `usize::MAX` und nicht undefiniert; `min(frames)` holt es zurück.
        let takt_zu_frame = |t: f64| -> usize {
            let f = t * je_takt;
            if f.is_finite() {
                (f.round().max(0.0) as usize).min(frames)
            } else {
                0
            }
        };
        let von = takt_zu_frame(b.von_takt);
        let bis = takt_zu_frame(b.bis_takt);
        (von, bis.saturating_sub(von))
    }
}

/// Mischt die Clips zu einem Stereopuffer — die ganze Fläche, alle Spuren.
///
/// Nur für die Tests dieser Datei.
#[cfg(test)]
pub fn rendere(auftrag: &Auftrag) -> Result<Gemischt, SchnittFehler> {
    rendere_ausschnitt(auftrag, Wahl::GANZ)
}

/// Dasselbe für einen Ausschnitt — ohne Grenze, ohne Abbruch, ohne Meldung.
#[cfg(test)]
pub(crate) fn rendere_ausschnitt(auftrag: &Auftrag, wahl: Wahl) -> Result<Gemischt, SchnittFehler> {
    // Auch der Test liest über Griffe: Der Renderer hat keinen zweiten Weg, der einen Pfad
    // öffnet. Eine Quelle, die sich nicht öffnen lässt, ist hier ein `Quelle`-Fehler mit ihrem
    // Pfad; in der Produktion meldet sie schon die Vermessung als `Quelleninfo`.
    let bestand = Quellenbestand::halte(auftrag, &mut || false).map_err(|e| match e {
        SchnittFehler::Quelleninfo { pfad, grund } => SchnittFehler::Quelle {
            pfad,
            grund: decode::DecodeFehler::Datei(grund),
        },
        anderes => anderes,
    })?;
    rendere_teil_mit_quelllimit(
        auftrag,
        wahl,
        bestand.zugriff(usize::MAX),
        &mut || false,
        &mut |_| {},
    )
}

/// Mischt einen Ausschnitt der Fläche und meldet dabei, wie weit sie ist.
///
/// `melde` bekommt einen Anteil zwischen 0 und 1, einmal vor jedem dekodierten Clip und einmal am
/// Schluss. Die Drossel sitzt beim Aufrufer, nicht hier.
#[cfg(test)]
fn rendere_teil_mit_quelllimit(
    auftrag: &Auftrag,
    wahl: Wahl,
    quellen: Quellzugriff<'_>,
    soll_abbrechen: &mut dyn FnMut() -> bool,
    melde: &mut dyn FnMut(f32),
) -> Result<Gemischt, SchnittFehler> {
    rendere_teil_mit_fahne(auftrag, wahl, false, quellen, soll_abbrechen, melde)
}

// Inhalt und Null-Eingang teilen denselben Filterzustand; Clipgeometrie bleibt original.
fn rendere_teil_mit_fahne(
    auftrag: &Auftrag,
    wahl: Wahl,
    fahne: bool,
    quellen: Quellzugriff<'_>,
    soll_abbrechen: &mut dyn FnMut() -> bool,
    melde: &mut dyn FnMut(f32),
) -> Result<Gemischt, SchnittFehler> {
    if soll_abbrechen() {
        return Err(SchnittFehler::Abgebrochen);
    }
    if auftrag.clips.is_empty() {
        return Err(SchnittFehler::Leer);
    }
    let je_takt = samples_je_takt(auftrag.tempo, auftrag.abtastrate)
        .ok_or(SchnittFehler::Tempo(auftrag.tempo))?;

    // Erst die Länge bestimmen, dann einmal allozieren. Ein wachsender
    // Puffer würde bei einer langen Fläche mehrfach umkopieren.
    let mut ende_frames: f64 = 0.0;
    for c in &auftrag.clips {
        let bis = (c.start_takt + c.laenge_takte) * je_takt;
        if bis > ende_frames {
            ende_frames = bis;
        }
    }
    let sekunden = ende_frames / f64::from(auftrag.abtastrate);
    if !sekunden.is_finite() || sekunden > MAX_SEKUNDEN {
        return Err(SchnittFehler::ZuLang { sekunden });
    }

    // Einmal je Bounce, nicht einmal je Clip: Ob irgendwo ein Solo steht,
    // ist eine Eigenschaft der Fläche.
    let irgendwo_solo = auftrag.spuren.iter().any(|s| s.solo);

    // Die Spurstufe, einmal je Spur gerechnet — nicht je Sample. `powf` steckt in
    // jedem `db_zu_linear_bounce`; im Sampletakt wären es mit `pan_gains` zusammen zehn
    // Millionen Aufrufe für drei Zahlen, die sich über den ganzen Bounce nicht ändern.
    let stufen: Vec<Stufe> = auftrag
        .spuren
        .iter()
        .map(|s| {
            let (g, gl, gr) = spurstufe(s);
            Stufe { g, gl, gr }
        })
        .collect();

    let klingt = |c: &Clip| -> bool {
        // Ein Stem ist derselbe Mischcode mit einer Spurauswahl. Was auf einer anderen
        // Spur liegt, gilt hier als nicht hörbar — genau der Weg, den Mute und Solo schon
        // gehen.
        if c.gain == 0.0 || wahl.nur_spur.is_some_and(|nur| c.spur != nur) {
            return false;
        }
        // Kein Eintrag heisst keine Spurstufe, nicht eine neutrale.
        // Weder eine fehlende Liste noch ein Index darüber hinaus dämpft.
        match auftrag.spuren.get(c.spur) {
            None => true,
            // Der Faderfuss zählt wie ein Mute, und das ist der Sinn von `DB_STILL`. Wer
            // den Fader ganz herunterzieht, meint dasselbe wie mit dem M-Knopf: nichts.
            Some(s) => spur_klingt(s, irgendwo_solo),
        }
    };
    // Einmal je Clip, und danach nur noch nachgeschlagen. Die Liste
    // wird gleich dreimal gebraucht: für die Abbruchprüfung, für die
    // Nachbarschaft der Überblendungen und beim Mischen selbst.
    let hoerbare: Vec<bool> = auftrag.clips.iter().map(&klingt).collect();
    // Vor der Allokation: Wenn nichts klingt, gibt es nichts zu schreiben.
    if !hoerbare.iter().any(|&b| b) {
        return Err(SchnittFehler::AllesStumm);
    }

    // Welche Spuren durch eine Kette laufen. Nur die eingestellten und nur die,
    // auf denen überhaupt etwas klingt: Ein Zug für eine leere Spur wäre ein Filter
    // über lauter Nullen.
    let mit_kette: Vec<usize> = auftrag
        .spuren
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            // Eine eingefrorene Spur hat keine Kette: Ihr Stem trägt sie schon.
            !s.eingefroren
                && !s.kette.umgangen()
                && auftrag
                    .clips
                    .iter()
                    .enumerate()
                    .any(|(k, c)| hoerbare[k] && c.spur == *i)
        })
        .map(|(i, _)| i)
        .collect();

    // Die Fläche bleibt so lang, wie sie ist — auch bei einem
    // Bereichsexport. `frames` ist die Geometrie, an der `lage_in_samples`
    // und `wirksame_fades` hängen; nur der Ausgabepuffer wird kürzer.
    let frames = schlussframe(ende_frames);
    let (versatz, mut aus_frames) = wahl.fenster(frames, je_takt);
    let eingangsende =
        (fahne && wahl.bereich.is_some() && !mit_kette.is_empty()).then_some(versatz + aus_frames);
    // Ein Bereich, in dem kein Sample liegt, hat nichts zu schreiben —
    // dieselbe Meldung wie eine leere Fläche.
    if aus_frames == 0 {
        return Err(SchnittFehler::Leer);
    }
    if eingangsende.is_some() {
        aus_frames += (FAHNE_MAX_S * f64::from(auftrag.abtastrate)).ceil() as usize;
    }
    let mut pcm = vec![0.0f32; aus_frames * 2];

    // Die Hülle in Ausgabe-Samples. Einmal gerechnet, für alle Clips gleich.
    let huelle = ((HUELLE_MS / 1000.0) * f64::from(auftrag.abtastrate)).round() as usize;
    let mass = Mass {
        je_takt,
        ziel_rate: auftrag.abtastrate,
        huelle,
        versatz,
    };

    // Die Kanten aller Clips, einmal vor dem Mischen. Sie hängen von
    // der Nachbarschaft ab (eine Überlappung ist die Überblendung), und
    // eine Rechnung, die den Nachbarn kennen muss, gehört nicht in eine
    // Funktion, die nur einen Clip sieht.
    let kanten = wirksame_fades(&auftrag.clips, &auftrag.spuren, mass, frames, &hoerbare);

    // Der Fortschritt zählt verarbeitete hörbare Clips. Ein Warp-Cachetreffer
    // spart den Decode, wird aber weiterhin gemischt und zählt mit.
    let zu_tun = hoerbare.iter().filter(|&&b| b).count().max(1);
    let mut getan = 0usize;
    // Die gedehnten Quellen, für die Dauer dieses Laufs. Acht Clips derselben
    // Datei mit demselben Faktor werden einmal geladen und gedehnt; danach fällt der
    // Speicher mit der Funktion.
    let mut gedehnt = crate::schnitt_warp::Dehnspeicher::neu();

    // ── Durchgang 1: was ohne Kette läuft, geht direkt in die Summe ────
    for (i, c) in auftrag.clips.iter().enumerate() {
        // Übersprungen wird vor dem Dekodieren, nicht danach. `decode::lade` ist die
        // mit Abstand teuerste Operation im Bounce, und Solo-auf-einer-Spur ist der
        // Normalfall beim Arbeiten.
        if !hoerbare[i] || mit_kette.contains(&c.spur) {
            continue;
        }
        if soll_abbrechen() {
            return Err(SchnittFehler::Abgebrochen);
        }
        // Vor dem Dekodieren gemeldet, nicht danach. Die Meldung sagt
        // „so weit bin ich, jetzt fange ich das Teure an" — nach dem
        // Dekodieren stünde die Anzeige den ganzen langen Schritt über
        // still und spränge erst, wenn er vorbei ist.
        melde(getan as f32 / zu_tun as f32);
        getan += 1;
        let quelle = quelle_fuer(c, mass, &mut gedehnt, quellen, soll_abbrechen)?;
        // Die Spurstufe kommt aus der vorgerechneten Liste. Fehlt der
        // Eintrag, gilt `Stufe::NEUTRAL` — was nicht da ist, dämpft nicht
        // und schiebt auch nichts in die Mitte.
        let stufe = stufen.get(c.spur).copied().unwrap_or(Stufe::NEUTRAL);
        // Die Pegelfahrt der Spur — dieselbe Stelle wie die Stufe: keine für eine Spur, die es nicht gibt, und
        // keine auf einer eingefrorenen.
        let bahn = auftrag.spuren.get(c.spur).and_then(spurbahn);
        mische_clip(
            &mut pcm,
            frames,
            c,
            &quelle,
            mass,
            stufe,
            bahn,
            kanten[i],
            eingangsende,
            soll_abbrechen,
        )?;
    }

    // ── Durchgang 2: je Kettenspur erst mischen, dann filtern ──────────
    //
    // Ein Zug je Spur und nicht je Clip. Zwei überlappende Clips
    // derselben Spur gehören in denselben Filter — wer sie einzeln
    // filterte, hörte an der Naht zwei Instanzen statt einer, und der
    // Abspielkopf könnte es gar nicht nachbauen.
    if !mit_kette.is_empty() {
        // Der Vorlauf gilt auch offline. Beim vollen Export ist `versatz` null, es
        // gibt nichts vorzulaufen, und die Rechnung ist von Natur aus exakt.
        let vor = crate::schnitt_kette::vorlauf_frames(auftrag.abtastrate).min(versatz);
        let mass_spur = Mass {
            versatz: versatz - vor,
            ..mass
        };
        let mut spur_pcm = vec![0.0f32; (aus_frames + vor) * 2];
        for &s in &mit_kette {
            if soll_abbrechen() {
                return Err(SchnittFehler::Abgebrochen);
            }
            spur_pcm.fill(0.0);
            for (i, c) in auftrag.clips.iter().enumerate() {
                if !hoerbare[i] || c.spur != s {
                    continue;
                }
                if soll_abbrechen() {
                    return Err(SchnittFehler::Abgebrochen);
                }
                melde(getan as f32 / zu_tun as f32);
                getan += 1;
                let quelle = quelle_fuer(c, mass_spur, &mut gedehnt, quellen, soll_abbrechen)?;
                let stufe = stufen.get(c.spur).copied().unwrap_or(Stufe::NEUTRAL);
                let bahn = auftrag.spuren.get(c.spur).and_then(spurbahn);
                mische_clip(
                    &mut spur_pcm,
                    frames,
                    c,
                    &quelle,
                    mass_spur,
                    stufe,
                    bahn,
                    kanten[i],
                    eingangsende,
                    soll_abbrechen,
                )?;
            }
            let mut zug = crate::schnitt_kette::Spurzug::neu(
                &auftrag.spuren[s].kette,
                auftrag.abtastrate as f32,
            );
            for n in 0..(aus_frames + vor) {
                if n % 4096 == 0 && soll_abbrechen() {
                    return Err(SchnittFehler::Abgebrochen);
                }
                let (l, r) = zug.schritt(spur_pcm[n * 2], spur_pcm[n * 2 + 1]);
                // Der Vorlauf wird gerechnet und weggeworfen.
                if n >= vor {
                    let z = (n - vor) * 2;
                    pcm[z] += l;
                    pcm[z + 1] += r;
                }
            }
        }
    }

    // ── Der Master, dann die Spitze — begrenzt wird hier nichts ───────
    //
    // Der Master wirkt einmal auf die fertige Summe; die Spitze wird danach gemessen
    // und sagt darum, ob die geschriebene WAV übersteuert.
    let g_master = if wahl.nur_spur.is_some() {
        1.0
    } else {
        db_zu_linear_bounce(auftrag.master_db)
    };
    if g_master != 1.0 {
        for (n, v) in pcm.iter_mut().enumerate() {
            if n % 8192 == 0 && soll_abbrechen() {
                return Err(SchnittFehler::Abgebrochen);
            }
            *v *= g_master;
        }
    }

    if let Some(ende) = eingangsende {
        let inhalt = ende - versatz;
        aus_frames = inhalt + fahne_laenge(&pcm[inhalt * 2..], auftrag.abtastrate);
        pcm.truncate(aus_frames * 2);
    }
    let spitze = groesster_betrag(&pcm, soll_abbrechen)?;

    // Die 1,0 steht am Ende und wird nicht gedrosselt. An ihr erkennt
    // eine Anzeige, dass dieser Durchlauf fertig ist — dieselbe Rolle wie
    // beim Schlussereignis der Stapelanalyse.
    melde(1.0);

    Ok(Gemischt {
        pcm,
        // Die Frames der Datei, nicht der Fläche. Bei einem
        // Bereichsexport sind das weniger; wer daraus die Dauer rechnet
        // (`ws.rs`), meint die geschriebene Datei und nicht die Fläche,
        // aus der sie stammt.
        frames: aus_frames,
        spitze,
    })
}

/// Der größte Betrag eines Puffers — mit kooperativem Abbruch alle 8192 Werte.
///
/// Ein `NaN` zählt nicht: Der Vergleich ist für es nie wahr.
fn groesster_betrag(
    pcm: &[f32],
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<f32, SchnittFehler> {
    let mut spitze = 0.0f32;
    for (n, v) in pcm.iter().enumerate() {
        if n % 8192 == 0 && soll_abbrechen() {
            return Err(SchnittFehler::Abgebrochen);
        }
        let a = v.abs();
        if a > spitze {
            spitze = a;
        }
    }
    Ok(spitze)
}

/// Dekodiert einen Clip und dehnt ihn, wenn er einen Tempo-Angleich trägt.
///
/// Ohne Warp wird nur geladen und kein Eintrag angelegt.
///
/// Beides, der Warp-Speicher und der ungedehnte Weg, liest über denselben Griff.
fn quelle_fuer(
    c: &Clip,
    mass: Mass,
    gedehnt: &mut crate::schnitt_warp::Dehnspeicher,
    quellen: Quellzugriff<'_>,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Exportquelle, SchnittFehler> {
    if let Some(map) = &c.lokaler_warp {
        return gedehnt
            .hole_fertig_mit(
                &c.pfad,
                crate::schnitt_warp::quellschluessel(c.dehnung, Some(map)),
                || {
                    let roh = quellen.bestand.lade(&c.pfad, quellen.max_bytes)?;
                    map.pruefe_quelle(roh.frames() as u64, roh.abtastrate())
                        .map_err(|grund| SchnittFehler::Warp {
                            pfad: c.pfad.clone(),
                            grund,
                        })?;
                    if map.ist_identisch() {
                        return Ok(Arc::new(roh));
                    }
                    let fertig = crate::schnitt_warp::dehne_lokal_mit_abbruch(
                        &roh,
                        map,
                        &mut *soll_abbrechen,
                    )
                    .map_err(|grund| {
                        if soll_abbrechen() {
                            SchnittFehler::Abgebrochen
                        } else {
                            SchnittFehler::Warp {
                                pfad: c.pfad.clone(),
                                grund,
                            }
                        }
                    })?;
                    Ok(Arc::new(fertig))
                },
            )
            .map(Exportquelle::voll);
    }
    if crate::schnitt_warp::dehnung_sauber(c.dehnung) == 1.0 {
        return quellfenster::lade(
            quellen.bestand,
            c,
            mass.je_takt / f64::from(mass.ziel_rate),
            mass.ziel_rate,
            quellen.max_bytes,
            soll_abbrechen,
        );
    }
    gedehnt
        .hole_mit(&c.pfad, c.dehnung, || {
            quellen
                .bestand
                .lade(&c.pfad, quellen.max_bytes)
                .map(Arc::new)
        })
        .map(Exportquelle::voll)
}

/// Die Masse, die für die ganze Fläche gelten.
///
/// Ein Bündel und keine Einzelwerte. Eine Reihe gleichartiger Zahlen an der
/// Aufrufstelle lässt sich vertauschen, ein benanntes Feld nicht.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mass {
    pub(crate) je_takt: f64,
    /// Die Abtastrate der Ausgabe.
    pub(crate) ziel_rate: u32,
    /// Die Ausklinghülle in Samples.
    pub(crate) huelle: usize,
    /// Wie viele Frames nach dem Flächenanfang der Ausgabepuffer beginnt — 0 beim
    /// vollen Export, sonst der Anfang des Bereichs.
    ///
    /// Nur [`mische_clip`] liest ihn. Alles andere in dieser Datei rechnet in
    /// Flächenkoordinaten: `lage_in_samples` sagt, wo ein Clip *auf der Fläche* liegt,
    /// und `wirksame_fades` sucht Überlappungen dort.
    pub(crate) versatz: usize,
}

/// Welche Kurvenform eine Hüllkurve an dieser Kante hat.
///
/// | Kurve | ein(u) | aus(u) | bei u = 0,25 | bei u = 0,50 |
/// |---|---|---|---|---|
/// | linear | `u` | `1−u` | −2,041 dB | −3,010 dB |
/// | S / raised cosine | `sin²(uπ/2)` | `cos²(uπ/2)` | −1,249 dB | −3,010 dB |
/// | equal power | `sin(uπ/2)` | `cos(uπ/2)` | 0,000 dB | 0,000 dB |
///
/// In der Mitte sind `Linear` und `SKurve` gleich — beide stehen dort bei `0,5 +
/// 0,5`. Der Unterschied liegt an den Vierteln.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kurve {
    /// Konstante Amplitude — die Vorgabe der freien Kante.
    ///
    /// Dort hat „konstante Leistung" keinen Partner und damit keine Bedeutung, und die
    /// 5-ms-Hülle ist bereits linear.
    Linear,
    /// Konstante Leistung — die Vorgabe der überlappten Kante.
    ///
    /// Zwei lineare Rampen gäben bei unkorreliertem Material in der Mitte
    /// ein 3-dB-Loch (siehe Tabelle oben); `sin² + cos² = 1` schliesst es
    /// ohne einen einzigen Sonderfall im Mischcode.
    EqualPower,
    /// Raised cosine: konstante Amplitude, aber glatt an beiden Enden.
    ///
    /// `sin²(xπ/2)` hat bei `x = 0` und `x = 1` die Steigung 0, läuft also
    /// ohne Knick in die Stille und in den vollen Pegel. Für zwei Hälften
    /// desselben geteilten Clips ist sie dicht, wo equal power einen
    /// Buckel gibt.
    #[allow(clippy::enum_variant_names)]
    SKurve,
}

/// Eine Kante: wie lang die Hülle dort ist und wie sie verläuft.
///
/// Ein Bündel, weil beides zusammengehört. Die Länge allein sagt nicht, ob hier
/// gegen Stille oder gegen einen Nachbarn geblendet wird — und genau das
/// entscheidet über die Kurve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Kante {
    pub(crate) art: Kurve,
    /// Wie viele Ausgabe-Samples die Hülle an dieser Kante lang ist.
    pub(crate) n: usize,
}

/// Wo ein Clip im Ausgabepuffer liegt: `(start, laenge)` in Samples.
///
/// Eine Formel, zwei Aufrufer. `wirksame_fades` braucht die Lage, um Überlappungen zu finden,
/// `mische_clip`, um zu schreiben.
pub(crate) fn lage_in_samples(c: &Clip, je_takt: f64, frames: usize) -> (usize, usize) {
    let start = (c.start_takt * je_takt).round().max(0.0) as usize;
    let ende = ((c.start_takt + c.laenge_takte) * je_takt).round().max(0.0) as usize;
    let roh = ende.saturating_sub(start);
    if start >= frames {
        return (start, 0);
    }
    (start, roh.min(frames - start))
}

/// Die Hülle an einer freien Kante: die gesetzte Blende, mindestens die 5-ms-Hülle.
///
/// `max` und nicht `+`: Eine Blende von einem Takt soll einen Takt dauern
/// und nicht einen Takt plus fünf Millisekunden.
///
/// Die Kurve kommt von aussen, ihre Vorgabe ist `Linear`.
#[cfg(test)]
fn freie_kante(takte: f64, kurve: Option<Kurve>, mass: Mass, laenge: usize) -> Kante {
    kante_mit_boden(takte, kurve, mass, laenge, mass.huelle)
}

/// Die Kante mit einem Boden, der nicht die 5-ms-Hülle sein muss: [`freie_kante`] ist sie mit `boden =
/// mass.huelle`; ein Stem hat den Boden 0 — seine Kanten tragen die Hülle schon in der Datei, und eine
/// zweite darüber dämpfte den Rand zweimal (0,25 statt 0,125 nach der halben Hülle bei einer Quelle von
/// 0,5). Eine gesetzte Blende gilt trotzdem.
fn kante_mit_boden(
    takte: f64,
    kurve: Option<Kurve>,
    mass: Mass,
    laenge: usize,
    boden: usize,
) -> Kante {
    // Die gesetzte Blende in Samples, auf die Cliplänge gedeckelt.
    let gesetzt = if takte.is_finite() && takte > 0.0 {
        (takte * mass.je_takt).round().min(laenge as f64) as usize
    } else {
        0
    };
    Kante {
        art: kurve.unwrap_or(Kurve::Linear),
        n: gesetzt.max(boden),
    }
}

/// Staucht zwei Kanten proportional, damit sie sich nie kreuzen.
///
/// Ohne gesetzte Blenden ist `ein = aus = huelle`; die Stauchung ergibt dann
/// `huelle · L / (2 · huelle)`, und das ist in Ganzzahlarithmetik exakt `L / 2`.
///
/// Gerechnet wird deshalb in `u64` und nicht in `f64`: Eine Rundung, die es nicht
/// gibt, kann auch nicht danebenliegen.
fn stauche(ein: Kante, aus: Kante, laenge: usize) -> (Kante, Kante) {
    if ein.n + aus.n <= laenge {
        return (ein, aus);
    }
    let summe = (ein.n + aus.n) as u64;
    let l = laenge as u64;
    (
        Kante {
            art: ein.art,
            n: ((ein.n as u64) * l / summe) as usize,
        },
        Kante {
            art: aus.art,
            n: ((aus.n as u64) * l / summe) as usize,
        },
    )
}

/// Die wirksamen Hüllkurven aller Clips — der Zwilling von
/// `wirksameFades()` in `ui/js/schnitt-modell.js`.
///
/// Der Bounce kennt kein „Crossfade". Er kennt nur die Frage, wie lang die Hülle eines Clips an dieser
/// Kante ist und welche Form sie hat — und die Überlappung mit dem Nachbarn setzt beides.
pub(crate) fn wirksame_fades(
    clips: &[Clip],
    spuren: &[Spur],
    mass: Mass,
    frames: usize,
    hoerbare: &[bool],
) -> Vec<(Kante, Kante)> {
    wirksame_fades_mit_boden(clips, spuren, mass, frames, hoerbare, None)
}

fn wirksame_fades_mit_boden(
    clips: &[Clip],
    spuren: &[Spur],
    mass: Mass,
    frames: usize,
    hoerbare: &[bool],
    boeden: Option<&[usize]>,
) -> Vec<(Kante, Kante)> {
    let lage: Vec<(usize, usize)> = clips
        .iter()
        .map(|c| lage_in_samples(c, mass.je_takt, frames))
        .collect();

    // Erst einmal jeder für sich: die gesetzte Blende, mindestens die Hülle — ausser auf einem Stem.
    let mut kanten: Vec<(Kante, Kante)> = clips
        .iter()
        .zip(&lage)
        .enumerate()
        .map(|(i, (c, &(_, l)))| {
            let stem = spuren.get(c.spur).is_some_and(|s| s.eingefroren);
            #[cfg(test)]
            let stem = stem && !MUTANT_FREEZE_HUELLE_ZWEIMAL.with(std::cell::Cell::get);
            let boden = if stem {
                0
            } else {
                boeden
                    .and_then(|b| b.get(i))
                    .copied()
                    .unwrap_or(mass.huelle)
            };
            (
                kante_mit_boden(c.einblend_takte, c.einblend_kurve, mass, l, boden),
                kante_mit_boden(c.ausblend_takte, c.ausblend_kurve, mass, l, boden),
            )
        })
        .collect();

    // Dann die Nachbarschaft: je Spur nach Startposition sortiert. Stumme
    // Clips zählen nicht mit — sie werden gar nicht erst dekodiert, und ein
    // unsichtbarer Partner, gegen den geblendet wird, wäre ein Loch.
    let mut reihe: Vec<usize> = (0..clips.len())
        .filter(|&i| hoerbare.get(i).copied().unwrap_or(true) && lage[i].1 > 0)
        .collect();
    reihe.sort_by_key(|&i| (clips[i].spur, lage[i].0));
    for paar in reihe.windows(2) {
        let (a, b) = (paar[0], paar[1]);
        if clips[a].spur != clips[b].spur {
            continue;
        }
        let t0 = lage[a].0.max(lage[b].0);
        let t1 = (lage[a].0 + lage[a].1).min(lage[b].0 + lage[b].1);
        if t1 > t0 {
            let n = t1 - t0;
            // Die Kurve der Überblendung gehört dem späteren Clip, und sie gilt für beide
            // Kanten. Zwei verschiedene Familien an einer Naht brächen die Komplementarität:
            // `g_A` und `g_B` ergänzen sich nur, wenn sie dieselbe Formel mit `x` und `1−x`
            // sind.
            let art = clips[b].einblend_kurve.unwrap_or(Kurve::EqualPower);
            kanten[a].1 = Kante { art, n };
            kanten[b].0 = Kante { art, n };
        }
    }

    for (k, &(_, l)) in kanten.iter_mut().zip(&lage) {
        *k = stauche(k.0, k.1, l);
    }
    kanten
}

/// Der Wert einer Kurve an der Stelle `x` (0 → stumm, 1 → voll).
///
/// Eine Funktion für beide Kanten. Auf dem Weg hinaus läuft `x` von 1 nach 0;
/// `sin(x·π/2)` mit fallendem x ist dieselbe Kurve wie `cos(y·π/2)` mit steigendem
/// y.
fn kurvenwert(art: Kurve, x: f32) -> f32 {
    match art {
        Kurve::Linear => x,
        Kurve::EqualPower => (x * std::f32::consts::FRAC_PI_2).sin(),
        // `sin²` und nicht `(1 − cos(xπ))/2`: Beides ist dieselbe Zahl
        // (Halbwinkelformel), aber die erste Form macht sichtbar, dass die
        // S-Kurve das Quadrat der equal-power-Kurve ist — und damit, warum
        // `sin² + cos² = 1` hier die Amplituden und dort die Leistungen
        // dicht hält.
        Kurve::SKurve => {
            let s = (x * std::f32::consts::FRAC_PI_2).sin();
            s * s
        }
    }
}

/// Der Hüllwert eines Samples — multiplikativ, nicht als Fallunterscheidung.
///
/// Weil `ein + aus <= laenge` nach der Stauchung immer gilt, überschneiden
/// sich die beiden Kanten nie: Höchstens einer der Faktoren ist ungleich 1.
/// Die Multiplikation kostet nichts und trägt trotzdem den Grenzfall, in dem
/// sich beide genau berühren.
pub(crate) fn huellwert(n: usize, laenge: usize, ein: Kante, aus: Kante) -> f32 {
    // Blockfenster dürfen über die Originalkante hinausreichen. Dort erklingt
    // nichts; weder ein Ausblendwert noch unsigned Subtraktion ist zulässig.
    if n >= laenge {
        return 0.0;
    }
    let mut h = 1.0f32;
    if ein.n > 0 && n < ein.n {
        h *= kurvenwert(ein.art, n as f32 / ein.n as f32);
    }
    // `n + aus >= laenge` und nicht `n >= laenge - aus`: Bei `aus > laenge` liefe die
    // Subtraktion in `usize` über.
    if aus.n > 0 && n.saturating_add(aus.n) >= laenge {
        h *= kurvenwert(aus.art, (laenge - n) as f32 / aus.n as f32);
    }
    if h < DENORMAL { 0.0 } else { h }
}

/// Mischt einen einzelnen Clip in den Puffer.
///
/// Der Wandlerkern an der Quellstelle, wenn die Abtastraten nicht
/// übereinstimmen: ein Kaiser-gefensterter Sinc der Offlinestufe, Durchlass bis 0,9
/// und Sperrbereich ab 1,0 der kleineren Nyquistfrequenz. Bei gleicher Rate
/// wird nichts gerechnet: Die Startstelle rundet auf das nächste ganze Frame
/// (höchstens ein halbes, 10 µs bei 48 kHz, für den ganzen Clip), und jedes Frame
/// geht bitgleich durch.
// `Mass` fasst bereits die vier globalen Masse zusammen. Kante, Stufe und Abbruch
// sind dagegen unabhängige Eigenschaften dieses einen Mischlaufs.
#[allow(clippy::too_many_arguments)]
fn mische_clip(
    pcm: &mut [f32],
    frames: usize,
    c: &Clip,
    quelle: &Exportquelle,
    mass: Mass,
    stufe: Stufe,
    bahn: Option<&Pegelbahn>,
    kanten: (Kante, Kante),
    quellende: Option<usize>,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(), SchnittFehler> {
    let Mass {
        je_takt,
        ziel_rate,
        versatz,
        ..
    } = mass;
    // Beim vollen Export ist das `frames`, bei einem Bereich weniger — die Länge steht
    // im Puffer selbst.
    let aus_frames = pcm.len() / 2;
    // Dieselbe Funktion, die `wirksame_fades` benutzt hat. Ein Sample
    // Unterschied zwischen „wo blende ich" und „wo schreibe ich" wäre genau
    // das Klicken, gegen das die Sample-genaue Fensterbildung gebaut ist.
    let (start, laenge) = lage_in_samples(c, je_takt, frames);
    if laenge == 0 {
        return Ok(());
    }

    // Unverändert auch beim Tempo-Angleich: WSOLA dehnt die Zeit und lässt die
    // Abtastrate stehen.
    let schritt = f64::from(quelle.abtastrate()) / f64::from(ziel_rate);
    // Und hier wird der Quellstart mitgedehnt — eine von genau zwei
    // Stellen (die andere ist `Quelle::binde` für den Abspielkopf).
    // `quelle_start_s` zählt überall sonst in Originalsekunden; in der
    // gedehnten Kopie ist eine Quellsekunde `dehnung` Sekunden lang.
    let quelle_start =
        crate::schnitt_warp::quellstart(c.quelle_start_s, c.dehnung, c.lokaler_warp.as_deref())
            * f64::from(quelle.abtastrate());
    let quelle_frames = quelle.frames();

    // Die beiden Kanten dieses Clips — fertig gerechnet, weil sie von der
    // Nachbarschaft abhängen und nicht nur vom Clip selbst
    // (siehe `wirksame_fades`).
    let (ein, aus) = kanten;

    // Clip-Pegel mal Spur-Pegel, einmal vor der Schleife. Zwei
    // Multiplikationen je Sample wären zwei zu viel für eine Zahl, die
    // über den ganzen Clip konstant ist — und der Leser sieht hier in
    // einer Zeile, aus welchen Stufen der Pegel entsteht.
    let g_konst = clip_gain_sauber(c.gain) * stufe.g;

    // Der Ausschnitt beginnt hier, nicht bei 0. Was vor dem Bereich liegt, wird
    // übersprungen statt gerechnet und weggeworfen; was dahinter liegt, beendet die
    // Schleife.
    let von_n = versatz.saturating_sub(start);
    let bis_n = laenge
        .min((versatz + aus_frames).saturating_sub(start))
        .min(quellende.unwrap_or(usize::MAX).saturating_sub(start));

    // Der Wert an einer Stelle ist der des Wandlerkerns: gleiche Rate reicht durch (bitgleich),
    // sonst ein bandbegrenzt interpolierter Wert der Offlinestufe — aus demselben Lesekopf wie der
    // Abspielkopf (`schnitt_spieler::mische_fenster`); der Test `fenster_klingt_wie_der_bounce` hält
    // beide Bit für Bit aneinander. Der Kern entsteht dabei vor der Schleife (`mit_render_lesekopf`,
    // bei ungleicher Rate), nicht im ersten Lesen.
    crate::audio::dsp::mit_render_lesekopf(schritt, |kopf| {
        for n in von_n..bis_n {
            if n % 4096 == 0 && soll_abbrechen() {
                return Err(SchnittFehler::Abgebrochen);
            }
            let q = quelle_start + (n as f64) * schritt;
            if q < 0.0 {
                continue;
            }
            let i = q.floor() as usize;
            // Der letzte gültige Quellframe wird gelesen.
            if hinter_der_quelle(i as u64, quelle_frames as u64) {
                break;
            }
            // Der Kern reicht über die Ränder der Quelle hinaus; dort ist Stille
            // (`TrackPuffer::frame` liefert sie hinter dem Ende, davor der Aufrufer).
            let Some((l, r)) = kopf.lies_fest(q, schritt, |f| {
                Some(if f < 0 {
                    (0.0, 0.0)
                } else {
                    quelle.frame(f as usize)
                })
            }) else {
                continue;
            };

            let mut g = g_konst * huellwert(n, laenge, ein, aus);
            // Die Pegelfahrt der Spur: ein Faktor je Frame, aus der absoluten Stelle der Fläche (`start + n`,
            // nicht der im Ausschnitt) — ein Bereichsexport rechnet an derselben Stelle denselben Wert wie der volle.
            // Dieselbe Zeile wie im Abspielkopf (`schnitt_spieler::mische_fenster`).
            if let Some(b) = bahn {
                g *= b.faktor_bei(start + n, je_takt);
            }

            // Hier gehen die beiden Kanäle auseinander — und nur hier. Der linke
            // Quellkanal bekommt `gl`, der rechte `gr`; bei einer Stereoquelle ist das eine
            // Balance und kein Verschieben (siehe `pan_gains`).
            let ziel = (start + n - versatz) * 2;
            pcm[ziel] += l * g * stufe.gl;
            pcm[ziel + 1] += r * g * stufe.gr;
        }
        Ok(())
    })
}

/// Liegt die Quellstelle `i` hinter dem Ende der Quelle? — die eine Bedingung, nach der Bounce
/// ([`mische_clip`]) und Spieler (`schnitt_spieler::mische_fenster`) aufhören zu lesen.
///
/// `i` ist der ganze Teil der Quellstelle. Der letzte gültige Frame (`i == quelle_frames − 1`) wird
/// gelesen: Der Wandlerkern braucht keinen Nachbarn, und was hinter dem Ende liegt, ist Stille
/// (`TrackPuffer::frame`, `Quelle::fenster_frame`).
#[inline]
pub(crate) fn hinter_der_quelle(i: u64, quelle_frames: u64) -> bool {
    #[cfg(test)]
    if MUTANT_LETZTER_FRAME.with(std::cell::Cell::get) {
        return i.saturating_add(1) >= quelle_frames;
    }
    i >= quelle_frames
}

/// Wo die Bounces liegen. Über `HADES_DATEN` umstellbar.
///
/// Der Zielordner kommt von hier und nie vom Client, damit kein Export eine
/// Aufnahme überschreiben kann.
pub fn ordner() -> PathBuf {
    crate::orte::daten().join("schnitte")
}

/// Macht aus einem Wunschnamen einen sicheren Dateinamen.
///
/// Nur Buchstaben, Ziffern, Strich und Unterstrich bleiben stehen. Ein
/// Name vom Client könnte sonst `..` oder einen Doppelpunkt enthalten und
/// aus dem Ordner herausführen — dieselbe Vorsicht wie bei jedem anderen
/// Pfad aus dem Netz.
pub fn sicherer_name(wunsch: &str) -> String {
    let mut s: String = wunsch
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    s.truncate(64);
    let s = s.trim_matches('_').to_string();
    if s.is_empty() {
        "schnitt".to_string()
    } else {
        s
    }
}

/// In welchem Format der Export auf die Platte geht.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// Die Vorgabe.
    #[default]
    Wav,
    /// FLAC, 24 Bit, über den Encoder.
    Flac,
}

impl Format {
    /// Die Dateiendung ohne Punkt.
    pub fn endung(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
        }
    }
}

// ── Das Renderziel des Exports

/// Was die Exportdatei hören soll — der Name auf dem Draht (`ziel` in `schnittRendern`).
///
/// Zwei benannte Ziele; was live anders klingt als die Datei, ist entweder ein benannter Zielunterschied
/// oder ein Fehler.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Renderziel {
    /// Clips, Hüllen, Spurketten, Spurpegel und Schnittpegel ohne Master-Kette des Pults.
    /// Die fertige Dateivorschau verwendet dasselbe Ziel wie der Export. Die gewöhnliche
    /// Live-Wiedergabe der Schnittfläche läuft separat durch das aktuelle Pult.
    #[default]
    Schnittmix,
    /// Die Fläche durch den übernommenen festen Masterstand: Master-Isolator, Filter,
    /// Effekt-Slot samt Fahne, Summenregler und Ausgangsstufe. Dateivorhören und Export
    /// verwenden dieselben Bausteine und denselben Auftrag ([`crate::audio::mastermix`]).
    Mastermix,
}

impl Renderziel {
    /// Derselbe Klangziel-Satz für Exportkarte und Laufprotokoll.
    pub fn satz(self) -> &'static str {
        match self {
            Self::Schnittmix => {
                "Schnittmix: Schnittspuren ohne Pultmaster. Dateivorhören und Export verwenden dasselbe Klangziel."
            }
            Self::Mastermix => {
                "Mastermix: Schnittspuren mit dem übernommenen Masterstand. Dateivorhören und Export verwenden genau diesen festen Stand."
            }
        }
    }
}

// ── Das Zahlenformat der Exportdatei

/// Wie breit ein Sample in der geschriebenen Datei ist.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bitformat {
    #[default]
    Float32,
    Int24,
    Int16,
}

impl Bitformat {
    /// Wie viele Bit ein Sample auf der Platte belegt.
    pub fn bits(self) -> u16 {
        match self {
            Self::Float32 => 32,
            Self::Int24 => 24,
            Self::Int16 => 16,
        }
    }

    /// Ob der Weg dorthin wirklich Auflösung wegnimmt.
    ///
    /// Die Quelle ist `f32` mit 24 Bit Mantisse. 32 Bit Float nimmt nichts weg; 24 und
    /// 16 tun es.
    pub fn ist_reduktion(self) -> bool {
        !matches!(self, Self::Float32)
    }

    /// Ein Schritt des Rasters auf der `f32`-Skala; 0 heisst „kein Raster".
    fn schritt(self) -> f32 {
        match self {
            Self::Float32 => 0.0,
            Self::Int24 => 1.0 / 8_388_608.0,
            Self::Int16 => 1.0 / 32_768.0,
        }
    }

    /// Der Name auf dem Draht — derselbe, den `Deserialize` liest (`float32`,
    /// `int24`, `int16`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Float32 => "float32",
            Self::Int24 => "int24",
            Self::Int16 => "int16",
        }
    }
}

/// Ob beim Reduzieren gedithert wird.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dither {
    /// TPDF, sobald das Bitformat wirklich reduziert — und nur für Samples, die nicht schon
    /// auf dem Raster liegen.
    #[default]
    Auto,
    /// Aus, auch bei einer Reduktion. Für den Vergleich und für
    /// Zwischendateien, die noch weiterverarbeitet werden.
    Aus,
}

/// Die Abtastraten, die der Export ausser der Quelle anbietet.
pub const ZIELRATEN: [u32; 3] = [44_100, 48_000, 96_000];

/// TPDF und nicht RPDF. Ein rechteckig verteiltes Dither entkoppelt den
/// Fehler nicht von der Modulation — der Rauschteppich atmet dann mit dem
/// Signal. Triangular Probability Density (die Summe zweier gleichverteilter
/// Würfe, Spannweite ±1 LSB) löst beide Momente und ist der Wert, den jedes
/// Lehrbuch nennt.
pub fn auf_raster(pcm: &mut [f32], format: Bitformat, dither: Dither, seed: u64) -> bool {
    let schritt = format.schritt();
    if schritt <= 0.0 {
        return false;
    }
    let mit_dither = dither == Dither::Auto;
    let mut gedithert = false;
    let mut wuerfel = Wuerfel::neu(seed);
    for x in pcm.iter_mut() {
        let mut wert = *x;
        if mit_dither {
            // Zwei Würfe minus eins: dreieckig über −1 bis +1 LSB.
            let rauschen = (wuerfel.naechster() + wuerfel.naechster() - 1.0) * schritt;
            let schritte = wert / schritt;
            // Neben dem Raster — und ein `NaN` liegt nirgends: Es bleibt eines.
            if schritte != schritte.round() {
                wert += rauschen;
                gedithert = true;
            }
        }
        *x = (wert / schritt).round() * schritt;
    }
    gedithert
}

/// Der Formatpfad ist der einzige Ort der Begrenzung. Die Renderstufe ist Float und
/// ungekappt; `Float32` hat gar keinen Bereich, den es zu begrenzen gälte (die Antwort ist
/// dann 0, und der Puffer bleibt unberührt). Aufgerufen wird die Funktion nach
/// [`auf_raster`]: Dither und Runden sind schon geschehen, und es bleibt nur das Klemmen auf
/// den größten und den kleinsten Code — dieselbe Reihenfolge wie im Schreiber
/// (`aufnahme::ganzzahl`, `flac::quantisiere`: erst runden, dann klemmen), nur dass der
/// Schreiber hinterher nichts mehr zu tun findet und nichts mehr verschweigen kann.
pub fn begrenze_auf_format(pcm: &mut [f32], format: Bitformat) -> u64 {
    let schritt = format.schritt();
    if schritt <= 0.0 {
        return 0;
    }
    let (tiefst, hoechst) = (-1.0f32, 1.0 - schritt);
    let mut frames = 0u64;
    for frame in pcm.as_chunks_mut::<2>().0 {
        let mut veraendert = false;
        for x in frame {
            let begrenzt = if x.is_nan() {
                0.0
            } else {
                x.clamp(tiefst, hoechst)
            };
            if begrenzt != *x {
                *x = begrenzt;
                veraendert = true;
            }
        }
        frames += u64::from(veraendert);
    }
    frames
}

/// Die Spitzen eines fertigen Stereopuffers, linear.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spitzen {
    /// Der größte Betrag eines Samples.
    pub sample: f32,
    /// Der True-Peak: vierfach überabgetastet nach ITU-R BS.1770-5, Annex 2 — der Messzweig
    /// aus `audio/truepeak.rs`, derselbe wie am Master, kein zweiter. Eine Schätzung des
    /// Maximums der Rekonstruktion, nie kleiner als `sample`.
    pub true_peak: f32,
}

/// Misst die Spitzen eines fertigen Stereopuffers. Mit kooperativem Abbruch alle 8192
/// Frames.
///
/// Der FIR-Schwanz wird am Ende geleert.
pub fn messe_spitzen(
    pcm: &[f32],
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Spitzen, SchnittFehler> {
    use crate::audio::truepeak::{TAPS_PRO_PHASE, TruePeak4x};
    let mut messer = TruePeak4x::default();
    for (n, frame) in pcm.as_chunks::<2>().0.iter().enumerate() {
        if n % 8192 == 0 && soll_abbrechen() {
            return Err(SchnittFehler::Abgebrochen);
        }
        messer.schritt(frame[0], frame[1]);
    }
    messer.stille(TAPS_PRO_PHASE);
    let werte = messer.auslesen();
    Ok(Spitzen {
        sample: werte.sample_peak[0].max(werte.sample_peak[1]) as f32,
        true_peak: werte.true_peak[0].max(werte.true_peak[1]) as f32,
    })
}

/// Ein kleiner, reproduzierbarer Würfel für das Dither.
///
/// xorshift64 (13/7/17, ohne Ausgabemultiplikation), acht Zeilen. Ein Zufallsgenerator für Rauschen
/// braucht keine kryptografische Güte.
struct Wuerfel(u64);

impl Wuerfel {
    fn neu(seed: u64) -> Self {
        // Die Null ist der Fixpunkt von xorshift; sie darf nie hineingehen.
        Self(seed | 1)
    }

    /// Gleichverteilt in `[0, 1)`.
    fn naechster(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        // Die oberen 24 Bit — genau die Mantisse eines `f32`.
        ((self.0 >> 40) as f32) / 16_777_216.0
    }
}

/// Wandelt einen verschachtelten Stereopuffer auf eine andere Abtastrate.
///
/// Der Wandlerstrom der Offlinestufe: ein Kaiser-gefensterter Sinc, Durchlass bis 0,9 und
/// Sperrbereich ab 1,0 der kleineren Nyquistfrequenz (121,6 dB), beim Heruntergehen mit gedehntem
/// Kern — dieselbe Rechnung wie der Export (`mische_clip`) an seinen Quellen.
///
/// Der Strom liefert `⌈Frames · nach / von⌉` (`ausgabelaenge`), also höchstens ein Frame mehr; der
/// überzählige Frame fällt weg.
pub fn wandle_rate(pcm: &[f32], von: u32, nach: u32) -> Vec<f32> {
    if von == nach || von == 0 || nach == 0 || pcm.len() < 2 {
        return pcm.to_vec();
    }
    let frames_ein = pcm.len() / 2;
    let verhaeltnis = f64::from(nach) / f64::from(von);
    let frames_aus = ((frames_ein as f64) * verhaeltnis).round().max(0.0) as usize;
    if frames_aus == 0 {
        return Vec::new();
    }
    let mut strom = crate::audio::dsp::Wandler::fuer_raten(
        crate::audio::dsp::kern_fuer(crate::audio::dsp::Stufe::Offline),
        2,
        von,
        nach,
    );
    let kapazitaet = crate::audio::dsp::ausgabelaenge(von, nach, frames_ein as u64) as usize;
    let mut aus = vec![0.0f32; 2 * kapazitaet.max(frames_aus)];
    let (_, erzeugt) = strom.verarbeite(&pcm[..2 * frames_ein], &mut aus);
    let spuelung = strom.abschliessen(&mut aus[2 * erzeugt..]);
    // `ausgabelaenge` rundet auf, `frames_aus` rundet: nie weniger, höchstens ein Frame mehr.
    aus.truncate(2 * frames_aus.min(erzeugt + spuelung));
    aus
}

/// Wo die Fahne eines Effekts endet — die Renderregel.
///
/// Bis −60 dBFS, höchstens zehn Sekunden. Gibt die Zahl der Frames
/// zurück, die von einem Nachlauf behalten werden: bis einschliesslich des
/// letzten Frames, in dem noch etwas über der Schwelle steht, und nie mehr
/// als [`FAHNE_MAX_S`].
pub fn fahne_laenge(schwanz: &[f32], abtastrate: u32) -> usize {
    let deckel =
        ((FAHNE_MAX_S * f64::from(abtastrate)).round().max(0.0) as usize).min(schwanz.len() / 2);
    let schwelle = crate::audio::dsp::db_zu_linear(FAHNE_SCHWELLE_DBFS);
    let mut letzter = 0usize;
    for (n, frame) in schwanz.as_chunks::<2>().0.iter().take(deckel).enumerate() {
        if frame[0].abs() >= schwelle || frame[1].abs() >= schwelle {
            letzter = n + 1;
        }
    }
    letzter
}

/// Wie [`fahne_laenge`], und dazu ein weiches Ende, wenn der Deckel greift: Klingt der Schwanz an der
/// Zehn-Sekunden-Grenze noch über der Schwelle, fallen seine letzten [`FAHNE_BLENDE_S`] Sekunden auf einer Kosinuskurve
/// auf null.
///
/// Was von selbst ausklingt, bleibt Bit für Bit, wie es ist: ein kürzerer Schwanz, und einer, der an der Grenze schon
/// unter der Schwelle liegt. „An der Grenze“ sind die letzten 25 ms, eine halbe Periode bei 20 Hz — ein Nulldurchgang
/// genau am Ende ist kein Ausklang.
pub fn fahne_ausblenden(schwanz: &mut [f32], abtastrate: u32) -> usize {
    let behalten = fahne_laenge(schwanz, abtastrate);
    let rate = f64::from(abtastrate);
    let deckel = (FAHNE_MAX_S * rate).round().max(0.0) as usize;
    let grenze = (rate / 40.0) as usize;
    if schwanz.len() / 2 < deckel || behalten + grenze <= deckel {
        return behalten;
    }
    let laenge = ((FAHNE_BLENDE_S * rate).round().max(1.0) as usize).min(behalten);
    let frames = schwanz.as_chunks_mut::<2>().0;
    for (k, frame) in frames[behalten - laenge..behalten].iter_mut().enumerate() {
        let anteil = (k + 1) as f64 / laenge as f64;
        let g = 0.5 * (1.0 + (std::f64::consts::PI * anteil).cos());
        for wert in frame {
            *wert = (f64::from(*wert) * g) as f32;
        }
    }
    behalten
}

/// So lang blendet eine Fahne aus, die der Deckel sonst abschnitte.
const FAHNE_BLENDE_S: f64 = 2.0;
/// Ab hier gilt eine Fahne als verklungen.
pub const FAHNE_SCHWELLE_DBFS: f32 = -60.0;
/// Und so lang darf sie höchstens sein.
pub const FAHNE_MAX_S: f64 = 10.0;

/// Die Vorlage, aus der ein Exportdateiname entsteht.
///
/// Sie ergibt für den Gesamtmix der ganzen Fläche genau `{projekt}`. Die
/// Platzhalter sind leer, wo es nichts zu sagen gibt; nur so bleibt eine Vorlage
/// eine Vorlage und wird nicht zu drei Sonderfällen.
pub const NAMENSVORLAGE: &str = "{projekt}{spur}{bereich}";

/// Setzt eine Namensvorlage ein — noch ohne [`sicherer_name`].
///
/// Bekannt sind `{projekt}`, `{spur}` und `{bereich}`. Unbekannte
/// Klammerausdrücke bleiben wörtlich stehen und werden von `sicherer_name`
/// zu Unterstrichen: Ein Tippfehler in der Vorlage soll auffallen, nicht
/// stillschweigend verschwinden.
pub fn dateiname(
    vorlage: &str,
    projekt: &str,
    spur: Option<usize>,
    bereich: Option<Bereich>,
) -> String {
    let spur_teil = spur.map_or_else(String::new, |s| format!("-spur{}", s + 1));
    let bereich_teil = bereich.map_or_else(String::new, |b| {
        format!("-t{}-{}", takt_wort(b.von_takt), takt_wort(b.bis_takt))
    });
    vorlage
        .replace("{projekt}", projekt)
        .replace("{spur}", &spur_teil)
        .replace("{bereich}", &bereich_teil)
}

// ── Freeze und Bounce einer Spur

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FreezeFehler {
    /// Die Spur gibt es nicht — oder es liegt kein Clip auf ihr.
    KeineSpur,
    /// Sie ist schon eingefroren.
    SchonEingefroren,
    /// Sie ist gar nicht eingefroren.
    NichtEingefroren,
    /// Die musikalische Uhr des Dokuments ist ungültig.
    Zeitbasis(String),
}

impl std::fmt::Display for FreezeFehler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::KeineSpur => write!(f, "auf dieser Spur liegt nichts zum Einfrieren"),
            Self::SchonEingefroren => write!(f, "diese Spur ist schon eingefroren"),
            Self::NichtEingefroren => write!(f, "diese Spur ist nicht eingefroren"),
            Self::Zeitbasis(grund) => write!(f, "Freeze-Zeitbasis: {grund}"),
        }
    }
}

/// Ob eine Spur eingefroren ist.
///
/// Der Zustand steht am Clip, nicht an der Spur — genau dort, wo auch jede
/// andere Bearbeitung steht (`Clip::processing`).
pub fn ist_eingefroren(project: &crate::projekt::Project, spur: &crate::projekt::ObjectId) -> bool {
    project
        .clips
        .iter()
        .any(|c| &c.track_id == spur && c.is_frozen_original())
}

/// Tatsächliche Datei-/Sampleursprünge einschließlich Gruppen und Notenzielen.
fn freeze_quellen(
    project: &crate::projekt::Project,
    spur: &crate::projekt::ObjectId,
) -> Vec<crate::projekt::ObjectId> {
    use crate::projekt::{ClipContent, TrackContent};
    let mut offen = vec![spur.clone()];
    let mut gesehen = std::collections::HashSet::new();
    let mut quellen = Vec::new();
    while let Some(track) = offen.pop() {
        if !gesehen.insert(track.clone()) {
            continue;
        }
        if !ist_eingefroren(project, &track)
            && let Some(t) = project.tracks.iter().find(|t| t.id == track)
            && let TrackContent::Instrument { instrument } = &t.content
            && let Some(source) = &instrument.sample_source_id
            && !quellen.contains(source)
        {
            quellen.push(source.clone());
        }
        for clip in project
            .clips
            .iter()
            .filter(|c| c.track_id == track && !c.is_frozen_original())
        {
            match &clip.content {
                ClipContent::Audio { source_id, .. } => {
                    if !quellen.contains(source_id) {
                        quellen.push(source_id.clone());
                    }
                }
                ClipContent::Arrangement { arrangement_id, .. } => {
                    if let Some(a) = project
                        .arrangements
                        .iter()
                        .find(|a| &a.id == arrangement_id)
                    {
                        offen.extend(a.track_ids.iter().cloned());
                    }
                }
                ClipContent::Pattern { pattern_id, .. } => {
                    if let Some(m) = project.patterns.iter().find(|m| &m.id == pattern_id) {
                        offen.extend(m.notes.iter().map(|n| n.track_id.clone()));
                    }
                }
                ClipContent::Automation { .. } => {}
            }
        }
    }
    quellen
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FreezeTimeline {
    arrangement_id: crate::projekt::ObjectId,
    before: crate::projekt::MusicalTime,
    after: crate::projekt::MusicalTime,
}
fn freeze_timelines(
    project: &crate::projekt::Project,
) -> Vec<(crate::projekt::ObjectId, FreezeTimeline)> {
    use crate::projekt::{MusicalTime, ProcessingKind, SourceOrigin};
    let aktiv = project
        .clips
        .iter()
        .flat_map(|c| &c.processing)
        .filter(|p| p.enabled && p.kind == ProcessingKind::Freeze)
        .filter_map(|p| p.result_source_id.as_ref())
        .collect::<std::collections::HashSet<_>>();
    project
        .sources
        .iter()
        .filter(|s| aktiv.contains(&s.id))
        .filter_map(|s| {
            let (operation, parameters) = match &s.origin {
                SourceOrigin::Derived {
                    operation,
                    parameters,
                    ..
                }
                | SourceOrigin::Generated {
                    operation,
                    parameters,
                } => (operation, parameters),
                _ => return None,
            };
            if operation != "freeze" {
                return None;
            }
            let timeline: FreezeTimeline =
                serde_json::from_value(parameters.get("freezeTimeline")?.clone()).ok()?;
            (timeline.before.valid()
                && timeline.after.valid()
                && timeline.before >= MusicalTime::ZERO
                && timeline.after >= timeline.before)
                .then(|| (s.id.clone(), timeline))
        })
        .collect()
}

/// Friert eine Spur auf eine schon gerenderte Datei ein.
///
/// Das Original bleibt im Projekt. Die alten Clips werden nicht entfernt,
/// sondern bekommen eine `Freeze`-Bearbeitung, die auf die neue abgeleitete Quelle
/// zeigt; daneben entsteht ein Clip, der diese Quelle spielt.
pub fn einfrieren(
    project: &mut crate::projekt::Project,
    spur: &crate::projekt::ObjectId,
    datei: &Path,
    dauer_s: f64,
) -> Result<crate::projekt::ObjectId, FreezeFehler> {
    use crate::projekt::{ClipContent, ObjectId, Processing, ProcessingKind, Source, SourceOrigin};
    if ist_eingefroren(project, spur) {
        return Err(FreezeFehler::SchonEingefroren);
    }
    let vorlage = project
        .clips
        .iter()
        .find(|c| &c.track_id == spur)
        .cloned()
        .ok_or(FreezeFehler::KeineSpur)?;

    // Der Stem beginnt bei Projektzeit null. Erst beide absoluten Grenzen ausrechnen:
    // Eine Dauer nach einem Tempowechsel ist kein BPM-Produkt.
    let anfang = project
        .clips
        .iter()
        .filter(|c| &c.track_id == spur)
        .map(|c| c.start)
        .min()
        .unwrap_or(vorlage.start);
    let ende = project
        .clips
        .iter()
        .filter(|c| &c.track_id == spur)
        .map(|c| crate::projekt::planung::zeit_addieren(c.start, c.duration))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| FreezeFehler::Zeitbasis(e.to_string()))?
        .into_iter()
        .max()
        .ok_or(FreezeFehler::KeineSpur)?;
    let mut laenge = crate::projekt::planung::zeit_subtrahieren(ende, anfang)
        .map_err(|e| FreezeFehler::Zeitbasis(e.to_string()))?;
    let tempo_bpm = project.tempo.0.first().map_or(120.0, |punkt| punkt.bpm);
    let uhr = crate::projekt::schnittuhr::SchnittUhr::neu(tempo_bpm, Some(&project.tempo))
        .map_err(FreezeFehler::Zeitbasis)?;
    let anfang_s = uhr
        .sekunden(anfang.quarters() / 4.0)
        .map_err(FreezeFehler::Zeitbasis)?;
    let laenge_s = uhr
        .spanne(anfang.quarters() / 4.0, laenge.quarters() / 4.0)
        .map_err(FreezeFehler::Zeitbasis)?;

    // Der Stem enthält bereits die echte Kanal-Fahne hinter der Originalkante.
    let ende_s = anfang_s + laenge_s;
    let stem_ende = if dauer_s.is_finite() && dauer_s > ende_s {
        let kandidat = crate::projekt::MusicalTime::from_quarters(
            uhr.takt_an_sekunden(dauer_s)
                .map_err(FreezeFehler::Zeitbasis)?
                * 4.0,
        )
        .map_err(FreezeFehler::Zeitbasis)?
        .max(ende);
        // Die inverse Uhr rundet auf Subticks. Ein Dateiende darf dadurch beim nächsten
        // ceil nicht noch einen Frame gewinnen.
        let liegt_davor = |zeit| -> Result<bool, FreezeFehler> {
            let dauer = crate::projekt::planung::zeit_subtrahieren(zeit, anfang)
                .map_err(|e| FreezeFehler::Zeitbasis(e.to_string()))?;
            Ok(anfang_s
                + uhr
                    .spanne(anfang.quarters() / 4.0, dauer.quarters() / 4.0)
                    .map_err(FreezeFehler::Zeitbasis)?
                <= dauer_s)
        };
        if liegt_davor(kandidat)? {
            kandidat
        } else {
            let mut links = crate::projekt::planung::subtick_einheiten(ende);
            let mut rechts = crate::projekt::planung::subtick_einheiten(kandidat);
            while rechts - links > 1 {
                let mitte = links + (rechts - links) / 2;
                let zeit = crate::projekt::planung::zeit_aus_einheiten(mitte)
                    .map_err(|e| FreezeFehler::Zeitbasis(e.to_string()))?;
                if liegt_davor(zeit)? {
                    links = mitte;
                } else {
                    rechts = mitte;
                }
            }
            crate::projekt::planung::zeit_aus_einheiten(links)
                .map_err(|e| FreezeFehler::Zeitbasis(e.to_string()))?
        }
    } else {
        ende
    };
    laenge = crate::projekt::planung::zeit_subtrahieren(stem_ende, anfang)
        .map_err(|e| FreezeFehler::Zeitbasis(e.to_string()))?;
    let arrangement_id = vorlage.arrangement_id.clone();
    let aktuell = project
        .arrangements
        .iter()
        .find(|a| a.id == arrangement_id)
        .ok_or(FreezeFehler::KeineSpur)?
        .length;
    let timelines = freeze_timelines(project);
    let vorhandene = timelines
        .iter()
        .filter(|(_, t)| t.arrangement_id == arrangement_id);
    let erwartet = vorhandene.clone().map(|(_, t)| t.after).max();
    let before = if erwartet == Some(aktuell) {
        vorhandene.map(|(_, t)| t.before).min().unwrap_or(aktuell)
    } else {
        aktuell
    };
    let timeline = FreezeTimeline {
        arrangement_id: arrangement_id.clone(),
        before,
        after: aktuell.max(stem_ende),
    };
    let mut parameters =
        crate::projekt::Parameters::from([("freezeTimeline".into(), serde_json::json!(timeline))]);
    let basis_id = format!("{}:freeze", spur.0);
    let mut quelle_id = ObjectId(basis_id.clone());
    let mut nummer = 1usize;
    while project.sources.iter().any(|q| q.id == quelle_id) {
        quelle_id = ObjectId(format!("{basis_id}:{nummer}"));
        nummer += 1;
    }
    // Jede Quelle genau einmal. Zwei Clips derselben Datei sind der
    // Normalfall auf einer Spur, und `validation` weist eine doppelte
    // Ursprungsnennung ab.
    let quellen = freeze_quellen(project, spur);
    let origin = if quellen.is_empty() {
        parameters.extend([
            ("projectId".into(), serde_json::json!(project.id)),
            ("trackId".into(), serde_json::json!(spur)),
            (
                "editRevision".into(),
                serde_json::json!(project.edit_revision),
            ),
            (
                "clipIds".into(),
                serde_json::json!(
                    project
                        .clips
                        .iter()
                        .filter(|c| &c.track_id == spur)
                        .map(|c| &c.id)
                        .collect::<Vec<_>>()
                ),
            ),
        ]);
        SourceOrigin::Generated {
            operation: "freeze".into(),
            parameters,
        }
    } else {
        SourceOrigin::Derived {
            source_ids: quellen,
            operation: "freeze".into(),
            parameters,
            provider: None,
        }
    };
    if let Some(a) = project
        .arrangements
        .iter_mut()
        .find(|a| a.id == arrangement_id)
    {
        a.length = timeline.after;
    }
    project.sources.push(Source {
        id: quelle_id.clone(),
        name: format!("{} (eingefroren)", vorlage.name),
        location: datei.to_string_lossy().into_owned(),
        previous_locations: Vec::new(),
        format: None,
        fingerprint: None,
        beatgrid: None,
        origin,
    });

    for clip in project.clips.iter_mut().filter(|c| &c.track_id == spur) {
        clip.processing.push(Processing {
            id: ObjectId(format!("{}:freeze", clip.id.0)),
            kind: ProcessingKind::Freeze,
            enabled: true,
            parameters: crate::projekt::Parameters::new(),
            source_range: None,
            frequency_range_hz: None,
            result_source_id: Some(quelle_id.clone()),
        });
    }

    // Der gefrorene Clip entsteht aus einem Original (Spur und Arrangement wandern
    // mit) — aber nichts davon, was klingt. Was der Stem schon trägt, steht nicht
    // noch einmal am Clip.
    let mut gefroren = vorlage;
    gefroren.id = ObjectId(format!("{}:freeze:clip", spur.0));
    gefroren.name = format!("{} (eingefroren)", gefroren.name);
    gefroren.start = anfang;
    gefroren.duration = laenge;
    gefroren.gain_db = 0.0;
    gefroren.fades = crate::projekt::Fades::default();
    gefroren.processing = Vec::new();
    gefroren.polarity = false;
    gefroren.offset_ms = 0.0;
    gefroren.pitch_semitones = 0.0;
    gefroren.pitch_mode = crate::projekt::PitchMode::default();
    // `source_duration` liest den vollständigen bereits gerenderten Stem ab seiner
    // eigenen Zeitlage, einschließlich Kanal-Fahne. Eine unbrauchbare
    // Dauer (`dauer_s` nicht endlich oder kürzer als der Anfang) fällt auf die Länge des Clips
    // zurück — die Validierung verlangt eine Dauer über null.
    let rest_s = if dauer_s.is_finite() {
        dauer_s - anfang_s
    } else {
        0.0
    };
    let ausschnitt_s = if rest_s > 0.0 { rest_s } else { laenge_s };
    gefroren.content = ClipContent::Audio {
        source_id: quelle_id.clone(),
        source_start: crate::projekt::SourceTime(anfang_s),
        source_duration: crate::projekt::SourceTime(ausschnitt_s.max(f64::MIN_POSITIVE)),
        warp: crate::projekt::Warp::default(),
    };
    project.clips.push(gefroren);
    Ok(quelle_id)
}

/// Nach Entfernen der eigenen Freeze-Objekte bleiben alle echten Quellverweise
/// maßgeblich, auch deaktivierte Processing- und Analyse-Ergebnisse.
fn freeze_quelle_referenziert(
    project: &crate::projekt::Project,
    id: &crate::projekt::ObjectId,
) -> bool {
    use crate::projekt::{ClipContent, SourceOrigin, TrackContent};
    project.decks.iter().any(|d| d.source_id.as_ref() == Some(id))
        || project.tracks.iter().any(|t| matches!(&t.content,
            TrackContent::Instrument { instrument } if instrument.sample_source_id.as_ref() == Some(id)))
        || project.clips.iter().any(|c| matches!(&c.content,
            ClipContent::Audio { source_id, .. } if source_id == id)
            || c.processing.iter().any(|p| p.result_source_id.as_ref() == Some(id)))
        || project.sources.iter().any(|s| &s.id != id && matches!(&s.origin,
            SourceOrigin::Derived { source_ids, .. } if source_ids.contains(id)))
        || project.analyses.iter().any(|a| a.source_ids.contains(id) || a.result_source_ids.contains(id))
}

/// Nimmt das Einfrieren zurück — Feld für Feld der Stand davor.
pub fn auftauen(
    project: &mut crate::projekt::Project,
    spur: &crate::projekt::ObjectId,
) -> Result<(), FreezeFehler> {
    use crate::projekt::{ObjectId, ProcessingKind};
    if !ist_eingefroren(project, spur) {
        return Err(FreezeFehler::NichtEingefroren);
    }
    let clip_id = ObjectId(format!("{}:freeze:clip", spur.0));
    let quelle_id = project
        .clips
        .iter()
        .find(|c| c.id == clip_id)
        .and_then(|c| match &c.content {
            crate::projekt::ClipContent::Audio { source_id, .. } => Some(source_id.clone()),
            _ => None,
        })
        .or_else(|| {
            project
                .clips
                .iter()
                .filter(|c| &c.track_id == spur)
                .flat_map(|c| &c.processing)
                .find(|p| p.enabled && p.kind == ProcessingKind::Freeze)
                .and_then(|p| p.result_source_id.clone())
        })
        .unwrap_or_else(|| ObjectId(format!("{}:freeze", spur.0)));
    let timelines = freeze_timelines(project);
    let timeline = timelines
        .iter()
        .find(|(id, _)| id == &quelle_id)
        .map(|(_, t)| t.clone());
    project.clips.retain(|c| c.id != clip_id);
    for clip in project.clips.iter_mut().filter(|c| &c.track_id == spur) {
        clip.processing.retain(|p| {
            p.kind != ProcessingKind::Freeze || p.result_source_id != Some(quelle_id.clone())
        });
    }
    if !freeze_quelle_referenziert(project, &quelle_id) {
        project.sources.retain(|q| q.id != quelle_id);
    }
    if let Some(t) = timeline {
        let erwartet = timelines
            .iter()
            .filter(|(_, x)| x.arrangement_id == t.arrangement_id)
            .map(|(_, x)| x.after)
            .max();
        let clips = project
            .clips
            .iter()
            .filter(|c| c.arrangement_id == t.arrangement_id)
            .map(|c| crate::projekt::planung::zeit_addieren(c.start, c.duration))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| FreezeFehler::Zeitbasis(e.to_string()))?;
        if let Some(a) = project
            .arrangements
            .iter_mut()
            .find(|a| a.id == t.arrangement_id)
            && Some(a.length) == erwartet
        {
            a.length = clips
                .into_iter()
                .chain(a.markers.iter().map(|m| m.at))
                .chain(a.regions.iter().map(|r| r.end))
                .fold(t.before, std::cmp::max);
        }
    }
    Ok(())
}

/// Eine Taktzahl als Namensteil: `8` bleibt `8`, `8,5` wird `8_5`.
fn takt_wort(takt: f64) -> String {
    if !takt.is_finite() {
        return "x".to_string();
    }
    if (takt - takt.round()).abs() < 1e-6 {
        return format!("{:.0}", takt.round());
    }
    format!("{takt:.2}").replace('.', "_")
}

/// Eine Marke auf der Fläche — für das Cue-Sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct Marke {
    /// Wo sie sitzt, in Takten ab Flächenanfang.
    pub takt: f64,
    /// Darf leer sein.
    pub name: String,
}

/// Was nach Ratenwandlung, Zahlenformat und Begrenzung wirklich in einer Exportdatei
/// steht — alle Spitzen linear; der Server macht daraus dBFS.
///
/// `spitze_vor_begrenzung` ist, was am Formatübergang ankam — nach der Ratenwandlung,
/// vor Dither, Runden und Begrenzen. Die Reduktion ist der Unterschied der beiden
/// Spitzen; eine eigene Zahl dafür gäbe es nur doppelt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ausgabestand {
    /// Das Zahlenformat der Datei (FLAC: immer 24 Bit).
    pub format: Bitformat,
    /// Die Spitze am Formatübergang: nach der Ratenwandlung, vor Dither, Runden und
    /// Begrenzen. Bei `Float32` ist sie die der Datei.
    pub spitze_vor_begrenzung: f32,
    /// Der größte Betrag eines Samples in der Datei.
    pub spitze_final: f32,
    /// Der True-Peak der Datei (vierfach überabgetastet, ITU-R BS.1770-5).
    pub true_peak_final: f32,
    /// Bei `Float32` immer 0.
    pub begrenzte_frames: u64,
}

/// Eine geschriebene Datei des Exports.
#[derive(Debug, Clone)]
pub struct Exportdatei {
    pub endpruefung: Option<endpruefung::Endpruefung>,
    pub pfad: PathBuf,
    /// Welche Spur — `None` beim Gesamtmix, sonst der Spurindex.
    pub spur: Option<usize>,
    pub dauer_s: f64,
    /// Der höchste Betrag nach dem Master, vor der Ratenwandlung und vor jeder
    /// Begrenzung, linear — der Messwert, aus dem die Oberfläche den Master-Versatz
    /// rechnet. Was in der Datei steht, sagt [`Exportdatei::ausgabe`].
    pub spitze: f32,
    /// `None` beim Cue-Sheet: Es ist kein Ton.
    pub ausgabe: Option<Ausgabestand>,
    pub render_herkunft: Option<crate::ressourcen::renderherkunft::Renderherkunft>,
}

#[derive(Debug, Clone)]
pub struct Exportwunsch<'a> {
    /// Optionaler LIST/INFO-Chunk im fertigen WAV-Export, nie in Aufnahmen.
    pub wav_info: bool,
    /// Mix, Stems und Cue gemeinsam unter dem sicheren Mixstamm ablegen.
    pub ordner_je_export: bool,
    /// `<mix>.wav.familie.json` neben dem WAV-Gesamtmix — nur auf Wunsch, Vorgabe aus.
    pub familie: bool,
    /// Wunschname, ohne Endung und ohne Pfad.
    pub name: &'a str,
    pub format: Format,
    /// Der Ausschnitt, `None` heisst die ganze Fläche.
    pub bereich: Option<Bereich>,
    /// Zusätzlich eine Datei je klingender Spur.
    pub stems: bool,
    /// None: alle klingenden Spuren; Some: nur diese Indizes.
    pub stem_spuren: Option<&'a [usize]>,
    /// Zusätzlich `<name>.cue` aus den Marken.
    pub cue_sheet: bool,
    /// Die Marken der Fläche, in Takten. Nur für das Cue-Sheet.
    pub marken: &'a [Marke],

    /// Die Abtastrate der Datei. `None` heisst: die des Auftrags.
    pub zielrate: Option<u32>,
    /// 32-Bit-Float (Vorgabe), 24 oder 16 Bit Ganzzahl.
    pub bitformat: Bitformat,
    /// Ob beim Reduzieren gedithert wird.
    pub dither: Dither,
    /// Der Würfelstart des Dithers. Gleiche Zahl, gleiche Datei.
    pub dither_seed: u64,
    /// Die Namensvorlage; `None` heisst [`NAMENSVORLAGE`].
    pub namensvorlage: Option<&'a str>,
    /// Ob hinter einem Bereich noch die Fahne mitgeschrieben wird.
    ///
    /// Spätere oder weiterlaufende Clips gehören nicht zur Fahne. [`fahne_laenge`]
    /// behält davon, was noch über −60 dBFS steht, höchstens [`FAHNE_MAX_S`] lang.
    pub fahne: bool,

    /// Das Renderziel. `None` ist der Schnittmix. Nur der Gesamtmix läuft durch ihn.
    pub mastermix: Option<&'a crate::audio::mastermix::Mastermix>,
}

impl Exportwunsch<'_> {
    /// Welche Rate die Datei bekommt — mit dem Auftrag als Rückfall.
    ///
    /// Eine Rate, die nicht in [`ZIELRATEN`] steht, wird nicht
    /// abgewiesen, sondern zur Rate des Auftrags: Dieselbe Haltung wie bei
    /// `db_zu_linear_bounce` und `Wahl::fenster` — ein unsinniger Wert
    /// lässt den Export nicht scheitern, er wird zurechtgerückt.
    fn rate(&self, auftrag: &Auftrag) -> u32 {
        match self.zielrate {
            Some(hz) if ZIELRATEN.contains(&hz) => hz,
            _ => auftrag.abtastrate,
        }
    }

    /// Das Bitformat, das die Datei wirklich bekommt.
    ///
    /// FLAC hat keine Wahl — siehe [`Bitformat`].
    fn bits(&self) -> Bitformat {
        match self.format {
            Format::Flac => Bitformat::Int24,
            Format::Wav => self.bitformat,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Quellenmass {
    frames: u64,
    kanaele: u16,
    abtastrate: u32,
}

#[derive(Debug, Clone, Copy)]
struct Exportbudget {
    /// Harte PCM-Grenze, die auch dem Decoder selbst übergeben wird.
    quelle_max_bytes: usize,
    /// Wie viele Ausgabeframes diese eine Datei bekommt — für den echten Fortschritt.
    frames: usize,
    /// Groesster PCM-Arbeitslauf samt Kanal-Fahne bzw. Mastervorgeschichte.
    arbeits_frames: usize,
}

/// Die gehaltenen Quellen eines Exports — der eine Ort, an dem er Quellbytes liest.
///
/// Gehalten heisst nicht nur gesperrt. Die Lease ([`Quellenhaltung`], `FILE_SHARE_READ |
/// FILE_SHARE_DELETE` ohne Schreibfreigabe) sperrt fremdes Schreiben an Ort und Stelle — ein
/// Ersetzen per rename erlaubt sie, weil sie es erlauben muss (ein Deck, das denselben Namen hält,
/// soll neu bouncen können).
pub(crate) struct Quellenbestand {
    /// Je Pfad, wie der Clip ihn schreibt.
    haltungen: HashMap<PathBuf, Quellenhaltung>,
}

/// Woher ein Renderdurchgang seine Quellen liest und wie gross ein einzelner Decode höchstens sein
/// darf — das Bündel, das `rendere_teil_mit_quelllimit` und `nachbereiten` statt zweier Einzelwerte
/// bekommen (sonst hätte `nachbereiten` acht Parameter).
#[derive(Clone, Copy)]
pub(crate) struct Quellzugriff<'a> {
    bestand: &'a Quellenbestand,
    /// Die harte PCM-Grenze je Volldecode.
    max_bytes: usize,
}

impl Quellenbestand {
    /// Nimmt für jede hörbare Quelle des Auftrags die Lease — je Datei eine.
    ///
    /// Die Lease zuerst, vor jedem Lesen. Ein fremder Schreiber lehnt die Arbeit ab: Der Satz
    /// kommt wörtlich aus `Fassungsfehler::Belegt`, der Abbruch bleibt ein Abbruch.
    fn halte(
        auftrag: &Auftrag,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, SchnittFehler> {
        let mut haltungen: HashMap<PathBuf, Quellenhaltung> = HashMap::new();
        let mut je_datei: HashMap<PathBuf, Quellenhaltung> = HashMap::new();
        let irgendwo_solo = auftrag.spuren.iter().any(|s| s.solo);
        for clip in &auftrag.clips {
            if soll_abbrechen() {
                return Err(SchnittFehler::Abgebrochen);
            }
            let klingt = match auftrag.spuren.get(clip.spur) {
                None => true,
                Some(spur) => spur_klingt(spur, irgendwo_solo),
            };
            if clip.gain == 0.0 || !klingt || haltungen.contains_key(&clip.pfad) {
                continue;
            }
            // Derselbe Wortlaut wie aus `Quellanker::oeffnen`: Wer die Datei nicht findet,
            // bekommt „Dateifassung nicht lesbar: …“ mit seinem Pfad.
            let kanonisch =
                std::fs::canonicalize(&clip.pfad).map_err(|e| SchnittFehler::Quelleninfo {
                    pfad: clip.pfad.clone(),
                    grund: Fassungsfehler::NichtLesbar(e.to_string()).to_string(),
                })?;
            let haltung = match je_datei.get(&kanonisch) {
                Some(schon_gehalten) => schon_gehalten.clone(),
                None => {
                    let neu =
                        Quellenhaltung::nehmen(&kanonisch, soll_abbrechen).map_err(
                            |e| match e {
                                Fassungsfehler::Abgebrochen => SchnittFehler::Abgebrochen,
                                anderes => SchnittFehler::Quelleninfo {
                                    pfad: clip.pfad.clone(),
                                    grund: anderes.to_string(),
                                },
                            },
                        )?;
                    je_datei.insert(kanonisch, neu.clone());
                    neu
                }
            };
            haltungen.insert(clip.pfad.clone(), haltung);
        }
        Ok(Self { haltungen })
    }

    fn haltung(&self, pfad: &Path) -> Option<&Quellenhaltung> {
        self.haltungen.get(pfad)
    }

    /// Der Zugriff für einen Renderdurchgang, mit seiner PCM-Grenze.
    fn zugriff(&self, max_bytes: usize) -> Quellzugriff<'_> {
        Quellzugriff {
            bestand: self,
            max_bytes,
        }
    }

    /// Dekodiert die Quelle über ihren Griff — nie über den Pfad.
    ///
    /// Eine Quelle, die nicht gehalten wird, ist ein Fehler des Aufrufers (Vermessung und Render
    /// nehmen dieselbe Hörbarkeitsregel) und wird gemeldet, nicht still über den Pfad gelesen:
    /// Ein Rückfall auf den Pfad wäre genau der Fehler, den dieser Typ ausschliesst.
    fn lade(&self, pfad: &Path, max_bytes: usize) -> Result<decode::TrackPuffer, SchnittFehler> {
        #[cfg(test)]
        if MUTANT_PFAD_NEU_OEFFNEN.with(std::cell::Cell::get) {
            return decode::lade_begrenzt(pfad, max_bytes).map_err(|grund| SchnittFehler::Quelle {
                pfad: pfad.to_path_buf(),
                grund,
            });
        }
        let haltung = self
            .haltung(pfad)
            .ok_or_else(|| SchnittFehler::Quelleninfo {
                pfad: pfad.to_path_buf(),
                grund: "die Quelle wird vom Export nicht gehalten".to_string(),
            })?;
        let griff = GriffQuelle::neu(Arc::clone(haltung.anker()), haltung.fassung().laenge);
        decode::lade_begrenzt_aus(pfad, Box::new(griff), max_bytes).map_err(|grund| {
            SchnittFehler::Quelle {
                pfad: pfad.to_path_buf(),
                grund,
            }
        })
    }
}

/// Hält und vermisst jede verwendete Datei, bevor Ausgabepuffer, Decoder oder Encoder ihre erste
/// grosse Allokation anlegen.
///
/// Die Quellen werden gehalten, solange der Export sie liest: [`Quellenbestand::halte`] nimmt
/// je Datei eines hörbaren Clips die Lease — vor dem Vermessen, damit die Messung und
/// alles danach unter ihr liegen. Der [`Quellenbestand`] kommt mit dem Mass zurück.
fn halte_und_vermesse_quellen(
    auftrag: &Auftrag,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(HashMap<PathBuf, Quellenmass>, Quellenbestand), SchnittFehler> {
    let bestand = Quellenbestand::halte(auftrag, soll_abbrechen)?;
    let mut masse: HashMap<PathBuf, Quellenmass> = HashMap::new();
    let mut je_datei: HashMap<PathBuf, Quellenmass> = HashMap::new();
    for clip in &auftrag.clips {
        if soll_abbrechen() {
            return Err(SchnittFehler::Abgebrochen);
        }
        if masse.contains_key(&clip.pfad) {
            continue;
        }
        // Eine stumme Quelle ist nicht gehalten und wird nicht vermessen.
        let Some(haltung) = bestand.haltung(&clip.pfad) else {
            continue;
        };
        let kanonisch = &haltung.fassung().kanonischer_pfad;
        let mass = match je_datei.get(kanonisch) {
            Some(schon_gemessen) => *schon_gemessen,
            None => {
                let quelle =
                    crate::ressourcen::pcm_stream::PcmQuelle::aus_haltung(haltung, soll_abbrechen)
                        .map_err(|e| SchnittFehler::Quelleninfo {
                            pfad: clip.pfad.clone(),
                            grund: e.to_string(),
                        })?;
                let info = quelle.info();
                let frames = info.frames.ok_or_else(|| SchnittFehler::Quelleninfo {
                    pfad: clip.pfad.clone(),
                    grund: "keine endliche Quellenlänge".to_string(),
                })?;
                let neu = Quellenmass {
                    frames,
                    kanaele: info.kanaele,
                    abtastrate: info.abtastrate,
                };
                je_datei.insert(kanonisch.clone(), neu);
                neu
            }
        };
        masse.insert(clip.pfad.clone(), mass);
    }
    Ok((masse, bestand))
}

/// Bekannte Spitzen des Vollpufferpfads. Gezählt werden nicht nur die
/// Ergebnisdaten, sondern auch der Filter-Kratzpuffer, der grösste Volldecode samt
/// Decoder-Zwischenpuffer, alle im Lauf gehaltenen WSOLA-Ergebnisse und die
/// formatspezifischen Schreibkopien.
fn pruefe_exportbudget(
    auftrag: &Auftrag,
    wahl: Wahl,
    _format: Format,
    masse: &HashMap<PathBuf, Quellenmass>,
    fahne: bool,
) -> Result<Exportbudget, SchnittFehler> {
    pruefe_exportbudget_mit_herkunft(auftrag, wahl, _format, masse, fahne, 0)
}
fn pruefe_exportbudget_mit_herkunft(
    auftrag: &Auftrag,
    wahl: Wahl,
    _format: Format,
    masse: &HashMap<PathBuf, Quellenmass>,
    fahne: bool,
    herkunft_bytes: u64,
) -> Result<Exportbudget, SchnittFehler> {
    if auftrag.clips.is_empty() {
        return Err(SchnittFehler::Leer);
    }
    let je_takt = samples_je_takt(auftrag.tempo, auftrag.abtastrate)
        .ok_or(SchnittFehler::Tempo(auftrag.tempo))?;
    let ende_frames = auftrag
        .clips
        .iter()
        .map(|c| (c.start_takt + c.laenge_takte) * je_takt)
        .fold(0.0f64, f64::max);
    let sekunden = ende_frames / f64::from(auftrag.abtastrate);
    if !sekunden.is_finite() || sekunden > MAX_SEKUNDEN {
        return Err(SchnittFehler::ZuLang { sekunden });
    }
    let frames = schlussframe(ende_frames);
    let (versatz, aus_frames) = wahl.fenster(frames, je_takt);
    if aus_frames == 0 {
        return Err(SchnittFehler::Leer);
    }

    let irgendwo_solo = auftrag.spuren.iter().any(|s| s.solo);
    let mut hoerbar_gefunden = false;
    let mut kette_aktiv = false;
    let mut quelle_max = 0u64;
    let mut vollquelle_max = 0u64;
    let mut quellfenster_aktiv = false;
    let mut warp_bytes = 0u64;
    let mut warps = HashSet::new();
    for clip in &auftrag.clips {
        if wahl.nur_spur.is_some_and(|spur| clip.spur != spur) {
            continue;
        }
        let klingt = match auftrag.spuren.get(clip.spur) {
            None => true,
            Some(spur) => spur_klingt(spur, irgendwo_solo),
        };
        if clip.gain == 0.0 || !klingt {
            continue;
        }
        hoerbar_gefunden = true;
        // Eine eingefrorene Spur hat keine Kette und braucht keinen Kratzpuffer.
        kette_aktiv |= auftrag
            .spuren
            .get(clip.spur)
            .is_some_and(|spur| !spur.eingefroren && !spur.kette.umgangen());
        let m = masse
            .get(&clip.pfad)
            .ok_or_else(|| SchnittFehler::Quelleninfo {
                pfad: clip.pfad.clone(),
                grund: "Quelle wurde nicht vermessen".to_string(),
            })?;
        let fenster = quellfenster::fenster(
            clip,
            *m,
            je_takt / f64::from(auftrag.abtastrate),
            auftrag.abtastrate,
        );
        vollquelle_max = vollquelle_max.max(
            m.frames
                .saturating_mul(u64::from(m.kanaele))
                .saturating_mul(size_of::<f32>() as u64),
        );
        quellfenster_aktiv |= fenster.is_some();
        let (quellframes, kanaele) = fenster.map_or((m.frames, m.kanaele), |(_, n)| (n, 2));
        let roh = quellframes
            .checked_mul(u64::from(kanaele))
            .and_then(|n| n.checked_mul(size_of::<f32>() as u64))
            .unwrap_or(u64::MAX);
        quelle_max = quelle_max.max(roh);

        let dehnung = crate::schnitt_warp::dehnung_sauber(clip.dehnung);
        let schluessel = (
            clip.pfad.clone(),
            crate::schnitt_warp::quellschluessel(dehnung, clip.lokaler_warp.as_deref()),
        );
        if (dehnung != 1.0 || clip.lokaler_warp.is_some()) && warps.insert(schluessel) {
            let ziel_frames = match &clip.lokaler_warp {
                None => (m.frames as f64 * dehnung).round(),
                Some(map) => map.ziel_frames(m.frames, m.abtastrate).map_err(|grund| {
                    SchnittFehler::Warp {
                        pfad: clip.pfad.clone(),
                        grund,
                    }
                })? as f64,
            };
            let ziel = if ziel_frames.is_finite() && ziel_frames >= 0.0 {
                (ziel_frames as u64)
                    .checked_mul(2)
                    .and_then(|n| n.checked_mul(size_of::<f32>() as u64))
                    .unwrap_or(u64::MAX)
            } else {
                u64::MAX
            };
            warp_bytes = warp_bytes.saturating_add(ziel);
        }
    }
    if !hoerbar_gefunden {
        return Err(SchnittFehler::AllesStumm);
    }

    // Bei gemischten Quellen kann eine ohnehin vollständig benötigte Datei die Spitze bestimmen.
    // Dann spart der Fensterweg global nichts, und es gilt das kleinere Arbeitsbudget.
    if vollquelle_max.saturating_sub(quelle_max).saturating_mul(2)
        <= crate::ressourcen::pcm_stream::PCM_BLOCK_ARBEIT_MAX_BYTES
    {
        quelle_max = vollquelle_max;
        quellfenster_aktiv = false;
    }

    let render_frames =
        aus_frames.saturating_add(if fahne && wahl.bereich.is_some() && kette_aktiv {
            (FAHNE_MAX_S * f64::from(auftrag.abtastrate)).ceil() as usize
        } else {
            0
        });
    let ausgabe_bytes = (render_frames as u64)
        .saturating_mul(2)
        .saturating_mul(size_of::<f32>() as u64);
    let vorlauf = crate::schnitt_kette::vorlauf_frames(auftrag.abtastrate).min(versatz);
    let kratz_bytes = if kette_aktiv {
        (render_frames.saturating_add(vorlauf) as u64)
            .saturating_mul(2)
            .saturating_mul(size_of::<f32>() as u64)
    } else {
        0
    };
    // `lade_begrenzt` deckelt sowohl den PCM-Vektor als auch ein einzelnes
    // Decoderpaket auf `quelle_max`: beide können gleichzeitig leben.
    let render_spitze = EXPORT_FESTE_RESERVE_BYTES
        .saturating_add(ausgabe_bytes)
        .saturating_add(kratz_bytes)
        .saturating_add(warp_bytes)
        .saturating_add(if quellfenster_aktiv {
            crate::ressourcen::pcm_stream::PCM_BLOCK_ARBEIT_MAX_BYTES
        } else {
            0
        })
        .saturating_add(quelle_max.saturating_mul(2));
    // Beide Formate werden in kleinen Blöcken geschrieben. WAV wandelt nur
    // diesen Block in Bytes, FLAC quantisiert und kodiert nur diesen Block;
    // die feste Reserve oben umfasst beide Arbeitsfenster.
    let schreib_spitze = EXPORT_FESTE_RESERVE_BYTES.saturating_add(ausgabe_bytes);
    let benoetigt = render_spitze
        .max(schreib_spitze)
        .saturating_add(herkunft_bytes);
    if benoetigt > EXPORT_JOB_MAX_BYTES {
        return Err(SchnittFehler::Speicherbudget {
            benoetigt,
            erlaubt: EXPORT_JOB_MAX_BYTES,
        });
    }
    Ok(Exportbudget {
        quelle_max_bytes: usize::try_from(quelle_max).unwrap_or(usize::MAX),
        frames: aus_frames,
        arbeits_frames: render_frames,
    })
}

/// Schreibt den Export: den Gesamtmix, wahlweise die Stems und das Cue-Sheet.
///
/// Die erste Datei ist immer der Gesamtmix. Ihn beschreiben die einzelnen Felder
/// von `schnittFertig`.
#[cfg(test)]
pub fn exportiere_mit_abbruch(
    auftrag: &Auftrag,
    wunsch: &Exportwunsch,
    soll_abbrechen: &mut dyn FnMut() -> bool,
    melde: &mut dyn FnMut(Fortschritt),
) -> Result<Vec<Exportdatei>, SchnittFehler> {
    exportiere_aus_basis(auftrag, wunsch, None, true, soll_abbrechen, melde)
}

pub fn exportiere_mit_abbruch_wahl(
    auftrag: &Auftrag,
    wunsch: &Exportwunsch,
    ueberschreiben: bool,
    soll_abbrechen: &mut dyn FnMut() -> bool,
    melde: &mut dyn FnMut(Fortschritt),
) -> Result<Vec<Exportdatei>, SchnittFehler> {
    exportiere_aus_basis(auftrag, wunsch, None, ueberschreiben, soll_abbrechen, melde)
}

pub(crate) fn exportiere_arrangement_mit_abbruch_wahl(
    pack: &arrangement::ArrangementPack,
    auftrag: &Auftrag,
    wunsch: &Exportwunsch,
    ueberschreiben: bool,
    soll_abbrechen: &mut dyn FnMut() -> bool,
    melde: &mut dyn FnMut(Fortschritt),
) -> Result<Vec<Exportdatei>, SchnittFehler> {
    exportiere_aus_basis(
        auftrag,
        wunsch,
        Some(pack),
        ueberschreiben,
        soll_abbrechen,
        melde,
    )
}

fn exportiere_aus_basis(
    auftrag: &Auftrag,
    wunsch: &Exportwunsch,
    pack: Option<&arrangement::ArrangementPack>,
    ueberschreiben: bool,
    soll_abbrechen: &mut dyn FnMut() -> bool,
    melde: &mut dyn FnMut(Fortschritt),
) -> Result<Vec<Exportdatei>, SchnittFehler> {
    // Die benannte Basis lebt auch waehrend Veroeffentlichung/Ruecknahme und
    // Cleanup. Quellen und Brokerreserve werden erst mit dieser Rueckkehr frei.
    let basis = Exportbasis::neu(auftrag, pack, soll_abbrechen)?;
    let mut dateien = exportdateien::ExportDateien::mit_ersatz(ueberschreiben);
    let ergebnis = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // Der Ordner wird einmal bestimmt.
        let vorlage = wunsch.namensvorlage.unwrap_or(NAMENSVORLAGE);
        let stamm = sicherer_name(&dateiname(vorlage, wunsch.name, None, wunsch.bereich));
        let basisordner = export_ordner();
        std::fs::create_dir_all(&basisordner).map_err(SchnittFehler::Datei)?;
        let ordner = dateien.exportordner(&basisordner, &stamm, wunsch.ordner_je_export)?;
        // Alle Ziele vor der ersten Rechnung: ein vorhandener Stem oder ein fremdes Manifest
        // scheitert jetzt vor dem Render, nicht an seinem Ende.
        dateien.pruefe_ziele_vorab(&exportziele(auftrag, wunsch, &basis, &ordner))?;
        #[cfg(test)]
        let erzwungen = STREAM_ERZWINGEN.with(std::cell::Cell::get);
        #[cfg(not(test))]
        let erzwungen = false;
        let mut ergebnis = if erzwungen || stream_export::erforderlich(auftrag, wunsch, &basis) {
            stream_export::exportiere(
                auftrag,
                wunsch,
                &basis,
                &ordner,
                soll_abbrechen,
                melde,
                &mut dateien,
            )
        } else {
            exportiere_vorbereitet(
                auftrag,
                wunsch,
                &basis,
                &ordner,
                soll_abbrechen,
                melde,
                &mut dateien,
            )
        }?;
        // INFO zentral, vor der Endprüfung: Ihr Hash deckt die veröffentlichten Bytes samt INFO.
        // Jede Tondatei trägt ihren eigenen Namen — der Mix den Projektnamen.
        if wunsch.wav_info && matches!(wunsch.format, Format::Wav) {
            dateien.ergaenze_info(&ergebnis, &|spur| match spur {
                None => wunsch.name.to_owned(),
                Some(s) => dateiname(vorlage, wunsch.name, Some(s), wunsch.bereich),
            })?;
        }
        dateien.pruefe_ton(
            &mut ergebnis,
            wunsch.rate(auftrag),
            wunsch.familie,
            soll_abbrechen,
        )?;
        Ok(ergebnis)
    }))
    .unwrap_or_else(|_| {
        Err(SchnittFehler::Datei(std::io::Error::other(
            "Exportworker-Panik",
        )))
    });
    match ergebnis {
        Ok(ergebnis) => match dateien.veroeffentliche(soll_abbrechen) {
            Ok(()) => Ok(ergebnis),
            Err(e) => Err(dateien.bei_fehler(e)),
        },
        Err(e) => Err(dateien.bei_fehler(e)),
    }
}

// Nur Tests: den Streamingweg auch für kurze Exporte nehmen.
#[cfg(test)]
thread_local! {
    pub(crate) static STREAM_ERZWINGEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Welche Spuren einen Stem bekommen — eine Liste für beide Renderwege und die Vorabprüfung.
fn stem_liste(auftrag: &Auftrag, wunsch: &Exportwunsch, basis: &Exportbasis<'_>) -> Vec<usize> {
    if !wunsch.stems {
        return Vec::new();
    }
    match basis {
        Exportbasis::Original { .. } => klingende_spuren(auftrag),
        Exportbasis::Arrangement(pack) => pack.klingende_spuren(),
    }
    .into_iter()
    .filter(|s| wunsch.stem_spuren.is_none_or(|wahl| wahl.contains(s)))
    .collect()
}

/// Der Pfad einer Tondatei des Exports: Gesamtmix (`None`) oder Stem einer Spur.
fn zielpfad(ordner: &Path, wunsch: &Exportwunsch, spur: Option<usize>) -> PathBuf {
    let vorlage = wunsch.namensvorlage.unwrap_or(NAMENSVORLAGE);
    ordner.join(format!(
        "{}.{}",
        sicherer_name(&dateiname(vorlage, wunsch.name, spur, wunsch.bereich)),
        wunsch.format.endung()
    ))
}

/// Alle Dateien, die dieser Export anlegen kann: Mix, Stems, Cue-Sheet und auf Wunsch das
/// Familienmanifest — für die Prüfung vor dem Render.
fn exportziele(
    auftrag: &Auftrag,
    wunsch: &Exportwunsch,
    basis: &Exportbasis<'_>,
    ordner: &Path,
) -> Vec<PathBuf> {
    let mix = zielpfad(ordner, wunsch, None);
    let mut ziele: Vec<PathBuf> = stem_liste(auftrag, wunsch, basis)
        .into_iter()
        .map(|s| zielpfad(ordner, wunsch, Some(s)))
        .collect();
    if wunsch.cue_sheet {
        let vorlage = wunsch.namensvorlage.unwrap_or(NAMENSVORLAGE);
        let stamm = sicherer_name(&dateiname(vorlage, wunsch.name, None, wunsch.bereich));
        ziele.push(ordner.join(format!("{stamm}.cue")));
    }
    if wunsch.familie && exportdateien::ist_wav(&mix) {
        ziele.push(exportfamilie::manifest_pfad(&mix));
    }
    ziele.insert(0, mix);
    ziele
}

/// Derselbe gehaltene Render-/Nachbereitungsweg wie ein Float32-Export, ohne Dateischreiben.
/// Ergebnis maximal64MiB; Quellen-, Warp- und Masterarbeit werden vor großer Allokation bilanziert.
pub(crate) fn rendere_vorhoeren(
    auftrag: &Auftrag,
    bereich: Option<Bereich>,
    fahne: bool,
    mastermix: Option<&crate::audio::mastermix::Mastermix>,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Gemischt, SchnittFehler> {
    let (masse, bestand) = halte_und_vermesse_quellen(auftrag, soll_abbrechen)?;
    let wahl = Wahl {
        bereich,
        nur_spur: None,
    };
    let budget = pruefe_exportbudget(auftrag, wahl, Format::Wav, &masse, fahne)?;
    let je_frame = 2 * size_of::<f32>() as u64;
    let fahnen = u8::from(mastermix.is_some()) + u8::from(fahne && bereich.is_some());
    let anhang = (f64::from(fahnen) * FAHNE_MAX_S * f64::from(auftrag.abtastrate)).ceil() as u64;
    let ausgabe_max = (budget.frames as u64)
        .saturating_add(anhang)
        .saturating_mul(je_frame);
    let erlaubt = crate::audio::DATEIVORSCHAU_MAX_BYTES as u64;
    if ausgabe_max > erlaubt {
        return Err(SchnittFehler::Speicherbudget {
            benoetigt: ausgabe_max,
            erlaubt,
        });
    }
    if mastermix.is_some() {
        let vorlauf = (0.5 * f64::from(auftrag.abtastrate)).ceil() as u64;
        let benoetigt = EXPORT_FESTE_RESERVE_BYTES
            .saturating_add(MASTERMIX_MIXER_BYTES)
            .saturating_add(3 * ausgabe_max)
            .saturating_add(vorlauf.saturating_mul(je_frame));
        if benoetigt > EXPORT_JOB_MAX_BYTES {
            return Err(SchnittFehler::Speicherbudget {
                benoetigt,
                erlaubt: EXPORT_JOB_MAX_BYTES,
            });
        }
    }
    let wunsch = Exportwunsch {
        wav_info: false,
        ordner_je_export: false,
        familie: false,
        name: "Vorhoeren",
        format: Format::Wav,
        bereich,
        stems: false,
        stem_spuren: None,
        cue_sheet: false,
        marken: &[],
        zielrate: None,
        bitformat: Bitformat::Float32,
        dither: Dither::Aus,
        dither_seed: 0,
        namensvorlage: None,
        fahne,
        mastermix,
    };
    let roh = rendere_teil_mit_fahne(
        auftrag,
        wahl,
        fahne,
        bestand.zugriff(budget.quelle_max_bytes),
        soll_abbrechen,
        &mut |_| {},
    )?;
    let (mix, _) = nachbereiten(
        roh,
        auftrag,
        &wunsch,
        wahl,
        Bitformat::Float32,
        soll_abbrechen,
    )?;
    if mix.pcm.len().saturating_mul(size_of::<f32>()) > crate::audio::DATEIVORSCHAU_MAX_BYTES {
        return Err(SchnittFehler::Speicherbudget {
            benoetigt: mix.pcm.len() as u64 * size_of::<f32>() as u64,
            erlaubt,
        });
    }
    Ok(mix)
}

/// `frames` und `frames_gesamt` sind gezählt, nicht geschätzt: der erste zählt, was
/// wirklich auf der Platte steht, der zweite, was zusammen daraufkommt. Beide sind
/// Ausgabeframes nach einer Ratenwandlung, also genau die Frames der Datei.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fortschritt {
    pub anteil: f32,
    /// Welche Spur gerade geschrieben wird; `None` ist der Gesamtmix.
    pub spur: Option<usize>,
    pub frames: u64,
    pub frames_gesamt: u64,
}

/// Dateidecoder und vorbereitete Root-Stems teilen Writer, Dither, Formatmessung,
/// Cue-Sheet und Fehlerbereinigung. Nur ihre PCM-Herkunft unterscheidet sich.
enum Exportbasis<'a> {
    Original {
        masse: HashMap<PathBuf, Quellenmass>,
        bestand: Quellenbestand,
    },
    Arrangement(&'a arrangement::ArrangementPack),
}
impl<'a> Exportbasis<'a> {
    fn herkunft_arbeit(&self, auftrag: &Auftrag, wunsch: &Exportwunsch) -> u64 {
        match self {
            Self::Original { bestand, .. } => {
                let solo = auftrag.spuren.iter().any(|s| s.solo);
                let mut mix = HashSet::new();
                let mut stems = HashSet::new();
                let mut bytes = 4096u64;
                for c in &auftrag.clips {
                    if auftrag
                        .spuren
                        .get(c.spur)
                        .is_some_and(|s| !spur_klingt(s, solo))
                    {
                        continue;
                    }
                    let Some(h) = bestand.haltung(&c.pfad) else {
                        return u64::MAX;
                    };
                    let f = h.fassung();
                    let je =
                        (std::mem::size_of::<crate::ressourcen::renderherkunft::Renderquelle>()
                            + std::mem::size_of::<crate::ressourcen::renderherkunft::Renderfassung>(
                            )) as u64
                            + f.kanonischer_pfad.as_os_str().len() as u64 * 2
                            + 256;
                    if mix.insert(&f.kanonischer_pfad) {
                        bytes = bytes.saturating_add(je * 2);
                    }
                    if wunsch.stems && stems.insert((c.spur, &f.kanonischer_pfad)) {
                        bytes = bytes.saturating_add(je * 2 + 4096);
                    }
                }
                bytes
            }
            Self::Arrangement(pack) => pack.herkunft_arbeit(wunsch.stems),
        }
    }
    fn herkunft(
        &self,
        auftrag: &Auftrag,
        spur: Option<usize>,
        datei: &Path,
    ) -> Result<Option<crate::ressourcen::renderherkunft::Renderherkunft>, SchnittFehler> {
        use crate::ressourcen::renderherkunft::{Renderherkunft, Renderquelle};
        let mut h = Renderherkunft::default();
        match self {
            Self::Original { bestand, .. } => {
                let solo = auftrag.spuren.iter().any(|s| s.solo);
                for c in &auftrag.clips {
                    if spur.is_some_and(|s| s != c.spur)
                        || auftrag
                            .spuren
                            .get(c.spur)
                            .is_some_and(|s| !spur_klingt(s, solo))
                    {
                        continue;
                    }
                    let quelle = bestand.haltung(&c.pfad).ok_or(SchnittFehler::Leer)?;
                    h.aufnehmen(Renderquelle::aus(None, quelle.fassung()))
                        .map_err(|e| SchnittFehler::Datei(std::io::Error::other(e)))?;
                }
            }
            Self::Arrangement(pack) => {
                for index in pack.klingende_spuren() {
                    if spur.is_some_and(|s| s != index) {
                        continue;
                    }
                    let Some(quelle) = &pack.stems[index].render_herkunft else {
                        return Ok(None);
                    };
                    h.erweitern(quelle)
                        .map_err(|e| SchnittFehler::Datei(std::io::Error::other(e)))?;
                }
                if let Some(k) = &pack.renderkontext {
                    let mut k = k.clone();
                    k.datei = Some(datei.to_path_buf());
                    k.spur_id = spur
                        .and_then(|i| pack.stems.get(i))
                        .map(|s| s.bus.track.0.clone());
                    h.kontext = Some(k);
                }
            }
        }
        Ok(Some(h))
    }
    fn neu(
        auftrag: &Auftrag,
        pack: Option<&'a arrangement::ArrangementPack>,
        abbruch: &mut dyn FnMut() -> bool,
    ) -> Result<Self, SchnittFehler> {
        if let Some(pack) = pack {
            return Ok(Self::Arrangement(pack));
        }
        let (masse, bestand) = halte_und_vermesse_quellen(auftrag, abbruch)?;
        Ok(Self::Original { masse, bestand })
    }
    fn budget(
        &self,
        auftrag: &Auftrag,
        wahl: Wahl,
        wunsch: &Exportwunsch,
    ) -> Result<Exportbudget, SchnittFehler> {
        match self {
            Self::Original { masse, .. } => pruefe_exportbudget_mit_herkunft(
                auftrag,
                wahl,
                wunsch.format,
                masse,
                wunsch.fahne,
                self.herkunft_arbeit(auftrag, wunsch),
            ),
            Self::Arrangement(pack) => pack.exportbudget(auftrag, wahl, wunsch),
        }
    }
    fn rendere(
        &self,
        auftrag: &Auftrag,
        wunsch: &Exportwunsch,
        wahl: Wahl,
        budget: Exportbudget,
        abbruch: &mut dyn FnMut() -> bool,
        melde: &mut dyn FnMut(f32),
    ) -> Result<Gemischt, SchnittFehler> {
        match self {
            Self::Original { bestand, .. } => rendere_teil_mit_fahne(
                auftrag,
                wahl,
                wunsch.fahne,
                bestand.zugriff(budget.quelle_max_bytes),
                abbruch,
                melde,
            ),
            Self::Arrangement(pack) => {
                let mix = pack.gemischt(auftrag, wahl, wunsch, abbruch)?;
                melde(1.0);
                Ok(mix)
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn nachbereiten(
        &self,
        roh: Gemischt,
        auftrag: &Auftrag,
        wunsch: &Exportwunsch,
        wahl: Wahl,
        _budget: Exportbudget,
        bits: Bitformat,
        abbruch: &mut dyn FnMut() -> bool,
    ) -> Result<(Gemischt, Ausgabestand), SchnittFehler> {
        match self {
            Self::Original { .. } => nachbereiten(roh, auftrag, wunsch, wahl, bits, abbruch),
            // Der Arrangementpack hat Gruppe/Fahne und Mastervorgeschichte bereits gerechnet.
            Self::Arrangement(_) => format_nachbereiten(roh, wunsch, bits, abbruch),
        }
    }
}

pub(crate) fn rendere_arrangement_vorhoeren(
    pack: &arrangement::ArrangementPack,
    auftrag: &Auftrag,
    bereich: Option<Bereich>,
    fahne: bool,
    mastermix: Option<&crate::audio::mastermix::Mastermix>,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Gemischt, SchnittFehler> {
    let wunsch = Exportwunsch {
        wav_info: false,
        ordner_je_export: false,
        familie: false,
        name: "Vorhoeren",
        format: Format::Wav,
        bereich,
        stems: false,
        stem_spuren: None,
        cue_sheet: false,
        marken: &[],
        zielrate: None,
        bitformat: Bitformat::Float32,
        dither: Dither::Aus,
        dither_seed: 0,
        namensvorlage: None,
        fahne,
        mastermix,
    };
    let wahl = Wahl {
        bereich,
        nur_spur: None,
    };
    let budget = pack.exportbudget(auftrag, wahl, &wunsch)?;
    let tail = if mastermix.is_some() {
        u64::from(pack.rate) * 10
    } else {
        0
    };
    let benoetigt = (budget.frames as u64 + tail) * 8;
    if benoetigt > crate::audio::DATEIVORSCHAU_MAX_BYTES as u64 {
        return Err(SchnittFehler::Speicherbudget {
            benoetigt,
            erlaubt: crate::audio::DATEIVORSCHAU_MAX_BYTES as u64,
        });
    }
    let mix = pack.gemischt(auftrag, wahl, &wunsch, abbruch)?;
    if mix.pcm.len() * size_of::<f32>() > crate::audio::DATEIVORSCHAU_MAX_BYTES {
        return Err(SchnittFehler::Speicherbudget {
            benoetigt: mix.pcm.len() as u64 * 4,
            erlaubt: crate::audio::DATEIVORSCHAU_MAX_BYTES as u64,
        });
    }
    Ok(mix)
}

fn exportiere_vorbereitet(
    auftrag: &Auftrag,
    wunsch: &Exportwunsch,
    basis: &Exportbasis<'_>,
    ordner: &Path,
    soll_abbrechen: &mut dyn FnMut() -> bool,
    melde: &mut dyn FnMut(Fortschritt),
    dateien: &mut exportdateien::ExportDateien,
) -> Result<Vec<Exportdatei>, SchnittFehler> {
    // Der Export rendert direkt in der Zielrate: Quelle → Zielrate in einem Schritt, mit dem
    // Kern der Offlinestufe — keine Zwischenstufe bei der Rate des Auftrags und keine zweite Wandlung
    // dahinter. Alles, was von der Rate abhängt — Lage der Clips in Frames, Ketten, Fahne, Budget,
    // Fortschritt —, rechnet ab hier mit der Zielrate.
    let rate = wunsch.rate(auftrag);
    let auftrag_in_zielrate;
    let auftrag = if rate == auftrag.abtastrate {
        auftrag
    } else {
        auftrag_in_zielrate = Auftrag {
            abtastrate: rate,
            ..auftrag.clone()
        };
        &auftrag_in_zielrate
    };
    // Erst zählen, dann rechnen. Der Anteil muss über den ganzen
    // Export laufen; wüsste die Schleife erst unterwegs, wie viele Dateien
    // es werden, spränge die Anzeige.
    let spuren = stem_liste(auftrag, wunsch, basis);
    let dateien_gesamt = (1 + spuren.len()) as f32;

    // Das ganze Paket wird vermessen, bevor die erste Zieldatei entsteht.
    // So hinterlässt ein zu grosser Stem keinen scheinbar fertigen Mix.
    let mix_wahl = Wahl {
        bereich: wunsch.bereich,
        nur_spur: None,
    };
    let mix_budget = basis.budget(auftrag, mix_wahl, wunsch)?;
    // Der Mastermix hat seine eigene Spitze: Die Datei liegt dort dreimal im Speicher — der Schnittmix,
    // der Strom durch den Mixer (mit 0,4 s Einschwingen, Leitung und der längsten Fahne) und die
    // zurechtgeschnittene Ergebnisdatei — und dazu der Mixer selbst (Decks, Effektpuffer; geschätzt, nicht
    // gemessen). Die Quellpuffer sind dann längst freigegeben.
    if wunsch.mastermix.is_some() {
        let je_frame = 2 * size_of::<f32>() as u64;
        let anhang_frames = (FAHNE_MAX_S * f64::from(rate)).ceil() as u64
            + (0.5 * f64::from(rate)).ceil() as u64
            + crate::audio::master::lookahead_frames(rate as f32) as u64;
        let benoetigt = EXPORT_FESTE_RESERVE_BYTES
            .saturating_add(3 * (mix_budget.arbeits_frames as u64).saturating_mul(je_frame))
            .saturating_add(anhang_frames.saturating_mul(je_frame))
            .saturating_add(MASTERMIX_MIXER_BYTES);
        if benoetigt > EXPORT_JOB_MAX_BYTES {
            return Err(SchnittFehler::Speicherbudget {
                benoetigt,
                erlaubt: EXPORT_JOB_MAX_BYTES,
            });
        }
    }
    let mut stem_budgets = Vec::with_capacity(spuren.len());
    for &spur in &spuren {
        if soll_abbrechen() {
            return Err(SchnittFehler::Abgebrochen);
        }
        let wahl = Wahl {
            bereich: wunsch.bereich,
            nur_spur: Some(spur),
        };
        stem_budgets.push(basis.budget(auftrag, wahl, wunsch)?);
    }

    // Der Ordner kommt aus `exportiere_aus_basis`: einmal bestimmt, für beide Wege.
    let bits = wunsch.bits();
    let vorlage = wunsch.namensvorlage.unwrap_or(NAMENSVORLAGE);
    // Der Stamm für das Cue-Sheet ist der des Gesamtmix: Das Cue-Sheet
    // beschreibt genau diese Datei.
    let stamm = sicherer_name(&dateiname(vorlage, wunsch.name, None, wunsch.bereich));

    // Wie viele Ausgabeframes zusammen entstehen — die Zahl unter dem
    // Fortschrittsbalken. Gerechnet aus dem Fenster, also vor der ersten Datei und
    // nicht während ihrer.
    let frames_gesamt: u64 =
        mix_budget.frames as u64 + stem_budgets.iter().map(|b| b.frames as u64).sum::<u64>();
    // Konservative Obergrenze: FLAC kann groesser als PCM werden; Reserve fuer Header,
    // Cue und alle moeglichen zehnsekundigen Fahnen.
    let fahnen =
        ((1 + spuren.len()) as u64 + u64::from(wunsch.mastermix.is_some())) * u64::from(rate) * 10;
    let pcm_bytes = frames_gesamt.saturating_add(fahnen).saturating_mul(8);
    let alt_bytes = if dateien.ersetzt() {
        let mut ziele = vec![ordner.join(format!("{stamm}.{}", wunsch.format.endung()))];
        for &spur in &spuren {
            ziele.push(ordner.join(format!(
                "{}.{}",
                sicherer_name(&dateiname(vorlage, wunsch.name, Some(spur), wunsch.bereich)),
                wunsch.format.endung()
            )));
        }
        if wunsch.cue_sheet {
            ziele.push(ordner.join(format!("{stamm}.cue")));
        }
        ziele
            .iter()
            .filter_map(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .fold(0u64, u64::saturating_add)
    } else {
        0
    };
    let cue_bytes = if wunsch.cue_sheet {
        wunsch
            .marken
            .iter()
            .fold(0u64, |sum, m| sum.saturating_add(m.name.len() as u64 + 256))
    } else {
        0
    };
    exportplatz::pruefe(
        ordner,
        pcm_bytes
            .saturating_add(alt_bytes)
            .saturating_add(cue_bytes)
            .saturating_add(1_048_576),
    )
    .map_err(SchnittFehler::Datei)?;
    let mut frames_bisher: u64 = 0;

    let mut ergebnis = Vec::with_capacity(1 + spuren.len());

    // ── Der Gesamtmix ────────────────────────────────────────────────
    let (mix, mix_stand) = {
        let mut teil = |a: f32| {
            melde(Fortschritt {
                anteil: a / dateien_gesamt,
                spur: None,
                frames: frames_bisher,
                frames_gesamt,
            })
        };
        let roh = basis.rendere(
            auftrag,
            wunsch,
            mix_wahl,
            mix_budget,
            soll_abbrechen,
            &mut teil,
        )?;
        basis.nachbereiten(
            roh,
            auftrag,
            wunsch,
            mix_wahl,
            mix_budget,
            bits,
            soll_abbrechen,
        )?
    };
    let pfad = ordner.join(format!("{stamm}.{}", wunsch.format.endung()));
    {
        let mut zaehle = |frames: u64| {
            frames_bisher += frames;
            melde(Fortschritt {
                anteil: 1.0 / dateien_gesamt,
                spur: None,
                frames: frames_bisher,
                frames_gesamt,
            });
        };
        let (temp, datei) = dateien.vorbereiten_mit_datei(&pfad)?;
        schreibe_vorbereitete_datei(
            (&temp, datei),
            &mix.pcm,
            rate,
            wunsch.format,
            bits,
            soll_abbrechen,
            &mut zaehle,
        )?;
    }
    ergebnis.push(Exportdatei {
        endpruefung: None,
        pfad: pfad.clone(),
        spur: None,
        dauer_s: mix.frames as f64 / f64::from(rate),
        spitze: mix.spitze,
        ausgabe: Some(mix_stand),
        render_herkunft: basis.herkunft(auftrag, None, &pfad)?,
    });
    // Ein ausdrücklicher Drop hält die Budgetzusicherung unabhängig davon, wie lange
    // der Compiler die lokale Variable lebend hält.
    drop(mix);

    // ── Die Stems ────────────────────────────────────────────────────
    for (n, &s) in spuren.iter().enumerate() {
        if soll_abbrechen() {
            return Err(SchnittFehler::Abgebrochen);
        }
        let fertig = (n + 1) as f32;
        let wahl = Wahl {
            bereich: wunsch.bereich,
            nur_spur: Some(s),
        };
        let stem = {
            let mut teil = |a: f32| {
                melde(Fortschritt {
                    anteil: (fertig + a) / dateien_gesamt,
                    spur: Some(s),
                    frames: frames_bisher,
                    frames_gesamt,
                })
            };
            basis.rendere(
                auftrag,
                wunsch,
                wahl,
                stem_budgets[n],
                soll_abbrechen,
                &mut teil,
            )
        };
        // Eine Spur, die zwischen Zählen und Rendern nichts mehr hergibt,
        // ist kein Fehler des Exports — sie bekommt einfach keine Datei.
        let stem = match stem {
            Ok(g) => g,
            Err(SchnittFehler::AllesStumm | SchnittFehler::Leer) => continue,
            Err(e) => return Err(e),
        };
        let (stem, stem_stand) = basis.nachbereiten(
            stem,
            auftrag,
            wunsch,
            wahl,
            stem_budgets[n],
            bits,
            soll_abbrechen,
        )?;
        let p = ordner.join(format!(
            "{}.{}",
            sicherer_name(&dateiname(vorlage, wunsch.name, Some(s), wunsch.bereich)),
            wunsch.format.endung()
        ));
        {
            let mut zaehle = |frames: u64| {
                frames_bisher += frames;
                melde(Fortschritt {
                    anteil: (fertig + 1.0) / dateien_gesamt,
                    spur: Some(s),
                    frames: frames_bisher,
                    frames_gesamt,
                });
            };
            let (temp, datei) = dateien.vorbereiten_mit_datei(&p)?;
            schreibe_vorbereitete_datei(
                (&temp, datei),
                &stem.pcm,
                rate,
                wunsch.format,
                bits,
                soll_abbrechen,
                &mut zaehle,
            )?;
        }
        ergebnis.push(Exportdatei {
            endpruefung: None,
            render_herkunft: basis.herkunft(auftrag, Some(s), &p)?,
            pfad: p,
            spur: Some(s),
            dauer_s: stem.frames as f64 / f64::from(rate),
            spitze: stem.spitze,
            ausgabe: Some(stem_stand),
        });
    }

    // ── Das Cue-Sheet ────────────────────────────────────────────────
    if wunsch.cue_sheet {
        if soll_abbrechen() {
            return Err(SchnittFehler::Abgebrochen);
        }
        let dateiname = pfad
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| stamm.clone());
        let text = cue_text(
            &dateiname,
            &stamm,
            wunsch.marken,
            wunsch.bereich,
            auftrag.tempo,
        );
        let cue = ordner.join(format!("{stamm}.cue"));
        let temp = dateien.vorbereiten(&cue)?;
        std::fs::write(&temp, text.as_bytes()).map_err(SchnittFehler::Datei)?;
        // Keine Audiodatei, kein `Exportdatei`-Eintrag mit Spitze.
        ergebnis.push(Exportdatei {
            endpruefung: None,
            pfad: cue,
            spur: None,
            dauer_s: 0.0,
            spitze: 0.0,
            ausgabe: None,
            render_herkunft: None,
        });
    }

    melde(Fortschritt {
        anteil: 1.0,
        spur: None,
        frames: frames_bisher,
        frames_gesamt,
    });
    Ok(ergebnis)
}

/// Fahne und Formatpfad — was nach dem Mischen noch passiert, und was am Ende
/// wirklich in der Datei steht.
///
/// Beides ist per Vorgabe wirkungslos: ohne `fahne` kein verlängerter Render,
/// mit `Float32` kein Raster und keine Begrenzung.
///
/// Die Reihenfolge ist der Vertrag: Fahne, dann der Formatübergang — Dither,
/// Runden, Begrenzen, in genau dieser Reihenfolge und genau einmal —, danach
/// wird gemessen.
fn nachbereiten(
    mut gemischt: Gemischt,
    auftrag: &Auftrag,
    wunsch: &Exportwunsch,
    wahl: Wahl,
    bits: Bitformat,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(Gemischt, Ausgabestand), SchnittFehler> {
    // Der Kanal-Ausklang stammt bereits aus demselben Lauf mit Null-Eingang.

    // ── Der Mastermix: die Fläche durch den Master-Weg des Pults
    //
    // Nur der Gesamtmix (`nur_spur == None`): Stems werden vor einer gemeinsamen Nichtlinearität abgegriffen und
    // bleiben Schnittmix. Nach der Fahne hinter einem Bereich und vor dem Formatübergang: Die Fläche samt ihrem
    // Nachlauf läuft durch die Kette, und das Ergebnis — samt der Fahne des Effekts — ist die Float-Stufe, an der
    // Dither, Runden und Begrenzen genau einmal ansetzen.
    if let Some(zustand) = wunsch.mastermix
        && wahl.nur_spur.is_none()
    {
        let pcm = crate::audio::mastermix::rendere(
            &gemischt.pcm,
            auftrag.abtastrate,
            zustand,
            soll_abbrechen,
        )
        .map_err(|_| SchnittFehler::Abgebrochen)?;
        gemischt.frames = pcm.len() / 2;
        gemischt.pcm = pcm;
        // „Nach dem Master“ heißt: die Spitze der Datei, bevor das Zahlenformat sie ändert.
        gemischt.spitze = groesster_betrag(&gemischt.pcm, soll_abbrechen)?;
    }

    format_nachbereiten(gemischt, wunsch, bits, soll_abbrechen)
}

fn format_nachbereiten(
    mut gemischt: Gemischt,
    wunsch: &Exportwunsch,
    bits: Bitformat,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(Gemischt, Ausgabestand), SchnittFehler> {
    // ── Der Formatübergang: Dither, Runden, Begrenzen ────────────────
    //
    // Bei `Float32` stimmt die Spitze am Formatübergang mit der der Datei überein, und
    // das steht auch so im Ergebnis.
    let spitze_vor_begrenzung = groesster_betrag(&gemischt.pcm, soll_abbrechen)?;
    let mut begrenzte_frames = 0;
    if bits.ist_reduktion() {
        if soll_abbrechen() {
            return Err(SchnittFehler::Abgebrochen);
        }
        auf_raster(&mut gemischt.pcm, bits, wunsch.dither, wunsch.dither_seed);
        // Hier und nur hier wird begrenzt. Der Schreiber klemmt danach
        // zwar auch noch (`aufnahme::ganzzahl`, `flac::quantisiere`), findet
        // aber nichts mehr zu tun — und eine Begrenzung, die erst der
        // Schreiber vornimmt, wäre eine, von der niemand etwas erfährt.
        begrenzte_frames = begrenze_auf_format(&mut gemischt.pcm, bits);
    }

    // ── Was jetzt in der Datei steht ─────────────────────────────────
    let spitzen = messe_spitzen(&gemischt.pcm, soll_abbrechen)?;
    let stand = Ausgabestand {
        format: bits,
        spitze_vor_begrenzung,
        spitze_final: spitzen.sample,
        true_peak_final: spitzen.true_peak,
        begrenzte_frames,
    };
    Ok((gemischt, stand))
}

/// Welche Spuren im Auftrag überhaupt etwas hergeben — für die Stems.
///
/// Dieselbe Regel wie im Renderer, und deshalb steht sie hier als
/// Aufruf von [`hoerbar`] und nicht als zweite Bedingung: Eine Spur klingt,
/// wenn sie nicht stumm ist, das Solo sie durchlässt, ihr Fader über dem
/// Boden steht — und wenn überhaupt ein Clip auf ihr liegt.
fn klingende_spuren(auftrag: &Auftrag) -> Vec<usize> {
    let irgendwo_solo = auftrag.spuren.iter().any(|s| s.solo);
    let mut da: Vec<usize> = Vec::new();
    for c in &auftrag.clips {
        if c.gain == 0.0 || da.contains(&c.spur) {
            continue;
        }
        let klingt = match auftrag.spuren.get(c.spur) {
            None => true,
            Some(s) => spur_klingt(s, irgendwo_solo),
        };
        if klingt {
            da.push(c.spur);
        }
    }
    da.sort_unstable();
    da
}

/// Eine reine Funktion — sie bekommt alles, was sie braucht, und gibt
/// Text zurück. Deshalb lässt sie sich Byte für Byte prüfen, und deshalb
/// steht das Schreiben daneben und nicht darin.
///
/// `INDEX` zählt in CD-Frames zu 1/75 s, das ist die Einheit des Formats —
/// nicht Millisekunden und nicht Audio-Frames.
pub fn cue_text(
    dateiname: &str,
    titel: &str,
    marken: &[Marke],
    bereich: Option<Bereich>,
    tempo: f64,
) -> String {
    // Sekunden je Takt aus dem Projekttempo — dieselbe Formel wie
    // `samples_je_takt`, nur ohne Abtastrate.
    let s_je_takt = if tempo.is_finite() && tempo > 0.0 {
        60.0 * SCHLAEGE_JE_TAKT / tempo
    } else {
        0.0
    };
    let von = bereich.map_or(0.0, |b| b.von_takt.max(0.0));
    let bis = bereich.map(|b| b.bis_takt);

    // Marken im Bereich, ab Bereichsanfang gezählt, aufsteigend.
    let mut punkte: Vec<(f64, String)> = marken
        .iter()
        .filter(|m| m.takt.is_finite() && m.takt >= von && bis.is_none_or(|b| m.takt < b))
        .map(|m| ((m.takt - von) * s_je_takt, cue_wort(&m.name)))
        .collect();
    punkte.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    // Ohne Track 01 bei 00:00:00 ist ein Cue-Sheet ungültig. Sitzt
    // dort keine Marke, sagt eine vorangestellte, wo die Datei anfängt.
    if punkte.first().is_none_or(|(t, _)| *t > 0.000_5) {
        punkte.insert(0, (0.0, cue_wort(titel)));
    }

    // CRLF, weil Cue-Sheets aus der DOS-Welt stammen und mehrere Leser
    // über blosses LF stolpern.
    let mut t = String::new();
    t.push_str(&format!("FILE \"{}\" WAVE\r\n", cue_wort(dateiname)));
    for (n, (sek, name)) in punkte.iter().enumerate() {
        t.push_str(&format!("  TRACK {:02} AUDIO\r\n", n + 1));
        t.push_str(&format!("    TITLE \"{name}\"\r\n"));
        t.push_str(&format!("    INDEX 01 {}\r\n", cue_zeit(*sek)));
    }
    t
}

/// Sekunden als `MM:SS:FF` mit FF in CD-Frames zu 1/75 s.
///
/// Die Minuten laufen über 99 hinaus weiter, statt umzubrechen: Ein
/// Cue-Sheet über hundert Minuten ist selten, aber eine Datei, die bei
/// 00:00 wieder anfängt, wäre falsch statt nur ungewöhnlich.
fn cue_zeit(sekunden: f64) -> String {
    let s = if sekunden.is_finite() {
        sekunden.max(0.0)
    } else {
        0.0
    };
    let frames_gesamt = (s * 75.0).round() as u64;
    let ff = frames_gesamt % 75;
    let sek_gesamt = frames_gesamt / 75;
    format!("{:02}:{:02}:{ff:02}", sek_gesamt / 60, sek_gesamt % 60)
}

/// Macht aus einem Namen etwas, das in ein gequotetes Cue-Feld passt.
///
/// Anführungszeichen und Zeilenumbrüche fliegen raus — sie zerlegten die
/// Zeile, und das Format kennt kein Escape. Leer heisst „Ohne Namen":
/// `TITLE ""` lesen manche Brennprogramme als Fehler.
fn cue_wort(roh: &str) -> String {
    let s: String = roh
        .chars()
        .filter(|c| *c != '"' && *c != '\r' && *c != '\n')
        .collect();
    let s = s.trim().to_string();
    if s.is_empty() {
        "Ohne Namen".to_string()
    } else {
        s
    }
}

/// Schreibt einen fertigen Puffer im gewählten Format.
///
/// Der Produktionspfad schreibt WAV und FLAC in kleinen Blöcken. Damit liegen beim
/// Schreiben weder eine vollständige Ganzzahlkopie des Mixes noch die fertige
/// FLAC-Datei zusätzlich im Speicher.
#[cfg(test)]
fn schreibe_datei(
    pfad: &Path,
    pcm: &[f32],
    abtastrate: u32,
    format: Format,
) -> Result<(), SchnittFehler> {
    schreibe_datei_mit_abbruch(
        pfad,
        pcm,
        abtastrate,
        format,
        Bitformat::Float32,
        &mut || false,
        &mut |_| {},
    )
}

/// Wohin der Export schreibt.
///
/// In der Produktion ist das [`ordner`]. Ein Test darf ihn thread-lokal umlenken —
/// `HADES_DATEN` ist prozessweit, und `cargo test` läuft nebenläufig.
fn export_ordner() -> PathBuf {
    #[cfg(test)]
    if let Some(eigen) = EXPORTORDNER.with(|zelle| zelle.borrow().clone()) {
        return eigen;
    }
    ordner()
}

#[cfg(test)]
thread_local! {
    /// Der Zielordner dieses Testthreads; `None` heisst [`ordner`].
    static EXPORTORDNER: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };

    /// Nach wie vielen Datenbytes ein Schreiber in diesem Test aufgeben soll.
    ///
    /// Der simulierte volle Datenträger. Ein echtes „no space left on device" ist
    /// auf einer gesunden Platte nicht herstellbar, und ohne ihn liesse sich der ganze
    /// Fehlerpfad nur behaupten — dieselbe Begründung wie bei
    /// [`crate::aufnahme::WavSchreiber`] und seiner Grenze.
    static SCHREIBGRENZE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };

    /// Thread-lokal wie die Zellen darüber.
    static MUTANT_PFAD_NEU_OEFFNEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    /// Ist er gesetzt, legt `wirksame_fades` auch auf den Stem einer eingefrorenen Spur
    /// die Mindesthülle. Die Probe zeigt damit, dass sie die doppelte Hülle an den
    /// Rändern findet.
    static MUTANT_FREEZE_HUELLE_ZWEIMAL: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };

    /// `pub(crate)`, damit die Probe im Spieler ihn setzen kann.
    pub(crate) static MUTANT_LETZTER_FRAME: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Der Wächter, der den Export dieses Testthreads in einen eigenen Ordner lenkt und ihn beim
/// Verlassen zurückstellt — der Zugang für die Referenzaufnahme, die ausserhalb dieser Datei
/// liegt und die thread-lokale Zelle darüber nicht anfassen kann.
#[cfg(test)]
pub(crate) struct ExportOrdnerWaechter;

/// Lenkt den Export dieses Testthreads nach `ziel`; der Rückgabewert stellt ihn zurück.
#[cfg(test)]
pub(crate) fn export_ordner_umlenken(ziel: PathBuf) -> ExportOrdnerWaechter {
    EXPORTORDNER.with(|zelle| *zelle.borrow_mut() = Some(ziel));
    ExportOrdnerWaechter
}

#[cfg(test)]
impl Drop for ExportOrdnerWaechter {
    fn drop(&mut self) {
        EXPORTORDNER.with(|zelle| *zelle.borrow_mut() = None);
    }
}

#[cfg(test)]
fn schreibe_datei_mit_abbruch(
    pfad: &Path,
    pcm: &[f32],
    abtastrate: u32,
    format: Format,
    bits: Bitformat,
    soll_abbrechen: &mut dyn FnMut() -> bool,
    melde_frames: &mut dyn FnMut(u64),
) -> Result<(), SchnittFehler> {
    crate::ressourcen::schreibweg::ersetzend_schreiben(
        pfad,
        |temp| {
            let datei = std::fs::OpenOptions::new()
                .write(true)
                .open(temp)
                .map_err(SchnittFehler::Datei)?;
            schreibe_vorbereitete_datei(
                (temp, datei),
                pcm,
                abtastrate,
                format,
                bits,
                soll_abbrechen,
                melde_frames,
            )
        },
        SchnittFehler::Datei,
    )
}

// Der Pfad ist ausschliesslich die bereits create_new-reservierte Datei dieses
// Exportlaufs.
fn schreibe_vorbereitete_datei(
    datei: (&Path, std::fs::File),
    pcm: &[f32],
    abtastrate: u32,
    format: Format,
    bits: Bitformat,
    soll_abbrechen: &mut dyn FnMut() -> bool,
    melde_frames: &mut dyn FnMut(u64),
) -> Result<(), SchnittFehler> {
    if soll_abbrechen() {
        return Err(SchnittFehler::Abgebrochen);
    }
    let (pfad, datei) = datei;
    match format {
        Format::Wav => {
            drop(datei);
            let mut schreiber =
                crate::aufnahme::WavSchreiber::neu_mit_bits(pfad, abtastrate, 2, bits.bits())
                    .map_err(SchnittFehler::Datei)?;
            #[cfg(test)]
            if let Some(grenze) = SCHREIBGRENZE.with(std::cell::Cell::get) {
                schreiber = schreiber.mit_grenze(grenze);
            }
            let mut geschrieben = 0u64;
            for block in pcm.chunks(DATEI_BLOCK_SAMPLES) {
                geschrieben += block.len() as u64 * 4;
                if exportplatz::schreibgrenze().is_some_and(|g| geschrieben > g) {
                    return Err(SchnittFehler::Datei(std::io::Error::new(
                        std::io::ErrorKind::StorageFull,
                        "Datentraeger voll (Pruefgrenze)",
                    )));
                }
                if soll_abbrechen() {
                    return Err(SchnittFehler::Abgebrochen);
                }
                schreiber.schreibe(block).map_err(SchnittFehler::Datei)?;
                melde_frames((block.len() / 2) as u64);
            }
            schreiber.sichere().map_err(SchnittFehler::Datei)
        }
        Format::Flac => {
            let mut schreiber =
                crate::flac::FlacSchreiber::aus_datei(datei, 2, abtastrate, pcm.len() as u64)
                    .map_err(|e| match e {
                        crate::flac::FlacFehler::Datei(io) => SchnittFehler::Datei(io),
                        andere => SchnittFehler::Datei(std::io::Error::other(andere.to_string())),
                    })?;
            let mut geschrieben = 0u64;
            for block in pcm.chunks(DATEI_BLOCK_SAMPLES) {
                geschrieben += block.len() as u64 * 4;
                if exportplatz::schreibgrenze().is_some_and(|g| geschrieben > g) {
                    return Err(SchnittFehler::Datei(std::io::Error::new(
                        std::io::ErrorKind::StorageFull,
                        "Datentraeger voll (Pruefgrenze)",
                    )));
                }
                if soll_abbrechen() {
                    return Err(SchnittFehler::Abgebrochen);
                }
                schreiber.schreibe(block).map_err(|e| match e {
                    crate::flac::FlacFehler::Datei(io) => SchnittFehler::Datei(io),
                    andere => SchnittFehler::Datei(std::io::Error::other(andere.to_string())),
                })?;
                melde_frames((block.len() / 2) as u64);
            }
            schreiber.sichere().map_err(|e| match e {
                crate::flac::FlacFehler::Datei(io) => SchnittFehler::Datei(io),
                andere => SchnittFehler::Datei(std::io::Error::other(andere.to_string())),
            })
        }
    }
}

/// 64 KiB `f32` beziehungsweise 64 KiB rohe WAV-Bytes je Schreibschritt.
/// Durch Stereo ist die Zahl gerade und endet nie mitten in einem Frame.
const DATEI_BLOCK_SAMPLES: usize = 16_384;

/// Schreibt einen fertigen Puffer als WAV.
///
/// Benutzt den Schreiber aus `aufnahme.rs` — einen WAV-Kopf im Projekt,
/// nicht zwei. Der dort ist auf Mitschreiben ausgelegt (er frischt die
/// Grössenangaben alle fünf Sekunden auf); für einen fertigen Puffer ist
/// das eine Auffrischung zu viel und schadet nicht.
#[cfg(test)]
fn schreibe_wav(pfad: &Path, pcm: &[f32], abtastrate: u32) -> std::io::Result<()> {
    let mut w = crate::aufnahme::WavSchreiber::neu(pfad, abtastrate, 2)?;
    for block in pcm.chunks(DATEI_BLOCK_SAMPLES) {
        w.schreibe(block)?;
    }
    w.sichere()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget_auftrag(laenge_takte: f64) -> (Auftrag, HashMap<PathBuf, Quellenmass>) {
        let pfad = PathBuf::from("budget-quelle.wav");
        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: vec![Clip {
                pfad: pfad.clone(),
                start_takt: 0.0,
                laenge_takte,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
            spuren: Vec::new(),
            master_db: 0.0,
        };
        let masse = HashMap::from([(
            pfad,
            Quellenmass {
                frames: 48_000,
                kanaele: 2,
                abtastrate: 48_000,
            },
        )]);
        (auftrag, masse)
    }

    #[test]
    fn exportbudget_weist_vollpuffer_vor_der_allokation_ab() {
        let (auftrag, masse) = budget_auftrag(512.0);
        let fehler = pruefe_exportbudget(&auftrag, Wahl::GANZ, Format::Wav, &masse, false)
            .expect_err("eine 1024-Sekunden-Ausgabe passt nicht in 192 MiB");
        assert!(matches!(
            fehler,
            SchnittFehler::Speicherbudget {
                benoetigt,
                erlaubt: EXPORT_JOB_MAX_BYTES,
            } if benoetigt > EXPORT_JOB_MAX_BYTES
        ));
    }

    #[test]
    fn exportbudget_bilanziert_beide_writer_blockweise() {
        // 50 Takte bei 120 BPM sind 100 Sekunden bzw. 36,6 MiB PCM. Beide
        // Writer halten davon nur einen kleinen Arbeitsblock zusätzlich.
        let (auftrag, masse) = budget_auftrag(50.0);
        assert!(pruefe_exportbudget(&auftrag, Wahl::GANZ, Format::Wav, &masse, false).is_ok());
        assert!(pruefe_exportbudget(&auftrag, Wahl::GANZ, Format::Flac, &masse, false).is_ok());
    }

    /// Der Panoramafaktor einer Spur in Mittelstellung — 1,0 je Kanal.
    ///
    /// Als benannte Konstante, damit jede dieser Erwartungen sagt, dass hier eine Spurstufe
    /// wirkt.
    const MITTE: f32 = 1.0;

    fn tempordner(name: &str) -> crate::testordner::Testordner {
        // Mit Prozessnummer: Zwei `cargo test` nebeneinander teilten sich sonst denselben
        // Ordner - der eine loescht, waehrend der andere darin rendert. Und er raeumt sich
        // selbst weg, sobald der Test ihn loslaesst.
        //
        // ist ein Waechter, der beim Verlassen des Tests `remove_dir_all` ruft - auch wenn
        // der Test faellt.
        crate::testordner::Testordner::neu(&format!("schnitt-{name}"))
    }

    /// Schreibt eine Test-WAV mit konstantem Wert.
    fn schreib_ton(ordner: &Path, name: &str, wert: f32, frames: usize, rate: u32) -> PathBuf {
        let pfad = ordner.join(name);
        let pcm: Vec<f32> = std::iter::repeat_n(wert, frames * 2).collect();
        schreibe_wav(&pfad, &pcm, rate).unwrap();
        pfad
    }

    /// Schreibt eine WAV mit Klicks in festem Abstand — damit sich ein
    /// Zeitpunkt am Ergebnis ablesen lässt und nicht nur ein Pegel.
    fn schreib_klicks(
        ordner: &Path,
        name: &str,
        abstand_s: f64,
        erster_s: f64,
        frames: usize,
        rate: u32,
    ) -> PathBuf {
        let pfad = ordner.join(name);
        let mut pcm = vec![0.0f32; frames * 2];
        let mut k = 0usize;
        loop {
            let start = ((erster_s + k as f64 * abstand_s) * f64::from(rate)).round() as usize;
            if start >= frames {
                break;
            }
            for n in start..(start + 64).min(frames) {
                pcm[n * 2] = 0.9;
                pcm[n * 2 + 1] = 0.9;
            }
            k += 1;
        }
        schreibe_wav(&pfad, &pcm, rate).unwrap();
        pfad
    }

    /// Die Zeitpunkte der Klicks in einem gemischten Puffer, in Sekunden.
    fn klickzeiten(pcm: &[f32], rate: u32, schwelle: f32) -> Vec<f64> {
        let mut heraus = Vec::new();
        let mut drin = false;
        for i in 0..(pcm.len() / 2) {
            let a = pcm[i * 2].abs();
            if a > schwelle && !drin {
                heraus.push(i as f64 / f64::from(rate));
                drin = true;
            } else if a <= schwelle * 0.5 {
                drin = false;
            }
        }
        heraus
    }

    /// Ein Clip über eine Sekunde (ein halber Takt bei 120 BPM) ab Takt 0, ohne Blenden, Pegel 1.
    fn stem_clip(pfad: PathBuf) -> Clip {
        Clip {
            pfad,
            start_takt: 0.0,
            laenge_takte: 0.5,
            quelle_start_s: 0.0,
            gain: 1.0,
            spur: 0,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        }
    }

    #[test]
    fn stummer_clip_bleibt_lang_ohne_stimme_und_bounce_dekodierung_auch_im_exportbudget() {
        let ordner = tempordner("clip-stumm-export");
        let mut stumm = stem_clip(ordner.join("existiert-nicht.wav"));
        stumm.gain = 0.0;
        stumm.laenge_takte = 1.0;
        let mut auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: vec![stumm],
            spuren: Vec::new(),
            master_db: 0.0,
        };
        assert!(klingende_spuren(&auftrag).is_empty());
        assert!(matches!(
            pruefe_exportbudget(&auftrag, Wahl::GANZ, Format::Wav, &HashMap::new(), false),
            Err(SchnittFehler::AllesStumm)
        ));
        let quelle = schreib_ton(&ordner, "ton.wav", 0.25, 48_000, 48_000);
        auftrag.clips.push(stem_clip(quelle));
        let (masse, _bestand) = halte_und_vermesse_quellen(&auftrag, &mut || false).unwrap();
        assert_eq!(masse.len(), 1, "nur die hörbare Quelle wird vermessen");
        let budget = pruefe_exportbudget(&auftrag, Wahl::GANZ, Format::Wav, &masse, false).unwrap();
        assert_eq!(
            budget.frames, 96_000,
            "die stumme Geometrie bleibt erhalten"
        );
        let gemischt = rendere(&auftrag).unwrap();
        assert_eq!(gemischt.pcm.len(), 96_000 * 2);
        assert!(gemischt.pcm[..48_000 * 2].iter().any(|s| *s != 0.0));
        assert!(gemischt.pcm[48_000 * 2..].iter().all(|s| *s == 0.0));
    }

    /// Der Aufbau der Einfrier-Tests: eine Quelle (konstant 0,25 auf beiden Kanälen), eine Stufe
    /// (−6 dB, Panorama 0,5 — ungleich Mitte, damit ein doppeltes Panorama auffällt), das Ergebnis
    /// des Bounce mit dieser Stufe (`roh`, das, was ein Stem trägt) und der Stem als Datei.
    fn einfrier_aufbau(
        name: &str,
    ) -> (
        crate::testordner::Testordner,
        Auftrag,
        Gemischt,
        PathBuf,
        Spur,
    ) {
        let ordner = tempordner(name);
        let rate = 48_000u32;
        let quelle = schreib_ton(&ordner, "quelle.wav", 0.25, 48_000, rate);
        let stufe = Spur {
            db: -6.0,
            pan: 0.5,
            ..Spur::default()
        };
        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: rate,
            clips: vec![stem_clip(quelle)],
            spuren: vec![stufe],
            master_db: 0.0,
        };
        let roh = rendere(&auftrag).unwrap();
        let stem = ordner.join("stem.wav");
        schreibe_wav(&stem, &roh.pcm, rate).unwrap();
        (ordner, auftrag, roh, stem, stufe)
    }

    /// Der Pegel ist vor und nach dem Einfrieren derselbe: Der Stem trägt Pegel und Panorama
    /// schon; auf der eingefrorenen Spur wirkt die Stufe nicht noch einmal. Ohne das Feld klänge
    /// der Stem mit doppeltem Pegel und doppeltem Panorama (Kontrolle, im selben Test) — mit
    /// Panorama ungleich Mitte (0,5), wo ein zweites Panorama den Pegel eines Kanals um mehr als 3
    /// dB verschiebt. Verglichen wird abseits der 5-ms-Hüllen der Clipkanten: Der Stem hat seine
    /// Kanten schon, die Hülle des Stems käme noch einmal dazu.
    #[test]
    fn eine_eingefrorene_spur_klingt_im_bounce_nur_ueber_ihren_stem() {
        let (_ordner, auftrag, roh, stem, stufe) = einfrier_aufbau("eingefroren-bounce");
        // Frame 24 000: linker Kanal bei `mitte`, rechter bei `mitte + 1`.
        let mitte = 48_000usize;
        // Kontrolle zuerst: Ohne das Feld wirkt die Stufe ein zweites Mal — der rechte Kanal fällt
        // von 0,1157 auf 0,0536.
        let doppelt = rendere(&Auftrag {
            clips: vec![stem_clip(stem.clone())],
            ..auftrag.clone()
        })
        .unwrap();
        assert!(
            (doppelt.pcm[mitte + 1] - roh.pcm[mitte + 1]).abs() > 0.05,
            "das Maß muss die doppelte Stufe sehen: {} gegen {}",
            doppelt.pcm[mitte + 1],
            roh.pcm[mitte + 1]
        );
        // Eingefroren: neutral, und der Stem klingt wie das Original mit seiner Stufe.
        let eingefroren = Auftrag {
            clips: vec![stem_clip(stem)],
            spuren: vec![Spur {
                eingefroren: true,
                ..stufe
            }],
            ..auftrag
        };
        let ist = rendere(&eingefroren).unwrap();
        assert_eq!(ist.pcm.len(), roh.pcm.len());
        let schlimmster = (2 * 480..roh.pcm.len() - 2 * 480)
            .map(|i| (ist.pcm[i] - roh.pcm[i]).abs())
            .fold(0.0f32, f32::max);
        assert!(
            schlimmster < 1e-6,
            "eingefroren klingt anders als vorher: größte Abweichung {schlimmster:.2e}"
        );
        // Und es klingt etwas (ein Vergleich zweier Nullpuffer bestünde auch).
        assert!(roh.pcm[mitte + 1] > 0.1, "{}", roh.pcm[mitte + 1]);
    }

    /// Eine Spur mit Pegel (−6 dB), Panorama (0,5, ungleich Mitte) und einer Pegelfahrt 1 → 0,25 → 1 über die
    /// Fläche. Das Soll ist unabhängig: der Bounce der Spur (`roh`, das, was der Stem-Export schreibt) ist am
    /// tiefsten Punkt der Fahrt um genau 12,04 dB leiser als derselbe Bounce ohne Fahrt (Faktor 0,25, von Hand), und der
    /// Stem wird als Datei geschrieben.
    ///
    /// * Eingefroren (`Spur::eingefroren`, die Nutzlast trägt die Fahrt weiter, denn die Bahn steht im
    ///   Dokument): der Stem klingt allein — Stufe neutral, Fahrt aus.
    #[test]
    fn einfrieren_backt_die_fahrt_genau_einmal_ein() {
        let ordner = tempordner("fahrt-frost");
        let rate = 48_000u32;
        let quelle = schreib_ton(&ordner, "quelle.wav", 0.25, 48_000, rate);
        let fahrt = Pegelbahn::neu([
            BahnPunkt {
                takt: 0.0,
                wert: 1.0,
                kurve: crate::projekt::automation::Kurve::Linear,
            },
            BahnPunkt {
                takt: 0.25,
                wert: 0.25,
                kurve: crate::projekt::automation::Kurve::Linear,
            },
            BahnPunkt {
                takt: 0.5,
                wert: 1.0,
                kurve: crate::projekt::automation::Kurve::Linear,
            },
        ])
        .expect("eine Fahrt");
        let stufe = Spur {
            db: -6.0,
            pan: 0.5,
            pegelbahn: fahrt,
            ..Spur::default()
        };
        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: rate,
            clips: vec![stem_clip(quelle)],
            spuren: vec![stufe],
            master_db: 0.0,
        };
        let roh = rendere(&auftrag).unwrap();
        // Das unabhängige Soll: derselbe Bounce ohne Fahrt, am tiefsten Punkt (Takt 0,25 = Frame 24 000) um 0,25.
        let ohne = rendere(&Auftrag {
            spuren: vec![Spur {
                pegelbahn: Pegelbahn::default(),
                ..stufe
            }],
            ..auftrag.clone()
        })
        .unwrap();
        let mitte = 48_000usize;
        let verhaeltnis = roh.pcm[mitte + 1] / ohne.pcm[mitte + 1];
        assert!(
            (verhaeltnis - 0.25).abs() < 1e-4,
            "die Fahrt kommt im Stem an: Faktor {verhaeltnis} am tiefsten Punkt, erwartet 0,25"
        );
        let stem = ordner.join("stem.wav");
        schreibe_wav(&stem, &roh.pcm, rate).unwrap();

        // Eingefroren: der Stem klingt allein, die Fahrt (noch in der Nutzlast) wirkt nicht noch einmal.
        let eingefroren = Auftrag {
            clips: vec![stem_clip(stem.clone())],
            spuren: vec![Spur {
                eingefroren: true,
                ..stufe
            }],
            ..auftrag.clone()
        };
        let ist = rendere(&eingefroren).unwrap();
        assert_eq!(ist.pcm.len(), roh.pcm.len());
        let schlimmster = (2 * 480..roh.pcm.len() - 2 * 480)
            .map(|i| (ist.pcm[i] - roh.pcm[i]).abs())
            .fold(0.0f32, f32::max);
        eprintln!(
            "Freeze: eingefroren gegen den Bounce vorher, größte Abweichung {schlimmster:.2e}; \
             Faktor der Fahrt im Stem {verhaeltnis:.5}"
        );
        assert!(
            schlimmster < 1e-6,
            "eingefroren klingt anders als vorher: größte Abweichung {schlimmster:.2e}"
        );

        // Kontrolle: ohne `eingefroren` wirken Pegel, Panorama und Fahrt ein zweites Mal.
        let doppelt = rendere(&Auftrag {
            clips: vec![stem_clip(stem)],
            ..auftrag
        })
        .unwrap();
        assert!(
            (doppelt.pcm[mitte + 1] - roh.pcm[mitte + 1]).abs() > 0.5 * roh.pcm[mitte + 1].abs(),
            "das Maß muss die doppelte Fahrt sehen: {} gegen {}",
            doppelt.pcm[mitte + 1],
            roh.pcm[mitte + 1]
        );
    }

    /// Auftauen stellt Quellen und Automation her: Eine Spur mit gezeichneter Pegelbahn wird eingefroren und
    /// aufgetaut. Einfrieren rührt die Bahn nicht an.
    #[test]
    fn auftauen_stellt_quellen_und_fahrt_wieder_her() {
        use crate::projekt::{AutomationLane, AutomationMode, AutomationPoint};
        let (mut vorher, spur) = projekt_mit_audiospur();
        vorher.automation.push(AutomationLane {
            id: crate::projekt::ObjectId("probe:spur:auto:spurPegel".into()),
            target_id: spur.clone(),
            effect_id: None,
            rhythmus: None,
            parameter: "spurPegel".into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: [
                (0, 1.0, "linear"),
                (3840, 0.25, "gehalten"),
                (7680, 1.0, "linear"),
            ]
            .iter()
            .enumerate()
            .map(|(i, (ticks, wert, kurve))| AutomationPoint {
                id: crate::projekt::ObjectId(format!("p{i}")),
                at: crate::projekt::MusicalTime::ticks(*ticks),
                value: *wert,
                curve: (*kurve).to_string(),
            })
            .collect(),
        });
        vorher.validate().expect("das Projekt mit Bahn ist gültig");
        let fahrt_vorher = Pegelbahn::aus_lane(&vorher.automation[0]).expect("eine Fahrt");

        let mut projekt = vorher.clone();
        einfrieren(
            &mut projekt,
            &spur,
            Path::new("C:/musik/schnitte/drums-spur1.wav"),
            4.0,
        )
        .expect("einfrieren");
        assert!(ist_eingefroren(&projekt, &spur));
        assert_eq!(
            projekt.automation, vorher.automation,
            "Einfrieren lässt die Bahn im Dokument stehen"
        );
        projekt.validate().expect("eingefroren mit Bahn ist gültig");

        auftauen(&mut projekt, &spur).expect("auftauen");
        assert_eq!(
            projekt, vorher,
            "Auftauen muss Feld für Feld zurückführen — samt Bahn"
        );
        assert_eq!(
            Pegelbahn::aus_lane(&projekt.automation[0]),
            Some(fahrt_vorher),
            "aus der Bahn entsteht dieselbe Fahrt wie vorher"
        );
    }

    /// Mute und Solo gelten weiter, der Faderfuss nicht: Wer eine eingefrorene Spur stummschaltet,
    /// meint sie; der Pegel steckt aber im Stem, und ein Fader am Fuss (−60 dB) darf sie nicht zum
    /// Schweigen bringen. Kontrolle: Ohne `eingefroren` schweigt derselbe Fader.
    #[test]
    fn mute_und_solo_gelten_auf_einer_eingefrorenen_spur_der_faderfuss_nicht() {
        let (_ordner, auftrag, roh, stem, stufe) = einfrier_aufbau("eingefroren-mute");
        let mit = |spuren: Vec<Spur>| Auftrag {
            clips: vec![stem_clip(stem.clone())],
            spuren,
            ..auftrag.clone()
        };
        let gefroren = Spur {
            eingefroren: true,
            ..stufe
        };
        // Mute gilt.
        assert!(matches!(
            rendere(&mit(vec![Spur {
                stumm: true,
                ..gefroren
            }])),
            Err(SchnittFehler::AllesStumm)
        ));
        // Der Faderfuss gilt nicht: Die Spur klingt, und neutral.
        let am_fuss = rendere(&mit(vec![Spur {
            db: -60.0,
            ..gefroren
        }]))
        .expect("eine eingefrorene Spur am Faderfuss klingt");
        let mitte = 48_000usize;
        assert!((am_fuss.pcm[mitte + 1] - roh.pcm[mitte + 1]).abs() < 1e-6);
        // Kontrolle: Dieselbe Spur ohne `eingefroren` schweigt am Fuss.
        assert!(matches!(
            rendere(&mit(vec![Spur { db: -60.0, ..stufe }])),
            Err(SchnittFehler::AllesStumm)
        ));
        // Solo gilt: Steht auf einer zweiten Spur ein Solo, schweigt die eingefrorene.
        let solo = Spur {
            solo: true,
            ..Spur::default()
        };
        let mut auftrag2 = mit(vec![gefroren, solo]);
        assert!(matches!(rendere(&auftrag2), Err(SchnittFehler::AllesStumm)));
        // … und mit einem Clip auf der Solo-Spur klingt nur dieser.
        auftrag2.clips.push(Clip {
            spur: 1,
            ..auftrag2.clips[0].clone()
        });
        let g = rendere(&auftrag2).expect("die Solo-Spur klingt");
        assert!(g.spitze > 0.0);
    }

    /// Eine eingefrorene Spur hat keine Kette: Ihr Stem trägt sie schon. Eine harte Kette
    /// (Bass ganz weg) lässt die Spur mit `eingefroren` unberührt; ohne das Feld nimmt sie den
    /// Gleichanteil der Quelle weg (Kontrolle).
    #[test]
    fn eine_eingefrorene_spur_hat_keine_kette() {
        let (_ordner, auftrag, roh, stem, _stufe) = einfrier_aufbau("eingefroren-kette");
        let hart = crate::schnitt_kette::Kette {
            baender: [0.0, 0.5, 0.5],
            ..crate::schnitt_kette::Kette::default()
        };
        let neutral = Spur::default();
        let mit = |eingefroren: bool| {
            rendere(&Auftrag {
                clips: vec![stem_clip(stem.clone())],
                spuren: vec![Spur {
                    kette: hart,
                    eingefroren,
                    ..neutral
                }],
                ..auftrag.clone()
            })
            .unwrap()
        };
        let mitte = 48_000usize;
        // Die Mitte nach dem Einschwingen (0,5 s): ohne `eingefroren` ist der Bass weg.
        let ohne = mit(false);
        assert!(
            ohne.pcm[mitte + 1].abs() < 0.2 * roh.pcm[mitte + 1].abs(),
            "die Kette wirkt: {} gegen {}",
            ohne.pcm[mitte + 1],
            roh.pcm[mitte + 1]
        );
        // Eingefroren: Die Kette fehlt — Sample für Sample der Bounce derselben Spur ohne Kette.
        let gefroren = mit(true);
        let ohne_kette = rendere(&Auftrag {
            clips: vec![stem_clip(stem.clone())],
            spuren: vec![Spur {
                eingefroren: true,
                ..neutral
            }],
            ..auftrag
        })
        .unwrap();
        for i in 0..gefroren.pcm.len() {
            assert_eq!(
                gefroren.pcm[i].to_bits(),
                ohne_kette.pcm[i].to_bits(),
                "Sample {i}: die Kette wirkt auf einer eingefrorenen Spur"
            );
        }
    }

    /// Ohne das Feld ändert sich kein Bit.
    #[test]
    fn ohne_das_feld_aendert_sich_kein_bit() {
        let s = Spur {
            db: -4.5,
            pan: -0.3,
            ..Spur::default()
        };
        assert!(!s.eingefroren);
        let (gl, gr) = pan_gains(-0.3);
        assert_eq!(
            spurstufe(&s),
            (db_zu_linear_bounce(-4.5), gl, gr),
            "die Stufe einer Spur ohne das Feld kommt aus Pegel und Panorama"
        );
        assert_eq!(
            spurstufe(&Spur {
                eingefroren: true,
                ..s
            }),
            (1.0, 1.0, 1.0)
        );
        assert!(spur_klingt(&s, false));
        assert!(!spur_klingt(&Spur { db: -60.0, ..s }, false));
        assert!(spur_klingt(
            &Spur {
                db: -60.0,
                eingefroren: true,
                ..s
            },
            false
        ));
    }

    #[test]
    fn bounce_mit_cachetreffern_bleibt_bitgleich_zu_einzelquellen() {
        let ordner = tempordner("cache-bounce");
        let rate = 48_000;
        // Verschiedene Pfade mit gleichen Samples erzwingen als Referenz
        // acht echte Cachefehltreffer. Der andere Bounce teilt eine Quelle.
        let pfade: Vec<_> = (0..8)
            .map(|i| {
                schreib_klicks(
                    &ordner,
                    &format!("quelle-{i}.wav"),
                    0.01,
                    0.003,
                    4_800,
                    rate,
                )
            })
            .collect();
        let bau = |geteilt: bool| Auftrag {
            tempo: 120.0,
            abtastrate: rate,
            master_db: -3.0,
            spuren: vec![],
            clips: (0..8)
                .map(|i| Clip {
                    pfad: pfade[if geteilt { 0 } else { i }].clone(),
                    start_takt: i as f64 / 32.0,
                    laenge_takte: 1.0 / 32.0,
                    quelle_start_s: 0.005,
                    gain: 0.6,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.03,

                    lokaler_warp: None,
                })
                .collect(),
        };
        let referenz = rendere(&bau(false)).unwrap();
        let geteilt = rendere(&bau(true)).unwrap();
        assert_eq!(geteilt.frames, referenz.frames);
        assert_eq!(geteilt.spitze.to_bits(), referenz.spitze.to_bits());
        assert_eq!(geteilt.pcm.len(), referenz.pcm.len());
        assert!(
            referenz.spitze > 0.1,
            "die Referenz darf nicht nur Stille sein"
        );
        for (i, (a, b)) in geteilt.pcm.iter().zip(&referenz.pcm).enumerate() {
            assert_eq!(a.to_bits(), b.to_bits(), "abweichendes Sample {i}");
        }
    }

    /// Der Tempo-Angleich erreicht den Bounce.
    ///
    /// Eine Quelle mit 128 bpm (Klicks alle 0,234375 s = Achtel) liegt auf einer Fläche
    /// mit 124 bpm. Ohne Angleich behalten die Klicks ihren Quellabstand.
    #[test]
    fn der_tempo_angleich_erreicht_den_bounce() {
        let ordner = tempordner("warp");
        let rate = 48_000u32;
        let achtel_128 = 60.0 / 128.0 / 2.0; // 0,234375 s
        let achtel_124 = 60.0 / 124.0 / 2.0; // 0,241935 s
        let quelle = schreib_klicks(
            &ordner,
            "klick128.wav",
            achtel_128,
            0.05,
            rate as usize * 4,
            rate,
        );

        // Zwei Takte bei 124 bpm sind 3,871 s — die Quelle reicht dafür
        // gedehnt (4 s * 1,032) wie ungedehnt.
        let bau = |dehnung: f64| Auftrag {
            tempo: 124.0,
            abtastrate: rate,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![Clip {
                pfad: quelle.clone(),
                start_takt: 0.0,
                laenge_takte: 2.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung,

                lokaler_warp: None,
            }],
        };

        let ohne = rendere(&bau(1.0)).unwrap();
        let mit = rendere(&bau(128.0 / 124.0)).unwrap();
        // Die Länge der Fläche bleibt gleich — gedehnt wird die Quelle,
        // nicht der Clip.
        assert_eq!(
            ohne.frames, mit.frames,
            "die Fläche darf nicht länger werden"
        );

        let z_ohne = klickzeiten(&ohne.pcm, rate, 0.5);
        let z_mit = klickzeiten(&mit.pcm, rate, 0.35);
        assert!(
            z_ohne.len() >= 10,
            "ohne Angleich nur {} Klicks",
            z_ohne.len()
        );
        assert!(z_mit.len() >= 10, "mit Angleich nur {} Klicks", z_mit.len());

        let n = z_ohne.len().min(z_mit.len());
        let mess = |z: &Vec<f64>| (z[n - 2] - z[1]) / (n - 3) as f64;
        let a_ohne = mess(&z_ohne);
        let a_mit = mess(&z_mit);
        assert!(
            (a_ohne - achtel_128).abs() < 0.002,
            "ohne Angleich {a_ohne} s statt {achtel_128} s (128 bpm)"
        );
        assert!(
            (a_mit - achtel_124).abs() < 0.002,
            "mit Angleich {a_mit} s statt {achtel_124} s (124 bpm)"
        );
        // Und die Kontrolle, dass überhaupt etwas passiert ist: die beiden
        // Abstände unterscheiden sich um mehr als die Messtoleranz.
        assert!(a_mit > a_ohne + 0.004, "{a_mit} gegen {a_ohne}");

        // Eine Dehnung jenseits von ±8 % wird nicht gedehnt — dieselbe
        // Regel wie in der Oberfläche, hier am Ergebnis gemessen.
        let zu_weit = rendere(&bau(150.0 / 124.0)).unwrap();
        let a_weit = mess(&klickzeiten(&zu_weit.pcm, rate, 0.5));
        assert!(
            (a_weit - achtel_128).abs() < 0.002,
            "zu weit muss unverändert bleiben: {a_weit} s"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    #[test]
    fn ein_takt_bei_120_bpm_sind_zwei_sekunden() {
        // 120 bpm sind zwei Schläge je Sekunde; vier Schläge je Takt sind
        // also zwei Sekunden, bei 48 kHz 96000 Samples.
        assert_eq!(samples_je_takt(120.0, 48_000), Some(96_000.0));
        assert_eq!(samples_je_takt(240.0, 48_000), Some(48_000.0));
        assert_eq!(samples_je_takt(60.0, 44_100), Some(176_400.0));
    }

    #[test]
    fn unbrauchbares_tempo_gibt_kein_ergebnis() {
        assert_eq!(samples_je_takt(0.0, 48_000), None);
        assert_eq!(samples_je_takt(-120.0, 48_000), None);
        assert_eq!(samples_je_takt(f64::NAN, 48_000), None);
        assert_eq!(samples_je_takt(120.0, 0), None);
    }

    #[test]
    fn eine_leere_flaeche_wird_abgelehnt() {
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![],
        };
        assert!(matches!(rendere(&a), Err(SchnittFehler::Leer)));
    }

    #[test]
    fn ein_clip_landet_an_seiner_stelle_und_hat_die_richtige_laenge() {
        let ordner = tempordner("stelle");
        // Zwei Sekunden bei 48 kHz.
        let quelle = schreib_ton(&ordner, "ton.wav", 0.5, 96_000, 48_000);
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![Clip {
                pfad: quelle,
                start_takt: 1.0,
                laenge_takte: 1.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        };
        let g = rendere(&a).unwrap();
        // Ein Takt Vorlauf plus ein Takt Clip: zwei Takte = 192000 Frames.
        assert_eq!(g.frames, 192_000);
        // Vor dem Clip ist Stille.
        assert_eq!(g.pcm[0], 0.0);
        assert_eq!(g.pcm[95_998], 0.0);
        // In der Mitte des Clips steht der Wert der Quelle.
        let mitte = (96_000 + 48_000) * 2;
        assert!(
            (g.pcm[mitte] - 0.5).abs() < 1e-6,
            "in der Mitte steht {}",
            g.pcm[mitte]
        );
    }

    // Ohne Hülle stünde am ersten Sample des Clips sofort der volle Wert - und genau
    // das ist der Sprung, der knackt.
    #[test]
    fn die_kanten_eines_clips_sind_ausgeblendet() {
        let ordner = tempordner("huelle");
        let quelle = schreib_ton(&ordner, "ton.wav", 1.0, 96_000, 48_000);
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![Clip {
                pfad: quelle,
                start_takt: 0.0,
                laenge_takte: 1.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        };
        let g = rendere(&a).unwrap();
        // Das allererste Sample ist stumm, nicht voll.
        assert_eq!(g.pcm[0], 0.0, "der Einsatz springt");
        // Nach der Hülle (5 ms = 240 Frames bei 48 kHz) steht der volle Wert.
        let nach = 300 * 2;
        assert!(
            (g.pcm[nach] - 1.0).abs() < 1e-6,
            "nach der Hülle: {}",
            g.pcm[nach]
        );
        // Und am Ende geht es wieder herunter.
        let letztes = (g.frames - 1) * 2;
        assert!(
            g.pcm[letztes].abs() < 0.05,
            "das Ende springt: {}",
            g.pcm[letztes]
        );
    }

    // Ein sehr kurzer Clip darf nicht doppelt ausgeblendet werden.
    #[test]
    fn ein_kurzer_clip_bleibt_hoerbar() {
        let ordner = tempordner("kurz");
        let quelle = schreib_ton(&ordner, "ton.wav", 1.0, 96_000, 48_000);
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            // Ein Sechzehntel bei 120 bpm: 6000 Frames - immer noch mehr
            // als zwei Huellen, aber der Rechenweg muss stimmen.
            clips: vec![Clip {
                pfad: quelle,
                start_takt: 0.0,
                laenge_takte: 1.0 / 16.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        };
        let g = rendere(&a).unwrap();
        let mitte = (g.frames / 2) * 2;
        assert!(
            (g.pcm[mitte] - 1.0).abs() < 1e-6,
            "die Mitte eines kurzen Clips ist {} statt 1",
            g.pcm[mitte]
        );
    }

    // Zwei deckungsgleiche Clips derselben Spur blenden ineinander, statt sich zu
    // addieren.
    #[test]
    fn zwei_clips_auf_derselben_stelle_addieren_sich() {
        let ordner = tempordner("summe");
        let a1 = schreib_ton(&ordner, "a.wav", 0.4, 96_000, 48_000);
        let a2 = schreib_ton(&ordner, "b.wav", 0.3, 96_000, 48_000);
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![
                Clip {
                    pfad: a1,
                    start_takt: 0.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
                Clip {
                    pfad: a2,
                    start_takt: 0.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 1,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
            ],
        };
        let g = rendere(&a).unwrap();
        let mitte = (g.frames / 2) * 2;
        assert!(
            (g.pcm[mitte] - 0.7).abs() < 1e-5,
            "die Summe ist {} statt 0,7",
            g.pcm[mitte]
        );
    }

    // Uebersteuerung wird gemeldet, nicht stillschweigend normalisiert — und die
    // Renderstufe begrenzt nicht: Der Ueberpegel steht im Puffer, bis ein
    // Ganzzahlformat ihn am Formatpfad begrenzt.
    #[test]
    fn eine_uebersteuerung_wird_gemeldet_und_nicht_in_der_renderstufe_begrenzt() {
        let ordner = tempordner("spitze");
        let a1 = schreib_ton(&ordner, "a.wav", 0.8, 96_000, 48_000);
        let a2 = schreib_ton(&ordner, "b.wav", 0.8, 96_000, 48_000);
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![
                Clip {
                    pfad: a1,
                    start_takt: 0.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
                Clip {
                    pfad: a2,
                    start_takt: 0.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 1,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
            ],
        };
        let g = rendere(&a).unwrap();
        assert!(g.spitze > 1.5, "die Spitze war {}", g.spitze);
        let mitte = (g.frames / 2) * 2;
        // 0,8 + 0,8: Der Puffer trägt die Summe, nicht ihre Klemme.
        assert!(
            (g.pcm[mitte] - 1.6).abs() < 1e-5,
            "die Renderstufe hat die Summe angefasst: {}",
            g.pcm[mitte]
        );
        // Begrenzt wird am Formatpfad, und er sagt, wie oft. Die genaue Zählung steht
        // in `audio/referenz/export.rs`, an einer Quelle, deren Überschreitungen sich von
        // Hand zählen lassen.
        let mut sechzehn = g.pcm.clone();
        let begrenzt = begrenze_auf_format(&mut sechzehn, Bitformat::Int16);
        assert!(begrenzt > 0, "der Formatpfad hat nichts begrenzt");
        assert!(
            sechzehn.iter().all(|&x| (-1.0..1.0).contains(&x)),
            "nach dem Formatpfad liegt ein Wert ausserhalb des Bereichs"
        );
        // Float32 hat nichts zu begrenzen: kein Frame, kein Bit.
        let mut unberuehrt = g.pcm.clone();
        assert_eq!(begrenze_auf_format(&mut unberuehrt, Bitformat::Float32), 0);
        assert_eq!(unberuehrt, g.pcm);
    }

    #[test]
    fn der_pegel_wirkt() {
        let ordner = tempordner("gain");
        let quelle = schreib_ton(&ordner, "ton.wav", 1.0, 96_000, 48_000);
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![Clip {
                pfad: quelle,
                start_takt: 0.0,
                laenge_takte: 1.0,
                quelle_start_s: 0.0,
                gain: 0.25,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        };
        let g = rendere(&a).unwrap();
        let mitte = (g.frames / 2) * 2;
        assert!(
            (g.pcm[mitte] - 0.25).abs() < 1e-6,
            "Pegel: {}",
            g.pcm[mitte]
        );
    }

    // Eine Quelle mit anderer Abtastrate muss trotzdem richtig lang sein.
    #[test]
    fn eine_quelle_mit_anderer_rate_wird_umgerechnet() {
        let ordner = tempordner("rate");
        // Eine Sekunde bei 44,1 kHz.
        let quelle = schreib_ton(&ordner, "ton.wav", 0.5, 44_100, 44_100);
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![Clip {
                pfad: quelle,
                // Ein halber Takt bei 120 bpm ist genau eine Sekunde.
                start_takt: 0.0,
                laenge_takte: 0.5,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        };
        let g = rendere(&a).unwrap();
        assert_eq!(g.frames, 48_000, "eine Sekunde bei 48 kHz");
        let mitte = 24_000 * 2;
        assert!(
            (g.pcm[mitte] - 0.5).abs() < 1e-5,
            "umgerechnet steht {} da",
            g.pcm[mitte]
        );
    }

    #[test]
    fn ein_versatz_in_der_quelle_wird_beachtet() {
        let ordner = tempordner("versatz");
        // Erste Sekunde still, zweite laut - so laesst sich pruefen, dass
        // wirklich ab Sekunde 1 gelesen wird.
        let pfad = ordner.join("zwei.wav");
        let mut pcm = vec![0.0f32; 48_000 * 2];
        pcm.extend(std::iter::repeat_n(0.6f32, 48_000 * 2));
        schreibe_wav(&pfad, &pcm, 48_000).unwrap();

        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![Clip {
                pfad,
                start_takt: 0.0,
                laenge_takte: 0.5,
                quelle_start_s: 1.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        };
        let g = rendere(&a).unwrap();
        let mitte = 24_000 * 2;
        assert!(
            (g.pcm[mitte] - 0.6).abs() < 1e-5,
            "ab Sekunde 1 steht {} da",
            g.pcm[mitte]
        );
    }

    #[test]
    fn ein_tempo_von_zwei_sprengt_die_grenze_nicht_den_speicher() {
        let ordner = tempordner("lang");
        let quelle = schreib_ton(&ordner, "ton.wav", 0.5, 4_800, 48_000);
        let a = Auftrag {
            tempo: 2.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![Clip {
                pfad: quelle,
                start_takt: 0.0,
                // 512 Takte bei Tempo 2: ein Takt sind 120 s, also 17 Stunden.
                laenge_takte: 512.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        };
        assert!(matches!(rendere(&a), Err(SchnittFehler::ZuLang { .. })));
    }

    #[test]
    fn eine_fehlende_quelle_nennt_ihren_pfad() {
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![Clip {
                pfad: PathBuf::from("C:/gibt-es-nicht/nirgends.wav"),
                start_takt: 0.0,
                laenge_takte: 1.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        };
        match rendere(&a) {
            Err(SchnittFehler::Quelle { pfad, .. }) => {
                assert!(pfad.to_string_lossy().contains("nirgends"));
            }
            andere => panic!("erwartet wurde ein Quellfehler, kam: {andere:?}"),
        }
    }

    #[test]
    fn dateinamen_koennen_nicht_aus_dem_ordner_fuehren() {
        assert_eq!(sicherer_name("../../windows/system32"), "windows_system32");
        assert_eq!(sicherer_name("mein set"), "mein_set");
        assert_eq!(sicherer_name("C:/pfad"), "C__pfad");
        assert_eq!(sicherer_name(""), "schnitt");
        assert_eq!(sicherer_name("___"), "schnitt");
        assert_eq!(sicherer_name("gut-1_2"), "gut-1_2");
    }

    // Kein Export ueberschreibt eine Aufnahme. Der Ordner `aufnahmen` wird beim
    // Bounce nicht angefasst - und das wird nicht behauptet, sondern gezaehlt.
    #[test]
    fn ein_bounce_fasst_den_aufnahmeordner_nicht_an() {
        let basis = tempordner("auflage");
        let aufnahmen = basis.join("aufnahmen");
        std::fs::create_dir_all(&aufnahmen).unwrap();
        std::fs::write(aufnahmen.join("mein-set.wav"), b"unberuehrt").unwrap();
        let vorher: Vec<_> = std::fs::read_dir(&aufnahmen)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();

        let quelle = schreib_ton(&basis, "ton.wav", 0.5, 48_000, 48_000);
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![Clip {
                pfad: quelle,
                start_takt: 0.0,
                laenge_takte: 0.5,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        };
        // Der Export schreibt nach `ordner()`, und der haengt an
        // HADES_DATEN. Hier wird bewusst nicht umgestellt - stattdessen
        // wird direkt geschrieben, damit der Test keine Umgebungsvariable
        // anfassen muss (die teilen sich alle Tests eines Prozesses).
        let g = rendere(&a).unwrap();
        let ziel = basis.join("schnitte");
        std::fs::create_dir_all(&ziel).unwrap();
        schreibe_wav(&ziel.join("test.wav"), &g.pcm, 48_000).unwrap();

        let nachher: Vec<_> = std::fs::read_dir(&aufnahmen)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(vorher, nachher, "im Aufnahmeordner hat sich etwas geändert");
        assert_eq!(
            std::fs::read(aufnahmen.join("mein-set.wav")).unwrap(),
            b"unberuehrt",
            "der Inhalt einer Aufnahme wurde verändert"
        );
    }

    #[test]
    fn der_zielordner_liegt_unter_daten() {
        let o = ordner();
        assert!(
            o.ends_with("schnitte"),
            "der Zielordner ist {}",
            o.display()
        );
    }

    // ── Stumm und Solo

    /// Zwei Clips auf zwei Spuren, mit unterscheidbaren Amplituden.
    ///
    /// Clip 0 liegt auf Takt 0 (Spur 0) mit 0,5, Clip 1 auf Takt 2
    /// (Spur 1) mit 0,25. Bei 120 bpm ist ein Takt zwei Sekunden — die
    /// Fläche ist also sechs Sekunden lang, und zwischen den Clips liegt
    /// eine Lücke, an der sich nichts überlagert.
    fn zwei_spuren(ordner: &Path, spuren: Vec<Spur>) -> Auftrag {
        let a = schreib_ton(ordner, "a.wav", 0.5, 96_000, 48_000);
        let b = schreib_ton(ordner, "b.wav", 0.25, 96_000, 48_000);
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren,
            clips: vec![
                Clip {
                    pfad: a,
                    start_takt: 0.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
                Clip {
                    pfad: b,
                    start_takt: 2.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 1,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
            ],
        }
    }

    /// Der höchste Betrag in einem Sekundenfenster eines Kanals.
    ///
    /// `kanal` ist 0 für links und 1 für rechts. Ohne diese Unterscheidung
    /// liesse sich das Panorama gar nicht messen: Ganz links steht rechts
    /// eine Null, und wer nur den linken Kanal ansieht, merkt davon nichts.
    fn spitze_kanal(g: &Gemischt, von_s: f64, bis_s: f64, kanal: usize) -> f32 {
        let von = (von_s * 48_000.0) as usize;
        let bis = ((bis_s * 48_000.0) as usize).min(g.frames);
        let mut max = 0.0f32;
        for n in von..bis {
            let a = g.pcm[n * 2 + kanal].abs();
            if a > max {
                max = a;
            }
        }
        max
    }

    /// Der höchste Betrag im linken Kanal — die kurze Form für alles,
    /// was mit dem Panorama nichts zu tun hat.
    fn spitze_zwischen(g: &Gemischt, von_s: f64, bis_s: f64) -> f32 {
        spitze_kanal(g, von_s, bis_s, 0)
    }

    // Ein Auftrag ohne Spurstufe (`spuren: vec![]`) trägt die Amplitude der Quelle,
    // unverändert, in beiden Kanälen.
    #[test]
    fn ein_auftrag_ohne_spuren_klingt_wie_bisher() {
        let ordner = tempordner("altfall");
        let ohne = rendere(&zwei_spuren(&ordner, vec![])).unwrap();
        assert_eq!(ohne.frames, 288_000, "sechs Sekunden bei 48 kHz");
        // Beide Kanäle tragen die volle Amplitude der Quelle — kein
        // Panorama, kein Pegel, keine Dämpfung.
        for kanal in 0..2 {
            let links = spitze_kanal(&ohne, 0.5, 1.5, kanal);
            assert!(
                (links - 0.5).abs() < 1e-6,
                "Kanal {kanal} des ersten Clips steht bei {links} statt 0,5"
            );
            let rechts = spitze_kanal(&ohne, 4.2, 5.8, kanal);
            assert!(
                (rechts - 0.25).abs() < 1e-6,
                "Kanal {kanal} des zweiten Clips steht bei {rechts} statt 0,25"
            );
        }

        // Mit einer unberührten Spurliste dieselbe Zahl: Die Mitte dämpft nicht.
        let mit = rendere(&zwei_spuren(&ordner, vec![Spur::default(); 2])).unwrap();
        let gemessen = spitze_zwischen(&mit, 0.5, 1.5);
        assert!(
            (gemessen - 0.5 * MITTE).abs() < 1e-6 && (gemessen - 0.5).abs() < 1e-6,
            "die neutrale Spur steht bei {gemessen} statt 0,5"
        );
        // Kontrolle: Die Spurstufe wirkt überhaupt. Dieselbe Fläche mit der ersten Spur
        // auf −6 dB misst die Hälfte — sonst bestünde der Vergleich oben auch, wenn die Liste
        // gar nicht gelesen würde.
        let gezogen = rendere(&zwei_spuren(
            &ordner,
            vec![
                Spur {
                    db: -6.0,
                    ..Spur::default()
                },
                Spur::default(),
            ],
        ))
        .unwrap();
        let leiser = spitze_zwischen(&gezogen, 0.5, 1.5);
        assert!(
            (leiser - 0.5 * 10f32.powf(-6.0 / 20.0)).abs() < 1e-5,
            "die Spur auf -6 dB steht bei {leiser}"
        );
        assert!(
            (gemessen - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() > 0.1,
            "die Mitte daempft um 3 dB"
        );
    }

    #[test]
    fn eine_stumme_spur_klingt_nicht() {
        let ordner = tempordner("stumm");
        let stumme = vec![
            Spur::default(),
            Spur {
                stumm: true,
                solo: false,
                db: 0.0,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
        ];
        let g = rendere(&zwei_spuren(&ordner, stumme)).unwrap();
        // Spur 0 klingt weiter — mit dem Panoramafaktor der Mitte, weil dieser Auftrag
        // eine Spurliste mitbringt.
        assert!(
            (spitze_zwischen(&g, 0.5, 1.5) - 0.5 * MITTE).abs() < 1e-5,
            "Spur 0 steht bei {}",
            spitze_zwischen(&g, 0.5, 1.5)
        );
        // … und an der Stelle des zweiten Clips ist es exakt still.
        assert_eq!(
            spitze_zwischen(&g, 4.0, 6.0),
            0.0,
            "die stumme Spur klingt trotzdem"
        );

        // Kontrolle: Dieselbe Fläche ohne Mute muss dort Ton haben.
        let offen = rendere(&zwei_spuren(&ordner, vec![Spur::default(); 2])).unwrap();
        assert!(
            spitze_zwischen(&offen, 4.0, 6.0) > 0.1,
            "die Kontrolle findet keinen Ton: {}",
            spitze_zwischen(&offen, 4.0, 6.0)
        );
        assert!(offen.spitze > 0.0, "die Kontrolle meldet Spitze 0");
    }

    #[test]
    fn solo_laesst_nur_die_solo_spur_uebrig() {
        let ordner = tempordner("solo");
        let mit_solo = vec![
            Spur::default(),
            Spur {
                stumm: false,
                solo: true,
                db: 0.0,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
        ];
        let g = rendere(&zwei_spuren(&ordner, mit_solo)).unwrap();
        assert_eq!(
            spitze_zwischen(&g, 0.0, 2.0),
            0.0,
            "die Spur ohne Solo klingt trotzdem"
        );
        assert!(
            (spitze_zwischen(&g, 4.0, 6.0) - 0.25 * MITTE).abs() < 1e-5,
            "die Solo-Spur steht bei {}",
            spitze_zwischen(&g, 4.0, 6.0)
        );
    }

    // Mute schlaegt Solo.
    #[test]
    fn mute_schlaegt_solo() {
        let ordner = tempordner("mutesolo");
        let beides = vec![
            Spur {
                stumm: true,
                solo: true,
                db: 0.0,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
            Spur {
                stumm: false,
                solo: true,
                db: 0.0,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
        ];
        let g = rendere(&zwei_spuren(&ordner, beides)).unwrap();
        assert_eq!(
            spitze_zwischen(&g, 0.0, 2.0),
            0.0,
            "stumm UND solo hat geklungen"
        );
        assert!(spitze_zwischen(&g, 4.0, 6.0) > 0.1, "die andere ist weg");
    }

    // Die Falle, gegen die dieser Test steht: Wuerde die Laenge nur ueber die
    // HOERBAREN Clips bestimmt, verschoebe ein Solo-Klick die Dauer der Datei.
    #[test]
    fn eine_stumme_spur_aendert_die_dauer_nicht() {
        let ordner = tempordner("dauer");
        let offen = rendere(&zwei_spuren(&ordner, vec![])).unwrap();
        let stumm = rendere(&zwei_spuren(
            &ordner,
            vec![
                Spur::default(),
                Spur {
                    stumm: true,
                    solo: false,
                    db: 0.0,
                    pan: 0.0,
                    kette: Default::default(),
                    eingefroren: false,
                    pegelbahn: Default::default(),
                },
            ],
        ))
        .unwrap();
        assert_eq!(offen.frames, 288_000, "sechs Sekunden bei 48 kHz");
        assert_eq!(
            offen.frames, stumm.frames,
            "das Stummschalten hat die Datei verkürzt"
        );
    }

    // Uebersprungen wird vor `decode::lade` - und das laesst sich nur an
    // einer Datei zeigen, die es gar nicht gibt.
    #[test]
    fn eine_stumme_spur_mit_fehlender_datei_bricht_den_bounce_nicht() {
        let ordner = tempordner("fehlend");
        let gut = schreib_ton(&ordner, "gut.wav", 0.5, 96_000, 48_000);
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![
                Spur::default(),
                Spur {
                    stumm: true,
                    solo: false,
                    db: 0.0,
                    pan: 0.0,
                    kette: Default::default(),
                    eingefroren: false,
                    pegelbahn: Default::default(),
                },
            ],
            clips: vec![
                Clip {
                    pfad: gut,
                    start_takt: 0.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
                Clip {
                    pfad: PathBuf::from("C:/gibt-es-nicht/nirgends.wav"),
                    start_takt: 2.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 1,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
            ],
        };
        let g = rendere(&a).expect("die stumme Spur hat den Bounce gerissen");
        assert!(spitze_zwischen(&g, 0.5, 1.5) > 0.3);
        assert_eq!(g.frames, 288_000, "die fehlende Datei zählt für die Länge");
    }

    #[test]
    fn alles_stumm_meldet_sich() {
        let ordner = tempordner("allesstumm");
        let alle = vec![
            Spur {
                stumm: true,
                solo: false,
                db: 0.0,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
            Spur {
                stumm: true,
                solo: false,
                db: 0.0,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
        ];
        assert!(matches!(
            rendere(&zwei_spuren(&ordner, alle)),
            Err(SchnittFehler::AllesStumm)
        ));
        // Auch der zweite Weg dorthin: ein Solo auf einer Spur, auf der
        // kein Clip liegt.
        let leeres_solo = vec![
            Spur::default(),
            Spur::default(),
            Spur {
                stumm: false,
                solo: true,
                db: 0.0,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
        ];
        let f = rendere(&zwei_spuren(&ordner, leeres_solo));
        assert!(matches!(f, Err(SchnittFehler::AllesStumm)));
        assert_eq!(
            SchnittFehler::AllesStumm.to_string(),
            "alles stumm oder nichts im Solo"
        );
    }

    // Zwei Umsetzungen einer Regel muessen nachweislich dieselbe Regel sein - und
    // Wahrheitstafeln vergleicht man Zeile fuer Zeile.
    #[test]
    fn die_wahrheitstafel_der_hoerbarkeit() {
        // stumm | solo | fremdes Solo | hoerbar
        let faelle = [
            (false, false, false, true), // nichts solo, nichts stumm
            (false, false, true, false), // fremdes Solo schweigt sie
            (false, true, false, true),  // sie selbst steht solo
            (false, true, true, true),   // mehrere solo ist erlaubt
            (true, false, false, false), // stumm
            (true, false, true, false),  // stumm und fremdes Solo
            (true, true, false, false),  // Mute schlaegt Solo
            (true, true, true, false),   // dito
        ];
        for (stumm, solo, fremd, soll) in faelle {
            let spuren = [
                Spur {
                    stumm,
                    solo,
                    db: 0.0,
                    pan: 0.0,
                    kette: Default::default(),
                    eingefroren: false,
                    pegelbahn: Default::default(),
                },
                Spur {
                    stumm: false,
                    solo: fremd,
                    db: 0.0,
                    pan: 0.0,
                    kette: Default::default(),
                    eingefroren: false,
                    pegelbahn: Default::default(),
                },
            ];
            let irgendwo_solo = spuren.iter().any(|s| s.solo);
            assert_eq!(
                hoerbar(&spuren[0], irgendwo_solo),
                soll,
                "stumm={stumm} solo={solo} fremd={fremd}"
            );
        }
    }

    // Ein Index ueber die Liste hinaus ist kein Fehler und keine stumme
    // Spur - er bedeutet: fuer diesen Clip gibt es keine Spurstufe.
    #[test]
    fn ein_clip_jenseits_der_spurliste_klingt_unveraendert() {
        let ordner = tempordner("jenseits");
        let a = zwei_spuren(
            &ordner,
            vec![Spur {
                stumm: true,
                solo: false,
                db: 0.0,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            }],
        );
        let g = rendere(&a).unwrap();
        assert_eq!(spitze_zwischen(&g, 0.0, 2.0), 0.0, "Spur 0 ist stumm");
        assert!(
            (spitze_zwischen(&g, 4.0, 6.0) - 0.25).abs() < 1e-5,
            "der Clip ohne Spurstufe steht bei {}",
            spitze_zwischen(&g, 4.0, 6.0)
        );

        // Und er erbt auch keinen fremden Pegel.
        let mut b = zwei_spuren(
            &ordner,
            vec![Spur {
                stumm: false,
                solo: false,
                db: -12.04,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            }],
        );
        b.clips[0].gain = 1.0;
        let h = rendere(&b).unwrap();
        assert!(
            (spitze_zwischen(&h, 0.5, 1.5) - 0.125 * MITTE).abs() < 1e-3,
            "Spur 0 ist nicht gedaempft: {}",
            spitze_zwischen(&h, 0.5, 1.5)
        );
        // Und kein Panorama.
        assert!(
            (spitze_zwischen(&h, 4.0, 6.0) - 0.25).abs() < 1e-5,
            "der Clip ohne Spurstufe hat den Fader der Spur 0 geerbt: {}",
            spitze_zwischen(&h, 4.0, 6.0)
        );
    }

    // ── Der Spur-Fader

    // Die Umrechnung selbst, an ihren Kontrollwerten. Nicht 10^(db/20) nachgerechnet -
    // das waere derselbe Fehler zweimal -, sondern gegen feste Zahlen.
    #[test]
    fn dezibel_werden_zu_faktoren() {
        assert!((db_zu_linear_bounce(0.0) - 1.0).abs() < 1e-6);
        assert!((db_zu_linear_bounce(-6.02) - 0.5).abs() < 1e-3);
        assert!((db_zu_linear_bounce(-12.04) - 0.25).abs() < 1e-3);
        assert!((db_zu_linear_bounce(6.0) - 1.9953).abs() < 1e-3);
        // Ueber die obere Klemme hinaus bleibt es bei +6 dB.
        assert_eq!(db_zu_linear_bounce(99.0), db_zu_linear_bounce(DB_HOCH));
    }

    // −6,02 dB halbieren die Amplitude.
    #[test]
    fn der_spurpegel_wirkt() {
        let ordner = tempordner("fader");
        let leiser = vec![
            Spur {
                stumm: false,
                solo: false,
                db: -6.02,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
            Spur::default(),
        ];
        let g = rendere(&zwei_spuren(&ordner, leiser)).unwrap();
        // Quelle 0,5 mal 0,5 ist 0,25 - der Panoramafaktor der Mitte ist eins.
        let gemessen = spitze_zwischen(&g, 0.5, 1.5);
        assert!(
            (gemessen - 0.25 * MITTE).abs() < 1e-3,
            "die gedaempfte Spur steht bei {gemessen} statt {}",
            0.25 * MITTE
        );
        // Die andere Spur bleibt unberuehrt - der Fader gilt einer Spur.
        assert!(
            (spitze_zwischen(&g, 4.0, 6.0) - 0.25 * MITTE).abs() < 1e-5,
            "die zweite Spur hat sich mitgeaendert"
        );

        // Kontrolle: Dieselbe Flaeche bei 0 dB muss dort 0,5 zeigen.
        let offen = rendere(&zwei_spuren(&ordner, vec![Spur::default(); 2])).unwrap();
        assert!(
            (spitze_zwischen(&offen, 0.5, 1.5) - 0.5 * MITTE).abs() < 1e-5,
            "die Kontrolle findet bei 0 dB nur {}",
            spitze_zwischen(&offen, 0.5, 1.5)
        );
    }

    // Der Faderfuss schliesst. 10^(-60/20) waeren 0,001 - hoerbar bei einem lauten
    // Signal und erst recht in der Summe von sechzehn Spuren.
    #[test]
    fn der_faderfuss_ist_stille() {
        assert_eq!(db_zu_linear_bounce(DB_STILL), 0.0);
        assert_eq!(db_zu_linear_bounce(-200.0), 0.0);
        // Knapp darueber ist es nicht null - sonst waere die Grenze anders
        // gemeint als geschrieben.
        assert!(db_zu_linear_bounce(-59.9) > 0.0);

        let ordner = tempordner("faderfuss");
        let unten = vec![
            Spur {
                stumm: false,
                solo: false,
                db: DB_STILL,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
            Spur::default(),
        ];
        let g = rendere(&zwei_spuren(&ordner, unten)).unwrap();
        assert_eq!(
            spitze_zwischen(&g, 0.0, 2.0),
            0.0,
            "der Fader steht unten und die Spur klingt trotzdem"
        );
        // Die Datei ist so lang wie immer: Ein Fader aendert die Dauer
        // sowenig wie ein Mute.
        assert_eq!(g.frames, 288_000);
    }

    // Ein Unsinnswert daempft nicht. Ein kaputtes Feld in einer von Hand
    // veraenderten Datei soll eine Spur nicht verstummen lassen - dieselbe
    // Richtung wie `dbSauber` im JS-Modell, das aus Unsinn 0 dB macht.
    #[test]
    fn ein_unsinniger_wert_daempft_nicht() {
        assert_eq!(db_zu_linear_bounce(f32::NAN), 1.0);
        assert_eq!(db_zu_linear_bounce(f32::INFINITY), 1.0);
        assert_eq!(db_zu_linear_bounce(f32::NEG_INFINITY), 1.0);

        let ordner = tempordner("unsinn");
        let kaputt = vec![
            Spur {
                stumm: false,
                solo: false,
                db: f32::NAN,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
            Spur::default(),
        ];
        let g = rendere(&zwei_spuren(&ordner, kaputt)).unwrap();
        // Der Panoramafaktor der Mitte steht auch hier drin - er kommt vom
        // gueltigen `pan`, nicht vom kaputten `db`.
        assert!(
            (spitze_zwischen(&g, 0.5, 1.5) - 0.5 * MITTE).abs() < 1e-5,
            "NaN hat gedaempft: {}",
            spitze_zwischen(&g, 0.5, 1.5)
        );
    }

    // ── Der Clippegel reicht bis +24 dB, und so klingt er auch

    /// Der Pegelunterschied zweier Spitzen in Dezibel.
    fn db_abstand(spitze: f32, bezug: f32) -> f64 {
        20.0 * (f64::from(spitze) / f64::from(bezug)).log10()
    }

    /// Ein Auftrag mit einem Clip auf einer konstanten Quelle (0,02): sein Pegel linear, wie
    /// ihn der Draht trägt, ein optionaler Spurfader und der Summenregler in Dezibel. Ohne
    /// Spurstufe (`spur_db` `None`) gibt es keine Dämpfung durch das Panorama.
    fn ein_pegel_clip(ordner: &Path, gain: f32, spur_db: Option<f32>, master_db: f32) -> Auftrag {
        let quelle = schreib_ton(ordner, "pegel.wav", 0.02, 96_000, 48_000);
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db,
            spuren: spur_db
                .map(|db| {
                    vec![Spur {
                        db,
                        ..Spur::default()
                    }]
                })
                .unwrap_or_default(),
            clips: vec![Clip {
                pfad: quelle,
                start_takt: 0.0,
                laenge_takte: 1.0,
                quelle_start_s: 0.0,
                gain,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        }
    }

    /// Die Spitze im Inneren des Clips (die Hüllen an den Kanten sind draussen).
    fn pegel_spitze(a: &Auftrag) -> f32 {
        spitze_zwischen(&rendere(a).unwrap(), 0.5, 1.5)
    }

    /// Der lineare Faktor zu einem Dezibelwert — ohne Klemme, die Rechnung der Oberfläche.
    fn faktor(db: f32) -> f32 {
        crate::audio::dsp::db_zu_linear(db)
    }

    /// +12 dB ergeben +12 dB, +30 dB kommen als +24 dB an.
    ///
    /// Der Clip trägt seinen Pegel linear; der Bounce rechnet ihn auf eine Decke von +24 dB
    /// (`DB_CLIP_HOCH`, aus `projekt::pegel::GAIN_MAX_DB`). Gegen einen Clip bei 0 dB gemessen,
    /// damit Quelle und Hülle herausfallen.
    #[test]
    fn der_clippegel_reicht_bis_plus_24_db_und_nicht_weiter() {
        let ordner = tempordner("clippegel");
        let bezug = pegel_spitze(&ein_pegel_clip(&ordner, 1.0, None, 0.0));
        assert!((bezug - 0.02).abs() < 1e-6, "der Bezug steht bei {bezug}");

        for (db, erwartet) in [
            (12.0f32, 12.0f64),
            (24.0, 24.0),
            // Über der Decke: kommt als +24 an.
            (30.0, 24.0),
            // Nach unten gibt es keine Klemme.
            (-30.0, -30.0),
        ] {
            let gemessen = db_abstand(
                pegel_spitze(&ein_pegel_clip(&ordner, faktor(db), None, 0.0)),
                bezug,
            );
            assert!(
                (gemessen - erwartet).abs() <= 0.01,
                "{db} dB am Clip kamen als {gemessen:.4} dB an, erwartet {erwartet}"
            );
        }
    }

    /// Spurfader und Summenregler bleiben bei +6 dB: Ein Fader auf +12 dB klingt wie einer
    /// auf +6 dB, ebenso der Summenregler — die höhere Decke gilt nur dem Clip.
    #[test]
    fn spurfader_und_summenregler_bleiben_bei_plus_6_db() {
        let ordner = tempordner("clippegel-fader");
        // Beide Seiten mit Spurstufe (Panorama der Mitte), damit nur der Fader den Unterschied macht.
        let bezug = pegel_spitze(&ein_pegel_clip(&ordner, 1.0, Some(0.0), 0.0));
        let fader = db_abstand(
            pegel_spitze(&ein_pegel_clip(&ordner, 1.0, Some(12.0), 0.0)),
            bezug,
        );
        assert!(
            (fader - 6.0).abs() <= 0.01,
            "ein Spurfader auf +12 dB kam als {fader:.4} dB an, erwartet +6"
        );
        let master = db_abstand(
            pegel_spitze(&ein_pegel_clip(&ordner, 1.0, None, 12.0)),
            pegel_spitze(&ein_pegel_clip(&ordner, 1.0, None, 0.0)),
        );
        assert!(
            (master - 6.0).abs() <= 0.01,
            "ein Summenregler auf +12 dB kam als {master:.4} dB an, erwartet +6"
        );
        // Und beides zusammen mit dem Clip: Clip +12 dB, Fader +12 dB -> +12 und +6.
        let beides = db_abstand(
            pegel_spitze(&ein_pegel_clip(&ordner, faktor(12.0), Some(12.0), 0.0)),
            bezug,
        );
        assert!(
            (beides - 18.0).abs() <= 0.01,
            "Clip +12 dB mit Fader +12 dB kam als {beides:.4} dB an, erwartet +18"
        );
    }

    /// Die Klemme selbst: Betrag bis zur Decke, Vorzeichen bleibt (die Polarität), Unsinn ist 1,0.
    #[test]
    fn der_clippegel_klemmt_den_betrag_und_behaelt_das_vorzeichen() {
        let decke = faktor(DB_CLIP_HOCH);
        assert_eq!(DB_CLIP_HOCH, 24.0, "die Decke ist die der Pegelskala");
        assert_eq!(clip_gain_sauber(decke), decke);
        assert_eq!(clip_gain_sauber(0.0), 0.0);
        assert_eq!(clip_gain_sauber(0.5), 0.5);
        assert_eq!(clip_gain_sauber(faktor(30.0)), decke);
        // Die umgekehrte Polarität ist ein negativer Faktor: Der Betrag wird geklemmt, das Vorzeichen bleibt.
        assert_eq!(clip_gain_sauber(-faktor(30.0)), -decke);
        assert_eq!(clip_gain_sauber(-0.5), -0.5);
        // Unsinn dämpft nicht — wie bei `db_zu_linear_bounce`.
        assert_eq!(clip_gain_sauber(f32::NAN), 1.0);
        assert_eq!(clip_gain_sauber(f32::INFINITY), 1.0);
        assert_eq!(clip_gain_sauber(f32::NEG_INFINITY), 1.0);
    }

    /// Der Bounce mit umgekehrter Polarität und +30 dB: Vorzeichen bleibt, Betrag +24 dB.
    #[test]
    fn eine_umgekehrte_polaritaet_behaelt_ihr_vorzeichen_an_der_decke() {
        let ordner = tempordner("clippegel-polaritaet");
        let g = rendere(&ein_pegel_clip(&ordner, -faktor(30.0), None, 0.0)).unwrap();
        let mitte = 72_000 * 2;
        let erwartet = -0.02 * faktor(24.0);
        assert!(
            (g.pcm[mitte] - erwartet).abs() < 1e-5,
            "in der Mitte steht {} statt {erwartet}",
            g.pcm[mitte]
        );
    }

    fn abspielkopf_gegen_bounce(gain: f32, ordner: &Path) -> (Vec<f32>, Vec<f32>) {
        let auftrag = ein_pegel_clip(ordner, gain, None, 0.0);
        let bounce = rendere(&auftrag).unwrap();
        let liste = crate::schnitt_spieler::baue(&auftrag).unwrap();
        let quellen: Vec<crate::schnitt_spieler::Quelle> = liste
            .clips
            .iter()
            .map(|c| {
                let puffer = std::sync::Arc::new(crate::decode::lade(&c.pfad).unwrap());
                crate::schnitt_spieler::Quelle::binde(c, puffer, auftrag.abtastrate)
            })
            .collect();
        let mut ketten = crate::schnitt_kette::Ketten::neu(&liste.ketten, liste.abtastrate, 0);
        const BLOCK: usize = 1_000;
        let mut zusammen = vec![0.0f32; liste.frames * 2];
        let mut fenster = vec![0.0f32; BLOCK * 2];
        let mut ab = 0;
        while ab < liste.frames {
            let len = BLOCK.min(liste.frames - ab);
            crate::schnitt_spieler::rendere_fenster(
                &liste,
                &quellen,
                ab,
                &mut fenster[..len * 2],
                &mut ketten,
            );
            zusammen[ab * 2..(ab + len) * 2].copy_from_slice(&fenster[..len * 2]);
            ab += len;
        }
        (zusammen, bounce.pcm)
    }

    #[test]
    fn der_abspielkopf_klingt_bei_plus_12_db_wie_der_bounce() {
        let ordner = tempordner("clippegel-live");
        let (live, bounce) = abspielkopf_gegen_bounce(faktor(12.0), &ordner);
        assert_eq!(live.len(), bounce.len());
        let abweichend = live
            .iter()
            .zip(&bounce)
            .position(|(x, y)| x.to_bits() != y.to_bits());
        assert_eq!(
            abweichend, None,
            "erste Abweichung bei Sample {abweichend:?}"
        );
        // Kontrolle: Es klingt etwas, und zwar +12 dB über der Quelle.
        let spitze = live.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(
            (spitze - 0.02 * faktor(12.0)).abs() < 1e-5,
            "Spitze {spitze}"
        );
    }

    /// Der Abspielkopf klemmt den Clippegel wie der Bounce.
    #[test]
    fn der_abspielkopf_klemmt_den_clippegel_wie_der_bounce() {
        let ordner = tempordner("clippegel-live-ueber");
        let (live, bounce) = abspielkopf_gegen_bounce(faktor(30.0), &ordner);
        let spitze = |x: &[f32]| x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        let abstand = db_abstand(spitze(&live), spitze(&bounce));
        assert!(
            abstand.abs() <= 0.01,
            "der Abspielkopf klingt {abstand:.4} dB anders als der Bounce"
        );
    }

    // Der Fader unten heisst dasselbe wie das M: nichts. Also auch
    // dieselbe Meldung, wenn nichts uebrig bleibt - und keine Datei
    // voller Nullen mit dem Wort "fertig" daneben.
    #[test]
    fn alle_fader_unten_meldet_sich_wie_alles_stumm() {
        let ordner = tempordner("alleunten");
        let unten = vec![
            Spur {
                stumm: false,
                solo: false,
                db: DB_STILL,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
            Spur {
                stumm: false,
                solo: false,
                db: DB_STILL,
                pan: 0.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
        ];
        assert!(matches!(
            rendere(&zwei_spuren(&ordner, unten)),
            Err(SchnittFehler::AllesStumm)
        ));
    }

    // Beide Faktoren uebereinander. `der_pegel_wirkt` misst `c.gain` bei leerer
    // Spurliste, `der_spurpegel_wirkt` misst die Spurstufe bei `gain: 1.0`.
    #[test]
    fn clippegel_und_spurpegel_multiplizieren_sich() {
        let ordner = tempordner("beidefaktoren");
        let mut a = zwei_spuren(
            &ordner,
            vec![
                Spur {
                    stumm: false,
                    solo: false,
                    db: -6.02,
                    pan: 0.0,
                    kette: Default::default(),
                    eingefroren: false,
                    pegelbahn: Default::default(),
                },
                Spur::default(),
            ],
        );
        a.clips[0].gain = 0.5;
        let g = rendere(&a).unwrap();
        let gemessen = spitze_zwischen(&g, 0.5, 1.5);
        assert!(
            (gemessen - 0.125 * MITTE).abs() < 1e-3,
            "erwartet {} aus 0,5 · 0,5 · 0,5 · Mitte — gemessen {gemessen}",
            0.125 * MITTE
        );

        // Kontrolle, und sie ist der eigentliche Punkt: Faellt einer der
        // beiden Faktoren weg, steht dort 0,25 statt 0,125 — das
        // Achtzigfache der Toleranz entfernt. Der Melder oben unterscheidet
        // die Faelle also wirklich, statt nur eine Zahl zu bestaetigen.
        let mut ohne_clip = zwei_spuren(
            &ordner,
            vec![
                Spur {
                    stumm: false,
                    solo: false,
                    db: -6.02,
                    pan: 0.0,
                    kette: Default::default(),
                    eingefroren: false,
                    pegelbahn: Default::default(),
                },
                Spur::default(),
            ],
        );
        ohne_clip.clips[0].gain = 1.0;
        let h = rendere(&ohne_clip).unwrap();
        let nur_spur = spitze_zwischen(&h, 0.5, 1.5);
        assert!(
            (nur_spur - 0.25 * MITTE).abs() < 1e-3,
            "die Kontrolle steht bei {nur_spur} statt {}",
            0.25 * MITTE
        );
        assert!(
            (nur_spur - gemessen).abs() > 0.05,
            "beide Faelle messen dasselbe — der Melder sieht den Clipfaktor nicht"
        );
    }

    // Verstaerkung, Spitze und Begrenzung. `+6 dB` ist die obere Klemme des
    // Faders, und ueber ihr uebersteuert die Summe.
    #[test]
    fn plus_sechs_dezibel_uebersteuern_und_die_spitze_sagt_es() {
        let ordner = tempordner("uebersteuert");
        let mut a = zwei_spuren(
            &ordner,
            vec![
                Spur {
                    stumm: false,
                    solo: false,
                    db: 6.0,
                    pan: 0.0,
                    kette: Default::default(),
                    eingefroren: false,
                    pegelbahn: Default::default(),
                },
                Spur::default(),
            ],
        );
        a.clips[0].gain = 1.5;
        let g = rendere(&a).unwrap();
        assert!(
            (g.spitze - 1.4965 * MITTE).abs() < 1e-3,
            "gemeldete Spitze {} statt {}",
            g.spitze,
            1.4965 * MITTE
        );
        let im_puffer = spitze_zwischen(&g, 0.5, 1.5);
        assert!(
            (im_puffer - g.spitze).abs() < 1e-6 && im_puffer > 1.0,
            "der Puffer traegt nicht die gemeldete Spitze: {im_puffer} statt {}",
            g.spitze
        );
        // Die zweite Spur bleibt unberuehrt — die Renderstufe fasst weder
        // die Summe noch eine Spur an.
        assert!(
            (spitze_zwischen(&g, 4.0, 6.0) - 0.25 * MITTE).abs() < 1e-5,
            "die leise Spur hat sich mitgeaendert"
        );
    }

    // ── Das Panorama

    // Das Gesetz, an 41 Stellen: Die zugewandte Seite steht immer auf 1, die abgewandte
    // faellt linear mit dem Betrag, und nichts wird je negativ oder groesser als 1. 41
    // Stellen, damit nicht nur die drei Punkte stimmen, die man von Hand ausrechnet.
    #[test]
    fn pan_ist_eine_balance_mit_neutraler_mitte() {
        for k in 0..=40 {
            let p = -1.0 + (k as f32) * 0.05;
            let (gl, gr) = pan_gains(p);
            let abgewandt = 1.0 - p.abs();
            let (soll_l, soll_r) = if p <= 0.0 {
                (1.0, abgewandt)
            } else {
                (abgewandt, 1.0)
            };
            assert!(
                (gl - soll_l).abs() < 1e-6 && (gr - soll_r).abs() < 1e-6,
                "bei p={p}: ({gl}, {gr}) statt ({soll_l}, {soll_r})"
            );
            // Negativ waere eine Phasendrehung, ueber 1 eine Verstaerkung - beides darf ein
            // Panoramaregler nicht.
            assert!((0.0..=1.0).contains(&gl) && (0.0..=1.0).contains(&gr));
            assert_eq!(gl.max(gr), 1.0, "bei p={p} steht keine Seite auf 1");
        }

        let theta = std::f32::consts::FRAC_PI_4;
        let (alt_l, alt_r) = (theta.cos(), theta.sin());
        assert!((alt_l - 1.0).abs() > 0.29 && (alt_r - 1.0).abs() > 0.29);
        assert!(alt_l.max(alt_r) < 0.71);
    }

    // Die Kontrollwerte als Zahlen und nicht als zweite Rechnung derselben Formel.
    #[test]
    fn die_mitte_daempft_nicht() {
        // Bitgenau, nicht nur nah: `1.0 - 0.0` und `1.0 + 0.0` sind exakt 1. Daran haengt,
        // dass eine Spur in der Mitte bei 0 dB dieselbe Stufe ist wie keine Spurstufe.
        assert_eq!(pan_gains(0.0), (1.0, 1.0));
        assert_eq!(pan_gains(-1.0), (1.0, 0.0));
        assert_eq!(pan_gains(1.0), (0.0, 1.0));
        assert_eq!(pan_gains(-0.5), (1.0, 0.5));
        assert_eq!(pan_gains(0.5), (0.5, 1.0));

        // Jenseits der Skala wird geklemmt, Unsinn steht in der Mitte -
        // auch die Unendlichkeiten. Ein `p` von unendlich ist keine
        // Richtung, sondern ein kaputtes Feld; eine Regel fuer allen
        // Unsinn ist besser als zwei fuer zwei Sorten davon.
        assert_eq!(pan_gains(-9.0), pan_gains(-1.0));
        assert_eq!(pan_gains(9.0), pan_gains(1.0));
        assert_eq!(pan_gains(f32::NAN), pan_gains(0.0));
        assert_eq!(pan_gains(f32::INFINITY), pan_gains(0.0));
        assert_eq!(pan_gains(f32::NEG_INFINITY), pan_gains(0.0));
    }

    // Gemessen an der fertigen Mischung: Ein vertauschtes `gl`/`gr` faellt nur hier
    // auf.
    #[test]
    fn ganz_links_schliesst_rechts() {
        let ordner = tempordner("panlinks");
        let links = vec![
            Spur {
                stumm: false,
                solo: false,
                db: 0.0,
                pan: -1.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            },
            Spur::default(),
        ];
        let g = rendere(&zwei_spuren(&ordner, links)).unwrap();
        // Rechts ist exakt null - die Balance gibt am Anschlag genau 1 und 0,
        // nicht fast.
        assert_eq!(
            spitze_kanal(&g, 0.0, 2.0, 1),
            0.0,
            "ganz links, und rechts steht trotzdem etwas"
        );
        // Links steht die volle Amplitude: gL ist am Anschlag 1,0 - wie in der Mitte.
        // Eine Balance hebt keine Seite an; mehr als die Quelle kommt nirgends heraus,
        // und damit auch keine Uebersteuerung durch das Drehen am Regler.
        assert!(
            (spitze_kanal(&g, 0.5, 1.5, 0) - 0.5).abs() < 1e-6,
            "links steht {}",
            spitze_kanal(&g, 0.5, 1.5, 0)
        );

        // Kontrolle: Dieselbe Flaeche in Mittelstellung muss rechts Ton haben.
        let mitte = rendere(&zwei_spuren(&ordner, vec![Spur::default(); 2])).unwrap();
        let rechts = spitze_kanal(&mitte, 0.5, 1.5, 1);
        assert!(
            (rechts - 0.5 * MITTE).abs() < 1e-5,
            "die Kontrolle findet rechts {rechts} statt {}",
            0.5 * MITTE
        );
    }

    // Bei einer Stereoquelle ist dasselbe Gesetz eine Balance. Der rechte
    // Kanalinhalt verschwindet ganz links, er wandert nicht nach links hinueber.
    #[test]
    fn ein_stereo_clip_behaelt_seine_seiten() {
        let ordner = tempordner("panstereo");
        // Links 0,6, rechts 0,2 - zwei Zahlen, die sich nicht verwechseln
        // lassen, und deren Summe (0,8) sich von beiden unterscheidet.
        let pfad = ordner.join("seiten.wav");
        let mut pcm = Vec::with_capacity(96_000 * 2);
        for _ in 0..96_000 {
            pcm.push(0.6f32);
            pcm.push(0.2f32);
        }
        schreibe_wav(&pfad, &pcm, 48_000).unwrap();

        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![Spur {
                stumm: false,
                solo: false,
                db: 0.0,
                pan: -1.0,
                kette: Default::default(),
                eingefroren: false,
                pegelbahn: Default::default(),
            }],
            clips: vec![Clip {
                pfad,
                start_takt: 0.0,
                laenge_takte: 1.0,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        };
        let g = rendere(&a).unwrap();
        let l = spitze_kanal(&g, 0.5, 1.5, 0);
        assert!(
            (l - 0.6).abs() < 1e-6,
            "links steht {l} statt 0,6 - bei 0,8 waere der rechte Kanal \
             hineingemischt worden, und das waere ein Pan statt einer Balance"
        );
        assert_eq!(spitze_kanal(&g, 0.5, 1.5, 1), 0.0, "rechts ist nicht zu");
    }

    /// Stereo und Dual-Mono folgen demselben Gesetz, und jeder Kanal hängt nur an sich selbst.
    /// Das Panorama der Schnitt-Spur ist eine Balance: `aus_l = quelle_l · gL`, `aus_r = quelle_r
    /// · gR` mit `gL = 1 − max(p, 0)` und `gR = 1 + min(p, 0)` — ohne Übersprechen (kein Kanal
    /// fließt in den anderen), die Mitte ist 0 dB je Kanal, die Anschläge 0 dB und −∞. Der
    /// Unterschied der beiden Quellen ist nicht das Gesetz, sondern was bei einem Anschlag
    /// verloren geht: bei der Stereoquelle der Inhalt der anderen Seite, bei Dual-Mono nichts,
    /// weil beide Seiten dasselbe tragen.
    #[test]
    fn stereo_und_dual_mono_folgen_derselben_balance_ohne_uebersprechen() {
        let ordner = tempordner("pandual");
        let stereo = ordner.join("stereo.wav");
        let dual = ordner.join("dual.wav");
        let mut pcm_stereo = Vec::with_capacity(96_000 * 2);
        let mut pcm_dual = Vec::with_capacity(96_000 * 2);
        for _ in 0..96_000 {
            pcm_stereo.extend([0.6f32, 0.2]);
            pcm_dual.extend([0.5f32, 0.5]);
        }
        schreibe_wav(&stereo, &pcm_stereo, 48_000).unwrap();
        schreibe_wav(&dual, &pcm_dual, 48_000).unwrap();

        let messe = |pfad: &Path, pan: f32| -> (f32, f32) {
            let a = Auftrag {
                tempo: 120.0,
                abtastrate: 48_000,
                master_db: 0.0,
                spuren: vec![Spur {
                    pan,
                    ..Spur::default()
                }],
                clips: vec![Clip {
                    pfad: pfad.to_path_buf(),
                    start_takt: 0.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                }],
            };
            let g = rendere(&a).unwrap();
            (spitze_kanal(&g, 0.5, 1.5, 0), spitze_kanal(&g, 0.5, 1.5, 1))
        };
        // Das Soll steht als Zahl da, nicht als zweiter Aufruf von `pan_gains` — sonst prüfte der Test die
        // Funktion gegen sich selbst.
        for (pan, gl, gr) in [
            (-1.0f32, 1.0f32, 0.0f32),
            (-0.5, 1.0, 0.5),
            (0.0, 1.0, 1.0),
            (0.5, 0.5, 1.0),
            (1.0, 0.0, 1.0),
        ] {
            let (sl, sr) = messe(&stereo, pan);
            let (dl, dr) = messe(&dual, pan);
            assert!(
                (sl - 0.6 * gl).abs() < 1e-5 && (sr - 0.2 * gr).abs() < 1e-5,
                "Stereo bei p={pan}: ({sl}, {sr}) statt ({}, {})",
                0.6 * gl,
                0.2 * gr
            );
            assert!(
                (dl - 0.5 * gl).abs() < 1e-5 && (dr - 0.5 * gr).abs() < 1e-5,
                "Dual-Mono bei p={pan}: ({dl}, {dr}) statt ({}, {})",
                0.5 * gl,
                0.5 * gr
            );
        }
        // Die benannte Mitte: unverändert, bei beiden Quellen.
        let (dl, dr) = messe(&dual, 0.0);
        assert!(
            (dl - 0.5).abs() < 1e-6 && (dr - 0.5).abs() < 1e-6,
            "Dual-Mono in der Mitte: ({dl}, {dr})"
        );
        let alt = 0.5 * 10f32.powf(-3.010_3 / 20.0);
        assert!((dl - alt).abs() > 0.1 && (dr - alt).abs() > 0.1);
        let (sl, sr) = messe(&stereo, 0.0);
        assert!(
            (sl - 0.6).abs() < 1e-6 && (sr - 0.2).abs() < 1e-6,
            "Stereo in der Mitte: ({sl}, {sr})"
        );
    }

    // `Stufe::NEUTRAL` ist (1,0; 1,0).
    #[test]
    fn ohne_spurstufe_gibt_es_kein_pan() {
        let ordner = tempordner("panohne");
        let g = rendere(&zwei_spuren(&ordner, vec![])).unwrap();
        for kanal in 0..2 {
            let w = spitze_kanal(&g, 0.5, 1.5, kanal);
            assert!(
                (w - 0.5).abs() < 1e-6,
                "ohne Spurstufe steht in Kanal {kanal} {w} statt 0,5"
            );
        }
        assert_eq!(Stufe::NEUTRAL.gl, 1.0);
        assert_eq!(Stufe::NEUTRAL.gr, 1.0);
        assert_eq!((Stufe::NEUTRAL.gl, Stufe::NEUTRAL.gr), pan_gains(0.0));
        // ... und der Unterschied zu einer gedrehten Stellung ist wirklich einer.
        assert!(Stufe::NEUTRAL.gr - pan_gains(-0.5).1 > 0.4);
    }

    // ── Der Master

    /// Zwei Clips übereinander, mit frei wählbaren Amplituden.
    ///
    /// `zwei_spuren` legt seine beiden Clips absichtlich NEBENeinander. Für den Master
    /// ist genau das falsch: Er wirkt auf die Summe, also muss es eine geben.
    fn zwei_uebereinander(ordner: &Path, a_wert: f32, b_wert: f32, master_db: f32) -> Auftrag {
        let a = schreib_ton(ordner, "a.wav", a_wert, 96_000, 48_000);
        let b = schreib_ton(ordner, "b.wav", b_wert, 96_000, 48_000);
        // Deckungsgleich übereinander bleiben sie, nur eben auf zwei Spuren — genau das
        // meint der Name.
        let clip = |pfad: PathBuf, spur: usize| Clip {
            pfad,
            start_takt: 0.0,
            laenge_takte: 1.0,
            quelle_start_s: 0.0,
            gain: 1.0,
            spur,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        };
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db,
            spuren: vec![],
            clips: vec![clip(a, 0), clip(b, 1)],
        }
    }

    // Der Summenregler dämpft die SUMME, nicht jeden Clip einzeln.
    //
    // Rechnerisch wäre beides dasselbe — die Multiplikation ist distributiv —, und
    // genau deshalb misst dieser Test nicht die Reihenfolge, sondern nur, dass der
    // Regler überhaupt wirkt.
    #[test]
    fn der_master_wirkt_auf_die_summe() {
        let ordner = tempordner("master");
        let g = rendere(&zwei_uebereinander(&ordner, 0.4, 0.3, -6.02)).unwrap();
        let w = spitze_zwischen(&g, 0.5, 1.5);
        assert!(
            (w - 0.35).abs() < 1e-4,
            "mit −6,02 dB Master steht die Summe bei {w} statt bei 0,3500"
        );

        // Die Kontrolle im selben Test. Ohne sie sagte die Zahl oben
        // nichts darüber, ob der Master sie gemacht hat: Eine Mischung, die
        // aus einem ganz anderen Grund bei 0,35 landet, käme durch.
        let ohne = tempordner("master-ohne");
        let g0 = rendere(&zwei_uebereinander(&ohne, 0.4, 0.3, 0.0)).unwrap();
        let w0 = spitze_zwischen(&g0, 0.5, 1.5);
        assert!(
            (w0 - 0.7).abs() < 1e-4,
            "ohne Master steht die Summe bei {w0} statt bei 0,7000"
        );
    }

    // Zwei Clips zu je 0,8 summieren sich auf 1,6 — deutlich über der Klemme. Der
    // Master von −6,02 dB holt sie auf 0,8 zurück.
    #[test]
    fn die_spitze_wird_nach_dem_master_gemessen() {
        let ordner = tempordner("masterspitze");
        let g = rendere(&zwei_uebereinander(&ordner, 0.8, 0.8, -6.02)).unwrap();
        assert!(
            (g.spitze - 0.8).abs() < 1e-3,
            "gemeldet wird {} statt 0,80 — die Spitze stammt von VOR dem Master",
            g.spitze
        );
        let w = spitze_zwischen(&g, 0.5, 1.5);
        assert!(
            (w - 0.8).abs() < 1e-3,
            "in der Datei steht {w} statt 0,80 — es wurde trotzdem begrenzt"
        );
    }

    // Bei 0 dB ändert der Master kein Bit, aus zwei Gründen: Der Faktor bei 0 dB ist
    // exakt 1,0 (nicht 0,99999994), und bei genau 1,0 findet die Multiplikation gar
    // nicht erst statt. Eine Multiplikation, die nicht stattfindet, kann auch nichts
    // runden.
    #[test]
    fn master_null_aendert_nichts() {
        assert_eq!(
            db_zu_linear_bounce(0.0),
            1.0,
            "0 dB müssen EXAKT den Faktor 1,0 ergeben"
        );

        let ordner = tempordner("masternull");
        let g = rendere(&zwei_uebereinander(&ordner, 0.4, 0.3, 0.0)).unwrap();

        // Sample für Sample, mit `==` und nicht mit einer Toleranz: Die
        // Zusicherung ist Bitgleichheit. Geprüft wird auch auf den krummen
        // Zwischenwerten der Ausklinghülle — dort würde ein Faktor von
        // 0,99999994 das letzte Bit kippen, mitten in der Fläche.
        let eins = db_zu_linear_bounce(0.0);
        let abweichend = g.pcm.iter().filter(|v| **v * eins != **v).count();
        assert_eq!(
            abweichend, 0,
            "der neutrale Master verschiebt {abweichend} Samples"
        );

        // Kontrolle: Derselbe Vergleich muss bei einem echten Masterwert
        // anschlagen. Ohne ihn wäre die Null oben auch dann still, wenn der
        // Vergleich gar nichts sehen könnte.
        let leiser = db_zu_linear_bounce(-6.0);
        let anders = g.pcm.iter().filter(|v| **v * leiser != **v).count();
        assert!(
            anders > 1_000,
            "bei −6 dB ändern sich nur {anders} Samples — der Vergleich misst nichts"
        );
    }

    // ── Blenden am Clip

    /// Eine Fläche mit genau einem Clip aus konstantem Material.
    ///
    /// Konstant, damit sich am Ergebnis die Hüllkurve ablesen lässt und
    /// nicht das Material: Steht bei einem Viertel der Blende ein Viertel
    /// des Wertes, dann steigt die Blende linear.
    fn ein_clip_mit_blende(
        ordner: &Path,
        laenge_takte: f64,
        einblend: f64,
        ausblend: f64,
    ) -> Auftrag {
        let quelle = schreib_ton(ordner, "ton.wav", 1.0, 480_000, 48_000);
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![Clip {
                pfad: quelle,
                start_takt: 0.0,
                laenge_takte,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: einblend,
                ausblend_takte: ausblend,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        }
    }

    #[test]
    fn eine_blende_steigt_linear() {
        // Ein Takt bei 120 bpm sind 96000 Samples; ein Viertel Takt
        // Einblende sind 24000. Bei einem Viertel davon (n = 6000) muss ein
        // Viertel des Pegels stehen, bei der Hälfte die Hälfte.
        let ordner = tempordner("blende-linear");
        let a = ein_clip_mit_blende(&ordner, 1.0, 0.25, 0.5);
        let g = rendere(&a).unwrap();

        for (n, soll) in [(6_000usize, 0.25f32), (12_000, 0.5), (18_000, 0.75)] {
            let ist = g.pcm[n * 2];
            assert!(
                (ist - soll).abs() < 1e-3,
                "bei n={n} steht {ist} statt {soll}"
            );
        }
        // Am Ende der Einblende steht der volle Wert.
        assert!((g.pcm[24_000 * 2] - 1.0).abs() < 1e-3);

        // Und die Ausblende, ein halber Takt = 48000 Samples: bei einem
        // Viertel vor dem Ende steht ein Viertel.
        let ende = 96_000usize;
        let ist = g.pcm[(ende - 12_000) * 2];
        assert!(
            (ist - 0.25).abs() < 1e-3,
            "ein Viertel vor Schluss steht {ist} statt 0,25"
        );
    }

    #[test]
    fn blende_null_klingt_wie_bisher() {
        // Ohne gesetzte Blenden ergibt die Stauchung genau die Deckelung auf die halbe
        // Cliplänge.
        let ordner = tempordner("blende-null");
        let huelle = 240usize; // 5 ms bei 48 kHz

        // 1/16 Takt = 6000 Frames (länger als 2 · 240) und
        // 1/256 Takt = 375 Frames (kürzer als 2 · 240).
        for (takte, laenge) in [(1.0 / 16.0, 6_000usize), (1.0 / 256.0, 375)] {
            let a = ein_clip_mit_blende(&ordner, takte, 0.0, 0.0);
            let g = rendere(&a).unwrap();
            assert_eq!(g.frames, laenge, "Länge bei {takte} Takten");

            let h = huelle.min(laenge / 2);
            let mut abweichend = 0;
            for n in 0..laenge {
                // Die Deckelung, direkt gerechnet.
                let mut soll = 1.0f32;
                if h > 0 {
                    if n < h {
                        soll = n as f32 / h as f32;
                    } else if n >= laenge - h {
                        soll = (laenge - n) as f32 / h as f32;
                    }
                }
                if g.pcm[n * 2] != soll {
                    abweichend += 1;
                }
            }
            assert_eq!(
                abweichend, 0,
                "bei {laenge} Frames weichen {abweichend} Samples von der linearen Hülle ab"
            );
        }

        // Kontrolle zur Null. Derselbe Vergleich muss anschlagen,
        // sobald eine Blende gesetzt ist — sonst wäre die 0 oben auch dann
        // still, wenn er gar nichts sehen könnte.
        let a = ein_clip_mit_blende(&ordner, 1.0 / 16.0, 0.25, 0.0);
        let g = rendere(&a).unwrap();
        let h = huelle.min(6_000 / 2);
        let anders = (0..6_000usize)
            .filter(|n| {
                let soll = if *n < h { *n as f32 / h as f32 } else { 1.0 };
                g.pcm[n * 2] != soll
            })
            .count();
        assert!(
            anders > 1_000,
            "mit gesetzter Blende weichen nur {anders} Samples ab — der Vergleich misst nichts"
        );
    }

    /// Die freien Kanten eines Clips, gestaucht — der Fall ohne Nachbarn.
    ///
    /// Steht hier und nicht im Quelltext daneben. Für die Tests, die ausdrücklich die
    /// *freie* Kante prüfen, ist die Zusammensetzung aus `freie_kante` und `stauche`
    /// genau die richtige Zerlegung.
    fn frei_gestaucht(c: &Clip, mass: Mass, laenge: usize) -> (Kante, Kante) {
        stauche(
            freie_kante(c.einblend_takte, c.einblend_kurve, mass, laenge),
            freie_kante(c.ausblend_takte, c.ausblend_kurve, mass, laenge),
            laenge,
        )
    }

    /// Die Masse einer Fläche bei 120 bpm und 48 kHz — ein Takt sind
    /// 96 000 Samples, die Hülle 240.
    fn mass120() -> Mass {
        Mass {
            je_takt: samples_je_takt(120.0, 48_000).unwrap(),
            ziel_rate: 48_000,
            huelle: 240,
            // Der Ausgabepuffer beginnt am Flächenanfang — die Kanten rechnen ohnehin in
            // Flächenkoordinaten.
            versatz: 0,
        }
    }

    #[test]
    fn zwei_blenden_ueberlappen_nie() {
        // Nach der Stauchung gilt `ein + aus <= laenge` — immer. Sonst gäbe
        // es einen Clip, der seinen Pegel nie erreicht, und ein Sample, an
        // dem beide Faktoren zugleich ziehen.
        for laenge in [1usize, 10, 375, 480, 6_000, 96_000] {
            for (ein_t, aus_t) in [
                (0.0, 0.0),
                (1.0, 1.0),
                (4.0, 0.25),
                (0.0, 8.0),
                (-1.0, f64::NAN),
                (1e300, 1e300),
            ] {
                let c = Clip {
                    pfad: PathBuf::from("egal.wav"),
                    start_takt: 0.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: ein_t,
                    ausblend_takte: aus_t,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                };
                let (ein, aus) = frei_gestaucht(&c, mass120(), laenge);
                assert!(
                    ein.n + aus.n <= laenge,
                    "bei L={laenge}, ein_t={ein_t}, aus_t={aus_t}: {} + {} > {laenge}",
                    ein.n,
                    aus.n
                );
            }
        }

        // Und am PCM: Ein sehr kurzer Clip mit zwei viel zu langen Blenden
        // bleibt hörbar — irgendwo steht ein Wert nahe 1.
        let ordner = tempordner("blende-kurz");
        let g = rendere(&ein_clip_mit_blende(&ordner, 1.0 / 256.0, 1.0, 1.0)).unwrap();
        let spitze = (0..g.frames)
            .map(|n| g.pcm[n * 2])
            .fold(0.0f32, |a, b| a.max(b));
        assert!(
            spitze > 0.99,
            "ein kurzer Clip mit langen Blenden kommt nur auf {spitze}"
        );
    }

    #[test]
    fn eine_gesetzte_blende_schlaegt_die_fuenf_millisekunden() {
        // `max(gesetzt, huelle)` und nicht `+`: Eine Blende von einem
        // Viertel Takt soll ein Viertel Takt dauern und nicht ein Viertel
        // Takt plus fünf Millisekunden. Und eine Blende, die kürzer wäre
        // als die Hülle, wird von ihr angehoben — sonst knackte es.
        let mach = |ein: f64, aus: f64| Clip {
            pfad: PathBuf::from("egal.wav"),
            start_takt: 0.0,
            laenge_takte: 1.0,
            quelle_start_s: 0.0,
            gain: 1.0,
            spur: 0,
            einblend_takte: ein,
            ausblend_takte: aus,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        };
        // Ein Viertel Takt sind 24000 Samples, weit mehr als die 240 der Hülle.
        let (ein, aus) = frei_gestaucht(&mach(0.25, 0.0), mass120(), 96_000);
        assert_eq!(ein.n, 24_000);
        assert_eq!(aus.n, 240, "ohne gesetzte Blende bleibt die 5-ms-Hülle");
        // Und eine freie Kante blendet linear, in beiden Fällen.
        assert_eq!(ein.art, Kurve::Linear);
        assert_eq!(aus.art, Kurve::Linear);
        // Eine winzige Blende (1/1024 Takt = 93 Samples) wird auf die Hülle
        // angehoben.
        let (klein, _) = frei_gestaucht(&mach(1.0 / 1024.0, 0.0), mass120(), 96_000);
        assert_eq!(klein.n, 240, "eine zu kurze Blende unterläuft die Hülle");
    }

    #[test]
    fn die_denormalbremse_greift_ohne_die_blende_zu_verbiegen() {
        // Unter 1e-9 wird der Hüllwert exakt 0 — sonst rechnet die
        // Fliesskommaeinheit am Ende eines langen Ausfades mit denormalen
        // Zahlen und wird um ein Vielfaches langsamer.
        let lin = |n: usize| Kante {
            art: Kurve::Linear,
            n,
        };
        assert_eq!(huellwert(0, 1_000, lin(1_000_000_000), lin(0)), 0.0);
        // Und darüber bleibt sie exakt: bei der Hälfte die Hälfte.
        assert!((huellwert(500, 1_000, lin(1_000), lin(0)) - 0.5).abs() < 1e-6);
        // Ohne Blenden ist sie überall 1,0 — ohne Rundung.
        assert_eq!(huellwert(500, 1_000, lin(0), lin(0)), 1.0);
    }

    // ── Die Ueberlappung ist die Ueberblendung

    /// Zwei Clips derselben Spur, die einander um `ue` Takte überlappen.
    ///
    /// Getrenntes Material mit unterscheidbaren Amplituden, beide Clips gleich lang.
    /// `spuren: vec![]` — ohne Spurstufe, damit die Zahlen im Test die des Materials
    /// sind und nicht die des Panoramas.
    fn schreib_sinus(ordner: &Path, name: &str, hz: f64, frames: usize, rate: u32) -> PathBuf {
        let pfad = ordner.join(name);
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let w =
                (0.5 * (2.0 * std::f64::consts::PI * hz * n as f64 / f64::from(rate)).sin()) as f32;
            pcm.push(w);
            pcm.push(w);
        }
        schreibe_wav(&pfad, &pcm, rate).unwrap();
        pfad
    }

    /// Der Effektivwert eines Fensters im verschachtelten Stereopuffer.
    fn rms(pcm: &[f32], mitte: usize, halbe_breite: usize) -> f64 {
        let von = (mitte - halbe_breite) * 2;
        let bis = ((mitte + halbe_breite) * 2).min(pcm.len());
        let n = bis - von;
        let summe: f64 = pcm[von..bis]
            .iter()
            .map(|&x| f64::from(x) * f64::from(x))
            .sum();
        (summe / n as f64).sqrt()
    }

    fn zwei_ueberlappende(ordner: &Path, ue: f64, ein_b: f64, aus_a: f64) -> Auftrag {
        let a = schreib_ton(ordner, "u_a.wav", 0.5, 480_000, 48_000);
        let b = schreib_ton(ordner, "u_b.wav", 0.5, 480_000, 48_000);
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![
                Clip {
                    pfad: a,
                    start_takt: 0.0,
                    laenge_takte: 2.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: aus_a,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
                Clip {
                    pfad: b,
                    start_takt: 2.0 - ue,
                    laenge_takte: 2.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: ein_b,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
            ],
        }
    }

    #[test]
    fn die_ueberblendung_haelt_die_leistung() {
        // Die Zusicherung direkt auf der Kurve, an 101 Stellen von 0
        // bis 1: Was der eine Clip verliert, gewinnt der andere — nicht in
        // der Amplitude, sondern in der Leistung. Das ist die Definition
        // von equal power und der ganze Grund für `sin`/`cos`.
        for k in 0..=100 {
            let x = k as f32 / 100.0;
            let a = kurvenwert(Kurve::EqualPower, x);
            let b = kurvenwert(Kurve::EqualPower, 1.0 - x);
            let leistung = a * a + b * b;
            assert!(
                (leistung - 1.0).abs() < 1e-6,
                "bei x={x} steht die Leistung bei {leistung} statt 1"
            );
        }
        let a = kurvenwert(Kurve::Linear, 0.5);
        let b = kurvenwert(Kurve::Linear, 0.5);
        assert!(
            (a * a + b * b - 0.5).abs() < 1e-6,
            "die Kontrolle stimmt nicht: linear ergibt in der Mitte {}",
            a * a + b * b
        );
    }

    // ── Die wählbare Blendenkurve

    /// Ein Clip ohne Datei — für alles, was nur die Kanten ausrechnet.
    ///
    /// `wirksame_fades` liest nie vom Datenträger; sie kennt nur Lage, Länge
    /// und Blenden. Ein geschriebener Ton wäre hier eine halbe Sekunde
    /// Laufzeit je Test für ein Feld, das niemand anfasst.
    fn kantenclip(start_takt: f64, laenge_takte: f64, ein: f64, aus: f64) -> Clip {
        Clip {
            pfad: PathBuf::new(),
            start_takt,
            laenge_takte,
            quelle_start_s: 0.0,
            gain: 1.0,
            spur: 0,
            einblend_takte: ein,
            ausblend_takte: aus,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        }
    }

    /// Die drei Kurven in Zahlen.
    ///
    /// Der Unterschied liegt an den Vierteln (−1,249 statt −2,041 dB).
    #[test]
    fn die_drei_kurven_haben_die_gerechneten_pegel() {
        let db = |v: f32| 20.0 * v.log10();
        // Zwei unkorrelierte Quellen gleicher Leistung: die Wurzel aus der
        // Summe der Quadrate.
        let unkorreliert = |art: Kurve, u: f32| {
            let ein = kurvenwert(art, u);
            let aus = kurvenwert(art, 1.0 - u);
            db((ein * ein + aus * aus).sqrt())
        };
        // Korreliert (zwei Hälften desselben Clips): die Amplituden addieren sich.
        let korreliert = |art: Kurve, u: f32| db(kurvenwert(art, u) + kurvenwert(art, 1.0 - u));

        let nah = |ist: f32, soll: f32, was: &str| {
            assert!(
                (ist - soll).abs() < 0.005,
                "{was}: {ist:.3} dB statt {soll:.3} dB"
            );
        };

        nah(unkorreliert(Kurve::Linear, 0.5), -3.010, "linear, Mitte");
        nah(unkorreliert(Kurve::Linear, 0.25), -2.041, "linear, Viertel");
        nah(
            unkorreliert(Kurve::EqualPower, 0.5),
            0.0,
            "equal power, Mitte",
        );
        nah(
            unkorreliert(Kurve::EqualPower, 0.25),
            0.0,
            "equal power, Viertel",
        );
        // Der Kern dieses Tests: gleich in der Mitte, verschieden am Viertel.
        nah(unkorreliert(Kurve::SKurve, 0.5), -3.010, "S-Kurve, Mitte");
        nah(
            unkorreliert(Kurve::SKurve, 0.25),
            -1.249,
            "S-Kurve, Viertel",
        );

        // Und die Gegenrichtung: für korreliertes Material sind linear und
        // S-Kurve dicht, equal power gibt den +3,01-dB-Buckel.
        nah(korreliert(Kurve::Linear, 0.5), 0.0, "linear korreliert");
        nah(korreliert(Kurve::SKurve, 0.5), 0.0, "S-Kurve korreliert");
        nah(
            korreliert(Kurve::EqualPower, 0.5),
            3.010,
            "equal power korreliert",
        );
    }

    /// Jede der drei Kurven macht mit sich selbst eine dichte Naht.
    ///
    /// „Dicht" heisst je nach Kurve etwas anderes — konstante Leistung bei
    /// equal power, konstante Amplitude bei den beiden anderen —, und genau
    /// deshalb steht hier je Kurve die Grösse, die sie hält. Ein Test, der
    /// für alle drei dieselbe Grösse prüfte, müsste zwei davon durchfallen
    /// lassen.
    #[test]
    fn jede_kurve_ist_mit_sich_selbst_komplementaer() {
        for k in 0..=100 {
            let x = k as f32 / 100.0;
            for art in [Kurve::Linear, Kurve::EqualPower, Kurve::SKurve] {
                let a = kurvenwert(art, x);
                let b = kurvenwert(art, 1.0 - x);
                let mass = match art {
                    Kurve::EqualPower => a * a + b * b,
                    Kurve::Linear | Kurve::SKurve => a + b,
                };
                assert!(
                    (mass - 1.0).abs() < 1e-6,
                    "{art:?} bei x={x}: {mass} statt 1"
                );
            }
            // Und die Enden gehören allen dreien gemeinsam.
            for art in [Kurve::Linear, Kurve::EqualPower, Kurve::SKurve] {
                assert!(kurvenwert(art, 0.0).abs() < 1e-6, "{art:?} bei 0");
                assert!((kurvenwert(art, 1.0) - 1.0).abs() < 1e-6, "{art:?} bei 1");
            }
        }
    }

    #[test]
    fn ohne_wahl_gilt_linear_frei_und_equal_power_ueberlappt() {
        let mass = mass120();
        let mut a = kantenclip(0.0, 4.0, 0.0, 0.0);
        let mut b = kantenclip(3.0, 4.0, 0.0, 0.0);
        a.spur = 0;
        b.spur = 0;
        let frames = (7.0 * mass.je_takt) as usize;
        let clips = [a, b];
        let k = wirksame_fades(&clips, &[], mass, frames, &[true, true]);
        assert_eq!(k[0].0.art, Kurve::Linear, "a links frei");
        assert_eq!(k[0].1.art, Kurve::EqualPower, "a rechts ueberlappt");
        assert_eq!(k[1].0.art, Kurve::EqualPower, "b links ueberlappt");
        assert_eq!(k[1].1.art, Kurve::Linear, "b rechts frei");
    }

    /// Die Kurve der Überblendung kommt vom späteren Clip und gilt für
    /// beide Kanten der Naht.
    ///
    /// Dass sie für beide gilt, ist keine Bequemlichkeit. `g_A` und
    /// `g_B` ergänzen sich nur, wenn sie dieselbe Formel mit `x` und `1−x`
    /// sind; zwei verschiedene Familien an einer Naht ergäben je nach Paar
    /// ein Loch oder einen Buckel.
    #[test]
    fn die_ueberblendkurve_gehoert_dem_spaeteren_clip() {
        let mass = mass120();
        let mut a = kantenclip(0.0, 4.0, 0.0, 0.0);
        let mut b = kantenclip(3.0, 4.0, 0.0, 0.0);
        a.spur = 0;
        b.spur = 0;
        // Die Wahl des früheren darf an der Naht nichts ausrichten.
        a.ausblend_kurve = Some(Kurve::Linear);
        b.einblend_kurve = Some(Kurve::SKurve);
        let frames = (7.0 * mass.je_takt) as usize;
        let clips = [a, b];
        let k = wirksame_fades(&clips, &[], mass, frames, &[true, true]);
        assert_eq!(
            k[0].1.art,
            Kurve::SKurve,
            "der fruehere sieht die des spaeteren"
        );
        assert_eq!(k[1].0.art, Kurve::SKurve, "und der spaetere seine eigene");
        // Auseinandergezogen gilt die des früheren wieder.
        let mut c = clips[1].clone();
        c.start_takt = 5.0;
        let getrennt = [clips[0].clone(), c];
        let k2 = wirksame_fades(&getrennt, &[], mass, frames, &[true, true]);
        assert_eq!(k2[0].1.art, Kurve::Linear, "jetzt gilt seine eigene Wahl");
    }

    /// Eine gewählte Kurve an einer freien Kante wirkt auch dort.
    #[test]
    fn die_freie_kante_nimmt_ihre_gewaehlte_kurve() {
        let mass = mass120();
        let mut c = kantenclip(0.0, 4.0, 1.0, 1.0);
        c.einblend_kurve = Some(Kurve::EqualPower);
        c.ausblend_kurve = Some(Kurve::SKurve);
        let frames = (4.0 * mass.je_takt) as usize;
        let clips = [c];
        let k = wirksame_fades(&clips, &[], mass, frames, &[true]);
        assert_eq!(k[0].0.art, Kurve::EqualPower);
        assert_eq!(k[0].1.art, Kurve::SKurve);
        // Und die Hüllkurve rechnet damit: nach einem halben Takt der einen
        // Takt langen Einblende steht equal power bei sin(45°) = 0,7071,
        // linear stünde bei 0,5.
        // Die Cliplänge in Samples ist hier `frames` — vier Takte.
        let halb = k[0].0.n / 2;
        let h = huellwert(halb, frames, k[0].0, k[0].1);
        assert!(
            (h - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3,
            "auf halber Einblende steht {h} statt 0,7071"
        );
    }

    /// Der Beleg im gerenderten Ton, nicht in der Formel.
    ///
    /// Zwei Sinusse verschiedener Frequenz (440 und 660 Hz) überlappen sich
    /// einen halben Takt; gemessen wird der Effektivwert im Bounce, also
    /// in genau den Samples, die auch in die WAV geschrieben würden. Der
    /// Bezugswert ist derselbe Puffer an einer Stelle ohne Blende — eine
    /// Zahl gegen sich selbst, damit kein Materialpegel mitgemessen wird.
    #[test]
    fn der_bounce_zeigt_die_drei_kurven_in_dezibel() {
        let ordner = tempordner("kurven-bounce");
        let a = schreib_sinus(&ordner, "k_a.wav", 440.0, 480_000, 48_000);
        let b = schreib_sinus(&ordner, "k_b.wav", 660.0, 480_000, 48_000);

        // 120 bpm: ein Takt sind 96 000 Samples. A liegt auf 0…2, B auf
        // 1,5…3,5 — die Überblendung läuft also über 144 000…192 000.
        let mach = |kurve: Option<Kurve>| Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![
                Clip {
                    pfad: a.clone(),
                    start_takt: 0.0,
                    laenge_takte: 2.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
                Clip {
                    pfad: b.clone(),
                    start_takt: 1.5,
                    laenge_takte: 2.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    // Die Wahl des späteren Clips regiert die Naht.
                    einblend_kurve: kurve,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
            ],
        };

        // Mitte und Viertel der Überblendung, und ein Bezugspunkt weit
        // ausserhalb (tief in A, jenseits der 5-ms-Hülle).
        let bezug_bei = 48_000;
        let viertel_bei = 144_000 + 12_000;
        let mitte_bei = 144_000 + 24_000;
        let fenster = 1_200;

        // Kurve, dann Erwartung am Viertel und in der Mitte, in dB.
        //
        // `None` steht hier bei equal power und nicht bei linear, und das ist die
        // eigentliche Zusicherung dieses Tests.
        let faelle = [
            (None, 0.000, 0.000),
            (Some(Kurve::EqualPower), 0.000, 0.000),
            (Some(Kurve::Linear), -2.041, -3.010),
            (Some(Kurve::SKurve), -1.249, -3.010),
        ];

        for (kurve, soll_viertel, soll_mitte) in faelle {
            let g = rendere(&mach(kurve)).unwrap();
            let bezug = rms(&g.pcm, bezug_bei, fenster);
            let db = |bei: usize| 20.0 * (rms(&g.pcm, bei, fenster) / bezug).log10();
            let (ist_v, ist_m) = (db(viertel_bei), db(mitte_bei));
            // Sichtbar mit `cargo test -- --nocapture`.
            println!("{kurve:?}: Viertel {ist_v:+.3} dB, Mitte {ist_m:+.3} dB");
            assert!(
                (ist_v - soll_viertel).abs() < 0.25,
                "{kurve:?} am Viertel: {ist_v:.3} dB statt {soll_viertel:.3} dB"
            );
            assert!(
                (ist_m - soll_mitte).abs() < 0.25,
                "{kurve:?} in der Mitte: {ist_m:.3} dB statt {soll_mitte:.3} dB"
            );
        }

        // Kontrolle, damit die vier bestandenen Fälle etwas wert sind. Ohne sie
        // könnte die Messung überall dieselbe Zahl liefern und trotzdem grün sein.
        let mit_ep = rendere(&mach(Some(Kurve::EqualPower))).unwrap();
        let mit_lin = rendere(&mach(Some(Kurve::Linear))).unwrap();
        let unterschied = 20.0
            * (rms(&mit_ep.pcm, mitte_bei, fenster) / rms(&mit_lin.pcm, mitte_bei, fenster))
                .log10();
        assert!(
            (unterschied - 3.010).abs() < 0.25,
            "die Kontrolle misst nichts: {unterschied:.3} dB zwischen equal power und linear"
        );
        // Und S-Kurve gegen linear: in der Mitte gleich, am Viertel verschieden.
        let mit_s = rendere(&mach(Some(Kurve::SKurve))).unwrap();
        let mitte_gleich = 20.0
            * (rms(&mit_s.pcm, mitte_bei, fenster) / rms(&mit_lin.pcm, mitte_bei, fenster)).log10();
        let viertel_anders = 20.0
            * (rms(&mit_s.pcm, viertel_bei, fenster) / rms(&mit_lin.pcm, viertel_bei, fenster))
                .log10();
        assert!(
            mitte_gleich.abs() < 0.25,
            "S-Kurve und linear stehen in der Mitte {mitte_gleich:.3} dB auseinander"
        );
        assert!(
            (viertel_anders - 0.792).abs() < 0.25,
            "am Viertel sind es {viertel_anders:.3} dB statt 0,792"
        );
    }

    #[test]
    fn an_der_naht_ist_kein_loch() {
        // Ein halber Takt Überlappung bei 120 bpm: 48000 Samples. Innerhalb
        // dieses Fensters darf kein Sample auf null fallen — genau das wäre
        // die Lücke, die eine falsch gerechnete Naht hinterliesse.
        let ordner = tempordner("naht-loch");
        let g = rendere(&zwei_ueberlappende(&ordner, 0.5, 0.0, 0.0)).unwrap();
        // Clip A endet bei Takt 2 = 192000, B beginnt bei Takt 1,5 = 144000.
        let mut leer = 0;
        let mut kleinstes = f32::MAX;
        for n in 144_000..192_000usize {
            let v = g.pcm[n * 2].abs();
            if v == 0.0 {
                leer += 1;
            }
            if v < kleinstes {
                kleinstes = v;
            }
        }
        assert_eq!(leer, 0, "{leer} stumme Samples mitten in der Überblendung");
        // Und nicht nur „nicht null": Bei gleichem Material und equal power
        // steht in der Mitte 0,5 · 1,414 = 0,707, am Rand 0,5. Unter 0,49
        // dürfte es nirgends fallen.
        assert!(
            kleinstes > 0.49,
            "in der Überblendung fällt der Pegel auf {kleinstes}"
        );
    }

    #[test]
    fn an_der_naht_ist_kein_sprung() {
        // Das ist die eigentliche Prüfung auf das Klicken. Ein Sample Loch mitten in
        // der Überblendung wäre ein Sprung von rund 0,7 — die Leistungsmessung in der
        // Mitte fände ihn nicht, denn sie sieht nur den Mittelwert.
        let ordner = tempordner("naht-sprung");
        let g = rendere(&zwei_ueberlappende(&ordner, 0.5, 0.0, 0.0)).unwrap();
        let groesster = |von: usize, bis: usize| -> f32 {
            let mut max = 0.0f32;
            for n in von..bis {
                let d = (g.pcm[(n + 1) * 2] - g.pcm[n * 2]).abs();
                if d > max {
                    max = d;
                }
            }
            max
        };
        let in_der_huelle = groesster(0, 240);
        let in_der_naht = groesster(144_000, 191_999);
        assert!(
            in_der_naht < in_der_huelle,
            "in der Naht springt es um {in_der_naht}, in der 5-ms-Hülle nur um {in_der_huelle}"
        );
        // Kontrolle: Der Melder muss überhaupt etwas sehen können. Die
        // Hülle springt messbar, sonst verglichen wir zwei Nullen.
        assert!(
            in_der_huelle > 1e-4,
            "die 5-ms-Hülle springt nur um {in_der_huelle} — der Vergleich misst nichts"
        );
    }

    #[test]
    fn eine_handblende_wird_an_einer_ueberlappten_kante_nicht_zusaetzlich_angewandt() {
        // Die Überlappung gewinnt, sie addiert sich nicht. Kein `max` mit der
        // gesetzten Blende: Ein `max` hätte eine Senke — den Bereich, in dem A schon
        // ausblendet, B aber noch nicht eingeblendet ist.
        let ordner = tempordner("naht-handblende");
        let ohne = rendere(&zwei_ueberlappende(&ordner, 0.5, 0.0, 0.0)).unwrap();
        let mit = rendere(&zwei_ueberlappende(&ordner, 0.5, 0.25, 1.0)).unwrap();
        assert_eq!(ohne.frames, mit.frames);
        let anders = ohne
            .pcm
            .iter()
            .zip(&mit.pcm)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(
            anders, 0,
            "{anders} Samples ändern sich, obwohl an beiden Kanten die Überlappung gilt"
        );

        // Kontrolle. An einer freien Kante muss dieselbe Handblende sehr wohl wirken.
        let getrennt_ohne = rendere(&zwei_ueberlappende(&ordner, -1.0, 0.0, 0.0)).unwrap();
        let getrennt_mit = rendere(&zwei_ueberlappende(&ordner, -1.0, 0.0, 1.0)).unwrap();
        let anders_frei = getrennt_ohne
            .pcm
            .iter()
            .zip(&getrennt_mit.pcm)
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            anders_frei > 10_000,
            "ohne Überlappung ändert die Handblende nur {anders_frei} Samples — \
             der Vergleich oben misst nichts"
        );
    }

    #[test]
    fn eine_stumme_spur_ist_kein_ueberblendpartner() {
        // Ein Clip, der gar nicht dekodiert wird, darf auch nicht als Partner zählen.
        let ordner = tempordner("naht-stumm");
        let a = schreib_ton(&ordner, "s_a.wav", 0.5, 480_000, 48_000);
        let b = schreib_ton(&ordner, "s_b.wav", 0.5, 480_000, 48_000);
        // Der Faderfuss zählt wie ein Mute (siehe `klingt`), und über
        // `spuren` lässt er sich einzeln setzen. Beide Clips liegen auf
        // derselben Spur, wenn beide hörbar sind — sonst gäbe es gar keine
        // Überlappung zu prüfen.
        let mach = |b_stumm: bool| Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![
                Spur::default(),
                Spur {
                    stumm: b_stumm,
                    ..Spur::default()
                },
            ],
            clips: vec![
                Clip {
                    pfad: a.clone(),
                    start_takt: 0.0,
                    laenge_takte: 2.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
                Clip {
                    pfad: b.clone(),
                    start_takt: 1.5,
                    laenge_takte: 2.0,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: if b_stumm { 1 } else { 0 },
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
            ],
        };
        // A steht bis kurz vor seinem Ende auf vollem Pegel — nur die
        // 5-ms-Hülle darf ihn senken. Bei 191000 (rund 20 ms vor Schluss)
        // muss also der volle Wert stehen, mal dem Panoramafaktor der Mitte.
        let stumm = rendere(&mach(true)).unwrap();
        let v = stumm.pcm[191_000 * 2];
        assert!(
            (v - 0.5 * MITTE).abs() < 1e-3,
            "A blendet gegen einen stummen Partner: {v} statt {}",
            0.5 * MITTE
        );
        // Kontrolle, und sie wird in der Mitte der Überlappung genommen (Takt 1,75 =
        // 168000). Mit hörbarem Partner stehen dort beide Clips auf 0,7071 ihres Pegels;
        // weil dieses Testmaterial in beiden Clips dasselbe ist, addieren sich die
        // Amplituden zu 1,0 statt zu 0,7071 — der bekannte +3,01-dB-Buckel bei
        // korreliertem Material.
        let laut = rendere(&mach(false)).unwrap();
        let w = laut.pcm[168_000 * 2];
        let ohne = stumm.pcm[168_000 * 2];
        assert!(
            (w - ohne).abs() > 0.1,
            "mit Partner steht dort {w}, ohne {ohne} — die Probe misst nichts"
        );
    }

    // ══ Der Export hat einen Umfang

    /// Eine Fläche mit zwei Clips auf zwei Spuren, vier Takte lang.
    ///
    /// Zwei verschiedene Pegel und zwei verschiedene Stellen — sonst
    /// bewiese ein Ausschnitt nur, dass er irgendetwas enthält, und eine
    /// Stemsumme nur, dass zweimal dasselbe zweimal dasselbe ergibt.
    fn flaeche_zwei_spuren(ordner: &Path) -> Auftrag {
        let a = schreib_ton(ordner, "a.wav", 0.5, 96_000 * 4, 48_000);
        let b = schreib_ton(ordner, "b.wav", 0.25, 96_000 * 4, 48_000);
        let clip = |pfad: PathBuf, start: f64, laenge: f64, spur: usize| Clip {
            pfad,
            start_takt: start,
            laenge_takte: laenge,
            quelle_start_s: 0.0,
            gain: 1.0,
            spur,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        };
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![],
            clips: vec![clip(a, 0.0, 3.0, 0), clip(b, 1.0, 3.0, 1)],
        }
    }

    /// Ein Bereichsexport ist Sample für Sample der Ausschnitt des vollen Exports —
    /// nicht ungefähr, sondern bitgenau. Wer die Clips stattdessen zuschnitte, bekäme
    /// an der Schnittkante eine Blende und hier eine Abweichung.
    #[test]
    fn ein_bereich_ist_bitgenau_der_ausschnitt_des_vollen_exports() {
        let ordner = tempordner("bereich-ausschnitt");
        let a = flaeche_zwei_spuren(&ordner);

        let ganz = rendere(&a).unwrap();
        let teil = rendere_ausschnitt(
            &a,
            Wahl {
                bereich: Some(Bereich {
                    von_takt: 1.0,
                    bis_takt: 3.0,
                }),
                nur_spur: None,
            },
        )
        .unwrap();

        // Zwei Takte bei 120 bpm und 48 kHz: 2 · 96000 Frames.
        assert_eq!(teil.frames, 192_000, "die Länge des Ausschnitts");
        let ab = 96_000 * 2; // Sampleindex von Takt 1 im vollen Puffer
        let anders = teil
            .pcm
            .iter()
            .zip(&ganz.pcm[ab..ab + teil.pcm.len()])
            .filter(|(x, y)| x != y)
            .count();
        assert_eq!(
            anders,
            0,
            "{anders} von {} Samples weichen ab",
            teil.pcm.len()
        );
        // Kontrolle: Um ein Frame versetzt verglichen, muss es sehr
        // wohl auffallen — sonst misst der Vergleich zwei Puffer voller
        // Nullen gegeneinander.
        let versetzt = teil
            .pcm
            .iter()
            .zip(&ganz.pcm[ab + 2..ab + 2 + teil.pcm.len()])
            .filter(|(x, y)| x != y)
            .count();
        assert!(
            versetzt > 0,
            "ein Frame Versatz fällt nicht auf — der Vergleich misst nichts"
        );
    }

    /// Die Quellen haben 44,1 kHz gegen 48 kHz, also rechnet der Lesekopf den Wandlerkern; der
    /// Bereich beginnt mitten in der Fläche (Takt 1), sein Ring beginnt dort neu, und das Ergebnis
    /// darf nie davon abhängen, wo er beginnt.
    #[test]
    fn ein_bereich_ist_auch_bei_ungleicher_rate_bitgenau_der_ausschnitt_des_vollen_exports() {
        let ordner = tempordner("bereich-ausschnitt-rate");
        let mut a = flaeche_zwei_spuren(&ordner);
        for (n, (name, hz)) in [("a44.wav", 330.0f32), ("b44.wav", 523.0)]
            .into_iter()
            .enumerate()
        {
            let pfad = ordner.join(name);
            let pcm: Vec<f32> = (0..44_100 * 8)
                .flat_map(|i| {
                    let s = 0.3 * (std::f32::consts::TAU * hz * i as f32 / 44_100.0).sin();
                    [s, -s]
                })
                .collect();
            schreibe_wav(&pfad, &pcm, 44_100).unwrap();
            a.clips[n].pfad = pfad;
        }

        let ganz = rendere(&a).unwrap();
        let teil = rendere_ausschnitt(
            &a,
            Wahl {
                bereich: Some(Bereich {
                    von_takt: 1.0,
                    bis_takt: 3.0,
                }),
                nur_spur: None,
            },
        )
        .unwrap();
        assert_eq!(teil.frames, 192_000, "die Länge des Ausschnitts");
        let ab = 96_000 * 2;
        let anders = teil
            .pcm
            .iter()
            .zip(&ganz.pcm[ab..ab + teil.pcm.len()])
            .filter(|(x, y)| x.to_bits() != y.to_bits())
            .count();
        assert_eq!(
            anders,
            0,
            "{anders} von {} Samples weichen ab",
            teil.pcm.len()
        );
        // Kontrolle: Um ein Frame versetzt fällt es auf, und es klingt etwas.
        let versetzt = teil
            .pcm
            .iter()
            .zip(&ganz.pcm[ab + 2..ab + 2 + teil.pcm.len()])
            .filter(|(x, y)| x.to_bits() != y.to_bits())
            .count();
        assert!(versetzt > 0, "ein Frame Versatz fällt nicht auf");
        assert!(ganz.spitze > 0.2, "Spitze {}", ganz.spitze);
    }

    /// Ein gedehnter Clip liest seine Quelle einmal ganz gedehnt (`Dehnspeicher`, derselbe Dehner wie das Deck): Der
    /// Dehner beginnt nicht am Bereichsanfang neu, und darum braucht der Bereich keinen eigenen Vorlauf — sein erster
    /// Frame ist der des vollen Exports. Beide Richtungen der Klemme (±6,25 %), der Bereich beginnt bei Takt 1,5 in
    /// beiden Clips. Kontrolle: ein Frame Versatz fällt auf, und es klingt etwas.
    #[test]
    fn ein_bereich_mitten_in_gedehnten_clips_ist_bitgenau_der_ausschnitt_des_vollen_exports() {
        let ordner = tempordner("bereich-ausschnitt-gedehnt");
        let mut a = flaeche_zwei_spuren(&ordner);
        a.clips[0].dehnung = 1.0625;
        a.clips[1].dehnung = 0.9375;

        let ganz = rendere(&a).unwrap();
        let teil = rendere_ausschnitt(
            &a,
            Wahl {
                bereich: Some(Bereich {
                    von_takt: 1.5,
                    bis_takt: 3.0,
                }),
                nur_spur: None,
            },
        )
        .unwrap();
        // Anderthalb Takte bei 120 bpm und 48 kHz: 1,5 · 96 000 Frames.
        assert_eq!(teil.frames, 144_000, "die Länge des Ausschnitts");
        let ab = 144_000 * 2; // Sampleindex von Takt 1,5 im vollen Puffer
        let anders = teil
            .pcm
            .iter()
            .zip(&ganz.pcm[ab..ab + teil.pcm.len()])
            .filter(|(x, y)| x.to_bits() != y.to_bits())
            .count();
        assert_eq!(
            anders,
            0,
            "{anders} von {} Samples weichen ab: Der gedehnte Clip beginnt am Bereichsanfang anders",
            teil.pcm.len()
        );
        let versetzt = teil
            .pcm
            .iter()
            .zip(&ganz.pcm[ab + 2..ab + 2 + teil.pcm.len()])
            .filter(|(x, y)| x.to_bits() != y.to_bits())
            .count();
        assert!(versetzt > 0, "ein Frame Versatz fällt nicht auf");
        assert!(
            teil.pcm.iter().any(|s| s.abs() > 0.1),
            "der Bereich ist still"
        );
    }

    /// Der Bounce rechnet 200 ms vor dem Bereich mit und wirft sie weg; was bleibt,
    /// liegt unter 1e-4. Ohne diesen Vorlauf stuende am Bereichsanfang der
    /// Einschwingvorgang eines kalten Filters.
    #[test]
    fn ein_bereich_mit_kette_trifft_den_vollen_export() {
        let ordner = tempordner("bereich-kette");
        let mut a = flaeche_zwei_spuren(&ordner);
        // Zwei Spuren, die erste mit gekilltem Tiefband. Der Ton ist
        // Gleichspannung und liegt damit ganz im Tiefband - der Kill ist
        // gross und eindeutig.
        a.spuren = vec![
            Spur {
                kette: crate::schnitt_kette::Kette {
                    baender: [0.0, 0.5, 0.5],
                    ..crate::schnitt_kette::Kette::default()
                },
                ..Spur::default()
            },
            Spur::default(),
        ];
        let ganz = rendere(&a).unwrap();
        let teil = rendere_ausschnitt(
            &a,
            Wahl {
                bereich: Some(Bereich {
                    von_takt: 1.0,
                    bis_takt: 3.0,
                }),
                nur_spur: None,
            },
        )
        .unwrap();
        assert_eq!(teil.frames, 192_000);
        let ab = 96_000 * 2;
        let mut groesste = 0.0f32;
        for (i, x) in teil.pcm.iter().enumerate() {
            let d = (x - ganz.pcm[ab + i]).abs();
            if d > groesste {
                groesste = d;
            }
        }
        assert!(
            groesste < 1e-4,
            "der Ausschnitt weicht um {groesste} vom vollen Export ab"
        );
        // Kontrolle 1: Die Kette hat ueberhaupt gewirkt - sonst
        // verglichen sich zwei ungefilterte Puffer.
        let mut ohne = a.clone();
        ohne.spuren[0].kette = crate::schnitt_kette::Kette::default();
        let flach = rendere(&ohne).unwrap();
        assert!(
            flach
                .pcm
                .iter()
                .zip(&ganz.pcm)
                .any(|(x, y)| (x - y).abs() > 0.01),
            "der Tiefband-Kill war nicht zu hoeren"
        );
        // Kontrolle 2: Um ein Frame versetzt faellt der Vergleich -
        // sonst maesse er zwei Puffer voller Nullen gegeneinander.
        let mut versetzt = 0.0f32;
        for (i, x) in teil.pcm.iter().enumerate() {
            let d = (x - ganz.pcm[ab + 2 + i]).abs();
            if d > versetzt {
                versetzt = d;
            }
        }
        assert!(
            versetzt > 1e-4,
            "ein Frame Versatz faellt nicht auf - der Vergleich misst nichts"
        );
    }

    /// Die drei Ränder: bei null, genau am Ende, und darüber hinaus.
    #[test]
    fn ein_bereich_an_den_raendern_wird_geklemmt() {
        let ordner = tempordner("bereich-raender");
        let a = flaeche_zwei_spuren(&ordner);
        let ganz = rendere(&a).unwrap();
        assert_eq!(ganz.frames, 96_000 * 4, "die ganze Fläche");

        let hole = |von: f64, bis: f64| {
            rendere_ausschnitt(
                &a,
                Wahl {
                    bereich: Some(Bereich {
                        von_takt: von,
                        bis_takt: bis,
                    }),
                    nur_spur: None,
                },
            )
        };

        // Von 0 bis ans Ende ist der volle Export.
        let voll = hole(0.0, 4.0).unwrap();
        assert_eq!(voll.pcm, ganz.pcm, "0..4 ist nicht die ganze Fläche");

        // Über die Fläche hinaus wird auf sie geklemmt, nicht abgelehnt.
        let drueber = hole(3.0, 99.0).unwrap();
        assert_eq!(drueber.frames, 96_000, "3..99 muss auf 3..4 klemmen");

        // Ganz ausserhalb: null Frames, dieselbe Meldung wie eine leere Fläche.
        assert!(matches!(hole(10.0, 20.0), Err(SchnittFehler::Leer)));
        // Rückwärts ebenso.
        assert!(matches!(hole(3.0, 1.0), Err(SchnittFehler::Leer)));
        // Negativ wird auf 0 geklemmt.
        let vorne = hole(-5.0, 1.0).unwrap();
        assert_eq!(vorne.frames, 96_000, "-5..1 muss auf 0..1 klemmen");
    }

    /// Die Stems ergeben zusammen den Gesamtmix — bei `master_db = 0`, wo der Master
    /// nicht multipliziert, sogar bitgenau.
    #[test]
    fn die_stems_ergeben_zusammen_den_gesamtmix() {
        let ordner = tempordner("stems-summe");
        let a = flaeche_zwei_spuren(&ordner);
        let mix = rendere(&a).unwrap();

        let stem = |s: usize| {
            rendere_ausschnitt(
                &a,
                Wahl {
                    bereich: None,
                    nur_spur: Some(s),
                },
            )
            .unwrap()
        };
        let s0 = stem(0);
        let s1 = stem(1);
        assert_eq!(s0.frames, mix.frames, "ein Stem ist so lang wie die Fläche");

        let mut groesster = 0.0f32;
        for i in 0..mix.pcm.len() {
            let d = (s0.pcm[i] + s1.pcm[i] - mix.pcm[i]).abs();
            if d > groesster {
                groesster = d;
            }
        }
        assert!(
            groesster < 1e-4,
            "die Stemsumme weicht um {groesster} vom Mix ab"
        );

        // Kontrolle: Ein Stem allein reicht nicht — sonst bewiese der
        // Vergleich oben nur, dass die zweite Spur ohnehin still ist.
        let allein = (0..mix.pcm.len())
            .map(|i| (s0.pcm[i] - mix.pcm[i]).abs())
            .fold(0.0f32, f32::max);
        assert!(
            allein > 0.1,
            "Spur 0 allein ist schon der ganze Mix ({allein}) — die Probe misst nichts"
        );

        // Und die Liste der klingenden Spuren nennt genau diese beiden.
        assert_eq!(klingende_spuren(&a), vec![0, 1]);
    }

    /// Neutrales Teilen erhält jeden Stem und die lineare Summe, auch bei vielen Nähten.
    #[test]
    fn geteilte_clips_erhalten_die_stems_und_den_gesamtmix() {
        let ordner = tempordner("stems-split");
        let original = flaeche_zwei_spuren(&ordner);
        let stem = |a: &Auftrag, spur| {
            rendere_ausschnitt(
                a,
                Wahl {
                    bereich: None,
                    nur_spur: Some(spur),
                },
            )
            .expect("Stem")
        };
        let referenz = [stem(&original, 0), stem(&original, 1)];
        let ganz = rendere(&original).expect("Mix");
        for anzahl in [2, 8, 64] {
            let mut stuecke = Vec::new();
            for c in &original.clips {
                for teil in 0..anzahl {
                    let offset = c.laenge_takte * teil as f64 / anzahl as f64;
                    let mut clip = c.clone();
                    clip.start_takt = c.start_takt + offset;
                    clip.laenge_takte = c.laenge_takte / anzahl as f64;
                    clip.quelle_start_s = c.quelle_start_s + offset * 240.0 / original.tempo;
                    let beschreibung = Beschreibung {
                        quelle_start_s: clip.quelle_start_s,
                        gain: clip.gain,
                        dehnung: clip.dehnung,
                        polaritaet: false,
                        versatz_ms: 0.0,
                        tonhoehe_halbtoene: 0.0,
                        tonhoehe_modus: TonhoeheModus::Geschwindigkeit,
                    };
                    stuecke.push(Stueck {
                        clip,
                        beschreibung: Some(beschreibung),
                    });
                }
            }
            let mut geteilt = flaeche_zwei_spuren(&ordner);
            // Die Kontrolle behält die alten Außenhüllen an jeder neuen Kante.
            geteilt.clips = stuecke.iter().map(|s| s.clip.clone()).collect();
            let mutant = stem(&geteilt, 0);
            assert!(
                mutant
                    .pcm
                    .iter()
                    .zip(&referenz[0].pcm)
                    .any(|(x, y)| (x - y).abs() > 0.01),
                "Ohne Nahtvertrag bleibt das Pegelloch unsichtbar"
            );
            geteilt.clips = lege_ketten_zusammen(stuecke, original.tempo);
            for (spur, erwartet) in referenz.iter().enumerate() {
                let ist = stem(&geteilt, spur);
                assert_eq!(ist.frames, erwartet.frames);
                assert_eq!(
                    ist.pcm, erwartet.pcm,
                    "{anzahl} Teile, Spur {spur}: Stem verändert"
                );
            }
            let mix = rendere(&geteilt).expect("geteilter Mix");
            assert_eq!(mix.pcm, ganz.pcm, "{anzahl} Teile verändern die Summe");
        }
    }

    /// Ein Stem trägt den Master nicht: Mit `master_db = −6` sind die Stems
    /// bitgleich denen bei 0 dB, der Mix ist um den Faktor leiser, und `(Stem 0 +
    /// Stem 1) · Faktor` ergibt den Mix bitgleich.
    #[test]
    fn ein_stem_traegt_den_summenregler_nicht_der_mix_schon() {
        let ordner = tempordner("stems-master");
        let ohne = flaeche_zwei_spuren(&ordner);
        let mut mit = flaeche_zwei_spuren(&ordner);
        mit.master_db = -6.0;
        let faktor = db_zu_linear_bounce(-6.0);
        let stem = |a: &Auftrag, s: usize| {
            rendere_ausschnitt(
                a,
                Wahl {
                    bereich: None,
                    nur_spur: Some(s),
                },
            )
            .unwrap()
        };
        let (s0_ohne, s1_ohne) = (stem(&ohne, 0), stem(&ohne, 1));
        let (s0_mit, s1_mit) = (stem(&mit, 0), stem(&mit, 1));
        assert_eq!(s0_mit.pcm, s0_ohne.pcm, "Stem 0 trägt den Summenregler");
        assert_eq!(s1_mit.pcm, s1_ohne.pcm, "Stem 1 trägt den Summenregler");
        assert_eq!(
            s0_mit.spitze.to_bits(),
            s0_ohne.spitze.to_bits(),
            "die gemeldete Spitze eines Stems ist die ohne Master"
        );

        let mix = rendere(&mit).unwrap();
        for i in 0..mix.pcm.len() {
            let erwartet = (s0_mit.pcm[i] + s1_mit.pcm[i]) * faktor;
            assert_eq!(
                mix.pcm[i].to_bits(),
                erwartet.to_bits(),
                "Sample {i}: Stems mal Summenregler ist nicht der Mix"
            );
        }

        // Kontrolle: Der Master wirkt am Mix wirklich — sonst bewiese die
        // Gleichheit der Stems oben nur, dass der Regler nirgends wirkt.
        let mix_ohne = rendere(&ohne).unwrap();
        assert!(
            (mix.spitze / mix_ohne.spitze - faktor).abs() < 1e-6,
            "der Mix trägt den Summenregler nicht: {} gegen {}",
            mix.spitze,
            mix_ohne.spitze
        );
        assert!(
            mix.pcm != mix_ohne.pcm,
            "−6 dB haben am Mix nichts geändert"
        );
    }

    /// Eine stumme Spur bekommt keinen Stem — keine Datei voller Nullen.
    #[test]
    fn eine_stumme_spur_steht_nicht_in_der_stemliste() {
        let ordner = tempordner("stems-stumm");
        let mut a = flaeche_zwei_spuren(&ordner);
        a.spuren = vec![
            Spur::default(),
            Spur {
                stumm: true,
                ..Spur::default()
            },
        ];
        assert_eq!(klingende_spuren(&a), vec![0]);
        // Kontrolle: ohne den Schalter sind es wieder zwei.
        a.spuren[1].stumm = false;
        assert_eq!(klingende_spuren(&a), vec![0, 1]);
    }

    /// Der Anteil steigt und endet bei genau 1,0.
    #[test]
    fn der_fortschritt_steigt_und_endet_bei_eins() {
        let ordner = tempordner("fortschritt");
        let a = flaeche_zwei_spuren(&ordner);
        let mut schritte: Vec<f32> = Vec::new();
        let bestand = Quellenbestand::halte(&a, &mut || false).unwrap();
        rendere_teil_mit_quelllimit(
            &a,
            Wahl::GANZ,
            bestand.zugriff(usize::MAX),
            &mut || false,
            &mut |x| schritte.push(x),
        )
        .unwrap();

        // Zwei hörbare Clips: 0,0 · 0,5 · 1,0.
        assert_eq!(schritte.len(), 3, "gemeldet wurde {schritte:?}");
        assert!(
            schritte.windows(2).all(|p| p[1] > p[0]),
            "nicht monoton: {schritte:?}"
        );
        assert_eq!(schritte.last().copied(), Some(1.0));
    }

    /// FLAC schreiben, mit symphonia zurücklesen und gegen den Puffer halten.
    #[test]
    fn ein_flac_export_liest_sich_wie_der_puffer_zurueck() {
        let ordner = tempordner("flac-rundlauf");
        let a = flaeche_zwei_spuren(&ordner);
        let g = rendere(&a).unwrap();

        let wav = ordner.join("export.wav");
        let flac = ordner.join("export.flac");
        schreibe_datei(&wav, &g.pcm, 48_000, Format::Wav).unwrap();
        schreibe_datei(&flac, &g.pcm, 48_000, Format::Flac).unwrap();

        assert_eq!(Format::Wav.endung(), "wav");
        assert_eq!(Format::Flac.endung(), "flac");
        // `fLaC` steht am Anfang jeder FLAC-Datei.
        let kopf = std::fs::read(&flac).unwrap();
        assert_eq!(&kopf[..4], b"fLaC", "kein FLAC-Kopf");

        let zurueck = decode::lade(&flac).expect("die FLAC liess sich nicht lesen");
        assert_eq!(zurueck.abtastrate(), 48_000);
        assert_eq!(zurueck.frames(), g.frames, "die FLAC ist anders lang");

        // Ein LSB von 24 Bit, so es misst — mehr kann eine Ganzzahlwandlung nicht
        // halten.
        let grenze = 1.0 / 8_388_608.0;
        let mut groesster = 0.0f32;
        for i in 0..zurueck.frames() {
            let (l, r) = zurueck.frame(i);
            let d = (l - g.pcm[i * 2]).abs().max((r - g.pcm[i * 2 + 1]).abs());
            if d > groesster {
                groesster = d;
            }
        }
        assert!(
            groesster <= grenze,
            "die FLAC weicht um {groesster} ab, erlaubt sind {grenze}"
        );
        // Kontrolle: Der Vergleich muss auch danebenliegen können.
        // Bei Frame 96000 beginnt die zweite Spur, dort steht ein anderer
        // Wert als am Anfang — läge die Fläche überall gleich, bewiese der
        // Rundlauf oben nichts.
        let (l0, _) = zurueck.frame(96_000);
        assert!(
            (l0 - g.pcm[0]).abs() > grenze,
            "die Fläche ist überall gleich — der Vergleich misst nichts"
        );
    }

    /// Ein Cue-Sheet ist entweder ganz richtig oder schlechter als eine Textzeile.
    #[test]
    fn das_cue_sheet_steht_wort_fuer_wort() {
        let marken = vec![
            Marke {
                takt: 2.0,
                name: "Drop".to_string(),
            },
            Marke {
                takt: 0.0,
                name: "Intro".to_string(),
            },
        ];
        // 120 bpm: ein Takt sind zwei Sekunden, Takt 2 also 00:04:00.
        let t = cue_text("mix.wav", "Mix", &marken, None, 120.0);
        let erwartet = concat!(
            "FILE \"mix.wav\" WAVE\r\n",
            "  TRACK 01 AUDIO\r\n",
            "    TITLE \"Intro\"\r\n",
            "    INDEX 01 00:00:00\r\n",
            "  TRACK 02 AUDIO\r\n",
            "    TITLE \"Drop\"\r\n",
            "    INDEX 01 00:04:00\r\n",
        );
        assert_eq!(t, erwartet, "gebaut wurde:\n{t}");
    }

    /// Ohne Marke am Anfang wird eine vorangestellt — ein Cue-Sheet ohne
    /// `TRACK 01` bei `00:00:00` liest kein Brennprogramm.
    #[test]
    fn ein_cue_sheet_faengt_immer_bei_null_an() {
        let marken = vec![Marke {
            takt: 1.0,
            name: String::new(),
        }];
        let t = cue_text("mix.wav", "Mix", &marken, None, 120.0);
        assert!(
            t.contains("TRACK 01 AUDIO\r\n    TITLE \"Mix\"\r\n    INDEX 01 00:00:00"),
            "{t}"
        );
        // Der leere Markenname wird zu „Ohne Namen", nicht zu `TITLE ""`.
        assert!(t.contains("TITLE \"Ohne Namen\""), "{t}");
        assert!(
            t.contains("INDEX 01 00:02:00"),
            "Takt 1 sind zwei Sekunden: {t}"
        );
        // Ganz ohne Marken bleibt genau ein Eintrag stehen.
        let leer = cue_text("mix.wav", "Mix", &[], None, 120.0);
        assert_eq!(leer.matches("TRACK ").count(), 1, "{leer}");
    }

    /// Der Bereich verschiebt die Marken mit — und wirft weg, was
    /// ausserhalb liegt.
    #[test]
    fn das_cue_sheet_zaehlt_ab_dem_bereichsanfang() {
        let marken = vec![
            Marke {
                takt: 0.5,
                name: "davor".to_string(),
            },
            Marke {
                takt: 1.0,
                name: "Anfang".to_string(),
            },
            Marke {
                takt: 2.0,
                name: "Mitte".to_string(),
            },
            Marke {
                takt: 9.0,
                name: "dahinter".to_string(),
            },
        ];
        let b = Some(Bereich {
            von_takt: 1.0,
            bis_takt: 3.0,
        });
        let t = cue_text("aus.wav", "Aus", &marken, b, 120.0);
        assert!(
            !t.contains("davor"),
            "eine Marke vor dem Bereich steht drin: {t}"
        );
        assert!(
            !t.contains("dahinter"),
            "eine Marke hinter dem Bereich steht drin: {t}"
        );
        assert_eq!(t.matches("TRACK ").count(), 2, "{t}");
        // „Anfang" liegt auf der Bereichsgrenze und damit bei 00:00:00 —
        // es wird also keine zusätzliche Marke vorangestellt.
        assert!(
            t.contains("TITLE \"Anfang\"\r\n    INDEX 01 00:00:00"),
            "{t}"
        );
        // „Mitte" liegt einen Takt später: zwei Sekunden.
        assert!(
            t.contains("TITLE \"Mitte\"\r\n    INDEX 01 00:02:00"),
            "{t}"
        );
    }

    /// CD-Frames zu 1/75 s, nicht Millisekunden — die Einheit des Formats.
    #[test]
    fn cue_zeiten_rechnen_in_cd_frames() {
        assert_eq!(cue_zeit(0.0), "00:00:00");
        // Eine Sekunde sind 75 CD-Frames, also der nächste Sekundenschritt.
        assert_eq!(cue_zeit(1.0), "00:01:00");
        // 1/75 s ist genau eine CD-Frame.
        assert_eq!(cue_zeit(1.0 / 75.0), "00:00:01");
        // Eine halbe Sekunde sind 37,5 → gerundet 38 Frames.
        assert_eq!(cue_zeit(0.5), "00:00:38");
        assert_eq!(cue_zeit(61.0), "01:01:00");
        // Über 99 Minuten läuft es weiter, statt umzubrechen.
        assert_eq!(cue_zeit(6000.0), "100:00:00");
        // Unsinn wird zu null, nicht zu einer Panik.
        assert_eq!(cue_zeit(f64::NAN), "00:00:00");
        assert_eq!(cue_zeit(-3.0), "00:00:00");
    }

    // Das Referenzsignal ist `schreib_sinus` von oben — ein Sinus mit
    // Amplitude 0,5. Eine zweite Fassung daneben waere eine zweite Wahrheit
    // ueber dasselbe Testmaterial; die Schwellen unten sind auf diese
    // Amplitude gerechnet.

    /// Ein Slice: Quelle, Lage, Laenge — und die Quellstelle liegt auf der
    /// Flaechenstelle. Bei 120 BPM ist ein Takt zwei Sekunden.
    fn slice(pfad: &Path, start_takt: f64, bis_takt: f64, kurve: Option<Kurve>) -> Clip {
        Clip {
            pfad: pfad.to_path_buf(),
            start_takt,
            laenge_takte: bis_takt - start_takt,
            quelle_start_s: start_takt * 2.0,
            gain: 1.0,
            spur: 0,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: kurve,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        }
    }

    /// Die groesste Abweichung zweier Bounces, Sample fuer Sample.
    fn groesste_abweichung(a: &[f32], b: &[f32]) -> f32 {
        assert_eq!(a.len(), b.len(), "die Bounces sind verschieden lang");
        a.iter()
            .zip(b.iter())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max)
    }

    /// Die groesste Differenz zweier benachbarter Samples (linker Kanal).
    fn groesster_nachbarschritt(pcm: &[f32]) -> f32 {
        let mut groesst = 0.0f32;
        let frames = pcm.len() / 2;
        for i in 1..frames {
            let d = (pcm[i * 2] - pcm[(i - 1) * 2]).abs();
            if d > groesst {
                groesst = d;
            }
        }
        groesst
    }

    fn auftrag_b(clips: Vec<Clip>, rate: u32) -> Auftrag {
        Auftrag {
            tempo: 120.0,
            abtastrate: rate,
            clips,
            spuren: Vec::new(),
            master_db: 0.0,
        }
    }

    #[test]
    fn neutrale_slices_ergeben_mit_crossfade_wieder_das_original() {
        // Vier Slices zu je einem Viertel Takt, jeder um 10 ms in seinen Vorgaenger
        // hinein, Kurve linear — dort spielen beide Clips dieselbe Quellstelle, und
        // `g_A + g_B = 1` macht daraus wieder genau das Original. Die beiden AEUSSEREN
        // Kanten sind dieselben wie beim ganzen Clip, also gleicht sich der ganze Puffer.
        let ordner = tempordner("rekombination");
        let rate = 48_000u32;
        let frames = 2 * rate as usize;
        let quelle = schreib_sinus(&ordner, "referenz.wav", 1000.0, frames, rate);

        let ganz =
            rendere(&auftrag_b(vec![slice(&quelle, 0.0, 1.0, None)], rate)).expect("Referenz");

        // 10 ms sind bei 120 BPM 1/200 Takt.
        let u = 0.010 / 2.0;
        let mut clips = Vec::new();
        for i in 0..4 {
            let von = if i == 0 { 0.0 } else { i as f64 * 0.25 - u };
            clips.push(slice(
                &quelle,
                von,
                (i + 1) as f64 * 0.25,
                Some(Kurve::Linear),
            ));
        }
        let mit = rendere(&auftrag_b(clips, rate)).expect("Slices mit Crossfade");

        let weg = groesste_abweichung(&ganz.pcm, &mit.pcm);
        assert!(
            weg < 1e-4,
            "die Rekombination weicht um {weg} vom Original ab"
        );

        let stumpf: Vec<Clip> = (0..4)
            .map(|i| slice(&quelle, i as f64 * 0.25, (i + 1) as f64 * 0.25, None))
            .collect();
        let ohne = rendere(&auftrag_b(stumpf, rate)).expect("Slices ohne Crossfade");
        let weg_ohne = groesste_abweichung(&ganz.pcm, &ohne.pcm);
        assert!(
            weg_ohne > 0.3,
            "ohne Crossfade war die Naht schon dicht ({weg_ohne}) - der Test misst nichts"
        );

        // Und was die Naht nicht ist: ein Sprung zwischen zwei Nachbarsamples. Die
        // Huelle zieht beide Seiten auf null, statt sie hart abzuschneiden; gemessen ist
        // der groesste Nachbarschritt ohne Crossfade nicht groesser als mit.
        let schritt_ref = groesster_nachbarschritt(&ganz.pcm);
        assert!(
            groesster_nachbarschritt(&mit.pcm) <= schritt_ref + 1e-4,
            "der Crossfade hat einen Sprung erzeugt"
        );
        assert!(
            groesster_nachbarschritt(&ohne.pcm) <= schritt_ref + 1e-4,
            "die stumpfe Naht erzeugt einen Sprung"
        );
    }

    #[test]
    fn die_beiden_crossfadeformen_klingen_verschieden() {
        // Zwei Formen des Crossfades: linear haelt die Amplitude (Summe 1), gleiche
        // Leistung haelt die Leistung und gibt bei gleichem Inhalt in der Mitte einen
        // Buckel von 1,41.
        let ordner = tempordner("kurvenformen");
        let rate = 48_000u32;
        let frames = 2 * rate as usize;
        let quelle = schreib_sinus(&ordner, "referenz.wav", 1000.0, frames, rate);
        let ganz =
            rendere(&auftrag_b(vec![slice(&quelle, 0.0, 1.0, None)], rate)).expect("Referenz");

        let u = 0.010 / 2.0;
        let bau = |k: Kurve| {
            vec![
                slice(&quelle, 0.0, 0.5, None),
                slice(&quelle, 0.5 - u, 1.0, Some(k)),
            ]
        };
        let linear = rendere(&auftrag_b(bau(Kurve::Linear), rate)).expect("linear");
        let leistung = rendere(&auftrag_b(bau(Kurve::EqualPower), rate)).expect("equalPower");

        assert!(
            groesste_abweichung(&ganz.pcm, &linear.pcm) < 1e-4,
            "linear hat die Amplitude nicht gehalten"
        );
        let weg = groesste_abweichung(&ganz.pcm, &leistung.pcm);
        assert!(
            weg > 0.15,
            "gleiche Leistung sah aus wie linear ({weg}) - dann sind es nicht zwei Formen"
        );
        // Der Buckel liegt bei `sqrt(2)` mal dem Signal, also 0,5 · 0,414.
        assert!(weg < 0.25, "der Buckel ist zu gross: {weg}");
    }

    #[test]
    fn ein_pattern_entsteht_aus_den_einsaetzen() {
        // 120 BPM: ein Takt sind 2 s, ein Sechzehntel 125 ms.
        let m = pattern_aus_einsaetzen(&[0.0, 0.5, 1.0, 1.5], 120.0, 16).expect("Muster");
        let an: Vec<usize> = m
            .iter()
            .enumerate()
            .filter(|(_, x)| **x)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(an, vec![0, 4, 8, 12]);
    }

    #[test]
    fn das_pattern_rundet_auf_den_naechsten_schritt_und_faltet_den_takt() {
        // 3 ms vor der Zaehlzeit gehoert auf die Zaehlzeit, nicht davor.
        let m = pattern_aus_einsaetzen(&[0.497, 2.0, 2.5], 120.0, 16).expect("Muster");
        assert!(m[4], "0,497 s ist nicht auf Schritt 4 gelandet: {m:?}");
        assert!(m[0] && m[4]);
        assert_eq!(m.iter().filter(|&&x| x).count(), 2);
    }

    #[test]
    fn ein_unsinniges_raster_ergibt_kein_pattern() {
        assert!(pattern_aus_einsaetzen(&[0.0], 0.0, 16).is_none());
        assert!(pattern_aus_einsaetzen(&[0.0], f64::NAN, 16).is_none());
        assert!(pattern_aus_einsaetzen(&[0.0], 120.0, 0).is_none());
        assert!(pattern_aus_einsaetzen(&[0.0], 120.0, PATTERN_SCHRITTE_MAX + 1).is_none());
        // Unsinn in den Einsaetzen faellt weg, statt das Muster zu kippen.
        let m = pattern_aus_einsaetzen(&[f64::NAN, -1.0, 0.0], 120.0, 16).expect("Muster");
        assert_eq!(m.iter().filter(|&&x| x).count(), 1);
        assert!(m[0]);
    }

    /// Ein Anführungszeichen im Markennamen zerlegte die Zeile.
    #[test]
    fn cue_namen_tragen_keine_anfuehrungszeichen() {
        assert_eq!(cue_wort("a\"b"), "ab");
        assert_eq!(cue_wort("a\r\nb"), "ab");
        assert_eq!(cue_wort("   "), "Ohne Namen");
        assert_eq!(cue_wort(""), "Ohne Namen");
        assert_eq!(cue_wort("  Drop  "), "Drop");
    }

    /// Der Effektivwert eines Puffers, in dBFS.
    fn rms_dbfs(werte: &[f32]) -> f64 {
        if werte.is_empty() {
            return f64::NEG_INFINITY;
        }
        let summe: f64 = werte.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
        20.0 * (summe / werte.len() as f64).sqrt().log10()
    }

    #[test]
    fn vierundzwanzig_bit_ohne_dither_ist_die_gerundete_float_quelle() {
        let schritt = 1.0f32 / 8_388_608.0;
        let quelle: Vec<f32> = (0..2048)
            .map(|n| (n as f32 * 0.013).sin() * 0.37 + 1e-5)
            .collect();
        let mut gerastert = quelle.clone();
        let gedithert = auf_raster(&mut gerastert, Bitformat::Int24, Dither::Aus, 1);
        assert!(!gedithert, "Dither::Aus darf nicht wuerfeln");
        for (n, (&roh, &fein)) in quelle.iter().zip(&gerastert).enumerate() {
            assert_eq!(fein, (roh / schritt).round() * schritt, "Sample {n}");
        }
        // Kontrolle: Float32 ist gar kein Raster und aendert kein Bit.
        let mut unberuehrt = quelle.clone();
        assert!(!auf_raster(
            &mut unberuehrt,
            Bitformat::Float32,
            Dither::Auto,
            1
        ));
        assert_eq!(unberuehrt, quelle);
    }

    /// TPDF bei 16 Bit: gemessener Rauschteppich, und die Kontrolle zeigt
    /// die Quantisierungsverzerrung, die es beseitigt.
    #[test]
    fn sechzehn_bit_mit_tpdf_rauscht_statt_zu_verzerren() {
        let lsb = 1.0f32 / 32_768.0;
        // −90 dBFS Sinus: Amplitude rund ein LSB. Ohne Dither bleibt davon
        // eine Treppe mit drei Stufen uebrig, mit Dither ein Rauschen.
        let amplitude = 10f32.powf(-90.0 / 20.0);
        let quelle: Vec<f32> = (0..48_000)
            .map(|n| amplitude * (n as f32 * std::f32::consts::TAU * 1000.0 / 48_000.0).sin())
            .collect();

        let mut ohne = quelle.clone();
        auf_raster(&mut ohne, Bitformat::Int16, Dither::Aus, 7);
        let mut mit = quelle.clone();
        assert!(auf_raster(&mut mit, Bitformat::Int16, Dither::Auto, 7));

        let stufen = |werte: &[f32]| {
            werte
                .iter()
                .map(|&x| (x / lsb).round() as i32)
                .collect::<std::collections::HashSet<_>>()
                .len()
        };
        // Die Amplitude ist rund 1,04 LSB. Ohne Dither bleiben davon genau drei Stufen
        // (−1, 0, +1); das TPDF spannt ±1 LSB darüber und macht fünf daraus.
        assert_eq!(stufen(&ohne), 3, "ohne Dither ist es eine Treppe");
        assert_eq!(stufen(&mit), 5, "mit Dither wird daraus Rauschen");

        // Der Rauschteppich eines TPDF-geditherten Quantisierers ist q²/4, also q/2
        // als Effektivwert (Lipshitz/Vanderkooy: q²/12 Quantisierung plus 2·q²/12 Dither).
        // Bei 16 Bit sind das 0,5/32768 und damit −96,3 dBFS.
        let fehler: Vec<f32> = mit.iter().zip(&quelle).map(|(&a, &b)| a - b).collect();
        let teppich = rms_dbfs(&fehler);
        assert!(
            (teppich + 96.3).abs() < 0.5,
            "Rauschteppich {teppich:.2} dBFS statt rund −96,3"
        );

        // Der Kern der Sache, als eigene Messung: Ein Gleichanteil
        // unter einem halben LSB verschwindet ohne Dither vollstaendig und
        // bleibt mit Dither im Mittel erhalten.
        let mut gleich_ohne = vec![0.4 * lsb; 4096];
        auf_raster(&mut gleich_ohne, Bitformat::Int16, Dither::Aus, 3);
        assert!(
            gleich_ohne.iter().all(|&x| x == 0.0),
            "ohne Dither ist er weg"
        );
        let mut gleich_mit = vec![0.4 * lsb; 4096];
        auf_raster(&mut gleich_mit, Bitformat::Int16, Dither::Auto, 3);
        let mittel = gleich_mit.iter().map(|&x| f64::from(x)).sum::<f64>() / 4096.0;
        assert!(
            (mittel / f64::from(lsb) - 0.4).abs() < 0.06,
            "mit Dither traegt der Mittelwert {} LSB",
            mittel / f64::from(lsb)
        );

        // Und derselbe Seed ergibt dieselbe Datei.
        let mut nochmal = quelle.clone();
        auf_raster(&mut nochmal, Bitformat::Int16, Dither::Auto, 7);
        assert_eq!(nochmal, mit);
    }

    /// Mittel und Varianz des Fehlers (`aus − ein`) über die Samples, die `auswahl` wählt — in
    /// Einheiten von LSB und LSB² — und wie viele es sind.
    fn fehlermomente(
        ein: &[f32],
        aus: &[f32],
        schritt: f32,
        auswahl: impl Fn(usize) -> bool,
    ) -> (f64, f64, usize) {
        let (mut n, mut summe, mut quadrate) = (0usize, 0.0f64, 0.0f64);
        for (i, (&e, &a)) in ein.iter().zip(aus).enumerate() {
            if !auswahl(i) {
                continue;
            }
            let f = (f64::from(a) - f64::from(e)) / f64::from(schritt);
            summe += f;
            quadrate += f * f;
            n += 1;
        }
        let mittel = summe / n as f64;
        (mittel, quadrate / n as f64 - mittel * mittel, n)
    }

    /// Das periodische Mischsignal der Prüfung: zwei Töne, auf 16-Bit-Codes gerundet. Gibt die
    /// ganzzahligen Codes zurück (`i32`); sie sind als Vielfache von 2⁻¹⁵ in `f32` exakt.
    fn sechzehn_bit_codes(frames: usize) -> Vec<i32> {
        let tau = std::f64::consts::TAU;
        (0..frames)
            .map(|n| {
                let t = n as f64 / 48_000.0;
                (8_000.0 * (tau * 997.0 * t).sin() + 4_000.0 * (tau * 1_499.0 * t).sin()).round()
                    as i32
            })
            .collect()
    }

    /// Die Fehlermomente sind nur neben dem Raster signalunabhängig.
    ///
    /// Drei Materialien, jedes ein periodisches Mischsignal. Beim Einheitspegel —
    /// 16-Bit-Codes unverändert — liegt jedes Sample auf dem Raster, es wird nichts
    /// gedithert, der Fehler ist bitgleich null.
    #[test]
    fn dither_fehlermomente_sind_nur_neben_dem_raster_signalunabhaengig() {
        let lsb = 1.0f32 / 32_768.0;
        let codes = sechzehn_bit_codes(1 << 19);
        let einheit: Vec<f32> = codes.iter().map(|&k| k as f32 * lsb).collect();
        let halb: Vec<f32> = codes.iter().map(|&k| 0.5 * k as f32 * lsb).collect();
        let gemischt: Vec<f32> = codes
            .iter()
            .enumerate()
            .map(|(n, &k)| {
                let versatz = match n % 3 {
                    0 => 0.0,
                    1 => 0.37,
                    _ => 0.61,
                };
                (k as f32 + versatz) * lsb
            })
            .collect();

        // 1. Einheitspegel: nichts wird gedithert, der Fehler ist null — Bit für Bit.
        let mut aus = einheit.clone();
        assert!(
            !auf_raster(&mut aus, Bitformat::Int16, Dither::Auto, 11),
            "16-Bit-Material bei Einheitspegel liegt auf dem Raster: kein Sample wird gedithert"
        );
        assert!(
            aus.iter()
                .zip(&einheit)
                .all(|(a, e)| a.to_bits() == e.to_bits()),
            "auf dem Raster ist der Fehler genau null"
        );

        // 2. und 3.: neben dem Raster Mittel 0 und Varianz 0,25 LSB², auf dem Raster genau null.
        // Die Masken sagen, welches Sample auf dem Raster liegt — aus der Konstruktion, nicht
        // aus dem Quantisierer.
        let maske_halb: Vec<bool> = codes.iter().map(|k| k % 2 == 0).collect();
        let maske_gemischt: Vec<bool> = (0..codes.len()).map(|n| n % 3 == 0).collect();
        for (name, ein, auf_dem_raster) in [
            ("Faktor 0,5", &halb, &maske_halb),
            ("gemischt", &gemischt, &maske_gemischt),
        ] {
            let mut aus = ein.clone();
            assert!(auf_raster(&mut aus, Bitformat::Int16, Dither::Auto, 11));
            // Auf dem Raster: genau null.
            let abweichend = (0..ein.len())
                .filter(|&n| auf_dem_raster[n] && aus[n].to_bits() != ein[n].to_bits())
                .count();
            assert_eq!(
                abweichend, 0,
                "{name}: ein Sample auf dem Raster wurde verändert"
            );
            // Neben dem Raster: Mittel und Varianz.
            let (mittel, varianz, n) = fehlermomente(ein, &aus, lsb, |i| !auf_dem_raster[i]);
            assert!(
                n > 200_000,
                "{name}: zu wenige Samples neben dem Raster: {n}"
            );
            assert!(
                mittel.abs() < 0.01,
                "{name}: Fehlermittel {mittel:.5} LSB neben dem Raster, erwartet 0"
            );
            assert!(
                (varianz / 0.25 - 1.0).abs() < 0.02,
                "{name}: Fehlervarianz {varianz:.5} LSB² neben dem Raster, erwartet 0,25"
            );
            // Und über den ganzen Puffer ist es die Varianz mal dem Anteil neben dem Raster —
            // das ist die Signalabhängigkeit, benannt.
            let (_, gesamt, alle) = fehlermomente(ein, &aus, lsb, |_| true);
            let anteil = n as f64 / alle as f64;
            assert!(
                (gesamt / (0.25 * anteil) - 1.0).abs() < 0.02,
                "{name}: Gesamtvarianz {gesamt:.5} LSB² statt 0,25 · {anteil:.4}"
            );
        }
    }

    /// Ein 997-Hz-Sinus bei −3 und bei −20 dBFS, Float32, nach 24 Bit mit TPDF.
    ///
    /// Die Mantisse eines `f32` hat 24 Bit: Ab 0,5 (−6 dBFS) ist der Abstand zweier Zahlen 2⁻²⁴ —
    /// halb so gross wie das 24-Bit-Raster 2⁻²³, also doppelt so fein —, und jedes zweite
    /// Sample liegt auf dem Raster und bekommt keinen Dither; zwischen 0,25 und 0,5 jedes
    /// vierte, und so fort. Die Fehlerleistung ist rund `0,25 LSB² · (Anteil neben dem Raster)` —
    /// mit einem Zuschlag nach oben, dessen Ursache an der Prüfung unten steht —, und der Anteil
    /// wächst mit sinkendem Pegel gegen 1.
    #[test]
    fn dither_float_nach_24_bit_haengt_um_hoechstens_3_db_vom_pegel_ab() {
        let n = 1usize << 19;
        let tau = std::f64::consts::TAU;
        let sinus = |dbfs: f64| -> Vec<f32> {
            let a = 10f64.powf(dbfs / 20.0);
            (0..n)
                .map(|i| (a * (tau * 997.0 * i as f64 / 48_000.0).sin()) as f32)
                .collect()
        };
        // Wie viel der Samples neben dem Raster liegt (nur dann entsteht ein Fehler).
        let anteil_daneben = |ein: &[f32], schritt: f32| -> f64 {
            ein.iter()
                .filter(|&&x| {
                    let s = x / schritt;
                    s != s.round()
                })
                .count() as f64
                / ein.len() as f64
        };
        let lsb24 = 1.0f32 / 8_388_608.0;
        let lsb16 = 1.0f32 / 32_768.0;
        let mut leistung = Vec::new();
        for dbfs in [-3.0f64, -20.0] {
            let ein = sinus(dbfs);
            let mut aus = ein.clone();
            assert!(auf_raster(&mut aus, Bitformat::Int24, Dither::Auto, 5));
            let (mittel, _, _) = fehlermomente(&ein, &aus, lsb24, |_| true);
            // Fehlerleistung in LSB² (Mittel des Quadrats, nicht die Varianz um das Mittel).
            let p = ein
                .iter()
                .zip(&aus)
                .map(|(&e, &a)| ((f64::from(a) - f64::from(e)) / f64::from(lsb24)).powi(2))
                .sum::<f64>()
                / n as f64;
            let daneben = anteil_daneben(&ein, lsb24);
            // Das Mittel getrennt nach dem Vorzeichen des Samples (siehe unten).
            let mittel_je_vorzeichen = |positiv: bool| {
                let (mut n, mut s) = (0usize, 0.0f64);
                for (&e, &a) in ein.iter().zip(&aus) {
                    if (e > 0.0) == positiv && e != 0.0 {
                        s += (f64::from(a) - f64::from(e)) / f64::from(lsb24);
                        n += 1;
                    }
                }
                s / n as f64
            };
            let (mittel_plus, mittel_minus) =
                (mittel_je_vorzeichen(true), mittel_je_vorzeichen(false));
            eprintln!(
                "24 Bit, {dbfs} dBFS: Fehlerleistung {p:.5} LSB² = {:.2} dBFS, Anteil neben dem \
                 Raster {daneben:.4}, 0,25 · Anteil = {:.5} (Verhältnis {:.4}), Fehlermittel \
                 {mittel:.5} LSB, bei positiven Samples {mittel_plus:.5}, bei negativen \
                 {mittel_minus:.5}",
                10.0 * (p * f64::from(lsb24).powi(2)).log10(),
                0.25 * daneben,
                p / (0.25 * daneben)
            );
            // Gebunden an die Erklärung — Fehlerleistung = q²/4 · (Anteil neben dem Raster) —,
            // mit einem Zuschlag nach oben, der eine Ursache und eine Grenze hat: Die Summe aus
            // Sample und Dither wird in `f32` gerechnet und dabei auf dessen Raster gerundet.
            assert!(
                p >= 0.25 * daneben * 0.98 && p <= 0.25 * daneben * 1.30,
                "{dbfs} dBFS: Fehlerleistung {p:.5} LSB² statt 0,25 · {daneben:.4} (−2 % bis +30 %)"
            );
            assert!(
                mittel.abs() < 0.01,
                "{dbfs} dBFS: Fehlermittel {mittel:.5} LSB, erwartet 0"
            );
            // Das Vorzeichenmittel gehört ausdrücklich geprüft: Über den ganzen Puffer heben sich
            // +0,097 und −0,097 auf (Gesamtmittel −0,00004), die Prüfung oben sieht es nicht. Der
            // Höchstwert je Sample ist 0,25 (|x| ≥ 0,5), über einen Sinus gemittelt weniger.
            assert!(
                mittel_plus.abs() < 0.11 && mittel_minus.abs() < 0.11,
                "{dbfs} dBFS: Vorzeichenmittel {mittel_plus:.5} / {mittel_minus:.5} LSB, Grenze 0,11"
            );
            leistung.push((dbfs, p, daneben));
        }
        let (_, p_laut, daneben_laut) = leistung[0];
        let (_, p_leise, daneben_leise) = leistung[1];
        // Die Richtung: leiser heisst mehr neben dem Raster und mehr Rauschen.
        assert!(daneben_leise > daneben_laut && p_leise > p_laut);
        let unterschied = 10.0 * (p_leise / p_laut).log10();
        assert!(
            unterschied <= 3.0,
            "der Rauschteppich unterscheidet sich um {unterschied:.2} dB (−20 gegen −3 dBFS), Grenze 3 dB"
        );
        // Die schärfere, gerechnete Obergrenze: 2,04 dB (alle Samples in [0,5; 1), siehe oben).
        assert!(
            unterschied <= 2.05,
            "der Rauschteppich unterscheidet sich um {unterschied:.2} dB — mehr als die gerechnete \
             Obergrenze von 2,04 dB"
        );
        // Und er ist nicht null: Die Signalabhängigkeit ist da (sonst wäre die Kontrolle leer).
        assert!(
            unterschied > 0.5,
            "der Unterschied ist {unterschied:.2} dB — dann gäbe es den Effekt nicht"
        );
        // Der Rauschteppich in dBFS: q/2 bei 24 Bit sind −144,5 dBFS (bei vollem Anteil neben dem
        // Raster), der laute Pegel liegt darunter.
        let teppich = |p: f64| 10.0 * (p * f64::from(lsb24).powi(2)).log10();
        assert!(
            (teppich(p_leise) + 144.5).abs() < 0.5,
            "leise: {:.2} dBFS",
            teppich(p_leise)
        );
        assert!(
            teppich(p_laut) < teppich(p_leise),
            "laut: {:.2} dBFS",
            teppich(p_laut)
        );

        // 16 Bit: Float32 trifft das Raster nur zufällig — der Effekt ist dort nicht vorhanden.
        let ein = sinus(-3.0);
        assert!(
            anteil_daneben(&ein, lsb16) > 0.995,
            "16 Bit: Float32-Material liegt fast nie auf dem Raster"
        );
    }

    #[test]
    fn resampling_haelt_laenge_und_pegel() {
        let rein: Vec<f32> = (0..48_000)
            .flat_map(|n| {
                let x = 0.5 * (n as f32 * std::f32::consts::TAU * 1000.0 / 48_000.0).sin();
                [x, x]
            })
            .collect();
        let raus = wandle_rate(&rein, 48_000, 44_100);
        assert_eq!(raus.len() / 2, 44_100, "eine Sekunde bleibt eine Sekunde");
        // Der Pegel eines 1-kHz-Tons: ±0,1 dB. Die ersten und letzten 100
        // Frames bleiben aussen vor — dort schwingt der Tiefpass ein.
        let mitte = &raus[200..(raus.len() - 200)];
        let soll = rms_dbfs(&rein[200..(rein.len() - 200)]);
        let ist = rms_dbfs(mitte);
        assert!(
            (ist - soll).abs() < 0.1,
            "1 kHz: {ist:.3} dBFS gegen {soll:.3} dBFS"
        );
        // Kontrolle: gleiche Rate heisst Bit fuer Bit dieselbe Folge.
        assert_eq!(wandle_rate(&rein, 48_000, 48_000), rein);
        // Und hinauf ist die Laenge ebenso proportional.
        assert_eq!(wandle_rate(&rein, 48_000, 96_000).len() / 2, 96_000);
    }

    #[test]
    fn die_fahne_endet_bei_minus_sechzig_dbfs() {
        let rate = 48_000u32;
        // Ein Abfall, der nach genau 1,0 s unter −60 dBFS liegt.
        let sekunden = 1.0f64;
        let schwanz: Vec<f32> = (0..(3 * rate as usize))
            .flat_map(|n| {
                let t = n as f64 / f64::from(rate);
                let wert = (10f64.powf(-60.0 * t / sekunden / 20.0)) as f32;
                [wert, wert]
            })
            .collect();
        let frames = fahne_laenge(&schwanz, rate);
        let gemessen = frames as f64 / f64::from(rate);
        assert!(
            (gemessen - 1.0).abs() < 0.01,
            "die Fahne endet nach {gemessen:.3} s statt nach 1,0"
        );
        // Stille ist keine Fahne.
        assert_eq!(fahne_laenge(&vec![0.0f32; 2 * rate as usize], rate), 0);
        // Und was nicht verklingt, wird nach zehn Sekunden gedeckelt.
        let ewig = vec![0.5f32; 2 * 20 * rate as usize];
        assert_eq!(fahne_laenge(&ewig, rate), 10 * rate as usize);
    }

    /// Greift der Deckel mitten im Klang, endet die Datei weich: ein Hall von 30 s, der nach zehn erst 20 dB
    /// gefallen ist. Bis acht Sekunden bleibt jedes Bit, danach fällt er ohne Sprung auf genau null.
    /// Kontrollen: Ohne die Blende stünde am letzten Frame noch hörbarer Klang.
    #[test]
    fn eine_gedeckelte_fahne_endet_weich_und_eine_verklungene_bleibt_bitgleich() {
        let rate = 48_000u32;
        let r = rate as usize;
        let hall = |t60: f64, sekunden: usize| -> Vec<f32> {
            (0..sekunden * r)
                .flat_map(|n| {
                    let t = n as f64 / f64::from(rate);
                    let h = 0.1 * 10f64.powf(-60.0 * t / t60 / 20.0);
                    let w = std::f64::consts::TAU * t;
                    [
                        (h * (220.0 * w).cos()) as f32,
                        (h * (331.0 * w).cos()) as f32,
                    ]
                })
                .collect()
        };
        let roh = hall(30.0, 10);
        let mut lang = roh.clone();
        let n = fahne_ausblenden(&mut lang, rate);
        assert_eq!(n, 10 * r);
        let bits = |x: &[f32]| x.iter().map(|w| w.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&lang[..2 * 8 * r]), bits(&roh[..2 * 8 * r]));
        assert_eq!((lang[2 * n - 2].abs(), lang[2 * n - 1].abs()), (0.0, 0.0));
        let ende = |x: &[f32]| {
            x[2 * n - 2 * r / 50..2 * n]
                .iter()
                .fold(0.0f32, |m, w| m.max(w.abs()))
        };
        assert!(
            ende(&roh) > 0.005,
            "Kontrolle: ohne Blende bricht der Hall bei {} ab",
            ende(&roh)
        );
        assert!(ende(&lang) < 1e-4, "die letzten 20 ms: {}", ende(&lang));
        // Kein Knick und kein Sprung: Der grösste Schritt bleibt der des Klangs.
        let schritt = |x: &[f32]| {
            x.as_chunks::<2>()
                .0
                .windows(2)
                .map(|p| (p[1][0] - p[0][0]).abs())
                .fold(0.0f32, f32::max)
        };
        assert!(schritt(&lang[2 * 8 * r..]) <= schritt(&roh[2 * 8 * r..]) * 1.001);
        for mut kurz in [hall(4.0, 10), hall(30.0, 9)] {
            let vorher = kurz.clone();
            assert_eq!(
                fahne_ausblenden(&mut kurz, rate),
                fahne_laenge(&vorher, rate)
            );
            assert_eq!(bits(&kurz), bits(&vorher));
        }
    }

    #[test]
    fn die_namensvorlage_ergibt_die_namen_von_frueher() {
        // Ohne Bereich und ohne Stem: genau der Wunschname.
        assert_eq!(dateiname(NAMENSVORLAGE, "mein-set", None, None), "mein-set");
        assert_eq!(
            dateiname(NAMENSVORLAGE, "mein-set", Some(2), None),
            "mein-set-spur3"
        );
        let b = Bereich {
            von_takt: 8.0,
            bis_takt: 16.5,
        };
        assert_eq!(
            dateiname(NAMENSVORLAGE, "mein-set", None, Some(b)),
            "mein-set-t8-16_50"
        );
        // Eine eigene Vorlage darf die Teile umstellen.
        assert_eq!(
            dateiname("{bereich}_{projekt}", "set", None, Some(b)),
            "-t8-16_50_set"
        );
        // Unbekanntes bleibt stehen und faellt damit auf.
        assert_eq!(
            dateiname("{datum}-{projekt}", "set", None, None),
            "{datum}-set"
        );
    }

    /// Ein Auftrag mit einer echten Quelle — für die Exporttests.
    fn export_auftrag(ordner: &Path, wert: f32, takte: f64) -> Auftrag {
        let pfad = schreib_ton(ordner, "quelle.wav", wert, 48_000 * 4, 48_000);
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: Vec::new(),
            clips: vec![Clip {
                pfad,
                start_takt: 0.0,
                laenge_takte: takte,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
        }
    }

    #[test]
    fn gewaehlte_stems_aendern_den_gesamtmix_nicht() {
        let o = tempordner("spurwahl");
        let ziel = o.pfad().join("export");
        let _ordner = export_ordner_umlenken(ziel.clone());
        let mut auftrag = export_auftrag(o.pfad(), 0.25, 0.25);
        let mut zweiter = auftrag.clips[0].clone();
        zweiter.spur = 1;
        zweiter.gain = 0.5;
        auftrag.clips.push(zweiter);
        let alle = exportiere_mit_abbruch(
            &auftrag,
            &Exportwunsch {
                stems: true,
                ..schlichter_wunsch("alle", &[])
            },
            &mut || false,
            &mut |_| {},
        )
        .unwrap();
        let wahl = [1];
        let eine = exportiere_mit_abbruch(
            &auftrag,
            &Exportwunsch {
                stems: true,
                stem_spuren: Some(&wahl),
                ..schlichter_wunsch("eine", &[])
            },
            &mut || false,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(alle.len(), 3);
        assert_eq!(eine.len(), 2);
        assert_eq!(eine[1].spur, Some(1));
        assert_eq!(
            std::fs::read(&alle[0].pfad).unwrap(),
            std::fs::read(&eine[0].pfad).unwrap()
        );
        assert_eq!(
            std::fs::read(&alle[2].pfad).unwrap(),
            std::fs::read(&eine[1].pfad).unwrap()
        );
    }

    #[test]
    fn volle_platte_beim_wav_und_flac_schuetzt_altziel_und_entfernt_teile() {
        struct Limit;
        impl Drop for Limit {
            fn drop(&mut self) {
                exportplatz::SCHREIBLIMIT.with(|z| z.set(None));
            }
        }
        let o = tempordner("voll-beide");
        let ziel = o.pfad().join("export");
        std::fs::create_dir_all(&ziel).unwrap();
        let _ordner = export_ordner_umlenken(ziel.clone());
        let auftrag = export_auftrag(o.pfad(), 0.25, 0.25);
        let quelle = std::fs::read(&auftrag.clips[0].pfad).unwrap();
        for format in [Format::Wav, Format::Flac] {
            let wunsch = Exportwunsch {
                format,
                ..schlichter_wunsch("mix", &[])
            };
            let alt = ziel.join(format!("mix.{}", format.endung()));
            std::fs::write(&alt, b"alte Fassung").unwrap();
            let _limit = Limit;
            exportplatz::SCHREIBLIMIT.with(|z| z.set(Some(70000)));
            let fehler =
                exportiere_mit_abbruch(&auftrag, &wunsch, &mut || false, &mut |_| {}).unwrap_err();
            assert!(fehler.to_string().contains("[PLATTE_VOLL]"), "{fehler}");
            assert_eq!(std::fs::read(&alt).unwrap(), b"alte Fassung");
            assert_eq!(
                std::fs::read_dir(&ziel).unwrap().count(),
                1,
                "keine eigene Teildatei"
            );
            std::fs::remove_file(&alt).unwrap();
            exportplatz::SCHREIBLIMIT.with(|z| z.set(None));
            let gut =
                exportiere_mit_abbruch(&auftrag, &wunsch, &mut || false, &mut |_| {}).unwrap();
            assert_eq!(gut.len(), 1, "positive Kontrolle ohne Limit");
            std::fs::remove_file(&gut[0].pfad).unwrap();
            // Ohne Familienwunsch kein Manifest: Der Ordner ist danach wieder leer.
            assert!(!exportfamilie::manifest_pfad(&gut[0].pfad).exists());
        }
        assert_eq!(std::fs::read(&auftrag.clips[0].pfad).unwrap(), quelle);
    }

    #[test]
    fn checka_exportkomfort_buendelt_mix_stem_cue_und_erhaelt_pcm() {
        let o = tempordner("checka-exportkomfort");
        let ziel = o.join("schnitte");
        let _umleitung = export_ordner_umlenken(ziel.clone());
        let auftrag = export_auftrag(o.pfad(), 0.25, 0.25);
        let schlicht = schlichter_wunsch("Mix", &[]);
        let alt =
            exportiere_mit_abbruch_wahl(&auftrag, &schlicht, false, &mut || false, &mut |_| {})
                .unwrap();
        assert_eq!(alt[0].pfad, ziel.join("Mix.wav"));
        let original = std::fs::read(&alt[0].pfad).unwrap();
        let wunsch = Exportwunsch {
            wav_info: true,
            ordner_je_export: true,
            familie: false,
            stems: true,
            cue_sheet: true,
            ..schlicht
        };
        let neu = exportiere_mit_abbruch_wahl(&auftrag, &wunsch, false, &mut || false, &mut |_| {})
            .unwrap();
        assert_eq!(neu.len(), 3);
        assert!(
            neu.iter()
                .all(|d| d.pfad.parent() == Some(ziel.join("Mix").as_path()))
        );
        let bytes = std::fs::read(&neu[0].pfad).unwrap();
        assert_eq!(
            &original[8..],
            &bytes[8..original.len()],
            "fmt und Audio bleiben bitgleich"
        );
        assert_eq!(&bytes[original.len()..original.len() + 4], b"LIST");
        let cue = std::fs::read_to_string(&neu[2].pfad).unwrap();
        assert!(cue.contains("FILE \"Mix.wav\" WAVE"));
        assert_eq!(std::fs::read(&alt[0].pfad).unwrap(), original);
        let vorher: Vec<_> = neu
            .iter()
            .map(|d| std::fs::read(&d.pfad).unwrap())
            .collect();
        assert!(
            exportiere_mit_abbruch_wahl(&auftrag, &wunsch, false, &mut || false, &mut |_| {})
                .is_err()
        );
        for (d, bytes) in neu.iter().zip(vorher) {
            assert_eq!(std::fs::read(&d.pfad).unwrap(), bytes);
        }
    }

    #[test]
    fn checka_abbruch_entfernt_nur_eigenen_leeren_exportordner() {
        let o = tempordner("checka-exportabbruch");
        let ziel = o.join("schnitte");
        let _umleitung = export_ordner_umlenken(ziel.clone());
        let auftrag = export_auftrag(o.pfad(), 0.25, 0.25);
        let wunsch = Exportwunsch {
            ordner_je_export: true,
            familie: false,
            ..schlichter_wunsch("Abbruch", &[])
        };
        let abbruch = std::cell::Cell::new(false);
        let e = exportiere_mit_abbruch_wahl(
            &auftrag,
            &wunsch,
            false,
            &mut || abbruch.get(),
            &mut |f| {
                if f.frames > 0 {
                    abbruch.set(true);
                }
            },
        )
        .unwrap_err();
        assert!(
            abbruch.get(),
            "der Schreiber muss wirklich gearbeitet haben"
        );
        assert!(matches!(e, SchnittFehler::Abgebrochen), "{e}");
        assert!(!ziel.join("Abbruch").exists());
        std::fs::create_dir(ziel.join("Abbruch")).unwrap();
        std::fs::write(ziel.join("Abbruch").join("behalten.txt"), b"fremd").unwrap();
        abbruch.set(false);
        let e = exportiere_mit_abbruch_wahl(
            &auftrag,
            &wunsch,
            false,
            &mut || abbruch.get(),
            &mut |f| {
                if f.frames > 0 {
                    abbruch.set(true);
                }
            },
        )
        .unwrap_err();
        assert!(matches!(e, SchnittFehler::Abgebrochen), "{e}");
        assert_eq!(
            std::fs::read(ziel.join("Abbruch").join("behalten.txt")).unwrap(),
            b"fremd"
        );
        assert_eq!(std::fs::read_dir(ziel.join("Abbruch")).unwrap().count(), 1);
    }

    fn schlichter_wunsch<'a>(name: &'a str, marken: &'a [Marke]) -> Exportwunsch<'a> {
        Exportwunsch {
            wav_info: false,
            ordner_je_export: false,
            familie: false,
            name,
            format: Format::Wav,
            bereich: None,
            stems: false,
            stem_spuren: None,
            cue_sheet: false,
            marken,
            zielrate: None,
            bitformat: Bitformat::Float32,
            dither: Dither::Auto,
            dither_seed: 0,
            namensvorlage: None,
            fahne: false,
            mastermix: None,
        }
    }

    #[test]
    fn der_fortschritt_zaehlt_wirklich_geschriebene_frames() {
        let ordner = tempordner("probe-fortschritt");
        let ziel = ordner.pfad().join("schnitte");
        EXPORTORDNER.with(|z| *z.borrow_mut() = Some(ziel.clone()));
        let auftrag = export_auftrag(ordner.pfad(), 0.25, 1.0);
        let mut staende: Vec<Fortschritt> = Vec::new();
        let dateien = exportiere_mit_abbruch(
            &auftrag,
            &schlichter_wunsch("fortschritt", &[]),
            &mut || false,
            &mut |f| staende.push(f),
        )
        .expect("Export");
        EXPORTORDNER.with(|z| *z.borrow_mut() = None);

        let letzter = staende.last().copied().expect("mindestens eine Meldung");
        assert!(letzter.frames_gesamt > 0);
        assert_eq!(
            letzter.frames, letzter.frames_gesamt,
            "am Ende steht alles auf der Platte"
        );
        // 1 Takt bei 120 BPM sind 2 s, also 96 000 Frames.
        assert_eq!(letzter.frames_gesamt, 96_000);
        assert_eq!(dateien.len(), 1);
        // Kontrolle: die Zahl waechst monoton und startet nicht am Ende.
        assert!(staende.iter().any(|f| f.frames == 0));
        assert!(staende.windows(2).all(|w| w[1].frames >= w[0].frames));
    }

    #[test]
    fn ein_abbruch_hinterlaesst_keine_datei_b() {
        let ordner = tempordner("probe-abbruch");
        let ziel = ordner.pfad().join("schnitte");
        EXPORTORDNER.with(|z| *z.borrow_mut() = Some(ziel.clone()));
        let auftrag = export_auftrag(ordner.pfad(), 0.25, 2.0);

        // Erst der gute Fall: so sieht eine fertige Datei aus.
        let gut = exportiere_mit_abbruch(
            &auftrag,
            &schlichter_wunsch("gut", &[]),
            &mut || false,
            &mut |_| {},
        )
        .expect("Export");
        assert!(gut[0].pfad.exists(), "die Kontrolle muss eine Datei haben");

        // Und jetzt der Abbruch, kurz vor dem Schreiben.
        let mut zaehler = 0u32;
        let fehler = exportiere_mit_abbruch(
            &auftrag,
            &schlichter_wunsch("abbruch", &[]),
            &mut || {
                zaehler += 1;
                zaehler > 6
            },
            &mut |_| {},
        )
        .expect_err("der Abbruch muss durchschlagen");
        EXPORTORDNER.with(|z| *z.borrow_mut() = None);
        assert!(matches!(fehler, SchnittFehler::Abgebrochen));
        assert!(
            !ziel.join("abbruch.wav").exists(),
            "der Abbruch hat eine halbe Datei stehen lassen"
        );
    }

    #[test]
    fn ein_schreibfehler_laesst_projekt_und_quelle_unversehrt() {
        let ordner = tempordner("probe-voll");
        let ziel = ordner.pfad().join("schnitte");
        let projektdatei = ordner.pfad().join("projekt.hades.json");
        std::fs::write(&projektdatei, b"{\"schema\":\"hades-project\"}").unwrap();
        let vorher = std::fs::read(&projektdatei).unwrap();
        let auftrag = export_auftrag(ordner.pfad(), 0.25, 1.0);
        let quelle_vorher = std::fs::read(&auftrag.clips[0].pfad).unwrap();

        EXPORTORDNER.with(|z| *z.borrow_mut() = Some(ziel.clone()));
        // Der volle Datenträger: nach 4 KiB geht nichts mehr.
        SCHREIBGRENZE.with(|z| z.set(Some(4096)));
        let fehler = exportiere_mit_abbruch(
            &auftrag,
            &schlichter_wunsch("voll", &[]),
            &mut || false,
            &mut |_| {},
        )
        .expect_err("ein voller Datentraeger muss durchschlagen");
        SCHREIBGRENZE.with(|z| z.set(None));
        EXPORTORDNER.with(|z| *z.borrow_mut() = None);

        assert!(matches!(fehler, SchnittFehler::Datei(_)));
        // Ein ganzer Satz, kein Code.
        assert!(
            fehler.to_string().starts_with("schreiben ging schief"),
            "Meldung: {fehler}"
        );
        assert!(
            !ziel.join("voll.wav").exists(),
            "das Teilergebnis muss weg sein"
        );
        assert_eq!(std::fs::read(&projektdatei).unwrap(), vorher);
        assert_eq!(
            std::fs::read(&auftrag.clips[0].pfad).unwrap(),
            quelle_vorher
        );
    }

    #[test]
    fn bereichsfahne_hat_ohne_kette_keine_spaetere_musik() {
        let ordner = tempordner("fahne-neutral");
        let mut a = export_auftrag(ordner.pfad(), 0.2, 0.25);
        let wahl = Wahl {
            bereich: Some(Bereich {
                von_takt: 0.0,
                bis_takt: 0.25,
            }),
            nur_spur: None,
        };
        let render = |a: &Auftrag, wahl, fahne| {
            let bestand = Quellenbestand::halte(a, &mut || false).unwrap();
            rendere_teil_mit_fahne(
                a,
                wahl,
                fahne,
                bestand.zugriff(usize::MAX),
                &mut || false,
                &mut |_| {},
            )
            .unwrap()
        };
        let vorher = render(&a, wahl, true);
        let mut spaeter = a.clips[0].clone();
        spaeter.start_takt = 0.5;
        spaeter.gain = 0.7;
        a.clips.push(spaeter);
        let nachher = render(&a, wahl, true);
        assert_eq!(vorher.frames, 24000);
        assert_eq!(
            vorher.pcm, nachher.pcm,
            "Spaetere Musik darf keine Fahne sein"
        );
        assert_eq!(nachher.frames, vorher.frames);
        let ohne = render(&a, wahl, false);
        assert_eq!(
            ohne.pcm, nachher.pcm,
            "Neutrale Vorgabe muss bitgleich bleiben"
        );
        let voll = render(&a, Wahl::GANZ, true);
        assert_eq!(voll.frames, 72000);
        assert!(
            voll.pcm[48000 * 2..].iter().any(|v| v.abs() > 0.05),
            "Die Kontrolle braucht den wirklichen spaeteren Clip"
        );
    }

    #[test]
    fn bereichsfahne_erhaelt_denselben_filterzustand_mit_null_eingang() {
        let ordner = tempordner("fahne-filter");
        for rate in [44100, 48000, 96000] {
            let mut a = export_auftrag(ordner.pfad(), 0.2, 1.0);
            a.abtastrate = rate;
            a.spuren.push(Spur {
                kette: crate::schnitt_kette::Kette {
                    filter: -0.85,
                    resonanz: 1.5,
                    ..Default::default()
                },
                ..Default::default()
            });
            let bereich = Bereich {
                von_takt: 0.125,
                bis_takt: 0.25,
            };
            let wahl = Wahl {
                bereich: Some(bereich),
                nur_spur: None,
            };
            let render = |a: &Auftrag, wahl, fahne| {
                let bestand = Quellenbestand::halte(a, &mut || false).unwrap();
                rendere_teil_mit_fahne(
                    a,
                    wahl,
                    fahne,
                    bestand.zugriff(usize::MAX),
                    &mut || false,
                    &mut |_| {},
                )
                .unwrap()
            };
            let kurz = render(&a, wahl, false);
            let mit = render(&a, wahl, true);
            assert!(
                mit.frames > kurz.frames,
                "Ein wirklich angeregter Filter muss ausklingen, rate={rate}"
            );
            assert_eq!(
                &mit.pcm[..kurz.pcm.len()],
                &kurz.pcm,
                "Vor der Grenze bleibt der Inhalt exakt gleich"
            );
            assert!(mit.pcm[kurz.pcm.len()..].iter().any(|v| v.abs() > 0.001));
            // Unabhaengiger Zustand: trockene Originalgeometrie, derselbe Vorlauf,
            // danach ausschliesslich Nullen durch eine fortlaufende Instanz.
            let jt = samples_je_takt(a.tempo, rate).unwrap();
            let von = (bereich.von_takt * jt).round() as usize;
            let bis = (bereich.bis_takt * jt).round() as usize;
            let vor = crate::schnitt_kette::vorlauf_frames(rate).min(von);
            let mut trocken = a.clone();
            trocken.spuren[0].kette = Default::default();
            let roh = render(
                &trocken,
                Wahl {
                    bereich: Some(Bereich {
                        von_takt: (von - vor) as f64 / jt,
                        bis_takt: bereich.bis_takt,
                    }),
                    nur_spur: None,
                },
                false,
            );
            let mut zug = crate::schnitt_kette::Spurzug::neu(&a.spuren[0].kette, rate as f32);
            let mut referenz = Vec::new();
            for (i, frame) in roh.pcm.as_chunks::<2>().0.iter().enumerate() {
                let (l, r) = zug.schritt(frame[0], frame[1]);
                if i >= vor {
                    referenz.extend_from_slice(&[l, r]);
                }
            }
            let mut nullausklang = Vec::new();
            for _ in 0..rate * 10 {
                let (l, r) = zug.schritt(0.0, 0.0);
                nullausklang.extend_from_slice(&[l, r]);
            }
            let n = fahne_laenge(&nullausklang, rate);
            referenz.extend_from_slice(&nullausklang[..n * 2]);
            assert_eq!(
                referenz, mit.pcm,
                "Filter darf an der Naht nicht neu beginnen, rate={rate}, bis={bis}"
            );
            let mut spaeter = a.clips[0].clone();
            spaeter.start_takt = 1.25;
            spaeter.laenge_takte = 0.25;
            a.clips.push(spaeter);
            let mit_spaeter = render(&a, wahl, true);
            assert_eq!(
                mit.pcm, mit_spaeter.pcm,
                "Spaeterer Inhalt muss die echte Fahne unveraendert lassen"
            );
            let bestand = Quellenbestand::halte(&a, &mut || false).unwrap();
            let mut gesehen = 0usize;
            let abbruch = rendere_teil_mit_fahne(
                &a,
                wahl,
                true,
                bestand.zugriff(usize::MAX),
                &mut || {
                    gesehen += 1;
                    gesehen > 20
                },
                &mut |_| {},
            );
            assert!(
                matches!(abbruch, Err(SchnittFehler::Abgebrochen)),
                "Abbruch im erweiterten Lauf wird nicht verschluckt"
            );
        }
    }

    #[test]
    fn bereichsfahne_bilanziert_ergebnis_und_filterkratzpuffer() {
        let (mut a, mut masse) = budget_auftrag(2.0);
        // Die Fahnenprobe braucht eine volle Quelle; kurze neutrale Clips sparen sie.
        a.clips[0].laenge_takte = 1_000.0;
        a.spuren.push(Spur {
            kette: crate::schnitt_kette::Kette {
                filter: -0.5,
                ..Default::default()
            },
            ..Default::default()
        });
        let wahl = Wahl {
            bereich: Some(Bereich {
                von_takt: 0.0,
                bis_takt: 0.25,
            }),
            nur_spur: None,
        };
        // Knapp unter dem Limit ohne Fahne.
        let ohne_pcm = 24000u64 * 8 * 2;
        let quelle_bytes =
            (EXPORT_JOB_MAX_BYTES - EXPORT_FESTE_RESERVE_BYTES - ohne_pcm - 1024) / 2;
        masse.get_mut(&a.clips[0].pfad).unwrap().frames = quelle_bytes / 8;
        assert!(pruefe_exportbudget(&a, wahl, Format::Wav, &masse, false).is_ok());
        let e = pruefe_exportbudget(&a, wahl, Format::Wav, &masse, true).unwrap_err();
        assert!(
            matches!(e, SchnittFehler::Speicherbudget { benoetigt, erlaubt } if erlaubt == EXPORT_JOB_MAX_BYTES && benoetigt > erlaubt)
        );
        a.spuren[0].kette = Default::default();
        assert!(
            pruefe_exportbudget(&a, wahl, Format::Wav, &masse, true).is_ok(),
            "Eine neutrale Kette braucht keine Fahnenpuffer"
        );
    }

    /// Ein Bereich mit angeregtem Kanalfilter nimmt dessen echten Ausklang mit.
    #[test]
    fn die_fahne_haengt_nur_am_bereich() {
        let ordner = tempordner("fahne");
        let ziel = ordner.pfad().join("schnitte");
        EXPORTORDNER.with(|z| *z.borrow_mut() = Some(ziel.clone()));
        let mut auftrag = export_auftrag(ordner.pfad(), 0.5, 2.0);
        auftrag.spuren.push(Spur {
            kette: crate::schnitt_kette::Kette {
                filter: -0.8,
                ..Default::default()
            },
            ..Default::default()
        });
        let bereich = Some(Bereich {
            von_takt: 0.0,
            bis_takt: 1.0,
        });

        let mut ohne = schlichter_wunsch("ohne-fahne", &[]);
        ohne.bereich = bereich;
        let a = exportiere_mit_abbruch(&auftrag, &ohne, &mut || false, &mut |_| {}).expect("a");

        let mut mit = schlichter_wunsch("mit-fahne", &[]);
        mit.bereich = bereich;
        mit.fahne = true;
        let b = exportiere_mit_abbruch(&auftrag, &mit, &mut || false, &mut |_| {}).expect("b");
        EXPORTORDNER.with(|z| *z.borrow_mut() = None);

        assert!(
            (a[0].dauer_s - 2.0).abs() < 1e-6,
            "ein Takt bei 120 BPM sind 2 s, gemessen {}",
            a[0].dauer_s
        );
        assert!(
            b[0].dauer_s > a[0].dauer_s,
            "die Fahne haengt nichts an: {} gegen {}",
            b[0].dauer_s,
            a[0].dauer_s
        );
        // Der Bereichsname steckt in der Datei.
        assert!(b[0].pfad.to_string_lossy().contains("-t0-1"));
    }

    fn projekt_mit_audiospur() -> (crate::projekt::Project, crate::projekt::ObjectId) {
        use crate::projekt::{
            ChannelSettings, ClipContent, Fades, MusicalTime, ObjectId, Source, SourceOrigin,
            SourceTime, Track, TrackContent, Warp,
        };
        let mut p =
            crate::projekt::Project::with_id(ObjectId("testprojekt".into()), "Testprojekt".into());
        let spur = ObjectId("probe:spur".into());
        let quelle = ObjectId("probe:quelle".into());
        p.sources.push(Source {
            id: quelle.clone(),
            name: "Loop".into(),
            location: "C:/musik/loop.wav".into(),
            previous_locations: Vec::new(),
            format: None,
            fingerprint: None,
            beatgrid: None,
            origin: SourceOrigin::Imported,
        });
        p.tracks.push(Track {
            id: spur.clone(),
            name: "Drums".into(),
            enabled: true,
            deck_id: None,
            color: 3,
            height: 110.0,
            content: TrackContent::Audio,
            channel: ChannelSettings::default(),
        });
        let wurzel = p.root_arrangement_id.clone();
        if let Some(a) = p.arrangements.iter_mut().find(|a| a.id == wurzel) {
            a.track_ids.push(spur.clone());
            a.length = MusicalTime::ticks(3840 * 2);
        }
        // Feld fuer Feld, aber nur einmal: die Kopie darunter erbt ihn.
        let mut clip = crate::projekt::Clip {
            muted: false,
            color: None,
            id: ObjectId("probe:clip1".into()),
            name: "Loop".into(),
            arrangement_id: wurzel.clone(),
            track_id: spur.clone(),
            start: MusicalTime::ZERO,
            duration: MusicalTime::ticks(3840),
            gain_db: 0.0,
            fades: Fades::default(),
            content: ClipContent::Audio {
                source_id: quelle.clone(),
                source_start: SourceTime(0.0),
                source_duration: SourceTime(2.0),
                warp: Warp::default(),
            },
            processing: Vec::new(),
            polarity: false,
            offset_ms: 0.0,
            pitch_semitones: 0.0,
            pitch_mode: crate::projekt::PitchMode::Speed,
        };
        p.clips.push(clip.clone());
        clip.id = ObjectId("probe:clip2".into());
        clip.start = MusicalTime::ticks(3840);
        p.clips.push(clip);
        p.validate().expect("Testprojekt ist gueltig");
        (p, spur)
    }

    #[test]
    fn schlussframe_bewahrt_echte_teilframes_und_entfernt_nur_float_rundungsstaub() {
        for rate in [44100usize, 48000, 96000] {
            for n in [rate, 168001, rate * 7200] {
                let x = n as f64;
                assert_eq!(schlussframe(x), n);
                assert_eq!(schlussframe(x + 4.0 * f64::EPSILON * x), n);
                assert_eq!(schlussframe(x + 0.001), n + 1);
                assert_eq!(schlussframe(x - 0.001), n);
            }
        }
        assert_eq!(schlussframe(0.001), 1);
        assert_eq!(schlussframe(0.0), 0);
        assert_eq!(schlussframe(-0.001), 0);
    }

    #[test]
    fn auftauen_bewahrt_alle_echten_quellreferenzen_auch_nach_reload_und_erneutem_freeze() {
        use crate::projekt::{
            Analysis, AnalysisKind, ClipContent, Instrument, NoteMode, ObjectId, Parameters,
            Processing, ProcessingKind, SourceOrigin, TrackContent, VoiceMode,
        };
        for fall in [
            "audio",
            "sample",
            "deck",
            "derived",
            "processing",
            "analysis-in",
            "analysis-out",
        ] {
            let (mut p, spur) = projekt_mit_audiospur();
            let quelle = einfrieren(&mut p, &spur, Path::new("erster-stem.wav"), 6.0).unwrap();
            match fall {
                "audio" => {
                    let mut track = p.tracks[0].clone();
                    track.id = ObjectId("weiterverwendete-spur".into());
                    p.arrangements[0].track_ids.push(track.id.clone());
                    let mut alias = p
                        .clips
                        .iter()
                        .find(|c| c.id.0.ends_with(":freeze:clip"))
                        .unwrap()
                        .clone();
                    alias.id = ObjectId("weiterverwendeter-stem".into());
                    alias.track_id = track.id.clone();
                    assert!(
                        matches!(&alias.content, ClipContent::Audio {source_id,..} if source_id == &quelle)
                    );
                    p.clips.push(alias);
                    p.tracks.push(track);
                }
                "sample" => {
                    let mut track = p.tracks[0].clone();
                    track.id = ObjectId("weiterverwendetes-sample".into());
                    track.content = TrackContent::Instrument {
                        instrument: Instrument {
                            name: "Sample".into(),
                            sample_source_id: Some(quelle.clone()),
                            root_note: 60,
                            voice_mode: VoiceMode::Poly,
                            note_mode: NoteMode::Gate,
                            voice_limit: 8,
                            glide_ms: 0.0,
                            choke_group: 0,
                            parameters: Parameters::new(),
                        },
                    };
                    p.arrangements[0].track_ids.push(track.id.clone());
                    p.tracks.push(track);
                }
                "deck" => p.decks[0].source_id = Some(quelle.clone()),
                "derived" => {
                    let mut source = p.sources.iter().find(|s| s.id == quelle).unwrap().clone();
                    source.id = ObjectId("abgeleiteter-stem".into());
                    source.origin = SourceOrigin::Derived {
                        source_ids: vec![quelle.clone()],
                        operation: "bounce".into(),
                        parameters: Parameters::new(),
                        provider: None,
                    };
                    p.sources.push(source);
                }
                "processing" => p.clips[0].processing.push(Processing {
                    id: ObjectId("weitere-bearbeitung".into()),
                    kind: ProcessingKind::Bounce,
                    enabled: false,
                    parameters: Parameters::new(),
                    source_range: None,
                    frequency_range_hz: None,
                    result_source_id: Some(quelle.clone()),
                }),
                _ => p.analyses.push(Analysis {
                    id: ObjectId("weitere-analyse".into()),
                    kind: AnalysisKind::Loudness,
                    source_ids: if fall == "analysis-in" {
                        vec![quelle.clone()]
                    } else {
                        vec![]
                    },
                    result_source_ids: if fall == "analysis-out" {
                        vec![quelle.clone()]
                    } else {
                        vec![]
                    },
                    based_on_revision: p.edit_revision,
                    provider: None,
                    source_regions: vec![],
                    note_candidates: vec![],
                    confidence: None,
                    values: Parameters::new(),
                }),
            }
            p.validate().unwrap();
            // Kontrolle: Eine unbedingte Löschung macht jeden Fall kaputt.
            let mut alte_loeschung = p.clone();
            alte_loeschung.sources.retain(|s| s.id != quelle);
            alte_loeschung
                .clips
                .retain(|c| c.id.0 != "probe:spur:freeze:clip");
            for c in alte_loeschung
                .clips
                .iter_mut()
                .filter(|c| c.track_id == spur)
            {
                c.processing.retain(|b| b.kind != ProcessingKind::Freeze);
            }
            assert!(alte_loeschung.validate().is_err(), "Kontrolle {fall}");
            p = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
            auftauen(&mut p, &spur).unwrap();
            p.validate()
                .unwrap_or_else(|e| panic!("Auftauen {fall}: {e}"));
            assert!(
                p.sources.iter().any(|s| s.id == quelle),
                "Stem behalten: {fall}"
            );
            let aufgetaut = p.clone();
            let zweite = einfrieren(&mut p, &spur, Path::new("zweiter-stem.wav"), 7.0).unwrap();
            assert_ne!(zweite, quelle, "alte Referenzen bleiben bei ihrem Stem");
            p.validate()
                .unwrap_or_else(|e| panic!("Erneutes Freeze {fall}: {e}"));
            auftauen(&mut p, &spur).unwrap();
            p.validate().unwrap();
            assert_eq!(p, aufgetaut, "Erneuter Rückweg {fall}");
        }
    }

    #[test]
    fn freeze_mehrerer_spuren_taut_in_beiden_reihenfolgen_exakt_auf_nach_speichern() {
        use crate::projekt::{ClipContent, MusicalTime, ObjectId};
        for umgekehrt in [false, true] {
            let (mut p, a) = projekt_mit_audiospur();
            let b = ObjectId("probe:zweite-spur".into());
            let mut track = p.tracks.iter().find(|t| t.id == a).unwrap().clone();
            track.id = b.clone();
            p.tracks.push(track);
            p.arrangements[0].track_ids.push(b.clone());
            let zweite = p
                .clips
                .iter()
                .filter(|c| c.track_id == a)
                .cloned()
                .map(|mut c| {
                    c.id = ObjectId(format!("{}:zweite", c.id.0));
                    c.track_id = b.clone();
                    c
                })
                .collect::<Vec<_>>();
            p.clips.extend(zweite);
            p.validate().unwrap();
            let original = p.clone();
            einfrieren(&mut p, &a, Path::new("frost-a.wav"), 5.0).unwrap();
            einfrieren(&mut p, &b, Path::new("frost-b.wav"), 6.0).unwrap();
            assert_eq!(p.arrangements[0].length, MusicalTime::ticks(11520));
            for (spur, sekunden) in [(&a, 5.0), (&b, 6.0)] {
                let stem = p
                    .clips
                    .iter()
                    .find(|c| c.track_id == *spur && !c.is_frozen_original())
                    .unwrap();
                assert_eq!(
                    stem.duration,
                    MusicalTime::from_quarters(sekunden * 2.0).unwrap()
                );
                assert!(
                    matches!(&stem.content, ClipContent::Audio {source_duration,..} if source_duration.0 == sekunden)
                );
            }
            p = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
            p.validate().unwrap();
            let reihenfolge = if umgekehrt { [&b, &a] } else { [&a, &b] };
            for spur in reihenfolge {
                auftauen(&mut p, spur).unwrap();
                p.validate().unwrap();
            }
            assert_eq!(p, original, "Auftau-Reihenfolge {umgekehrt}");
        }
    }
    #[test]
    fn freeze_auftauen_bewahrt_spaetere_timeline_verlaengerung_und_marken() {
        use crate::projekt::{Marker, MusicalTime, ObjectId};
        for explizit in [false, true] {
            let (mut p, spur) = projekt_mit_audiospur();
            einfrieren(&mut p, &spur, Path::new("frost.wav"), 6.0).unwrap();
            let erwartet = if explizit {
                p.arrangements[0].length = MusicalTime::ticks(15360);
                MusicalTime::ticks(15360)
            } else {
                p.arrangements[0].markers.push(Marker {
                    id: ObjectId("spaetere-marke".into()),
                    name: "Marke".into(),
                    at: MusicalTime::ticks(11000),
                });
                MusicalTime::ticks(11000)
            };
            auftauen(&mut p, &spur).unwrap();
            assert_eq!(p.arrangements[0].length, erwartet);
            p.validate().unwrap();
        }
    }

    #[test]
    fn einfrieren_und_auftauen_ergibt_das_ausgangsprojekt() {
        let (vorher, spur) = projekt_mit_audiospur();
        let mut projekt = vorher.clone();
        assert!(!ist_eingefroren(&projekt, &spur));

        let quelle = einfrieren(
            &mut projekt,
            &spur,
            Path::new("C:/musik/schnitte/drums-spur1.wav"),
            4.0,
        )
        .expect("einfrieren");
        assert!(ist_eingefroren(&projekt, &spur));
        assert_eq!(quelle.0, "probe:spur:freeze");
        // Das Original bleibt im Dokument.
        assert_eq!(projekt.clips.len(), 3, "zwei Originale und der gefrorene");
        assert!(projekt.clips.iter().any(|c| c.id.0 == "probe:clip1"));
        projekt.validate().expect("eingefroren ist gueltig");
        // Zweimal einfrieren geht nicht.
        assert_eq!(
            einfrieren(&mut projekt, &spur, Path::new("x.wav"), 4.0),
            Err(FreezeFehler::SchonEingefroren)
        );

        auftauen(&mut projekt, &spur).expect("auftauen");
        assert!(!ist_eingefroren(&projekt, &spur));
        assert_eq!(
            projekt, vorher,
            "Auftauen muss Feld fuer Feld zurueckfuehren"
        );
        // Und auftauen, was nicht gefroren ist, sagt es.
        assert_eq!(
            auftauen(&mut projekt, &spur),
            Err(FreezeFehler::NichtEingefroren)
        );
        // Eine Spur ohne Clip laesst sich nicht einfrieren.
        assert_eq!(
            einfrieren(
                &mut projekt,
                &crate::projekt::ObjectId("probe:leer".into()),
                Path::new("x.wav"),
                1.0
            ),
            Err(FreezeFehler::KeineSpur)
        );
    }

    /// Was ein Leser des Dokuments aus den Clips einer Spur macht — so, wie der Draht es tut: Die
    /// Polarität ist das Vorzeichen von `gain`, die Zeitlage ein anderer `quelle_start_s`. Die Tonhöhe
    /// hat auch hier keinen Anwender: Ein Halbtonversatz klingt erst, wenn `tonhoeheRendern` ihn in
    /// eine Datei gebacken hat — und setzt ihn dabei auf null zurück (`server/projekte.rs`,
    /// `tonhoehe_rendern`).
    ///
    /// Dieser Feldhelfer isoliert Polarität, Quellzeit und Dateilage des Stems.
    fn dokument_auftrag(p: &crate::projekt::Project, spur: &crate::projekt::ObjectId) -> Auftrag {
        use crate::projekt::pegel::{quellstart_mit_versatz, wirksamer_pegel};
        use crate::projekt::{ClipContent, ProcessingKind};
        let clips = p
            .clips
            .iter()
            .filter(|c| &c.track_id == spur)
            .filter(|c| {
                !c.processing
                    .iter()
                    .any(|x| x.kind == ProcessingKind::Freeze && x.enabled)
            })
            .filter_map(|c| {
                let ClipContent::Audio {
                    source_id,
                    source_start,
                    ..
                } = &c.content
                else {
                    return None;
                };
                let quelle = p.sources.iter().find(|q| &q.id == source_id)?;
                Some(Clip {
                    pfad: PathBuf::from(&quelle.location),
                    start_takt: c.start.quarters() / 4.0,
                    laenge_takte: c.duration.quarters() / 4.0,
                    quelle_start_s: quellstart_mit_versatz(source_start.0, c.offset_ms),
                    // Der Clippegel steht auf dem Draht linear (die Oberfläche rechnet
                    // `dbZuLinear`, ohne die Fader-Klemme bei +6 dB); geklemmt wird erst im Renderer,
                    // bei +24 dB.
                    gain: wirksamer_pegel(
                        crate::audio::dsp::db_zu_linear(c.gain_db as f32),
                        c.polarity,
                    ),
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                })
            })
            .collect();
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: Vec::new(),
            clips,
        }
    }

    /// Der Rückweg der Produktion bis zur Sicht: das Dokument durch die echte Sicht
    /// `export_cut_v2` (`projekt/migration.rs`), und von dort so in einen Auftrag übersetzt, wie es
    /// `nutzlast()` in `ui/js/schnitt.js` (Pegel als `dbZuLinear`, Polarität und Zeitlage getrennt,
    /// `spuren` mit Pegel und Panorama) und der Draht (`ws::schnitt_clip_vom_draht`) tun. Die Sicht
    /// trägt für einen eingefrorenen Clip kein Kennzeichen.
    ///
    /// Was dieser Spiegel nicht abbildet: den Filter der Oberfläche.
    fn ruecklauf_auftrag(p: &crate::projekt::Project, ohne_gefrorene_originale: bool) -> Auftrag {
        use crate::projekt::ProcessingKind;
        use crate::projekt::pegel::{quellstart_mit_versatz, wirksamer_pegel};
        let sicht = crate::projekt::migration::export_cut_v2(p).expect("die Sicht der Fläche");
        let zahl = |v: &serde_json::Value, feld: &str| {
            v.get(feld)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
        };
        let gefrorene: HashSet<String> = p
            .clips
            .iter()
            .filter(|c| {
                c.processing
                    .iter()
                    .any(|x| x.kind == ProcessingKind::Freeze && x.enabled)
            })
            .map(|c| c.id.0.clone())
            .collect();
        let clips = sicht["clips"]
            .as_array()
            .expect("die Sicht trägt clips")
            .iter()
            .filter(|c| {
                !(ohne_gefrorene_originale
                    && c["id"].as_str().is_some_and(|id| gefrorene.contains(id)))
            })
            .map(|c| Clip {
                pfad: PathBuf::from(c["pfad"].as_str().expect("pfad")),
                start_takt: zahl(c, "startTakt"),
                laenge_takte: zahl(c, "laengeTakte"),
                quelle_start_s: quellstart_mit_versatz(
                    zahl(c, "quelleStartS"),
                    zahl(c, "versatzMs"),
                ),
                // Linear wie auf dem Draht (`nutzlast()`: `dbZuLinear`), geklemmt erst im Renderer
                // bei +24 dB — nicht auf der Fader-Skala (`db_zu_linear_bounce`, +6 dB).
                gain: wirksamer_pegel(
                    crate::audio::dsp::db_zu_linear(zahl(c, "db") as f32),
                    c["polaritaet"].as_bool() == Some(true),
                ),
                spur: zahl(c, "spur") as usize,
                einblend_takte: zahl(c, "einblendTakte"),
                ausblend_takte: zahl(c, "ausblendTakte"),
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            })
            .collect();
        let spuren = sicht["spuren"]
            .as_array()
            .expect("die Sicht trägt spuren")
            .iter()
            .map(|s| Spur {
                stumm: s["stumm"].as_bool() == Some(true),
                solo: s["solo"].as_bool() == Some(true),
                db: zahl(s, "db") as f32,
                pan: zahl(s, "pan") as f32,
                // Die Spur des Testprojekts hat Vorgaben: neutral.
                kette: Default::default(),
                eingefroren: s["eingefroren"].as_bool() == Some(true),
                pegelbahn: Default::default(),
            })
            .collect();
        Auftrag {
            tempo: zahl(&sicht, "tempo"),
            abtastrate: 48_000,
            master_db: zahl(&sicht, "masterDb") as f32,
            spuren,
            clips,
        }
    }

    /// Eine geschriebene WAV, wie ein erneuter Import sie liest.
    fn lies_wav_zurueck(pfad: &Path) -> Vec<f32> {
        let t = decode::lade(pfad).expect("die Datei liess sich nicht lesen");
        let mut pcm = Vec::with_capacity(t.frames() * 2);
        for i in 0..t.frames() {
            let (l, r) = t.frame(i);
            pcm.push(l);
            pcm.push(r);
        }
        pcm
    }

    /// Die grösste Abweichung zweier Stereopuffer ohne die äusseren `kante` Frames: Dort sitzt
    /// die 5-ms-Hülle jedes Clips ([`HUELLE_MS`]).
    fn abweichung_ohne_kanten(a: &[f32], b: &[f32], kante: usize) -> f64 {
        let frames = a.len().min(b.len()) / 2;
        (kante * 2..frames.saturating_sub(kante) * 2)
            .map(|i| f64::from(a[i] - b[i]).abs())
            .fold(0.0, f64::max)
    }

    /// Ein Stem hat Polarität und Zeitlage seiner Clips schon in der Datei: Der Renderer rechnet sie aus dem
    /// Draht, und der Stem ist das Ergebnis dieses Renderers. Der gefrorene Clip darf darum `polarity`,
    /// `offset_ms`, `pitch_semitones` und `pitch_mode` nicht vom ersten Clip der Spur erben: Wer das Dokument so
    /// liest, wie es der Draht tut, kehrte die Phase des Stems sonst ein zweites Mal um (sie hebt sich auf) und
    /// verschöbe ihn ein zweites Mal um 7,25 ms.
    #[test]
    fn freeze_der_gefrorene_clip_traegt_polaritaet_zeitlage_und_tonhoehe_nicht_doppelt() {
        use crate::projekt::{ClipContent, ObjectId, PitchMode, SourceTime};
        let ordner = tempordner("probe-freeze-doppel");
        let rate = 48_000u32;
        let quelle = schreib_sinus(ordner.pfad(), "quelle.wav", 300.0, 4 * rate as usize, rate);

        let (mut projekt, spur) = projekt_mit_audiospur();
        projekt.sources[0].location = quelle.to_string_lossy().into_owned();
        {
            let erster = projekt
                .clips
                .iter_mut()
                .find(|c| c.id.0 == "probe:clip1")
                .expect("der erste Clip");
            erster.polarity = true;
            erster.offset_ms = 7.25;
            erster.pitch_semitones = 2.0;
            erster.pitch_mode = PitchMode::PreserveDuration;
            if let ClipContent::Audio { source_start, .. } = &mut erster.content {
                *source_start = SourceTime(1.0);
            }
        }
        projekt.validate().expect("das Testprojekt ist gueltig");
        let ausgangsprojekt = projekt.clone();
        let gefroren_id = ObjectId("probe:spur:freeze:clip".into());
        let kante = (HUELLE_MS / 1000.0 * f64::from(rate)).round() as usize + 2;
        let mut mangel: Vec<String> = Vec::new();

        // 1. Der Bounce vor dem Einfrieren. Er lebt (ein Nulltest ohne Signal wäre grün und sagte
        //    nichts) und enthält die Umkehr: Der erste Clip beginnt bei +0,5 · sin, hier −sin.
        let auftrag_vorher = dokument_auftrag(&projekt, &spur);
        let vorher = rendere(&auftrag_vorher).expect("Bounce vor dem Einfrieren");
        assert!(
            rms(&vorher.pcm, 48_000, 2_000) > 0.05,
            "die Quelle klingt nicht"
        );

        // 2. Der Stem, durch den echten Export — und die Voraussetzung des ganzen Arguments: Er ist
        //    der Bounce von vorhin, Polarität und Zeitlage stecken in der Datei.
        let wachter = export_ordner_umlenken(ordner.pfad().join("schnitte"));
        let mut wunsch = schlichter_wunsch("freeze-doppel", &[]);
        wunsch.stems = true;
        let dateien = exportiere_mit_abbruch(&auftrag_vorher, &wunsch, &mut || false, &mut |_| {})
            .expect("Stem-Export");
        drop(wachter);
        let stem = dateien
            .iter()
            .find(|d| d.spur == Some(0))
            .expect("der Stem der Spur 1");
        let stem_pcm = lies_wav_zurueck(&stem.pfad);
        assert_eq!(stem_pcm.len(), vorher.pcm.len(), "der Stem ist anders lang");
        let stem_gegen_vorher = abweichung_ohne_kanten(&stem_pcm, &vorher.pcm, 0);
        assert!(
            stem_gegen_vorher <= 1e-6,
            "der Stem ist nicht der Bounce der Spur: {stem_gegen_vorher}"
        );

        // 3. Einfrieren, wie die Route es tut.
        einfrieren(&mut projekt, &spur, &stem.pfad, stem.dauer_s).expect("einfrieren");
        projekt
            .validate()
            .expect("eingefroren ist ein gueltiges Projekt");
        let gefroren = projekt
            .clips
            .iter()
            .find(|c| c.id == gefroren_id)
            .expect("der gefrorene Clip");

        // 4. Das Dokument: Der gefrorene Clip spielt eine Datei, in der die Wirkungen stecken, und
        //    trägt selbst keine davon. (Eine nicht gerenderte Tonhöhe steckt nicht im Stem — aber sie
        //    gehörte dem ersten Clip allein, und der Stem ist die Summe beider.)
        if gefroren.polarity {
            mangel.push("der gefrorene Clip erbt polarity = true".into());
        }
        if gefroren.offset_ms != 0.0 {
            mangel.push(format!(
                "der gefrorene Clip erbt offset_ms = {}",
                gefroren.offset_ms
            ));
        }
        if gefroren.pitch_semitones != 0.0 {
            mangel.push(format!(
                "der gefrorene Clip erbt pitch_semitones = {}",
                gefroren.pitch_semitones
            ));
        }
        if gefroren.pitch_mode != PitchMode::Speed {
            mangel.push(format!(
                "der gefrorene Clip erbt pitch_mode = {:?}",
                gefroren.pitch_mode
            ));
        }

        // 5. Der Bounce nach dem Einfrieren, durch dieselbe Lesart.
        let nachher = rendere(&dokument_auftrag(&projekt, &spur)).expect("Bounce nach dem Freeze");
        if nachher.frames != vorher.frames {
            mangel.push(format!(
                "Länge {} statt {} Frames",
                nachher.frames, vorher.frames
            ));
        }
        let innen = abweichung_ohne_kanten(&nachher.pcm, &vorher.pcm, kante);
        if innen > 1e-6 {
            mangel.push(format!(
                "Bounce nach dem Freeze weicht im Inneren um {innen} vom Bounce davor ab (Grenze 1e-6, Nullprobe)"
            ));
        }

        // 6. Kontrollen: Der Vergleich sieht eine vererbte Polarität und einen vererbten Versatz.
        let mut mit_polaritaet = projekt.clone();
        mit_polaritaet
            .clips
            .iter_mut()
            .find(|c| c.id == gefroren_id)
            .expect("der gefrorene Clip")
            .polarity = true;
        let pol = rendere(&dokument_auftrag(&mit_polaritaet, &spur)).expect("Kontrolle Polarität");
        let pol_abweichung = abweichung_ohne_kanten(&pol.pcm, &vorher.pcm, kante);
        assert!(
            pol_abweichung > 0.1,
            "Kontrolle Polarität: der Vergleich sieht eine vererbte Umkehr nicht ({pol_abweichung})"
        );
        let mut mit_versatz = projekt.clone();
        mit_versatz
            .clips
            .iter_mut()
            .find(|c| c.id == gefroren_id)
            .expect("der gefrorene Clip")
            .offset_ms = 7.25;
        let ver = rendere(&dokument_auftrag(&mit_versatz, &spur)).expect("Kontrolle Versatz");
        let ver_abweichung = abweichung_ohne_kanten(&ver.pcm, &vorher.pcm, kante);
        assert!(
            ver_abweichung > 0.1,
            "Kontrolle Versatz: der Vergleich sieht einen vererbten Versatz nicht ({ver_abweichung})"
        );

        // 7. Auftauen stellt das Ausgangsprojekt Feld für Feld her — mit den Wirkungen des ersten Clips.
        auftauen(&mut projekt, &spur).expect("auftauen");
        if projekt != ausgangsprojekt {
            mangel.push("Auftauen stellt das Ausgangsprojekt nicht Feld für Feld her".into());
        }

        assert!(
            mangel.is_empty(),
            "AUTOMATION Freeze-Doppel: {}",
            mangel.join("; ")
        );
    }

    /// Ein Stem trägt die Hülle an den Kanten seiner Clips schon in der Datei; der gefrorene Clip, der ihn spielt,
    /// bekommt sie kein zweites Mal. Ein Transient am Rand gehört dazu: Ein Impuls 100 Frames hinter dem Anfang und 100
    /// Frames vor dem Ende des Clips, mitten in der Hülle.
    ///
    /// Die Kontrollen im selben Test: Derselbe Stem auf einer Spur, die nicht eingefroren ist (ein gewöhnlicher
    /// Clip), bekommt die Mindesthülle.
    #[test]
    fn die_randhuelle_wirkt_nach_dem_einfrieren_nicht_ein_zweites_mal() {
        let ordner = tempordner("freeze-randhuelle");
        let rate = 48_000u32;
        let frames = rate as usize; // eine Sekunde: ein halber Takt bei 120 BPM
        let mut pcm = vec![0.5f32; frames * 2];
        for k in [100usize, frames - 1 - 100] {
            pcm[k * 2] = 1.0;
            pcm[k * 2 + 1] = 1.0;
        }
        let quelle = ordner.join("quelle.wav");
        schreibe_wav(&quelle, &pcm, rate).unwrap();
        let vor = Auftrag {
            tempo: 120.0,
            abtastrate: rate,
            clips: vec![stem_clip(quelle)],
            spuren: Vec::new(),
            master_db: 0.0,
        };
        let davor = rendere(&vor).expect("der Bounce vor dem Einfrieren");

        // Die Voraussetzung des Arguments: Der Rand trägt die Hülle, und zwar einmal — Frame 120 liegt bei
        // der halben Hülle (240 Frames bei 48 kHz), 0,5 · 0,5; der Impuls bei 100 liegt bei 100/240.
        assert!(
            (davor.pcm[120 * 2] - 0.25).abs() < 1e-6,
            "Frame 120 vor dem Einfrieren: {}",
            davor.pcm[120 * 2]
        );
        assert!(
            (davor.pcm[100 * 2] - 100.0 / 240.0).abs() < 1e-6,
            "der Impuls vor dem Einfrieren: {}",
            davor.pcm[100 * 2]
        );

        // Der Stem: der Bounce selbst, als Datei.
        let stem = ordner.join("stem.wav");
        schreibe_wav(&stem, &davor.pcm, rate).unwrap();
        let stem_auftrag = |eingefroren: bool| Auftrag {
            tempo: 120.0,
            abtastrate: rate,
            clips: vec![stem_clip(stem.clone())],
            spuren: if eingefroren {
                vec![Spur {
                    eingefroren: true,
                    ..Spur::default()
                }]
            } else {
                Vec::new()
            },
            master_db: 0.0,
        };

        // Grün: Die eingefrorene Spur klingt Frame für Frame wie davor — auch an den Rändern.
        let nachher = rendere(&stem_auftrag(true)).expect("der Bounce nach dem Einfrieren");
        let rand = |a: &Gemischt, b: &Gemischt| -> f64 {
            a.pcm
                .iter()
                .zip(&b.pcm)
                .map(|(x, y)| f64::from(x - y).abs())
                .fold(0.0, f64::max)
        };
        assert_eq!(nachher.frames, davor.frames);
        let abstand = rand(&nachher, &davor);
        assert!(
            abstand <= 1e-6,
            "der Rand klingt nach dem Einfrieren anders als davor: größte Abweichung {abstand} (Grenze 1e-6)"
        );

        // Kontrolle 1: Derselbe Stem als gewöhnlicher Clip bekommt die Mindesthülle — der Vergleich sieht es.
        let gewoehnlich = rendere(&stem_auftrag(false)).expect("der Stem als gewöhnlicher Clip");
        assert!(
            (gewoehnlich.pcm[120 * 2] - 0.125).abs() < 1e-6,
            "ein gewöhnlicher Clip dämpft den Rand ein zweites Mal: {}",
            gewoehnlich.pcm[120 * 2]
        );
        assert!(
            rand(&gewoehnlich, &davor) > 0.2,
            "Kontrolle: Der Vergleich sieht die doppelte Hülle nicht ({})",
            rand(&gewoehnlich, &davor)
        );

        MUTANT_FREEZE_HUELLE_ZWEIMAL.with(|z| z.set(true));
        let mutant = rendere(&stem_auftrag(true));
        MUTANT_FREEZE_HUELLE_ZWEIMAL.with(|z| z.set(false));
        let mutant = mutant.expect("der Mutant rendert");
        assert!(
            (mutant.pcm[120 * 2] - 0.125).abs() < 1e-6,
            "der Mutant dämpft Frame 120 zweimal: {}",
            mutant.pcm[120 * 2]
        );
        assert!(
            rand(&mutant, &davor) > 0.2,
            "der Mutant (doppelte Hülle) hätte auffallen müssen ({})",
            rand(&mutant, &davor)
        );

        // Eine ausdrücklich gesetzte Blende gilt auf dem Stem weiter (nur der Boden entfällt).
        let mut mit_blende = stem_auftrag(true);
        mit_blende.clips[0].einblend_takte = 0.01; // 960 Frames bei 48 kHz und 120 BPM
        let g = rendere(&mit_blende).expect("mit gesetzter Blende");
        assert!(
            g.pcm[480 * 2] < davor.pcm[480 * 2] * 0.75,
            "die gesetzte Blende wirkt auf dem Stem: {} gegen {}",
            g.pcm[480 * 2],
            davor.pcm[480 * 2]
        );
    }

    /// Exakte Halbe-Frame-Fälle bleiben aussen vor: Dort entscheidet das letzte Bit einer Fliesskommazahl, welche
    /// Seite gerundet wird — sie sind gezählt und genannt, keine Messung.
    ///
    /// Die Kontrolle rundet Start und Länge derselben Paare einzeln: Sie muss Lücken an den freien Takten finden
    /// (mindestens 15 %); die geprüfte Rechnung hat in beiden Gesamtheiten keinen Fehler.
    #[test]
    fn aneinanderstossende_stuecke_stossen_im_puffer_aneinander() {
        let clip = |start_takt: f64, laenge_takte: f64| Clip {
            pfad: PathBuf::new(),
            start_takt,
            laenge_takte,
            quelle_start_s: 0.0,
            gain: 1.0,
            spur: 0,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        };
        // Krumme Teilungspunkte aus einem festen Würfel (SplitMix64): Eine arithmetische Reihe taugt hier nicht.
        let mut zustand = 0x9E37_79B9_7F4A_7C15_u64;
        let mut wuerfel = |hoechstens: u64| {
            zustand = zustand.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = zustand;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) % hoechstens) as u32
        };
        // Zwei Gesamtheiten, je mit allen neun Tempo-/Raten-Paaren und 400 Teilungspunkten: auf Ticks (3 840 je
        // Takt, wie das Modell sie speichert — bei Tempo 20, 120 und 300 und 48/96 kHz sind Ticks ganze Frames, dort
        // gibt es nichts zu runden) und frei (beliebige Takte, wie sie die Fläche mit Alt setzt). Jedes Paar ist
        // `(start, laenge, je_takt)` von A; B beginnt bei `start + laenge`.
        let mut auf_ticks: Vec<(f64, f64, f64)> = Vec::new();
        let mut frei: Vec<(f64, f64, f64)> = Vec::new();
        for tempo in [20.0, 120.0, 300.0] {
            for rate in [44_100u32, 48_000, 96_000] {
                let je_takt = samples_je_takt(tempo, rate).expect("ein Tempo");
                for _ in 0..400u32 {
                    let a_ticks = 100 + wuerfel(500_000);
                    let l_ticks = 480 + wuerfel(40_000);
                    auf_ticks.push((
                        f64::from(a_ticks) / 3_840.0,
                        f64::from(l_ticks) / 3_840.0,
                        je_takt,
                    ));
                    frei.push((
                        f64::from(wuerfel(50_000_000)) / 1_000_000.0,
                        0.05 + f64::from(wuerfel(4_000_000)) / 1_000_000.0,
                        je_takt,
                    ));
                }
            }
        }
        // `(gemessen, halbe Frames ausgenommen, einzeln gerundet mit Loch/Überlappung, geprüfte
        // Rechnung ebenso)`.
        let messe = |paare: &[(f64, f64, f64)]| -> (usize, usize, usize, usize) {
            let (mut gesamt, mut halbe, mut alt_fehler, mut neu_fehler) = (0, 0, 0, 0);
            for &(start, laenge, je_takt) in paare {
                // Ein exakter halber Frame an einer der drei Grenzen: ausgenommen.
                let ist_halb = |takte: f64| {
                    let x = takte * je_takt;
                    (x - x.floor() - 0.5).abs() < 1e-6
                };
                if ist_halb(start) || ist_halb(start + laenge) || ist_halb(laenge) {
                    halbe += 1;
                    continue;
                }
                gesamt += 1;
                let a = clip(start, laenge);
                let b = clip(start + laenge, 1.0);
                let frames = usize::MAX / 4; // hinter jedem Ende
                let (a_start, a_laenge) = lage_in_samples(&a, je_takt, frames);
                let (b_start, _) = lage_in_samples(&b, je_takt, frames);
                let alt_ende = (a.start_takt * je_takt).round() as usize
                    + (a.laenge_takte * je_takt).round() as usize;
                alt_fehler += usize::from(alt_ende != b_start);
                neu_fehler += usize::from(a_start + a_laenge != b_start);
            }
            (gesamt, halbe, alt_fehler, neu_fehler)
        };
        let (t_gesamt, t_halbe, t_alt, t_neu) = messe(&auf_ticks);
        let (f_gesamt, f_halbe, f_alt, f_neu) = messe(&frei);
        eprintln!(
            "auf Ticks: {t_gesamt} Paare ({t_halbe} Halbe-Frame-Fälle ausgenommen): einzeln gerundet {t_alt} mit Loch oder Überlappung ({:.1} %), am Ende gerundet {t_neu}\n\
             frei: {f_gesamt} Paare ({f_halbe} ausgenommen): einzeln gerundet {f_alt} ({:.1} %), am Ende gerundet {f_neu}",
            t_alt as f64 * 100.0 / t_gesamt as f64,
            f_alt as f64 * 100.0 / f_gesamt as f64
        );
        assert_eq!(
            t_neu + f_neu,
            0,
            "aneinanderstossende Stücke liegen im Puffer auseinander oder übereinander: auf Ticks {t_neu} von {t_gesamt}, frei {f_neu} von {f_gesamt}"
        );
        assert!(
            f_alt * 100 >= f_gesamt * 15,
            "Kontrolle: Einzeln gerundet müssen sich an freien Positionen Lücken zeigen ({f_alt} von {f_gesamt})"
        );
    }

    fn projekt_b(
        ordner: &Path,
        verschiebung_takte: i64,
    ) -> (crate::projekt::Project, crate::projekt::ObjectId) {
        use crate::projekt::MusicalTime;
        let rate = 48_000u32;
        let quelle = schreib_sinus(ordner, "cr04.wav", 300.0, 4 * rate as usize, rate);
        let (mut projekt, spur) = projekt_mit_audiospur();
        projekt.sources[0].location = quelle.to_string_lossy().into_owned();
        for clip in &mut projekt.clips {
            clip.start =
                MusicalTime::from_quarters(clip.start.quarters() + 4.0 * verschiebung_takte as f64)
                    .expect("verschobene Lage");
        }
        let wurzel = projekt.root_arrangement_id.clone();
        if let Some(a) = projekt.arrangements.iter_mut().find(|a| a.id == wurzel) {
            a.length = MusicalTime::from_quarters(4.0 * (2 + verschiebung_takte) as f64)
                .expect("verschobene Länge");
        }
        projekt.validate().expect("das Testprojekt ist gueltig");
        (projekt, spur)
    }

    /// Der Stem der ersten Spur durch den echten Export — Pfad und Dauer, wie die Route sie bekommt.
    fn stem_der_ersten_spur(ordner: &Path, auftrag: &Auftrag) -> (PathBuf, f64) {
        let wachter = export_ordner_umlenken(ordner.join("schnitte"));
        let mut wunsch = schlichter_wunsch("cr04", &[]);
        wunsch.stems = true;
        let dateien = exportiere_mit_abbruch(auftrag, &wunsch, &mut || false, &mut |_| {})
            .expect("Stem-Export");
        drop(wachter);
        let stem = dateien
            .iter()
            .find(|d| d.spur == Some(0))
            .expect("der Stem der Spur 1");
        (stem.pfad.clone(), stem.dauer_s)
    }

    /// Die grösste Abweichung zweier Stereopuffer ausser in den genannten Frame-Bereichen.
    fn abweichung_ausser(a: &[f32], b: &[f32], ausgenommen: &[std::ops::Range<usize>]) -> f64 {
        let frames = a.len().min(b.len()) / 2;
        (0..frames)
            .filter(|n| !ausgenommen.iter().any(|r| r.contains(n)))
            .flat_map(|n| [n * 2, n * 2 + 1])
            .map(|i| f64::from(a[i] - b[i]).abs())
            .fold(0.0, f64::max)
    }

    /// Die Pegeländerung zweier Mischungen in dB, an einem Fenster in der Mitte des ersten Clips.
    fn pegelaenderung_db(nachher: &[f32], vorher: &[f32]) -> f64 {
        20.0 * (rms(nachher, 48_000, 20_000) / rms(vorher, 48_000, 20_000)).log10()
    }

    /// Der Stem-Export schreibt jede Spur über die ganze Fläche (damit Stems zur Mischung addieren);
    /// vor dem ersten Clip steht Stille. Der erste Clip liegt hier auf Takt 2 (eine Sekunde ist die
    /// Stille, bei 120 BPM sind es zwei).
    ///
    /// Geprüft wird der Bounce vor und nach dem Einfrieren durch dieselbe Lesart des Dokuments (der
    /// Zielzustand, siehe [`dokument_auftrag`]: ohne gefrorene Originale, ohne Spurstufe), mit der
    /// Grenze (≤ 1e-6) — ausser an den äusseren 5-ms-Hüllen des gefrorenen Clips, die der Stem schon
    /// trägt.
    #[test]
    fn der_stem_beginnt_am_flaechenanfang_nicht_am_ersten_clip() {
        let ordner = tempordner("start");
        let (mut projekt, spur) = projekt_b(&ordner, 1);
        let rate = 48_000usize;
        let auftrag_vorher = dokument_auftrag(&projekt, &spur);
        let vorher = rendere(&auftrag_vorher).expect("Bounce vor dem Einfrieren");
        assert_eq!(
            vorher.frames,
            6 * rate,
            "drei Takte, der erste beginnt auf Takt 2"
        );
        assert!(
            rms(&vorher.pcm, 2 * rate + 24_000, 10_000) > 0.05,
            "der erste Clip klingt nicht"
        );

        // Der Stem: durch den echten Export, und die Voraussetzung des Arguments — er beginnt am
        // Anfang der Fläche (zwei Sekunden Stille) und ist der Bounce der Spur.
        let (stem_pfad, dauer) = stem_der_ersten_spur(&ordner, &auftrag_vorher);
        let stem = lies_wav_zurueck(&stem_pfad);
        assert_eq!(
            stem.len(),
            vorher.pcm.len(),
            "der Stem hat die Länge der Fläche"
        );
        assert!(
            stem[..(2 * rate - 480) * 2].iter().all(|x| x.abs() < 1e-6),
            "vor dem ersten Clip steht im Stem Stille"
        );
        assert!(abweichung_ohne_kanten(&stem, &vorher.pcm, 0) <= 1e-6);

        einfrieren(&mut projekt, &spur, &stem_pfad, dauer).expect("einfrieren");
        projekt.validate().expect("eingefroren ist gueltig");
        let gefroren = projekt
            .clips
            .iter()
            .find(|c| c.id.0 == "probe:spur:freeze:clip")
            .expect("der gefrorene Clip");
        let crate::projekt::ClipContent::Audio { source_start, .. } = &gefroren.content else {
            panic!("der gefrorene Clip spielt eine Datei");
        };
        assert!(
            (source_start.0 - 2.0).abs() < 1e-9,
            "der gefrorene Clip liest die Datei ab ihrer eigenen Lage ({} s), nicht ab {} s",
            2.0,
            source_start.0
        );

        let nachher = rendere(&dokument_auftrag(&projekt, &spur)).expect("Bounce nach dem Freeze");
        assert_eq!(nachher.frames, vorher.frames, "gleich lang");
        let huelle = (HUELLE_MS / 1000.0 * rate as f64).round() as usize + 2;
        let innen = abweichung_ausser(
            &nachher.pcm,
            &vorher.pcm,
            &[
                2 * rate..2 * rate + huelle,
                vorher.frames - huelle..vorher.frames,
            ],
        );
        assert!(
            innen <= 1e-6,
            "der Bounce nach dem Einfrieren weicht um {innen} vom Bounce davor ab (Grenze 1e-6, Nullprobe)"
        );

        // Kontrolle: Ab 0 gelesen, sieht der Vergleich den Fehler.
        let mut alt = projekt.clone();
        if let Some(c) = alt
            .clips
            .iter_mut()
            .find(|c| c.id.0 == "probe:spur:freeze:clip")
            && let crate::projekt::ClipContent::Audio { source_start, .. } = &mut c.content
        {
            *source_start = crate::projekt::SourceTime(0.0);
        }
        let falsch = rendere(&dokument_auftrag(&alt, &spur)).expect("Bounce der Kontrolle");
        let abweichung = abweichung_ausser(&falsch.pcm, &vorher.pcm, &[]);
        eprintln!(
            "ab 0 gelesen weicht der Bounce um {abweichung:.4} vom Bounce davor ab (Spitze der Quelle 0,5), \
             ab der Lage in der Datei um {innen:.2e}"
        );
        assert!(
            abweichung > 0.1,
            "Kontrolle: ab 0 gelesen muss der Vergleich den Versatz sehen ({abweichung})"
        );

        // Auftauen stellt das Ausgangsprojekt Feld für Feld her.
        let ausgang = projekt_b(&ordner, 1).0;
        auftauen(&mut projekt, &spur).expect("auftauen");
        assert_eq!(
            projekt, ausgang,
            "Auftauen stellt das Ausgangsprojekt nicht her"
        );
    }

    #[test]
    fn freeze_liest_den_echten_stem_nach_tempowechsel_an_der_richtigen_sekunde() {
        let ordner = tempordner("freeze-tempouhr");
        let (mut projekt, spur) = projekt_b(&ordner, 1);
        projekt.tempo.0.push(crate::projekt::zeit::TempoPoint {
            at: crate::projekt::MusicalTime {
                tick: 2 * 960,
                sub_tick: 123,
            },
            bpm: 240.0,
        });
        projekt.validate().unwrap();
        let vorher_dokument = projekt.clone();
        let uhr = crate::projekt::schnittuhr::SchnittUhr::neu(120.0, Some(&projekt.tempo)).unwrap();
        let auftrag = |dokument: &crate::projekt::Project| {
            let mut a = dokument_auftrag(dokument, &spur);
            for c in &mut a.clips {
                let start = c.start_takt;
                c.start_takt = uhr.referenztakt(start).unwrap();
                c.laenge_takte = uhr.referenzspanne(start, c.laenge_takte).unwrap();
            }
            a
        };
        let vor = auftrag(&projekt);
        let vorher = rendere(&vor).unwrap();
        let (datei, dauer) = stem_der_ersten_spur(&ordner, &vor);
        einfrieren(&mut projekt, &spur, &datei, dauer).unwrap();
        projekt.validate().unwrap();
        let frozen = projekt
            .clips
            .iter()
            .find(|c| c.id.0 == "probe:spur:freeze:clip")
            .unwrap();
        let crate::projekt::ClipContent::Audio {
            source_start,
            source_duration,
            ..
        } = &frozen.content
        else {
            panic!()
        };
        let start = frozen.start.quarters() / 4.0;
        let len = frozen.duration.quarters() / 4.0;
        assert_eq!(
            source_start.0.to_bits(),
            uhr.sekunden(start).unwrap().to_bits()
        );
        assert!(
            (source_duration.0 - uhr.spanne(start, len).unwrap()).abs() < 1.0 / 48_000.0,
            "Dateiende ist höchstens einmal auf einen Ausgabeframe gerundet"
        );
        assert!(
            (source_duration.0 - len * 2.0).abs() > 0.25,
            "eine lineare BPM-Rechnung muss sichtbar falsch sein"
        );
        let nachher = rendere(&auftrag(&projekt)).unwrap();
        assert_eq!(nachher.frames, vorher.frames);
        let first = (uhr.sekunden(start).unwrap() * 48_000.0).round() as usize;
        let h = (HUELLE_MS / 1000.0 * 48_000.0).round() as usize + 2;
        let abweichung = abweichung_ausser(
            &vorher.pcm,
            &nachher.pcm,
            &[first..first + h, vorher.frames - h..vorher.frames],
        );
        assert!(
            abweichung <= 1e-6,
            "Freeze nach tatsächlichem Tempowechsel ändert PCM um {abweichung}"
        );
        let mut falsch = projekt.clone();
        let c = falsch
            .clips
            .iter_mut()
            .find(|c| c.id.0 == "probe:spur:freeze:clip")
            .unwrap();
        if let crate::projekt::ClipContent::Audio {
            source_start,
            source_duration,
            ..
        } = &mut c.content
        {
            source_start.0 = start * 2.0;
            source_duration.0 = len * 2.0;
        }
        let gegentest = rendere(&auftrag(&falsch)).unwrap();
        assert!(abweichung_ausser(&vorher.pcm, &gegentest.pcm, &[]) > 0.01);
        let erneut: crate::projekt::Project =
            serde_json::from_str(&serde_json::to_string(&projekt).unwrap()).unwrap();
        erneut.validate().unwrap();
        assert_eq!(erneut, projekt);
        auftauen(&mut projekt, &spur).unwrap();
        assert_eq!(projekt, vorher_dokument);
    }

    /// Die echte kanonische Schnittsicht enthält nach Freeze den Stem und keine Originale.
    /// Der Leser übernimmt auch das bereits vorhandene eingefroren-Kennzeichen.
    #[test]
    fn ein_eingefrorener_clip_spielt_nicht_neben_seinem_stem() {
        let ordner = tempordner("freeze-ohne-originale");
        let (mut projekt, spur) = projekt_b(&ordner, 0);
        let auftrag_vorher = ruecklauf_auftrag(&projekt, false);
        let vorher = rendere(&auftrag_vorher).expect("Bounce vor dem Einfrieren");
        assert!(
            rms(&vorher.pcm, 48_000, 20_000) > 0.05,
            "die Quelle klingt nicht"
        );
        let (pfad, dauer) = stem_der_ersten_spur(&ordner, &auftrag_vorher);
        einfrieren(&mut projekt, &spur, &pfad, dauer).expect("einfrieren");
        let nachher = rendere(&ruecklauf_auftrag(&projekt, false)).expect("Bounce nach dem Freeze");
        let aenderung = pegelaenderung_db(&nachher.pcm, &vorher.pcm);
        assert!(
            aenderung.abs() <= 0.01,
            "A: die Mischung ist nach dem Einfrieren um {aenderung:+.2} dB anders (Originale und Stem)"
        );
    }

    /// Der fertige Stem trägt seine Spurstufe; bei der Rückübernahme wirkt sie einmal.
    /// Die Kontrolle ist ein Leser, der sie ein zweites Mal anwendet.
    #[test]
    fn die_spurstufe_wirkt_nicht_ein_zweites_mal_auf_den_stem() {
        let ordner = tempordner("freeze-spurstufe");
        let (mut projekt, spur) = projekt_b(&ordner, 0);
        // Die Spur steht auf −6 dB. Mit neutraler Mitte wäre „doppelt“ bei 0 dB dasselbe wie
        // „einmal“ — der Test bestünde, ohne etwas zu prüfen.
        projekt
            .tracks
            .iter_mut()
            .find(|t| t.id == spur)
            .expect("die Spur des Testprojekts")
            .channel
            .gain_db = -6.0;
        let auftrag_vorher = ruecklauf_auftrag(&projekt, false);
        let vorher = rendere(&auftrag_vorher).expect("Bounce vor dem Einfrieren");
        let (pfad, dauer) = stem_der_ersten_spur(&ordner, &auftrag_vorher);
        einfrieren(&mut projekt, &spur, &pfad, dauer).expect("einfrieren");
        let nachher = rendere(&ruecklauf_auftrag(&projekt, true)).expect("Bounce nach dem Freeze");
        let aenderung = pegelaenderung_db(&nachher.pcm, &vorher.pcm);
        assert!(
            aenderung.abs() <= 0.01,
            "B: die Mischung ist nach dem Einfrieren um {aenderung:+.2} dB anders (Spurstufe doppelt)"
        );
        let mut kaputter_leser = ruecklauf_auftrag(&projekt, true);
        for s in &mut kaputter_leser.spuren {
            s.eingefroren = false;
        }
        let doppelt = rendere(&kaputter_leser).unwrap();
        let fehler_db = pegelaenderung_db(&doppelt.pcm, &vorher.pcm);
        assert!(
            (fehler_db + 6.0).abs() < 0.02,
            "Kontrolle muss die doppelte Spurstufe (zweimal -6 dB) erkennen: {fehler_db}"
        );
    }

    /// Zwei gleiche Schichten auf zwei Spuren, dieselbe Quelle, dieselbe Lage.
    /// Umgekehrte Polarität und 0 ms Versatz löschen sie aus; umgekehrte Polarität und
    /// eine halbe Periode Versatz addieren sie. Beides ohne einen einzigen
    /// Sonderfall im Mischer: Die Polarität ist das Vorzeichen von `gain`, der Versatz
    /// ein anderer `quelle_start_s`.
    #[test]
    fn polaritaet_und_zeitlage_loeschen_und_addieren_zwei_basslayer() {
        use crate::projekt::pegel::{quellstart_mit_versatz, wirksamer_pegel};
        let ordner = tempordner("basslayer");
        let rate = 48_000u32;
        let hz = 60.0;
        let halbe_periode_ms = 1000.0 / hz / 2.0;
        let quelle = schreib_sinus(&ordner, "bass.wav", hz, 3 * rate as usize, rate);

        let schicht = |spur: usize, umgekehrt: bool, versatz_ms: f64| Clip {
            pfad: quelle.clone(),
            start_takt: 0.0,
            laenge_takte: 0.5,
            quelle_start_s: quellstart_mit_versatz(1.0, versatz_ms),
            gain: wirksamer_pegel(1.0, umgekehrt),
            spur,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        };
        let auftrag = |zweite: Option<Clip>| {
            let mut clips = vec![schicht(0, false, 0.0)];
            clips.extend(zweite);
            Auftrag {
                tempo: 120.0,
                abtastrate: rate,
                master_db: 0.0,
                // Zwei neutrale Spuren: dieselbe Panoramadämpfung für
                // beide Schichten, also kürzt sie sich beim Vergleich weg.
                spuren: vec![Spur::default(), Spur::default()],
                clips,
            }
        };
        // Nur in der Mitte messen: An den Kanten sitzt die 5-ms-Hülle, und
        // die versetzte Schicht liest dort vor ihrem eigenen Anfang.
        let mitte_max = |g: &Gemischt| -> f32 {
            let von = g.frames / 4;
            let bis = g.frames * 3 / 4;
            (von..bis).fold(0.0f32, |m, n| m.max(g.pcm[n * 2].abs()))
        };

        let allein = mitte_max(&rendere(&auftrag(None)).unwrap());
        assert!(allein > 0.1, "die eine Schicht klingt: {allein}");

        let ausgeloescht = mitte_max(&rendere(&auftrag(Some(schicht(1, true, 0.0)))).unwrap());
        assert!(
            ausgeloescht < allein * 1e-4,
            "umgekehrt und ohne Versatz muss Stille sein: {ausgeloescht} gegen {allein}"
        );

        let addiert =
            mitte_max(&rendere(&auftrag(Some(schicht(1, true, halbe_periode_ms)))).unwrap());
        assert!(
            (addiert / allein - 2.0).abs() < 0.02,
            "umgekehrt und eine halbe Periode versetzt muss doppelt sein: \
             {addiert} gegen {allein}"
        );

        // Kontrolle. Ohne die Umkehr ist es genau umgekehrt: 0 ms addieren, eine
        // halbe Periode löscht aus.
        let ohne_umkehr = mitte_max(&rendere(&auftrag(Some(schicht(1, false, 0.0)))).unwrap());
        assert!(
            (ohne_umkehr / allein - 2.0).abs() < 0.02,
            "ohne Umkehr und ohne Versatz: {ohne_umkehr} gegen {allein}"
        );
        let ohne_umkehr_versetzt =
            mitte_max(&rendere(&auftrag(Some(schicht(1, false, halbe_periode_ms)))).unwrap());
        assert!(
            ohne_umkehr_versetzt < allein * 1e-4,
            "ohne Umkehr, halbe Periode: {ohne_umkehr_versetzt} gegen {allein}"
        );
    }

    /// Versucht, eine Datei zum Schreiben zu öffnen, wie es ein fremdes Programm täte (Tag-Editor,
    /// DAW), und gibt den Fehlercode des Betriebssystems zurück. Der Griff wird sofort wieder
    /// geschlossen und schreibt nichts.
    #[cfg(windows)]
    fn schreibversuch(pfad: &Path) -> Option<i32> {
        std::fs::OpenOptions::new()
            .write(true)
            .open(pfad)
            .err()
            .map(|e| e.raw_os_error().unwrap_or(-1))
    }

    /// Der Export über eine Zieldatei, die ein Deck geladen hält, gelingt.
    ///
    /// Ein Deck hält seine Quelle mit `FILE_SHARE_READ | FILE_SHARE_DELETE`, ohne Schreibfreigabe (`Quellanker`).
    #[cfg(windows)]
    #[test]
    fn ein_export_ueber_eine_vom_deck_gehaltene_zieldatei_gelingt_und_das_deck_liest_die_alte() {
        use crate::ressourcen::quellanker::{GriffQuelle, Quellanker};
        use std::io::Read;

        let ordner = tempordner("ziel-gehalten");
        let ziel = ordner.pfad().join("schnitte");
        let _wachter = export_ordner_umlenken(ziel.clone());
        let erste = exportiere_mit_abbruch(
            &export_auftrag(ordner.pfad(), 0.25, 1.0),
            &schlichter_wunsch("beat", &[]),
            &mut || false,
            &mut |_| {},
        )
        .expect("der erste Export");
        let pfad = erste[0].pfad.clone();
        let alt = std::fs::read(&pfad).unwrap();

        // Das Deck hält die Datei: ein Griff ohne Schreibfreigabe, mit der Länge dieser Fassung.
        let deck =
            std::sync::Arc::new(Quellanker::oeffnen(&pfad).expect("das Deck hält die Datei"));
        assert_eq!(
            schreibversuch(&pfad),
            Some(32),
            "Voraussetzung des Tests: Mit gehaltener Datei scheitert ein fremdes Schreiben"
        );

        // Derselbe Name noch einmal, mit anderem Inhalt (Pegel 0,5 statt 0,25).
        let zweite = exportiere_mit_abbruch(
            &export_auftrag(ordner.pfad(), 0.5, 1.0),
            &schlichter_wunsch("beat", &[]),
            &mut || false,
            &mut |_| {},
        )
        .expect("der zweite Export über die gehaltene Zieldatei muss gelingen");
        assert_eq!(zweite[0].pfad, pfad);
        let neu = std::fs::read(&pfad).unwrap();
        assert_ne!(neu, alt, "der Pfad trägt jetzt die neue Fassung");

        // Das Deck liest die alte Fassung bitgleich weiter.
        let mut quelle = GriffQuelle::neu(std::sync::Arc::clone(&deck), alt.len() as u64);
        let mut gelesen = Vec::new();
        quelle.read_to_end(&mut gelesen).unwrap();
        assert_eq!(gelesen, alt, "das Deck spielt die alte Fassung zu Ende");
        // Und nichts bleibt liegen: keine Temp-Datei neben dem Ziel.
        let mut namen: Vec<String> = std::fs::read_dir(&ziel)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        namen.sort();
        // Ohne Familienwunsch liegt neben dem Ziel nur das Ziel.
        assert_eq!(
            namen,
            vec!["beat.wav".to_string()],
            "Rest im Ziel: {namen:?}"
        );
    }

    /// Ein fremder Schreibgriff auf eine Quelle lehnt den Export ab — mit dem Satz.
    ///
    /// Eine Fassung unter einem offenen Schreiber ist keine (der Zeitstempel stimmt erst, wenn dessen Griff
    /// schliesst).
    ///
    /// Ohne die Lease gelänge der Export trotz des fremden Schreibers.
    #[cfg(windows)]
    #[test]
    fn ein_fremder_schreibgriff_auf_eine_quelle_lehnt_den_export_mit_dem_satz_ab() {
        let ordner = tempordner("fremder-schreiber");
        let ziel = ordner.pfad().join("schnitte");
        let _wachter = export_ordner_umlenken(ziel.clone());
        let auftrag = export_auftrag(ordner.pfad(), 0.25, 1.0);
        let quelle = auftrag.clips[0].pfad.clone();

        let fremd = std::fs::OpenOptions::new()
            .write(true)
            .open(&quelle)
            .expect("ein fremdes Programm öffnet die Quelle zum Schreiben");
        let fehler = exportiere_mit_abbruch(
            &auftrag,
            &schlichter_wunsch("beat", &[]),
            &mut || false,
            &mut |_| {},
        )
        .expect_err("ein offener fremder Schreiber muss den Export ablehnen");
        match &fehler {
            SchnittFehler::Quelleninfo { pfad, grund } => {
                assert_eq!(pfad, &quelle);
                assert_eq!(
                    grund,
                    &Fassungsfehler::Belegt.to_string(),
                    "der Satz kommt wörtlich aus Fassungsfehler::Belegt"
                );
            }
            anderes => panic!("erwartet Quelleninfo mit dem Satz, war: {anderes}"),
        }
        assert!(
            fehler.to_string().contains("von einem anderen Programm"),
            "Meldung: {fehler}"
        );
        assert!(
            !ziel.join("beat.wav").exists(),
            "eine abgelehnte Arbeit hinterlässt keine Datei"
        );
        drop(fremd);

        // Kontrolle: ohne fremden Griff läuft er, und die Datei ist bitgleich dem ungehaltenen Renderer.
        let dateien = exportiere_mit_abbruch(
            &auftrag,
            &schlichter_wunsch("beat", &[]),
            &mut || false,
            &mut |_| {},
        )
        .expect("ohne fremden Griff gelingt der Export");
        let geschrieben = lies_wav_zurueck(&dateien[0].pfad);
        let referenz = rendere(&auftrag).expect("der ungehaltene Renderer");
        assert_eq!(geschrieben.len(), referenz.pcm.len());
        assert!(
            geschrieben
                .iter()
                .zip(&referenz.pcm)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "mit gehaltener Quelle ist die Datei Bit für Bit die des ungehaltenen Renderers"
        );
    }

    /// Der Export hält die Lease für die Dauer seiner Arbeit — und gibt sie danach frei.
    ///
    /// Mit der Lease scheitert jeder Versuch mit `ERROR_SHARING_VIOLATION` (32); danach, nach der Rückkehr,
    /// gelingt er wieder. Ohne die Lease gelängen die Versuche (`None`).
    #[cfg(windows)]
    #[test]
    fn der_export_haelt_seine_quellen_waehrend_der_arbeit_und_gibt_sie_danach_frei() {
        let ordner = tempordner("haelt");
        let ziel = ordner.pfad().join("schnitte");
        let _wachter = export_ordner_umlenken(ziel);
        let auftrag = export_auftrag(ordner.pfad(), 0.25, 1.0);
        let quelle = auftrag.clips[0].pfad.clone();
        assert_eq!(schreibversuch(&quelle), None, "vorher ist die Quelle frei");

        let mut versuche: Vec<Option<i32>> = Vec::new();
        exportiere_mit_abbruch(
            &auftrag,
            &schlichter_wunsch("beat", &[]),
            &mut || false,
            &mut |_| versuche.push(schreibversuch(&quelle)),
        )
        .expect("der Export");
        assert!(
            versuche.len() >= 2,
            "der Melder lief nur {} mal: Das Maß sieht die Arbeit nicht",
            versuche.len()
        );
        assert!(
            versuche.iter().all(|v| *v == Some(32)),
            "während des Exports muss jedes fremde Schreiben scheitern: {versuche:?}"
        );
        assert_eq!(
            schreibversuch(&quelle),
            None,
            "nach dem Export ist die Quelle wieder frei"
        );
    }

    /// Hier kommt der Abbruch über `soll_abbrechen` (im Betrieb: der Schein des Brokers), sobald der erste
    /// Fortschritt gemeldet ist. Jede Abfrage danach ist ein Augenblick, in dem die Arbeit den Abbruch gesehen
    /// hat und noch nicht zurückgekehrt ist; dort — und im Fortschritt davor — scheitert jedes fremde Schreiben
    /// mit `ERROR_SHARING_VIOLATION` (32). Erst nach der Rückkehr ist die Quelle frei.
    #[cfg(windows)]
    #[test]
    fn ein_abgebrochener_export_haelt_seine_quellen_bis_der_worker_endet() {
        let ordner = tempordner("probe-b-abbruch");
        let ziel = ordner.pfad().join("schnitte");
        let _wachter = export_ordner_umlenken(ziel);
        let auftrag = export_auftrag(ordner.pfad(), 0.25, 1.0);
        let quelle = auftrag.clips[0].pfad.clone();
        assert_eq!(schreibversuch(&quelle), None, "vorher ist die Quelle frei");

        let abgebrochen = std::cell::Cell::new(false);
        let versuche = std::cell::RefCell::new(Vec::<(&'static str, Option<i32>)>::new());
        let ergebnis = exportiere_mit_abbruch(
            &auftrag,
            &schlichter_wunsch("beat", &[]),
            &mut || {
                if abgebrochen.get() {
                    versuche
                        .borrow_mut()
                        .push(("nach dem Abbruch", schreibversuch(&quelle)));
                }
                abgebrochen.get()
            },
            &mut |_| {
                versuche
                    .borrow_mut()
                    .push(("im Fortschritt", schreibversuch(&quelle)));
                abgebrochen.set(true);
            },
        );
        assert!(
            matches!(ergebnis, Err(SchnittFehler::Abgebrochen)),
            "der Export muss abgebrochen enden"
        );
        let versuche = versuche.into_inner();
        assert!(
            versuche.iter().any(|(wann, _)| *wann == "nach dem Abbruch"),
            "die Arbeit hat den Abbruch nie abgefragt: Das Maß sieht den abgebrochenen Worker nicht {versuche:?}"
        );
        assert!(
            versuche.iter().all(|(_, v)| *v == Some(32)),
            "bis der Worker endet, muss jedes fremde Schreiben scheitern: {versuche:?}"
        );
        assert_eq!(
            schreibversuch(&quelle),
            None,
            "nach der Rückkehr des Workers ist die Quelle wieder frei"
        );
    }

    /// Stumme Quellen werden nicht gehalten: Eine gesperrte oder fehlende Datei auf einer
    /// stummen Spur lässt den Export nicht scheitern — dieselbe Regel wie beim Vermessen.
    #[cfg(windows)]
    #[test]
    fn eine_gesperrte_quelle_auf_einer_stummen_spur_stoert_den_export_nicht() {
        let ordner = tempordner("probe-stumm");
        let ziel = ordner.pfad().join("schnitte");
        let _wachter = export_ordner_umlenken(ziel);
        let mut auftrag = export_auftrag(ordner.pfad(), 0.25, 1.0);
        let stumm_pfad = schreib_ton(ordner.pfad(), "stumm.wav", 0.1, 4_800, 48_000);
        auftrag.clips.push(Clip {
            pfad: stumm_pfad.clone(),
            spur: 1,
            ..auftrag.clips[0].clone()
        });
        auftrag.spuren = vec![
            Spur::default(),
            Spur {
                stumm: true,
                ..Spur::default()
            },
        ];
        let _fremd = std::fs::OpenOptions::new()
            .write(true)
            .open(&stumm_pfad)
            .expect("ein fremder Schreiber auf der stummen Quelle");
        exportiere_mit_abbruch(
            &auftrag,
            &schlichter_wunsch("beat", &[]),
            &mut || false,
            &mut |_| {},
        )
        .expect("eine stumme, gesperrte Quelle darf den Export nicht aufhalten");
    }

    // Das Ersetzen per rename muss die Lease erlauben: Danach trägt der Pfad eine andere Datei, und
    // ein Export, der ihn pro Clip neu öffnet, mischt zwei Fassungen. Die Probe unten tut genau das —
    // mitten im Export, gleich lang, rategleich, ohne dass ein Header oder ein Budget es bemerkt.

    #[cfg(windows)]
    struct MutantWaechter;

    #[cfg(windows)]
    impl MutantWaechter {
        fn setze(an: bool) -> Self {
            MUTANT_PFAD_NEU_OEFFNEN.with(|z| z.set(an));
            Self
        }
    }

    #[cfg(windows)]
    impl Drop for MutantWaechter {
        fn drop(&mut self) {
            MUTANT_PFAD_NEU_OEFFNEN.with(|z| z.set(false));
        }
    }

    /// Zwei Clips derselben Quelle auf zwei Spuren: Clip 1 liest ihre erste halbe Sekunde, Clip 2 die
    /// zweite. Mit einem Stem je Spur (`stems`) gibt es damit drei Stellen, die nach dem Austausch der
    /// Datei lesen: den zweiten Clip des Mixes und beide Stems.
    #[cfg(windows)]
    fn ersetzungs_auftrag(quelle: &Path, dehnung: f64) -> Auftrag {
        let clip = |spur: usize, start_takt: f64, quelle_start_s: f64| Clip {
            pfad: quelle.to_path_buf(),
            start_takt,
            laenge_takte: 0.25,
            quelle_start_s,
            gain: 1.0,
            spur,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung,

            lokaler_warp: None,
        };
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            spuren: vec![Spur::default(), Spur::default()],
            clips: vec![clip(0, 0.0, 0.0), clip(1, 0.25, 0.5)],
        }
    }

    /// Ein Export mit Stems (Mix, Stem Spur 1, Stem Spur 2), zurückgelesen als PCM. `austausch` ist
    /// `(Ersatz, Quelle)`: Nach dem ersten Clip des Mixes — der zweiten Fortschrittsmeldung mit
    /// `anteil > 0` — wird der Ersatz per `rename` über die Quelle gesetzt, wie es ein Programm täte, das
    /// die Datei speichert, während der Export läuft.
    #[cfg(windows)]
    fn ersetzungs_export(
        auftrag: &Auftrag,
        name: &str,
        austausch: Option<(&Path, &Path)>,
        mutant: bool,
    ) -> Vec<Vec<f32>> {
        let mut wunsch = schlichter_wunsch(name, &[]);
        wunsch.stems = true;
        let mut ersetzt = false;
        let wachter = MutantWaechter::setze(mutant);
        let dateien = exportiere_mit_abbruch(auftrag, &wunsch, &mut || false, &mut |f| {
            if let Some((ersatz, quelle)) = austausch
                && !ersetzt
                && f.anteil > 0.0
            {
                std::fs::rename(ersatz, quelle)
                    .expect("das Ersetzen per rename muss unter der Lease erlaubt bleiben");
                ersetzt = true;
            }
        })
        .expect("der Export");
        drop(wachter);
        assert_eq!(
            ersetzt,
            austausch.is_some(),
            "die Probe hat den Austausch {} ausgeführt",
            if austausch.is_some() {
                "nicht"
            } else {
                "unerwartet"
            }
        );
        assert_eq!(dateien.len(), 3, "Mix und zwei Stems");
        dateien.iter().map(|d| lies_wav_zurueck(&d.pfad)).collect()
    }

    #[cfg(windows)]
    fn gleich_bitweise(a: &[Vec<f32>], b: &[Vec<f32>]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|(x, y)| {
                x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits())
            })
    }

    /// Die negative Produktionsprobe: ein Rename mitten im Export mischt keine zwei Fassungen.
    ///
    /// Quelle A (0,25) wird gehalten, Clip 1 liest sie; dann ersetzt `rename` den Pfad atomar durch eine
    /// gleich lange, rategleiche Quelle B (0,5); danach lesen Clip 2 und beide Stems. Erlaubt ist
    /// vollständig A oder ein klarer Abbruch — nie ein gemischtes Ergebnis.
    #[cfg(windows)]
    #[test]
    fn ein_rename_der_quelle_mitten_im_export_mischt_keine_zwei_fassungen() {
        for dehnung in [1.0, 1.03] {
            let ordner = tempordner(&format!("rename-{dehnung}"));
            let ziel = ordner.pfad().join("schnitte");
            let _wachter = export_ordner_umlenken(ziel);
            let quelle = |name: &str, wert: f32| {
                schreib_ton(ordner.pfad(), &format!("{name}.wav"), wert, 48_000, 48_000)
            };

            // Der Massstab: derselbe Export ohne Austausch — vollständig A, und vollständig B.
            let nur_a = ersetzungs_export(
                &ersetzungs_auftrag(&quelle("ref-a", 0.25), dehnung),
                "ref-a",
                None,
                false,
            );
            let nur_b = ersetzungs_export(
                &ersetzungs_auftrag(&quelle("ref-b", 0.5), dehnung),
                "ref-b",
                None,
                false,
            );
            assert!(
                !gleich_bitweise(&nur_a, &nur_b),
                "Vorbedingung: A und B klingen verschieden (dehnung {dehnung})"
            );

            // Die Probe: A wird gehalten, mitten im Export setzt rename B über den Pfad.
            let a = quelle("probe-a", 0.25);
            let b = quelle("probe-b", 0.5);
            let auftrag = ersetzungs_auftrag(&a, dehnung);
            let probe = ersetzungs_export(&auftrag, "probe", Some((&b, &a)), false);
            assert!(
                (lies_wav_zurueck(&a)[0] - 0.5).abs() < 1e-6,
                "Vorbedingung: Der Pfad trägt jetzt B"
            );
            assert!(
                gleich_bitweise(&probe, &nur_a),
                "Mix und Stems müssen vollständig aus A sein (dehnung {dehnung}); Abweichung je Datei: {:?}",
                probe
                    .iter()
                    .zip(&nur_a)
                    .map(|(x, y)| x
                        .iter()
                        .zip(y)
                        .filter(|(p, q)| p.to_bits() != q.to_bits())
                        .count())
                    .collect::<Vec<_>>()
            );

            // Ein neues Laden danach darf vollständig B liefern: Der Pfad trägt B, der neue Export hält ihn.
            let danach = ersetzungs_export(&auftrag, "danach", None, false);
            assert!(
                gleich_bitweise(&danach, &nur_b),
                "ein neuer Export über den ersetzten Pfad ist vollständig B (dehnung {dehnung})"
            );

            // Kontrolle: Der Austausch ist an den fertigen Dateien zu sehen — Mix und Stems
            // tragen B.
            let a = quelle("mutant-a", 0.25);
            let b = quelle("mutant-b", 0.5);
            let auftrag = ersetzungs_auftrag(&a, dehnung);
            let mutant = ersetzungs_export(&auftrag, "mutant", Some((&b, &a)), true);
            assert!(
                !gleich_bitweise(&mutant, &nur_a),
                "der Mutant (Pfad neu öffnen) hätte unbemerkt durchgehen müssen: Die Probe sieht ihn nicht (dehnung {dehnung})"
            );
            assert!(
                gleich_bitweise(&mutant[1..], &nur_b[1..]),
                "im Mutanten stehen die Stems vollständig aus B (dehnung {dehnung})"
            );
            if dehnung == 1.0 {
                // Ohne Warp-Speicher liest auch der zweite Clip des Mixes über den Pfad: B im zweiten
                // Halbbild, A im ersten — ein gemischter Mix.
                assert!(
                    !gleich_bitweise(&mutant[..1], &nur_a[..1])
                        && !gleich_bitweise(&mutant[..1], &nur_b[..1]),
                    "der Mutant mischt: weder A noch B als Ganzes"
                );
            }
        }
    }

    /// Der Bestand liest die gehaltene Fassung — und nur die.
    ///
    /// Direkt am `Quellenbestand`, ohne Export: A wird gehalten, `rename` setzt eine längere Datei B
    /// über den Pfad. Der alte Bestand liest A (Länge und Samples), ein neu genommener Bestand liest
    /// B.
    #[cfg(windows)]
    #[test]
    fn ein_quellenbestand_liest_die_gehaltene_fassung_und_ein_neuer_die_neue() {
        let ordner = tempordner("bestand");
        let a = schreib_ton(ordner.pfad(), "a.wav", 0.25, 48_000, 48_000);
        let b = schreib_ton(ordner.pfad(), "b.wav", 0.5, 96_000, 48_000);
        let auftrag = ersetzungs_auftrag(&a, 1.0);
        let bestand = Quellenbestand::halte(&auftrag, &mut || false).expect("A wird gehalten");

        std::fs::rename(&b, &a).expect("rename über die gehaltene Quelle muss erlaubt bleiben");
        let alt = bestand.lade(&a, usize::MAX).expect("A über den Griff");
        assert_eq!(alt.frames(), 48_000, "der Griff liest die Länge von A");
        assert!(
            (0..alt.frames()).all(|i| alt.frame(i) == (0.25, 0.25)),
            "und die Samples von A"
        );

        let neu = Quellenbestand::halte(&auftrag, &mut || false).expect("B wird neu gehalten");
        let neu_geladen = neu.lade(&a, usize::MAX).expect("B über den neuen Griff");
        assert_eq!(neu_geladen.frames(), 96_000, "ein neues Halten sieht B");
        assert_eq!(neu_geladen.frame(0), (0.5, 0.5));
        assert!(
            !Arc::ptr_eq(
                bestand.haltung(&a).unwrap().anker(),
                neu.haltung(&a).unwrap().anker()
            ),
            "zwei Zeitpunkte, zwei Griffe"
        );

        // Zwei Schreibweisen derselben Datei: eine Haltung, ein Griff.
        let umweg = ordner.pfad().join(".").join("a.wav");
        let mut zwei = auftrag.clone();
        zwei.clips[1].pfad = umweg.clone();
        let doppelt = Quellenbestand::halte(&zwei, &mut || false).expect("beide Schreibweisen");
        assert!(
            Arc::ptr_eq(
                doppelt.haltung(&a).unwrap().anker(),
                doppelt.haltung(&umweg).unwrap().anker()
            ),
            "dieselbe Datei in zwei Schreibweisen teilt sich einen Griff"
        );
    }

    /// Der Griff dekodiert Bit für Bit wie der Pfad — WAV und FLAC. Ohne diese Probe wäre „der Export
    /// liest über den Griff“ eine Behauptung über einen Weg, der den Ton ändern könnte. Er tut es nicht.
    #[test]
    fn der_griff_dekodiert_bitgleich_zum_pfad() {
        let ordner = tempordner("griff-bitgleich");
        let pcm: Vec<f32> = (0..9_600)
            .flat_map(|n| {
                let v = (n as f32 * 0.07).sin() * 0.4;
                [v, -v * 0.5]
            })
            .collect();
        let wav = ordner.join("ton.wav");
        schreibe_wav(&wav, &pcm, 48_000).unwrap();
        let flac = ordner.join("ton.flac");
        schreibe_datei(&flac, &pcm, 48_000, Format::Flac).unwrap();

        for pfad in [wav, flac] {
            let auftrag = Auftrag {
                tempo: 120.0,
                abtastrate: 48_000,
                master_db: 0.0,
                spuren: Vec::new(),
                clips: vec![stem_clip(pfad.clone())],
            };
            let bestand = Quellenbestand::halte(&auftrag, &mut || false).expect("gehalten");
            let ueber_griff = bestand.lade(&pfad, usize::MAX).expect("über den Griff");
            let ueber_pfad = decode::lade(&pfad).expect("über den Pfad");
            assert_eq!(ueber_griff.frames(), ueber_pfad.frames(), "{pfad:?}");
            assert!(
                (0..ueber_pfad.frames()).all(|i| {
                    let (a, b) = (ueber_griff.frame(i), ueber_pfad.frame(i));
                    a.0.to_bits() == b.0.to_bits() && a.1.to_bits() == b.1.to_bits()
                }),
                "der Griff dekodiert nicht bitgleich zum Pfad: {pfad:?}"
            );
        }
    }

    #[test]
    fn vorhoeren_ist_float_export_master_minus_sechs_einmal() {
        use crate::audio::masterauftrag::MasterSchnappschuss;
        let o = tempordner("preview-export");
        let rate = 48_000;
        let pfad = schreib_ton(&o, "quelle.wav", 0.25, 48_000, rate);
        let mut p = crate::projekt::Project::with_id(
            crate::projekt::ObjectId("pcm".into()),
            "Master".into(),
        );
        p.master.channel.gain_db = -6.0;
        let a = MasterSchnappschuss::aus_projekt(
            &p,
            crate::projekt::ObjectId("probe-master".into()),
            "Projektmaster -6".into(),
            120.0,
        )
        .unwrap();
        let master = a.mastermix().unwrap();
        let mut auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: rate,
            clips: vec![stem_clip(pfad)],
            spuren: Vec::new(),
            master_db: 0.0,
        };
        let mix = rendere_vorhoeren(&auftrag, None, false, Some(&master), &mut || false).unwrap();
        let roh = rendere(&auftrag).unwrap();
        let float_export =
            crate::audio::mastermix::rendere(&roh.pcm, rate, &master, &mut || false).unwrap();
        assert_eq!(
            mix.pcm, float_export,
            "derselbe PCM- und Masterweg wie Float32-Export"
        );
        let erwartet = 0.25 * crate::audio::dsp::db_zu_linear(-6.0);
        assert!(
            (mix.pcm[24_000] - erwartet).abs() < 1e-6,
            "Projektgain -6dB wirkt einmal: {} vs {erwartet}",
            mix.pcm[24_000]
        );
        auftrag.master_db = -6.0;
        let doppelt =
            rendere_vorhoeren(&auftrag, None, false, Some(&master), &mut || false).unwrap();
        assert!(
            (mix.pcm[24_000] - doppelt.pcm[24_000]).abs() > 0.05,
            "Kontrolle erkennt einen doppelten Projektpegel"
        );
    }
    /// Echter Wiederholungsexport: Ein Schreibfehler darf das vorhandene Ziel nicht
    /// durch den nachgelagerten Cleanup loeschen.
    #[test]
    fn ein_schreibfehler_behaelt_das_vorhandene_exportziel_bitgleich() {
        let ordner = tempordner("altziel-schreibfehler");
        let ziel = ordner.pfad().join("schnitte");
        let _umleitung = export_ordner_umlenken(ziel.clone());
        let mut auftrag = export_auftrag(ordner.pfad(), 0.25, 1.0);
        let wunsch = schlichter_wunsch("wiederholung", &[]);
        let fertig = exportiere_mit_abbruch(&auftrag, &wunsch, &mut || false, &mut |_| {}).unwrap();
        let vorher = std::fs::read(&fertig[0].pfad).unwrap();
        auftrag.clips[0].gain = 0.5;
        SCHREIBGRENZE.with(|z| z.set(Some(4096)));
        let fehler = exportiere_mit_abbruch(&auftrag, &wunsch, &mut || false, &mut |_| {});
        SCHREIBGRENZE.with(|z| z.set(None));
        assert!(matches!(fehler, Err(SchnittFehler::Datei(_))));
        assert_eq!(
            std::fs::read(&fertig[0].pfad).expect("das alte Ziel muss bestehen bleiben"),
            vorher
        );
        assert_eq!(
            std::fs::read_dir(&ziel).unwrap().count(),
            fertig.len(),
            "kein Temp- oder Teilergebnis"
        );
        // Positive Kontrolle: Ohne Schreibfehler wird derselbe Name wirklich ersetzt.
        let neu = exportiere_mit_abbruch(&auftrag, &wunsch, &mut || false, &mut |_| {}).unwrap();
        assert_ne!(std::fs::read(&neu[0].pfad).unwrap(), vorher);
        assert_eq!(std::fs::read_dir(&ziel).unwrap().count(), neu.len());
    }

    /// Der Mix ist bereits fertig geschrieben, der erste Stem schreibt wirklich.
    /// Der ganze abgebrochene Auftrag muss die vorherige Ausgabe bewahren.
    #[test]
    fn ein_abbruch_im_stem_behaelt_alten_mix_stem_und_cue_bitgleich() {
        let ordner = tempordner("altziel-stem-abbruch");
        let ziel = ordner.pfad().join("schnitte");
        let _umleitung = export_ordner_umlenken(ziel.clone());
        let mut auftrag = export_auftrag(ordner.pfad(), 0.25, 1.0);
        let wunsch = Exportwunsch {
            stems: true,
            stem_spuren: None,
            cue_sheet: true,
            ..schlichter_wunsch("paket", &[])
        };
        let fertig = exportiere_mit_abbruch(&auftrag, &wunsch, &mut || false, &mut |_| {}).unwrap();
        assert_eq!(fertig.len(), 3, "Mix, ein realer Stem und Cue");
        let vorher: Vec<_> = fertig
            .iter()
            .map(|d| (d.pfad.clone(), std::fs::read(&d.pfad).unwrap()))
            .collect();
        auftrag.clips[0].gain = 0.5;
        let abbrechen = std::cell::Cell::new(false);
        let schrieb_stem = std::cell::Cell::new(false);
        let fehler = exportiere_mit_abbruch(&auftrag, &wunsch, &mut || abbrechen.get(), &mut |f| {
            if f.spur == Some(0) && f.frames > 96_000 {
                schrieb_stem.set(true);
                abbrechen.set(true);
            }
        });
        assert!(
            schrieb_stem.get(),
            "der Abbruch trifft den echten Stemwriter"
        );
        assert!(matches!(fehler, Err(SchnittFehler::Abgebrochen)));
        let veroeffentlicht = vorher.len();
        for (pfad, bytes) in vorher {
            assert_eq!(
                std::fs::read(&pfad).expect("jedes vorherige Ziel muss bestehen bleiben"),
                bytes
            );
        }
        assert_eq!(
            std::fs::read_dir(&ziel).unwrap().count(),
            veroeffentlicht,
            "keine Teile oder Backups"
        );
    }

    #[cfg(windows)]
    #[test]
    fn ein_echter_temp_loeschfehler_meldet_reste_statt_sauberen_abbruch() {
        use std::cell::{Cell, RefCell};
        use std::os::windows::fs::OpenOptionsExt;
        let ordner = tempordner("echter-cleanupfehler");
        let ziel = ordner.pfad().join("schnitte");
        let _umleitung = export_ordner_umlenken(ziel.clone());
        let auftrag = export_auftrag(ordner.pfad(), 0.25, 1.0);
        let wunsch = schlichter_wunsch("heil", &[]);
        let alt = exportiere_mit_abbruch(&auftrag, &wunsch, &mut || false, &mut |_| {}).unwrap();
        let bytes = std::fs::read(&alt[0].pfad).unwrap();
        let cancel = Cell::new(false);
        let halter = RefCell::new(None::<std::fs::File>);
        let temp = RefCell::new(None::<PathBuf>);
        let e = exportiere_mit_abbruch(&auftrag, &wunsch, &mut || cancel.get(), &mut |f| {
            if f.frames > 0 && !cancel.get() {
                let p = std::fs::read_dir(&ziel)
                    .unwrap()
                    .map(|x| x.unwrap().path())
                    .find(|p| p.extension().is_some_and(|x| x == "exportiert"))
                    .expect("eigenes echtes Writerziel");
                *halter.borrow_mut() = Some(
                    std::fs::OpenOptions::new()
                        .read(true)
                        .share_mode(1 | 2)
                        .open(&p)
                        .unwrap(),
                );
                *temp.borrow_mut() = Some(p);
                cancel.set(true);
            }
        })
        .unwrap_err();
        assert!(cancel.get());
        assert!(matches!(&e, SchnittFehler::Bereinigung { .. }));
        let rest = temp.borrow().clone().unwrap();
        assert!(rest.exists(), "wirklich blockierter Cleanup");
        assert!(e.to_string().contains(&rest.display().to_string()));
        assert_eq!(std::fs::read(&alt[0].pfad).unwrap(), bytes);
        halter.borrow_mut().take();
        std::fs::remove_file(rest).unwrap();
        assert_eq!(std::fs::read_dir(&ziel).unwrap().count(), alt.len());
    }

    #[test]
    fn eine_kollidierende_stem_vorlage_veraendert_keine_alte_exportdatei() {
        let ordner = tempordner("vorlage-kollision");
        let ziel = ordner.pfad().join("schnitte");
        let _umleitung = export_ordner_umlenken(ziel.clone());
        let auftrag = export_auftrag(ordner.pfad(), 0.25, 1.0);
        let alt_wunsch = Exportwunsch {
            cue_sheet: true,
            ..schlichter_wunsch("alt", &[])
        };
        let alt =
            exportiere_mit_abbruch(&auftrag, &alt_wunsch, &mut || false, &mut |_| {}).unwrap();
        let vorher: Vec<_> = alt
            .iter()
            .map(|x| (x.pfad.clone(), std::fs::read(&x.pfad).unwrap()))
            .collect();
        let wunsch = Exportwunsch {
            stems: true,
            namensvorlage: Some("{projekt}"),
            ..alt_wunsch
        };
        let e = exportiere_mit_abbruch(&auftrag, &wunsch, &mut || false, &mut |_| {}).unwrap_err();
        assert!(matches!(&e, SchnittFehler::Datei(_)));
        assert!(e.to_string().contains("mehrere Exportdateien"));
        let veroeffentlicht = vorher.len();
        for (p, b) in vorher {
            assert_eq!(std::fs::read(p).unwrap(), b);
        }
        assert_eq!(std::fs::read_dir(&ziel).unwrap().count(), veroeffentlicht);
    }

    #[test]
    fn abbruch_des_echten_flac_writers_erhaelt_das_alte_flac_bitgleich() {
        let ordner = tempordner("flac-altziel");
        let ziel = ordner.pfad().join("schnitte");
        let _umleitung = export_ordner_umlenken(ziel.clone());
        let mut auftrag = export_auftrag(ordner.pfad(), 0.25, 1.0);
        let wunsch = Exportwunsch {
            format: Format::Flac,
            ..schlichter_wunsch("alt-flac", &[])
        };
        let alt = exportiere_mit_abbruch(&auftrag, &wunsch, &mut || false, &mut |_| {}).unwrap();
        let bytes = std::fs::read(&alt[0].pfad).unwrap();
        auftrag.clips[0].gain = 0.5;
        let cancel = std::cell::Cell::new(false);
        let e = exportiere_mit_abbruch(&auftrag, &wunsch, &mut || cancel.get(), &mut |f| {
            if f.frames > 0 {
                cancel.set(true);
            }
        })
        .unwrap_err();
        assert!(
            cancel.get(),
            "der echte FLAC-Writer muss Daten geschrieben haben"
        );
        assert!(matches!(e, SchnittFehler::Abgebrochen));
        assert_eq!(std::fs::read(&alt[0].pfad).unwrap(), bytes);
        assert_eq!(std::fs::read_dir(&ziel).unwrap().count(), 1);
    }
}
