use super::{
    AppState,
    protocol::{ErrorCode, Event},
    vorhoeren::{self, VorhoerAbsicht},
};
use crate::audio::{SampleAusschnitt, masterauftrag::MasterSchnappschuss};
use crate::decode::{GeteilterTrack, TrackPuffer};
use crate::projekt::planung::{MusicalRange, compile_pattern_preview};
use crate::projekt::{MusicalTime, Project, Track, TrackContent, noten::Notenziel};
use crate::ressourcen::{Absicht, Bedarf, Jobklasse};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Vorhoerbereich {
    pub start: MusicalTime,
    pub end: MusicalTime,
}
impl Vorhoerbereich {
    fn musikalisch(self) -> Result<MusicalRange, String> {
        MusicalRange::new(self.start, self.end).map_err(|e| e.to_string())
    }
}

pub(super) struct Vorhoerauftrag {
    absicht: VorhoerAbsicht,
    master: MasterSchnappschuss,
}
/// Muss im Empfangsarm vor Spawn laufen. Ticket und Master entstehen vor langer Arbeit.
pub(super) fn reserviere(state: &AppState) -> Result<Vorhoerauftrag, String> {
    let absicht = vorhoeren::reserviere(state)?;
    let master = super::ws::masterauftrag::aktuelles_pult(state, 0, "Pattern-Vorschau".into())?;
    master.pruefe()?;
    Ok(Vorhoerauftrag { absicht, master })
}
impl Vorhoerauftrag {
    /// Aus dem Studio vorgehört: Dann gilt dessen Hörpegel.
    pub(super) fn im_studio(mut self, studio: bool) -> Self {
        self.absicht.studio = studio;
        self
    }
}
fn fehler(id: u32, text: String) -> Event {
    Event::Error {
        id: Some(id),
        code: ErrorCode::BadRequest,
        message: text,
    }
}

pub(super) async fn starten(
    state: &Arc<AppState>,
    id: u32,
    projektname: String,
    ziel: Notenziel,
    bereich: Option<Vorhoerbereich>,
    erwartete_revision: u64,
    auftrag: Result<Vorhoerauftrag, String>,
) -> Event {
    let ergebnis=async {
        let Vorhoerauftrag{absicht,master}=auftrag?;
        let mix=master.mastermix()?;
        vorhoeren::pruefe(state,absicht)?;
        if !super::projekte::name_erlaubt(&projektname){return Err("Projektname ist nicht erlaubt".into());}
        let name=projektname.clone();
        let projekt=state.ressourcen().ausfuehren(Bedarf{klasse:Jobklasse::ProjektIo,cpu_einheiten:1,io_einheiten:1,bytes_spitze:192*1024*1024,bytes_ergebnis_max:0,ergebnis:None,absicht:Some(Absicht{bereich:"dateivorschau:projekt".into(),generation:absicht.generation})},move |schein|{
            if schein.soll_abbrechen(){return Err("Projekt-Vorhörung abgebrochen".to_string());}
            let stand=super::projekte::lies_kanonisch_in(&super::projekte::ordner(),&name)?.ok_or_else(||"Projekt gibt es nicht".to_string())?;
            let p=stand.projekt;
            if p.edit_revision!=erwartete_revision{return Err("Der gespeicherte Musterstand hat sich geändert; Ansicht erneut laden".into());}
            Ok(p)
        }).await.map_err(|e|e.to_string())?;
        vorhoeren::pruefe(state,absicht)?;
        let range=bereich.map(Vorhoerbereich::musikalisch).transpose()?;
        let plan=compile_pattern_preview(&projekt,&ziel,range,absicht.abtastrate).map_err(|e|e.to_string())?;
        let arbeitsbytes=crate::audio::mustervorhoeren::arbeitsbytes(&plan)?;
        let name=projekt.patterns.iter().find(|p|p.id==ziel.muster).map(|p|p.name.clone()).ok_or_else(||"Muster fehlt".to_string())?;
        let mut samples=Vec::new();
        for (index,track) in plan.tracks.iter().enumerate(){
            if matches!(&track.content,TrackContent::Instrument{instrument} if instrument.sample_source_id.is_some()){
                let leihe=sample_vorbereiten(state,&projekt,track,index,absicht).await?;
                samples.push((track.id.clone(),leihe));
            }
        }
        vorhoeren::pruefe(state,absicht)?;
        let arbeitsbytes=super::sampler_worker::arbeitsbytes(&samples,absicht.abtastrate,arbeitsbytes)?;
        let abbruch_state=Arc::clone(state);
        let leihe=vorhoeren::bereite_pcm_mit_spitze(state,absicht,arbeitsbytes,move |schein|{
            // Die Closure besitzt alle tatsächlichen Ergebnisleases bis hinter den letzten Samplezugriff.
            let pcm=super::sampler_worker::vorbereiten(&samples,absicht.abtastrate,&mut ||schein.soll_abbrechen()||vorhoeren::pruefe(&abbruch_state,absicht).is_err())?;
            crate::audio::mustervorhoeren::rendere(plan,&pcm,&mix,&mut ||schein.soll_abbrechen()||vorhoeren::pruefe(&abbruch_state,absicht).is_err())
        }).await?;
        Ok::<_,String>((absicht,master,leihe,name))
    }.await;
    match ergebnis {
        Ok((a, m, l, n)) => vorhoeren::uebernehme(state, id, a, l, n, Some(m)),
        Err(e) => fehler(id, e),
    }
}

