//! Keine Bedienung erzeugt im Audio-Callback einen Schub: der Messtest dazu, ohne Soundkarte.
//!
//! Der Aufbau ist die Kette des Betriebs (`AudioHandle::fuer_test_mit_callback`): Taten gehen über den Griff in
//! dieselben Ringe, der Planungsdienst füllt Pakete auf seinem Faden, der echte Callback rendert Block für Block. Das
//! Projekt ist in der Bauart eines großen Stücks gebaut ([`grossprojekt`]: 51 Stimmen mit Makaria, Lethe,
//! Charon und vier Trommelgeräten, acht Muster mit eigenem Klang, 32 Bahnen je Muster, Mix), nur für diesen Test.
//!
//! * Die Regeltests zählen: kopierte Pakete, geweckte Kanäle, Reglerblöcke je Instanz und Frame, Haufenrufe. Jede
//!   Regel hat ihre Kontrolle über den einfachen Vergleichsweg ([`blockprobe::mit_altem_weg`]); dazu klingen beide
//!   Wege Bit für Bit gleich.

use super::tests::stapel_roh;
use super::*;
use crate::audio::blockprobe::{
    self, ABSCHNITTE, ALT_ALLE_WACH, ALT_ALLES, ALT_JE_EREIGNIS, Blockarbeit, EREIGNISARTEN,
};
use crate::projekt::{
    AutomationLane, AutomationMode, AutomationPoint, MusicalTime, NoteMode, ObjectId, PatternRepeat,
};

const RATE: u32 = 48_000;
const FRAMES: usize = 480;
/// Die Periode eines Blocks in Nanosekunden.
const PERIODE_NS: u64 = 10_000_000;
/// Der Ring des Testgriffs: groß genug für zwei Klangstapel.
const RING: usize = 8_192;

