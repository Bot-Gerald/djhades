//! Keine Resultatallokation außerhalb einer gehaltenen Cache-/Jobreserve.
use crate::decode::{SamplerBanken, SamplerQuelle, TrackPuffer};
use crate::ressourcen::broker::{Brokerfehler, Erzeugt, Laufzeitbroker};
use crate::ressourcen::{
    Absicht, Bedarf, Jobklasse, Quellschluessel, RessourcenLeihe, Ressourcenart,
    Ressourcenschluessel,
};

const MIB: u64 = 1024 * 1024;
/// Dieselbe einzelne nichtinteraktive Filterklasse; Deck-Livereserve bleibt frei.
fn vorbereitungs_klasse(klasse: Jobklasse) -> Jobklasse {
    if klasse == Jobklasse::HoerbaresVorladen {
        Jobklasse::SichtbareWelle
    } else {
        klasse
    }
}
/// Unter der Einzelgrenze von 192 MiB.
const BANK_SPITZE_MAX: u64 = 20 * MIB;
const BANK_RESIDENT_MAX: u64 = 18 * MIB;

pub async fn banken(
    broker: &Laufzeitbroker,
    klasse: Jobklasse,
) -> Result<RessourcenLeihe<SamplerBanken>, Brokerfehler> {
    let klasse = vorbereitungs_klasse(klasse);
    let mut versuch = 0;
    loop {
        let result = broker
            .anfordern(
                Bedarf {
                    klasse,
                    cpu_einheiten: 1,
                    io_einheiten: 0,
                    bytes_spitze: BANK_SPITZE_MAX,
                    bytes_ergebnis_max: BANK_RESIDENT_MAX,
                    ergebnis: Some(Ressourcenschluessel {
                        quelle: Quellschluessel {
                            algorithmus: "hades-sampler-filter".into(),
                            fingerprint: "0530-97banks-120-240-offline160-v1".into(),
                            decoder_revision: 1,
                        },
                        art: Ressourcenart::SequenzerClip,
                        verfahrens_revision: 1,
                        parameter_digest: 0,
                    }),
                    absicht: None,
                },
                |schein| {
                    let wert = SamplerBanken::bauen(&mut || schein.soll_abbrechen())?;
                    let bytes = wert.payload_bytes() as u64;
                    if bytes > BANK_RESIDENT_MAX {
                        return Err(
                            "Samplerbank überschreitet ihre gehaltene Residentreserve".to_string()
                        );
                    }
                    Ok::<_, String>(Erzeugt::neu(wert, bytes))
                },
            )
            .await;
        match result {
            Err(e) if super::ws::ist_broker_kapazitaet(&e) && versuch < 1200 => {
                versuch += 1;
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            result => return result,
        }
    }
}

/// Vorab gebundene Bytegrenzen desselben Sourcejobs; keine neue Reserve oder Laufzeitrechnung.
pub struct Quellreserve {
    pub original_pcm_max: u64,
    pub decoder_arbeit_max: u64,
}

/// Der Decoder liefert genau den bereits geprüften/bebackenen Originalframebereich.
/// Quelle/Fileanker gehören in den Closurecapture oder anfordern_haltend-Halter.
/// Original-PCM lebt nur im Job; es wird nicht als zusätzlicher Raw-Cachewert veröffentlicht.
/// caller resultKey enthält Quelle/Ausschnitt/Hülle und niedrigste vorbereitete Zielrate.
pub async fn quelle<F>(
    broker: &Laufzeitbroker,
    klasse: Jobklasse,
    schluessel: Ressourcenschluessel,
    absicht: Option<Absicht>,
    zielrate_min: u32,
    reserve: Quellreserve,
    dekodieren: F,
) -> Result<RessourcenLeihe<SamplerQuelle>, Brokerfehler>
where
    F: FnOnce(&crate::ressourcen::Laufschein) -> Result<TrackPuffer, String> + Send + 'static,
{
    let Quellreserve {
        original_pcm_max,
        decoder_arbeit_max,
    } = reserve;
    if zielrate_min == 0
        || original_pcm_max == 0
        || original_pcm_max > crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64
    {
        return Err(Brokerfehler::Arbeit(
            "Samplerquelle hat ungültige Original-/Zielgrenzen".into(),
        ));
    }
    let klasse = vorbereitungs_klasse(klasse);
    let banken = banken(broker, klasse).await?;
    let (resident_max, bau_spitze) = SamplerQuelle::aufnahmegrenzen_max();
    let peak = original_pcm_max
        .checked_add(decoder_arbeit_max)
        .and_then(|decode| {
            original_pcm_max
                .checked_add(bau_spitze)
                .map(|build| decode.max(build))
        })
        .ok_or_else(|| Brokerfehler::Arbeit("Samplerreserve läuft über".into()))?;
    // Nur der Producer nimmt FnOnce heraus. Voradmissionsrejection darf den Decoder
    // nicht verbrauchen; keine doppelte Dekodierung und keine verlorene Dateiankerhaltung.
    let decoder = std::sync::Arc::new(std::sync::Mutex::new(Some(dekodieren)));
    let mut versuch = 0;
    loop {
        let decoder = std::sync::Arc::clone(&decoder);
        let banken = banken.clone();
        let result = broker
            .anfordern(
                Bedarf {
                    klasse,
                    cpu_einheiten: 1,
                    io_einheiten: 1,
                    bytes_spitze: peak,
                    bytes_ergebnis_max: resident_max,
                    ergebnis: Some(schluessel.clone()),
                    absicht: absicht.clone(),
                },
                move |schein| {
                    if schein.soll_abbrechen() {
                        return Err("Samplerquelle ersetzt".to_string());
                    }
                    let decode = decoder
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take()
                        .ok_or("Samplerdecoder wurde mehrfach gestartet")?;
                    let original = decode(schein)?;
                    #[cfg(test)]
                    let _zaehlung =
                        super::ws::clipwandlung_messung::betreten(original.abtastrate());
                    if original.frames() == 0 {
                        return Err("Samplerquelle enthält keine Originalframes".into());
                    }
                    if original.bytes() as u64 > original_pcm_max {
                        return Err("Decoder überschreitet seine vorherige Samplerreserve".into());
                    }
                    let wert = SamplerQuelle::bauen_fuer_rate(
                        &original,
                        zielrate_min,
                        banken,
                        &mut || schein.soll_abbrechen(),
                    )?;
                    let bytes = wert.payload_bytes() as u64;
                    drop(original);
                    if bytes > resident_max {
                        return Err(
                            "Samplerquelle überschreitet ihre gehaltene Residentreserve".into()
                        );
                    }
                    Ok::<_, String>(Erzeugt::neu(wert, bytes))
                },
            )
            .await;
        match result {
            Err(e) if super::ws::ist_broker_kapazitaet(&e) && versuch < 1200 => {
                versuch += 1;
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            result => return result,
        }
    }
}

/// Original/Slice/Worker teilen dieselbe Sourceadressierung bei gleicher vorbereiteter Rate.
/// Verfahrensrevision ersetzt die alten Raw-/Geräteraten-PCM-Einträge, kein falscher typisierter Treffer.
pub fn source_key(
    quelle: Quellschluessel,
    original_digest: u64,
    zielrate_min: u32,
) -> Ressourcenschluessel {
    let mut digest = original_digest;
    for byte in zielrate_min.to_le_bytes() {
        digest ^= u64::from(byte);
        digest = digest.wrapping_mul(0x100_0000_01b3);
    }
    Ressourcenschluessel {
        quelle,
        art: Ressourcenart::SequenzerClip,
        verfahrens_revision: 530,
        parameter_digest: digest,
    }
}

/// Gerätewechsel baut aus dem gehaltenen Original der Source, ohne Decoder/Raw-Doppelkopie.
/// Alte Quelle bleibt während Vorbereitung/Fehler aktiv. Erfolg wird erst atomar übergeben.
pub async fn fuer_rate(
    broker: &Laufzeitbroker,
    original: crate::decode::GeteilterTrack,
    rate: u32,
    absicht: Option<Absicht>,
) -> Result<crate::decode::GeteilterTrack, Brokerfehler> {
    if rate == 0 {
        return Err(Brokerfehler::Arbeit(
            "Sampler-Gerätezielrate muss positiv sein".into(),
        ));
    }
    if original.sampler_passt_fuer_rate(rate) {
        return Ok(original);
    }
    let source = original.sampler_leihe().ok_or_else(|| {
        Brokerfehler::Arbeit("Gerätewechsel braucht eine vorbereitete Originalquelle".into())
    })?;
    let key = source.schluessel().clone();
    // Eine getrennte Rebuildrevision plus alter Sourcekey und neueRate verhindert
    // Ausschnitt-/Hüllen- oder typisierte Kollisionen.
    let mut key_neu = source_key(key.quelle, key.parameter_digest, rate);
    key_neu.verfahrens_revision = 531;
    let klasse = vorbereitungs_klasse(Jobklasse::HoerbaresVorladen);
    let banken = banken(broker, klasse).await?;
    let (resident_max, bau_spitze) = SamplerQuelle::aufnahmegrenzen_max();
    let mut versuch = 0;
    loop {
        let original = std::sync::Arc::clone(&original);
        let banken = banken.clone();
        let result = broker
            .anfordern(
                Bedarf {
                    klasse,
                    cpu_einheiten: 1,
                    io_einheiten: 0,
                    bytes_spitze: bau_spitze,
                    bytes_ergebnis_max: resident_max,
                    ergebnis: Some(key_neu.clone()),
                    absicht: absicht.clone(),
                },
                move |schein| {
                    #[cfg(test)]
                    let _zaehlung =
                        super::ws::clipwandlung_messung::betreten(original.abtastrate());
                    let wert =
                        SamplerQuelle::bauen_fuer_rate(&original, rate, banken, &mut || {
                            schein.soll_abbrechen()
                        })?;
                    let bytes = wert.payload_bytes() as u64;
                    if bytes > resident_max {
                        return Err(
                            "Sampler-Neuaufbau überschreitet seine vorherige Reserve".to_string()
                        );
                    }
                    Ok::<_, String>(Erzeugt::neu(wert, bytes))
                },
            )
            .await;
        match result {
            Err(e) if super::ws::ist_broker_kapazitaet(&e) && versuch < 1200 => {
                versuch += 1;
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            Ok(lease) => return Ok(TrackPuffer::aus_sampler_leihe(lease)),
            Err(e) => return Err(e),
        }
    }
}

/// Wartender Verbraucher beendet sich bei seiner privaten Absicht; ein geteilter Producer
/// fragt ausschließlich den wirklichen Brokerschein, nicht das erste Verbraucherticket.
/// Die Future faellt innerhalb der 25-ms-Pruefperiode plus Executor-Scheduling;
/// ihre echte Anfragewache meldet nur diesen Abonnenten ab. Kein RT-Pfad.
pub(super) async fn warte_mit_abbruch<T>(
    future: impl std::future::Future<Output = Result<T, String>>,
    abbruch: &(dyn Fn() -> bool + Send + Sync),
    meldung: &str,
) -> Result<T, String> {
    if abbruch() {
        return Err(meldung.into());
    }
    tokio::pin!(future);
    loop {
        tokio::select! {
            result=&mut future=>{
                if abbruch(){return Err(meldung.into());}
                return result;
            },
            _=tokio::time::sleep(std::time::Duration::from_millis(25))=>{
                if abbruch(){return Err(meldung.into());}
            }
        }
    }
}

/// Voll unterstützter Legacy-Dateifall: vor Mixer-/Renderannahme als echte Source
/// anfordern, mit demselben gehaltenen Decoder wie beim Originalladen.
pub async fn dateipfad(
    state: &std::sync::Arc<crate::server::AppState>,
    pfad: std::path::PathBuf,
    rate: u32,
    export_id: u64,
    index: usize,
    abbruch: std::sync::Arc<dyn Fn() -> bool + Send + Sync>,
) -> Result<crate::decode::GeteilterTrack, String> {
    if abbruch() {
        return Err("Musterexport abgebrochen".into());
    }
    let pfad = super::ws::pfad_erlaubt(&pfad, state)?;
    let probe_abbruch = std::sync::Arc::clone(&abbruch);
    let quelle = warte_mit_abbruch(
        async {
            super::deck_stream::quelle_gehalten_anfordern(
                state,
                pfad,
                Jobklasse::Export,
                Some(Absicht {
                    bereich: format!("beat-export:{export_id}:source:{index}"),
                    generation: 1,
                }),
                move || probe_abbruch(),
            )
            .await
            .map(|(quelle, anker)| quelle.mit_anker(anker))
            .map_err(|e| e.to_string())
        },
        &*abbruch,
        "Musterexport abgebrochen",
    )
    .await?;
    if quelle.info().abtastrate == 0 || quelle.info().kanaele == 0 {
        return Err("Legacy-Samplequelle hat ungültige Rate oder Kanalzahl".into());
    }
    let pcm_bytes = quelle
        .info()
        .frames
        .unwrap_or(0)
        .saturating_mul(u64::from(quelle.info().kanaele))
        .saturating_mul(4);
    if pcm_bytes > crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64 {
        return Err("Legacy-Samplequelle überschreitet12MiB; kürzeren Ausschnitt wählen".into());
    }
    let key = source_key(quelle.schluessel().clone(), 0, rate);
    let fassung = quelle.fassung().clone();
    let kanonisch = quelle.pfad().to_path_buf();
    let leseanker = quelle
        .anker()
        .cloned()
        .ok_or("Legacy-Samplequelle hat keinen gehaltenen Dateigriff")?;
    let original_max = crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64;
    let request = self::quelle(
        state.ressourcen(),
        Jobklasse::Export,
        key,
        Some(Absicht {
            bereich: format!("beat-export:{export_id}:pcm:{index}"),
            generation: 1,
        }),
        rate,
        Quellreserve {
            original_pcm_max: original_max,
            decoder_arbeit_max: 64 * 1024 * 1024 - original_max,
        },
        move |schein| {
            if schein.soll_abbrechen() {
                return Err("Legacy-Sampleproducer abgebrochen".to_string());
            }
            let griff = crate::ressourcen::quellanker::GriffQuelle::neu(
                std::sync::Arc::clone(&leseanker),
                fassung.laenge,
            );
            let pcm = crate::decode::lade_begrenzt_aus(
                &kanonisch,
                Box::new(griff),
                crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX,
            )
            .map_err(|e| e.to_string())?;
            if leseanker.fassung().map_err(|e| e.to_string())? != fassung {
                return Err("Legacy-Sampledatei wurde während des Ladens geändert".into());
            }
            Ok(pcm)
        },
    );
    let source = warte_mit_abbruch(
        async { request.await.map_err(|e| e.to_string()) },
        &*abbruch,
        "Musterexport abgebrochen",
    )
    .await?;
    if abbruch() {
        return Err("Musterexport abgebrochen".into());
    }
    Ok(TrackPuffer::aus_sampler_leihe(source))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{GeteilterTrack, SEQUENZER_CLIP_PCM_BYTES_MAX};
    use crate::ressourcen::CacheAblehnung;
    use std::sync::Arc;

    fn key(index: usize, rate: u32) -> Ressourcenschluessel {
        source_key(
            Quellschluessel {
                algorithmus: "sampler-owned-test".into(),
                fingerprint: format!("source-{index}"),
                decoder_revision: 1,
            },
            0,
            rate,
        )
    }
    async fn source(
        broker: &Laufzeitbroker,
        index: usize,
        frames: usize,
        fs: u32,
        ft: u32,
    ) -> RessourcenLeihe<SamplerQuelle> {
        quelle(
            broker,
            Jobklasse::HoerbaresVorladen,
            key(index, ft),
            None,
            ft,
            Quellreserve {
                original_pcm_max: (frames * 8) as u64,
                decoder_arbeit_max: 0,
            },
            move |_| {
                let mut pcm = vec![0f32; frames * 2];
                for pair in pcm.as_chunks_mut::<2>().0.iter_mut() {
                    pair[0] = 0.3;
                    pair[1] = -0.1;
                }
                Ok(TrackPuffer::aus_samples(
                    pcm.into_boxed_slice(),
                    2,
                    fs,
                    frames,
                ))
            },
        )
        .await
        .expect("realer Sourceproducer muss angenommen werden")
    }
    async fn cleanup(broker: &Laufzeitbroker) {
        // Der Sourcecache hält die Bankleihe, darum mehrere Kehrschritte. Und der Arbeiter gibt seine Leihe erst nach seiner
        // Antwort zurück; auf einem vollen Rechner dauert das.
        for _ in 0..400 {
            broker.haushalt().cache().unbenutzte_entfernen();
            if broker.cachebilanz().bytes == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(broker.cachebilanz().bytes, 0);
        assert_eq!(broker.haushalt().bilanz().bytes_resident, 0);
        assert_eq!(broker.haushalt().bilanz().bytes_belegt, 0);
    }

    #[tokio::test]
    async fn echter_trackarc_haelt_source_und_bank_bis_muellringdrop() {
        let broker = Laufzeitbroker::speicherschonend();
        let lease = source(&broker, 1, 4096, 48_000, 48_000).await;
        let held = lease.bytes();
        let track = TrackPuffer::aus_sampler_leihe(lease.clone());
        let wieder = TrackPuffer::aus_sampler_leihe(lease.clone());
        assert!(Arc::ptr_eq(&track, &wieder));
        let weak = Arc::downgrade(&track);
        drop(lease);
        drop(wieder);
        assert_eq!(broker.haushalt().cache().unbenutzte_entfernen(), 0);
        assert_eq!(broker.cachebilanz().gepinnt, 2);
        assert!(broker.cachebilanz().bytes >= held);
        let mut reader = crate::decode::SamplerLeser::default();
        crate::haufenzaehler::nullen();
        let value = track.sampler_mono(99.0, 1.0, &mut reader).unwrap();
        assert_eq!(
            (
                crate::haufenzaehler::rufe(),
                crate::haufenzaehler::freigegeben()
            ),
            (0, 0)
        );
        assert_eq!(value.to_bits(), ((0.3f32 - 0.1f32) * 0.5).to_bits());
        drop(track);
        assert!(weak.upgrade().is_none());
        drop(weak);
        cleanup(&broker).await;
    }

    #[tokio::test]
    async fn stereo_worker_haelt_echte_basis_nach_dem_spiegelrueckzug() {
        let broker = Laufzeitbroker::speicherschonend();
        let lease = source(&broker, 2, 4096, 48_000, 96_000).await;
        let track = TrackPuffer::aus_sampler_leihe(lease);
        let (bound, peak) = track.sampler_stereo_arbeitsgrenzen(48_000).unwrap();
        assert!(peak >= bound);
        broker
            .ausfuehren(
                Bedarf {
                    klasse: Jobklasse::Export,
                    cpu_einheiten: 1,
                    io_einheiten: 0,
                    bytes_spitze: peak,
                    bytes_ergebnis_max: 0,
                    ergebnis: None,
                    absicht: None,
                },
                move |_| {
                    let worker = track.sampler_stereo_fuer_rate(48_000, &mut || false)?;
                    assert!(worker.sampler_worker_bytes() as u64 <= bound);
                    drop(track);
                    let mut reader = crate::decode::SamplerLeser::default();
                    assert_eq!(
                        worker.sampler_frame(1.0, 1.0, &mut reader).unwrap(),
                        (0.3, -0.1)
                    );
                    assert!(worker.sampler_stereo_fuer_rate(0, &mut || false).is_err());
                    assert!(worker.sampler_stereo_fuer_rate(1, &mut || true).is_err());
                    // Zusätzlicher worker endet innerhalb der gehaltenen Jobreserve.
                    drop(worker);
                    Ok::<_, String>(())
                },
            )
            .await
            .unwrap();
        cleanup(&broker).await;
    }

    #[tokio::test]
    async fn voller_gepinnter_cache_weist_vor_publikation_ehrlich_ab() {
        let broker = Laufzeitbroker::speicherschonend();
        let first = source(&broker, 3, 4096, 48_000, 48_000).await;
        let track = TrackPuffer::aus_sampler_leihe(first.clone());
        drop(first);
        let rest = broker.cachebilanz().bytes_max - broker.cachebilanz().bytes;
        let mut filler = Vec::new();
        let mut offen = rest;
        let mut nummer = 999;
        while offen > 0 {
            let bytes = offen.min(128 * 1024 * 1024);
            filler.push(
                broker
                    .anfordern(
                        Bedarf {
                            klasse: Jobklasse::HoerbaresVorladen,
                            cpu_einheiten: 1,
                            io_einheiten: 0,
                            bytes_spitze: bytes,
                            bytes_ergebnis_max: bytes,
                            ergebnis: Some(key(nummer, 48_000)),
                            absicht: None,
                        },
                        move |_| Ok::<_, String>(Erzeugt::neu(vec![0u8; bytes as usize], bytes)),
                    )
                    .await
                    .expect("Testfüllung unter192MiB muss echt alloziert und gepinnt werden"),
            );
            offen -= bytes;
            nummer += 1;
        }
        let before = broker.cachebilanz();
        let denied = quelle(
            &broker,
            Jobklasse::HoerbaresVorladen,
            key(4, 48_000),
            None,
            48_000,
            Quellreserve {
                original_pcm_max: 4096 * 8,
                decoder_arbeit_max: 0,
            },
            move |_| {
                Ok(TrackPuffer::aus_samples(
                    vec![0.0; 8192].into_boxed_slice(),
                    2,
                    48_000,
                    4096,
                ))
            },
        )
        .await;
        assert!(matches!(
            denied,
            Err(Brokerfehler::Cache(CacheAblehnung::VollGepinnt))
        ));
        assert_eq!(broker.cachebilanz(), before);
        drop(filler);
        drop(track);
        cleanup(&broker).await;
    }

    /// Schwerer Heap-/Brokerfall: einzeln und im Release ausführen.
    #[tokio::test]
    #[ignore = "acht tatsächlich maximale Quellen: separates abgestimmtes Release-Heapfenster"]
    async fn acht_maximale_originalquellen_bleiben_unter_echten_unveraenderten_grenzen() {
        let broker = Laufzeitbroker::speicherschonend();
        let frames = SEQUENZER_CLIP_PCM_BYTES_MAX / 8;
        let mut tracks: Vec<GeteilterTrack> = Vec::with_capacity(8);
        let mut source_bytes = 0u64;
        for i in 0..8 {
            let lease = source(&broker, 100 + i, frames, u32::MAX, 1).await;
            assert_eq!(lease.stufen_anzahl(), 37);
            source_bytes += lease.bytes();
            tracks.push(TrackPuffer::aus_sampler_leihe(lease));
        }
        let c = broker.cachebilanz();
        assert_eq!(c.eintraege, 9);
        assert_eq!(c.gepinnt, 9);
        assert!(c.bytes <= 256 * 1024 * 1024);
        assert!(c.bytes > source_bytes);
        let h = broker.haushalt().bilanz();
        assert_eq!(h.bytes_resident, c.bytes);
        assert_eq!(h.bytes_belegt.checked_sub(h.bytes_resident), Some(0));
        println!(
            "owned_broker_eight source_bytes={source_bytes} total_resident={} original_bytes_each={} source_size={} track_size={} bank_size={}",
            c.bytes,
            SEQUENZER_CLIP_PCM_BYTES_MAX,
            size_of::<SamplerQuelle>(),
            size_of::<TrackPuffer>(),
            size_of::<SamplerBanken>()
        );
        drop(tracks);
        cleanup(&broker).await;
    }

    fn eigene_float_wav(pfad: &std::path::Path, frames: usize, rate: u32) {
        let daten = (frames * 8) as u32;
        let mut b = Vec::with_capacity(44 + daten as usize);
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + daten).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&3u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 8).to_le_bytes());
        b.extend_from_slice(&8u16.to_le_bytes());
        b.extend_from_slice(&32u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&daten.to_le_bytes());
        for n in 0..frames {
            let x = if n % 31 == 0 { -0.25f32 } else { 0.25 };
            b.extend_from_slice(&x.to_le_bytes());
            b.extend_from_slice(&(-0.125f32).to_le_bytes());
        }
        std::fs::write(pfad, b).unwrap();
    }

    /// Echter Dateifall ohne Spiegel: Decoder/Quelle/Bank werden vor dem budgetierten
    /// Beatworker admittiert.
    #[tokio::test]
    async fn legacy_dateipfad_ohne_spiegel_dekodiert_im_broker_und_rendert_den_echten_beat() {
        let ordner = crate::testordner::Testordner::neu("sampler-owned-legacy");
        let pfad = ordner.join("eigen.wav");
        eigene_float_wav(&pfad, 4096, 44_100);
        let (handle, _ring) = crate::audio::AudioHandle::fuer_test(64);
        let state =
            crate::server::AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        state.erlaube_wurzel(ordner.to_path_buf());
        assert!(
            state
                .seq(crate::commands::Seqadresse::Global)
                .seq_clip_tracks()
                .iter()
                .all(Option::is_none)
        );
        let track = dateipfad(
            &state,
            pfad.clone(),
            crate::muster::BEAT_RATE,
            7001,
            0,
            Arc::new(|| false),
        )
        .await
        .expect("der Legacydateifall muss weiterhin erfolgreich sein");
        assert!(track.ist_sampler());
        assert!(track.sampler_passt_fuer_rate(crate::muster::BEAT_RATE));
        assert_eq!(
            (track.frames(), track.kanaele(), track.abtastrate()),
            (4096, 2, 44_100)
        );
        assert!(track.sampler_leihe().unwrap().bank_bytes() > 0);
        let mut reader = crate::decode::SamplerLeser::default();
        for n in 0..4096 {
            let (l, r) = track.frame(n);
            let expect = if n % 31 == 0 { -0.25f32 } else { 0.25 };
            assert_eq!(l.to_bits(), expect.to_bits());
            assert_eq!(r.to_bits(), (-0.125f32).to_bits());
            assert_eq!(
                track
                    .sampler_mono(n as f64, 1.0, &mut reader)
                    .unwrap()
                    .to_bits(),
                ((expect - 0.125f32) * 0.5).to_bits()
            );
        }
        let wieder = dateipfad(
            &state,
            pfad.clone(),
            crate::muster::BEAT_RATE,
            7002,
            0,
            Arc::new(|| false),
        )
        .await
        .unwrap();
        assert!(Arc::ptr_eq(&track, &wieder));
        drop(wieder);
        let seq = state.seq(crate::commands::Seqadresse::Global);
        seq.setze_seq_schritt(crate::audio::Stimme::Kick, 0, true);
        let mut auftrag = crate::muster::auftrag_aus(&state, 1).unwrap();
        assert!(auftrag.clip_puffer[0].is_none());
        auftrag.clips[0] = Some(pfad);
        auftrag.clip_puffer[0] = Some(track);
        let mut null = crate::muster::auftrag_aus(&state, 1).unwrap();
        null.muster = [[false; crate::audio::SCHRITTE]; crate::audio::MAX_STIMMEN];
        let (null_pcm, _) = crate::muster::rechne(&null).unwrap();
        assert!(null_pcm.iter().all(|x| *x == 0.0));
        let peak = crate::muster::render_bytes_spitze(&auftrag);
        let (pcm, spitze) = state
            .ressourcen()
            .ausfuehren(
                Bedarf {
                    klasse: Jobklasse::Export,
                    cpu_einheiten: 1,
                    io_einheiten: 0,
                    bytes_spitze: peak,
                    bytes_ergebnis_max: 0,
                    ergebnis: None,
                    absicht: None,
                },
                move |_| crate::muster::rechne(&auftrag),
            )
            .await
            .unwrap();
        assert!(spitze > 0.01, "reineNull-Mutante muss fallen");
        assert!(pcm.iter().any(|x| x.abs() > 0.01));
        // Die Quelle steht links fast immer im Plus und rechts immer im Minus. Einkanalig
        // gerechnet hätten beide Seiten dasselbe Vorzeichen.
        assert!(
            pcm.as_chunks::<2>()
                .0
                .iter()
                .any(|p| p[0] > 0.01 && p[1] < -0.005),
            "ein Stereo-Sample bleibt im Beatworker stereo"
        );
        let h = state.ressourcen().haushalt().bilanz();
        assert!(
            h.bytes_resident > 0,
            "echte Sample- und Bankcachewerte bleiben belegt"
        );
        assert_eq!(h.bytes_belegt.checked_sub(h.bytes_resident), Some(0));
    }

    #[tokio::test]
    async fn legacy_dateipfad_abbruch_und_fehlende_datei_publizieren_keine_samplerquelle() {
        let ordner = crate::testordner::Testordner::neu("sampler-owned-legacy-error");
        let pfad = ordner.join("fehlt.wav");
        let state = crate::server::AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        state.erlaube_wurzel(ordner.to_path_buf());
        let before = state.ressourcen().cachebilanz();
        let cancelled = dateipfad(&state, pfad.clone(), 48_000, 8001, 0, Arc::new(|| true))
            .await
            .unwrap_err();
        assert!(cancelled.contains("abgebrochen"));
        assert_eq!(state.ressourcen().cachebilanz(), before);
        assert!(
            dateipfad(&state, pfad, 48_000, 8002, 0, Arc::new(|| false))
                .await
                .is_err()
        );
        assert_eq!(state.ressourcen().cachebilanz(), before);
        assert_eq!(state.ressourcen().haushalt().bilanz().bytes_belegt, 0);
    }

    #[tokio::test]
    async fn geraetequelle_wird_vor_annahme_neu_vorbereitet_oder_ehrlich_abgewiesen() {
        let broker = Laufzeitbroker::speicherschonend();
        let loan = source(&broker, 501, 4096, 48_000, 96_000).await;
        let original = TrackPuffer::aus_sampler_leihe(loan);
        assert!(!original.sampler_passt_fuer_rate(48_000));
        let oldbits: (u32, u32) = (
            original.frame(37).0.to_bits(),
            original.frame(37).1.to_bits(),
        );
        let neu = fuer_rate(&broker, Arc::clone(&original), 48_000, None)
            .await
            .unwrap();
        assert!(neu.sampler_passt_fuer_rate(48_000));
        assert!(!Arc::ptr_eq(&neu, &original));
        assert_eq!(
            (neu.frames(), neu.kanaele(), neu.abtastrate()),
            (original.frames(), original.kanaele(), original.abtastrate())
        );
        assert_eq!(
            (neu.frame(37).0.to_bits(), neu.frame(37).1.to_bits()),
            oldbits
        );
        let same = fuer_rate(&broker, Arc::clone(&neu), 96_000, None)
            .await
            .unwrap();
        assert!(Arc::ptr_eq(&same, &neu));
        drop(same);
        let denied = fuer_rate(&broker, Arc::clone(&original), 0, None).await;
        assert!(denied.is_err());
        assert_eq!(
            (
                original.frame(37).0.to_bits(),
                original.frame(37).1.to_bits()
            ),
            oldbits
        );
        let raw = Arc::new(TrackPuffer::aus_samples(
            vec![0.4f32; 64].into_boxed_slice(),
            2,
            48_000,
            32,
        ));
        assert!(fuer_rate(&broker, raw, 48_000, None).await.is_err());
        drop(neu);
        drop(original);
        cleanup(&broker).await;
    }

    mod verbraucherabbruch {
        use super::*;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        struct Freigabe(Arc<AtomicBool>);
        impl Drop for Freigabe {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        struct Halterfall(Arc<AtomicBool>);
        impl Drop for Halterfall {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        async fn warte_bis(pruefung: impl Fn() -> bool) {
            tokio::time::timeout(Duration::from_secs(3), async {
                while !pruefung() {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .expect("wirklicher Brokerhaltepunkt muss erreicht werden");
        }
        fn kleinbedarf(n: usize) -> Bedarf {
            Bedarf {
                klasse: Jobklasse::SichtbareWelle,
                cpu_einheiten: 1,
                io_einheiten: 0,
                bytes_spitze: 64,
                bytes_ergebnis_max: 16,
                ergebnis: Some(key(n, 48_000)),
                absicht: None,
            }
        }

        #[tokio::test]
        async fn schon_abgebrochener_verbraucher_pollt_keinen_bank_oder_sourcejob() {
            let broker = Laufzeitbroker::speicherschonend();
            let decoder = Arc::new(AtomicBool::new(false));
            let hat_dekodiert = Arc::clone(&decoder);
            let request = quelle(
                &broker,
                Jobklasse::HoerbaresVorladen,
                key(9101, 48_000),
                None,
                48_000,
                Quellreserve {
                    original_pcm_max: 8192,
                    decoder_arbeit_max: 0,
                },
                move |_| {
                    hat_dekodiert.store(true, Ordering::Release);
                    Ok(TrackPuffer::aus_samples(
                        vec![0.0; 2048].into_boxed_slice(),
                        2,
                        48_000,
                        1024,
                    ))
                },
            );
            let before = broker.bilanz();
            let result = warte_mit_abbruch(
                async { request.await.map_err(|e| e.to_string()) },
                &|| true,
                "Instrument ersetzt",
            )
            .await;
            assert!(matches!(result,Err(ref e) if e=="Instrument ersetzt"));
            assert!(!decoder.load(Ordering::Acquire));
            assert_eq!(broker.bilanz(), before);
            assert_eq!(broker.cachebilanz().bytes, 0);
        }

        #[tokio::test]
        async fn fertige_antwort_darf_nach_privatem_abbruch_nicht_erfolgreich_werden() {
            let abbruch = AtomicBool::new(false);
            let result = warte_mit_abbruch(
                async {
                    abbruch.store(true, Ordering::Release);
                    Ok::<_, String>(73u32)
                },
                &|| abbruch.load(Ordering::Acquire),
                "Instrument ersetzt",
            )
            .await;
            assert!(matches!(result,Err(ref e) if e=="Instrument ersetzt"));
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn privater_warter_geht_geteilter_producer_haelt_bank_source_und_datei_bis_ende() {
            let broker = Laufzeitbroker::speicherschonend();
            let bank = banken(&broker, Jobklasse::HoerbaresVorladen).await.unwrap();
            let sample = source(&broker, 9102, 1024, 48_000, 48_000).await;
            let ordner = crate::testordner::Testordner::neu("sampler-consumer-cancel-held");
            let pfad = ordner.join("eigen.wav");
            eigene_float_wav(&pfad, 1024, 48_000);
            let datei = broker
                .quelle_halten(&pfad, Jobklasse::HoerbaresVorladen)
                .await
                .unwrap();
            let anker = Arc::downgrade(datei.anker());
            let gefallen = Arc::new(AtomicBool::new(false));
            let begonnen = Arc::new(AtomicBool::new(false));
            let frei = Arc::new(AtomicBool::new(false));
            let _freigabe = Freigabe(Arc::clone(&frei));
            let abbruch = Arc::new(AtomicBool::new(false));
            let erster = {
                let broker = broker.clone();
                let begonnen = Arc::clone(&begonnen);
                let frei = Arc::clone(&frei);
                let abbruch = Arc::clone(&abbruch);
                let gefallen = Arc::clone(&gefallen);
                tokio::spawn(async move {
                    warte_mit_abbruch(async {
                    broker.anfordern_haltend((bank,sample,datei,Halterfall(gefallen)),kleinbedarf(9103),move |schein|{
                        begonnen.store(true,Ordering::Release);
                        while !frei.load(Ordering::Acquire) {std::thread::sleep(Duration::from_millis(1));}
                        assert!(!schein.soll_abbrechen(),"nur erster privater Verbraucher ging; zweiter braucht denselben Producer");
                        Ok::<_,String>(Erzeugt::neu(vec![17u8;16],16))
                    }).await.map_err(|e|e.to_string())
                },&||abbruch.load(Ordering::Acquire),"Instrument ersetzt").await
                })
            };
            warte_bis(|| begonnen.load(Ordering::Acquire)).await;
            let zweiter =
                {
                    let broker = broker.clone();
                    tokio::spawn(async move {
                        broker.anfordern::<Vec<u8>,_,String>(kleinbedarf(9103),move |_|{
                panic!("geteilte Source-/Bank-Haltung darf keinen zweiten Producer starten")
            }).await
                    })
                };
            // Direkte await-Form als Kontrolle: Sie verzögert.
            let mut alt = {
                let broker = broker.clone();
                tokio::spawn(async move {
                    broker
                        .anfordern::<Vec<u8>, _, String>(kleinbedarf(9103), move |_| {
                            panic!("auch ALT ist nur ein weiterer Verbraucher desselben Producers")
                        })
                        .await
                })
            };
            warte_bis(|| broker.bilanz().offene_anfragen == 3).await;
            abbruch.store(true, Ordering::Release);
            let first = tokio::time::timeout(Duration::from_millis(250), erster)
                .await
                .expect(
                    "25ms-Pruefperiode plus Scheduler; Consumer darf nicht bis Producerende warten",
                )
                .unwrap();
            assert!(matches!(first,Err(ref e) if e=="Instrument ersetzt"));
            assert!(
                tokio::time::timeout(Duration::from_millis(80), &mut alt)
                    .await
                    .is_err(),
                "ALT muss trotz derselben privaten Abbruchabsicht weiter warten"
            );
            assert!(!gefallen.load(Ordering::Acquire));
            assert!(anker.upgrade().is_some());
            assert!(
                broker.cachebilanz().gepinnt >= 2,
                "echte Source und Bank bleiben unter der Workerhaltung gepinnt"
            );
            assert_eq!(broker.haushalt().bilanz().laufend, 1);
            frei.store(true, Ordering::Release);
            let second = tokio::time::timeout(Duration::from_secs(3), zweiter)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let old = tokio::time::timeout(Duration::from_secs(3), alt)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(&**second, &[17u8; 16]);
            assert_eq!(&**old, &[17u8; 16]);
            assert!(gefallen.load(Ordering::Acquire));
            drop(second);
            drop(old);
            warte_bis(|| broker.haushalt().bilanz().offen == 0).await;
            cleanup(&broker).await;
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn echte_bank_und_source_kapazitaetsretry_lassen_privaten_verbraucher_zeitnah_frei() {
            for source_stage in [false, true] {
                let mut grenzen = crate::ressourcen::Grenzen::speicherschonend();
                grenzen.klassen.sichtbare_welle.offen = 1;
                grenzen.klassen.sichtbare_welle.laufend = 1;
                let broker = Laufzeitbroker::neu(grenzen).unwrap();
                let bank = if source_stage {
                    Some(banken(&broker, Jobklasse::HoerbaresVorladen).await.unwrap())
                } else {
                    None
                };
                let begonnen = Arc::new(AtomicBool::new(false));
                let frei = Arc::new(AtomicBool::new(false));
                let _freigabe = Freigabe(Arc::clone(&frei));
                let blocker = {
                    let broker = broker.clone();
                    let begonnen = Arc::clone(&begonnen);
                    let frei = Arc::clone(&frei);
                    tokio::spawn(async move {
                        broker
                            .ausfuehren(
                                Bedarf {
                                    klasse: Jobklasse::SichtbareWelle,
                                    cpu_einheiten: 1,
                                    io_einheiten: 0,
                                    bytes_spitze: 64,
                                    bytes_ergebnis_max: 0,
                                    ergebnis: None,
                                    absicht: None,
                                },
                                move |_| {
                                    begonnen.store(true, Ordering::Release);
                                    while !frei.load(Ordering::Acquire) {
                                        std::thread::sleep(Duration::from_millis(1));
                                    }
                                    Ok::<_, String>(())
                                },
                            )
                            .await
                    })
                };
                warte_bis(|| begonnen.load(Ordering::Acquire)).await;
                let worker_before = broker.bilanz().worker_gestartet;
                let abbruch = Arc::new(AtomicBool::new(false));
                let gepollt = Arc::new(AtomicBool::new(false));
                let decoder = Arc::new(AtomicBool::new(false));
                let warter = {
                    let broker = broker.clone();
                    let abbruch = Arc::clone(&abbruch);
                    let gepollt = Arc::clone(&gepollt);
                    let decoder = Arc::clone(&decoder);
                    tokio::spawn(async move {
                        warte_mit_abbruch(
                            async {
                                gepollt.store(true, Ordering::Release);
                                if source_stage {
                                    quelle(
                                        &broker,
                                        Jobklasse::HoerbaresVorladen,
                                        key(9104, 48_000),
                                        None,
                                        48_000,
                                        Quellreserve {
                                            original_pcm_max: 8192,
                                            decoder_arbeit_max: 0,
                                        },
                                        move |_| {
                                            decoder.store(true, Ordering::Release);
                                            Ok(TrackPuffer::aus_samples(
                                                vec![0.0; 2048].into_boxed_slice(),
                                                2,
                                                48_000,
                                                1024,
                                            ))
                                        },
                                    )
                                    .await
                                    .map(|_| ())
                                    .map_err(|e| e.to_string())
                                } else {
                                    banken(&broker, Jobklasse::HoerbaresVorladen)
                                        .await
                                        .map(|_| ())
                                        .map_err(|e| e.to_string())
                                }
                            },
                            &|| abbruch.load(Ordering::Acquire),
                            "Instrument ersetzt",
                        )
                        .await
                    })
                };
                warte_bis(|| gepollt.load(Ordering::Acquire)).await;
                tokio::time::sleep(Duration::from_millis(60)).await;
                assert!(
                    !warter.is_finished(),
                    "echte volle Klassenquote muss den bestehenden Retrypfad halten"
                );
                abbruch.store(true, Ordering::Release);
                let result = tokio::time::timeout(Duration::from_millis(250), warter)
                    .await
                    .unwrap()
                    .unwrap();
                assert!(matches!(result,Err(ref e) if e=="Instrument ersetzt"));
                assert!(!decoder.load(Ordering::Acquire));
                assert_eq!(broker.bilanz().worker_gestartet, worker_before);
                assert_eq!(
                    broker.haushalt().bilanz().laufend,
                    1,
                    "privater Abbruch darf den unabhängigen Quotenhalter nicht beenden"
                );
                frei.store(true, Ordering::Release);
                blocker.await.unwrap().unwrap();
                drop(bank);
                warte_bis(|| broker.haushalt().bilanz().offen == 0).await;
                cleanup(&broker).await;
            }
        }
    }
}