async fn sample_vorbereiten(
    state: &Arc<AppState>,
    projekt: &Project,
    track: &Track,
    index: usize,
    absicht: VorhoerAbsicht,
) -> Result<GeteilterTrack, String> {
    let abbruchzustand = Arc::clone(state);
    let auftrag = super::arrangement_audio::ArrangementAbsicht {
        klasse: Jobklasse::HoerbaresVorladen,
        bereich: "dateivorschau".into(),
        generation: absicht.generation,
        rate: absicht.abtastrate,
        quell_bereich: None,
        abbruch: Arc::new(move || vorhoeren::pruefe(&abbruchzustand, absicht).is_err()),
    };
    sample_mit_absicht(state, projekt, track, &auftrag, index).await
}

pub(super) async fn sample_mit_absicht(
    state: &Arc<AppState>,
    projekt: &Project,
    track: &Track,
    absicht: &super::arrangement_audio::ArrangementAbsicht,
    index: usize,
) -> Result<GeteilterTrack, String> {
    sample_mit_herkunft(state, projekt, track, absicht, index)
        .await
        .map(|(pcm, _)| pcm)
}
/// Was mit einer Datei ist, die sich nicht laden ließ: Sie fehlt, oder `grund`.
pub(super) fn dateigrund(pfad: &std::path::Path, grund: &str) -> String {
    let datei = pfad
        .file_name()
        .map_or_else(|| pfad.to_string_lossy(), |n| n.to_string_lossy());
    // Auf einem anderen Rechner sieht hier niemand nach: Schon das meldet Windows dort an.
    if super::ws::ist_netzpfad(pfad) || pfad.is_file() {
        format!("Die Datei „{datei}“ ist nicht zu lesen: {grund}")
    } else {
        format!("Die Datei „{datei}“ fehlt.")
    }
}

/// „Spur 3 „Kick“: Die Datei „kick.wav“ fehlt.“ — die Absage eines Exports nennt Spur und Datei. Gezählt wird wie im
/// Rack: die Instrumentspuren des Sequenzers, dem die Spur gehört.
fn spursatz(projekt: &Project, track: &Track, grund: &str) -> String {
    let instrument = |id: &&crate::projekt::ObjectId| {
        projekt
            .tracks
            .iter()
            .any(|t| &t.id == *id && matches!(t.content, TrackContent::Instrument { .. }))
    };
    let nr = projekt
        .global_sequencer
        .iter()
        .map(|s| &s.track_ids)
        .chain(projekt.decks.iter().map(|d| &d.track_ids))
        .find_map(|ids| ids.iter().filter(instrument).position(|id| id == &track.id));
    let spur = match nr {
        Some(nr) => format!("Spur {} „{}“", nr + 1, track.name),
        None => format!("Spur „{}“", track.name),
    };
    let quelle = match &track.content {
        TrackContent::Instrument { instrument } => instrument
            .sample_source_id
            .as_ref()
            .and_then(|id| projekt.sources.iter().find(|s| &s.id == id)),
        _ => None,
    };
    match quelle {
        Some(quelle) => format!("{spur}: {}", dateigrund(&quellpfad(quelle), grund)),
        None => format!("{spur}: {grund}"),
    }
}

/// Wo die Datei einer Quelle liegt; ein relativer Ort gilt ab dem Projektordner.
fn quellpfad(quelle: &crate::projekt::Source) -> PathBuf {
    let pfad = PathBuf::from(&quelle.location);
    if pfad.is_absolute() {
        pfad
    } else {
        super::projekte::ordner().join(pfad)
    }
}

pub(super) async fn sample_mit_herkunft(
    state: &Arc<AppState>,
    projekt: &Project,
    track: &Track,
    absicht: &super::arrangement_audio::ArrangementAbsicht,
    index: usize,
) -> Result<
    (
        GeteilterTrack,
        crate::ressourcen::renderherkunft::Renderquelle,
    ),
    String,
> {
    match lade_sample(state, projekt, track, absicht, index).await {
        // Wer abbricht oder überholt wird, hat kein Problem mit seiner Datei.
        Err(grund) if !(absicht.abbruch)() => Err(spursatz(projekt, track, &grund)),
        ergebnis => ergebnis,
    }
}

async fn lade_sample(
    state: &Arc<AppState>,
    projekt: &Project,
    track: &Track,
    absicht: &super::arrangement_audio::ArrangementAbsicht,
    index: usize,
) -> Result<
    (
        GeteilterTrack,
        crate::ressourcen::renderherkunft::Renderquelle,
    ),
    String,