/// Die Takte dieses Fadens (`QueryThreadCycleTime`).
fn fadentakte() -> u64 {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut core::ffi::c_void;
            fn QueryThreadCycleTime(faden: *mut core::ffi::c_void, takte: *mut u64) -> i32;
        }
        let mut takte = 0;
        // SAFETY: Der Pseudogriff gilt immer für den rufenden Faden, der Zeiger zeigt auf eine lokale Zahl.
        unsafe {
            QueryThreadCycleTime(GetCurrentThread(), &mut takte);
        }
        takte
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// Ein Projekt in der Bauart der großen Projekte: 51 Stimmen, acht Muster in einer Kette, jedes mit eigenem Klang und
/// 32 Bahnen, auf jedem Viertel ein Bündel aus Anschlägen und Fahrten.
fn grossprojekt() -> Project {
    use crate::projekt::seqmix::{SeqMix, SeqMixSpur, SeqSumme};
    let mut p = crate::projekt::migration::migrate(
        &serde_json::json!({"bpm":150.0,"laeuft":true,"stimmen":4,"muster":[[true],[],[],[true]]}),
        "callback-glatt",
    )
    .unwrap();
    let mut gruppen: Vec<(&str, Vec<ObjectId>)> = Vec::new();
    let mut zufall = 0x0000_1990u32;
    for (art, zahl) in [
        ("clubdrums", 1),
        ("analogdrums", 1),
        ("lightdrums", 1),
        ("transitionfx", 1),
        ("monosynth", 3),
        ("supersaw", 6),
        ("acidbass", 2),
    ] {
        for _ in 0..zahl {
            let vorher = p.tracks.len();
            zufall += 1;
            crate::projekt::geraete::tat(
                &mut p,
                &serde_json::json!({"tat":"geraetAnlegen","art":art,"besitzer":"global"}),
                zufall,
            )
            .unwrap_or_else(|e| panic!("{art} angelegt: {}", e.satz()));
            gruppen.push((
                art,
                p.tracks[vorher..].iter().map(|t| t.id.clone()).collect(),
            ));
        }
    }
    let muster_id = p
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .playing_pattern_id
        .clone();
    let muster = p.patterns.iter_mut().find(|m| m.id == muster_id).unwrap();
    let vorlage = muster.notes[0].clone();
    muster.notes.clear();
    let mut nr = 0u32;
    let mut note = |spur: &ObjectId, start: i64, dauer: i64, pitch: u8, modus: NoteMode| {
        let mut n = vorlage.clone();
        nr += 1;
        n.id = ObjectId(format!("glatt-{nr}"));
        n.track_id = spur.clone();
        n.start = MusicalTime::ticks(start);
        n.duration = MusicalTime::ticks(dauer);
        n.pitch = pitch;
        n.velocity = 90 + (nr % 30) as u8;
        n.ratchet = 1;
        n.mode = modus;
        muster.notes.push(n);
    };
    let mut lethe = 0i64;
    let mut elysion = 0i64;
    for (art, spuren) in &gruppen {
        match *art {
            "monosynth" | "acidbass" => {
                // Sechzehntel, jede Stimme mit anderem Loch.
                for s in 0..16 {
                    if (s + lethe) % 4 != 0 || lethe == 0 {
                        note(
                            &spuren[0],
                            s * 240,
                            200,
                            33 + ((s * 5 + lethe * 3) % 12) as u8,
                            NoteMode::Gate,
                        );
                    }
                }
                lethe += 1;
            }
            "supersaw" => {
                // Zwei liegende Flächen, vier Stabs auf den Vierteln: jeweils ein Vierklang.
                let laenge = if elysion < 2 { 3_840 } else { 420 };
                for start in (0..4).map(|v| v * 960) {
                    if elysion < 2 && start != 0 {
                        continue;
                    }
                    for ton in [0u8, 3, 7, 10] {
                        note(
                            &spuren[0],
                            start,
                            laenge,
                            48 + ton + elysion as u8,
                            NoteMode::Gate,
                        );
                    }
                }
                elysion += 1;
            }
            _ => {
                for (k, spur) in spuren.iter().enumerate() {
                    // Die erste Rolle auf den Vierteln, die übrigen auf Achteln und Sechzehnteln verteilt.
                    let schritt = [960i64, 1_920, 480, 240][k % 4];
                    for s in 0..(3_840 / schritt) {
                        note(
                            spur,
                            s * schritt,
                            120,
                            36 + (k % 12) as u8,
                            NoteMode::OneShot,
                        );
                    }
                }
            }
        }
    }
    // Bis zu 32 Bahnen: je Stimme mit Tonhöhe stetige Regler, Punkte auf jedem Viertel.
    let laenge = muster.length;
    let mut bahnen = Vec::new();
    for runde in 0..4usize {
        for (art, spuren) in &gruppen {
            let stimme = match *art {
                "monosynth" => GeraeteStimme::MonoOta,
                "supersaw" => GeraeteStimme::SupersawPoly,
                "acidbass" => GeraeteStimme::AcidLadder,
                _ => continue,
            };
            let stetige: Vec<_> = crate::audio::geraete::tafel(stimme)
                .iter()
                .filter(|d| {
                    d.stufen.is_none()
                        && matches!(
                            d.wirkt,
                            crate::audio::geraete::Wirkung::Sofort
                                | crate::audio::geraete::Wirkung::SofortLog
                        )
                })
                .collect();
            let Some(def) = stetige.get(runde) else {
                continue;
            };
            if bahnen.len() >= 32 {
                continue;
            }
            let id = ObjectId(format!("glatt-bahn-{}", bahnen.len()));
            // Zwischen einem Drittel und zwei Dritteln des Reglerwegs, bei Frequenzen auf der Log-Skala.
            let bei = |t: f64| {
                if def.min > 0.0 {
                    def.min * (def.max / def.min).powf(t)
                } else {
                    def.min + (def.max - def.min) * t
                }
            };
            bahnen.push(AutomationLane {
                id: id.clone(),
                target_id: spuren[0].clone(),
                effect_id: None,
                parameter: def.kennung.into(),
                enabled: true,
                mode: AutomationMode::Read,
                points: (0..=4)
                    .map(|v| AutomationPoint {
                        id: ObjectId(format!("{}-p{v}", id.0)),
                        at: if v == 4 {
                            laenge
                        } else {
                            MusicalTime::ticks(v * 960)
                        },
                        value: bei(if v % 2 == 0 { 0.34 } else { 0.62 }),
                        curve: if def.min > 0.0 {
                            "exponentiell"
                        } else {
                            "linear"
                        }
                        .into(),
                    })
                    .collect(),
                rhythmus: None,
            });
        }
    }
    let muster = p.patterns.iter_mut().find(|m| m.id == muster_id).unwrap();
    muster
        .automation_ids
        .extend(bahnen.iter().map(|b| b.id.clone()));
    p.automation.extend(bahnen);
    // Acht Muster mit eigenem Klang, in einer Kette.
    let mut alle = vec![muster_id.clone()];
    for _ in 1..8 {
        alle.push(crate::projekt::bearbeitung::muster_kopieren(&mut p, &muster_id).unwrap());
    }
    let geraete = crate::projekt::geraete::lesen(&p).unwrap().unwrap().liste;
    for (m, muster) in alle.iter().enumerate() {
        for g in &geraete {
            let (rolle, regler, wert) = match g.art.as_str() {
                "monosynth" | "acidbass" => (0, "filter.baseHz", 300.0 + 150.0 * m as f64),
                _ => continue,
            };
            crate::projekt::geraete::tat(
                &mut p,
                &serde_json::json!({"tat":"geraetWerte","geraet":g.id,"muster":muster,
                    "werte":{g.rollen[rolle].rolle.clone():{regler:wert}}}),
                0,
            )
            .unwrap_or_else(|e| panic!("eigener Klang: {}", e.satz()));
        }
    }
    let kick = gruppen[0].1[0].clone();
    let baesse: Vec<ObjectId> = gruppen
        .iter()
        .filter(|(art, _)| matches!(*art, "monosynth" | "supersaw"))
        .map(|(_, s)| s[0].clone())
        .collect();
    let state = &mut p.global_sequencer.as_mut().unwrap().state;
    state.chain = alle
        .iter()
        .map(|m| PatternRepeat::new(m.clone(), 1))
        .collect();
    state.chain_enabled = true;
    state.mix = Some(SeqMix {
        regler: std::collections::BTreeMap::from([
            ("hall.decaySeconds".to_string(), 1.2),
            ("delay.feedback".to_string(), 0.35),
        ]),
        duck_quelle: Some(kick),
        duck_return_db: 4.0,
        summe: SeqSumme {
            aktiv: true,
            preset: Some("sauber".into()),
            fassung: None,
        },
        spuren: baesse
            .iter()
            .map(|s| {
                (
                    s.0.clone(),
                    SeqMixSpur {
                        raum: 0.3,
                        delay: 0.2,
                        duck_db: 6.0,
                        ..Default::default()
                    },
                )
            })
            .collect(),
    });
    p.validate().unwrap();
    p
}

