//! Hier steht je Art alles, was nicht Klang ist: Schlüssel, Bereich, Vorgabe, Gang unter der Hand, Grenze für den
//! Agenten und ein Satz Erklärung. Projektprüfung, Live-Kennungen, Fahrten, Werkzeugschema und Agentengrenze lesen
//! diese Zeilen; eine neue Art ist eine Tafel mehr in [`TAFELN`].
//!
//! Ein Name hat im ganzen Projekt genau einen Bereich. Teilt sich ein Regler seinen Namen mit einer älteren Art
//! (`driveDb`, `width`), stehen hier dieselben Grenzen (Test in `spureffekte.rs`).

/// Wie ein Regler auf eine Hand und auf eine Fahrt hört.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reglerart {
    /// Gleitet und lässt sich fahren.
    Fluss,
    /// Ebenso, aber in Oktaven (Frequenzen, freie Zeiten).
    Oktaven,
    /// Zwei Stellungen (0 und 1, die Mitte trennt): kein Gleiten, aber eine Fahrt darf ihn umlegen.
    Schalter,
    /// Dauer in Schlägen, 0 heisst frei: kein Gleiten, keine Fahrt.
    Takt,
}

impl Reglerart {
    pub const fn faehrt(self) -> bool {
        !matches!(self, Self::Takt)
    }

    pub const fn springt(self) -> bool {
        matches!(self, Self::Schalter | Self::Takt)
    }
}

/// Ein Regler mit Zahl.
#[derive(Debug)]
pub struct Spurregler {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub vorgabe: f64,
    pub art: Reglerart,
    /// Bis hierher darf der Agent.
    pub agent_max: f64,
    /// Kam erst nach seiner Art dazu.
    pub spaeter: bool,
    pub hilfe: &'static str,
}

/// Eine Wahl mit Namen; der erste ist die Vorgabe. Sie ist Bau: Ein Wechsel tauscht den Effekt mit Blende.
#[derive(Debug)]
pub struct Spurwahl {
    pub name: &'static str,
    pub werte: &'static [&'static str],
    pub hilfe: &'static str,
}

/// Alles, was eine Art ausmacht.
#[derive(Debug)]
pub struct Spurtafel {
    /// Der Name im Projekt (`kind`).
    pub art: &'static str,
    pub wort: &'static str,
    /// Mischung eines neuen Effekts, und bis wohin der Agent sie stellt.
    pub mix: f64,
    pub agent_mix: f64,
    pub hilfe: &'static str,
    pub regler: &'static [Spurregler],
    pub wahlen: &'static [Spurwahl],
}

const fn regler(
    art: Reglerart,
    name: &'static str,
    [min, max, vorgabe]: [f64; 3],
    hilfe: &'static str,
) -> Spurregler {
    Spurregler {
        name,
        min,
        max,
        vorgabe,
        art,
        agent_max: max,
        spaeter: false,
        hilfe,
    }
}

const fn fluss(name: &'static str, werte: [f64; 3], hilfe: &'static str) -> Spurregler {
    regler(Reglerart::Fluss, name, werte, hilfe)
}

const fn oktaven(name: &'static str, werte: [f64; 3], hilfe: &'static str) -> Spurregler {
    regler(Reglerart::Oktaven, name, werte, hilfe)
}

const fn schalter(name: &'static str, hilfe: &'static str) -> Spurregler {
    regler(Reglerart::Schalter, name, [0.0, 1.0, 0.0], hilfe)
}

const fn takt(name: &'static str, max: f64, vorgabe: f64, hilfe: &'static str) -> Spurregler {
    regler(Reglerart::Takt, name, [0.0, max, vorgabe], hilfe)
}

/// Eine Dauer in Schlägen, die nie frei läuft.
const fn dauer(name: &'static str, werte: [f64; 3], hilfe: &'static str) -> Spurregler {
    regler(Reglerart::Takt, name, werte, hilfe)
}

impl Spurregler {
    /// Der Agent darf nur bis hierher.
    const fn agent(mut self, max: f64) -> Self {
        self.agent_max = max;
        self
    }

    /// Ältere Projekte kennen ihn nicht.
    const fn spaeter(mut self) -> Self {
        self.spaeter = true;
        self
    }
}

/// Kürzer als ein Vierundsechzigstel ist keine Zeit im Takt.
pub const TAKT_MIN_SCHLAEGE: f64 = 0.0625;

