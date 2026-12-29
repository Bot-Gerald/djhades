//! Übersetzt echte musikalische Schnittzeiten einmal in DSP-Referenztakte.
use super::super::protocol::{SchnittClip, SchnittSpur};
use crate::projekt::{ObjectId, schnittuhr::SchnittUhr};
use crate::schnitt_warp::{WarpAbbildung, WarpKontext, WarpPunkt};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) fn clip(
    c: SchnittClip,
    pfad: PathBuf,
    uhr: &SchnittUhr,
) -> Result<crate::schnitt::Clip, String> {
    if !c.start_takt.is_finite()
        || c.start_takt < 0.0
        || !c.laenge_takte.is_finite()
        || c.laenge_takte <= 0.0
    {
        return Err(
            "Clipanfang und Länge müssen endlich sein; Anfang nichtnegativ, Länge positiv".into(),
        );
    }
    let context = match c.warp_kontext.as_ref() {
        Some(context) => Some(context.clone()),
        None if !c.warp_marker.is_empty() => {
            let first = c.warp_marker.first().ok_or("Warpmarker fehlen")?;
            let last = c.warp_marker.last().ok_or("Warpmarker fehlen")?;
            if first.takt != 0.0
                || first.quelle_s != c.quelle_start_s
                || last.takt != c.laenge_takte
            {
                return Err("Lokale Warpmarker brauchen feste Anker an beiden Clipkanten".into());
            }
            Some(WarpKontext {
                phase_takt: Some(0.0),
                punkte: c
                    .warp_marker
                    .iter()
                    .map(|m| WarpPunkt {
                        quelle_s: m.quelle_s,
                        takt: m.takt,
                    })
                    .collect(),
            })
        }
        None => None,
    };
    let map: Option<Arc<WarpAbbildung>> = context
        .as_ref()
        .map(|k| {
            uhr.lokaler_warp(k, c.start_takt, c.quelle_start_s, c.dehnung)
                .map(Arc::new)
        })
        .transpose()?;
    if let Some(map) = &map {
        let context = context.as_ref().ok_or("Warpkontext fehlt")?;
        context.takt_an_quelle(c.quelle_start_s)?;
        let out_start = map.ausgabezeit(c.quelle_start_s);
        let end = map.quellzeit(out_start + uhr.spanne(c.start_takt, c.laenge_takte)?);
        context.takt_an_quelle(end)?;
        let mut ids = std::collections::HashSet::new();
        let mut previous: Option<(f64, f64)> = None;
        for marker in &c.warp_marker {
            let expected = map.quellzeit(out_start + uhr.spanne(c.start_takt, marker.takt)?);
            if !ObjectId(marker.id.clone()).valid()
                || !ids.insert(&marker.id)
                || !marker.quelle_s.is_finite()
                || !marker.takt.is_finite()
                || marker.takt < 0.0
                || marker.takt > c.laenge_takte
                || (expected - marker.quelle_s).abs() > 1e-8
                || previous.is_some_and(|(t, s)| marker.takt <= t || marker.quelle_s <= s)
            {
                return Err(
                    "Sichtbare Warpmarker widersprechen der tatsächlichen Originalabbildung".into(),
                );
            }
            previous = Some((marker.takt, marker.quelle_s));
        }
    }
    // Die skalare Nutzlast bleibt einschließlich ihrer DSP-Heilung identisch.
    let fade = |start: f64, span: f64| -> Result<f64, String> {
        if !uhr.ist_variabel() {
            return Ok(span);
        }
        let span = if span.is_finite() {
            span.clamp(0.0, c.laenge_takte)
        } else {
            0.0
        };
        uhr.referenzspanne(start, span)
    };
    let out_fade = if c.ausblend_takte.is_finite() {
        c.ausblend_takte.clamp(0.0, c.laenge_takte)
    } else {
        0.0
    };
    Ok(crate::schnitt::Clip {
        pfad,
        start_takt: uhr.referenztakt(c.start_takt)?,
        laenge_takte: uhr.referenzspanne(c.start_takt, c.laenge_takte)?,
        quelle_start_s: crate::projekt::pegel::quellstart_mit_versatz(
            c.quelle_start_s,
            c.versatz_ms,
        ),
        gain: if c.stumm {
            0.0
        } else {
            crate::projekt::pegel::wirksamer_pegel(c.gain, c.polaritaet)
        },
        spur: c.spur,
        einblend_takte: fade(c.start_takt, c.einblend_takte)?,
        ausblend_takte: fade(c.start_takt + c.laenge_takte - out_fade, c.ausblend_takte)?,
        einblend_kurve: c.einblend_kurve,
        ausblend_kurve: c.ausblend_kurve,
        dehnung: c.dehnung,
        lokaler_warp: map,
    })
}

