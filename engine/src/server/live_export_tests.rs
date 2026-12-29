//! Was live klingt, ist die WAV: der Vergleich über den ganzen Live-Weg, mit Schleife und Startstelle.
//!
//! Die Live-Seite baut ihren Plan über dieselben zwei Funktionen wie `seqZeitlinieAktivieren`
//! ([`super::super::zeitlinie_aus_projekt`], [`super::super::routing_fuer_zeitlinie`]), und die andere Seite ist der
//! Export mit ebenso vielen Durchläufen.
//!
//! Die Blockgrößen sind mit Absicht zwei: 480 Frames treffen das Taktende bei 120 BPM genau, 1024 laufen darüber
//! hinweg.

use super::tests::{groesste_abweichung, live_render_projekt, stapel_roh};
use super::*;
use crate::projekt::effekt_parameter::default_effekt_parameter;
use crate::projekt::planung::{BlockPlanner, CallbackPayload, compile_sequencer_render};
use crate::projekt::{Effect, EffectKind, MusicalTime, NoteMode, ObjectId};
use serde_json::{Value, json};

const RATE: u32 = 48_000;
/// Ein Takt in Ticks.
const TAKT: i64 = 3_840;

/// Die Spuren des globalen Sequenzers in seiner Reihenfolge: Kick, Snare, HiHat, Bass, dahinter die Geräte.
fn spuren(p: &Project) -> Vec<ObjectId> {
    p.global_sequencer.as_ref().unwrap().track_ids.clone()
}

/// Eine Note: Spur, Anfang und Dauer in Ticks, Tonhöhe, Art.
type Ton<'a> = (&'a ObjectId, i64, i64, u8, NoteMode);

/// Ersetzt Länge und Noten des klingenden Musters.
fn setze_noten(p: &mut Project, takte: i64, toene: &[Ton]) {
    let id = p
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .playing_pattern_id
        .clone();
    let muster = p.patterns.iter_mut().find(|m| m.id == id).unwrap();
    let vorlage = muster.notes[0].clone();
    muster.length = MusicalTime::ticks(takte * TAKT);
    muster.notes.clear();
    for (nr, &(spur, start, dauer, hoehe, art)) in toene.iter().enumerate() {
        let mut n = vorlage.clone();
        n.id = ObjectId(format!("live-export-{nr}"));
        n.track_id = spur.clone();
        n.start = MusicalTime::ticks(start);
        n.duration = MusicalTime::ticks(dauer);
        n.original_start = None;
        n.pitch = hoehe;
        n.velocity = 100;
        n.ratchet = 1;
        n.mode = art;
        muster.notes.push(n);
    }
    p.validate().unwrap();
}

/// Gibt einer Spur einen der einfachen Klänge.
fn klang(p: &mut Project, spur: &ObjectId, name: &str) {
    let t = p.tracks.iter_mut().find(|t| &t.id == spur).unwrap();
    let TrackContent::Instrument { instrument } = &mut t.content else {
        panic!("Instrumentspur");
    };
    instrument.name = name.into();
}

/// Ein Insert mit seinen Vorgaben und den genannten Abweichungen.
fn effekt(art: EffectKind, werte: &[(&str, Value)]) -> Effect {
    let mut parameters = default_effekt_parameter(art);
    for (name, wert) in werte {
        parameters.insert((*name).into(), wert.clone());
    }
    Effect {
        id: ObjectId(format!("live-export-{art:?}")),
        kind: art,
        enabled: true,
        bypassed: false,
        mix: 1.0,
        beats: 1.0,
        length: 0.5,
        damping: 0.5,
        parameters,
    }
}

fn setze_effekt(p: &mut Project, spur: &ObjectId, e: Effect) {
    let t = p.tracks.iter_mut().find(|t| &t.id == spur).unwrap();
    t.channel.effects = vec![e];
    p.validate().unwrap();
}

/// Ein Gerät hinter den vier Stimmen; zurück kommt seine erste Spur.
fn geraet(p: &mut Project, art: &str, preset: Option<&str>) -> ObjectId {
    let vorher = p.tracks.len();
    let mut tat = json!({"tat":"geraetAnlegen","art":art,"besitzer":"global"});
    if let Some(preset) = preset {
        tat["preset"] = json!(preset);
    }
    crate::projekt::geraete::tat(p, &tat, 0x0000_2155)
        .unwrap_or_else(|e| panic!("{art} angelegt: {}", e.satz()));
    p.tracks[vorher].id.clone()
}

