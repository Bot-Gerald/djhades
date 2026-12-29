//! Ein Klicktitel mit 128 gegen ein Stück mit 134 BPM, durch den echten Callback gerechnet und am Ton gemessen.
//!
//! Der Titel klickt nur links, das Stück spielt auf beiden Seiten gleich: Rechts steht das Stück, links minus rechts der Titel. Die Uhr
//! ist der Block.

use super::super::tests::{antwort, zustand_mit_callback};
use super::tests::stapel_roh;
use super::*;
use crate::decode::TrackPuffer;
use crate::server::deckstueck;
use crate::server::sync::{self, Wachschritt};

const RATE: u32 = 48_000;
const BLOCK: usize = 480;
/// Sekunden je Block.
const BLOCK_S: f64 = 0.01;
const BPM_STUECK: f64 = 134.0;
const BPM_TITEL: f64 = 128.0;
/// Der erste Schlag des Titels.
const ANKER_S: f64 = 0.25;
const A: DeckId = DeckId::A;

/// Ein Stück mit einem Hihat-Schlag auf jedem Viertel. Seine Summenkette ist an: Sie hält es knapp drei Millisekunden zurück.
fn stueck() -> Project {
    use crate::projekt::seqmix::{SeqMix, SeqSumme};
    let viertel: Vec<bool> = (0..16).map(|s| s % 4 == 0).collect();
    let mut p = crate::projekt::migration::migrate(
        &serde_json::json!({"bpm":BPM_STUECK,"laeuft":true,"stimmen":4,"muster":[[],[],viertel,[]]}),
        "klick-gegen-klick",
    )
    .unwrap();
    let state = &mut p.global_sequencer.as_mut().unwrap().state;
    state.mix = Some(SeqMix {
        summe: SeqSumme {
            aktiv: true,
            preset: Some("sauber".into()),
            fassung: Some(2),
        },
        ..Default::default()
    });
    p.validate().unwrap();
    p
}

/// Anderthalb Minuten Klicks mit 128 BPM, nur auf der linken Seite.
fn klicktitel() -> Arc<TrackPuffer> {
    let frames = RATE as usize * 90;
    let mut pcm = vec![0.0f32; frames * 2];
    for n in 0u32.. {
        let ab = ((ANKER_S + f64::from(n) * 60.0 / BPM_TITEL) * f64::from(RATE)).round() as usize;
        if ab + 96 > frames {
            break;
        }
        for i in 0..96 {
            pcm[(ab + i) * 2] = 0.5 * (1.0 - i as f32 / 96.0);
        }
    }
    Arc::new(TrackPuffer::fuer_test(
        pcm.into_boxed_slice(),
        2,
        RATE,
        frames,
    ))
}

struct Pult {
    s: Arc<AppState>,
    kette: crate::audio::CallbackImTest,
    puffer: Vec<f32>,
    block: usize,
    /// Das Grundtempo hinter der laufenden Korrektur und die gerechnete Zeit, zu der sie endet.
    korrektur: Option<(f64, f64)>,
    /// Alles Gerechnete, links und rechts im Wechsel.
    ton: Vec<f32>,
}

impl Pult {
    /// Der Titel liegt auf Deck A und steht, das Stück spielt.
    fn neu() -> Self {
        let (s, kette) = zustand_mit_callback(8_192, RATE);
        let mut p = Self {
            s,
            kette,
            puffer: vec![0.0; BLOCK * 2],
            block: 0,
            korrektur: None,
            ton: Vec::new(),
        };
        // Am Gerät trägt der Stream seine Rate ein.
        let telemetrie = Arc::clone(p.s.audio().as_ref().expect("Ausgabe").telemetrie());
        telemetrie.abtastrate.store(RATE, Ordering::Relaxed);
        let (befehle, _) = stapel_roh(&stueck());
        assert!(p.sende_alle(befehle), "Klangstapel im Ring");
        assert!(p.sende(AudioBefehl::DeckLade(A, klicktitel())));
        assert!(p.sende(AudioBefehl::DeckGainDb(A, 0.0)));
        p.s.setze_beatgrid(A, Some((ANKER_S, 60.0 / BPM_TITEL)));
        // Der Klangstapel braucht viele Blöcke, bis er ganz angekommen ist.
        p.weiter(2.0);
        p.starte_stueck();
        p.weiter(0.5);
        p
    }

