//! Fortlaufender Offline-Master; derselbe Mixer und dieselben Ringe wie am Stück.
use super::*;
use crate::schnitt::SchnittFehler;
use crate::schnitt::stream_pcm::PcmSpool;

pub(crate) fn rendere_stream(
    eingang: &mut PcmSpool,
    abtastrate: u32,
    zustand: &Mastermix,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<PcmSpool, SchnittFehler> {
    let mut aus = eingang.daneben().map_err(SchnittFehler::Datei)?;
    let frames = usize::try_from(eingang.frames()).map_err(|_| SchnittFehler::Leer)?;
    if frames == 0 {
        return Ok(aus);
    }
    let mut mixer = Mixer::neu(abtastrate as f32);
    let (mut renderer, spieler) = ringe();
    mixer.verbinde_schnitt(spieler);
    drop(mixer.befehl(AudioBefehl::MasterAusgang(
        Mastermodus::Transparent,
        1.0,
        Masterqualitaet::Standard,
    )));
    for schritt in &zustand.schritte {
        drop(mixer.befehl(schritt.befehl()));
    }
    let vorlauf = einschwing_frames(abtastrate);
    let leitung = leitung_frames(abtastrate, zustand.modus());
    let eingabe = vorlauf + frames;
    drop(mixer.befehl(AudioBefehl::SchnittFrames(eingabe as u64)));
    drop(mixer.befehl(AudioBefehl::SchnittPlay(true)));
    let ausklingen = if zustand.effekt_aktiv() {
        (crate::schnitt::FAHNE_MAX_S * f64::from(abtastrate)).ceil() as usize
    } else {
        (AUSKLINGEN_OHNE_EFFEKT_S * f64::from(abtastrate)).ceil() as usize
    };
    let ziel = eingabe + leitung + ausklingen;
    let von = vorlauf + leitung;
    let ende = eingabe + leitung;
    let mut block = [0.0f32; BLOCK * 2];
    let mut naechster_block = 0;
    let mut frame = 0;
    let mut letzter = frames as u64;
    let schwelle = crate::audio::dsp::db_zu_linear(crate::schnitt::FAHNE_SCHWELLE_DBFS);
    while frame < ziel {
        if abbruch() {
            return Err(SchnittFehler::Abgebrochen);
        }
        loop {
            let ab = naechster_block * BLOCK_FRAMES;
            if ab >= eingabe {
                break;
            }
            let Ok(mut b) = renderer.leer.pop() else {
                break;
            };
            let len = BLOCK_FRAMES.min(eingabe - ab);
            b.daten[..len * 2].fill(0.0);
            let start = vorlauf.saturating_sub(ab).min(len);
            if start < len {
                eingang
                    .lies(
                        (ab + start - vorlauf) as u64,
                        &mut b.daten[start * 2..len * 2],
                    )
                    .map_err(SchnittFehler::Datei)?;
            }
            b.ab = ab as u64;
            b.len = len;
            b.epoche = 0;
            renderer
                .voll
                .push(b)
                .map_err(|_| SchnittFehler::Datei(std::io::Error::other("Masterring voll")))?;
            naechster_block += 1;
        }
        let n = BLOCK.min(ziel - frame);
        mixer.rendere_mit_bussen_ereignissen(&mut block[..n * 2], 2, None, None, None);
        let weg = von.saturating_sub(frame).min(n);
        if weg < n {
            for i in weg..n {
                if frame + i >= ende
                    && (block[i * 2].abs() >= schwelle || block[i * 2 + 1].abs() >= schwelle)
                {
                    letzter = (frame + i - von + 1) as u64;
                }
            }
            aus.schreibe(&block[weg * 2..n * 2])
                .map_err(SchnittFehler::Datei)?;
        }
        frame += n;
    }
    aus.kuerze(letzter).map_err(SchnittFehler::Datei)?;
    Ok(aus)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn master_stream_bleibt_bitgleich_mit_hall_echo_und_leitung() {
        let ordner = crate::testordner::Testordner::neu("master");
        let pcm: Vec<f32> = (0..24_123)
            .flat_map(|i| {
                let v = (i as f32 * 0.13).sin() * 0.2;
                [v, -v * 0.7]
            })
            .collect();
        for typ in [Effekttyp::Echo, Effekttyp::Hall] {
            let zustand = Mastermix::aus_befehlen([AudioBefehl::EffektSetzen {
                typ,
                send: 0.8,
                zeit_s: 0.125,
                laenge: 0.6,
                daempfung: 0.2,
            }]);
            let referenz = rendere(&pcm, 48_000, &zustand, &mut || false).unwrap();
            let mut eingang = PcmSpool::neu(ordner.pfad()).unwrap();
            for block in pcm.chunks(2 * 997) {
                eingang.schreibe(block).unwrap();
            }
            let mut aus = rendere_stream(&mut eingang, 48_000, &zustand, &mut || false).unwrap();
            let mut gelesen = vec![0.0; aus.frames() as usize * 2];
            aus.lies(0, &mut gelesen).unwrap();
            assert_eq!(referenz.len(), gelesen.len());
            assert!(
                referenz
                    .iter()
                    .zip(&gelesen)
                    .all(|(a, b)| a.to_bits() == b.to_bits())
            );
            // Kontrolle „der Effekt wirkt“: Ohne ihn klingt derselbe Strom anders, und hinter dem
            // Eingang steht eine hörbare Fahne — ein stummer Effekt bestünde den Bitvergleich auch.
            let mut trocken_ein = PcmSpool::neu(ordner.pfad()).unwrap();
            trocken_ein.schreibe(&pcm).unwrap();
            let mut trocken =
                rendere_stream(&mut trocken_ein, 48_000, &Mastermix::default(), &mut || {
                    false
                })
                .unwrap();
            let mut ohne = vec![0.0; trocken.frames() as usize * 2];
            trocken.lies(0, &mut ohne).unwrap();
            let abstand = gelesen
                .iter()
                .zip(&ohne)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(abstand > 0.01, "{typ:?}: Effekt wirkt ({abstand})");
            assert!(
                gelesen.len() > pcm.len() && gelesen[pcm.len()..].iter().any(|v| v.abs() > 0.001),
                "{typ:?}: Fahne hinter dem Eingang"
            );
        }
    }
}