/// Alle Arten, älteste zuerst.
pub const TAFELN: &[&Spurtafel] = &[
    &CLUBFILTER,
    &BANDECHO,
    &VERSTAERKER,
    &FREQUENZSCHIEBER,
    &KOERNERWOLKE,
    &SPRECHEN,
    &KLANGKOERPER,
    &DICHTE,
];

pub const CLUBFILTER: Spurtafel = Spurtafel {
    art: "clubFilter",
    wort: "Clubfilter",
    mix: 1.0,
    agent_mix: 1.0,
    hilfe: "Filterfahrt mit einem Regler; in der Mitte (sweep 0) bitgleich aus. Sweep ist das Fahrtziel.",
    regler: &[
        fluss(
            "sweep",
            [-1.0, 1.0, 0.0],
            "Art sweep: links schliesst der Tiefpass (28 kHz bis 60 Hz), rechts der Hochpass (10 Hz bis 12 kHz), 0 = aus; Art morph: Frequenz von 30 Hz bis 18 kHz, 0 = 735 Hz",
        ),
        fluss(
            "resonance",
            [0.0, 1.0, 0.5],
            "ab 0,9 pfeift das Filter von selbst, im Pegel gefangen",
        )
        .agent(0.9),
        fluss(
            "driveDb",
            [0.0, 24.0, 6.0],
            "Biss: Saettigung vor dem Filter",
        )
        .agent(12.0),
        fluss(
            "spreadOct",
            [0.0, 4.0, 0.0],
            "Abstand der beiden Filter in Oktaven, 0 = ein Filter; 1,2 klingt nach Vokal",
        ),
        fluss(
            "morph",
            [-1.0, 1.0, -1.0],
            "nur Art morph: -1 Tiefpass, 0 Bandpass, 1 Hochpass, stufenlos",
        ),
        fluss(
            "waveDepth",
            [-1.0, 1.0, 0.0],
            "Bewegung im Takt: so weit faehrt der Griff in jedem Umlauf von sweep weg und zurueck; auf dem Schlag steht er auf sweep, 0 = keine",
        )
        .spaeter(),
        takt(
            "waveBeats",
            16.0,
            1.0,
            "Dauer eines Umlaufs von waveDepth in Schlaegen, 1/16 bis 16; 0 = steht",
        )
        .spaeter(),
        fluss(
            "follow",
            [-1.0, 1.0, 0.0],
            "so weit schiebt die Lautstaerke der eigenen Spur den Griff; 0 = gar nicht",
        )
        .spaeter(),
    ],
    wahlen: &[
        Spurwahl {
            name: "mode",
            werte: &["sweep", "morph"],
            hilfe: "sweep: ein Griff, Mitte aus; morph: Frequenz und Form getrennt",
        },
        Spurwahl {
            name: "slope",
            werte: &["steep", "gentle"],
            hilfe: "steep: 24 dB je Oktave, beide Filter hintereinander; gentle: 12 dB, nebeneinander",
        },
    ],
};

pub const BANDECHO: Spurtafel = Spurtafel {
    art: "tapeEcho",
    wort: "Bandecho",
    mix: 0.3,
    agent_mix: 0.5,
    hilfe: "Echo mit Bandschleife: Dreht man die Zeit, gleitet der Ton.",
    regler: &[
        takt(
            "timeBeats",
            4.0,
            0.75,
            "Echozeit in Schlaegen: 1/16 bis 4, punktiert mal 1,5, triolisch mal 2/3; 0 = frei",
        ),
        oktaven(
            "timeMs",
            [10.0, 2_000.0, 375.0],
            "Echozeit in Millisekunden, solange timeBeats 0 ist",
        ),
        fluss(
            "feedback",
            [0.0, 1.2, 0.45],
            "Rueckkopplung; ab 1 schwingt es von selbst, im Pegel gefangen",
        )
        .agent(0.7),
        fluss("wow", [0.0, 1.0, 0.35], "Leiern"),
        fluss("flutter", [0.0, 1.0, 0.3], "Flattern"),
        fluss("driveDb", [0.0, 24.0, 4.0], "Saettigung des Bandes").agent(12.0),
        oktaven(
            "lowCutHz",
            [20.0, 1_000.0, 120.0],
            "Hochpass in der Schleife",
        ),
        oktaven(
            "highCutHz",
            [800.0, 16_000.0, 5_000.0],
            "Tiefpass in der Schleife",
        ),
        fluss("pingPong", [0.0, 1.0, 0.0], "Seitenwechsel je Wiederholung"),
        schalter("hold", "friert die Schleife ein"),
        fluss(
            "headOne",
            [0.0, 1.0, 0.0],
            "Tonkopf 1 bei einem Drittel der Zeit, links",
        )
        .spaeter(),
        fluss(
            "headTwo",
            [0.0, 1.0, 0.0],
            "Tonkopf 2 bei zwei Dritteln der Zeit, rechts; zurueck aufs Band geht nur der letzte Kopf bei der vollen Zeit",
        )
        .spaeter(),
        fluss(
            "headWidth",
            [0.0, 1.0, 0.6],
            "wie weit Kopf 1 und 2 nach links und rechts ruecken",
        )
        .spaeter(),
    ],
    wahlen: &[Spurwahl {
        name: "medium",
        werte: &["tape", "bucket"],
        hilfe: "tape: Band, bleibt gleich hell; bucket: Eimerkette, wird dunkler, je laenger die Zeit ist, mit weicheren Anschlaegen",
    }],
};

