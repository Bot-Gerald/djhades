//! Dateiausgabe des fortlaufenden Sequenzer-Renders.
use super::*;
use crate::schnitt::stream_pcm::{BLOCK_FRAMES, PcmSpool};

/// So viele Frames rechnet der Renderer je Abbruchfrage (`rendere_roh_stream`).
const VORLAUF_BLOCK: u64 = 480;

/// Ein Familienmanifest neben dem Beat, auf Wunsch. Der Kontext nennt Projekt und Revision;
/// ohne ihn bezeichnet der Inhalt des Beats die Fassung.
pub(super) struct Familienwunsch {
    pub kontext: Option<crate::ressourcen::renderherkunft::Renderkontext>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn rechne_und_schreibe_in(
    ordner: &std::path::Path,
    plan: PatternPreviewPlan,
    samples: &[(crate::projekt::ObjectId, crate::decode::GeteilterTrack)],
    name: Option<&str>,
    ziel: Option<f32>,
    ueberschreiben: bool,
    familie: Option<Familienwunsch>,
    lauf: &ExportLauf,
    abbruch: &mut impl FnMut() -> bool,
    herkunft: Option<&super::super::seq_herkunft::Herkunft>,
) -> Result<crate::muster::Gerendert, String> {
    std::fs::create_dir_all(ordner).map_err(|e| e.to_string())?;
    let max_frames = plan
        .frames
        .checked_add(u64::from(BEAT_RATE) * FAHNE_MAX_S)
        .ok_or("Renderlänge überläuft")?;
    let name = crate::muster::beat_name_in(name, ordner);
    let dateiname = format!("{name}.wav");
    let pfad = ordner.join(&dateiname);
    // Alle Ziele vor dem Render: ein vorhandener Beat ohne Ersatzwunsch oder ein fremdes
    // Manifest scheitert jetzt vor der Rechnung, nicht an ihrem Ende.
    let mut ziele = vec![pfad.clone()];
    if familie.is_some() {
        ziele.push(crate::schnitt::exportfamilie::manifest_pfad(&pfad));
    }
    crate::schnitt::ExportDateien::mit_ersatz(ueberschreiben)
        .pruefe_ziele_vorab(&ziele)
        .map_err(|e| e.to_string())?;
    // Rohstrom plus fertige WAV leben gleichzeitig; der Altname wird erst zuletzt ersetzt.
    crate::schnitt::pruefe_stream_platz(ordner, max_frames.saturating_mul(16))
        .map_err(|e| e.to_string())?;
    let bpm = plan.tempo_bpm;
    let musik_frames = plan.frames;
    // Der Vorlauf einer nahtlosen Datei wird gerechnet und nicht geschrieben. Damit der Balken dabei nicht steht, zählt
    // die Abbruchfrage mit: Der Renderer stellt sie einmal je Block.
    let vorlauf = plan.vorlauf_frames;
    let gesamt = (vorlauf + musik_frames) as f32;
    let mut gerechnet = 0u64;
    let mut frage = || {
        gerechnet += VORLAUF_BLOCK;
        if gerechnet < vorlauf && gerechnet.is_multiple_of(VORLAUF_BLOCK * 128) {
            lauf.fortschritt(0.3 + 0.5 * (gerechnet as f32 / gesamt));
        }
        abbruch()
    };
    let mut roh = PcmSpool::neu(ordner).map_err(|e| e.to_string())?;
    let mut spitze = 0.0f32;
    let mut zuletzt = 0u64;
    crate::audio::mustervorhoeren::rendere_roh_stream(plan, samples, &mut frage, &mut |block| {
        for v in block {
            if !v.is_finite() {
                return Err("Render enthält einen ungültigen Audiowert".into());
            }
            spitze = spitze.max(v.abs());
        }
        roh.schreibe(block).map_err(|e| e.to_string())?;
        let frames = roh.frames();
        if frames.saturating_sub(zuletzt) >= 65_536 {
            lauf.fortschritt_frames(
                0.3 + 0.5 * ((vorlauf + frames) as f32 / gesamt).min(1.0),
                frames,
                musik_frames.max(frames),
            );
            zuletzt = frames;
        }
        Ok(())
    })?;
    roh.pruefe_wav(32).map_err(|e| e.to_string())?;
    let ziel = crate::muster::ausgabespitze(ziel, spitze);
    let faktor = match ziel {
        Some(z) if spitze > 0.0 => {
            f64::from(crate::audio::dsp::db_zu_linear(z)) / f64::from(spitze)
        }
        _ => 1.0,
    };
    let frames = roh.frames();
    let mut finale_spitze = 0.0f32;
    // Der eine Schreibvorgang der Tempdatei — für beide Veröffentlichungswege.
    let mut schreibe_temp =
        |temp: &std::path::Path, abbruch: &mut dyn FnMut() -> bool| -> Result<(), String> {
            let mut schreiber = crate::aufnahme::WavSchreiber::neu(temp, BEAT_RATE, 2)
                .map_err(|e| e.to_string())?;
            let mut block = vec![0.0; BLOCK_FRAMES * 2];
            let mut frame = 0;
            while frame < frames {
                if abbruch() {
                    return Err("Musterexport abgebrochen".to_string());
                }
                let n = (frames - frame).min(BLOCK_FRAMES as u64) as usize;
                let block = &mut block[..n * 2];
                roh.lies(frame, block).map_err(|e| e.to_string())?;
                for v in block.iter_mut() {
                    // Auch bei Faktor 1 dieselbe Operation wie normalisiere_spitze.
                    if ziel.is_some() && spitze > 0.0 {
                        *v = (f64::from(*v) * faktor) as f32;
                    }
                    finale_spitze = finale_spitze.max(v.abs());
                }
                schreiber.schreibe(block).map_err(|e| e.to_string())?;
                frame += n as u64;
            }
            schreiber.sichere().map_err(|e| e.to_string())?;
            drop(schreiber);
            // Metadaten sind Teil derselben atomar veroeffentlichten Datei.
            match herkunft {
                Some(h) => super::super::seq_herkunft::anhaengen(temp, h),
                None => Ok(()),
            }
        };
    let (pruefung, familie_pfad) = match familie {
        None => {
            let pruefung = crate::ressourcen::schreibweg::schreiben_mit_wahl_mit_abbruch(
                &pfad,
                ueberschreiben,
                abbruch,
                |temp, abbruch| {
                    schreibe_temp(temp, abbruch)?;
                    // Dieselbe Endprüfung wie der Schnittexport, vor der Veröffentlichung.
                    crate::muster::endpruefung_vor_veroeffentlichung(temp, &pfad, frames, abbruch)
                },
                |e| {
                    if e.kind() == std::io::ErrorKind::AlreadyExists {
                        format!(
                            "Exportziel existiert bereits: {}; zum bewussten Ersetzen ueberschreiben=true setzen",
                            pfad.display()
                        )
                    } else {
                        format!("{} nicht schreibbar: {e}", pfad.display())
                    }
                },
                || "Musterexport abgebrochen".to_string(),
                |p, e| lauf.melde_bereinigungsfehler(format!("{}: {e}", p.display())),
            )?;
            (pruefung, None)
        }
        Some(wunsch) => {
            // Beat und Manifest als ein Paket: beide oder keines.
            let mut paket = crate::schnitt::ExportDateien::mit_ersatz(ueberschreiben);
            match mit_familie(
                &mut paket,
                &pfad,
                frames,
                wunsch,
                &mut schreibe_temp,
                abbruch,
            ) {
                Ok((pruefung, manifest)) => (pruefung, Some(manifest)),
                Err(e) => {
                    let e = paket.bei_fehler(e);
                    if matches!(e, crate::schnitt::SchnittFehler::Bereinigung { .. }) {
                        lauf.melde_bereinigungsfehler(e.to_string());
                    }
                    return Err(e.to_string());
                }
            }
        }
    };
    lauf.fortschritt_frames(0.95, frames, frames);
    Ok(crate::muster::Gerendert {
        pfad,
        name: dateiname,
        frames,
        dauer_s: frames as f64 / f64::from(BEAT_RATE),
        spitze: finale_spitze,
        bpm,
        endpruefung: Some(pruefung),
        familie: familie_pfad,
    })
}

/// Der Weg mit Familienmanifest: Tempdatei schreiben, prüfen, Manifest daneben, gemeinsam
/// veröffentlichen.
type TempSchreiber<'a> =
    dyn FnMut(&std::path::Path, &mut dyn FnMut() -> bool) -> Result<(), String> + 'a;

fn mit_familie(
    paket: &mut crate::schnitt::ExportDateien,
    pfad: &std::path::Path,
    frames: u64,
    wunsch: Familienwunsch,
    schreibe_temp: &mut TempSchreiber<'_>,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<
    (crate::schnitt::endpruefung::Endpruefung, std::path::PathBuf),
    crate::schnitt::SchnittFehler,
> {
    let fehler = |e: String| crate::schnitt::SchnittFehler::Datei(std::io::Error::other(e));
    let temp = paket.vorbereiten(pfad)?;
    schreibe_temp(&temp, abbruch).map_err(fehler)?;
    let pruefung = paket.pruefe_ziel(
        pfad,
        frames as f64 / f64::from(BEAT_RATE),
        BEAT_RATE,
        2,
        abbruch,
    )?;
    let herkunft = wunsch.kontext.map(|mut k| {
        k.datei = Some(pfad.to_path_buf());
        crate::ressourcen::renderherkunft::Renderherkunft {
            kontext: Some(k),
            ..Default::default()
        }
    });
    let manifest = paket.lege_familie_an(pfad, &pruefung, herkunft)?;
    paket.veroeffentliche(abbruch)?;
    Ok((pruefung, manifest))
}

#[cfg(test)]
mod tests {
    /// Zwei vollständige Render mit ANGEHALTENER Uhr, mit und ohne Familienmanifest.
    /// Der zweite enthält andere Audiodaten; ein überschreibender Fehler wäre sichtbar.
    #[test]
    fn beat_zwei_render_in_derselben_sekunde_behalten_beide_dateien() {
        use crate::audio::Stimme;
        use crate::commands::Seqadresse;
        use crate::server::AppState;

        crate::muster::BEAT_TESTZEIT.with(|z| z.set(Some("20261026-123456")));
        let state = AppState::mit_audio("127.0.0.1:7813", None, None, true).unwrap();
        state
            .seq(Seqadresse::Global)
            .setze_seq_schritt(Stimme::Kick, 0, true);
        let projekt = crate::server::seq_projekt::projekt_aus_spiegel(
            &state,
            Seqadresse::Global,
            "Render",
            "render-vorgabename",
        )
        .unwrap();
        let register = crate::server::ws::exporte::ExportRegister::neu();
        let lauf = register.starte(crate::server::protocol::ExportArt::Muster, 1, 1);
        for familie in [false, true] {
            let ordner = crate::testordner::Testordner::neu(&format!("beat-doppelt-{familie}"));
            let render = |name, ziel, ersatz| {
                let plan = crate::projekt::planung::compile_sequencer_render(
                    &projekt,
                    1,
                    crate::muster::BEAT_RATE,
                )
                .unwrap();
                super::rechne_und_schreibe_in(
                    &ordner,
                    plan,
                    &[],
                    name,
                    ziel,
                    ersatz,
                    familie.then_some(super::Familienwunsch { kontext: None }),
                    &lauf,
                    &mut || false,
                    None,
                )
            };
            let erster = render(None, None, false).unwrap();
            assert_eq!(erster.name, "beat-20261026-123456.wav");
            assert!(erster.spitze > 0.0, "Kontrolle: der Beat enthält Ton");
            let vorher = std::fs::read(&erster.pfad).unwrap();
            let manifest_vorher = erster.familie.as_ref().map(|p| std::fs::read(p).unwrap());
            let zweiter = render(None, Some(-6.0), false).unwrap();
            assert_eq!(zweiter.name, "beat-20261026-123456-2.wav");
            assert_ne!(erster.pfad, zweiter.pfad);
            assert_eq!(std::fs::read(&erster.pfad).unwrap(), vorher);
            assert_ne!(std::fs::read(&zweiter.pfad).unwrap(), vorher);
            assert_eq!(erster.frames, zweiter.frames);
            assert!(erster.endpruefung.is_some() && zweiter.endpruefung.is_some());
            assert_eq!(zweiter.familie.is_some(), familie);
            if let Some(pfad) = &erster.familie {
                assert_eq!(Some(std::fs::read(pfad).unwrap()), manifest_vorher);
            }
            // Ein ausdrücklicher Name wird abgewiesen statt umbenannt.
            let fehler = render(Some("beat-20261026-123456"), None, false).unwrap_err();
            assert!(fehler.contains("existiert bereits"), "{fehler}");
            assert_eq!(std::fs::read(&erster.pfad).unwrap(), vorher);
            assert_eq!(
                std::fs::read_dir(&ordner).unwrap().count(),
                if familie { 4 } else { 2 }
            );
        }
        crate::muster::BEAT_TESTZEIT.with(|z| z.set(None));
    }

    /// Leise hören, laut ausgeben: Der Regler des Studios steht im Projekt und geht in keine Datei. Bei 0, −12 und −30 dB
    /// entsteht Byte für Byte dieselbe. Kontrolle: Eine gewählte Spitze ändert sie.
    #[test]
    fn der_hoerpegel_geht_in_keine_datei() {
        use crate::audio::Stimme;
        use crate::commands::Seqadresse;
        use crate::server::AppState;

        let state = AppState::mit_audio("127.0.0.1:7814", None, None, true).unwrap();
        let seq = state.seq(Seqadresse::Global);
        for schritt in [0, 4, 8, 12] {
            seq.setze_seq_schritt(Stimme::Kick, schritt, true);
            seq.setze_seq_schritt(Stimme::Bass, schritt + 2, true);
        }
        let mut projekt = crate::server::seq_projekt::projekt_aus_spiegel(
            &state,
            Seqadresse::Global,
            "Render",
            "render-hoerpegel",
        )
        .unwrap();
        let register = crate::server::ws::exporte::ExportRegister::neu();
        let lauf = register.starte(crate::server::protocol::ExportArt::Muster, 1, 1);
        let ordner = crate::testordner::Testordner::neu("beat-hoerpegel");
        let mut datei = |db: f64, ziel| {
            projekt.global_sequencer.as_mut().unwrap().state.gain_db = db;
            let plan = crate::projekt::planung::compile_sequencer_render(
                &projekt,
                1,
                crate::muster::BEAT_RATE,
            )
            .unwrap();
            let g = super::rechne_und_schreibe_in(
                &ordner,
                plan,
                &[],
                Some("pegel"),
                ziel,
                true,
                None,
                &lauf,
                &mut || false,
                None,
            )
            .unwrap();
            (std::fs::read(&g.pfad).unwrap(), g.spitze)
        };
        let (offen, spitze) = datei(0.0, None);
        assert!(spitze > 0.1, "der Beat klingt: {spitze}");
        assert!(spitze <= 1.0, "und übersteuert nicht: {spitze}");
        for db in [-12.0, -30.0] {
            assert!(
                datei(db, None).0 == offen,
                "Regler {db} dB ändert die Datei"
            );
        }
        assert!(datei(0.0, Some(-6.0)).0 != offen, "Kontrolle");
    }

    #[test]
    fn framefortschritt_ist_additiv_auf_protokoll_v5() {
        let register = super::super::super::ws::exporte::ExportRegister::neu();
        let mut empfaenger = register.abonnieren();
        let lauf = register.starte(super::super::super::protocol::ExportArt::Muster, 7, 1);
        let _ = empfaenger.try_recv().unwrap();
        lauf.fortschritt(0.2);
        let alt = serde_json::to_value(empfaenger.try_recv().unwrap()).unwrap();
        assert!(alt.get("frames").is_none());
        lauf.fortschritt_frames(0.5, 8192, 48000);
        let neu = serde_json::to_value(empfaenger.try_recv().unwrap()).unwrap();
        assert_eq!(neu["type"], "exportFortschritt");
        assert_eq!(neu["frames"], 8192);
        assert_eq!(neu["framesGesamt"], 48000);
        assert_eq!(neu["sitzung"], 7);
    }
}