/// Dasselbe Projekt mit stehender Raummodulation, für den Vergleich zweier Läufe Bit für Bit.
///
/// Die acht LFO des Raums (`hall.mod`, Vorgabe 0,35) laufen, solange ein Send offen ist, auch über Stille. Wie viele
/// Blöcke zwischen dem Klangstapel und dem ersten Block des Plans liegen, bestimmt aber der Planungsfaden, nicht der
/// Aufbau.
fn ohne_hallmodulation() -> Project {
    let mut p = grossprojekt();
    let state = &mut p.global_sequencer.as_mut().unwrap().state;
    let mix = state.mix.as_mut().unwrap();
    assert!(mix.regler.insert("hall.mod".to_string(), 0.0).is_none());
    p.validate().unwrap();
    p
}

/// Die Kennung des ersten Geräts der Art und seiner ersten Rolle.
fn erstes_geraet(p: &Project, art: &str) -> Option<(String, String)> {
    crate::projekt::geraete::lesen(p)
        .ok()
        .flatten()?
        .liste
        .into_iter()
        .find(|g| g.art == art && !g.rollen.is_empty())
        .map(|g| (g.id, g.rollen[0].rolle.clone()))
}

/// Dasselbe Projekt nach einer Notentat: eine Note weniger im klingenden Muster — die Uhr bleibt, der Plan wird neu.
fn nach_notentat(p: &Project) -> Project {
    let mut neu = p.clone();
    if let Some(m) = neu.patterns.first_mut() {
        m.notes.pop();
    }
    neu
}

/// Dasselbe Projekt nach dem Loslassen eines Drehknopfs: ein Reglerwert im ersten Muster.
fn nach_wertetat(p: &Project, hz: f64) -> Project {
    let mut neu = p.clone();
    if let Some((geraet, rolle)) = erstes_geraet(p, "monosynth") {
        let muster = p.patterns[0].id.clone();
        let _ = crate::projekt::geraete::tat(
            &mut neu,
            &serde_json::json!({"tat":"geraetWerte","geraet":geraet,"muster":muster,
                "werte":{rolle:{"filter.baseHz":hz}}}),
            0,
        );
    }
    neu
}

/// Was die Hand im Lauf tut, wie die Oberfläche es schickt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tat {
    /// Nichts: der Lauf allein.
    Keine,
    /// Loslassen eines Drehknopfs: eine neue Klangtafel, die sofort gilt.
    Wert,
    /// Eine Note geändert: ein neuer Plan, nahtlos getauscht.
    Note,
    /// Das ganze Projekt neu geladen: Klangstapel und Planfreigabe in einem Zug.
    Klangladen,
    /// Ein gezogener Drehknopf: vier Live-Werte je Block.
    Reglerzug,
}

const TATEN: [Tat; 5] = [
    Tat::Keine,
    Tat::Wert,
    Tat::Note,
    Tat::Klangladen,
    Tat::Reglerzug,
];

/// Ein gemessener Block.
#[derive(Debug, Clone, Copy)]
struct Blockmass {
    tat: Tat,
    seit: usize,
    ns: u64,
    takte: u64,
    arbeit: Blockarbeit,
    abschnitte: [u64; ABSCHNITTE.len()],
    stimmen: usize,
}