pub const VERSTAERKER: Spurtafel = Spurtafel {
    art: "amplifier",
    wort: "Verstärker",
    mix: 1.0,
    agent_mix: 1.0,
    hilfe: "Gitarren- oder Bassverstaerker samt Lautsprecherbox fuer jede Spur, in jeder Stellung gleich laut.",
    regler: &[
        fluss("gain", [0.0, 1.0, 0.5], "Zerrung der Vorstufen"),
        oktaven(
            "tightHz",
            [20.0, 500.0, 80.0],
            "Hochpass vor der Zerrung: hoeher klingt straffer",
        ),
        fluss("bass", [0.0, 1.0, 0.5], "Klangregelung, Tiefen"),
        fluss("middle", [0.0, 1.0, 0.5], "Klangregelung, Mitten"),
        fluss("treble", [0.0, 1.0, 0.5], "Klangregelung, Hoehen"),
        fluss(
            "powerDb",
            [0.0, 18.0, 6.0],
            "Endstufe: mehr drueckt und verdichtet",
        ),
        fluss(
            "sag",
            [0.0, 1.0, 0.4],
            "wie sehr die Versorgung bei lautem Spiel nachgibt",
        ),
        fluss(
            "mic",
            [0.0, 1.0, 0.35],
            "Mikrofon vor der Membran: 0 Mitte und hell, 1 Rand und dunkel",
        ),
        oktaven(
            "cleanHz",
            [20.0, 300.0, 20.0],
            "darunter bleibt der Ton unverzerrt; 20 = aus",
        ),
    ],
    wahlen: &[
        Spurwahl {
            name: "channel",
            werte: &["crunch", "clean", "lead", "wall", "bass"],
            hilfe: "Art: crunch rau, clean klar, lead singend, wall dicht mit straffem Bass, bass fuer tiefe Spuren",
        },
        Spurwahl {
            name: "cabinet",
            werte: &["stack", "combo", "tower", "direct"],
            hilfe: "Box: stack vier Zwoelfzoeller, combo einer und offen, tower Bassbox, direct ohne Box",
        },
    ],
};

pub const FREQUENZSCHIEBER: Spurtafel = Spurtafel {
    art: "frequencyShifter",
    wort: "Frequenzschieber",
    mix: 0.5,
    agent_mix: 0.5,
    hilfe: "Verschiebt alle Frequenzen um denselben Betrag in Hertz; mit Rueckkopplung steigt oder faellt der Klang ohne Ende.",
    regler: &[
        fluss(
            "shift",
            [-1.0, 1.0, 0.1],
            "Verschiebung: fine -10 bis 10 Hz geradlinig, wide -2000 bis 2000 Hz quadratisch (0,5 = 500 Hz), 0 = keine",
        ),
        fluss(
            "feedback",
            [0.0, 1.2, 0.45],
            "je Umlauf noch einmal verschoben; ab 1 von selbst, im Pegel gefangen",
        )
        .agent(0.7),
        oktaven(
            "loopMs",
            [1.0, 500.0, 6.0],
            "Dauer eines Umlaufs: kurz kreist es wie ein Kamm, lang wird es eine Treppe",
        ),
        fluss(
            "spreadHz",
            [0.0, 10.0, 0.3],
            "Schwebung zwischen links und rechts",
        ),
    ],
    wahlen: &[
        Spurwahl {
            name: "range",
            werte: &["fine", "wide"],
            hilfe: "fine: bis 10 Hz, Schweben und Kreisen; wide: bis 2 kHz, metallisch",
        },
        Spurwahl {
            name: "sideband",
            werte: &["up", "down", "both", "opposed"],
            hilfe: "up wie gestellt, down umgekehrt, both beide zugleich (Ringmodulation), opposed links hoch und rechts runter",
        },
    ],
};

