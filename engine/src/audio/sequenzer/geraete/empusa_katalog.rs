//! Tafel, Werksklänge und Vorlagen von Empusa. Steuerpfad wie [`super::katalog`]; der Katalog nennt das Gerät an seinen
//! Stellen und liest hier.

use super::katalog::Kurve::{Lin, Log, Quadratisch};
use super::katalog::Sichtbar::Instrument;
use super::katalog::Wirkung::{NaechsterWert, Sofort, SofortLog, Zielwechsel};
use super::katalog::{
    F_ANTEIL, F_HZ, F_S, Familie, GeraeteArt, GeraeteArtDef, GeraeteStimme, PAUSE, ParamDef,
    PresetDef, PresetWert, RolleDef, TON_VON, Tonschritt, VorlageDef, p, schalter, t, w,
};

/// Die Tafel von `phasepoly`; die Plätze stehen in `empusa.rs`. Die Kennungen stehen in Projekten und bleiben. Die Vorgaben
/// sind der Klang „Irrlicht-Lead“, mit dem ein neues Gerät beginnt.
pub(super) static TAFEL: [ParamDef; 12] = [
    // Wie oft der Zahn je Umlauf des Tons beißt; zwischen zwei Zähnen blendet er über, statt zu verstimmen.
    p(
        "empusa.tooth",
        "Zahn",
        "x",
        0.5,
        16.0,
        Log,
        None,
        3.0,
        F_ANTEIL,
        Sofort,
        Instrument,
    ),
    p(
        "empusa.body",
        "Körper",
        "",
        0.0,
        1.0,
        Lin,
        None,
        0.5,
        F_ANTEIL,
        Sofort,
        Instrument,
    ),
    p(
        "empusa.rough",
        "Rauheit",
        "",
        0.0,
        1.0,
        Lin,
        None,
        0.3,
        F_ANTEIL,
        Sofort,
        Instrument,
    ),
    p(
        "empusa.width",
        "Breite",
        "",
        0.0,
        1.0,
        Lin,
        None,
        0.4,
        F_ANTEIL,
        Sofort,
        Instrument,
    ),
    p(
        "empusa.bite",
        "Biss",
        "",
        0.0,
        1.0,
        Lin,
        None,
        0.58,
        F_ANTEIL,
        Sofort,
        Instrument,
    ),
    // So lange fällt der Riss auf ein Zehntel, vom Biss ist dann noch gut ein Viertel da; ganz rechts steht er.
    p(
        "empusa.biteSeconds",
        "Bisszeit",
        "s",
        0.01,
        4.0,
        Log,
        None,
        0.12,
        F_S,
        NaechsterWert,
        Instrument,
    ),
    // Die gehaltene Note beißt im Takt neu; die Bisse je Takt stehen in `empusa::NACHBISS_JE_TAKT`.
    schalter(
        "empusa.rebite",
        "Nachbiss",
        &["off", "1/4", "1/8P", "1/8", "1/8T", "1/16", "1/16T", "1/32"],
        7.0,
        0.0,
        Sofort,
    ),
    // So lange fällt der Ton auf ein Zehntel; ganz rechts steht er.
    p(
        "empusa.decaySeconds",
        "Abfall",
        "s",
        0.03,
        8.0,
        Log,
        None,
        2.0,
        F_S,
        NaechsterWert,
        Instrument,
    ),
    // Von so weit schießt der Ton auf seine Note.
    p(
        "empusa.shotSemitones",
        "Schuss",
        "HT",
        -36.0,
        36.0,
        Lin,
        Some(0.0),
        0.0,
        F_ANTEIL,
        Sofort,
        Instrument,
    ),
    p(
        "glide.seconds",
        "Gleiten",
        "s",
        0.0,
        0.5,
        Quadratisch,
        None,
        0.0,
        F_S,
        Zielwechsel,
        Instrument,
    ),
    p(
        "filter.baseHz",
        "Filter",
        "Hz",
        60.0,
        17_000.0,
        Log,
        None,
        2600.0,
        F_HZ,
        SofortLog,
        Instrument,
    ),
    p(
        "filter.resonance",
        "Resonanz",
        "",
        0.0,
        1.0,
        Lin,
        None,
        0.5,
        F_ANTEIL,
        Sofort,
        Instrument,
    ),
];
const _: () = {
    assert!(
        TAFEL[super::empusa::NACHBISS].max as usize + 1 == super::empusa::NACHBISS_JE_TAKT.len()
    );
    assert!(TAFEL[super::empusa::BISSZEIT].max as f32 == super::empusa::BISSZEIT_MAX);
    assert!(TAFEL[super::empusa::ABFALL].max as f32 == super::empusa::ABFALL_MAX);
    assert!(TAFEL[super::empusa::FILTER_HZ].max as f32 == super::empusa::OBEN_HZ);
};