/// Der Live-Weg: Zeitlinie mit Schleife aus derselben Übersetzung wie die Aktivierung, Klang über denselben Stapel wie
/// das Klangladen, `frames` Frames in Blöcken zu `block` durch die Mischschleife des Sequenzers. Davor dasselbe
/// Einschwingen von 0,4 s wie im Render.
fn live(p: &Project, frames: usize, block: usize, ab_takt: Option<f64>) -> Vec<f32> {
    let mut mixer = crate::audio::Mixer::neu(RATE as f32);
    let (befehle, hinweise) = stapel_roh(p);
    assert!(hinweise.is_empty(), "{hinweise:?}");
    for befehl in befehle {
        drop(mixer.befehl(befehl));
    }
    let mut laufend = p.clone();
    setze_transport(&mut laufend, None, Some(true)).unwrap();
    let mut zeitlinie =
        super::super::zeitlinie_aus_projekt("live-export", &laufend, None, ab_takt, RATE).unwrap();
    assert!(zeitlinie.spielend);
    let routing = super::super::routing_fuer_zeitlinie(&zeitlinie).unwrap();
    let mut payload = CallbackPayload::with_capacity(8_192);
    let mut puffer = vec![0.0f32; 480 * 2];
    for _ in 0..(RATE as usize * 2 / 5).div_ceil(480) {
        mixer.rendere_pattern_live(&mut puffer, &payload, routing);
    }
    let mut puffer = vec![0.0f32; block * 2];
    let mut aus = Vec::with_capacity(frames * 2);
    while aus.len() < frames * 2 {
        let von = aus.len() / 2;
        let n = block.min(frames - von);
        zeitlinie
            .planer
            .plan_block(von as u64, n as u32, &mut payload)
            .unwrap();
        mixer.rendere_pattern_live(&mut puffer[..n * 2], &payload, routing);
        aus.extend_from_slice(&puffer[..n * 2]);
    }
    aus
}

/// Pläne nacheinander in einem Lauf und einem Mixer, jeder über `durchlaeufe` Umläufe: Am Ende des letzten löst der nächste
/// den davor ab, wie auf der Eins nach einem Druck auf die Kachel. Klang lädt nur der erste. Zurück kommt ein Stück Ton je
/// Plan.
fn live_folge(folge: &[&Project], durchlaeufe: u32, block: usize) -> Vec<Vec<f32>> {
    let mut mixer = crate::audio::Mixer::neu(RATE as f32);
    for befehl in stapel_roh(folge[0]).0 {
        drop(mixer.befehl(befehl));
    }
    let mut payload = CallbackPayload::with_capacity(8_192);
    let mut davor: Option<BlockPlanner> = None;
    let mut frame = 0u64;
    let mut aus = Vec::new();
    for p in folge {
        let mut laufend = (*p).clone();
        setze_transport(&mut laufend, None, Some(true)).unwrap();
        let mut zeitlinie =
            super::super::zeitlinie_aus_projekt("live-folge", &laufend, None, None, RATE).unwrap();
        let routing = super::super::routing_fuer_zeitlinie(&zeitlinie).unwrap();
        if let Some(davor) = &mut davor {
            let grenze = davor.naechste_grenze(1).unwrap();
            assert_eq!(grenze.frames, 0, "der Plan davor ist am Ende eines Umlaufs");
            zeitlinie.planer.uebernimm_an_grenze(davor, grenze).unwrap();
        } else {
            let mut puffer = vec![0.0f32; 480 * 2];
            for _ in 0..(RATE as usize * 2 / 5).div_ceil(480) {
                mixer.rendere_pattern_live(&mut puffer, &payload, routing);
            }
        }
        let frames = compile_sequencer_render(p, durchlaeufe, RATE)
            .unwrap()
            .frames as usize;
        let mut ton = vec![0.0f32; frames * 2];
        for stueck in ton.chunks_mut(block * 2) {
            let n = stueck.len() as u64 / 2;
            zeitlinie
                .planer
                .plan_block(frame, n as u32, &mut payload)
                .unwrap();
            mixer.rendere_pattern_live(stueck, &payload, routing);
            frame += n;
        }
        aus.push(ton);
        davor = Some(zeitlinie.planer);
    }
    aus
}

/// Der Pegel in Fenstern zu 10 ms.
fn pegel(x: &[f32]) -> Vec<f32> {
    x.as_chunks::<960>()
        .0
        .iter()
        .map(|f| (f.iter().map(|v| v * v).sum::<f32>() / f.len() as f32).sqrt())
        .collect()
}

/// Die größte Abweichung zweier Pegelverläufe.
fn pegelabstand(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()))
}