struct Lauf {
    bloecke: Vec<Blockmass>,
    /// Der Ausgang ab dem ersten hörbaren Frame.
    ton: Vec<f32>,
    /// So viele Samples davon liegen vor der ersten Tat. Nur sie sind Bit für Bit vergleichbar: Wann ein Tausch greift,
    /// bestimmt der Planungsfaden.
    ohne_tat: usize,
    unterlaeufe: u64,
    haufen: (u64, u64),
}

/// Ein laufender Aufbau: Griff, Callback, und der Plan, der gerade klingt.
struct Stand {
    griff: crate::audio::AudioHandle,
    kette: crate::audio::CallbackImTest,
    puffer: Vec<f32>,
    haufen: (u64, u64),
}

impl Stand {
    fn neu() -> Self {
        let (griff, kette) = crate::audio::AudioHandle::fuer_test_mit_callback(RING, RATE);
        Self {
            griff,
            kette,
            puffer: vec![0.0; FRAMES * 2],
            haufen: (0, 0),
        }
    }

    fn plan(
        p: &Project,
    ) -> (
        crate::projekt::planung::BlockPlanner,
        crate::audio::EreignisRouting,
    ) {
        let zeitlinie = super::super::zeitlinie_aus_projekt("glatt", p, None, None, RATE).unwrap();
        let routing = super::super::routing_fuer_zeitlinie(&zeitlinie).unwrap();
        (zeitlinie.planer, routing)
    }

    /// Klangstapel zuerst, dann der Plan. `getrennt`: Der Stapel wird erst ganz abgebaut und beruhigt sich, damit zwei
    /// Läufe denselben Zustand haben, wenn der Plan beginnt.
    fn lade(&mut self, p: &Project, getrennt: bool) {
        let (planer, routing) = Self::plan(p);
        let (befehle, _) = stapel_roh(p);
        if getrennt {
            assert!(self.griff.sende_alle(befehle), "Klangstapel im Ring");
            for _ in 0..200 {
                self.block();
            }
            // Ohne Stapel gibt der Griff den Plan allein frei: Den leeren Stapel lehnt das gemeinsame Senden ab.
            let auftrag = self.griff.reserviere_ereignisauftrag().unwrap();
            self.griff
                .aktiviere_ereignisplanung_mit_nummer(u8::MAX, planer, routing, auftrag)
                .unwrap();
            return;
        }
        let auftrag = self.griff.reserviere_ereignisauftrag().unwrap();
        let epoche = self
            .griff
            .bereite_ereignisplanung_vor(u8::MAX, planer, routing, auftrag)
            .unwrap();
        self.griff
            .sende_alle_und_gib_plan_frei(befehle, u8::MAX, epoche, auftrag)
            .unwrap();
    }

    fn block(&mut self) -> (u64, u64) {
        let _ = blockprobe::nimm();
        let _ = blockprobe::nimm_takte();
        crate::haufenzaehler::nullen();
        let takte = fadentakte();
        let beginn = std::time::Instant::now();
        self.kette.fuelle(&mut self.puffer);
        let ns = beginn.elapsed().as_nanos() as u64;
        let takte = fadentakte().wrapping_sub(takte);
        self.haufen.0 += crate::haufenzaehler::rufe();
        self.haufen.1 += crate::haufenzaehler::freigegeben();
        self.kette.raeume();
        let frist = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1));
            if self.kette.vorlauf_steht() || std::time::Instant::now() > frist {
                break;
            }
        }
        (ns, takte)
    }
}