pub const KOERNERWOLKE: Spurtafel = Spurtafel {
    art: "grainCloud",
    wort: "Körnerwolke",
    mix: 0.5,
    agent_mix: 0.5,
    hilfe: "Zerlegt den Klang in Koerner und streut sie ueber die letzten Sekunden; hold friert die Wolke ein.",
    regler: &[
        oktaven(
            "grainMs",
            [10.0, 500.0, 90.0],
            "Laenge eines Korns: kurz prasselt es, lang wird es eine Flaeche",
        ),
        oktaven(
            "density",
            [0.25, 16.0, 4.0],
            "wie viele Koerner im Mittel zugleich klingen; unter 1 tropft es",
        ),
        fluss(
            "scatterMs",
            [0.0, 2000.0, 250.0],
            "wie weit die Koerner in der Zeit zurueckgreifen",
        ),
        fluss(
            "pitchSemis",
            [-24.0, 24.0, 0.0],
            "Tonhoehe aller Koerner in Halbtoenen",
        ),
        fluss(
            "pitchSpread",
            [0.0, 1.0, 0.0],
            "Streuung der Tonhoehe: free stufenlos bis eine Oktave, octaves und fifths wie oft ein Korn springt",
        ),
        fluss(
            "reverse",
            [0.0, 1.0, 0.2],
            "Anteil der Koerner, die rueckwaerts laufen",
        ),
        fluss(
            "width",
            [0.0, 1.0, 0.7],
            "wie weit die Koerner zwischen links und rechts verteilt sind",
        ),
        schalter("hold", "1 = die Wolke friert ein und steht, bis 0 kommt"),
        takt(
            "gridBeats",
            1.0,
            0.0,
            "Koerner im Takt: Abstand des Rasters in Schlaegen, 0,125 bis 1 (0,25 = Sechzehntel); jedes Korn wiederholt, was auf einem frueheren Rasterpunkt klang; 0 = frei gestreut",
        )
        .spaeter(),
    ],
    wahlen: &[Spurwahl {
        name: "pitchMode",
        werte: &["free", "octaves", "fifths"],
        hilfe: "worauf gestreute Tonhoehen einrasten",
    }],
};

pub const SPRECHEN: Spurtafel = Spurtafel {
    art: "vowel",
    wort: "Sprechen",
    mix: 0.7,
    agent_mix: 1.0,
    hilfe: "Laesst die Spur im Takt Vokale sprechen; unter 200 Hz bleibt sie trocken, Bass und Kick behalten ihren Druck.",
    regler: &[
        fluss(
            "throat",
            [-12.0, 12.0, 0.0],
            "Kehle: verschiebt alle Formanten in Halbtoenen, hoch klein und hell, tief gross und dunkel",
        ),
        fluss(
            "clarity",
            [0.0, 1.0, 0.5],
            "Deutlich: wie schmal die Formanten sind; 0 faerbt, 1 spricht",
        ),
        oktaven(
            "glideMs",
            [1.0, 200.0, 12.0],
            "Gleiten von Vokal zu Vokal; kurz schnappt er, lang singt er",
        ),
        dauer(
            "stepBeats",
            [0.0625, 4.0, 0.25],
            "Dauer eines Schritts in Schlaegen, 0,25 = Sechzehntel",
        ),
    ],
    wahlen: &[Spurwahl {
        name: "vowels",
        werte: &[
            "aoieaoieaoieaoie",
            "oaoaoaoaoaoaoaoa",
            "aaaaooooaaaaiiii",
            "aeiouaeiouaeioua",
            "aioeiauoeaiouiea",
        ],
        hilfe: "sechzehn Vokale, einer je Schritt, immer wieder von vorn",
    }],
};