    fn sende(&self, befehl: AudioBefehl) -> bool {
        self.s.audio().as_ref().expect("Ausgabe").sende(befehl)
    }

    fn sende_alle(&self, befehle: Vec<AudioBefehl>) -> bool {
        self.s
            .audio()
            .as_ref()
            .expect("Ausgabe")
            .sende_alle(befehle)
    }

    /// Spielt das Stück von vorn, wie die Taste im Studio. Klingt es schon, wartet der Dienst, bis der Callback den alten Plan
    /// hergegeben hat.
    fn starte_stueck(&mut self) {
        let zeitlinie =
            super::super::zeitlinie_aus_projekt("klick", &stueck(), None, None, RATE).unwrap();
        let routing = super::super::routing_fuer_zeitlinie(&zeitlinie).unwrap();
        let s = Arc::clone(&self.s);
        let start = std::thread::spawn(move || {
            let griff = s.audio();
            let griff = griff.as_ref().expect("Ausgabe");
            let auftrag = griff.reserviere_ereignisauftrag().unwrap();
            griff
                .aktiviere_ereignisplanung_mit_nummer(u8::MAX, zeitlinie.planer, routing, auftrag)
                .unwrap();
        });
        while !start.is_finished() {
            self.kette.fuelle(&mut self.puffer);
            self.kette.raeume();
            self.ton.extend_from_slice(&self.puffer);
            self.block += 1;
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        start.join().expect("der Start gelingt");
    }

    fn haenge_ans_stueck(&self) {
        self.taste(r#"{"type":"setSyncDauer","id":1,"deck":"a","an":true,"stueck":true}"#);
    }

    fn play(&self) {
        self.taste(r#"{"type":"play","id":1,"deck":"a"}"#);
    }

    fn stelle_pitch(&self, faktor: f64) {
        assert!(self.sende(AudioBefehl::DeckPitch(A, faktor)));
        self.s.setze_deck_pitch_ziel(A, faktor);
    }

    fn waechter(&mut self, zeit: f64) {
        if self.s.korrektur_rest(A).is_none() {
            self.korrektur = None;
        }
        let rest = self.korrektur.map(|(grund, bis)| (grund, bis - zeit));
        match deckstueck::schritt(&self.s, A, rest) {
            Wachschritt::Ruhe => {}
            Wachschritt::Beenden { grundpitch } => {
                self.stelle_pitch(grundpitch);
                self.s.beende_korrektur(A);
                self.korrektur = None;
            }
            Wachschritt::Beginnen {
                pitch,
                dauer_s,
                grundpitch,
            } => {
                self.stelle_pitch(pitch);
                self.s.starte_korrektur(A, grundpitch, dauer_s);
                self.korrektur = Some((grundpitch, zeit + dauer_s));
            }
        }
    }

    /// Eine Taste am Deck, auf demselben Weg wie vom Draht.
    fn taste(&self, json: &str) {
        let e = antwort(&self.s, json);
        assert!(matches!(e, Event::Ok { .. }), "{json}: {e:?}");
    }

    /// Eine Schleife von so vielen Schlägen dort, wo der Titel gerade ist. Sie beginnt zwischen zwei Klicks.
    fn schleife(&self, schlaege: f64) {
        let schlag = (60.0 / BPM_TITEL * f64::from(RATE)) as u64;
        let stelle = {
            let griff = self.s.audio();
            let t = griff.as_ref().expect("Ausgabe").telemetrie();
            t.decks[A.index()].position.load(Ordering::Relaxed)
        };
        let mitte = (ANKER_S * f64::from(RATE)) as u64 + schlag / 2;
        let von = stelle / schlag * schlag + mitte % schlag;
        let bis = von + (schlaege * schlag as f64) as u64;
        assert!(self.sende(AudioBefehl::DeckBeatloop(A, von, bis)));
    }

    /// Rechnet so viele Sekunden weiter; der Wächter schaut hin, solange der Titel am Stück hängt.
    fn weiter(&mut self, sekunden: f64) {
        for _ in 0..(sekunden / BLOCK_S).round() as usize {
            let zeit = self.block as f64 * BLOCK_S;
            let faellig = self.korrektur.is_some_and(|(_, bis)| bis <= zeit);
            if self.s.am_stueck.haengt(A) && (self.block.is_multiple_of(10) || faellig) {
                self.waechter(zeit);
            }
            self.kette.fuelle(&mut self.puffer);
            self.kette.raeume();
            self.ton.extend_from_slice(&self.puffer);
            self.block += 1;
            // Der Planungsfaden füllt nach: Der nächste Block kommt erst, wenn sein Vorlauf wieder steht.
            let frist = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !self.kette.vorlauf_steht() && std::time::Instant::now() < frist {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }

    /// Was der Wächter gerade rechnet, in Millisekunden; positiv: Der Titel ist zu spät.
    fn gerechnet_ms(&self) -> f64 {
        let griff = self.s.audio();
        let (stueck, titel) =
            deckstueck::lagen(&self.s, griff.as_ref().expect("Ausgabe"), A).expect("beide laufen");
        sync::phasenfehler_s(&stueck, &titel).unwrap() * 1000.0
    }

    /// Um wie viel jeder Klick der letzten `sekunden` neben dem nächsten Schlag des Stücks liegt, in Millisekunden.
    fn versatz_ms(&self, sekunden: f64) -> Vec<f64> {
        let ab = self.ton.len() - (sekunden * f64::from(RATE)) as usize * 2;
        let ton = &self.ton[ab..];
        let titel = anschlaege(ton, |f| f[0] - f[1]);
        let stueck = anschlaege(ton, |f| f[1]);
        let halber = 30.0 / BPM_STUECK * f64::from(RATE);
        let versatz: Vec<f64> = titel
            .iter()
            .filter_map(|t| {
                stueck
                    .iter()
                    .map(|s| *t as f64 - *s as f64)
                    .min_by(|a, b| a.abs().total_cmp(&b.abs()))
                    .filter(|d| d.abs() <= halber)
            })
            .map(|d| d / f64::from(RATE) * 1000.0)
            .collect();
        assert!(
            versatz.len() + 2 >= (sekunden * BPM_STUECK / 60.0) as usize,
            "{} Klicks in {sekunden} s",
            versatz.len()
        );
        versatz
    }
}

/// Wo eine Seite anschlägt: der erste Frame über einem Fünftel ihrer Spitze, nach mindestens hundert ruhigen Millisekunden.
fn anschlaege(ton: &[f32], seite: impl Fn(&[f32; 2]) -> f32) -> Vec<usize> {
    let frames = ton.as_chunks::<2>().0;
    let spitze = frames.iter().map(|f| seite(f).abs()).fold(0.0, f32::max);
    assert!(spitze > 0.01, "diese Seite ist still");
    let (mut aus, mut ruhig) = (Vec::new(), 4_800);
    for (i, f) in frames.iter().enumerate() {
        if seite(f).abs() < spitze * 0.2 {
            ruhig += 1;
        } else {
            if ruhig >= 4_800 {
                aus.push(i);
            }
            ruhig = 0;
        }
    }
    aus
}

fn groesster(werte: &[f64]) -> f64 {
    werte.iter().map(|w| w.abs()).fold(0.0, f64::max)
}

/// Was der Wächter rechnet, ist, was man hört: Block und Summenkette sind herausgerechnet, bei jedem Versatz und mit jedem Tempo.
#[test]
fn deckstueck_rechnet_den_versatz_den_man_hoert() {
    let mut p = Pult::neu();
    // Ohne Wächter: gleiches Tempo, irgendein Versatz.
    p.stelle_pitch(BPM_STUECK / BPM_TITEL);
    assert!(p.sende(AudioBefehl::DeckPlay(A)));
    for halt in [0.0, 0.07, 0.15, 0.11] {
        // Kurz angehalten, sitzt er woanders.
        assert!(p.sende(AudioBefehl::DeckPause(A)));
        p.weiter(halt + 0.1);
        assert!(p.sende(AudioBefehl::DeckPlay(A)));
        p.weiter(2.0);
        let gehoert = p.versatz_ms(1.2);
        let gerechnet = p.gerechnet_ms();
        let spanne = 60_000.0 / BPM_STUECK;
        for g in &gehoert {
            // Ein halber Schlag zu spät ist derselbe wie ein halber zu früh.
            let daneben = (g - gerechnet + spanne / 2.0).rem_euclid(spanne) - spanne / 2.0;
            assert!(
                daneben.abs() < 1.0,
                "gehört {g:.3} ms, gerechnet {gerechnet:.3} ms"
            );
        }
    }
}

/// „Stück“ gedrückt und Play: Schon der erste Klick sitzt. Nach dem Neustart des Stücks sitzt der Titel wieder.
#[test]
fn deckstueck_der_titel_sitzt_ab_dem_ersten_klick_und_nach_dem_neustart() {
    let mut p = Pult::neu();
    p.haenge_ans_stueck();
    p.weiter(0.37);
    p.play();
    p.weiter(3.0);
    let versatz = p.versatz_ms(2.9);
    println!("ab dem Start höchstens {:.2} ms", groesster(&versatz));
    assert!(groesster(&versatz) < 3.0, "{versatz:?}");
    p.starte_stueck();
    p.weiter(5.0);
    let versatz = p.versatz_ms(1.0);
    println!(
        "fünf Sekunden nach dem Neustart höchstens {:.2} ms",
        groesster(&versatz)
    );
    assert!(groesster(&versatz) < 3.0, "{versatz:?}");
}

/// Ein Titel, der schon läuft: Der Druck stellt das Tempo, und binnen weniger Schläge liegt er auf dem Schlag.
#[test]
fn deckstueck_ein_laufender_titel_rastet_ein() {
    for vorlauf_s in [0.21, 0.4] {
        let mut p = Pult::neu();
        p.play();
        p.weiter(vorlauf_s);
        p.haenge_ans_stueck();
        p.weiter(6.5);
        let versatz = p.versatz_ms(2.0);
        println!("nach dem Einrasten höchstens {:.2} ms", groesster(&versatz));
        assert!(groesster(&versatz) < 3.0, "{vorlauf_s}: {versatz:?}");
    }
}

/// Einen Einsatz mit Cue prüfen, loslassen, Play: Beim Halten zieht niemand am Titel, und danach sitzt er ab dem ersten Klick. Ebenso
/// nach einer Pause mitten im Einrasten.
#[test]
fn deckstueck_nach_cue_und_nach_einer_pause_sitzt_der_titel_sofort() {
    let mut p = Pult::neu();
    p.haenge_ans_stueck();
    p.weiter(0.37);
    p.taste(r#"{"type":"cue","id":2,"deck":"a","gedrueckt":true}"#);
    p.weiter(0.3);
    assert!(p.korrektur.is_none(), "ein Einsatz unter Cue wird gezogen");
    p.taste(r#"{"type":"cue","id":3,"deck":"a","gedrueckt":false}"#);
    p.weiter(0.3);
    p.play();
    p.weiter(3.0);
    let versatz = p.versatz_ms(2.9);
    println!("nach Cue und Play höchstens {:.2} ms", groesster(&versatz));
    assert!(groesster(&versatz) < 3.0, "nach Cue: {versatz:?}");
    // Im Lauf vier Zehntel eines Schlags nach vorn gesprungen: Der Wächter zieht gut zwei Sekunden lang.
    assert!(p.sende(AudioBefehl::DeckSpringeRelativ(A, 9_000)));
    p.weiter(0.5);
    assert!(
        p.korrektur.is_some(),
        "nach dem Sprung rastet er wieder ein"
    );
    // Kürzer angehalten, als der Wächter blinzelt: Die Korrektur beendet das Play selbst.
    p.taste(r#"{"type":"pause","id":4,"deck":"a"}"#);
    p.weiter(0.02);
    assert!(p.korrektur.is_some() && p.s.korrektur_rest(A).is_some());
    p.play();
    p.weiter(3.0);
    let versatz = p.versatz_ms(2.9);
    println!(
        "nach Pause und Play höchstens {:.2} ms",
        groesster(&versatz)
    );
    assert!(groesster(&versatz) < 3.0, "nach der Pause: {versatz:?}");
}

/// Eine Schleife von einem halben Schlag setzt den Titel jede Runde woanders hin: Das Tempo hält, gezogen wird erst hinter ihr. Eine aus
/// ganzen Schlägen bleibt im Takt.
#[test]
fn deckstueck_in_einer_kurzen_schleife_leiert_der_titel_nicht() {
    let mut p = Pult::neu();
    p.haenge_ans_stueck();
    p.play();
    p.weiter(2.0);
    p.schleife(0.5);
    for _ in 0..30 {
        p.weiter(0.1);
        assert!(p.korrektur.is_none(), "in der Schleife zieht der Wächter");
    }
    assert!((p.s.deck_pitch_ziel(A) - BPM_STUECK / BPM_TITEL).abs() < 1e-9);
    assert!(p.sende(AudioBefehl::DeckLoopAus(A)));
    p.weiter(5.0);
    let versatz = p.versatz_ms(1.0);
    assert!(
        groesster(&versatz) < 3.0,
        "hinter der Schleife: {versatz:?}"
    );
    p.schleife(1.0);
    p.weiter(3.0);
    let versatz = p.versatz_ms(2.5);
    println!(
        "in einer Schleife von einem Schlag höchstens {:.2} ms",
        groesster(&versatz)
    );
    assert!(groesster(&versatz) < 3.0, "ein ganzer Schlag: {versatz:?}");
}

/// Auf dem Kanal und zurück auf der Summe: Kein Frame fehlt. Ganz auf die andere Seite geblendet ist das Stück fort.
#[test]
fn deckstueck_auswerfen_ohne_luecke_und_crossfader_unter_minus_sechzig() {
    let b = DeckId::B;
    let lauf = |wandert: bool| {
        let mut m = crate::audio::Mixer::neu(RATE as f32);
        let schicke = |m: &mut crate::audio::Mixer, befehl: AudioBefehl| drop(m.befehl(befehl));
        for schritt in [0u8, 4, 8, 12] {
            let kick = SeqBefehl::Schritt(crate::audio::Stimme::Kick, schritt, true);
            schicke(&mut m, kick.an(Seqadresse::Global));
        }
        schicke(&mut m, SeqBefehl::GainDb(0.0).an(Seqadresse::Global));
        schicke(&mut m, AudioBefehl::DeckGainDb(b, 0.0));
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 1.0 });
        let mut ton = Vec::new();
        let mut rechne = |m: &mut crate::audio::Mixer, bloecke: usize| {
            let ab = ton.len();
            for _ in 0..bloecke {
                let mut puffer = vec![0.0f32; BLOCK * 2];
                m.rendere(&mut puffer, 2);
                ton.extend_from_slice(&puffer);
            }
            ton[ab..].to_vec()
        };
        let _ = rechne(&mut m, 50);
        schicke(&mut m, SeqBefehl::Start.an(Seqadresse::Global));
        let mut alles = rechne(&mut m, 83);
        if wandert {
            schicke(&mut m, SeqBefehl::Ziel(Some(b)).an(Seqadresse::Global));
        }
        alles.extend(rechne(&mut m, 91));
        if wandert {
            schicke(&mut m, SeqBefehl::Ziel(None).an(Seqadresse::Global));
        }
        alles.extend(rechne(&mut m, 77));
        // Zum Schluss auf dem Kanal und ganz auf die andere Seite: Nach der Rampe bleibt nichts.
        schicke(&mut m, SeqBefehl::Ziel(Some(b)).an(Seqadresse::Global));
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 0.0 });
        let _ = rechne(&mut m, 50);
        let weg = rechne(&mut m, 100)
            .iter()
            .fold(0.0f32, |g, x| g.max(x.abs()));
        (alles, weg)
    };
    let (summe, _) = lauf(false);
    let (gewandert, weg) = lauf(true);
    let spitze = summe.iter().fold(0.0f32, |g, x| g.max(x.abs()));
    assert!(spitze > 0.1, "die Kick klingt: {spitze}");
    let daneben = summe
        .iter()
        .zip(&gewandert)
        .fold(0.0f32, |g, (x, y)| g.max((x - y).abs()));
    println!("auf den Kanal und zurück: größte Abweichung {daneben:.2e}, weggeblendet {weg:.2e}");
    assert!(daneben < spitze * 1e-3, "beim Wandern fehlt Ton: {daneben}");
    assert!(weg < 1e-3, "weggeblendet klingt es noch mit {weg}");
}