/// Fährt `p` mit den Vergleichswegen `bits`. `plan`: je Phase die Tat und ihre
/// Blockzahl.
fn fahre(p: &Project, bits: u8, plan: &[(Tat, usize)]) -> Lauf {
    blockprobe::mit_altem_weg(bits, || {
        let mut stand = Stand::neu();
        stand.lade(p, true);
        let (mut bloecke, mut ton) = (Vec::new(), Vec::new());
        let mut ohne_tat = 0;
        let vorher = stand.griff.ereignisstand().unwrap().plan_unterlaeufe;
        stand.haufen = (0, 0);
        let tafel = |p: &Project| {
            super::super::klang_tafel_live(p).unwrap().map(|mut t| {
                t.sofort = true;
                SeqBefehl::KlangTafel(Some(Box::new(t))).an(Seqadresse::Global)
            })
        };
        for &(tat, zahl) in plan {
            // Vier Taten je Phase, gleich verteilt; vorbereitet wird vor dem Block, wie im Steuerpfad.
            let abstand = (zahl / 4).max(1);
            let mut seit = usize::MAX;
            for b in 0..zahl {
                if b % abstand == 0 {
                    let hz = 400.0 + 100.0 * (b / abstand) as f64;
                    match tat {
                        Tat::Keine | Tat::Reglerzug => {}
                        Tat::Wert => {
                            if let Some(befehl) = tafel(&nach_wertetat(p, hz)) {
                                assert!(stand.griff.sende_alle(vec![befehl]));
                                seit = 0;
                            }
                        }
                        Tat::Note => {
                            let neu = if (b / abstand) % 2 == 0 {
                                nach_notentat(p)
                            } else {
                                p.clone()
                            };
                            let (planer, routing) = Stand::plan(&neu);
                            let auftrag = stand.griff.reserviere_ereignisauftrag().unwrap();
                            let (_, nahtlos) = stand
                                .griff
                                .tausche_ereignisplanung_nahtlos(u8::MAX, planer, routing, auftrag)
                                .unwrap();
                            assert!(nahtlos, "dieselbe Uhr tauscht nahtlos");
                            seit = 0;
                        }
                        Tat::Klangladen => {
                            stand.lade(p, false);
                            seit = 0;
                        }
                    }
                }
                if tat == Tat::Reglerzug {
                    let stimme = Stimme::von_index(4 + 12 + 11 + 7 + 6);
                    let befehle = (0..4)
                        .map(|k| {
                            let wert = 300.0 + 40.0 * ((b * 4 + k) % 100) as f32;
                            SeqBefehl::GeraetParam(stimme, 0, wert).an(Seqadresse::Global)
                        })
                        .collect();
                    assert!(stand.griff.sende_alle(befehle));
                    seit = 0;
                }
                let (ns, takte) = stand.block();
                bloecke.push(Blockmass {
                    tat,
                    seit,
                    ns,
                    takte,
                    arbeit: blockprobe::nimm(),
                    abschnitte: blockprobe::nimm_takte(),
                    stimmen: stand.kette.mixer().live_stimmen_fuer_test(),
                });
                seit = seit.saturating_add(1);
                ton.extend_from_slice(&stand.puffer);
                if tat == Tat::Keine {
                    ohne_tat = ton.len();
                }
            }
        }
        let unterlaeufe = stand.griff.ereignisstand().unwrap().plan_unterlaeufe - vorher;
        let erster = ton.iter().position(|x| *x != 0.0).unwrap_or(ton.len()) & !1;
        ton.drain(..erster);
        Lauf {
            bloecke,
            ton,
            ohne_tat: ohne_tat.saturating_sub(erster),
            unterlaeufe,
            haufen: stand.haufen,
        }
    })
}

/// Zwei Musterwechsel der Kette und eine nahtlos getauschte Note, mit und ohne
/// Vergleichsweg.
fn regelplan() -> [(Tat, usize); 2] {
    [(Tat::Keine, 360), (Tat::Note, 80)]
}

/// Die drei Regeln am großen Projekt, jede mit ihrer Kontrolle: Ein Ereignisblock kopiert kein Paket; ein Ereignis des
/// globalen Sequenzers weckt keinen stehenden Kanal; keine Instanz rechnet ihre Reglerkoeffizienten öfter als einmal
/// je Frame — auch nicht an der Musterkante mit Klangsatz und 32 Fahrten. Und der Weg des Betriebs klingt Bit für Bit
/// wie der Vergleichsweg, ohne einen Haufenruf im Callback.
#[test]
fn dichte_bloecke_ohne_schub_und_bitgleich() {
    let p = ohne_hallmodulation();
    let stimmen = p.global_sequencer.as_ref().unwrap().track_ids.len();
    assert_eq!(stimmen, 51, "die Bauart der großen Projekte");
    let plan = regelplan();
    let neu = fahre(&p, 0, &plan);
    let alt = fahre(&p, ALT_ALLES, &plan);
    let summe =
        |l: &Lauf, f: fn(&Blockarbeit) -> u32| l.bloecke.iter().map(|b| f(&b.arbeit)).sum::<u32>();
    let hoechstens = |l: &Lauf, f: fn(&Blockarbeit) -> u32| {
        l.bloecke.iter().map(|b| f(&b.arbeit)).max().unwrap_or(0)
    };
    // Gegen einen leeren Lauf: Es klingt, es gibt Anschläge, Fahrten und Klangsätze.
    let arten: Vec<u32> = (0..EREIGNISARTEN.len())
        .map(|k| neu.bloecke.iter().map(|b| b.arbeit.ereignisse[k]).sum())
        .collect();
    assert!(
        arten[0] > 500 && arten[4] > 60 && arten[5] >= 2,
        "Anschläge, Fahrten, Klangsätze: {arten:?}"
    );
    assert!(neu.ton.iter().any(|x| x.abs() > 0.05), "es klingt");

    assert_eq!(summe(&neu, |a| a.paketkopien), 0);
    assert!(
        hoechstens(&alt, |a| a.paketkopien) >= FRAMES as u32,
        "Kontrolle: der Vergleichsweg kopiert je Frame"
    );
    assert_eq!(summe(&neu, |a| a.geweckte_kanaele), 0);
    assert!(
        summe(&alt, |a| a.geweckte_kanaele) > 0,
        "Kontrolle: der Vergleichsweg weckt jeden Kanal"
    );
    assert_eq!(
        hoechstens(&neu, |a| a.reglerbloecke_je_instanz_max),
        1,
        "höchstens einer, und Fahrten gibt es"
    );
    let bei_alt = hoechstens(&alt, |a| a.reglerbloecke_je_instanz_max);
    assert!(
        bei_alt >= 3,
        "Kontrolle: der Vergleichsweg rechnet {bei_alt}-mal"
    );
    // Der Callback nimmt und gibt nichts am Haufen.
    assert_eq!((neu.haufen, alt.haufen), ((0, 0), (0, 0)));
    // Derselbe Ton, Bit für Bit.
    assert_eq!(
        (neu.unterlaeufe, alt.unterlaeufe),
        (0, 0),
        "Vorlauf gehalten"
    );
    let n = neu.ohne_tat.min(alt.ohne_tat);
    assert!(n > 300 * FRAMES * 2, "lang genug: {n}");
    let erste = (0..n).find(|&i| neu.ton[i].to_bits() != alt.ton[i].to_bits());
    assert_eq!(
        erste,
        None,
        "erste Abweichung bei Frame {:?} (Block {:?})",
        erste.map(|i| i / 2),
        erste.map(|i| i / 2 / FRAMES)
    );
}