const fn e(kennung: &'static str, wert: f64) -> PresetWert {
    w("phase", kennung, wert)
}

/// Ein Sechzehntel einer Vorlage, vier Fünftel lang.
const fn s(ton: u8) -> Tonschritt {
    t(ton, false, 190)
}
const fn b(ton: u8) -> Tonschritt {
    t(ton, true, 190)
}

/// So viel Raum bringt ein Klang mit: der Send der Spur ([`super::katalog::preset_raum`]).
pub(super) static RAUM: [(&str, f64); 6] = [
    ("empusa-lead-irrlicht", 0.22),
    ("empusa-stab-hammer", 0.3),
    ("empusa-zap-blitz", 0.15),
    ("empusa-stab-mahlwerk", 0.2),
    ("empusa-lead-furie", 0.25),
    ("empusa-pluck-splitter", 0.35),
];

/// Empusa: eine Rolle `phase` mit Gate, mehrstimmig. Die Pegel stehen nach Lautheit und Rolle.
pub(super) static EMPUSA: GeraeteArtDef = GeraeteArtDef {
    art: "phasesynth",
    anzeigename: "Empusa",
    untertitel: "Phasenmodulation mit Biss: Leads, Stahlbass, Stabs und Schüsse",
    familie: Familie::Synth,
    bild: "geraetempusa",
    satz: "Der Synth, der beißt: Jeder Anschlag reißt den Klang auf und lässt ihn fallen, sauber bis in die Höhen.",
    front: "empusa",
    herkunft: "eigene Festlegung",
    rollen: &[RolleDef {
        rolle: "phase",
        anzeigename: "Empusa",
        stimme: GeraeteStimme::PhasePoly,
        note_mode: "gate",
        choke: false,
        ton: (TON_VON, 96),
    }],
    gruppenregler: &[],
    presets: &[
        // Rollender Lead: Jede Note reißt auf und fällt auf einen klaren Ton zurück.
        PresetDef {
            kennung: "empusa-lead-irrlicht",
            name: "Irrlicht-Lead",
            art: GeraeteArt::PhaseSynth,
            abweichungen: &[],
            pegel_db: &[("phase", -10.5)],
        },
        // Metall im Anschlag, darunter steht der Grundton wie ein Pfeiler.
        PresetDef {
            kennung: "empusa-bass-stahl",
            name: "Stahlbass",
            art: GeraeteArt::PhaseSynth,
            abweichungen: &[
                e("empusa.tooth", 2.0),
                e("empusa.body", 0.45),
                e("empusa.rough", 0.4),
                e("empusa.width", 0.0),
                e("empusa.bite", 0.6),
                e("empusa.biteSeconds", 0.09),
                e("empusa.decaySeconds", 0.6),
                e("empusa.shotSemitones", 5.0),
                e("filter.baseHz", 800.0),
                e("filter.resonance", 0.3),
            ],
            pegel_db: &[("phase", -7.1)],
        },
        // Akkorde wie hart angeschlagene Stäbe: ein heller Kopf, dahinter ein warmer Körper.
        PresetDef {
            kennung: "empusa-stab-hammer",
            name: "Hammerstab",
            art: GeraeteArt::PhaseSynth,
            abweichungen: &[
                e("empusa.tooth", 14.0),
                e("empusa.body", 0.7),
                e("empusa.rough", 0.0),
                e("empusa.width", 0.45),
                e("empusa.bite", 0.5),
                e("empusa.biteSeconds", 0.07),
                e("empusa.decaySeconds", 0.45),
                e("filter.baseHz", 4200.0),
                e("filter.resonance", 0.05),
            ],
            pegel_db: &[("phase", -12.3)],
        },
        // Ein Schuss für die Lücken im Takt: drei Oktaven in einem Augenblick.
        PresetDef {
            kennung: "empusa-zap-blitz",
            name: "Blitz-Zap",
            art: GeraeteArt::PhaseSynth,
            abweichungen: &[
                e("empusa.body", 0.3),
                e("empusa.width", 0.2),
                e("empusa.bite", 0.7),
                e("empusa.decaySeconds", 0.18),
                e("empusa.shotSemitones", 34.0),
                e("filter.baseHz", 9000.0),
                e("filter.resonance", 0.1),
            ],
            pegel_db: &[("phase", -3.4)],
        },
        // Eine Taste halten, und der Akkord mahlt in Sechzehnteln.
        PresetDef {
            kennung: "empusa-stab-mahlwerk",
            name: "Mahlwerk",
            art: GeraeteArt::PhaseSynth,
            abweichungen: &[
                e("empusa.tooth", 5.0),
                e("empusa.body", 0.6),
                e("empusa.rough", 0.35),
                e("empusa.width", 0.6),
                e("empusa.biteSeconds", 0.085),
                e("empusa.rebite", 5.0),
                e("empusa.decaySeconds", 8.0),
                e("filter.baseHz", 1900.0),
                e("filter.resonance", 0.4),
            ],
            pegel_db: &[("phase", -14.1)],
        },
        // Ein Bass, der in Triolen reißt, solange die Note liegt.
        PresetDef {
            kennung: "empusa-bass-reiss",
            name: "Reißbass",
            art: GeraeteArt::PhaseSynth,
            abweichungen: &[
                e("empusa.tooth", 1.0),
                e("empusa.body", 0.8),
                e("empusa.rough", 0.7),
                e("empusa.width", 0.25),
                e("empusa.bite", 0.65),
                e("empusa.biteSeconds", 0.16),
                e("empusa.rebite", 4.0),
                e("empusa.decaySeconds", 8.0),
                e("filter.baseHz", 650.0),
            ],
            pegel_db: &[("phase", -8.7)],
        },
        // Der Biss steht: ein rauer Lead, der kreischt, solange er klingt, und von Note zu Note gleitet.
        PresetDef {
            kennung: "empusa-lead-furie",
            name: "Furien-Lead",
            art: GeraeteArt::PhaseSynth,
            abweichungen: &[
                e("empusa.tooth", 2.0),
                e("empusa.body", 0.6),
                e("empusa.rough", 1.0),
                e("empusa.width", 0.5),
                e("empusa.bite", 0.42),
                e("empusa.biteSeconds", 4.0),
                e("empusa.decaySeconds", 8.0),
                e("empusa.shotSemitones", -7.0),
                e("glide.seconds", 0.07),
                e("filter.baseHz", 3000.0),
                e("filter.resonance", 0.6),
            ],
            pegel_db: &[("phase", -11.3)],
        },
        // Glas, das im Anschlag springt und lange nachklingt.
        PresetDef {
            kennung: "empusa-pluck-splitter",
            name: "Splitter-Pluck",
            art: GeraeteArt::PhaseSynth,
            abweichungen: &[
                e("empusa.tooth", 3.5),
                e("empusa.body", 0.0),
                e("empusa.rough", 0.0),
                e("empusa.width", 0.6),
                e("empusa.bite", 0.42),
                e("empusa.biteSeconds", 0.3),
                e("empusa.decaySeconds", 1.2),
                e("filter.baseHz", 12_000.0),
                e("filter.resonance", 0.0),
            ],
            pegel_db: &[("phase", -14.6)],
        },
    ],
    vorlagen: &[
        // Rollende Sechzehntel, der Ton springt in die Oktave und kommt zurück; der erste jeder Zählzeit beißt am härtesten.
        VorlageDef {
            kennung: "empusa-irrlauf",
            name: "Irrlauf",
            zeilen: &[],
            toene: &[
                b(57),
                s(57),
                s(69),
                s(57),
                b(60),
                s(57),
                s(57),
                s(72),
                b(57),
                s(69),
                s(57),
                s(64),
                b(62),
                s(57),
                s(60),
                s(55),
            ],
            tonrolle: "phase",
        },
        // Bass hinter der Kick, der mittlere Ton jeder Zählzeit beißt.
        VorlageDef {
            kennung: "empusa-stahlrollen",
            name: "Stahl rollt",
            zeilen: &[],
            toene: &[
                PAUSE,
                s(33),
                b(33),
                s(33),
                PAUSE,
                s(33),
                b(33),
                s(33),
                PAUSE,
                s(33),
                b(33),
                s(33),
                PAUSE,
                s(36),
                b(36),
                s(31),
            ],
            tonrolle: "phase",
        },
    ],
};