pub(super) fn spuren(spuren: &mut [SchnittSpur], uhr: &SchnittUhr) -> Result<(), String> {
    if !uhr.ist_variabel() {
        return Ok(());
    }
    for spur in spuren {
        if let Some(points) = &mut spur.pegel_bahn {
            for point in points {
                point.takt = uhr.referenztakt(point.takt)?;
            }
        }
        if let Some(hand) = &mut spur.pegel_hand {
            hand.von_takt = uhr.referenztakt(hand.von_takt)?;
            hand.bis_takt = hand
                .bis_takt
                .map(|time| uhr.referenztakt(time))
                .transpose()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{MusicalTime, TempoMap, zeit::TempoPoint};
    #[test]
    fn stummer_clip_bleibt_lang_ohne_stimme_und_bounce_dekodierung() {
        let c: SchnittClip = serde_json::from_value(serde_json::json!({"pfad":"existiert-nicht.wav","startTakt":0,"laengeTakte":1,"gain":0.5,"stumm":true})).unwrap();
        let uhr = SchnittUhr::neu(120.0, None).unwrap();
        let c = clip(c, PathBuf::from("existiert-nicht.wav"), &uhr).unwrap();
        assert_eq!(c.gain, 0.0);
        let auftrag = crate::schnitt::Auftrag {
            tempo: 120.0,
            abtastrate: 48000,
            clips: vec![c],
            spuren: Vec::new(),
            master_db: 0.0,
        };
        let liste = crate::schnitt_spieler::baue(&auftrag).unwrap();
        assert!(liste.clips.is_empty());
        assert_eq!(liste.frames, 96000);
        assert!(matches!(
            crate::schnitt::rendere(&auftrag),
            Err(crate::schnitt::SchnittFehler::AllesStumm)
        ));
    }
    #[test]
    fn drahtclip_fades_und_fahrt_verwenden_die_tatsaechliche_tempouhr() {
        let mut map = TempoMap::constant(120.0);
        map.0.push(TempoPoint {
            at: MusicalTime::ticks(7680),
            bpm: 240.0,
        });
        let uhr = SchnittUhr::neu(120.0, Some(&map)).unwrap();
        let c:SchnittClip=serde_json::from_value(serde_json::json!({"pfad":"q.wav","startTakt":1.5,"laengeTakte":1.0,"einblendTakte":0.75,"ausblendTakte":0.25})).unwrap();
        let got = clip(c, PathBuf::from("q.wav"), &uhr).unwrap();
        assert_eq!(got.start_takt, 1.5);
        assert_eq!(got.laenge_takte, 0.75);
        assert_eq!(got.einblend_takte, 0.625);
        assert_eq!(got.ausblend_takte, 0.125);
        let mut s:Vec<SchnittSpur>=serde_json::from_value(serde_json::json!([{"pegelBahn":[{"takt":1.5,"wert":1.0},{"takt":2.5,"wert":0.0}],"pegelHand":{"wert":0.2,"vonTakt":2.0,"bisTakt":2.5}}])).unwrap();
        spuren(&mut s, &uhr).unwrap();
        assert_eq!(s[0].pegel_bahn.as_ref().unwrap()[1].takt, 2.25);
        assert_eq!(s[0].pegel_hand.as_ref().unwrap().bis_takt, Some(2.25));
    }
}
