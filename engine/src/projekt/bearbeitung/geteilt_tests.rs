//! Fenster und Agent in einem Verlauf. Die Tafel ist prozessweit, darum hat jeder Test ein eigenes Projekt und eigene
//! Sitzungen.

use super::*;
use crate::projekt::Project;
use crate::projekt::bearbeitung::{
    EditErrorCode, Nummern, Recorded, apply, heutige_sitzung, inhalt, nachgemessen, plan,
    record_mit_titel, stand_dort, stats, verbinde, verfalle, vergiss_sitzung, verwerfe, vollzogen,
};

/// Vier Töne in Muster 1, je einer auf Kick, Snare, HiHat und Bass.
fn stueck(name: &str) -> Project {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    for (stimme, zeile) in alle[0].iter_mut().enumerate() {
        zeile[stimme * 4] = true;
    }
    crate::projekt::migration::migrate(
        &serde_json::json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        name,
    )
    .expect("Sequenzerprojekt")
}

/// Ein Stück auf der Platte, an dem zwei schreiben.
struct Platte {
    name: &'static str,
    stand: Project,
    fassung: u32,
}

impl Platte {
    fn neu(name: &'static str) -> Self {
        Self {
            name,
            stand: stueck(name),
            fassung: 0,
        }
    }

    fn revision(&self) -> String {
        format!("r{}", self.fassung)
    }

    /// `wer` setzt den Anschlag eines Tons.
    fn tu(&mut self, wer: u32, ton: usize, anschlag: u8, titel: &str) -> HistoryStats {
        self.schreibe(wer, titel, |noten| noten[ton].velocity = anschlag)
    }

    /// `wer` ändert die Noten von Muster 1.
    fn schreibe(
        &mut self,
        wer: u32,
        titel: &str,
        tat: impl FnOnce(&mut Vec<crate::projekt::Note>),
    ) -> HistoryStats {
        let vorher = self.stand.clone();
        tat(&mut self.stand.patterns[0].notes);
        self.stand.edit_revision += 1;
        self.fassung += 1;
        match record_mit_titel(
            self.name,
            Some(wer),
            &vorher,
            &self.stand,
            &self.revision(),
            Some(titel),
        ) {
            Recorded::Gemerkt(stand) => stand,
            anderes => panic!("{titel}: {anderes:?}"),
        }
    }

    fn plane(&self, wer: u32, richtung: Direction) -> Result<super::super::Plan, String> {
        plan(
            self.name,
            Some(wer),
            richtung,
            &self.revision(),
            &self.stand,
        )
        .map_err(|e| {
            assert_eq!(e.code, EditErrorCode::HistoryEmpty, "{}", e.message);
            e.message
        })
    }

    /// `wer` nimmt zurück oder holt wieder; gibt den Satz des Schritts.
    fn fahre(&mut self, wer: u32, richtung: Direction) -> Result<String, String> {
        let schritt = self.plane(wer, richtung)?;
        let vorher = self.stand.clone();
        apply(&mut self.stand, &schritt.operations).expect("trägt");
        self.stand.edit_revision += 1;
        self.fassung += 1;
        let schritt = nachgemessen(schritt, richtung, &vorher, &self.stand);
        let nummern = Nummern::von(&vorher, &self.stand);
        vollzogen(
            self.name,
            Some(wer),
            richtung,
            &self.revision(),
            nummern,
            &schritt,
        );
        Ok(schritt.label)
    }

    fn anschlaege(&self) -> Vec<u8> {
        let noten = &self.stand.patterns[0].notes;
        (0..4).map(|i| noten[i].velocity).collect()
    }

    fn saetze(&self, wer: u32) -> Vec<String> {
        let stand = stats(self.name, Some(wer));
        stand.undo_steps.into_iter().map(|s| s.label).collect()
    }
}

/// Der Kern: Der Agent ändert, und Strg + Z im Fenster führt genau auf den Stand davor.
#[test]
fn strg_z_nimmt_den_schritt_des_agenten_zurueck() {
    let mut p = Platte::neu("geteilt-kern");
    let (fenster, agent) = (810_001, 810_002);
    p.tu(fenster, 0, 90, "Kick leiser");
    let davor = p.stand.clone();
    teile_fach(p.name, agent, Some(fenster));
    let stand = p.tu(agent, 3, 70, "Bass dichter");
    assert_eq!(stand.undo_label.as_deref(), Some("Agent: Bass dichter"));
    assert_eq!(p.saetze(fenster), ["Kick leiser", "Agent: Bass dichter"]);
    assert_eq!(
        p.fahre(fenster, Direction::Undo).as_deref(),
        Ok("Agent: Bass dichter")
    );
    assert_eq!(inhalt(&p.stand), inhalt(&davor), "genau der Stand davor");
    assert_eq!(p.saetze(fenster), ["Kick leiser"]);
    // Und wieder vor: Der Schritt liegt noch da.
    assert_eq!(
        p.fahre(fenster, Direction::Redo).as_deref(),
        Ok("Agent: Bass dichter")
    );
    assert_eq!(p.anschlaege()[3], 70);
}