/// Die WAV ohne ihren Ausklang: `durchlaeufe` ganze Durchläufe.
fn export(p: &Project, durchlaeufe: u32) -> Vec<f32> {
    let plan = compile_sequencer_render(p, durchlaeufe, RATE).unwrap();
    let frames = plan.frames as usize;
    let mut pcm = crate::audio::mustervorhoeren::rendere_roh(plan, &[], &mut || false).unwrap();
    pcm.truncate(frames * 2);
    pcm
}

fn spitze(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

/// Spielt `durchlaeufe` Umläufe und rechnet dieselbe Zahl als WAV: Sample für Sample gleich bis auf Rundung. Zurück
/// kommt die WAV.
fn live_gleich_export(p: &Project, durchlaeufe: u32, was: &str) -> Vec<f32> {
    let wav = export(p, durchlaeufe);
    let frames = wav.len() / 2;
    let umlauf = frames / durchlaeufe as usize;
    let laut = spitze(&wav);
    assert!(laut > 0.01, "{was}: Kontrolle gegen Stille: {laut}");
    for block in [480usize, 1_024] {
        let live = live(p, frames, block, None);
        let schwelle = 2e-4 * laut;
        let erste = live
            .iter()
            .zip(&wav)
            .position(|(a, b)| (a - b).abs() > schwelle)
            .map(|i| (i / 2 / umlauf + 1, i / 2 % umlauf));
        let abstand = groesste_abweichung(&live, &wav);
        assert!(
            erste.is_none(),
            "{was}, Block {block}: live gegen WAV grösste Abweichung {abstand} bei Spitze {laut}, zuerst in Umlauf und Frame {erste:?}"
        );
    }
    wav
}

/// Der Ausschnitt eines Umlaufs (ab 1 gezählt), `frames` Frames ab seinem Anfang.
fn umlauf(wav: &[f32], durchlaeufe: usize, nr: usize, frames: usize) -> &[f32] {
    let laenge = wav.len() / durchlaeufe;
    let von = (nr - 1) * laenge;
    &wav[von..von + (frames * 2).min(laenge)]
}

/// Der Ausklang geht über die Schleifenkante: eine Bassnote bis genau an die Kante, eine Snare ein
/// Zweiunddreißigstel davor, dazu Raum, Delay, Ducker und Summenkette.
///
/// Kontrolle: Der zweite Umlauf beginnt anders als der erste — es klingt wirklich etwas herüber.
#[test]
fn der_ausklang_geht_ueber_die_schleifenkante_wie_in_der_wav() {
    let mut p = live_render_projekt(true);
    let s = spuren(&p);
    let kick = |start| (&s[0], start, 240, 36, NoteMode::OneShot);
    setze_noten(
        &mut p,
        1,
        &[
            kick(0),
            kick(960),
            kick(1_920),
            kick(2_880),
            (&s[1], 3_720, 120, 36, NoteMode::OneShot),
            (&s[3], 1_440, 2_400, 36, NoteMode::Gate),
        ],
    );
    let wav = live_gleich_export(&p, 3, "Ausklang über die Kante");
    let anfang = groesste_abweichung(umlauf(&wav, 3, 1, 2_400), umlauf(&wav, 3, 2, 2_400));
    assert!(
        anfang > 0.01 * spitze(&wav),
        "Kontrolle: Am Anfang des zweiten Umlaufs klingt nichts herüber ({anfang})"
    );
}

/// Takttor und Bewegung zählen über die Umläufe weiter: Ein Tor mit drei Schritten läuft gegen den Takt, eine
/// Bewegung braucht vier Takte für einen Umlauf. In einem Muster von einem Takt stehen beide in jedem Umlauf anders,
/// live wie in der WAV.
#[test]
fn takttor_und_lange_bewegung_laufen_ueber_die_umlaeufe_wie_in_der_wav() {
    let mut p = live_render_projekt(false);
    let s = spuren(&p);
    setze_noten(
        &mut p,
        1,
        &[
            (&s[0], 0, 240, 36, NoteMode::OneShot),
            (&s[0], 1_920, 240, 36, NoteMode::OneShot),
            (&s[3], 0, TAKT, 48, NoteMode::Gate),
        ],
    );
    klang(&mut p, &s[3], "pad");
    setze_effekt(
        &mut p,
        &s[3],
        effekt(EffectKind::Gate, &[("stepCount", json!(3))]),
    );
    let mut schweben = effekt(
        EffectKind::Movement,
        &[
            ("mode", json!("tremolo")),
            ("rateBeats", json!(16.0)),
            ("width", json!(0.0)),
        ],
    );
    schweben.mix = 0.9;
    setze_effekt(&mut p, &s[0], schweben);
    let wav = live_gleich_export(&p, 4, "Takttor und Bewegung");
    let takt = wav.len() / 2 / 4;
    let laut = spitze(&wav);
    let anders = groesste_abweichung(umlauf(&wav, 4, 2, takt), umlauf(&wav, 4, 3, takt));
    assert!(
        anders > 0.1 * laut,
        "Kontrolle: Zwei Umläufe müssen verschieden klingen ({anders} bei Spitze {laut})"
    );
}

/// Offene Spuren klingen live wie in der WAV: ein Trommelgerät, wie es neu ins Stück kommt, dazu eine Melodie, die neben der
/// Mitte steht. Und links plus rechts ist dieselbe WAV wie mit geschlossenen Spuren, wo der Pan auch steht.
///
/// Kontrolle: Offen gehen links und rechts wirklich auseinander, geschlossen nur um den Pan.
#[test]
fn offene_spuren_klingen_live_wie_in_der_wav_und_mono_bleibt_gleich() {
    let mut p = live_render_projekt(false);
    let kick = geraet(&mut p, "clubdrums", None);
    let trommel = |rolle: &str| ObjectId(kick.0.replace(":kick", &format!(":{rolle}")));
    let (hat, clap) = (trommel("hatOpen"), trommel("clap"));
    let lead = geraet(&mut p, "monosynth", Some("lethe-lead"));
    setze_noten(
        &mut p,
        1,
        &[
            (&kick, 0, 240, 36, NoteMode::OneShot),
            (&clap, 960, 240, 36, NoteMode::OneShot),
            (&hat, 480, 240, 36, NoteMode::OneShot),
            (&hat, 3_600, 240, 36, NoteMode::OneShot),
            (&lead, 1_920, 900, 60, NoteMode::Gate),
        ],
    );
    let spur = p.tracks.iter_mut().find(|t| t.id == lead).unwrap();
    spur.channel.pan = 0.3;
    p.validate().unwrap();
    let offen = live_gleich_export(&p, 2, "offene Spuren");
    let mix = p.global_sequencer.as_mut().unwrap().state.mix.as_mut();
    for zug in mix.expect("neue Trommeln stehen offen").spuren.values_mut() {
        assert!(zug.weite > 0.0);
        zug.weite = 0.0;
    }
    let zu = export(&p, 2);
    let laut = spitze(&zu);
    let (mut mono, mut auf) = (0.0f32, 0.0f32);
    for (a, b) in offen.as_chunks::<2>().0.iter().zip(zu.as_chunks::<2>().0) {
        mono = mono.max(((a[0] + a[1]) - (b[0] + b[1])).abs());
        auf = auf.max(((a[0] - a[1]) - (b[0] - b[1])).abs());
    }
    assert!(
        mono <= 2.0e-5 * laut.max(1.0),
        "in Mono weicht sie um {mono} ab, Spitze {laut}"
    );
    assert!(
        auf > 0.05 * laut,
        "Kontrolle: Sie geht nur um {auf} auf, Spitze {laut}"
    );
}

/// Ein Wobbel über vier Takte kommt im Eintakter herum: ein Gerät, dessen LFO am Takt neu ansetzt.
#[test]
fn ein_wobbel_ueber_vier_takte_kommt_im_eintakter_herum() {
    let mut p = live_render_projekt(false);
    let synth = geraet(&mut p, "monosynth", Some("lethe-takt-atem"));
    let toene: Vec<Ton> = (0..8)
        .map(|i| (&synth, i * 480, 360, 36, NoteMode::Gate))
        .collect();
    setze_noten(&mut p, 1, &toene);
    let wav = live_gleich_export(&p, 4, "Wobbel über vier Takte");
    let takt = wav.len() / 2 / 4;
    let laut = spitze(&wav);
    let anders = groesste_abweichung(umlauf(&wav, 4, 1, takt), umlauf(&wav, 4, 3, takt));
    assert!(
        anders > 0.05 * laut,
        "Kontrolle: Der dritte Umlauf steht an einer anderen Stelle der Welle ({anders} bei Spitze {laut})"
    );
}

/// Auch ein krummes Tempo hält die Lage: Bei 138 BPM fallen die Schläge zwischen die Frames. Live rundet der Planer
/// jeden Umlauf neu, die WAV den ganzen Lauf; ein Anschlag darf darum um einen Frame versetzt sein, die Lage des Wobbels
/// nicht. Verglichen wird deshalb der Pegel in Fenstern zu 10 ms, nicht Sample für Sample.
#[test]
fn ein_krummes_tempo_haelt_die_lage_ueber_die_umlaeufe() {
    let mut p = live_render_projekt(false);
    let synth = geraet(&mut p, "monosynth", Some("lethe-takt-atem"));
    let toene: Vec<Ton> = (0..8)
        .map(|i| (&synth, i * 480, 360, 36, NoteMode::Gate))
        .collect();
    setze_noten(&mut p, 1, &toene);
    p.tempo = crate::projekt::TempoMap::constant(138.0);
    p.global_sequencer.as_mut().unwrap().state.tempo_bpm = 138.0;
    p.validate().unwrap();
    let wav = export(&p, 4);
    let soll = pegel(&wav);
    let laut = spitze(&soll);
    assert!(laut > 0.01, "Kontrolle gegen Stille: {laut}");
    for block in [480usize, 1_024] {
        let ist = pegel(&live(&p, wav.len() / 2, block, None));
        let daneben = pegelabstand(&ist, &soll);
        assert!(
            daneben <= 0.03 * laut,
            "Block {block}: live und WAV liegen um {daneben} auseinander, lautestes Fenster {laut}"
        );
        let versetzt = pegelabstand(&ist[soll.len() / 4..], &soll);
        assert!(
            versetzt > 0.3 * laut,
            "Kontrolle: Ein Umlauf Versatz muss auffallen ({versetzt} bei {laut})"
        );
    }
}

/// Das klingende Muster bekommt sein eigenes Tempo, oder es wird ihm genommen.
fn eigenes_tempo(p: &Project, bpm: Option<f64>) -> Project {
    let mut p = p.clone();
    let id = p
        .global_sequencer
        .as_ref()
        .unwrap()
        .state
        .playing_pattern_id
        .clone();
    p.patterns
        .iter_mut()
        .find(|m| m.id == id)
        .unwrap()
        .tempo_bpm = bpm;
    p.validate().unwrap();
    p
}

fn grundtempo(p: &Project, bpm: f64) -> Project {
    let mut p = p.clone();
    p.global_sequencer.as_mut().unwrap().state.tempo_bpm = bpm;
    p.validate().unwrap();
    p
}

/// Ein Muster klingt in seinem eigenen Tempo wie in demselben Grundtempo, in der WAV Sample für Sample und live wie
/// in ihr: mit einem Wobbel im Takt, Raum, Taktdelay, Ausweichen und Summenkette.
///
/// Kontrolle: Ohne sein Tempo ist es länger.
#[test]
fn ein_eigenes_tempo_klingt_wie_dasselbe_grundtempo() {
    let mut p = live_render_projekt(true);
    let kick = spuren(&p)[0].clone();
    let synth = geraet(&mut p, "monosynth", Some("lethe-takt-schub"));
    let mut toene: Vec<Ton> = (0..4)
        .map(|i| (&kick, i * 960, 240, 36, NoteMode::OneShot))
        .collect();
    toene.push((&synth, 0, 3_600, 36, NoteMode::Gate));
    setze_noten(&mut p, 1, &toene);
    let eigen = live_gleich_export(&eigenes_tempo(&p, Some(150.0)), 2, "eigenes Tempo");
    let grund = export(&grundtempo(&p, 150.0), 2);
    assert!(
        eigen == grund,
        "das eigene Tempo klingt anders als dasselbe Grundtempo"
    );
    assert_eq!(eigen.len(), 2 * 2 * 76_800);
    assert_eq!(export(&p, 2).len(), 2 * 2 * 96_000, "Kontrolle");
}

/// Beim Wechsel auf der Eins stimmt das Tempo sofort, und beim Zurückwechseln das alte: Zwei Muster mit demselben Ton
/// unter einem Wobbel im Takt, das eine im Grundtempo 120, das andere mit eigenen 150. In einem Lauf hin und zurück klingt
/// jedes wie für sich allein; der Wobbel sagt, ob der Sequenzer das Tempo wirklich gewendet hat. Verglichen wird der Pegel
/// ab dem zweiten Umlauf, davor klingt der Ton des anderen aus.
#[test]
fn hin_und_zurueck_klingt_jedes_muster_wie_allein() {
    let mut p = live_render_projekt(false);
    let synth = geraet(&mut p, "monosynth", Some("lethe-takt-schub"));
    // Jeder Anschlag beginnt in derselben Phase, sonst hinge der Pegel kurzer Fenster vom Zufall ab.
    let spur = p.tracks.iter_mut().find(|t| t.id == synth).unwrap();
    let TrackContent::Instrument { instrument } = &mut spur.content else {
        panic!("Instrumentspur");
    };
    let davor = instrument
        .parameters
        .insert("lethe.phaseMode".into(), json!(5.0));
    assert!(davor.is_some(), "den Regler gibt es");
    setze_noten(&mut p, 1, &[(&synth, 0, 3_600, 36, NoteMode::Gate)]);
    let stand = &mut p.global_sequencer.as_mut().unwrap().state;
    let (eins, zwei) = (
        stand.playing_pattern_id.clone(),
        ObjectId("live-export-zweites".into()),
    );
    stand.pattern_ids.push(zwei.clone());
    let mut zweites = p.patterns.iter().find(|m| m.id == eins).unwrap().clone();
    zweites.id = zwei.clone();
    zweites.automation_ids.clear();
    for n in zweites.notes.iter_mut() {
        n.id = ObjectId(format!("zweites-{}", n.id.0));
    }
    p.patterns.push(zweites);
    let auf_zwei = |p: &Project| {
        let mut p = p.clone();
        p.global_sequencer
            .as_mut()
            .unwrap()
            .state
            .playing_pattern_id = zwei.clone();
        p
    };
    // Beide Pläne kommen aus demselben Dokument, das eine Muster darin trägt ein eigenes Tempo.
    let zweites = eigenes_tempo(&auf_zwei(&p), Some(150.0));
    let mut erstes = zweites.clone();
    erstes
        .global_sequencer
        .as_mut()
        .unwrap()
        .state
        .playing_pattern_id = eins;
    for block in [480usize, 1_024] {
        let ab_zwei = |ton: &[f32]| pegel(&ton[ton.len() / 4..]);
        let allein = |p: &Project| ab_zwei(&live_folge(&[p], 4, block)[0]);
        let (soll_eins, soll_zwei) = (allein(&erstes), allein(&zweites));
        let laut = spitze(&soll_zwei);
        assert!(laut > 0.01, "Kontrolle gegen Stille: {laut}");
        let ist = live_folge(&[&erstes, &zweites, &erstes], 4, block);
        for (nr, soll) in [&soll_eins, &soll_zwei, &soll_eins].into_iter().enumerate() {
            let daneben = pegelabstand(&ab_zwei(&ist[nr]), soll);
            assert!(
                daneben <= 0.03 * laut,
                "Block {block}, Teil {}: um {daneben} neben dem Muster allein, lautestes Fenster {laut}",
                nr + 1
            );
        }
        let ohne = grundtempo(&auf_zwei(&p), 150.0);
        let stumm = live_folge(&[&eigenes_tempo(&p, None), &ohne], 4, block);
        let daneben = pegelabstand(&ab_zwei(&stumm[1]), &soll_zwei);
        assert!(
            daneben > 0.3 * laut,
            "Kontrolle, Block {block}: Ohne das Ereignis liegt er nur um {daneben} daneben, lautestes Fenster {laut}"
        );
    }
}

/// Ein Start mitten im Muster klingt wie dieselbe Stelle der WAV: vier Takte, in jedem ein Ton über drei Viertel
/// unter einem Tor aus drei Schritten (auf, zu, auf). Am Anfang des dritten Takts steht das Tor bei Schritt drei, nicht
/// bei Schritt eins; schon das zweite Sechzehntel klingt dort anders. Die Grenze von drei Hundertsteln lässt Platz für
/// den Rest aus Takt 2 (nach einem Viertel Pause) und für einen Frame an der Torkante.
#[test]
fn ein_start_mitten_im_muster_klingt_wie_dieselbe_stelle_der_wav() {
    let mut p = live_render_projekt(false);
    let s = spuren(&p);
    let toene: Vec<Ton> = (0..4)
        .map(|t| (&s[3], t * TAKT, 2_880, 48, NoteMode::Gate))
        .collect();
    setze_noten(&mut p, 4, &toene);
    setze_effekt(
        &mut p,
        &s[3],
        effekt(
            EffectKind::Gate,
            &[("stepCount", json!(3)), ("closeMs", json!(10.0))],
        ),
    );
    let wav = export(&p, 1);
    let takt = wav.len() / 2 / 4;
    let laut = spitze(&wav);
    assert!(laut > 0.01, "Kontrolle gegen Stille: {laut}");
    let ab_drei = live(&p, takt, 480, Some(2.0));
    let abstand = groesste_abweichung(&ab_drei, umlauf(&wav, 4, 3, takt));
    assert!(
        abstand <= 0.03 * laut,
        "ab Takt 3: grösste Abweichung {abstand} bei Spitze {laut}"
    );
    let falsch = groesste_abweichung(&ab_drei, umlauf(&wav, 4, 1, takt));
    assert!(
        falsch > 0.1 * laut,
        "Kontrolle: Takt 1 klingt unter diesem Tor anders als Takt 3 ({falsch})"
    );
}

/// Das Takttor steht im Export auf dem Raster: ein liegender Ton unter dem Tor mit seinen Vorgaben, jedes zweite
/// Sechzehntel offen. Gemessen wird in der Mitte jedes Sechzehntels ab dem zweiten Viertel.
#[test]
fn das_takttor_steht_in_der_wav_auf_dem_raster() {
    let mut p = live_render_projekt(false);
    let s = spuren(&p);
    setze_noten(&mut p, 1, &[(&s[3], 0, TAKT, 48, NoteMode::Gate)]);
    klang(&mut p, &s[3], "pad");
    let energie = |wav: &[f32], schritt: usize, von: f64, bis: f64| -> f64 {
        let laenge = wav.len() as f64 / 2.0 / 16.0;
        let stelle = |anteil: f64| ((schritt as f64 + anteil) * laenge) as usize * 2;
        let teil = &wav[stelle(von)..stelle(bis)];
        teil.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / teil.len() as f64
    };
    // Mit den Vorgaben ist ein offener Schritt bis 0,6 seiner Länge auf; ein geschlossener Nachbar ist nach 25 ms zu.
    let mittel = |wav: &[f32]| -> (f64, f64) {
        let offen = (2..8).map(|i| energie(wav, 2 * i, 0.15, 0.5)).sum::<f64>() / 6.0;
        let zu = (2..8)
            .map(|i| energie(wav, 2 * i + 1, 0.15, 0.85))
            .sum::<f64>()
            / 6.0;
        (offen, zu)
    };
    let (offen_ohne, zu_ohne) = mittel(&export(&p, 1));
    setze_effekt(&mut p, &s[3], effekt(EffectKind::Gate, &[]));
    let (offen, zu) = mittel(&export(&p, 1));
    assert!(
        zu < 1e-4 * offen,
        "Das Tor steht neben dem Raster: offene Schritte {offen:.3e}, geschlossene {zu:.3e}"
    );
    assert!(
        offen > 0.5 * offen_ohne && zu_ohne > 0.1 * offen_ohne,
        "Kontrolle: Ohne Tor klingt jeder Schritt, und offene Schritte bleiben ganz ({offen_ohne:.3e}, {zu_ohne:.3e}, {offen:.3e})"
    );
}

/// Geräte im Takt rechnen im Tempo des Stücks, auch ohne die Busse. Der Lauf ohne Busse ist der mit Bussen, um
/// den festen Grundpegel 0,8 lauter.
#[test]
fn geraete_im_takt_rechnen_auch_ohne_busse_im_tempo_des_stuecks() {
    let mut p = live_render_projekt(false);
    let synth = geraet(&mut p, "monosynth", Some("lethe-takt-schub"));
    setze_noten(&mut p, 1, &[(&synth, 0, 3_600, 36, NoteMode::Gate)]);
    p.tempo = crate::projekt::TempoMap::constant(150.0);
    p.global_sequencer.as_mut().unwrap().state.tempo_bpm = 150.0;
    for t in &mut p.tracks {
        t.channel.effect_send = 0.0;
    }
    p.validate().unwrap();
    let lauf = |mit_bussen: bool| {
        let mut plan = compile_sequencer_render(&p, 1, RATE).unwrap();
        assert!(plan.busse.is_some());
        if !mit_bussen {
            plan.busse = None;
        }
        crate::audio::mustervorhoeren::rendere_roh(plan, &[], &mut || false).unwrap()
    };
    let mit = lauf(true);
    let ohne: Vec<f32> = lauf(false).iter().map(|x| x * 0.8).collect();
    let n = mit.len().min(ohne.len());
    let laut = spitze(&mit);
    assert!(laut > 0.01, "Kontrolle gegen Stille: {laut}");
    let abstand = groesste_abweichung(&mit[..n], &ohne[..n]);
    assert!(
        abstand <= 1e-3 * laut,
        "ohne Busse: grösste Abweichung {abstand} bei Spitze {laut}"
    );
}

/// Das Klangbild einer Spur ist das, was der Abspielkopf später misst: Die Spur läuft einmal durch die
/// Mischschleife des Laufs und wird dort gemessen, wo der Live-Abgriff sitzt, und einmal rechnet sie das Klangbild. Ihr
/// Filter fährt, und die Kick pumpt sie, obwohl sie selbst stumm ist.
///
/// Kontrolle: Ohne die Fahrt steht ein anderes Bild da, und dieser Vergleich merkt es.
#[test]
fn das_klangbild_einer_spur_ist_was_live_gemessen_wird() {
    use crate::audio::SEQ_GRUNDPEGEL;
    use crate::audio::abgriff::{Klangspalten, SPALTE_BYTES};
    use crate::projekt::seqmix::{SeqMix, SeqMixSpur};
    use crate::projekt::{AutomationLane, AutomationMode, AutomationPoint};
    let mut p = live_render_projekt(false);
    let kick = spuren(&p)[0].clone();
    let synth = geraet(&mut p, "monosynth", None);
    let toene: Vec<Ton> = (0..8)
        .flat_map(|nr| {
            [
                (&kick, nr * 960, 240, 36, NoteMode::OneShot),
                (&synth, nr * 960 + 240, 600, 40, NoteMode::Gate),
            ]
        })
        .collect();
    setze_noten(&mut p, 2, &toene);
    // Nur der Synth ist zu hören: Die Summe des Laufs ist dann seine Spur mal Grundpegel.
    for t in &mut p.tracks {
        t.channel.mute = t.id != synth;
        t.channel.effect_send = 0.0;
    }
    let state = &mut p.global_sequencer.as_mut().unwrap().state;
    let muster = state.playing_pattern_id.clone();
    state.gain_db = 0.0;
    state.mix = Some(SeqMix {
        duck_quelle: Some(kick.clone()),
        spuren: std::collections::BTreeMap::from([(
            synth.0.clone(),
            SeqMixSpur {
                duck_db: 9.0,
                ..SeqMixSpur::default()
            },
        )]),
        ..SeqMix::default()
    });
    let punkt = |nr: u32, tick: i64, value: f64| AutomationPoint {
        id: ObjectId(format!("klangbild-live-{nr}")),
        at: MusicalTime::ticks(tick),
        value,
        curve: "exponentiell".into(),
    };
    let bahn = AutomationLane {
        id: ObjectId("klangbild-live".into()),
        target_id: synth.clone(),
        effect_id: None,
        parameter: "filter.baseHz".into(),
        enabled: true,
        mode: AutomationMode::Read,
        points: vec![punkt(0, 0, 120.0), punkt(1, 2 * TAKT - 1, 5_000.0)],
        rhythmus: None,
    };
    let blatt = p.patterns.iter_mut().find(|m| m.id == muster).unwrap();
    blatt.automation_ids.push(bahn.id.clone());
    p.automation.push(bahn);
    p.validate().unwrap();

    let bild = |p: &Project| {
        let (kopf, bytes) =
            crate::server::seq_klangbild::bild_fuer_test(p, &muster, &synth, None).unwrap();
        (kopf["spalten"].as_u64().unwrap() as u32, bytes)
    };
    let (spalten, gerechnet) = bild(&p);
    let frames = export(&p, 1).len() / 2;
    // Wie viele Stufen (0,38 dB) zwei Bilder auseinanderliegen, überall dort, wo eines über −60 dBFS steht.
    let abstaende = |a: &[u8], b: &[u8]| {
        assert_eq!(a.len(), spalten as usize * SPALTE_BYTES);
        assert_eq!(a.len(), b.len());
        let mut weit: Vec<u8> = a
            .iter()
            .zip(b)
            .filter(|(a, b)| **a.max(b) > 96)
            .map(|(a, b)| a.abs_diff(*b))
            .collect();
        assert!(
            weit.len() > a.len() / 10,
            "es klingt zu wenig: {}",
            weit.len()
        );
        weit.sort_unstable();
        (weit[weit.len() / 2], weit[weit.len() * 99 / 100])
    };
    for block in [480usize, 1_024] {
        let ton: Vec<f32> = live(&p, frames, block, None)
            .iter()
            .map(|x| x / SEQ_GRUNDPEGEL)
            .collect();
        let mut gemessen = Vec::new();
        Klangspalten::neu(RATE, frames as u64, spalten).nimm(&ton, &mut gemessen);
        let (mitte, fast_alle) = abstaende(&gerechnet, &gemessen);
        assert!(
            mitte <= 1 && fast_alle <= 3,
            "Block {block}: im Median {mitte} Stufen daneben, 99 % unter {fast_alle}"
        );
    }
    let mut steht = p.clone();
    steht.automation.last_mut().unwrap().enabled = false;
    let (_, weit) = abstaende(&gerechnet, &bild(&steht).1);
    assert!(weit > 24, "Kontrolle: Ohne Fahrt nur {weit} Stufen daneben");
}
