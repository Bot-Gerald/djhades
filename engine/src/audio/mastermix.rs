//! Der Mastermix — das zweite Renderziel des Exports.
//!
//! Analyse-Pfad, offline. Nichts davon läuft im Audio-Callback und nichts davon fasst den laufenden
//! Callback an: Der Mastermix rechnet auf dem Renderthread des Exports, mit einem eigenen [`Mixer`], den er
//! beim Start baut und danach fallen lässt.
//!
//! ## Was der Mastermix ist
//!
//! Der Mastermix ist dieselbe Fläche durch den Master-Weg des Pults.
//!
//! ## Warum ein eigener Mixer und keine nachgebaute Kette
//!
//! Der Mastermix soll dieselben Bausteine und dasselbe Routing wie live haben.

use super::Effekttyp;
use super::dsp::{Band, Filterart};
use super::engine::Mixer;
use super::master::{Mastermodus, Masterqualitaet, lookahead_frames};
use super::schnitt::{BLOCK_FRAMES, RendererSeite, ringe};
use crate::commands::AudioBefehl;

#[path = "master_stream.rs"]
mod streaming;
pub(crate) use streaming::rendere_stream;

/// Wie viele Frames der Mixer je Aufruf rechnet — die Blockgrösse des Callbacks.
const BLOCK: usize = 480;

/// Wie lange der Mixer vor der Fläche schweigt, damit seine Rampen ankommen: Der Summenregler hat τ = 20 ms und
/// rastet nach rund neun Zeitkonstanten (0,18 s) ein; 0,4 s lassen den Mischregler, den Effekt-Send, den
/// Master-Filter und die Blende des Isolators zuverlässig oben ankommen.
const EINSCHWINGEN_S: f64 = 0.4;

/// Wie lange der Mixer ohne Effekt hinter der Fläche weiterrechnet: Isolator und Filter klingen in Millisekunden aus.
const AUSKLINGEN_OHNE_EFFEKT_S: f64 = 0.1;

/// Ein Schritt des eingefrorenen Pult-Zustands — ein `AudioBefehl`, den der Master-Weg kennt, als kopierbarer Wert.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Schritt {
    /// Ein Band des Master-Isolators (`AudioBefehl::MasterEqGain`).
    Isolator(Band, f32),
    /// Der Master-Filter: Art, Reglerstellung, Güte (`AudioBefehl::MasterFilter`).
    Filter(Filterart, f32, f32),
    /// Die Limiter-Stufe (`AudioBefehl::LimiterSetzen`).
    Limiter(u8),
    /// Der Ausgangsklang (`AudioBefehl::MasterAusgang`).
    Ausgang(Mastermodus, f32, Masterqualitaet),
    /// Der Effekt-Slot am Master (`AudioBefehl::EffektSetzen`).
    Effekt {
        typ: Effekttyp,
        send: f32,
        zeit_s: f32,
        laenge: f32,
        daempfung: f32,
    },
    /// Der Summenregler in Dezibel (`AudioBefehl::MasterGainDb`).
    SummenreglerDb(f32),
}

impl Schritt {
    /// Derselbe Befehl, den der Callback für dieses Pult bekäme.
    fn befehl(self) -> AudioBefehl {
        match self {
            Self::Isolator(band, gain) => AudioBefehl::MasterEqGain(band, gain),
            Self::Filter(art, stellung, guete) => AudioBefehl::MasterFilter(art, stellung, guete),
            Self::Limiter(stufe) => AudioBefehl::LimiterSetzen(stufe),
            Self::Ausgang(modus, drive, qualitaet) => {
                AudioBefehl::MasterAusgang(modus, drive, qualitaet)
            }
            Self::Effekt {
                typ,
                send,
                zeit_s,
                laenge,
                daempfung,
            } => AudioBefehl::EffektSetzen {
                typ,
                send,
                zeit_s,
                laenge,
                daempfung,
            },
            Self::SummenreglerDb(db) => AudioBefehl::MasterGainDb(db),
        }
    }
}

/// Der Master-Zustand des Pults, beim Start des Exports eingefroren.
///
/// Gebaut aus der Befehlsfolge, die das Pult beschreibt (`server::geraetewechsel::befehle` — dieselbe Folge, mit der ein
/// Gerätewechsel den neuen Stream herstellt): Behalten wird, was den Master-Weg betrifft — Isolator, Filter,
/// Limiter, Ausgangsklang, Effekt-Slot, Summenregler. Alles andere (Decks, Kanalzüge, Sequenzer, Cue, Booth) gehört
/// nicht dazu: Die Fläche kommt als fertiger Mix in den Master.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mastermix {
    schritte: Vec<Schritt>,
}