#[test]
fn der_agent_nimmt_nur_zurueck_was_er_selbst_getan_hat() {
    let mut p = Platte::neu("geteilt-seine");
    let (fenster, agent) = (810_011, 810_012);
    teile_fach(p.name, agent, Some(fenster));
    p.tu(fenster, 0, 90, "Kick leiser");
    let satz = p.plane(agent, Direction::Undo).expect_err("nur seine");
    assert!(satz.contains("Von dir ist hier nichts"), "{satz}");
    p.tu(agent, 3, 70, "Bass dichter");
    p.tu(fenster, 2, 50, "Hat leiser");
    assert_eq!(p.saetze(agent), ["Agent: Bass dichter"], "seine Sicht");
    assert_eq!(
        p.fahre(agent, Direction::Undo).as_deref(),
        Ok("Agent: Bass dichter")
    );
    assert_eq!(
        p.anschlaege(),
        [90, 100, 50, 100],
        "nur der Bass ging zurück"
    );
    assert_eq!(p.saetze(fenster), ["Kick leiser", "Hat leiser"]);
    assert_eq!(stats(p.name, Some(agent)).redo_groups, 1);
    assert_eq!(
        p.fahre(fenster, Direction::Undo).as_deref(),
        Ok("Hat leiser")
    );
    assert_eq!(
        p.fahre(fenster, Direction::Undo).as_deref(),
        Ok("Kick leiser")
    );
    assert_eq!(p.anschlaege(), [100; 4]);
}

#[test]
fn ein_schritt_des_agenten_beendet_nur_seinen_eigenen_weg_nach_vorn() {
    let mut p = Platte::neu("geteilt-vor");
    let (fenster, agent) = (810_061, 810_062);
    teile_fach(p.name, agent, Some(fenster));
    p.tu(fenster, 0, 90, "Kick leiser");
    p.fahre(fenster, Direction::Undo).expect("zurück");
    p.tu(agent, 3, 70, "Bass dichter");
    assert_eq!(
        p.fahre(fenster, Direction::Redo).as_deref(),
        Ok("Kick leiser")
    );
    assert_eq!(p.anschlaege(), [90, 100, 100, 70]);
    assert_eq!(p.saetze(fenster), ["Agent: Bass dichter", "Kick leiser"]);
    p.fahre(agent, Direction::Undo).expect("zurück");
    p.tu(agent, 3, 60, "Bass leiser");
    assert!(p.plane(agent, Direction::Redo).is_err());
    p.fahre(agent, Direction::Undo).expect("zurück");
    p.tu(fenster, 2, 50, "Hat leiser");
    assert!(p.plane(agent, Direction::Redo).is_err());
}

/// Dieselben Noten, gleich in welcher Folge sie in der Liste stehen.
fn noten(p: &Project) -> Vec<(String, u8)> {
    let mut alle: Vec<_> = p.patterns[0]
        .notes
        .iter()
        .map(|n| (n.id.0.clone(), n.velocity))
        .collect();
    alle.sort();
    alle
}

