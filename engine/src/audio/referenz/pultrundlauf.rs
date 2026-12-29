use super::sitzung::{Aufbau, Blockplan, Eingriff, Lauf, Sitzung};
use crate::commands::AudioBefehl;
use crate::deck::DeckId;

pub(crate) fn pult_referenz_pcm(
    befehle: Vec<AudioBefehl>,
    faderfahrt: bool,
    block_frames: usize,
) -> (Vec<f32>, Vec<f32>) {
    let frames = 96_000;
    let mut sitzung = Sitzung::neu(Aufbau::mit_bussen(48_000));
    sitzung.befehle_anwenden(befehle);
    let eingriffe = if faderfahrt {
        vec![Eingriff::neu(
            57_600,
            "Deck-D-Faderfahrt",
            vec![AudioBefehl::DeckGainDb(
                DeckId::neu(3).expect("Deck D"),
                -18.0,
            )],
        )]
    } else {
        Vec::new()
    };
    let blockplan = Blockplan::fest(block_frames);
    let aufnahme = sitzung.lauf(Lauf {
        frames,
        aktive_kanaele: 4,
        blockplan: &blockplan,
        eingriffe,
    });
    assert_eq!(aufnahme.geraetepuffer.len(), frames * 6);
    assert_eq!(aufnahme.dateipuffer.len(), frames * 2);
    assert_eq!(
        aufnahme.aufnahme_verworfen, 0,
        "keine verlorenen Aufnahmesamples"
    );
    assert_eq!(aufnahme.nicht_endlich, 0, "endliche echte Callbackausgabe");
    assert!(aufnahme.dateipuffer.iter().all(|sample| sample.is_finite()));
    for (geraet, datei) in aufnahme
        .geraetepuffer
        .as_chunks::<6>()
        .0
        .iter()
        .zip(aufnahme.dateipuffer.as_chunks::<2>().0.iter())
    {
        assert_eq!(
            &geraet[..2],
            datei,
            "der Aufnahmering greift dieselbe Mastersumme ab"
        );
    }
    (aufnahme.geraetepuffer, aufnahme.dateipuffer)
}