> {
    let TrackContent::Instrument { instrument } = &track.content else {
        return Err("Notenspur ist kein Instrument".into());
    };
    let source_id = instrument
        .sample_source_id
        .as_ref()
        .ok_or("Samplequelle fehlt")?;
    let source = projekt
        .sources
        .iter()
        .find(|s| &s.id == source_id)
        .ok_or("Kanonische Samplequelle fehlt")?;
    let pfad = super::ws::pfad_erlaubt(&quellpfad(source), state)?;
    let abbruch = Arc::clone(&absicht.abbruch);
    let bereich = format!("{}:sample:{index}", absicht.bereich);
    let quelle = super::deck_stream::quelle_gehalten_anfordern(
        state,
        pfad,
        absicht.klasse,
        Some(Absicht {
            bereich: format!("{bereich}:quelle"),
            generation: absicht.generation,
        }),
        move || abbruch(),
    )
    .await
    .map(|(quelle, anker)| quelle.mit_anker(anker))
    .map_err(|e| e.to_string())?;
    let renderquelle = crate::ressourcen::renderherkunft::Renderquelle::aus(
        Some(source_id.0.clone()),
        quelle.fassung(),
    );
    let info = quelle.info();
    let ausschnitt = if let Some(wert) = instrument.parameters.get("sampleAusschnitt") {
        serde_json::from_value::<SampleAusschnitt>(wert.clone())
            .map_err(|e| format!("Gespeicherter Sampleausschnitt ist ungültig: {e}"))?
    } else {
        SampleAusschnitt {
            abtastrate: info.abtastrate,
            anfang: 0,
            laenge: info.frames.ok_or("Samplelänge ist noch nicht bekannt")?,
            einblend_frames: 0,
            ausblend_frames: 0,
            einblend_kurve: crate::schnitt::Kurve::Linear,
            ausblend_kurve: crate::schnitt::Kurve::Linear,
        }
    };
    ausschnitt.pruefe(info)?;
    // Grenze gilt dem gespeicherten Originalausschnitt; SRC-LOD belegt separat reservierte Bytes.
    let original_bytes = ausschnitt
        .laenge
        .checked_mul(8)
        .ok_or("Originalsample ist zu groß")?;
    if original_bytes == 0 || original_bytes > crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64 {
        return Err("Originalsample überschreitet 12 MiB; kürzeren Sampleausschnitt wählen".into());
    }
    let rate = absicht.rate;
    let schluessel = super::sampler_broker::source_key(
        quelle.schluessel().clone(),
        ausschnitt.parameter_digest(),
        rate,
    );
    let request = super::sampler_broker::quelle(
        state.ressourcen(),
        absicht.klasse,
        schluessel,
        Some(Absicht {
            bereich: format!("{bereich}:pcm"),
            generation: absicht.generation,
        }),
        rate,
        super::sampler_broker::Quellreserve {
            original_pcm_max: original_bytes,
            decoder_arbeit_max: crate::ressourcen::pcm_stream::PCM_BLOCK_ARBEIT_MAX_BYTES,
        },
        move |schein| ausschnitt.dekodiere(&quelle, &mut || schein.soll_abbrechen()),
    );
    // Die gesamte Bank-/Source-Anforderung gehört diesem Verbraucher. Der Drop
    // meldet nur dessen echte Brokerwache ab; geteilte Produzenten arbeiten weiter.
    let lease = super::sampler_broker::warte_mit_abbruch(
        async { request.await.map_err(|e| e.to_string()) },
        &*absicht.abbruch,
        "Instrument-Sample durch eine neuere Absicht ersetzt",
    )
    .await?;
    if (absicht.abbruch)() {
        return Err("Instrument-Sample durch eine neuere Absicht ersetzt".into());
    }
    Ok((TrackPuffer::aus_sampler_leihe(lease), renderquelle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn die_absage_nennt_spur_und_datei() {
        let ordner = crate::testordner::Testordner::neu("spursatz");
        let weg = ordner.join("weg.wav");
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({
                "bpm":120.0,"laeuft":false,"stimmen":4,
                "muster":[[true],[],[],[true]]
            }),
            "spursatz",
        )
        .unwrap();
        p.tracks[1].name = "Rassel".into();
        assert_eq!(
            spursatz(&p, &p.tracks[1], "zu gross"),
            "Spur 2 „Rassel“: zu gross"
        );
        let id = crate::projekt::ObjectId("source:weg".into());
        p.sources.push(crate::projekt::Source {
            id: id.clone(),
            name: "Rassel".into(),
            location: weg.display().to_string(),
            previous_locations: Vec::new(),
            format: None,
            fingerprint: None,
            beatgrid: None,
            origin: crate::projekt::SourceOrigin::Imported,
        });
        let TrackContent::Instrument { instrument } = &mut p.tracks[1].content else {
            panic!("Instrument");
        };
        instrument.sample_source_id = Some(id);
        assert_eq!(
            spursatz(&p, &p.tracks[1], "Datei nicht lesbar"),
            "Spur 2 „Rassel“: Die Datei „weg.wav“ fehlt."
        );
        std::fs::write(&weg, b"kein Ton").unwrap();
        assert_eq!(
            spursatz(&p, &p.tracks[1], "kein Ton darin"),
            "Spur 2 „Rassel“: Die Datei „weg.wav“ ist nicht zu lesen: kein Ton darin"
        );
    }
}