/// Ein Sinus als geladener Track, vier Sekunden.
fn deckton(hz: f32, rate: u32) -> crate::decode::GeteilterTrack {
    let frames = 4 * rate as usize;
    let pcm: Vec<f32> = (0..frames)
        .flat_map(|n| {
            let x = 0.2 * (std::f32::consts::TAU * hz * n as f32 / rate as f32).sin();
            [x, x * 0.8]
        })
        .collect();
    Arc::new(crate::decode::TrackPuffer::fuer_test(
        pcm.into_boxed_slice(),
        2,
        rate,
        frames,
    ))
}

#[test]
fn decks_neben_anschlaegen_klingen_gleich_im_blockweg() {
    const BLOECKE: usize = 160;
    let p = ohne_hallmodulation();
    let [a, b] = [DeckId::A, DeckId::B];
    let spiele = |bits: u8, pegel_b: f32| {
        blockprobe::mit_altem_weg(bits, || {
            let mut stand = Stand::neu();
            stand.lade(&p, true);
            // Die Decks beginnen nach dem ersten Anschlag: Er liegt in jedem Lauf an derselben Stelle des Plans.
            let mut gewartet = 0;
            loop {
                stand.block();
                if blockprobe::nimm().ereignisse_gesamt() > 0 {
                    break;
                }
                gewartet += 1;
                assert!(gewartet < 200, "der Plan beginnt");
            }
            assert!(stand.griff.sende_alle(vec![
                AudioBefehl::DeckLade(a, deckton(220.0, RATE)),
                AudioBefehl::DeckGainDb(a, -3.0),
                AudioBefehl::DeckPlay(a),
                AudioBefehl::DeckLade(b, deckton(331.0, 44_100)),
                AudioBefehl::DeckGainDb(b, pegel_b),
                AudioBefehl::DeckPlay(b),
            ]));
            let vorher = stand.kette.mixer().kanalbloecke_gerechnet;
            let (mut ton, mut mit_ereignissen) = (Vec::new(), 0usize);
            for nr in 0..BLOECKE {
                if nr == BLOECKE / 2 {
                    assert!(
                        stand
                            .griff
                            .sende_alle(vec![AudioBefehl::DeckGainDb(a, -15.0)])
                    );
                }
                stand.block();
                mit_ereignissen += usize::from(blockprobe::nimm().ereignisse_gesamt() > 0);
                ton.extend_from_slice(&stand.puffer);
            }
            let teilbloecke = stand.kette.mixer().kanalbloecke_gerechnet - vorher;
            let unterlaeufe = stand.griff.ereignisstand().unwrap().plan_unterlaeufe;
            assert_eq!(unterlaeufe, 0, "Vorlauf gehalten");
            (ton, teilbloecke, mit_ereignissen)
        })
    };
    let (neu, bloecke_neu, mit_ereignissen) = spiele(0, -6.0);
    let (alt, bloecke_alt, _) = spiele(ALT_ALLE_WACH, -6.0);
    assert!(
        mit_ereignissen > BLOECKE / 8,
        "Anschläge in {mit_ereignissen} von {BLOECKE} Blöcken"
    );
    // Zwei Decks, je Block vier Teilblöcke (dreimal 128 und einmal 96 Frames).
    assert_eq!(
        bloecke_neu,
        2 * 4 * BLOECKE as u64,
        "jeder Block im Blockweg"
    );
    assert!(
        bloecke_alt + 8 * mit_ereignissen as u64 <= bloecke_neu,
        "Kontrolle: der Vergleichsweg nimmt in Ereignisblöcken keinen Kanal ({bloecke_alt} gegen {bloecke_neu})"
    );
    let abweichung = |x: &[f32], y: &[f32]| {
        assert_eq!(x.len(), y.len());
        x.iter()
            .zip(y)
            .position(|(x, y)| x.to_bits() != y.to_bits())
    };
    assert_eq!(abweichung(&neu, &alt), None, "derselbe Ton, Bit für Bit");
    // Kontrolle: Der Vergleich hört die Decks — ein Zehntel Dezibel an Deck B fällt auf.
    let (daneben, ..) = spiele(0, -6.1);
    assert!(abweichung(&neu, &daneben).is_some());
}

