use super::engine::Mixer;
use super::{
    AutomationsZiel, EreignisRouting, KlangParam, Klangart, Spurspeicher, Stimme, StimmenModus,
};
use crate::commands::{SeqBefehl, Seqadresse};
use crate::decode::{GeteilterTrack, TrackPuffer};
use crate::projekt::planung::{BlockPlanner, CallbackPayload, PatternPreviewPlan};
use crate::projekt::{ObjectId, TrackContent, VoiceMode};

mod transfer;
pub(crate) use transfer::{stream_transfer, transfer_bytes};

#[path = "pattern_stream.rs"]
mod streaming;
pub(crate) use streaming::{arbeitsbytes_stream, rendere_roh_stream};

#[cfg(test)]
mod silben_tests;
mod stems;
pub(crate) use stems::{Abgriff, Abgriffsort, arbeitsbytes_abgriffe, rendere_abgriffe_stream};

// Der feste Live-Monoweg bleibt unverändert.
pub(crate) struct StereoInstrumentMix {
    stimmen: Vec<StereoStimme>,
    tempo_verlauf: Vec<(u64, f64)>,
    tempo_index: usize,
    frame: Option<u64>,
    mix_noten: Vec<crate::projekt::planung::PatternNotenMix>,
    busse: Option<Vec<Vec<f32>>>,
    mix_fehler: bool,
    bus_frame: Vec<(f32, f32)>,
    // Nur Offline-Projektion: Alle Stimmen laufen weiter (Choke/Polyphonie).
    stem_weights: Option<Vec<f32>>,
    stem_before_channel: bool,
    stem_before_fader: bool,
    /// Nur Stemexport: viele Abgriffe aus einem Lauf — je Abgriff Spuren und Gewichte, dazu je
    /// Stimme ein trockener Kanal ohne additive Sends, wo der volle Kanal welche rechnet.
    abgriffe: Option<Box<stems::Abgriffe>>,
    /// Den Pan trägt dann das Stereobild, der Kanal rechnet ohne ihn.
    seqbusse: bool,
    /// Je Spur ihr Kanalausgang dieses Frames, für die Busse (nur mit `seqbusse`; fest angelegt in `neu`).
    kanal_frame: Vec<(f32, f32)>,
    /// Klang je Muster: `[platz][stimme]` der Spurpegel als linearer Faktor für den kanonischen Kanal — derselbe
    /// Platz wie die Pegelbahn, der letzte Schreiber gewinnt wie live. Leer ohne `extensions.musterKlang`.
    klang_pegel: Vec<Vec<Option<f32>>>,
    /// Die Stufen hinter der Stimmensumme im Busbetrieb.
    busstufen: Busstufen,
    /// Die Fahrten der Effektparameter: dieselbe Bank wie im Sequenzer, je Frame ein Schritt.
    fx_fahrten: super::sequenzer::FxFahrten,
    /// Die Klangbänke dieses Laufs bleiben wach, bis er fertig ist.
    baenke: super::klangbank::Haltung,
}
struct StereoStimme {
    kanal: super::arrangementkanal::KanonischerKanal,
    stumm: bool,
}

/// Die Stufen hinter der Stimmensumme im Busbetrieb des Arrangements: Dieselbe Spur liegt dort auf mehreren Bussen, je
/// Instanzpfad einer mit eigenem Kanal dahinter — also auch mit eigener Stufe. Ihre Regler samt Fahrten sind die der
/// Spur. Nur Worker; eine Stufe entsteht mit dem ersten Ton ihres Busses.
#[derive(Default)]
struct Busstufen {
    abtastrate: f32,
    /// Je Bus die Stimme, deren Töne er trägt.
    spur: Vec<Option<usize>>,
    stufen: Vec<Option<Box<super::geraete::spurstufe::Spurstufe>>>,
}

impl Busstufen {
    fn neu(busse: usize, abtastrate: f32) -> Self {
        Self {
            abtastrate,
            spur: vec![None; busse],
            stufen: (0..busse).map(|_| None).collect(),
        }
    }

    fn wende_an(&mut self, seq: &super::sequenzer::Sequenzer, busse: &mut [(f32, f32)]) {
        if !seq.hat_spurstufen() {
            return;
        }
        for ((bus, spur), stufe) in busse.iter_mut().zip(&self.spur).zip(&mut self.stufen) {
            let Some((art, werte)) = spur.and_then(|spur| seq.spurstufe_von(spur)) else {
                continue;
            };
            let stufe = stufe.get_or_insert_with(|| {
                Box::new(super::geraete::spurstufe::Spurstufe::leer(self.abtastrate))
            });
            stufe.belege(art, self.abtastrate, &werte, (0.0, 0.0));
            stufe.setze_werte(&werte);
            *bus = stufe.schritt(bus.0, bus.1);
        }
    }