/// „Nimm deine Änderung wieder raus“, nachdem er selbst im selben Muster weitergemacht hat. Auch dann, wenn er Töne vor der
/// Stelle gelöscht oder das ganze Muster neu geschrieben hat.
#[test]
fn nimmt_der_agent_seine_aenderung_heraus_geht_strg_z_weiter_bis_zum_anfang() {
    let mut p = Platte::neu("geteilt-heraus");
    let (fenster, agent) = (810_071, 810_072);
    teile_fach(p.name, agent, Some(fenster));
    let anfang = noten(&p.stand);
    let mut staende = vec![anfang.clone()];
    p.schreibe(fenster, "Alles neu", |noten| {
        for (i, note) in noten.iter_mut().enumerate() {
            note.id = crate::projekt::ObjectId(format!("test:note:neu{i}"));
        }
    });
    staende.push(noten(&p.stand));
    p.tu(fenster, 1, 80, "Snare leiser");
    staende.push(noten(&p.stand));
    let ohne_ihn = p.stand.clone();
    p.schreibe(agent, "Bass anders", |noten| {
        let mut bass = noten.remove(3);
        bass.id = crate::projekt::ObjectId("test:note:bass".into());
        bass.pitch = 40;
        noten.push(bass);
    });
    p.schreibe(fenster, "Kick weg", |noten| {
        noten.remove(0);
    });
    let mit_ihm = p.stand.clone();
    assert_eq!(
        p.fahre(agent, Direction::Undo).as_deref(),
        Ok("Agent: Bass anders")
    );
    let mut soll = noten(&ohne_ihn);
    soll.remove(0);
    assert_eq!(
        noten(&p.stand),
        soll,
        "sein Bass ist wieder da, die Kick bleibt weg"
    );

    // Was ein Fenster nachliest, das noch einen früheren Stand zeigt, stimmt Note für Note, auch in ihrer Folge.
    for davor in [&ohne_ihn, &mit_ihm] {
        let dort = stand_dort(p.name, davor.edit_revision, &p.stand, &p.revision());
        assert_eq!(
            dort.expect("ein Weg dorthin").patterns[0].notes,
            davor.patterns[0].notes
        );
    }

    let wege = ["Kick weg", "Snare leiser", "Alles neu"];
    for (weg, stand) in wege.iter().zip(staende.iter().rev()) {
        assert_eq!(p.fahre(fenster, Direction::Undo).as_deref(), Ok(*weg));
        assert_eq!(&noten(&p.stand), stand, "nach {weg}");
    }
    assert_eq!(noten(&p.stand), anfang, "ganz zurück");
    for weg in wege.iter().rev() {
        assert_eq!(p.fahre(fenster, Direction::Redo).as_deref(), Ok(*weg));
    }
    assert_eq!(noten(&p.stand), soll);
    // Und der Agent bekommt seine wieder.
    assert_eq!(
        p.fahre(fenster, Direction::Redo).as_deref(),
        Ok("Agent: Bass anders")
    );
    assert_eq!(noten(&p.stand), noten(&mit_ihm));
}

#[test]
fn ein_schritt_der_nicht_geht_bleibt_im_verlauf_des_fensters() {
    type Griff = fn(&mut Vec<crate::projekt::Note>);
    let faelle: [(&str, Griff); 2] = [
        ("Bass noch leiser", |noten| noten[3].velocity = 20),
        ("Kick gesetzt", |noten| {
            let mut kick = noten[0].clone();
            kick.id = crate::projekt::ObjectId("test:note:seine".into());
            kick.start = crate::projekt::MusicalTime::ticks(3 * 240);
            noten.push(kick);
        }),
    ];
    for (nr, (sein_schritt, tat)) in faelle.into_iter().enumerate() {
        let mut p = Platte::neu(["geteilt-bleibt", "geteilt-bleibt-2"][nr]);
        let nummer = u32::try_from(nr).unwrap() * 10;
        let (fenster, agent) = (810_081 + nummer, 810_082 + nummer);
        teile_fach(p.name, agent, Some(fenster));
        p.tu(fenster, 1, 80, "Snare leiser");
        let davor = p.stand.clone();
        p.schreibe(agent, "Kick dazu", |noten| {
            let mut kick = noten[0].clone();
            kick.id = crate::projekt::ObjectId("test:note:vier".into());
            kick.start = crate::projekt::MusicalTime::ticks(3 * 240);
            noten.push(kick);
        });
        p.schreibe(agent, "Bass leiser", |noten| {
            noten[3].velocity = 70;
            noten.retain(|n| n.id.0 != "test:note:vier");
        });
        p.schreibe(fenster, sein_schritt, tat);
        let absage = plan(
            p.name,
            Some(agent),
            Direction::Undo,
            &p.revision(),
            &p.stand,
        )
        .expect_err(sein_schritt);
        assert_eq!(absage.code, EditErrorCode::ObjectChanged);
        assert!(absage.message.contains("Strg + Z"), "{}", absage.message);
        assert_eq!(verwerfe(p.name, Some(agent), Direction::Undo), None);
        let alle = [
            "Snare leiser",
            "Agent: Kick dazu",
            "Agent: Bass leiser",
            sein_schritt,
        ];
        assert_eq!(p.saetze(fenster), alle, "nichts ist weg");
        for satz in alle.iter().rev().take(3) {
            assert_eq!(p.fahre(fenster, Direction::Undo).as_deref(), Ok(*satz));
        }
        assert_eq!(inhalt(&p.stand), inhalt(&davor), "der Reihe nach");
        // Kontrolle: In seinem eigenen Fach wirft der Agent weg, was nie mehr geht.
        teile_fach(p.name, agent, None);
        p.tu(agent, 1, 60, "Snare leise");
        assert_eq!(
            verwerfe(p.name, Some(agent), Direction::Undo).as_deref(),
            Some("Snare leise")
        );
    }
}