/// Die Vokale, die eine Folge kennt, und ihre Länge.
pub const VOKALE: &str = "aeiou";
pub const VOKALSCHRITTE: usize = 16;

impl Spurwahl {
    /// Ob diese Wahl eine Folge von Vokalen ist: Sie nennt nur Beispiele, erlaubt ist jede.
    pub fn folge(&self) -> bool {
        self.name == "vowels"
    }

    /// Ob der Wert hierher gehört.
    pub fn kennt(&self, wert: &str) -> bool {
        if self.folge() {
            wert.len() == VOKALSCHRITTE && wert.chars().all(|v| VOKALE.contains(v))
        } else {
            self.werte.contains(&wert)
        }
    }
}

pub const KLANGKOERPER: Spurtafel = Spurtafel {
    art: "resonator",
    wort: "Klangkörper",
    mix: 0.3,
    agent_mix: 0.5,
    hilfe: "Laesst jeden Klang auf den Toenen eines Akkords nachklingen, wie sechs gestimmte Saiten; Bass unter 180 Hz bleibt draussen, nach dem Stopp ist Ruhe.",
    regler: &[
        fluss(
            "pitchSemis",
            [-24.0, 24.0, 0.0],
            "Lage des Akkords in Halbtoenen; bei 0 liegt der Grundton zwischen C3 und H3",
        ),
        oktaven(
            "decayS",
            [0.05, 4.0, 1.2],
            "Nachklang in Sekunden, bis der Akkord um 60 dB gefallen ist",
        ),
        fluss(
            "bright",
            [0.0, 1.0, 0.6],
            "Helle: 0 dumpf wie Holz, 1 hell wie Metall",
        ),
        fluss(
            "detuneCents",
            [0.0, 30.0, 4.0],
            "wie weit linke und rechte Saiten auseinanderliegen, in Cent; mehr schwebt",
        ),
        fluss(
            "width",
            [0.0, 1.0, 0.5],
            "wie weit die Saiten zwischen links und rechts verteilt sind",
        ),
    ],
    wahlen: &[
        Spurwahl {
            name: "root",
            werte: &[
                "c", "cis", "d", "dis", "e", "f", "fis", "g", "gis", "a", "ais", "h",
            ],
            hilfe: "Grundton des Akkords; am besten der Grundton des Stuecks",
        },
        Spurwahl {
            name: "chord",
            werte: &["minor", "major", "fifth", "octaves", "fourth", "minor7"],
            hilfe: "Toene ueber dem Grundton",
        },
    ],
};

pub const DICHTE: Spurtafel = Spurtafel {
    art: "density",
    wort: "Dichte",
    mix: 1.0,
    agent_mix: 1.0,
    hilfe: "Hebt nur das Leise in Tiefen, Mitten und Hoehen, Spitzen bleiben: Fahnen, Hats und Raum kommen nach vorn, ohne dass es lauter knallt. Der Ton kommt 0,3 ms spaeter.",
    regler: &[
        fluss(
            "amount",
            [0.0, 1.0, 0.5],
            "Staerke: bei 1 steigt Leises um bis zu 18 dB, bei 0 aendert sich nichts",
        ),
        oktaven(
            "speed",
            [0.25, 4.0, 1.0],
            "Tempo: wie schnell nach einem Schlag das Leise hochkommt; ab 2 atmet es hoerbar",
        ),
        fluss(
            "lowLift",
            [0.0, 1.0, 0.0],
            "wie viel davon die Tiefen unter 200 Hz bekommen; bei 0 bleiben Kick und Bass stehen",
        ),
        fluss(
            "highLift",
            [0.0, 1.0, 1.0],
            "wie viel davon die Hoehen ueber 2,5 kHz bekommen",
        ),
    ],
    wahlen: &[],
};

/// Die Tafel zum Namen im Projekt; `None` für die Arten mit eigenem Vertrag.
pub fn tafel(art: &str) -> Option<&'static Spurtafel> {
    TAFELN.iter().find(|t| t.art == art).copied()
}

/// Ein Regler nach seinem Namen, gleich welcher Art er gehört.
pub fn regler_nach_name(name: &str) -> Option<&'static Spurregler> {
    TAFELN.iter().find_map(|t| t.regler(name))
}

impl Spurtafel {
    pub fn regler(&self, name: &str) -> Option<&'static Spurregler> {
        self.regler.iter().find(|r| r.name == name)
    }
}