    fn saeubere(&mut self) {
        for stufe in self.stufen.iter_mut().flatten() {
            stufe.saeubere();
        }
    }
}
/// Nennt jedem Takttor den Platz der Spur, auf deren Anschläge es hört.
pub(super) fn loese_torquellen(
    kanal: &mut crate::projekt::ChannelSettings,
    spuren: &[crate::projekt::Track],
) {
    for e in &mut kanal.effects {
        crate::projekt::effekt_parameter::loese_torquelle(e, |id| {
            spuren.iter().position(|t| t.id.0 == id)
        });
    }
}
impl StereoInstrumentMix {
    fn neu(plan: &PatternPreviewPlan, seqbusse: bool) -> Result<Self, String> {
        // Dieselbe Regel, nach der `KanonischerKanal::neu` die Werke baut: Ein Vollsignal-Insert zählt auch ohne
        // Send.
        let effects = plan
            .tracks
            .iter()
            .map(|t| {
                t.channel
                    .effects
                    .iter()
                    .filter(|e| super::arrangementkanal::effekt_aktiv(&t.channel, e, || false))
                    .count()
            })
            .sum::<usize>();
        if effects > 32 {
            return Err("Vorhörung braucht mehr als 32 aktive Instrument-Effekte; kleineren Instrumentbereich wählen".into());
        }
        let stimmen = plan
            .tracks
            .iter()
            .map(|t| {
                let mut kanalstand = t.channel.clone();
                loese_torquellen(&mut kanalstand, &plan.tracks);
                // Mit den Bussen des Sequenzers trägt dessen Stereobild den Pan (derselbe Befehl wie live,
                // `projekt::seqmix`); der Kanal rechnet dann mittig, sonst stünde der Pan zweimal da.
                let kanal = if seqbusse {
                    let mut ohne_pan = kanalstand;
                    ohne_pan.pan = 0.0;
                    super::arrangementkanal::KanonischerKanal::neu(
                        &ohne_pan,
                        plan.sample_rate,
                        plan.tempo_bpm,
                    )?
                } else {
                    super::arrangementkanal::KanonischerKanal::neu(
                        &kanalstand,
                        plan.sample_rate,
                        plan.tempo_bpm,
                    )?
                };
                // Mit den Bussen schließt der Sequenzer das Tor einer stummen Spur selbst, wie live.
                Ok(StereoStimme {
                    kanal,
                    stumm: t.channel.mute && !seqbusse,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self {
            stimmen,
            tempo_verlauf: plan.tempo_verlauf.clone(),
            tempo_index: 0,
            frame: None,
            mix_noten: Vec::new(),
            busse: None,
            mix_fehler: false,
            bus_frame: vec![(0.0, 0.0); plan.tracks.len()],
            stem_weights: None,
            stem_before_channel: false,
            stem_before_fader: false,
            abgriffe: None,
            seqbusse,
            kanal_frame: if seqbusse {
                vec![(0.0, 0.0); plan.tracks.len()]
            } else {
                Vec::new()
            },
            klang_pegel: Vec::new(),
            busstufen: Busstufen::default(),
            fx_fahrten: super::sequenzer::FxFahrten::neu(),
            baenke: super::klangbank::Haltung::default(),
        })
    }
    fn neu_trocken(plan: &PatternPreviewPlan) -> Self {
        Self {
            stimmen: Vec::new(),
            // Die Kanäle rechnet der Gruppenbus mit seinem eigenen Verlauf; diesen lesen die Geräte.
            tempo_verlauf: plan.tempo_verlauf.clone(),
            tempo_index: 0,
            frame: None,
            mix_noten: Vec::new(),
            busse: None,
            mix_fehler: false,
            bus_frame: vec![(0.0, 0.0); plan.bus_adressen.len()],
            stem_weights: None,
            stem_before_channel: false,
            stem_before_fader: false,
            abgriffe: None,
            seqbusse: false,
            kanal_frame: Vec::new(),
            klang_pegel: Vec::new(),
            busstufen: Busstufen::neu(plan.bus_adressen.len(), plan.sample_rate as f32),
            fx_fahrten: super::sequenzer::FxFahrten::neu(),
            baenke: super::klangbank::Haltung::default(),
        }
    }

    /// Ob hinter den Kanälen die Busse des Sequenzers folgen (der Render des Sequenzers).
    pub(crate) fn mit_seqbussen(&self) -> bool {
        self.seqbusse
    }
    pub(crate) fn ereignis(
        &mut self,
        event: crate::projekt::planung::CallbackEvent,
        ziel: super::ereignisleitung::EreignisZiel,
    ) {
        if self.busse.is_some() {
            return;
        }
        // Klang je Muster: Den Spurpegel des Satzes trägt offline der kanonische Kanal (die Tafel des Sequenzers
        // kommt hier ohne Pegel), auch der trockene Kanal des Stemexports.
        if let crate::projekt::planung::CallbackData::Klang { platz } = event.data {
            if let Some(je_stimme) = self.klang_pegel.get(usize::from(platz)) {
                for (index, pegel) in je_stimme.iter().enumerate() {
                    let Some(faktor) = *pegel else {
                        continue;
                    };
                    let trocken = self.abgriffe.as_mut().and_then(|a| a.trocken_kanal(index));
                    for kanal in self
                        .stimmen
                        .get_mut(index)
                        .map(|s| &mut s.kanal)
                        .into_iter()
                        .chain(trocken)
                    {
                        // Ein Ziel, kein Sprung: derselbe Glätter wie live.
                        kanal.klang_gain(faktor);
                    }
                }
            }
            return;
        }
        // Ein Anschlag öffnet die Takttore, die auf diese Spur hören, wie live `melde_anschlag`. Ein
        // nachgeholter Einzelschlag ist keiner.
        if let (crate::projekt::planung::CallbackData::Note { velocity, mode, .. }, Some(stimme)) =
            (event.data, ziel.stimme)
            && !(mode == crate::projekt::planung::CallbackNoteMode::Liegend
                && event.kind == crate::projekt::planung::CallbackEventKind::TriggerOn)
            && matches!(
                event.kind,
                crate::projekt::planung::CallbackEventKind::NoteOn
                    | crate::projekt::planung::CallbackEventKind::TriggerOn
            )
        {
            for index in 0..self.stimmen.len() {
                self.je_kanal(index, |kanal| kanal.anschlag(stimme.index(), velocity));
            }
        }
        // Eine Strecke auf einen Effektregler: dieselbe Bank wie live, die Werte gehen in den Kanal.
        if let (
            crate::projekt::planung::CallbackData::Fahrt {
                kurve,
                frames,
                von,
                bis,
                t0,
                t1,
                ..
            },
            Some(stimme),
            Some(AutomationsZiel::EffektParam {
                effekt,
                kennung,
                log,
                ..
            }),
        ) = (event.data, ziel.stimme, ziel.automation)
        {
            let fx = super::sequenzer::FxZiel {
                spur: stimme.index() as u8,
                effekt,
                kennung,
            };
            if kurve == crate::projekt::planung::FAHRT_FREI {
                if self.fx_fahrten.gib_frei(fx) {
                    self.je_kanal(stimme.index(), |kanal| kanal.fahrt_frei(effekt, kennung));
                }
            } else if let Some(wert) = self.fx_fahrten.starte(
                fx,
                super::sequenzer::FxStrecke {
                    log,
                    kurve,
                    frames,
                    von,
                    bis,
                    t0,
                    t1,
                },
            ) {
                self.je_kanal(stimme.index(), |kanal| {
                    kanal.fahrt_wert(effekt, kennung, wert)
                });
            }
        }
        // Das Fenster einer Pegelbahn endet, wie live.
        if let (
            crate::projekt::planung::CallbackData::Fahrt { kurve, .. },
            Some(stimme),
            Some(AutomationsZiel::StimmeGain),
        ) = (event.data, ziel.stimme, ziel.automation)
            && kurve == crate::projekt::planung::FAHRT_FREI
        {
            self.je_kanal(stimme.index(), |kanal| kanal.bahn_gain_frei());
        }
        if let (crate::projekt::planung::CallbackData::Automation { value, .. }, Some(stimme)) =
            (event.data, ziel.stimme)
        {
            // Der trockene Kanal des Stemexports folgt derselben Automation.
            let trocken = self
                .abgriffe
                .as_mut()
                .and_then(|a| a.trocken_kanal(stimme.index()));
            for kanal in self
                .stimmen
                .get_mut(stimme.index())
                .map(|s| &mut s.kanal)
                .into_iter()
                .chain(trocken)
            {
                match ziel.automation {
                    Some(AutomationsZiel::StimmeGain) => kanal.bahn_gain(value),
                    Some(AutomationsZiel::StimmeFilter { .. }) => kanal.filterposition(value),
                    _ => {}
                }
            }
        }
    }
    /// Der Kanal einer Spur und, beim Stemexport, ihr trockener Zwilling.
    fn je_kanal(
        &mut self,
        index: usize,
        mut tat: impl FnMut(&mut super::arrangementkanal::KanonischerKanal),
    ) {
        let trocken = self.abgriffe.as_mut().and_then(|a| a.trocken_kanal(index));
        for kanal in self
            .stimmen
            .get_mut(index)
            .map(|s| &mut s.kanal)
            .into_iter()
            .chain(trocken)
        {
            tat(kanal);
        }
    }
    pub(crate) fn naechste_stimmen(
        &mut self,
        seq: &mut super::sequenzer::Sequenzer,
        spuren: &mut [f32; super::MAX_STIMMEN],
    ) {
        self.bus_frame.fill((0.0, 0.0));
        let capture = self.busse.is_some();
        let frame = self.frame.unwrap_or(0) as i64;
        let mut fehlend = false;
        let mut abgriff = |id: super::sequenzer::NotenInstanzId, spur: usize, roh: (f32, f32)| {
            let (bus, gain) = if capture {
                let identity = crate::projekt::planung::EventIdentity {
                    container: crate::projekt::planung::ObjectHandle(id.container),
                    event: crate::projekt::planung::ObjectHandle(id.event),
                    occurrence: id.occurrence,
                    loop_iteration: id.loop_iteration,
                    sub_index: id.sub_index,
                    reserved: id.reserved,
                };
                let Ok(i) = self
                    .mix_noten
                    .binary_search_by_key(&identity, |n| n.identity)
                else {
                    fehlend = true;
                    return 0.0;
                };
                let mix = &self.mix_noten[i];
                let mut gain = mix.gain;
                for h in &mix.huellen {
                    if frame < h.start_frame
                        || frame >= h.start_frame.saturating_add(h.frames as i64)
                    {
                        return 0.0;
                    }
                    gain *= crate::schnitt::huellwert(
                        (frame - h.start_frame) as usize,
                        h.frames as usize,
                        h.ein,
                        h.aus,
                    );
                }
                if let Some(stimme) = self.busstufen.spur.get_mut(mix.bus) {
                    *stimme = Some(spur);
                }
                (mix.bus, gain)
            } else {
                (spur, 1.0)
            };
            if let Some(out) = self.bus_frame.get_mut(bus) {
                out.0 += roh.0 * gain;
                out.1 += roh.1 * gain;
            } else {
                fehlend = true;
            }
            0.0
        };
        let _ = seq.naechstes_mit_spuren_und_mix(Some(spuren), Some(&mut abgriff));
        self.mix_fehler |= fehlend;
        // Die Stufe hinter der Stimmensumme, an derselben Stelle wie live: hinter allen Tönen der Spur, vor ihrem
        // Kanal. Darunter liegen Render, Vorhören, Freeze und Stems.
        if capture {
            self.busstufen.wende_an(seq, &mut self.bus_frame);
        } else {
            seq.wende_spurstufen_an(&mut self.bus_frame);
        }
    }
    pub(crate) fn bus_pegel(&mut self, pegel: f32) -> Option<(f32, f32)> {
        let busse = self.busse.as_mut()?;
        let mut sum = (0.0, 0.0);
        for bus in busse {
            if bus.len() >= 2 {
                let n = bus.len();
                bus[n - 2] *= pegel;
                bus[n - 1] *= pegel;
                sum.0 += bus[n - 2];
                sum.1 += bus[n - 1];
            }
        }
        Some(sum)
    }
    /// Hinter dem Einschwingen beginnt der Lauf: Frame null, freie Schwingungen vorn, das Takttor an seinem Anfang —
    /// der Vorlauf aus Stille hat die Kanäle mitzählen lassen.
    fn beginne_zeitlinie(&mut self) {
        self.frame = Some(0);
        for index in 0..self.stimmen.len() {
            self.je_kanal(index, |kanal| kanal.lauf_beginnt());
        }
    }
    /// Die Lage im Takt am Blockanfang, dieselbe Zahl wie live (`EreignisEmpfaenger::fuer_jede_lage`): für die Geräte im
    /// Sequenzer und für jeden Kanal samt seinem trockenen Zwilling. Im Einschwingen spielt nichts, und die Nutzlast
    /// trägt keine Lage.
    pub(crate) fn beginne_block(
        &mut self,
        seq: &mut super::sequenzer::Sequenzer,
        payload: &CallbackPayload,
    ) {
        let Some(lage) = payload.lage() else {
            return;
        };
        seq.verankere_lage(lage, payload.device_start_frame());
        for index in 0..self.stimmen.len() {
            self.je_kanal(index, |kanal| kanal.schlaglage(lage));
        }
    }
    /// Vor den Ereignissen eines Frames: Ein Tempowechsel an dieser Stelle gilt für die Kanäle und für die Geräte, auch
    /// für eine Note, die genau hier anschlägt.
    pub(crate) fn beginne_frame(&mut self, seq: &mut super::sequenzer::Sequenzer) {
        let Some(frame) = self.frame else {
            return;
        };
        while let Some(&(at, bpm)) = self.tempo_verlauf.get(self.tempo_index) {
            if at > frame {
                break;
            }
            for index in 0..self.stimmen.len() {
                self.je_kanal(index, |kanal| kanal.tempo(bpm));
            }
            seq.setze_bpm(bpm);
            self.tempo_index += 1;
        }
    }
    /// Hinter den Stimmen, vor den Kanälen: der Framezähler und ein Schritt der Fahrten auf Effektregler, im selben
    /// Takt wie live; ohne Fahrt ein Vergleich. Summe und Abgriffe gehen beide hier durch.
    fn schritt_vor_den_kanaelen(&mut self) {
        if let Some(frame) = self.frame {
            self.frame = Some(frame.saturating_add(1));
        }
        if self.fx_fahrten.laeuft() {
            let mut bank = self.fx_fahrten;
            bank.schritt(|z, wert| {
                self.je_kanal(usize::from(z.spur), |kanal| {
                    kanal.fahrt_wert(z.effekt, z.kennung, wert)
                });
            });
            self.fx_fahrten = bank;
        }
    }
    fn ruht(&self) -> bool {
        self.stimmen.iter().all(|s| s.kanal.ruht())
    }
    /// Einmal je Block (`Mixer::rendere_pattern_roh`, höchstens 480 Frames): Denormals aus den Kanalzügen der
    /// Vorhörung räumen. Im Busbetrieb gibt es keine — dort rechnet der Gruppenbus die Kanäle, und der säubert
    /// selbst.
    pub(crate) fn saeubere(&mut self) {
        for s in &mut self.stimmen {
            s.kanal.saeubere();
        }
        self.busstufen.saeubere();
        if let Some(a) = self.abgriffe.as_mut() {
            a.saeubere();
        }
    }
    /// Ein Frame hinter den Stimmen: je Spur ihr kanonischer Kanal und die Summe — im Render des Sequenzers durch
    /// dessen Busse, sonst die blosse Summe der Kanäle.
    pub(crate) fn naechstes(&mut self, seq: &mut super::sequenzer::Sequenzer) -> (f32, f32) {
        self.schritt_vor_den_kanaelen();
        let mut out = (0.0, 0.0);
        if let Some(busse) = self.busse.as_mut() {
            for (bus, &(l, r)) in busse.iter_mut().zip(&self.bus_frame) {
                bus.extend_from_slice(&[l, r]);
                out.0 += l;
                out.1 += r;
            }
            return out;
        }
        if self.seqbusse {
            for (index, (s, &(l, r))) in self.stimmen.iter_mut().zip(&self.bus_frame).enumerate() {
                let kanal = s.kanal.schritt(l, r);
                self.kanal_frame[index] = if s.stumm { (0.0, 0.0) } else { kanal };
            }
            return seq.busse_nach_kanal(&self.kanal_frame);
        }
        for (index, (s, &(l, r))) in self.stimmen.iter_mut().zip(&self.bus_frame).enumerate() {
            let processed = if self.stem_before_fader {
                s.kanal.schritt_vor_fader(l, r)
            } else {
                s.kanal.schritt(l, r)
            };
            let (l, r) = if self.stem_before_channel {
                (l, r)
            } else {
                processed
            };
            let weight = self
                .stem_weights
                .as_ref()
                .map_or(1.0, |w| w.get(index).copied().unwrap_or(0.0));
            if !s.stumm {
                out.0 += l * weight;
                out.1 += r * weight;
            }
        }
        out
    }
}

/// Wie lang die Fahne hinter dem musikalischen Ende höchstens wird, in Sekunden —
/// der Ausklang bis −60 dBFS (`schnitt::fahne_laenge`). Eine Zahl für Reserve,
/// Bedarf und den Plan eines Renders, der seine Länge samt diesem Ausklang vor dem
/// Rechnen gegen den Arbeitsraum hält.
pub(crate) const FAHNE_MAX_S: u64 = 10;

/// Obergrenze vor Arbeitsbeginn. PCM-Vorgeschichte und Fahnen sind enthalten, alle
/// Echo-/Hallwerke benutzen eine konservative 8-s-Stereo-Speicherschranke. Die
/// Instrumentwerke werden vor dem Mastermix freigegeben: Spitze ist max, nicht die
/// Summe beider Rechenphasen.
pub(crate) fn arbeitsbytes(plan: &PatternPreviewPlan) -> Result<u64, String> {
    let total = plan
        .frames
        .checked_add(plan.vorlauf_frames)
        .ok_or("Vorhörung ist zu groß")?;
    let raw = total
        .checked_add(u64::from(plan.sample_rate) * FAHNE_MAX_S)
        .and_then(|n| n.checked_mul(8))
        .ok_or("Vorhörung ist zu groß")?;
    let effects = plan
        .tracks
        .iter()
        .map(|t| {
            t.channel
                .effects
                .iter()
                .filter(|e| super::arrangementkanal::effekt_aktiv(&t.channel, e, || false))
                .count() as u64
        })
        .sum::<u64>();
    if effects > 32 {
        return Err(
            "Mehr als 32 Instrument-Effekte überschreiten den begrenzten Vorhörbereich".into(),
        );
    }
    let fx = effects
        .checked_mul(u64::from(plan.sample_rate))
        .and_then(|n| n.checked_mul(8 * 8))
        .ok_or("Instrumenteffekte sind zu groß")?;
    let master = raw
        .checked_add(u64::from(plan.sample_rate) * 8 * 11)
        .and_then(|n| n.checked_mul(3))
        .ok_or("Master-Vorhörung ist zu groß")?;
    // Während der Instrumentphase lebt die volle 10-s-Fahne zusätzlich
    // zur bereits vorreservierten Roh-Vec; niemals in einer Pauschale verstecken.
    let fahne = u64::from(plan.sample_rate)
        .checked_mul(FAHNE_MAX_S * 8)
        .ok_or("Vorhörfahne ist zu groß")?;
    let payload = (plan.timeline.event_count() as u64)
        .checked_mul(size_of::<crate::projekt::planung::CallbackEvent>() as u64)
        .ok_or("Vorhörereignisse sind zu groß")?;
    raw.checked_add(fx)
        .and_then(|n| n.checked_add(fahne))
        .and_then(|n| n.checked_add(payload))
        .map(|n| n.max(master))
        .and_then(|n| n.checked_add(32 * 1024 * 1024))
        // Der gemeinsame Broker reserviert die komplette 64-MiB-Ergebnisgrenze.
        .map(|n| n.max(super::DATEIVORSCHAU_MAX_BYTES as u64))
        .ok_or_else(|| "Vorhör-Arbeitsbedarf ist zu groß".into())
}

/// Samples sind nach tatsächlicher Instrumentspur adressiert: dieselbe Quelle
/// darf auf zwei Spuren verschiedene gespeicherte Ausschnitte tragen.
/// Der Aufrufer hält alle Sample-Leases bis zur Rückkehr im budgetierten Worker.
pub(crate) fn rendere(
    plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    master: &super::mastermix::Mastermix,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<TrackPuffer, String> {
    rendere_arbeit(plan, samples, Some(master), abbruch)
}
/// Derselbe Lauf ohne Masterkette, als verschachteltes Stereo-PCM samt
/// Ausklang. Für eine Datei, die danach über ein Deck und damit ohnehin durch den
/// Master geht — zweimal gemastert wäre einmal zu viel.
pub(crate) fn rendere_roh(
    plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, String> {
    rendere_pcm(plan, samples, None, abbruch)
}
/// Einmal gerechnet, nach wirklichen Instrumenttracks adressiert, vor dem Master.
/// Ergebnisbesitz muss durch einen einzigen Brokerpack-Lease gehalten werden.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct PatternBus {
    pub track: ObjectId,
    pub pfad: Vec<crate::projekt::navigation::Instanzschritt>,
    pub pcm: TrackPuffer,
}
#[cfg(test)]
pub(crate) struct PatternBusPack {
    pub busse: Vec<PatternBus>,
    pub frames: u64,
    pub abtastrate: u32,
}
#[cfg(test)]
impl PatternBusPack {
    pub(crate) fn bytes(&self) -> u64 {
        self.busse
            .iter()
            .map(|b| b.pcm.frames() as u64)
            .sum::<u64>()
            .saturating_mul(8)
    }
}
#[cfg(test)]
pub(crate) const ARRANGEMENT_BUS_MAX_BYTES: u64 = 128 * 1024 * 1024;
#[cfg(test)]
fn bus_reserve(plan: &PatternPreviewPlan) -> Result<u64, String> {
    plan.frames
        .checked_add(plan.vorlauf_frames)
        .and_then(|n| n.checked_mul(8))
        .and_then(|n| n.checked_mul(plan.bus_adressen.len() as u64))
        .ok_or_else(|| "Arrangementbus ist zu groß".into())
}
#[cfg(test)]
pub(crate) fn arbeitsbytes_busse(plan: &PatternPreviewPlan) -> Result<u64, String> {
    let bus = bus_reserve(plan)?;
    if bus > ARRANGEMENT_BUS_MAX_BYTES {
        return Err(
            "Arrangement-Instrumentbusse überschreiten 128 MiB; kürzeren Bereich wählen".into(),
        );
    }
    let mix = (plan.mix_noten.len() * size_of::<crate::projekt::planung::PatternNotenMix>()
        + plan
            .mix_noten
            .iter()
            .flat_map(|n| &n.huellen)
            .map(std::mem::size_of_val)
            .sum::<usize>()) as u64;
    let payload = (plan.timeline.event_count() as u64)
        .checked_mul(size_of::<crate::projekt::planung::CallbackEvent>() as u64)
        .ok_or("Arrangementereignisse sind zu groß")?;
    let roh = plan
        .frames
        .checked_mul(8)
        .ok_or("Arrangement ist zu groß")?;
    bus.checked_add(roh)
        .and_then(|n| n.checked_add(mix))
        .and_then(|n| n.checked_add(payload))
        .and_then(|n| n.checked_add(32 * 1024 * 1024))
        .map(|n| n.max(ARRANGEMENT_BUS_MAX_BYTES))
        .ok_or_else(|| "Arrangement-Arbeitsbedarf ist zu groß".into())
}
#[cfg(test)]
pub(crate) fn rendere_busse(
    plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<PatternBusPack, String> {
    let _ = arbeitsbytes_busse(&plan)?;
    let rate = plan.sample_rate;
    let frames = plan.frames;
    let mut renderer = PatternBusRenderer::neu(plan, samples, abbruch)?;
    let mut busse = vec![Vec::new(); renderer.adressen.len()];
    while renderer.frame < frames {
        let n = BUSFENSTER_FRAMES.min((frames - renderer.frame) as usize);
        renderer.rendere_fenster(n, abbruch)?;
        for (ziel, quelle) in busse.iter_mut().zip(renderer.busse()) {
            ziel.extend_from_slice(quelle);
        }
    }
    let busse = busse
        .into_iter()
        .zip(renderer.adressen)
        .map(|(pcm, adresse)| PatternBus {
            track: adresse.track,
            pfad: adresse.pfad,
            pcm: TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, rate, frames as usize),
        })
        .collect();
    Ok(PatternBusPack {
        busse,
        frames,
        abtastrate: rate,
    })
}

/// Der Busvorrat hängt von der Fenstergröße ab, niemals von der Projektdauer.
pub(crate) const BUSFENSTER_FRAMES: usize = 2048;
pub(crate) fn arbeitsbytes_busfenster(plan: &PatternPreviewPlan) -> Result<u64, String> {
    if plan.bus_adressen.len() > 256 {
        return Err("Mehr als 256 tatsächliche Patternbusse".into());
    }
    if plan.bus_adressen.is_empty() {
        return Ok(0);
    }
    let noten = plan
        .mix_noten
        .iter()
        .try_fold(0u64, |n, note| {
            n.checked_add(
                (size_of::<crate::projekt::planung::PatternNotenMix>()
                    + note
                        .huellen
                        .iter()
                        .map(std::mem::size_of_val)
                        .sum::<usize>()) as u64,
            )
        })
        .ok_or("Patternmix ist zu groß")?;
    let payload = (plan.timeline.event_count() as u64)
        .checked_mul(size_of::<crate::projekt::planung::CallbackEvent>() as u64 * 2)
        .ok_or("Patternereignisse sind zu groß")?;
    let busse = plan.bus_adressen.len() as u64 * BUSFENSTER_FRAMES as u64 * 8;
    noten
        .checked_mul(2)
        .and_then(|n| n.checked_add(payload))
        .and_then(|n| n.checked_add(busse + 32 * 1024 * 1024))
        .ok_or_else(|| "Patternfenster-Arbeitsbedarf ist zu groß".into())
}
pub(crate) struct PatternBusRenderer {
    pub(crate) adressen: Vec<crate::projekt::planung::InstrumentBusAdresse>,
    frame: u64,
    arbeit: Option<PatternBusArbeit>,
}
struct PatternBusArbeit {
    mixer: Mixer,
    routing: EreignisRouting,
    mix: StereoInstrumentMix,
    payload: CallbackPayload,
    planner: BlockPlanner,
    block: Vec<f32>,
}
impl PatternBusRenderer {
    pub(crate) fn neu(
        mut plan: PatternPreviewPlan,
        samples: &[(ObjectId, GeteilterTrack)],
        abbruch: &mut dyn FnMut() -> bool,
    ) -> Result<Self, String> {
        let _ = arbeitsbytes_busfenster(&plan)?;
        if plan.vorlauf_frames != 0 {
            return Err("Fortlaufender Arrangementbus beginnt am Projektursprung".into());
        }
        if plan.bus_adressen.is_empty() {
            return Ok(Self {
                adressen: Vec::new(),
                frame: 0,
                arbeit: None,
            });
        }
        let (mut mixer, routing, mut mix) = bereite_stimmen(&mut plan, samples, true, false)?;
        let payload = CallbackPayload::with_capacity(plan.timeline.event_count().max(1));
        let mut block = vec![0.0f32; 480 * 2];
        for _ in 0..(plan.sample_rate as usize * 2 / 5).div_ceil(480) {
            if abbruch() {
                return Err("Patternvorbereitung abgebrochen".into());
            }
            mixer.rendere_pattern_roh(&mut block, &payload, routing, &mut mix);
        }
        mix.busse = Some(
            (0..plan.bus_adressen.len())
                .map(|_| Vec::with_capacity(BUSFENSTER_FRAMES * 2))
                .collect(),
        );
        mix.beginne_zeitlinie();
        let planner = BlockPlanner::new(plan.timeline).map_err(|e| e.to_string())?;
        Ok(Self {
            adressen: plan.bus_adressen,
            frame: 0,
            arbeit: Some(PatternBusArbeit {
                mixer,
                routing,
                mix,
                payload,
                planner,
                block,
            }),
        })
    }
    pub(crate) fn rendere_fenster(
        &mut self,
        frames: usize,
        abbruch: &mut dyn FnMut() -> bool,
    ) -> Result<(), String> {
        if frames == 0 || frames > BUSFENSTER_FRAMES {
            return Err("Patternfenster braucht 1 bis 2048 Frames".into());
        }
        let ende = self
            .frame
            .checked_add(frames as u64)
            .ok_or("Patternframe überläuft")?;
        let Some(a) = self.arbeit.as_mut() else {
            self.frame = ende;
            return Ok(());
        };
        for bus in a.mix.busse.as_mut().ok_or("Patternbusvorrat fehlt")? {
            bus.clear();
        }
        let mut fertig = 0;
        while fertig < frames {
            if abbruch() {
                return Err("Arrangementpattern abgebrochen".into());
            }
            let n = 480.min(frames - fertig);
            a.planner
                .plan_block(self.frame + fertig as u64, n as u32, &mut a.payload)
                .map_err(|e| e.to_string())?;
            a.mixer
                .rendere_pattern_roh(&mut a.block[..n * 2], &a.payload, a.routing, &mut a.mix);
            if a.mix.mix_fehler {
                return Err("Arrangementnote hat keinen vorbereiteten Instanzmix".into());
            }
            fertig += n;
        }
        if a.mix
            .busse
            .as_ref()
            .is_none_or(|b| b.iter().any(|b| b.len() != frames * 2))
        {
            return Err("Patternbusfenster ist unvollständig".into());
        }
        self.frame = ende;
        Ok(())
    }
    pub(crate) fn busse(&self) -> &[Vec<f32>] {
        self.arbeit
            .as_ref()
            .and_then(|a| a.mix.busse.as_deref())
            .unwrap_or(&[])
    }
}

/// Der Offline-Zwilling des Klangladens: baut einen Sequenzer aus dem Plan. `erfasse_busse` sammelt die Busse des
/// Arrangements je Instanz (Gruppenbus); `mit_seqbussen` legt hinter die Kanäle die Busse des Sequenzers — das will der
/// Render des Sequenzers (`rendere_roh`, Stream), damit er live gleich klingt. Es wirkt nur, wenn der Plan Busse trägt
/// (`compile_sequencer_render_laenge`); Vorhören, Freeze und Transfer bleiben vor den Bussen, die Stems auch, außer mit
/// dem Abgriff „Wie im Mixer“.
fn bereite_stimmen(
    plan: &mut PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    erfasse_busse: bool,
    mit_seqbussen: bool,
) -> Result<(Mixer, EreignisRouting, StereoInstrumentMix), String> {
    if plan.tracks.len() > super::MAX_STIMMEN {
        return Err(format!(
            "Muster enthält {} Instrumente; höchstens {} sind erlaubt",
            plan.tracks.len(),
            super::MAX_STIMMEN
        ));
    }
    let mut mixer = Mixer::neu(plan.sample_rate as f32);
    if plan.tracks.len() > super::STARTSPUREN {
        drop(
            mixer.befehl(
                SeqBefehl::Spurspeicher(
                    Box::new(Spurspeicher::roh(plan.tracks.len())),
                    plan.tracks.len() as u8,
                )
                .an(Seqadresse::Global),
            ),
        );
    } else {
        drop(
            mixer.befehl(
                SeqBefehl::StimmenZahl(plan.tracks.len().max(1) as u8).an(Seqadresse::Global),
            ),
        );
    }
    drop(mixer.befehl(SeqBefehl::GainDb(0.0).an(Seqadresse::Global)));
    let solo = plan.tracks.iter().any(|t| t.enabled && t.channel.solo);
    let mut routen = Vec::new();
    let seqbusse = !erfasse_busse && mit_seqbussen && plan.busse.is_some();
    let mut stimmenmix = if erfasse_busse {
        StereoInstrumentMix::neu_trocken(plan)
    } else {
        StereoInstrumentMix::neu(plan, seqbusse)?
    };
    stimmenmix.mix_noten = std::mem::take(&mut plan.mix_noten);
    // Klang je Muster und Fahrten können weitere Klangbänke wählen. Auch sie sind vor dem ersten Frame da; fehlt eine,
    // bleibt es an ihrer Stelle still, wie live.
    let mut weitere: super::klangbank::Bankmenge = plan
        .muster_klang
        .iter()
        .flat_map(|k| k.tafel.plaetze.iter())
        .flat_map(|p| p.gueltige())
        .flat_map(|e| super::geraete::baenke_der_werte(e.art, &e.werte))
        .collect();
    for (index, track) in plan.tracks.iter().enumerate() {
        let TrackContent::Instrument { instrument } = &track.content else {
            return Err(format!("Spur {} ist kein Instrument", track.name));
        };
        let stimme = Stimme::von_index(index);
        let klang = Klangart::von_name(&instrument.name).ok_or_else(|| {
            format!(
                "Instrument {} hat einen unbekannten Klang: {}",
                track.name, instrument.name
            )
        })?;
        if instrument.voice_limit == 0 || instrument.voice_limit > 32 {
            return Err(format!(
                "Instrument {} braucht ein Stimmenlimit von 1 bis 32",
                track.name
            ));
        }
        let gain_db = 0.0; // Der gemeinsame Stereokanal trägt Trim/Fader, nie der Monobus.
        if !(f64::from(super::STIMME_MIN_DB)..=f64::from(super::STIMME_MAX_DB)).contains(&gain_db) {
            return Err(format!(
                "Instrumentpegel {} überschreitet den vorhandenen Stimmenbus",
                track.name
            ));
        }
        // Mit den Bussen des Sequenzers spielt jede Spur, und Stumm und Solo schließen ihr Tor dahinter: Der
        // Anschlag einer stummen Kick löst das Pumpen auch im Render aus.
        if track.enabled
            && (erfasse_busse || seqbusse || (!track.channel.mute && (!solo || track.channel.solo)))
        {
            routen.push((
                plan.registry.handle(&track.id).map_err(|e| e.to_string())?,
                stimme,
            ));
        }
        drop(mixer.befehl(SeqBefehl::Klang(stimme, klang).an(Seqadresse::Global)));
        for param in KlangParam::ALLE {
            let wert =
                instrument
                    .parameters
                    .get(param.name())
                    .map_or(Ok(param.vorgabe()), |v| {
                        v.as_f64()
                            .filter(|n| n.is_finite())
                            .map(|n| n as f32)
                            .ok_or_else(|| {
                                format!(
                                    "Ungültiger Klangparameter {} in {}",
                                    param.name(),
                                    track.name
                                )
                            })
                    })?;
            if !wert.is_finite() {
                return Err(format!("Klangparameter {} ist zu groß", param.name()));
            }
            drop(mixer.befehl(SeqBefehl::KlangParam(stimme, param, wert).an(Seqadresse::Global)));
        }
        // Die Geräteregler: `Klang` hat eine Gerätestimme eben auf die Vorgaben ihrer Tafel
        // gesetzt. Ihr Laufzeitblock und ihre Spursaat kommen über denselben Kern wie beim
        // Klangladen (`projekt::geraete::spurklang`), hinter dem Parameterteil des Klangvertrags,
        // und gehen als derselbe `GeraetSatz` an den Sequenzer — hinter dem Klang der Spur, weil
        // ein Satz keinen Klang umschaltet.
        #[cfg(test)]
        let mit_geraetewerten = !crate::ressourcen::mutanten::aktiv("render_ohne_geraetewerte");
        #[cfg(not(test))]
        let mit_geraetewerten = true;
        if mit_geraetewerten
            && let Some(k) = crate::projekt::geraete::spurklang(
                plan.geraete.as_ref(),
                &crate::projekt::klangvertrag::geraetespur_bereinigt(track),
            )
            .map_err(|e| format!("Instrument {}: {e}", track.name))?
        {
            // Der Render wartet auf die Klangbänke; live setzt der Ton ein, sobald sie da sind. Hekate spielt auch ohne
            // eine ihrer drei, im Render wie live.
            let hoerbar = track.enabled && !track.channel.mute;
            for bank in super::geraete::baenke_der_werte(k.art, &k.werte) {
                if let Err(satz) = stimmenmix.baenke.nimm(bank)
                    && hoerbar
                    && !super::geraete::spielt_ohne_bank(k.art)
                {
                    return Err(format!("Spur {}: {satz}", track.name));
                }
            }
            weitere = weitere.und(crate::projekt::geraete::bankbedarf::fahrtbaenke(
                &plan.automation,
                track,
                k.art,
                &k.werte,
            ));
            let mut satz = super::geraete::GeraeteSatz::neu();
            satz.anhaengen(super::geraete::GeraeteEintrag {
                stimme,
                art: k.art,
                werte: k.werte,
                pegel_db: None,
                saat: k.saat,
            });
            drop(mixer.befehl(SeqBefehl::GeraetSatz(Box::new(satz)).an(Seqadresse::Global)));
        }
        let ms = instrument.glide_ms;
        let gleit_frames = (ms * f64::from(plan.sample_rate) / 1000.0)
            .round()
            .clamp(1.0, f64::from(u32::MAX)) as u32;
        let modus = match instrument.voice_mode {
            VoiceMode::MonoRetrigger if ms > 0.0 => StimmenModus::Glide { gleit_frames },
            VoiceMode::MonoRetrigger => StimmenModus::Mono,
            VoiceMode::Legato => StimmenModus::Legato {
                uebergang_frames: if ms > 0.0 { gleit_frames } else { 0 },
            },
            VoiceMode::Poly => StimmenModus::Poly,
        };
        mixer.setze_pattern_quellvertrag(stimme, instrument.root_note, instrument.voice_limit);
        drop(mixer.befehl(SeqBefehl::Spielweise(stimme, modus).an(Seqadresse::Global)));
        let sustain = match instrument.parameters.get("sustain") {
            None => false,
            Some(v) => v
                .as_bool()
                .ok_or_else(|| format!("Instrument {}: sustain muss boolesch sein", track.name))?,
        };
        drop(mixer.befehl(SeqBefehl::Sustain(stimme, sustain).an(Seqadresse::Global)));
        drop(mixer.befehl(SeqBefehl::Choke(stimme, instrument.choke_group).an(Seqadresse::Global)));
        let tonhoehe = instrument.parameters.get("sampleTonhoehe").map_or(
            Ok(0.0),
            |v| v.as_f64().filter(|n| n.is_finite() && (-24.0..=24.0).contains(n))
                .ok_or_else(|| format!("Instrument {}: Sampletonhöhe muss zwischen -24 und 24 Halbtönen liegen", track.name)),
        )?;
        drop(mixer.befehl(SeqBefehl::ClipTonhoehe(stimme, tonhoehe as f32).an(Seqadresse::Global)));
        drop(
            mixer.befehl(
                SeqBefehl::StimmeGain(stimme, super::stimme_faktor(gain_db as f32))
                    .an(Seqadresse::Global),
            ),
        );
        drop(mixer.befehl(SeqBefehl::StimmeSend(stimme, 0.0).an(Seqadresse::Global)));
        if instrument.sample_source_id.is_some() {
            let (_, sample) = samples
                .iter()
                .find(|(id, _)| id == &track.id)
                .ok_or_else(|| format!("Echtes Sample für Instrument {} fehlt", track.name))?;
            let vorbereitet = if sample.ist_sampler() {
                sample.sampler_worker_bereit(plan.sample_rate)
            } else {
                sample.abtastrate() == plan.sample_rate && sample.kanaele() == 2
            };
            if !vorbereitet {
                return Err(format!(
                    "Sample für {} hat keinen vor dem Renderloop vorbereiteten Stereoabgriff",
                    track.name
                ));
            }
            let clip = match klang {
                // Kokytos liest die Aufnahme selbst; die Stimme zerlegt der Render vorab, live ein Faden.
                Klangart::Geraet(g) if g.liest_material() => {
                    let grenzen = crate::projekt::geraete::material::grenzen(instrument);
                    let clip = super::geraete::kokytos_gut::mit_gut(
                        sample,
                        &grenzen,
                        plan.sample_rate as f32,
                    )
                    .map_err(|e| format!("Spur {}: {e}", track.name))?;
                    if let Some(gut) = clip.schnipselgut()
                        && crate::projekt::geraete::material::braucht_stimme(
                            track,
                            plan.muster_klang.as_ref().map(|k| (&k.tafel, stimme)),
                            &plan.automation,
                        )
                    {
                        gut.bereite_stimme();
                    }
                    clip
                }
                _ => std::sync::Arc::clone(sample),
            };
            drop(mixer.befehl(SeqBefehl::Clip(stimme, Some(clip)).an(Seqadresse::Global)));
        } else if samples.iter().any(|(id, _)| id == &track.id) {
            return Err(format!("Unerwartete Samplequelle für {}", track.name));
        }
    }
    for bank in weitere.iter() {
        let _ = stimmenmix.baenke.nimm(bank);
    }
    // Klang je Muster: die Tafel dieses Plans (Stimmen nach seinen Spuren, ohne Pegel) hinter den Gerätesätzen — ein
    // Platz schreibt nur in eine Zeile, die schon für ihre Gerätestimme steht. Den Pegel je Platz trägt der
    // kanonische Kanal (`StereoInstrumentMix::ereignis`).
    if let Some(klang) = plan.muster_klang.clone() {
        stimmenmix.klang_pegel = klang.pegel;
        drop(
            mixer.befehl(SeqBefehl::KlangTafel(Some(Box::new(klang.tafel))).an(Seqadresse::Global)),
        );
    }
    if seqbusse && let Some(busse) = plan.busse.as_ref() {
        for befehl in busse.befehle(Seqadresse::Global, plan.tempo_bpm) {
            drop(mixer.befehl(befehl));
        }
        mixer.setze_pattern_busse_extern();
    } else {
        // Ohne Busse kommt das Tempo hier: Geräte im Takt lesen es vom Sequenzer.
        drop(mixer.befehl(SeqBefehl::Bpm(plan.tempo_bpm).an(Seqadresse::Global)));
    }
    // Die Bahnen über dieselbe Bindung wie live: die alten Stimmennamen und die Geräteregler je Spur.
    let routing = EreignisRouting::neu(&routen).map_err(|e| e.to_string())?;
    let spurrefs: Vec<&crate::projekt::Track> = plan.tracks.iter().collect();
    let bindungen = crate::projekt::planung::binde_automation(
        &plan.registry,
        &spurrefs,
        plan.automation.iter(),
    );
    for hinweis in &bindungen.hinweise {
        tracing::warn!("Offline-Render: {hinweis}");
    }
    let (routing, ausgelassen) = bindungen.eintragen(routing);
    if ausgelassen > 0 {
        tracing::warn!(
            ausgelassen,
            "Offline-Render: zu viele Automationsziele, weitere Bahnen bleiben wirkungslos"
        );
    }
    Ok((mixer, routing, stimmenmix))
}

/// Welche Klangbänke der Lauf dieses Plans wach hält.
#[cfg(test)]
pub(crate) fn gehaltene_baenke(
    mut plan: PatternPreviewPlan,
) -> Result<super::klangbank::Bankmenge, String> {
    let (_, _, mix) = bereite_stimmen(&mut plan, &[], false, true)?;
    Ok(mix.baenke.menge())
}

fn rendere_arbeit(
    plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    master: Option<&super::mastermix::Mastermix>,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<TrackPuffer, String> {
    let rate = plan.sample_rate;
    let pcm = rendere_pcm(plan, samples, master, soll_abbrechen)?;
    let n = pcm.len() / 2;
    Ok(TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, rate, n))
}

/// Der Rechenkern von [`rendere_arbeit`]: das PCM, bevor es ein Puffer wird.
fn rendere_pcm(
    plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    master: Option<&super::mastermix::Mastermix>,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, String> {
    rendere_pcm_mit(plan, samples, master, None, soll_abbrechen)
}

/// Eine Projektion verändert weder Noten noch Routing. Trockene Projektionen
/// entfernen ausschließlich additive Sends; Inserts bleiben am gewählten Abgriff.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct StemSignal {
    pub tracks: Option<Vec<ObjectId>>,
    pub before_channel: bool,
    pub before_fader: bool,
    pub dry: bool,
    pub send_mix: bool,
    pub tail_frames: usize,
}

/// Eine Projektion als eigener Lauf.
#[cfg(test)]
pub(crate) fn rendere_stem(
    plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    signal: &StemSignal,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, String> {
    rendere_pcm_mit(plan, samples, None, Some(signal), abbruch)
}

fn rendere_pcm_mit(
    mut plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    master: Option<&super::mastermix::Mastermix>,
    signal: Option<&StemSignal>,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, String> {
    if signal.is_some_and(|s| s.dry) {
        for track in &mut plan.tracks {
            track
                .channel
                .effects
                .retain(|e| e.kind.ist_vollsignal_insert());
        }
    }
    let frames = usize::try_from(plan.frames).map_err(|_| "Vorhörbereich ist zu groß")?;
    let bytes = frames
        .checked_mul(2)
        .and_then(|n| n.checked_mul(size_of::<f32>()))
        .ok_or("Vorhörbereich ist zu groß")?;
    let pcm_grenze = super::DATEIVORSCHAU_MAX_BYTES;
    if bytes == 0 || bytes > pcm_grenze {
        return Err(
            "Vorhörbereich überschreitet 64 MiB; einen kürzeren musikalischen Bereich wählen"
                .into(),
        );
    }
    if plan.tracks.len() > super::MAX_STIMMEN {
        return Err(format!(
            "Muster enthält {} Instrumente; höchstens {} können vorgehört werden",
            plan.tracks.len(),
            super::MAX_STIMMEN
        ));
    }
    let vorgeschichte =
        usize::try_from(plan.vorlauf_frames).map_err(|_| "Vorhörvorgeschichte ist zu groß")?;
    let total = frames
        .checked_add(vorgeschichte)
        .ok_or("Vorhörbereich ist zu groß")?;
    if total.checked_mul(8).is_none_or(|n| n > pcm_grenze) {
        return Err("Vorhörbereich samt notwendiger Vorgeschichte überschreitet 64 MiB; einen früheren oder kleineren Bereich wählen".into());
    }
    // Der Render des Sequenzers geht durch dessen Busse; eine Projektion (der Vergleichsweg der Stems) nicht.
    let (mut mixer, routing, mut stimmenmix) =
        bereite_stimmen(&mut plan, samples, false, signal.is_none())?;
    if let Some(s) = signal {
        stimmenmix.stem_weights = Some(
            plan.tracks
                .iter()
                .map(|t| {
                    if s.tracks.as_ref().is_none_or(|ids| ids.contains(&t.id)) {
                        if s.send_mix {
                            t.channel.effect_send as f32
                        } else {
                            1.0
                        }
                    } else {
                        0.0
                    }
                })
                .collect(),
        );
        stimmenmix.stem_before_channel = s.before_channel;
        stimmenmix.stem_before_fader = s.before_fader;
    }
    let mut payload = CallbackPayload::with_capacity(plan.timeline.event_count().max(1));
    let mut block = vec![0.0f32; 480 * 2];
    // Dasselbe Einschwingen der Klang-/Pegelrampen wie im Mastermix; Raster bleibt gestoppt.
    for _ in 0..(plan.sample_rate as usize * 2 / 5).div_ceil(480) {
        if soll_abbrechen() {
            return Err("Vorhörung abgebrochen".into());
        }
        mixer.rendere_pattern_roh(&mut block, &payload, routing, &mut stimmenmix);
    }
    stimmenmix.beginne_zeitlinie();
    let mut planner = BlockPlanner::new(plan.timeline).map_err(|e| e.to_string())?;
    let reserve_fahne = plan.sample_rate as usize * FAHNE_MAX_S as usize;
    let mut roh = Vec::with_capacity((total + reserve_fahne) * 2);
    let mut naht = plan
        .nahtlos
        .then(|| streaming::Naht::neu(plan.vorlauf_frames, plan.frames, plan.sample_rate));
    while roh.len() / 2 < total {
        if soll_abbrechen() {
            return Err("Vorhörung abgebrochen".into());
        }
        let von = roh.len() / 2;
        let n = 480.min(total - von);
        planner
            .plan_block(von as u64, n as u32, &mut payload)
            .map_err(|e| e.to_string())?;
        mixer.rendere_pattern_roh(&mut block[..n * 2], &payload, routing, &mut stimmenmix);
        let faktor = (10.0f64).powf(plan.gain_db / 20.0) as f32;
        for wert in &mut block[..n * 2] {
            *wert *= faktor;
        }
        if let Some(naht) = &mut naht {
            naht.fuehre(von as u64, &mut block[..n * 2]);
        }
        roh.extend_from_slice(&block[..n * 2]);
    }
    if stimmenmix.mix_fehler {
        return Err("Arrangementnoten haben keinen passenden vorbereiteten Instanzmix".into());
    }
    // NoteOff am musikalischen Ende und wirkliche Instrument-/FX-Fahne.
    // Keine neuen NoteOns hinter dem Bereich; compiler begrenzt genau diese Ereignisse.
    let ende = roh.len() / 2;
    let fahnen_frames = match signal {
        Some(s) => s.tail_frames,
        // Nahtlos: Der Ausklang liegt aus dem Vorlauf schon am Anfang, wie im Strom.
        None if plan.nahtlos => 0,
        None => plan.sample_rate as usize * FAHNE_MAX_S as usize,
    };
    if fahnen_frames > plan.sample_rate as usize * FAHNE_MAX_S as usize {
        return Err("Stem-Ausklang überschreitet zehn Sekunden".into());
    }
    let mut fahne = Vec::with_capacity(fahnen_frames * 2);
    while fahne.len() / 2 < fahnen_frames {
        if soll_abbrechen() {
            return Err("Vorhörung abgebrochen".into());
        }
        let n = 480.min(fahnen_frames - fahne.len() / 2);
        planner
            .plan_block((ende + fahne.len() / 2) as u64, n as u32, &mut payload)
            .map_err(|e| e.to_string())?;
        mixer.rendere_pattern_roh(&mut block[..n * 2], &payload, routing, &mut stimmenmix);
        let faktor = (10.0f64).powf(plan.gain_db / 20.0) as f32;
        for wert in &mut block[..n * 2] {
            *wert *= faktor;
        }
        fahne.extend_from_slice(&block[..n * 2]);
        if signal.is_none() && mixer.pattern_ruht() && stimmenmix.ruht() {
            break;
        }
    }
    // Dasselbe weiche Ende wie im Strom (`pattern_stream.rs`). Ein Stem behält die Länge, die sein Export nennt.
    let behalten = if signal.is_some() {
        fahne.len() / 2
    } else {
        crate::schnitt::fahne_ausblenden(&mut fahne, plan.sample_rate)
    };

    roh.extend_from_slice(&fahne[..behalten * 2]);
    drop(fahne);
    drop(stimmenmix);
    drop(mixer);
    // Genau einmal derselbe eingefrorene Produktions-Master; fertiges PCM geht hinter die Livekette.
    let mut pcm = if let Some(master) = master {
        super::mastermix::rendere(&roh, plan.sample_rate, master, soll_abbrechen)
            .map_err(|_| "Vorhörung abgebrochen")?
    } else {
        roh
    };
    // Vorgeschichte rechnet auch durch den Master; erst danach wird der Bereich ausgeschnitten.
    pcm.drain(..(vorgeschichte * 2).min(pcm.len()));
    if pcm
        .len()
        .checked_mul(size_of::<f32>())
        .is_none_or(|n| n > super::DATEIVORSCHAU_MAX_BYTES)
    {
        return Err(
            "Vorhörung samt Effektfahne überschreitet 64 MiB; kürzeren Bereich wählen".into(),
        );
    }
    Ok(pcm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::EffectKind;
    use crate::projekt::noten::Notenziel;
    use crate::projekt::planung::compile_pattern_preview;
    fn projekt(klang: &str) -> crate::projekt::Project {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        let TrackContent::Instrument { instrument } = &mut p
            .tracks
            .iter_mut()
            .find(|t| t.id.0 == "instrument")
            .unwrap()
            .content
        else {
            panic!()
        };
        instrument.name = klang.into();
        p
    }
    fn ziel() -> Notenziel {
        Notenziel {
            muster: ObjectId("muster".into()),
            instanz: None,
        }
    }
    fn pcm(
        p: &crate::projekt::Project,
        samples: &[(ObjectId, GeteilterTrack)],
    ) -> Result<TrackPuffer, String> {
        let plan = compile_pattern_preview(p, &ziel(), None, 48_000).unwrap();
        rendere(
            plan,
            samples,
            &super::super::mastermix::Mastermix::default(),
            &mut || false,
        )
    }
    /// Ein Studioprojekt mit vier alten Spuren und einem Charon dahinter, der allein spielt: ein
    /// gehaltenes C2 über einen halben Takt. `basis_hz` ist sein Filter-Grundwert
    /// (`filter.baseHz`), gesetzt über die Tat `geraetWerte` wie aus dem Gerätefenster.
    fn charon_projekt(basis_hz: f64) -> crate::projekt::Project {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[true]]}),
            "renderfix",
        )
        .unwrap();
        let e = crate::projekt::geraete::tat(
            &mut p,
            &serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
            0x0000_0c4a,
        )
        .expect("Charon angelegt");
        let geraet = e.felder["geraet"]["id"].as_str().unwrap().to_string();
        crate::projekt::geraete::tat(
            &mut p,
            &serde_json::json!({"tat":"geraetWerte","geraet":geraet,"werte":{"bass":{"filter.baseHz":basis_hz}}}),
            0,
        )
        .expect("Wert gesetzt");
        let spur = p.tracks.last().unwrap().id.clone();
        let muster_id = p
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .playing_pattern_id
            .clone();
        let muster = p.patterns.iter_mut().find(|m| m.id == muster_id).unwrap();
        let mut note = muster.notes[0].clone();
        muster.notes.clear();
        note.id = ObjectId("renderfix-note".into());
        note.track_id = spur;
        note.pitch = 36;
        note.velocity = 100;
        note.duration = crate::projekt::MusicalTime::ticks(1920);
        note.mode = crate::projekt::NoteMode::Gate;
        muster.notes.push(note);
        p
    }

    /// Zwei Projekte, die sich nur in einem Charon-Regler unterscheiden (`filter.baseHz` 210
    /// gegen 1300 Hz), rendern verschieden, und das offenere Filter trägt mehr Höhen; gleiche
    /// Werte rendern Bit für Bit gleich.
    ///
    /// Kontrolle: Mit `HADES_MUTANT=render_ohne_geraetewerte` muss dieser Test fallen.
    #[test]
    fn der_offline_render_wendet_die_geraeteregler_an() {
        let rendere = |basis_hz: f64| {
            let p = charon_projekt(basis_hz);
            let plan = crate::projekt::planung::compile_sequencer_render_laenge(
                &p,
                None,
                crate::projekt::planung::Renderlaenge::Durchlaeufe(1),
                48_000,
            )
            .unwrap();
            assert_eq!(plan.tracks.len(), 1, "nur der Charon trägt Noten");
            assert!(plan.geraete.is_some(), "der Plan trägt die Beatgeräte");
            rendere_roh(plan, &[], &mut || false).unwrap()
        };
        let bits = |x: &[f32]| x.iter().map(|w| w.to_bits()).collect::<Vec<_>>();
        // Die Energie der ersten Differenz des linken Kanals: ein Mass, das mit der Frequenz
        // wächst (Hochpass erster Ordnung).
        let hoehen = |x: &[f32]| {
            let links: Vec<f64> = x
                .as_chunks::<2>()
                .0
                .iter()
                .map(|f| f64::from(f[0]))
                .collect();
            links.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f64>()
        };
        let dunkel = rendere(210.0);
        let hell = rendere(1300.0);
        let nochmal = rendere(210.0);
        assert!(
            dunkel.iter().any(|w| w.abs() > 0.001),
            "der Charon klingt im Render"
        );
        assert_eq!(
            bits(&dunkel),
            bits(&nochmal),
            "gleiche Reglerwerte rendern Bit für Bit gleich"
        );
        assert_ne!(
            bits(&dunkel),
            bits(&hell),
            "ein anderer Geräteregler muss anders rendern"
        );
        assert!(
            hoehen(&hell) > 2.0 * hoehen(&dunkel),
            "das offenere Filter trägt mehr Höhen: {} gegen {}",
            hoehen(&hell),
            hoehen(&dunkel)
        );
    }

    /// `an`: eingeschaltet.
    fn charon_fahrt(
        parameter: &str,
        punkte: &[(i64, f64, &str)],
        an: bool,
    ) -> crate::projekt::Project {
        use crate::projekt::{AutomationLane, AutomationMode, AutomationPoint, MusicalTime};
        let mut p = charon_projekt(300.0);
        let charon = p.tracks.last().unwrap().id.clone();
        if let TrackContent::Instrument { instrument } = &mut p.tracks.last_mut().unwrap().content {
            instrument
                .parameters
                .insert("acid.envOctaves".into(), serde_json::json!(0.0));
        }
        // Ein Durchlauf ist das spielende Muster allein, keine Kette.
        p.global_sequencer.as_mut().unwrap().state.chain_enabled = false;
        let muster_id = p
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .playing_pattern_id
            .clone();
        let muster = p.patterns.iter_mut().find(|m| m.id == muster_id).unwrap();
        muster.length = MusicalTime::ticks(15_360);
        let vorlage = muster.notes[0].clone();
        muster.notes.clear();
        for viertel in 0..16i64 {
            let mut n = vorlage.clone();
            n.id = ObjectId(format!("fahrt-viertel-{viertel}"));
            n.start = MusicalTime::ticks(viertel * 960);
            n.duration = MusicalTime::ticks(480);
            muster.notes.push(n);
        }
        if !punkte.is_empty() {
            let id = ObjectId(format!("fahrt:{parameter}"));
            muster.automation_ids.push(id.clone());
            p.automation.push(AutomationLane {
                id,
                target_id: charon,
                effect_id: None,
                parameter: parameter.into(),
                enabled: an,
                mode: AutomationMode::Read,
                points: punkte
                    .iter()
                    .enumerate()
                    .map(|(i, &(tick, value, curve))| AutomationPoint {
                        id: ObjectId(format!("fahrt:{parameter}:{i}")),
                        at: MusicalTime::ticks(tick),
                        value,
                        curve: curve.into(),
                    })
                    .collect(),
                rhythmus: None,
            });
        }
        p.validate().unwrap();
        p
    }

    fn rendere_projekt(p: &crate::projekt::Project) -> Vec<f32> {
        let plan = crate::projekt::planung::compile_sequencer_render_laenge(
            p,
            None,
            crate::projekt::planung::Renderlaenge::Durchlaeufe(1),
            48_000,
        )
        .unwrap();
        rendere_roh(plan, &[], &mut || false).unwrap()
    }

    /// Helligkeit je Viertel (0,5 s bei 120 BPM): Energie der ersten Differenz des linken Kanals durch seine
    /// Energie. Steigt mit dem Spektralschwerpunkt (ein Hochpass erster Ordnung, normiert auf den Pegel).
    fn helligkeit_je_viertel(x: &[f32]) -> Vec<f64> {
        let links: Vec<f64> = x
            .as_chunks::<2>()
            .0
            .iter()
            .map(|f| f64::from(f[0]))
            .collect();
        links
            .chunks(24_000)
            .take(16)
            .map(|v| {
                let diff: f64 = v.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
                let energie: f64 = v.iter().map(|w| w * w).sum();
                diff / energie.max(1e-30)
            })
            .collect()
    }

    #[test]
    fn ohne_bahn_bitgleich_und_unbekannter_regler_wirkungslos() {
        let bits = |x: &[f32]| x.iter().map(|w| w.to_bits()).collect::<Vec<_>>();
        let fahrt = [(0, 300.0, "linear"), (15_360, 6000.0, "linear")];
        let ohne = rendere_projekt(&charon_fahrt("filter.baseHz", &[], true));
        assert!(ohne.iter().any(|w| w.abs() > 0.001), "der Charon klingt");
        let aus = rendere_projekt(&charon_fahrt("filter.baseHz", &fahrt, false));
        let unbekannt = rendere_projekt(&charon_fahrt("filter.gibtsNicht", &fahrt, true));
        assert_eq!(bits(&ohne), bits(&aus), "ausgeschaltete Bahn");
        assert_eq!(bits(&ohne), bits(&unbekannt), "unbekannter Regler");
        let an = rendere_projekt(&charon_fahrt("filter.baseHz", &fahrt, true));
        assert_ne!(bits(&ohne), bits(&an), "Kontrolle: die Fahrt wirkt");
    }

    #[test]
    fn charon_fahrt_wird_von_takt_zu_takt_heller_und_gehalten_springt() {
        let stetig = helligkeit_je_viertel(&rendere_projekt(&charon_fahrt(
            "filter.baseHz",
            &[(0, 300.0, "linear"), (15_360, 9000.0, "linear")],
            true,
        )));
        let gehalten = helligkeit_je_viertel(&rendere_projekt(&charon_fahrt(
            "filter.baseHz",
            &[(0, 300.0, "gehalten"), (7_680, 9000.0, "gehalten")],
            true,
        )));
        assert_eq!(stetig.len(), 16);
        assert_eq!(gehalten.len(), 16);
        let takt = |h: &[f64], t: usize| h[t * 4..t * 4 + 4].iter().sum::<f64>() / 4.0;
        for t in 1..4 {
            assert!(
                takt(&stetig, t) > 1.1 * takt(&stetig, t - 1),
                "Takt {} muss heller sein als Takt {t}: {:?}",
                t + 1,
                stetig
            );
        }
        assert!(takt(&stetig, 3) > 3.0 * takt(&stetig, 0), "{stetig:?}");
        let sprung = takt(&gehalten, 2) / takt(&gehalten, 1);
        assert!(
            sprung > 3.0,
            "gehalten springt bei Takt 3: {sprung} ({gehalten:?})"
        );
        for (a, b) in [(0, 1), (2, 3)] {
            let q = takt(&gehalten, b) / takt(&gehalten, a);
            assert!(
                (0.8..1.25).contains(&q),
                "gehalten bleibt zwischen den Punkten stehen: Takt {} gegen {}: {q}",
                b + 1,
                a + 1
            );
        }
        let groesster_schritt = stetig
            .windows(2)
            .map(|w| w[1] / w[0])
            .fold(0.0f64, f64::max);
        assert!(
            groesster_schritt < 0.5 * sprung,
            "stetig ohne Sprung: grösster Schritt je Viertel {groesster_schritt}, Sprung gehalten {sprung}"
        );
    }

    #[test]
    fn studio_sampletonhoehe_wirkt_im_kanonischen_offline_pcm_und_null_bleibt_bitgleich() {
        let mut p = projekt("stumm");
        p.patterns[0].automation_ids.clear();
        p.patterns[0].notes[0].mode = crate::projekt::NoteMode::OneShot;
        p.patterns[0].notes[0].pitch = 60;
        let track = p
            .tracks
            .iter_mut()
            .find(|t| t.id.0 == "instrument")
            .unwrap();
        let TrackContent::Instrument { instrument } = &mut track.content else {
            panic!("Instrument")
        };
        instrument.sample_source_id = Some(ObjectId("quelle".into()));
        instrument.root_note = 60;
        let sample = std::sync::Arc::new(TrackPuffer::aus_samples(
            vec![0.2; 4800 * 2].into_boxed_slice(),
            2,
            48_000,
            4800,
        ));
        let samples = [(ObjectId("instrument".into()), sample)];
        let original = pcm(&p, &samples).unwrap();
        let stimmen = |p: &mut crate::projekt::Project, wert: f64| {
            let TrackContent::Instrument { instrument } = &mut p
                .tracks
                .iter_mut()
                .find(|t| t.id.0 == "instrument")
                .unwrap()
                .content
            else {
                panic!("Instrument")
            };
            instrument
                .parameters
                .insert("sampleTonhoehe".into(), serde_json::json!(wert));
        };
        stimmen(&mut p, 0.0);
        let null = pcm(&p, &samples).unwrap();
        assert_eq!(original.frames(), null.frames());
        for i in 0..original.frames() {
            assert_eq!(original.frame(i), null.frame(i));
        }
        stimmen(&mut p, 12.5);
        let hoch = pcm(&p, &samples).unwrap();
        let aktiv = |t: &TrackPuffer| {
            (0..t.frames())
                .filter(|i| t.frame(*i).0.abs() > 0.005)
                .count()
        };
        assert!(
            aktiv(&original) > aktiv(&hoch) * 3 / 2,
            "Feinstimmung muss die wirkliche Samplelänge ändern"
        );
        stimmen(&mut p, 24.01);
        assert!(
            pcm(&p, &samples).is_err(),
            "unerlaubte Stimmung wird abgewiesen"
        );
    }
    #[test]
    fn vorhoeren_nimmt_echten_klang_und_kein_bassfallback() {
        let a = pcm(&projekt("sub"), &[]).unwrap();
        let b = pcm(&projekt("kick"), &[]).unwrap();
        assert!(a.frames() > 1000 && b.frames() > 1000);
        let n = a.frames().min(b.frames());
        let differenz = (0..n)
            .map(|i| (a.frame(i).0 - b.frame(i).0).abs())
            .fold(0.0f32, f32::max);
        assert!(
            differenz > 0.01,
            "tatsächliche Instrumentwahl muss PCM ändern: {differenz}"
        );
        assert!(pcm(&projekt("erfundener-klang"), &[]).is_err());
    }

    #[test]
    fn busfenster_behalten_stimmen_und_samplecursor_bei_jeder_fenstergroesse() {
        for klang in ["sub", "stumm"] {
            let mut p = projekt(klang);
            p.automation.clear();
            p.patterns[0].automation_ids.clear();
            let mut samples = Vec::new();
            if klang == "stumm" {
                p.patterns[0].notes[0].mode = crate::projekt::NoteMode::OneShot;
                let t = p
                    .tracks
                    .iter_mut()
                    .find(|t| t.id.0 == "instrument")
                    .unwrap();
                let TrackContent::Instrument { instrument } = &mut t.content else {
                    panic!()
                };
                instrument.sample_source_id = Some(ObjectId("quelle".into()));
                let pcm = (0..4800)
                    .flat_map(|n| {
                        let v = (n as f32 * 0.073).sin() * 0.2;
                        [v, -v]
                    })
                    .collect::<Vec<_>>();
                samples.push((
                    t.id.clone(),
                    std::sync::Arc::new(TrackPuffer::aus_samples(
                        pcm.into_boxed_slice(),
                        2,
                        48000,
                        4800,
                    )),
                ));
            }
            let plan =
                crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap();
            let anzahl = plan.bus_adressen.len();
            assert!(
                anzahl > 1,
                "wirkliche Gruppeninstanzen müssen eigene Busse behalten"
            );
            let mut a = PatternBusRenderer::neu(plan, &samples, &mut || false).unwrap();
            let plan =
                crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap();
            let mut b = PatternBusRenderer::neu(plan, &samples, &mut || false).unwrap();
            let sammle = |r: &mut PatternBusRenderer, groessen: &[usize]| {
                let mut out = vec![Vec::new(); anzahl];
                let mut at = 0;
                let mut i = 0;
                while at < 120_000 {
                    let n = groessen[i % groessen.len()].min(120_000 - at);
                    r.rendere_fenster(n, &mut || false).unwrap();
                    for (ziel, quelle) in out.iter_mut().zip(r.busse()) {
                        assert!(
                            quelle.capacity() <= BUSFENSTER_FRAMES * 2,
                            "Busvorrat darf nicht mit der Zeit wachsen"
                        );
                        ziel.extend_from_slice(quelle);
                    }
                    at += n;
                    i += 1;
                }
                out
            };
            let pa = sammle(&mut a, &[BUSFENSTER_FRAMES]);
            let pb = sammle(&mut b, &[1, 17, 127, 480, 2048, 31]);
            assert_eq!(
                pa, pb,
                "Stimmenphase/Ereignisse/Samplecursor müssen unabhängig von der Fensterteilung sein: {klang}"
            );
            let peak = pa.iter().flatten().map(|v| v.abs()).fold(0.0f32, f32::max);
            assert!(
                peak > 0.001,
                "der Vergleich muss tatsächliches PCM enthalten"
            );
        }
    }
    #[test]
    fn zwei_stunden_patternplan_braucht_keine_vollprojektbusse_im_ram() {
        let mut p = projekt("sub");
        let kurz = crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap();
        let bytes = arbeitsbytes_busfenster(&kurz).unwrap();
        p.arrangements
            .iter_mut()
            .find(|a| a.id == p.root_arrangement_id)
            .unwrap()
            .length = crate::projekt::MusicalTime::ticks(13_824_000);
        let lang = crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap();
        assert_eq!(lang.frames, 7200 * 48000);
        assert!(
            arbeitsbytes_busse(&lang).is_err(),
            "eine Vollbusaufnahme passt dafür nicht in ihr Profil"
        );
        assert_eq!(arbeitsbytes_busfenster(&lang).unwrap(), bytes);
        assert!(bytes < 64 * 1024 * 1024);
        let mut r = PatternBusRenderer::neu(lang, &[], &mut || false).unwrap();
        r.rendere_fenster(BUSFENSTER_FRAMES, &mut || false).unwrap();
        assert!(r.busse().iter().all(|b| b.len() == BUSFENSTER_FRAMES * 2));
    }

    #[test]
    fn gegensphasiges_sample_bleibt_stereo_statt_vor_dem_kanal_zu_verschwinden() {
        let mut p = projekt("stumm");
        p.patterns[0].automation_ids.clear();
        p.patterns[0].notes[0].mode = crate::projekt::NoteMode::OneShot;
        p.patterns[0].notes[0].pitch = 60;
        let t = p
            .tracks
            .iter_mut()
            .find(|t| t.id.0 == "instrument")
            .unwrap();
        t.channel = crate::projekt::ChannelSettings::default();
        let TrackContent::Instrument { instrument } = &mut t.content else {
            panic!()
        };
        instrument.sample_source_id = Some(ObjectId("quelle".into()));
        instrument.root_note = 60;
        let mut roh = Vec::with_capacity(4800 * 2);
        for n in 0..4800 {
            let x = (n as f32 * 0.073).sin() * 0.2;
            roh.extend_from_slice(&[x, -x]);
        }
        let sample = std::sync::Arc::new(TrackPuffer::aus_samples(
            roh.into_boxed_slice(),
            2,
            48000,
            4800,
        ));
        let a = pcm(&p, &[(ObjectId("instrument".into()), sample)]).unwrap();
        let peak = (0..a.frames())
            .map(|n| a.frame(n).0.abs())
            .fold(0.0f32, f32::max);
        assert!(
            peak > 0.01,
            "ein Mono-Abgriff löscht diese reale Stereoquelle: {peak}"
        );
        for n in 0..a.frames() {
            let (l, r) = a.frame(n);
            assert!(
                (l + r).abs() < 1e-6,
                "L/R-Gegenphase wurde verändert an Frame {n}"
            );
        }
    }

    #[test]
    fn sample_ist_notwendig_und_die_grundnote_veraendert_echte_pcm_dauer() {
        let mut p = projekt("stumm");
        let TrackContent::Instrument { instrument } = &mut p
            .tracks
            .iter_mut()
            .find(|t| t.id.0 == "instrument")
            .unwrap()
            .content
        else {
            panic!()
        };
        instrument.sample_source_id = Some(ObjectId("quelle".into()));
        instrument.root_note = 60;
        p.patterns[0].automation_ids.clear();
        p.patterns[0].notes[0].mode = crate::projekt::NoteMode::OneShot;
        let sample = std::sync::Arc::new(TrackPuffer::aus_samples(
            vec![0.2f32; 4800 * 2].into_boxed_slice(),
            2,
            48_000,
            4800,
        ));
        assert!(
            pcm(&p, &[]).is_err(),
            "fehlende Samplequelle wird nicht durch Synth ersetzt"
        );
        let samples = [(ObjectId("instrument".into()), sample)];
        let a = pcm(&p, &samples).unwrap();
        let TrackContent::Instrument { instrument } = &mut p
            .tracks
            .iter_mut()
            .find(|t| t.id.0 == "instrument")
            .unwrap()
            .content
        else {
            panic!()
        };
        instrument.root_note = 48;
        let b = pcm(&p, &samples).unwrap();
        let aktiv = |t: &TrackPuffer| {
            (0..t.frames())
                .filter(|i| t.frame(*i).0.abs() > 0.005)
                .count()
        };
        assert!(
            aktiv(&a) > aktiv(&b) * 3 / 2,
            "eine Oktave über Grundnote muss Sample schneller abspielen"
        );
    }
    #[test]
    fn ueberlange_vorhoerung_und_abbruch_starten_keinen_unbegrenzten_render() {
        let mut plan = compile_pattern_preview(&projekt("sub"), &ziel(), None, 48_000).unwrap();
        plan.frames = super::super::DATEIVORSCHAU_MAX_BYTES as u64;
        assert!(
            rendere(
                plan,
                &[],
                &super::super::mastermix::Mastermix::default(),
                &mut || false
            )
            .is_err()
        );
        let plan = compile_pattern_preview(&projekt("sub"), &ziel(), None, 48_000).unwrap();
        assert!(
            rendere(
                plan,
                &[],
                &super::super::mastermix::Mastermix::default(),
                &mut || true
            )
            .is_err()
        );
    }

    #[test]
    fn panorama_ist_echte_stereoaudio_und_unterschiedliche_fx_werden_getrennt_berechnet() {
        let mut p = projekt("sub");
        p.patterns[0].automation_ids.clear();
        p.tracks
            .iter_mut()
            .find(|t| t.id.0 == "instrument")
            .unwrap()
            .channel
            .pan = -1.0;
        let links = pcm(&p, &[]).unwrap();
        assert!((0..links.frames()).any(|i| links.frame(i).0.abs() > 0.001));
        assert!(
            (0..links.frames()).all(|i| links.frame(i).1.abs() < 1e-7),
            "Pan links muss echten rechten PCM-Kanal freilassen"
        );
        let mut zweite = p
            .tracks
            .iter()
            .find(|t| t.id.0 == "instrument")
            .unwrap()
            .clone();
        zweite.id = ObjectId("zweites-instrument".into());
        zweite.channel.pan = 1.0;
        zweite.channel.effects.push(crate::projekt::Effect {
            id: ObjectId("rechter-hall".into()),
            kind: EffectKind::Hall,
            enabled: true,
            bypassed: false,
            mix: 0.8,
            beats: 0.25,
            length: 0.6,
            damping: 0.2,
            parameters: crate::projekt::Parameters::new(),
        });
        p.tracks
            .iter_mut()
            .find(|t| t.id.0 == "instrument")
            .unwrap()
            .channel
            .effects
            .push(crate::projekt::Effect {
                id: ObjectId("linkes-echo".into()),
                kind: EffectKind::Echo,
                enabled: true,
                bypassed: false,
                mix: 0.7,
                beats: 0.5,
                length: 0.5,
                damping: 0.7,
                parameters: crate::projekt::Parameters::new(),
            });
        let mut note = p.patterns[0].notes[0].clone();
        note.id = ObjectId("zweite-note".into());
        note.track_id = zweite.id.clone();
        note.pitch = 67;
        p.patterns[0].notes.push(note);
        p.arrangements
            .iter_mut()
            .find(|a| a.id.0 == "innen")
            .unwrap()
            .track_ids
            .push(zweite.id.clone());
        p.tracks.push(zweite);
        let beide = pcm(&p, &[]).unwrap();
        assert!(
            (0..beide.frames())
                .any(|i| beide.frame(i).0.abs() > 0.001 && beide.frame(i).1.abs() > 0.001)
        );
        assert!(
            (0..beide.frames()).any(|i| (beide.frame(i).0 - beide.frame(i).1).abs() > 0.01),
            "Echo und Hall sind eigene Stereo-DSP-Zustände"
        );
        assert!(
            beide.frames() > links.frames(),
            "echte Effektfahne ist im Vorhör-PCM enthalten"
        );
    }
    #[test]
    fn mittiger_bereich_behaelt_samplecursor_und_mastervorgeschichte() {
        let p = projekt("sub");
        let voll = pcm(&p, &[]).unwrap();
        let bereich = crate::projekt::planung::MusicalRange::new(
            crate::projekt::MusicalTime::ticks(130),
            crate::projekt::MusicalTime::ticks(210),
        )
        .unwrap();
        let plan = compile_pattern_preview(&p, &ziel(), Some(bereich), 48_000).unwrap();
        let vorlauf = plan.vorlauf_frames as usize;
        let n = plan.frames as usize;
        assert!(vorlauf > 0);
        let teil = rendere(
            plan,
            &[],
            &super::super::mastermix::Mastermix::default(),
            &mut || false,
        )
        .unwrap();
        assert!(
            (0..n.saturating_sub(200)).any(|i| teil.frame(i).0.abs() > 0.005),
            "vor Bereichsbeginn angeschlagene Note klingt noch"
        );
        for i in 0..n.saturating_sub(200) {
            let (a, b) = (teil.frame(i), voll.frame(vorlauf + i));
            assert!(
                (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6,
                "kein neuer Anschlag/kein zurückgesetzter Master bei Sample {i}"
            );
        }
    }
    #[test]
    fn fx_tempo_beginn_und_wechsel_bewahren_echte_vorgeschichte() {
        use crate::projekt::navigation::Instanzschritt;
        use crate::projekt::noten::Noteninstanz;
        use crate::projekt::{MusicalTime, zeit::TempoPoint};
        let mut p = projekt("sub");
        p.patterns[0].automation_ids.clear();
        // Hörbarer Boden 1000, erster tatsächlicher NoteOn 1025.
        // Der Tempowechsel 1250 liegt hörbar danach; Echo-Vorgeschichte zählt.
        let crate::projekt::ClipContent::Arrangement { offset, .. } = &mut p
            .clips
            .iter_mut()
            .find(|c| c.id.0 == "aussen")
            .unwrap()
            .content
        else {
            panic!()
        };
        *offset = MusicalTime::ticks(300);
        let clip = p
            .clips
            .iter_mut()
            .find(|c| c.id.0 == "patternclip")
            .unwrap();
        let crate::projekt::ClipContent::Pattern {
            loop_length, phase, ..
        } = &mut clip.content
        else {
            panic!()
        };
        *loop_length = Some(MusicalTime::ticks(480));
        *phase = MusicalTime::ZERO;
        p.tempo.0.push(TempoPoint {
            at: MusicalTime::ticks(1250),
            bpm: 90.0,
        });
        p.tracks
            .iter_mut()
            .find(|t| t.id.0 == "instrument")
            .unwrap()
            .channel
            .effects
            .push(crate::projekt::Effect {
                id: ObjectId("tempo-echo".into()),
                kind: EffectKind::Echo,
                enabled: true,
                bypassed: false,
                mix: 0.8,
                beats: 0.5,
                length: 0.75,
                damping: 0.2,
                parameters: crate::projekt::Parameters::new(),
            });
        let ziel = Notenziel {
            muster: ObjectId("muster".into()),
            instanz: Some(Noteninstanz {
                pfad: vec![
                    Instanzschritt {
                        clip: ObjectId("aussen".into()),
                        wiederholung: 0,
                    },
                    Instanzschritt {
                        clip: ObjectId("gruppe".into()),
                        wiederholung: 0,
                    },
                ],
                clip: ObjectId("patternclip".into()),
            }),
        };
        let voll_plan = compile_pattern_preview(&p, &ziel, None, 48_000).unwrap();
        let teil_plan = compile_pattern_preview(
            &p,
            &ziel,
            Some(
                crate::projekt::planung::MusicalRange::new(
                    MusicalTime::ticks(1400),
                    MusicalTime::ticks(1800),
                )
                .unwrap(),
            ),
            48_000,
        )
        .unwrap();
        assert_eq!(voll_plan.tempo_bpm, 120.0);
        assert_eq!(
            teil_plan.tempo_bpm, 120.0,
            "Bereichstempo darf die Vorgeschichte nicht ersetzen"
        );
        assert_eq!(voll_plan.tempo_verlauf, teil_plan.tempo_verlauf);
        assert_eq!(teil_plan.tempo_verlauf.len(), 1);
        let expected = teil_plan
            .timeline
            .frame_at(MusicalTime::ticks(1250))
            .unwrap()
            - teil_plan
                .timeline
                .frame_at(MusicalTime::ticks(1000))
                .unwrap();
        assert_eq!(teil_plan.tempo_verlauf[0], (expected, 90.0));
        let mut werke = StereoInstrumentMix::neu(&teil_plan, false).unwrap();
        // Ohne die Busse des Sequenzers liest `naechstes` ihn nicht; er steht nur in der Signatur.
        let mut seq = crate::audio::Sequenzer::neu(48_000.0);
        assert!(
            werke.frame.is_none(),
            "stilles Einschwingen darf die Zeitkarte nicht vorziehen"
        );
        werke.beginne_zeitlinie();
        for _ in 0..expected {
            werke.beginne_frame(&mut seq);
            werke.naechstes(&mut seq);
        }
        assert_eq!(werke.tempo_index, 0);
        assert_eq!(
            seq.bpm(),
            128.0,
            "vor dem Wechsel rührt niemand das Tempo an"
        );
        werke.beginne_frame(&mut seq);
        assert_eq!(
            werke.tempo_index, 1,
            "Wechsel liegt am tatsächlichen PCM-Frame"
        );
        assert_eq!(
            seq.bpm(),
            90.0,
            "die Geräte im Takt lesen dasselbe Tempo wie die Kanäle"
        );
        drop(werke);
        let start = teil_plan.vorlauf_frames as usize;
        let n = teil_plan.frames as usize;
        let master = super::super::mastermix::Mastermix::default();
        let voll = rendere(voll_plan, &[], &master, &mut || false).unwrap();
        let teil = rendere(teil_plan, &[], &master, &mut || false).unwrap();
        assert!((0..n.saturating_sub(200)).any(|i| teil.frame(i).0.abs() > 0.005));
        for i in 0..n.saturating_sub(200) {
            let (a, b) = (teil.frame(i), voll.frame(start + i));
            assert!(
                (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6,
                "Tempo-/Echo- und Mastervorgeschichte unterscheiden sich bei PCM-Frame {i}"
            );
        }
    }
    #[test]
    fn arbeitsbedarf_zaehlt_doppelte_fahne_bei_jeder_rate_ausdruecklich() {
        let mut p = projekt("sub");
        let track = p
            .tracks
            .iter_mut()
            .find(|t| t.id.0 == "instrument")
            .unwrap();
        for i in 0..32 {
            track.channel.effects.push(crate::projekt::Effect {
                id: ObjectId(format!("bedarf-echo-{i}")),
                kind: EffectKind::Echo,
                enabled: true,
                bypassed: false,
                mix: 0.5,
                beats: 0.25,
                length: 0.5,
                damping: 0.2,
                parameters: crate::projekt::Parameters::new(),
            });
        }
        for rate in [44_100, 48_000, 96_000, 192_000, 384_000] {
            let plan = compile_pattern_preview(&p, &ziel(), None, rate).unwrap();
            let raw = (plan.frames + plan.vorlauf_frames + u64::from(rate) * 10) * 8;
            let fx = 32 * u64::from(rate) * 8 * 8;
            let separate_fahne = u64::from(rate) * 10 * 8;
            let payload = plan.timeline.event_count() as u64
                * size_of::<crate::projekt::planung::CallbackEvent>() as u64;
            let peak = arbeitsbytes(&plan).unwrap();
            assert!(
                peak >= raw + fx + separate_fahne + payload + 32 * 1024 * 1024,
                "{rate} Hz muss gleichzeitige Roh- und Fahnenkapazität wirklich reservieren"
            );
            assert!(peak >= super::super::DATEIVORSCHAU_MAX_BYTES as u64);
        }
    }
}
