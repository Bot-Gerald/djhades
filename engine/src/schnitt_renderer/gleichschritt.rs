//! Der Produktionspfad des Abspielkopfs im Gleichschritt — nur im Testbau.
//!
//! Was der Callback im Betrieb hört, entsteht in zwei Händen: Der Renderer-Thread (`hades-schnitt`) übernimmt einen Plan
//! aus dem [`Postfach`] ([`uebernehme`]) und füllt Blöcke zu 2 048 Frames in den Voll-Ring ([`fuelle_mit`]); der Spieler
//! im Callback ([`crate::audio::schnitt::Schnittspieler::naechstes`]) liest sie Frame für Frame, rampt an Start, Stopp
//! und Sprung mit seiner Hülle und legt den Summenregler der Fläche darüber. Eine Hilfsfunktion wie
//! [`crate::schnitt_spieler::rendere_fenster`] allein beweist nicht, dass diese Verkabelung stimmt.
//!
//! Hier laufen beide Hände mit den echten Funktionen — ohne Thread, damit der Lauf deterministisch ist: Vor jedem
//! Callback rechnet der Renderer einmal (er hält dabei höchstens [`MAX_VORAUS`] Blöcke unterwegs, wie im Betrieb), dann
//! ruft der Spieler `naechstes()` so oft, wie der Callback Frames hat, und am Ende `melde()`. Die Callbackgrößen kommen
//! aus einer Liste, die im Kreis gelesen wird: kleine, normale, große und wechselnde Blöcke, keiner teilt den anderen.
use super::*;

/// Ein Frame der Ausgabe: die Position des Spielers vor und nach dem Frame, links, rechts.
pub(crate) type Ausgabeframe = (u64, u64, f32, f32);

pub(crate) struct Lauf {
    /// Jeder ausgegebene Frame, in der Reihenfolge des Callbacks.
    pub ausgabe: Vec<Ausgabeframe>,
    pub unterlauf: u64,
}

/// Spielt `liste` mit ihren `quellen` durch Renderer und Spieler, bis `frames` Frames ausgegeben sind.
///
/// `bloecke`: die Größen der Callbacks, im Kreis gelesen (keine darf 0 sein). `schleife`: wie `schnitt_schleife` sie
/// setzt — erst der Spieler, dann der Renderer — und vor dem Start, wie die Oberfläche es tut, wenn die Schleife
/// schon steht.
pub(crate) fn spiele(
    liste: Abspielliste,
    quellen: Vec<Quelle>,
    bloecke: &[usize],
    frames: usize,
    schleife: Option<(u64, u64)>,
) -> Lauf {
    assert!(
        !bloecke.is_empty() && bloecke.iter().all(|&n| n > 0),
        "Callbackgrößen"
    );
    let rate = liste.abtastrate;
    let flaeche = liste.frames as u64;
    let plan = Arc::new(Plan::neu(liste, quellen));
    let (mut seite, spielerseite) = crate::audio::schnitt::ringe();
    let mut spieler = crate::audio::schnitt::Schnittspieler::mit_seite(rate as f32, spielerseite);
    spieler.setze_frames(flaeche);
    let post = Postfach::neu(Arc::clone(&seite.stand));
    let mut arbeit = Renderarbeit::neu(None);
    arbeit.postfach = Some(Arc::clone(&post));
    let mut f = Fortschritt {
        plan: None,
        epoche: 0,
        naechster_ab: 0,
        schleife: None,
        ketten: leere_ketten(),
        vorlauf_noetig: false,
        vorlauf_puffer: vec![0.0; BLOCK_FRAMES * 2],
        melde_erster: None,
        kopf: 0,
        verlauf: Verlauf::neu(),
    };
    if let Some((von, bis)) = schleife {
        spieler.setze_schleife(von, bis);
        post.einreihen(RendererBefehl::Schleife { von, bis });
    }
    let epoche = 1;
    spieler.springe(0, epoche);
    post.einreihen(RendererBefehl::Plan {
        plan: Arc::clone(&plan),
        epoche,
        ab: 0,
        sprung: true,
    });
    spieler.play(true);

    let mut ausgabe = Vec::with_capacity(frames);
    let mut i = 0usize;
    while ausgabe.len() < frames {
        // Der Renderer: übernehmen, was im Postfach liegt, und auffüllen.
        f.verlauf.unterwegs = BLOECKE - seite.leer.slots();
        if let Some((w, v)) = post.entnehmen() {
            assert!(
                uebernehme(w, v, &mut f, &mut arbeit),
                "der Plan wird übernommen"
            );
        }
        fuelle_mit(&mut seite, &mut f, &mut arbeit);
        // Der Callback.
        let n = bloecke[i % bloecke.len()].min(frames - ausgabe.len());
        i += 1;
        for _ in 0..n {
            let vor = spieler.pos();
            let (l, r) = spieler.naechstes();
            ausgabe.push((vor, spieler.pos(), l, r));
        }
        spieler.melde();
    }
    Lauf {
        ausgabe,
        unterlauf: seite.stand.unterlauf.load(Ordering::Relaxed),
    }
}

/// Keine teilt eine andere ganz, und die Renderblöcke zu 2 048 liegen mal innerhalb, mal auf, mal quer zu einer
/// Callbackgrenze.
pub(crate) const CALLBACKS_GEMISCHT: [usize; 12] = [
    1, 31, 64, 441, 480, 512, 1_024, 2_047, 2_048, 2_049, 4_096, 7_777,
];