impl Mastermix {
    /// Filtert aus einer Befehlsfolge die Befehle des Master-Wegs.
    pub fn aus_befehlen<I>(befehle: I) -> Self
    where
        I: IntoIterator<Item = AudioBefehl>,
    {
        let mut schritte = Vec::new();
        for befehl in befehle {
            let schritt = match befehl {
                AudioBefehl::MasterEqGain(band, gain) => Schritt::Isolator(band, gain),
                AudioBefehl::MasterFilter(art, stellung, guete) => {
                    Schritt::Filter(art, stellung, guete)
                }
                AudioBefehl::LimiterSetzen(stufe) => Schritt::Limiter(stufe),
                AudioBefehl::MasterAusgang(modus, drive, qualitaet) => {
                    Schritt::Ausgang(modus, drive, qualitaet)
                }
                AudioBefehl::EffektSetzen {
                    typ,
                    send,
                    zeit_s,
                    laenge,
                    daempfung,
                } => Schritt::Effekt {
                    typ,
                    send,
                    zeit_s,
                    laenge,
                    daempfung,
                },
                AudioBefehl::MasterGainDb(db) => Schritt::SummenreglerDb(db),
                _ => continue,
            };
            schritte.push(schritt);
        }
        Self { schritte }
    }

    /// Wie viele Schritte der Zustand trägt (die Pult-Vorgabe: keiner) — für die Tests.
    #[cfg(test)]
    pub fn schritte(&self) -> usize {
        self.schritte.len()
    }

    /// Der Ausgangsklang, wie das Pult ihn stellt — sonst der Vorgabeklang des Callbacks (Transparent).
    fn modus(&self) -> Mastermodus {
        self.schritte
            .iter()
            .rev()
            .find_map(|s| match s {
                Schritt::Ausgang(modus, _, _) => Some(*modus),
                _ => None,
            })
            .unwrap_or(Mastermodus::Transparent)
    }