/// Kontrolle zum Bitvergleich: Der Vergleich findet eine Änderung, die klein genug ist, um unterzugehen — dieselbe
/// Bauart mit einem Reglerwert daneben.
#[test]
fn der_bitvergleich_sieht_einen_reglerwert() {
    let p = ohne_hallmodulation();
    let plan = [(Tat::Keine, 40)];
    let (a, b) = (
        fahre(&p, 0, &plan),
        fahre(&nach_wertetat(&p, 333.0), 0, &plan),
    );
    let n = a.ton.len().min(b.ton.len());
    assert!((0..n).any(|i| a.ton[i].to_bits() != b.ton[i].to_bits()));
}

/// Der Wert an der Stelle `q` einer sortierten Reihe.
fn quantil(sortiert: &[u64], q: f64) -> u64 {
    if sortiert.is_empty() {
        return 0;
    }
    let i = ((sortiert.len() - 1) as f64 * q).round() as usize;
    sortiert[i.min(sortiert.len() - 1)]
}

/// Was eine klingende Stimme je Frame kostet, je Geräteart und ohne Sequenzer drumherum: Sie sagt, welcher Rechenkern
/// einen dichten Block trägt. Der schnellste von sieben Durchgängen, Vorgabewerte, ein Ton.
fn stimmenkosten(aus: &mut String) {
    use crate::audio::geraete::{self, GeraeteZustand, Metallquelle};
    use std::fmt::Write as _;
    let metall = Metallquelle {
        tabellen: Some(geraete::metallbank::Metalltabellen::fuer(RATE as f32)),
        thanatos: Some(geraete::thanatos_tafeln()),
        ..Metallquelle::OHNE
    };
    let mut leitung = vec![0.0f32; 1 << 14];
    geraete::wellentafeln_bereiten();
    for stimme in GeraeteStimme::ALLE {
        let werte = geraete::vorgaben(stimme);
        let (mut bester, mut frames) = (f64::INFINITY, 0u32);
        for _ in 0..7 {
            let mut z = GeraeteZustand::neu(stimme, RATE as f32);
            z.anschlag(48, 110, &werte, 1, metall);
            frames = 0;
            let mut summe = 0.0f32;
            let beginn = std::time::Instant::now();
            while frames < 12_000 && !z.ruht() {
                let (l, r) = z.naechstes_stereo_mit(&mut leitung);
                summe += l - r;
                frames += 1;
            }
            let ns = beginn.elapsed().as_nanos() as f64;
            std::hint::black_box(summe);
            bester = bester.min(ns / f64::from(frames.max(1)));
        }
        writeln!(
            aus,
            "stimme {stimme:?}: {bester:.0} ns je Frame ({frames} Frames), {:.1} us je Block",
            bester * FRAMES as f64 / 1e3
        )
        .unwrap();
    }
}