/// Schreibt einer, während der andere zurücknimmt, wandert der geplante Schritt und nicht der, der jetzt oben liegt.
#[test]
fn wer_dazwischen_schreibt_vertauscht_keinen_schritt() {
    let mut p = Platte::neu("geteilt-dazwischen");
    let (fenster, agent) = (810_021, 810_022);
    teile_fach(p.name, agent, Some(fenster));
    p.tu(fenster, 0, 90, "Kick leiser");
    let geplant = p.plane(fenster, Direction::Undo).expect("Kick leiser");
    let nummern = Nummern { vor: 1, nach: 2 };
    p.tu(agent, 3, 70, "Bass dichter");
    let stand = vollzogen(
        p.name,
        Some(fenster),
        Direction::Undo,
        &p.revision(),
        nummern,
        &geplant,
    );
    assert_eq!(p.saetze(fenster), ["Agent: Bass dichter"]);
    assert_eq!(stand.redo_label.as_deref(), Some("Kick leiser"));
}

/// Nach F5 trägt das Fenster eine neue Nummer; der Gast landet trotzdem bei ihm, auch mit der alten.
#[test]
fn der_gast_folgt_dem_fenster_durch_ein_neuladen() {
    let mut p = Platte::neu("geteilt-neuladen");
    let kennung = "geteilt-neuladen";
    let (alt, neu, agent) = (810_031, 810_032, 810_033);
    verbinde(kennung, alt);
    teile_fach(p.name, agent, Some(alt));
    p.tu(agent, 3, 70, "Bass dichter");
    assert!(verbinde(kennung, neu));
    assert_eq!(heutige_sitzung(alt), neu);
    p.tu(agent, 3, 60, "Bass noch dichter");
    let beide = ["Agent: Bass dichter", "Agent: Bass noch dichter"];
    assert_eq!(p.saetze(neu), beide);
    // Geht das Fenster, geht alles, was auf es zeigt: Der Agent schreibt wieder für sich.
    assert_eq!(verfalle(kennung, neu), Some(2));
    p.tu(agent, 3, 50, "Bass leiser");
    assert_eq!(p.saetze(agent), ["Bass leiser"], "sein eigenes Fach");
    assert_eq!(p.saetze(neu), Vec::<String>::new());
    assert_eq!(vergiss_sitzung(agent), 1);
}

#[test]
fn das_eigene_fach_gilt_wo_kein_schritt_im_fenster_liegt() {
    let mut p = Platte::neu("geteilt-eigenes");
    let (fenster, agent) = (810_041, 810_042);
    p.tu(agent, 1, 80, "Snare leiser");
    assert_eq!(
        p.saetze(agent),
        ["Snare leiser"],
        "ohne „Agent“: Es ist seines"
    );
    teile_fach(p.name, agent, Some(fenster));
    p.tu(agent, 3, 70, "Bass dichter");
    assert_eq!(p.saetze(fenster), ["Agent: Bass dichter"]);
    for satz in ["Agent: Bass dichter", "Snare leiser"] {
        assert_eq!(p.fahre(agent, Direction::Undo).as_deref(), Ok(satz));
    }
    assert_eq!(p.anschlaege(), [100; 4]);
    assert_eq!(p.saetze(fenster), Vec::<String>::new());
    teile_fach(p.name, agent, None);
    p.tu(agent, 1, 60, "Snare leise");
    assert_eq!(p.saetze(agent), ["Snare leise"]);
    assert_eq!(p.saetze(fenster), Vec::<String>::new());
}

#[test]
fn ein_zu_grosser_schritt_des_agenten_leert_den_verlauf_des_menschen_nicht() {
    let mut p = Platte::neu("geteilt-gross");
    let (fenster, agent) = (810_051, 810_052);
    p.tu(fenster, 0, 90, "Kick leiser");
    let vorher = p.stand.clone();
    let mut gross = vorher.clone();
    let vorlage = gross.patterns[0].notes[1].clone();
    gross.patterns[0].notes.extend((0..90_000).map(|i| {
        let mut note = vorlage.clone();
        note.id = crate::projekt::ObjectId(format!("test:note:gross{i}"));
        note
    }));
    teile_fach(p.name, agent, Some(fenster));
    let getan = record_mit_titel(p.name, Some(agent), &vorher, &gross, "r2", None);
    assert!(matches!(getan, Recorded::ZuGross(_)), "{getan:?}");
    assert_eq!(p.saetze(fenster), ["Kick leiser"]);
    // Kontrolle: Derselbe Schritt vom Fenster selbst leert ihn.
    let getan = record_mit_titel(p.name, Some(fenster), &vorher, &gross, "r3", None);
    assert!(matches!(getan, Recorded::ZuGross(_)));
    assert_eq!(p.saetze(fenster), Vec::<String>::new());
}