    /// Ob der Effekt-Slot etwas in die Fahne schickt: Der letzte Effektbefehl gilt, und sein Send ist über null.
    fn effekt_aktiv(&self) -> bool {
        self.schritte
            .iter()
            .rev()
            .find_map(|s| match s {
                Schritt::Effekt { send, .. } => Some(*send > 0.0),
                _ => None,
            })
            .unwrap_or(false)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Abgebrochen;

/// Wie viele Frames Stille der Mixer vor der Fläche bekommt (siehe [`EINSCHWINGEN_S`]), auf ganze Blöcke des
/// Abspielkopfs aufgerundet.
fn einschwing_frames(abtastrate: u32) -> usize {
    let frames = (EINSCHWINGEN_S * f64::from(abtastrate)).ceil() as usize;
    frames.div_ceil(BLOCK_FRAMES) * BLOCK_FRAMES
}

/// Die Länge der Leitung der Ausgangsstufe in Frames: [`lookahead_frames`] in allen Modi ausser Legacy.
fn leitung_frames(abtastrate: u32, modus: Mastermodus) -> usize {
    if modus == Mastermodus::Legacy {
        0
    } else {
        lookahead_frames(abtastrate as f32)
    }
}

/// Füllt den Ring des Abspielkopfs: je ein Block aus `vorlauf` Frames Stille und dann der Fläche, so viele, wie
/// leere Blöcke zurückgekommen sind — die Rolle des Renderer-Threads im Betrieb.
fn nachfuellen(
    seite: &mut RendererSeite,
    pcm: &[f32],
    vorlauf: usize,
    naechster_block: &mut usize,
) {
    let gesamt = vorlauf + pcm.len() / 2;
    loop {
        let ab = *naechster_block * BLOCK_FRAMES;
        if ab >= gesamt {
            return;
        }
        let Ok(mut block) = seite.leer.pop() else {
            return;
        };
        let laenge = BLOCK_FRAMES.min(gesamt - ab);
        for i in 0..laenge {
            let frame = ab + i;
            let (l, r) = if frame < vorlauf {
                (0.0, 0.0)
            } else {
                let j = (frame - vorlauf) * 2;
                (pcm[j], pcm[j + 1])
            };
            block.daten[i * 2] = l;
            block.daten[i * 2 + 1] = r;
        }
        block.ab = ab as u64;
        block.len = laenge;
        block.epoche = 0;
        // Beide Ringe fassen so viele Blöcke, wie es gibt; ein voller Voll-Ring kann nicht vorkommen. Käme es doch,
        // bliebe der Block liegen und der Abspielkopf stünde — der Aufrufer sähe es als Stille, nie als Absturz.
        if seite.voll.push(block).is_err() {
            return;
        }
        *naechster_block += 1;
    }
}

/// Rechnet die Fläche durch den Master-Weg des Pults und gibt die Datei zurück: verschachteltes Stereo, ohne die
/// Verzögerung der Ausgangsstufe, mit der Fahne des Effekts.
///
/// `schnittmix` ist das Ergebnis des Schnittmixes (verschachteltes Stereo bei `abtastrate`), `zustand` der
/// eingefrorene Pult-Zustand. Ein Abbruch kommt zwischen zwei Blöcken an.
pub(crate) fn rendere(
    schnittmix: &[f32],
    abtastrate: u32,
    zustand: &Mastermix,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, Abgebrochen> {
    let frames = schnittmix.len() / 2;
    if frames == 0 {
        return Ok(Vec::new());
    }
    let rate = abtastrate as f32;
    let mut mixer = Mixer::neu(rate);
    let (mut renderer, spieler) = ringe();
    mixer.verbinde_schnitt(spieler);

    let _ = mixer.befehl(AudioBefehl::MasterAusgang(
        Mastermodus::Transparent,
        1.0,
        Masterqualitaet::Standard,
    ));
    for schritt in &zustand.schritte {
        let _ = mixer.befehl(schritt.befehl());
    }

    let vorlauf = einschwing_frames(abtastrate);
    let leitung = leitung_frames(abtastrate, zustand.modus());
    let eingabe = vorlauf + frames;
    let _ = mixer.befehl(AudioBefehl::SchnittFrames(eingabe as u64));
    let _ = mixer.befehl(AudioBefehl::SchnittPlay(true));

    let ausklingen = if zustand.effekt_aktiv() {
        (crate::schnitt::FAHNE_MAX_S * f64::from(abtastrate)).ceil() as usize
    } else {
        (AUSKLINGEN_OHNE_EFFEKT_S * f64::from(abtastrate)).ceil() as usize
    };
    let mut aus: Vec<f32> = Vec::with_capacity((eingabe + leitung + ausklingen) * 2);
    let mut block = vec![0.0f32; BLOCK * 2];
    let mut naechster_block = 0usize;

    // Die Fläche samt Vorlauf und Leitung, dann das Ausklingen — ein Strom, Block für Block.
    let ziel_frames = eingabe + leitung + ausklingen;
    while aus.len() / 2 < ziel_frames {
        if soll_abbrechen() {
            return Err(Abgebrochen);
        }
        nachfuellen(&mut renderer, schnittmix, vorlauf, &mut naechster_block);
        let n = BLOCK.min(ziel_frames - aus.len() / 2);
        mixer.rendere_mit_bussen_ereignissen(&mut block[..n * 2], 2, None, None, None);
        aus.extend_from_slice(&block[..n * 2]);
    }

    let von = (vorlauf + leitung) * 2;
    let ende_flaeche = (eingabe + leitung) * 2;
    let fahne = crate::schnitt::fahne_laenge(&aus[ende_flaeche..], abtastrate);
    let bis = ende_flaeche + fahne * 2;
    Ok(aus[von..bis].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Mehrton bei −14 dBFS Spitze, `frames` lang, mit stillen Rändern: so bleibt die Hülle der Quelle und das
    /// Einschwingen des Abspielkopfs ausser Betracht.
    fn fixture(frames: usize, rate: u32) -> Vec<f32> {
        let rand = 2_400;
        (0..frames)
            .flat_map(|n| {
                let t = n as f64 / f64::from(rate);
                let innen = (rand..frames - rand).contains(&n);
                let s = if innen {
                    (0.1 * (std::f64::consts::TAU * 440.0 * t).sin()
                        + 0.1 * (std::f64::consts::TAU * 3_000.0 * t).sin())
                        as f32
                } else {
                    0.0
                };
                [s, s * 0.8]
            })
            .collect()
    }

    fn abbruchlos() -> impl FnMut() -> bool {
        || false
    }

    fn groesste_abweichung(a: &[f32], b: &[f32]) -> f32 {
        a.iter()
            .zip(b)
            .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
    }

    #[test]
    fn der_zustand_behaelt_nur_den_master_weg() {
        let befehle = [
            AudioBefehl::TestTon(true),
            AudioBefehl::MasterGainDb(-6.0),
            AudioBefehl::MasterFilter(Filterart::Sweep, -0.5, 0.7),
            AudioBefehl::DeckGainDb(crate::deck::DeckId::neu(0).unwrap(), -3.0),
            AudioBefehl::EffektSetzen {
                typ: Effekttyp::Echo,
                send: 1.0,
                zeit_s: 0.125,
                laenge: 0.0,
                daempfung: 0.0,
            },
            AudioBefehl::CuePegel(1.0),
            AudioBefehl::LimiterSetzen(2),
        ];
        let zustand = Mastermix::aus_befehlen(befehle);
        assert_eq!(
            zustand.schritte(),
            4,
            "Summenregler, Filter, Effekt und Limiter — nichts vom Deck, Cue oder Testton"
        );
        assert!(zustand.effekt_aktiv());
        assert_eq!(zustand.modus(), Mastermodus::Transparent);
    }

    /// Ein Pult in seiner Vorgabe lässt die Fläche, wie sie ist: gleich lang, ohne Fahne, innerhalb von 1e-6.
    #[test]
    fn ein_neutrales_pult_laesst_die_flaeche_wie_sie_ist() {
        let rate = 48_000;
        let quelle = fixture(48_000, rate);
        let datei = rendere(&quelle, rate, &Mastermix::default(), &mut abbruchlos()).unwrap();
        assert_eq!(datei.len(), quelle.len(), "gleich lang, ohne Verzögerung");
        let abweichung = groesste_abweichung(&datei, &quelle);
        assert!(abweichung < 1e-6, "Abweichung {abweichung}");
        assert!(
            quelle.iter().fold(0.0f32, |m, x| m.max(x.abs())) > 0.1,
            "die Quelle hat Ton (Kontrolle des Maßes)"
        );
    }

    /// Ein gestellter Master-Filter ändert die Datei — und ein gestellter Summenregler lässt sie von Anfang an auf
    /// seinem Pegel stehen (das Einschwingen läuft vor der Fläche, die Datei blendet nicht ein).
    #[test]
    fn der_zustand_wirkt_von_der_ersten_probe_an() {
        let rate = 48_000;
        let mut quelle = fixture(48_000, rate);
        // Der Ton beginnt gleich am Anfang: Eine Datei, die erst einblendet, fiele hier auf.
        for frame in quelle.as_chunks_mut::<2>().0.iter_mut().take(2_400) {
            *frame = [0.25, 0.25];
        }
        let zustand = Mastermix::aus_befehlen([AudioBefehl::MasterGainDb(-6.0)]);
        let datei = rendere(&quelle, rate, &zustand, &mut abbruchlos()).unwrap();
        let faktor = crate::audio::dsp::db_zu_linear(-6.0);
        // Gleich am Anfang (nach der Leitung der Ausgangsstufe, die der Mixer ausgleicht): −6 dB.
        let erste = datei[200];
        assert!(
            (erste - 0.25 * faktor).abs() < 1e-4,
            "der Summenregler steht von Anfang an auf −6 dB: {erste} gegen {}",
            0.25 * faktor
        );
    }

    /// Ein Echo klingt hinter der Fläche nach: Die Datei ist länger, und die Fahne reicht bis unter −60 dBFS.
    #[test]
    fn ein_echo_haengt_seine_fahne_an() {
        let rate = 48_000;
        let mut quelle = fixture(48_000, rate);
        // Ein Ton bis ans Ende, damit das Echo hinter der Fläche etwas zu wiederholen hat.
        let frames = quelle.len() / 2;
        for n in (frames - 4_800)..frames {
            quelle[n * 2] = 0.2;
            quelle[n * 2 + 1] = 0.2;
        }
        let zustand = Mastermix::aus_befehlen([AudioBefehl::EffektSetzen {
            typ: Effekttyp::Echo,
            send: 1.0,
            zeit_s: 0.125,
            laenge: 0.5,
            daempfung: 0.0,
        }]);
        let datei = rendere(&quelle, rate, &zustand, &mut abbruchlos()).unwrap();
        assert!(
            datei.len() > quelle.len() + 2 * 6_000,
            "die Fahne des Echos hängt an: {} gegen {} Frames",
            datei.len() / 2,
            quelle.len() / 2
        );
        let letzter = datei.as_chunks::<2>().0.iter().rev().position(|f| {
            f[0].abs() >= crate::audio::dsp::db_zu_linear(crate::schnitt::FAHNE_SCHWELLE_DBFS)
        });
        assert_eq!(
            letzter,
            Some(0),
            "die Datei endet auf dem letzten Frame über −60 dBFS"
        );
    }

    #[test]
    fn ein_abbruch_kommt_zwischen_zwei_bloecken_an() {
        let rate = 48_000;
        let quelle = fixture(48_000, rate);
        let mut gefragt = 0;
        let ergebnis = rendere(&quelle, rate, &Mastermix::default(), &mut || {
            gefragt += 1;
            gefragt > 3
        });
        assert_eq!(ergebnis, Err(Abgebrochen));
    }
}