/// Die Messung (`cargo test … -- --ignored messung_b`): je Tat die Blockzeiten, der teuerste Block und woraus er
/// besteht, Vergleichsweg gegen Betrieb im selben Prozess. Schreibt nach `HADES_MESS_LOG` (sonst auf die
/// Konsole).
#[test]
#[ignore = "Zeitmessung, nur auf ruhigem Rechner und optimiert"]
fn messung_je_tat() {
    use std::fmt::Write as _;
    let mut projekte = vec![("gebaut", grossprojekt())];
    if let Ok(pfad) = std::env::var("HADES_MESS_PROJEKT") {
        let text = std::fs::read(&pfad).unwrap();
        projekte.push(("von der Platte", serde_json::from_slice(&text).unwrap()));
    }
    let plan: Vec<(Tat, usize)> = TATEN
        .iter()
        .map(|&t| (t, if t == Tat::Keine { 1_600 } else { 400 }))
        .collect();
    let mut aus = String::new();
    stimmenkosten(&mut aus);
    // Zwei Durchgänge je Weg, abwechselnd: Eine Drift des Rechners träfe beide.
    let wege = [
        ("neu", 0u8),
        ("alt", ALT_ALLES),
        ("neu", 0),
        ("alt", ALT_ALLES),
        ("nur-regler-alt", ALT_JE_EREIGNIS),
    ];
    for (woher, p) in &projekte {
        for (nr, (name, bits)) in wege.into_iter().enumerate() {
            // Die Abschnittsuhr kostet selbst Zeit; der erste Durchgang je Weg misst ohne sie, der zweite mit.
            let mit_uhr = nr >= 2;
            let lauf = if mit_uhr {
                blockprobe::mit_abschnitten(|| fahre(p, bits, &plan))
            } else {
                fahre(p, bits, &plan)
            };
            writeln!(
                aus,
                "== {woher}: {name}{} | Unterläufe {} | Haufen {:?}",
                if mit_uhr { " (Abschnittsuhr)" } else { "" },
                lauf.unterlaeufe,
                lauf.haufen
            )
            .unwrap();
            for tat in TATEN {
                let von: Vec<&Blockmass> = lauf.bloecke.iter().filter(|b| b.tat == tat).collect();
                let mut ns: Vec<u64> = von.iter().map(|b| b.ns).collect();
                ns.sort_unstable();
                let mut takte: Vec<u64> = von.iter().map(|b| b.takte).collect();
                takte.sort_unstable();
                let Some(teuer) = von.iter().max_by_key(|b| b.takte) else {
                    continue;
                };
                let ms = |x: u64| x as f64 / 1e6;
                writeln!(
                aus,
                "{tat:?}: p50 {:.3} p99 {:.3} p99,9 {:.3} max {:.3} ms ({:.1} % der Periode) | Fadentakte p50 {:.2}M \
                 p99 {:.2}M max {:.2}M",
                ms(quantil(&ns, 0.5)),
                ms(quantil(&ns, 0.99)),
                ms(quantil(&ns, 0.999)),
                ms(*ns.last().unwrap()),
                *ns.last().unwrap() as f64 * 100.0 / PERIODE_NS as f64,
                quantil(&takte, 0.5) as f64 / 1e6,
                quantil(&takte, 0.99) as f64 / 1e6,
                *takte.last().unwrap() as f64 / 1e6,
            )
            .unwrap();
                let arbeit = &teuer.arbeit;
                write!(
                aus,
                "   teuerster Block: {:.3} ms, {} Blöcke nach der Tat, Stimmen {}, Befehle {} in {:.1} us, Ereignisse {} in \
                 {:.1} us (",
                ms(teuer.ns),
                teuer.seit,
                teuer.stimmen,
                arbeit.befehle,
                arbeit.befehle_ns as f64 / 1e3,
                arbeit.ereignisse_gesamt(),
                arbeit.ereignis_ns_gesamt() as f64 / 1e3,
            )
            .unwrap();
                for (k, art) in EREIGNISARTEN.iter().enumerate() {
                    if arbeit.ereignisse[k] > 0 {
                        write!(
                            aus,
                            "{art} {}×{:.1} us; ",
                            arbeit.ereignisse[k],
                            arbeit.ereignis_ns[k] as f64 / 1e3
                        )
                        .unwrap();
                    }
                }
                writeln!(
                    aus,
                    "), Reglerblöcke {}, höchstens {} je Instanz und Frame",
                    arbeit.reglerbloecke, arbeit.reglerbloecke_je_instanz_max
                )
                .unwrap();
                if mit_uhr {
                    let gesamt: u64 = von.iter().map(|b| b.takte).sum::<u64>().max(1);
                    for (wo, quelle) in [("alle Blöcke", None), ("teuerster", Some(teuer))] {
                        write!(aus, "   Anteile {wo}:").unwrap();
                        for (k, name) in ABSCHNITTE.iter().enumerate() {
                            let (teil, ganz) = match quelle {
                                Some(b) => (b.abschnitte[k], b.takte.max(1)),
                                None => (von.iter().map(|b| b.abschnitte[k]).sum(), gesamt),
                            };
                            write!(aus, " {name} {:.1} %", teil as f64 * 100.0 / ganz as f64)
                                .unwrap();
                        }
                        writeln!(aus).unwrap();
                    }
                }
            }
        }
    }
    match std::env::var("HADES_MESS_LOG") {
        // Anhängen: Die Messung der Fadenpriorität schreibt in dieselbe Datei.
        Ok(pfad) => {
            use std::io::Write as _;
            let mut datei = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(pfad)
                .unwrap();
            datei.write_all(aus.as_bytes()).unwrap();
        }
        Err(_) => println!("{aus}"),
    }
}
