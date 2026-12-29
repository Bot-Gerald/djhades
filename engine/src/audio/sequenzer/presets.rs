//! Die Klangpalette: benannte Presets über die gebauten Instrumente.
//!
//! Echtzeit-Zone, aber ohne eigenen DSP. Was hier steht, ist eine
//! konstante Tafel und reine Mathematik: keine Allokation, kein Lock, kein
//! I/O, kein Panic-Pfad. Gelesen wird sie im Steuer-Pfad; in den Callback
//! geht nur, was die Engine ohnehin kennt — [`Klangart`] und ihre drei
//! sichtbaren Regler.
//!
//! Die Kennungen bleiben fest: Eine umbenannte Kennung
//!
//! wäre ein stiller Verlust in jeder Datei, die sie schon trägt.

use super::klang::{KlangParam, Klangart};

pub const MAKRO_ZAHL: usize = 5;

/// Der kleinste Stimmenpegel, den das Makro `Ausgangspegel` einstellt.
///
/// Nicht −60 dB wie [`super::STIMME_MIN_DB`]. Der Stimmenregler geht
/// bis zur Stille; ein *Preset* soll aber klingen, und ein Preset, das bei
/// Makrowert 0 stumm wäre, sähe wie ein Fehler aus. −30 dB ist leise und
/// hörbar.
pub const PEGEL_MIN_DB: f32 = -30.0;
/// Und der grösste — derselbe Deckel wie beim Stimmenregler.
pub const PEGEL_MAX_DB: f32 = super::STIMME_MAX_DB;

/// Welches der fünf Makros gemeint ist.
///
/// Namen und keine Nummern auf der Leitung, aus demselben Grund wie bei
/// [`Klangart`]: Ein Index ist eine Adresse, die beim nächsten Einschub
/// verrutscht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Makro {
    Laenge,
    /// Wo er liegt — nur bei Klängen ohne gespielte Note.
    Tonhoehe,
    Bewegung,
    Drive,
    /// Der Stimmenpegel, mit dem das Preset in die Mischung geht.
    Ausgangspegel,
}

impl Makro {
    /// Alle fünf, in der Reihenfolge, in der sie auf der Leitung stehen.
    pub const ALLE: [Makro; MAKRO_ZAHL] = [
        Makro::Laenge,
        Makro::Tonhoehe,
        Makro::Bewegung,
        Makro::Drive,
        Makro::Ausgangspegel,
    ];

    /// Der Platz dieses Makros im Feld eines Presets.
    pub fn index(self) -> usize {
        match self {
            Makro::Laenge => 0,
            Makro::Tonhoehe => 1,
            Makro::Bewegung => 2,
            Makro::Drive => 3,
            Makro::Ausgangspegel => 4,
        }
    }

    // Kein `von_name`. Auf der Leitung stehen die fünf Makros als Feld in fester
    // Reihenfolge (`makros: [0.4, 0.5, 0, 0.2, 0.7]`), nicht als Name-Wert-Paare: Sie
    // werden immer gemeinsam gesetzt, und fünf Namen je Befehl wären fünf
    // Gelegenheiten für einen Tippfehler.

    /// Alle Namen auf der Leitung, in der Reihenfolge des Feldes.
    ///
    /// Ein Feld und keine Methode `name()`: Gebraucht werden sie nur
    /// gemeinsam — die Oberflaeche beschriftet fuenf Regler auf einmal.
    pub const NAMEN: [&'static str; MAKRO_ZAHL] =
        ["laenge", "tonhoehe", "bewegung", "drive", "ausgangspegel"];
}

/// Ein benanntes Preset.
///
/// Eine Kennung wird nur mit Rückweg umbenannt. Sie steht in gespeicherten
/// Mustern und in Projektdateien; ein neuer Name dort wäre ohne Rückweg ein stiller
/// Verlust.
#[derive(Debug, Clone, Copy)]
pub struct Preset {
    /// Stabile Kennung, kleingeschrieben, ohne Umlaut.
    pub id: &'static str,
    pub name: &'static str,
    /// Die Schublade darüber, wie die Oberfläche sie gruppiert.
    pub gruppe: &'static str,
    /// Welches Instrument klingt.
    pub art: Klangart,
    /// Die Werte der sichtbaren Regler, in der Reihenfolge von
    /// [`Klangart::regler`]. Ein Klang mit zwei Reglern lässt den dritten
    /// Platz liegen.
    ///
    /// Werte und nicht Makrostellungen.
    pub werte: [f32; 3],
    /// Der Stimmenpegel in Dezibel, nach Lautheit je Rolle gemessen.
    pub pegel_db: f32,
}

/// Der Bereich, den ein Makro bei dieser Klangart überstreicht.
///
/// `None` heisst: Dieser Klang kennt das Makro nicht. Die Abbildung ist
/// linear zwischen `von` und `bis`; das Instrument rastet und klemmt danach
/// noch einmal selbst ([`KlangParam::kanonisch`]).
pub fn abbildung(art: Klangart, makro: Makro) -> Option<(KlangParam, f32, f32)> {
    // Der Ausgangspegel gehört keinem Klang — er ist der Stimmenpegel.
    if makro == Makro::Ausgangspegel {
        return None;
    }
    match art {
        Klangart::Kick
        | Klangart::Snare
        | Klangart::HiHat
        | Klangart::Clap
        | Klangart::Tom
        | Klangart::Rim
        | Klangart::Cowbell
        | Klangart::MetalHat
        | Klangart::Noise => match makro {
            Makro::Laenge => Some((KlangParam::Dauer, 0.25, 4.0)),
            Makro::Tonhoehe => Some((KlangParam::Ton, -12.0, 12.0)),
            Makro::Drive => Some((KlangParam::Druck, 0.0, 1.0)),
            _ => None,
        },
        Klangart::Bass => match makro {
            Makro::Laenge => Some((KlangParam::Dauer, 0.25, 4.0)),
            Makro::Drive => Some((KlangParam::Druck, 0.0, 1.0)),
            _ => None,
        },
        Klangart::Sub => match makro {
            Makro::Laenge => Some((KlangParam::Tiefe, 0.05, 2.0)),
            Makro::Bewegung => Some((KlangParam::Oktave, 0.0, 1.0)),
            _ => None,
        },
        Klangart::Acid => match makro {
            Makro::Laenge => Some((KlangParam::Abfall, 0.02, 2.0)),
            Makro::Bewegung => Some((KlangParam::Guete, 0.7, 8.0)),
            Makro::Drive => Some((KlangParam::Hoehe, 0.0, 8.0)),
            _ => None,
        },
        Klangart::EPiano => match makro {
            Makro::Laenge => Some((KlangParam::Abklingen, 0.01, 1.0)),
            Makro::Bewegung => Some((KlangParam::Verhaeltnis, 0.5, 3.0)),
            Makro::Drive => Some((KlangParam::Anschlag, 0.0, 12.0)),
            _ => None,
        },
        Klangart::Pad | Klangart::Lead => match makro {
            Makro::Laenge => Some((KlangParam::Ausklang, 0.05, 3.0)),
            Makro::Bewegung => Some((KlangParam::Spreizung, 0.0, 1.0)),
            Makro::Drive => Some((KlangParam::Stimmen, 3.0, 7.0)),
            _ => None,
        },
        Klangart::Pluck => match makro {
            Makro::Laenge => Some((KlangParam::Daempfung, 0.1, 4.0)),
            Makro::Drive => Some((KlangParam::Haerte, 0.0, 1.0)),
            _ => None,
        },
        // Gerätestimmen haben eigene Parameter und keine Makros.
        Klangart::Stumm | Klangart::Geraet(_) => None,
    }
}

/// Der Stimmenpegel in Dezibel zu einem Makrowert.
pub fn pegel_db(makro_wert: f32) -> f32 {
    let m = if makro_wert.is_finite() {
        makro_wert.clamp(0.0, 1.0)
    } else {
        0.0
    };
    PEGEL_MIN_DB + m * (PEGEL_MAX_DB - PEGEL_MIN_DB)
}

/// Und zurück: welcher Makrowert zu diesem Pegel gehört.
pub fn pegel_makro(db: f32) -> f32 {
    if !db.is_finite() {
        return 0.0;
    }
    ((db - PEGEL_MIN_DB) / (PEGEL_MAX_DB - PEGEL_MIN_DB)).clamp(0.0, 1.0)
}

impl Preset {
    /// Die fünf Makrostellungen dieses Presets, je 0…1.
    ///
    /// Gerechnet und nicht gespeichert: Die Werte sind die Wahrheit, die
    /// Stellung ist ihre Division. Ein Makro, das dieser Klang nicht kennt,
    /// steht auf 0 — die Oberfläche zeigt es dann gar nicht erst.
    pub fn makros(&self) -> [f32; MAKRO_ZAHL] {
        std::array::from_fn(|i| {
            let m = Makro::ALLE[i];
            if m == Makro::Ausgangspegel {
                return pegel_makro(self.pegel_db);
            }
            let Some((param, von, bis)) = abbildung(self.art, m) else {
                return 0.0;
            };
            let Some(platz) = self.art.regler().iter().position(|&p| p == param) else {
                return 0.0;
            };
            let Some(&wert) = self.werte.get(platz) else {
                return 0.0;
            };
            ((wert - von) / (bis - von)).clamp(0.0, 1.0)
        })
    }

    /// Die Reglerwerte, wie sie der Audiobefehl `KlangSatz` erwartet —
    /// kanonisiert, also geklemmt und gerastet wie im Instrument.
    pub fn regler(&self) -> [f32; 3] {
        let mut werte = [0.0f32; 3];
        for (platz, param) in self.art.regler().iter().copied().enumerate() {
            let (Some(ziel), Some(&roh)) = (werte.get_mut(platz), self.werte.get(platz)) else {
                break;
            };
            *ziel = param.kanonisch(roh);
        }
        werte
    }

    /// Dasselbe, aber mit einem von aussen gesetzten Makrosatz.
    ///
    /// Der Weg, den ein gedrehter Makroregler nimmt: Das Preset bleibt das
    /// Preset, nur seine fünf Stellungen kommen von der Oberfläche.
    pub fn regler_aus_makros(&self, makros: &[f32; MAKRO_ZAHL]) -> [f32; 3] {
        let mut werte = self.regler();
        for m in Makro::ALLE {
            let Some((param, von, bis)) = abbildung(self.art, m) else {
                continue;
            };
            let Some(platz) = self.art.regler().iter().position(|&p| p == param) else {
                continue;
            };
            let Some(ziel) = werte.get_mut(platz) else {
                continue;
            };
            let stellung = makros[m.index()].clamp(0.0, 1.0);
            *ziel = param.kanonisch(von + stellung * (bis - von));
        }
        werte
    }
}

/// Die Palette.
pub const PRESETS: &[Preset] = &[
    // ── Drums · Kick ────────────────────────────────────────────────────
    Preset {
        id: "kick-kurz",
        name: "Kick kurz",
        gruppe: "Drums · Kick",
        art: Klangart::Kick,
        werte: [0.0, 0.5, 0.1],
        pegel_db: 4.7,
    },
    Preset {
        id: "kick-tief",
        name: "Kick tief",
        gruppe: "Drums · Kick",
        art: Klangart::Kick,
        werte: [-5.0, 1.6, 0.25],
        pegel_db: 3.1,
    },
    Preset {
        id: "kick-hart",
        name: "Hard Kick",
        gruppe: "Drums · Kick",
        art: Klangart::Kick,
        werte: [-2.0, 0.85, 0.85],
        pegel_db: 3.35,
    },
    // ── Drums · Snare ───────────────────────────────────────────────────
    Preset {
        id: "snare-kurz",
        name: "Snare kurz",
        gruppe: "Drums · Snare",
        art: Klangart::Snare,
        werte: [2.0, 0.55, 0.2],
        pegel_db: 3.5,
    },
    Preset {
        id: "snare-hart",
        name: "Snare hart",
        gruppe: "Drums · Snare",
        art: Klangart::Snare,
        werte: [-1.0, 1.3, 0.75],
        pegel_db: -2.9,
    },
    // ── Drums · HiHat ───────────────────────────────────────────────────
    Preset {
        id: "hat-geschlossen",
        name: "Hat geschlossen",
        gruppe: "Drums · HiHat",
        art: Klangart::HiHat,
        werte: [2.0, 0.3, 0.0],
        pegel_db: 5.7,
    },
    Preset {
        id: "hat-lang",
        name: "Hat lang",
        gruppe: "Drums · HiHat",
        art: Klangart::HiHat,
        werte: [-2.0, 3.5, 0.2],
        pegel_db: -7.8,
    },
    // ── Drums · Clap ────────────────────────────────────────────────────
    Preset {
        id: "clap-trocken",
        name: "Clap trocken",
        gruppe: "Drums · Clap",
        art: Klangart::Clap,
        werte: [1.0, 0.6, 0.4],
        pegel_db: 5.5,
    },
    Preset {
        id: "clap-hart",
        name: "Clap hart",
        gruppe: "Drums · Clap",
        art: Klangart::Clap,
        werte: [-2.0, 1.4, 0.7],
        pegel_db: 2.2,
    },
    // ── Percussion ──────────────────────────────────────────────────────
    Preset {
        id: "tom-tief",
        name: "Tom tief",
        gruppe: "Percussion · Tom",
        art: Klangart::Tom,
        werte: [-7.0, 1.8, 0.2],
        pegel_db: -5.62,
    },
    Preset {
        id: "tom-kurz",
        name: "Tom kurz",
        gruppe: "Percussion · Tom",
        art: Klangart::Tom,
        werte: [4.0, 0.5, 0.45],
        pegel_db: -5.76,
    },
    Preset {
        id: "rim-hell",
        name: "Rim hell",
        gruppe: "Percussion · Rim",
        art: Klangart::Rim,
        werte: [7.0, 0.55, 0.15],
        pegel_db: -2.4,
    },
    Preset {
        id: "rim-tief",
        name: "Rim tief",
        gruppe: "Percussion · Rim",
        art: Klangart::Rim,
        werte: [-6.0, 1.6, 0.55],
        pegel_db: -7.1,
    },
    Preset {
        id: "cowbell-kurz",
        name: "Cowbell kurz",
        gruppe: "Percussion · Cowbell",
        art: Klangart::Cowbell,
        werte: [3.0, 0.5, 0.15],
        pegel_db: -1.5,
    },
    Preset {
        id: "cowbell-tief",
        name: "Cowbell tief",
        gruppe: "Percussion · Cowbell",
        art: Klangart::Cowbell,
        werte: [-7.0, 1.8, 0.5],
        pegel_db: -7.8,
    },
    Preset {
        id: "metalhat-kurz",
        name: "Metal Hat kurz",
        gruppe: "Percussion · Metall",
        art: Klangart::MetalHat,
        werte: [4.0, 0.4, 0.2],
        pegel_db: 4.4,
    },
    Preset {
        id: "metalhat-lang",
        name: "Metal Hat lang",
        gruppe: "Percussion · Metall",
        art: Klangart::MetalHat,
        werte: [-4.0, 2.5, 0.55],
        pegel_db: -8.7,
    },
    // ── FX · Rauschen ───────────────────────────────────────────────────
    Preset {
        id: "noise-kurz",
        name: "Noise kurz",
        gruppe: "FX · Rauschen",
        art: Klangart::Noise,
        werte: [4.0, 0.3, 0.25],
        pegel_db: 2.3,
    },
    Preset {
        id: "noise-lang",
        name: "Noise lang",
        gruppe: "FX · Rauschen",
        art: Klangart::Noise,
        werte: [-5.0, 3.5, 0.65],
        pegel_db: -7.1,
    },
    // ── Bass ────────────────────────────────────────────────────────────
    Preset {
        id: "bass-trocken",
        name: "Bass trocken",
        gruppe: "Bass · Sägezahn",
        art: Klangart::Bass,
        werte: [0.4, 0.1, 0.0],
        pegel_db: 4.2,
    },
    Preset {
        id: "bass-druck",
        name: "Bass mit Druck",
        gruppe: "Bass · Sägezahn",
        art: Klangart::Bass,
        werte: [1.4, 0.7, 0.0],
        pegel_db: 2.4,
    },
    Preset {
        id: "sub-kurz",
        name: "Sub kurz",
        gruppe: "Bass · Sub",
        art: Klangart::Sub,
        werte: [0.25, 0.0, 0.0],
        pegel_db: 5.0,
    },
    Preset {
        id: "sub-rund",
        name: "Sub rund",
        gruppe: "Bass · Sub",
        art: Klangart::Sub,
        werte: [0.55, 0.1, 0.0],
        pegel_db: 2.0,
    },
    Preset {
        id: "sub-oktave",
        name: "Sub + Oktave",
        gruppe: "Bass · Sub",
        art: Klangart::Sub,
        werte: [0.4, 0.65, 0.0],
        pegel_db: 5.0,
    },
    // ── Acid ────────────────────────────────────────────────────────────
    Preset {
        id: "acid-kurz",
        name: "Acid kurz",
        gruppe: "Bass · Acid",
        art: Klangart::Acid,
        werte: [5.5, 0.08, 4.0],
        pegel_db: 2.3,
    },
    Preset {
        id: "acid-scharf",
        name: "Acid scharf",
        gruppe: "Bass · Acid",
        art: Klangart::Acid,
        werte: [8.0, 0.16, 7.0],
        pegel_db: 1.7,
    },
    Preset {
        id: "acid-dunkel",
        name: "Acid dunkel",
        gruppe: "Bass · Acid",
        art: Klangart::Acid,
        werte: [1.5, 0.45, 2.5],
        pegel_db: 3.1,
    },
    Preset {
        id: "acid-lang",
        name: "Acid lang",
        gruppe: "Bass · Acid",
        art: Klangart::Acid,
        werte: [6.0, 0.75, 5.0],
        pegel_db: 2.6,
    },
    // ── Stabs · FM ──────────────────────────────────────────────────────
    Preset {
        id: "fm-metall",
        name: "FM Metall",
        gruppe: "Stabs · FM",
        art: Klangart::EPiano,
        werte: [3.0, 9.0, 0.08],
        pegel_db: -3.2,
    },
    Preset {
        id: "fm-stab",
        name: "FM Stab",
        gruppe: "Stabs · FM",
        art: Klangart::EPiano,
        werte: [2.0, 6.0, 0.04],
        pegel_db: -4.4,
    },
    Preset {
        id: "fm-glocke",
        name: "FM Glocke",
        gruppe: "Stabs · FM",
        art: Klangart::EPiano,
        werte: [0.666_666_7, 3.0, 0.35],
        pegel_db: -2.8,
    },
    // ── Flächen und Leads ───────────────────────────────────────────────
    Preset {
        id: "pad-eng",
        name: "Pad eng",
        gruppe: "Flächen · Pad",
        art: Klangart::Pad,
        werte: [3.0, 0.12, 0.65],
        pegel_db: -17.4,
    },
    Preset {
        id: "pad-verstimmt",
        name: "Pad verstimmt",
        gruppe: "Flächen · Pad",
        art: Klangart::Pad,
        werte: [7.0, 0.8, 1.8],
        pegel_db: -16.4,
    },
    Preset {
        id: "lead-kurz",
        name: "Lead kurz",
        gruppe: "Leads · Sägezahn",
        art: Klangart::Lead,
        werte: [3.0, 0.15, 0.07],
        pegel_db: -1.4,
    },
    Preset {
        id: "lead-rau",
        name: "Lead rau",
        gruppe: "Leads · Sägezahn",
        art: Klangart::Lead,
        werte: [7.0, 0.65, 0.18],
        // −3,15 und nicht −3,14: Clippy haelt 3,14 fuer eine verunglueckte
        // Kreiszahl (`approx_constant`) und weist sie ab. Die Messung sagt
        // −3,14; das Hundertstel liegt weit innerhalb der Toleranz von 2 dB.
        pegel_db: 1.0,
    },
    Preset {
        id: "lead-verstimmt",
        name: "Lead verstimmt",
        gruppe: "Leads · Sägezahn",
        art: Klangart::Lead,
        werte: [7.0, 0.9, 0.5],
        pegel_db: -0.5,
    },
    // ── Stabs · Saite ───────────────────────────────────────────────────
    Preset {
        id: "pluck-kurz",
        name: "Pluck kurz",
        gruppe: "Stabs · Saite",
        art: Klangart::Pluck,
        werte: [0.25, 0.8, 0.0],
        pegel_db: 6.0,
    },
    Preset {
        id: "pluck-dunkel",
        name: "Pluck dunkel",
        gruppe: "Stabs · Saite",
        art: Klangart::Pluck,
        werte: [0.65, 0.15, 0.0],
        pegel_db: 1.0,
    },
    Preset {
        id: "pluck-hell",
        name: "Pluck hell",
        gruppe: "Stabs · Saite",
        art: Klangart::Pluck,
        werte: [2.4, 1.0, 0.0],
        pegel_db: 1.7,
    },
    // Dieselbe Kick, sieben Halbtöne tiefer und mit der längsten Fahne, die der
    // Dauerregler hergibt: der Rumble unter dem Beat.
    Preset {
        id: "rumble",
        name: "Rumble",
        gruppe: "Bass · Rumble",
        art: Klangart::Kick,
        werte: [-7.0, 4.0, 0.6],
        pegel_db: 0.5,
    },
    // Drei Sägezähne, eng verstimmt, kurzer Ausklang: die schmale Schwebung (die
    // frühere Kennung steht in FRUEHERE_IDS).
    Preset {
        id: "schwebung-eng",
        name: "Schwebung eng",
        gruppe: "Bass · Schwebung",
        art: Klangart::Lead,
        werte: [3.0, 0.2, 0.45],
        pegel_db: -3.0,
    },
    // Sieben Sägezähne, weit verstimmt, langsamer Anstieg: der
    // Bewegungsbass. `Pad` und nicht `Lead` — der Anstieg ist die Bewegung.
    Preset {
        id: "schwebung-breit",
        name: "Schwebung breit",
        gruppe: "Bass · Schwebung",
        art: Klangart::Pad,
        werte: [7.0, 0.75, 1.2],
        pegel_db: -2.2,
    },
    // Sieben Sägezähne, Ausklang 0,18 s: der kurze harte Stab.
    Preset {
        id: "stab-hart",
        name: "Stab hart",
        gruppe: "Stabs · Sägezahn",
        art: Klangart::Lead,
        werte: [7.0, 0.35, 0.18],
        pegel_db: 0.1,
    },
    // Ringmodulierte Sinuspaare durch Band- und Hochpass, längste Fahne.
    Preset {
        id: "ride-metall",
        name: "Ride metallisch",
        gruppe: "Percussion · Metall",
        art: Klangart::MetalHat,
        werte: [-3.0, 4.0, 0.15],
        pegel_db: -3.6,
    },
    Preset {
        id: "fx-abgang",
        name: "Noise-Abgang",
        gruppe: "FX · Übergang",
        art: Klangart::Noise,
        werte: [0.0, 4.0, 0.25],
        pegel_db: -5.83,
    },
    // Dasselbe kurz und hell: der Aufsetzer auf der Eins.
    Preset {
        id: "fx-aufsetzer",
        name: "Noise-Aufsetzer",
        gruppe: "FX · Übergang",
        art: Klangart::Noise,
        werte: [9.0, 0.6, 0.5],
        pegel_db: -3.1,
    },
];

/// Das Preset zu einer Kennung — `None`, wenn es sie nicht gibt. Eine
/// frühere Kennung ([`FRUEHERE_IDS`]) findet den umbenannten Eintrag; wer
/// dessen `id` weiterträgt, schreibt die heutige.
///
/// `None` und nicht die erste Kick: Ein Tippfehler auf der Leitung soll
/// eine Absage bekommen, keinen fremden Klang.
pub fn von_id(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id).or_else(|| {
        let abdruck = super::geraete::fingerabdruck(id);
        let heute = FRUEHERE_IDS.iter().find(|(f, _)| *f == abdruck)?.1;
        PRESETS.iter().find(|p| p.id == heute)
    })
}

/// Frühere Kennungen umbenannter Einträge. Ein Muster oder Projekt mit der alten
/// Kennung bekommt den umbenannten Klang, und die Engine meldet danach die heutige
/// Kennung.
pub const FRUEHERE_IDS: [(u32, &str); 2] = [
    (0x306F_4F0A, "schwebung-eng"),
    (0x2E07_A964, "schwebung-breit"),
];

/// Die Fingerabdrücke der früheren Kennungen eines Eintrags als acht kleine
/// Hexziffern (Feld `frueher` im Ereignis `presets`); leer für fast alle.
/// Alloziert: nur im Steuerpfad.
pub fn frueher(id: &str) -> Vec<String> {
    FRUEHERE_IDS
        .iter()
        .filter(|(_, heute)| *heute == id)
        .map(|(abdruck, _)| format!("{abdruck:08x}"))
        .collect()
}

/// Alle Kennungen, mit Komma verbunden — für Meldungen. Alloziert.
pub fn erlaubte_ids() -> String {
    PRESETS.iter().map(|p| p.id).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::lautheit::Lautheitsmesser;
    use crate::audio::{Sequenzer, Stimme, StimmenModus, stimme_faktor};

    const FS: f32 = 48_000.0;

    /// Eine leere Verzoegerungsleitung für den Pluck — die übrigen Klänge
    /// nehmen sie entgegen und rühren sie nie an.
    fn leitung() -> Box<super::super::pluck::Leitung> {
        match vec![0.0f32; super::super::pluck::PLUCK_LEITUNG]
            .into_boxed_slice()
            .try_into()
        {
            Ok(k) => k,
            Err(_) => unreachable!(),
        }
    }

    /// `werte` sind die Reglerwerte; ohne eigene gilt der Satz des Presets.
    fn rendere_mit(p: &Preset, werte: [f32; 3], sekunden: f32) -> Vec<f32> {
        let mut z = super::super::klang::Klangzustand::neu(p.art, FS);
        for (param, wert) in p.art.regler().iter().copied().zip(werte) {
            z.setze_param(param, wert);
        }
        let mut l = leitung();
        // MIDI 36 (C2) — die Vorgabe aller melodischen Stimmen.
        z.anschlag(36, 0, 1.0, &mut l);
        let gesamt = (FS * sekunden) as usize;
        let mut werte = Vec::with_capacity(gesamt);
        let mut rest = gesamt;
        while rest > 0 {
            let block = rest.min(480);
            for _ in 0..block {
                werte.push(z.naechstes(&mut l));
            }
            z.saeubere();
            rest -= block;
        }
        werte
    }

    fn rendere(p: &Preset, sekunden: f32) -> Vec<f32> {
        rendere_mit(p, p.regler(), sekunden)
    }

    fn spitze(w: &[f32]) -> f32 {
        w.iter().fold(0.0f32, |m, &x| m.max(x.abs()))
    }

    fn dbfs(x: f32) -> f32 {
        if x <= 0.0 { -120.0 } else { 20.0 * x.log10() }
    }

    fn abklingzeit(w: &[f32]) -> f32 {
        let schwelle = spitze(w) * 0.01;
        let letztes = w
            .iter()
            .rposition(|x| x.abs() > schwelle)
            .map_or(0, |i| i + 1);
        letztes as f32 / FS
    }

    /// Der spektrale Schwerpunkt in Hertz, über eine eigene DFT auf einem
    /// Hann-Fenster.
    ///
    /// Eine eigene Messung und kein Griff in `analyze::fft` — dasselbe
    /// Argument wie bei `instrumente.rs`: das Modul dort ist privat, und es
    /// aufzumachen, nur damit ein Test hineinsieht, hiesse die Sichtbarkeit
    /// nach dem Test zu richten.
    fn schwerpunkt_hz(w: &[f32]) -> f32 {
        // 2048 Punkte bei 48 kHz sind 23,4 Hz Auflösung — fein genug für
        // eine Schwelle von 200 Hz.
        const N: usize = 2048;
        let n = w.len().min(N);
        if n < 64 {
            return 0.0;
        }
        let mut oben = 0.0f64;
        let mut unten = 0.0f64;
        // Jede vierte Linie: Der Schwerpunkt ist ein Mittelwert, keine
        // Analyse — und eine DFT von Hand ist teuer genug.
        let mut k = 1usize;
        while k < n / 2 {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &x) in w.iter().take(n).enumerate() {
                // Hann-Fenster — ohne es leckt der Sprung am Rand über das
                // ganze Spektrum und hebt den Schwerpunkt jedes Signals an.
                let fenster =
                    0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (n as f64 - 1.0)).cos();
                let winkel = std::f64::consts::TAU * (k * i) as f64 / n as f64;
                let a = f64::from(x) * fenster;
                re += a * winkel.cos();
                im -= a * winkel.sin();
            }
            let betrag = (re * re + im * im).sqrt();
            let hz = k as f64 * f64::from(FS) / n as f64;
            oben += betrag * hz;
            unten += betrag;
            k += 4;
        }
        if unten <= 0.0 {
            0.0
        } else {
            (oben / unten) as f32
        }
    }

    /// Jede Kennung kommt genau einmal vor — sonst fände [`von_id`] die
    /// falsche.
    #[test]
    fn presets_haben_eindeutige_kennungen() {
        for (i, p) in PRESETS.iter().enumerate() {
            assert!(
                !p.id.is_empty() && p.id.is_ascii(),
                "{}: eine Kennung muss ASCII und nicht leer sein",
                p.id
            );
            assert_ne!(p.art, Klangart::Stumm, "{}: ein Preset ohne Klang", p.id);
            for q in PRESETS.iter().skip(i + 1) {
                assert_ne!(p.id, q.id, "die Kennung {} steht zweimal", p.id);
            }
        }
        assert!(von_id("kick-hart").is_some());
        // Kontrolle: ein erfundener Name findet nichts.
        assert!(von_id("kick-haart").is_none());
    }

    /// Keine Kennung geht verloren.
    ///
    /// Wer eine davon umbenennt, bricht jedes Muster, das sie trägt — und bemerkt es
    /// erst, wenn jemand das Muster lädt.
    #[test]
    fn die_alten_kennungen_bleiben() {
        for id in [
            "kick-kurz",
            "kick-tief",
            "kick-hart",
            "snare-kurz",
            "snare-hart",
            "hat-geschlossen",
            "hat-lang",
            "clap-trocken",
            "clap-hart",
            "tom-tief",
            "tom-kurz",
            "rim-hell",
            "rim-tief",
            "cowbell-kurz",
            "cowbell-tief",
            "metalhat-kurz",
            "metalhat-lang",
            "noise-kurz",
            "noise-lang",
            "bass-trocken",
            "bass-druck",
            "sub-kurz",
            "sub-rund",
            "sub-oktave",
            "acid-kurz",
            "acid-scharf",
            "acid-dunkel",
            "acid-lang",
            "fm-metall",
            "fm-stab",
            "fm-glocke",
            "pad-eng",
            "pad-verstimmt",
            "lead-kurz",
            "lead-rau",
            "lead-verstimmt",
            "pluck-kurz",
            "pluck-dunkel",
            "pluck-hell",
        ] {
            assert!(von_id(id).is_some(), "die alte Kennung {id} fehlt");
        }
    }

    #[test]
    fn die_palette_ist_vollstaendig() {
        let kicks = PRESETS
            .iter()
            .filter(|p| p.art == Klangart::Kick && p.gruppe.contains("Kick"))
            .count();
        assert!(kicks >= 3, "zu wenige Kicks: {kicks}");
        for id in [
            "rumble",
            "sub-kurz",
            "schwebung-eng",
            "schwebung-breit",
            "acid-scharf",
            "stab-hart",
            "ride-metall",
            "fx-abgang",
        ] {
            assert!(von_id(id).is_some(), "{id} fehlt");
        }
        // Zwei Schwebungsbässe: verschiedene Kennungen, verschiedene Einstellung.
        let a = von_id("schwebung-eng").expect("schwebung-eng");
        let b = von_id("schwebung-breit").expect("schwebung-breit");
        assert_ne!(
            a.regler(),
            b.regler(),
            "die zwei Schwebungsbässe sind identisch"
        );
        // Und vollstaendige Drum-Bausteine: jede Percussionart kommt vor.
        for art in [
            Klangart::Kick,
            Klangart::Snare,
            Klangart::HiHat,
            Klangart::Clap,
            Klangart::Tom,
            Klangart::Rim,
            Klangart::Cowbell,
            Klangart::MetalHat,
            Klangart::Noise,
        ] {
            assert!(
                PRESETS.iter().any(|p| p.art == art),
                "kein Preset fuer {}",
                art.name()
            );
        }
    }

    /// Frühere Kennungen gelten als die heutigen.
    #[test]
    fn fruehere_kennungen_der_palette_gelten_als_die_heutigen() {
        let abdruck = super::super::geraete::fingerabdruck;
        for (alt, heute) in [
            ("reese-eng", "schwebung-eng"),
            ("reese-breit", "schwebung-breit"),
        ] {
            assert_eq!(von_id(alt).map(|p| p.id), Some(heute), "{alt}");
            assert_eq!(frueher(heute), vec![format!("{:08x}", abdruck(alt))]);
        }
        // Jeder Fingerabdruck zeigt auf einen Eintrag und trifft keine heutige Kennung.
        for (f, heute) in FRUEHERE_IDS {
            assert!(PRESETS.iter().any(|p| p.id == heute), "{heute} fehlt");
            assert!(PRESETS.iter().all(|p| abdruck(p.id) != f), "{f:08x}");
        }
        // Kontrolle: Eine unbekannte Kennung bleibt eine Absage, ein alter
        // Eintrag trägt kein `frueher`.
        assert!(von_id("schwebung-mittel").is_none());
        assert!(frueher("kick-hart").is_empty());
    }

    /// Jeder sichtbare Regler hängt an genau einem Makro.
    ///
    /// Die Zusicherung, auf der [`Preset::regler_aus_makros`] steht: Ein
    /// Regler ohne Makro wäre über die Makros nie erreichbar, und zwei
    /// Makros auf demselben Regler überschrieben einander je nach
    /// Reihenfolge.
    #[test]
    fn jeder_regler_haengt_an_einem_makro() {
        for art in Klangart::ALLE {
            for param in art.regler().iter().copied() {
                let treffer = Makro::ALLE
                    .into_iter()
                    .filter(|&m| matches!(abbildung(art, m), Some((p, _, _)) if p == param))
                    .count();
                assert_eq!(
                    treffer,
                    1,
                    "{}: {} haengt an {treffer} Makros",
                    art.name(),
                    param.name()
                );
            }
            for m in Makro::ALLE {
                if let Some((p, von, bis)) = abbildung(art, m) {
                    assert!(
                        art.regler().contains(&p),
                        "{}: Makro {} zeigt auf den fremden Regler {}",
                        art.name(),
                        Makro::NAMEN[m.index()],
                        p.name()
                    );
                    assert!(von.is_finite() && bis.is_finite() && von < bis);
                }
            }
        }
    }

    /// Die Namen und ihre Plaetze stehen fest — sie gehen ueber die Leitung.
    #[test]
    fn makronamen_stehen_fest() {
        assert_eq!(Makro::ALLE.len(), MAKRO_ZAHL);
        assert_eq!(Makro::NAMEN.len(), MAKRO_ZAHL);
        for name in Makro::NAMEN {
            assert!(name.is_ascii() && !name.is_empty(), "{name}");
        }
        for (i, m) in Makro::ALLE.iter().enumerate() {
            assert_eq!(
                m.index(),
                i,
                "der Platz von {} stimmt nicht",
                Makro::NAMEN[i]
            );
        }
    }

    /// Makros und Werte sind dieselbe Sache.
    ///
    /// Aus den Werten die Stellung, aus der Stellung wieder die Werte:
    /// Das muss zurückkommen, wo der Regler stufenlos ist — und bei den
    /// gerasteten (Stimmen, Verhältnis) auf die nächste Stufe.
    #[test]
    fn makros_und_werte_sind_dieselbe_sache() {
        for p in PRESETS {
            let zurueck = p.regler_aus_makros(&p.makros());
            for (i, param) in p.art.regler().iter().copied().enumerate() {
                let a = p.regler()[i];
                let b = zurueck[i];
                assert!(
                    (a - b).abs() <= 1e-4 * a.abs().max(1.0),
                    "{}: {} laeuft ueber die Makros auf {b} statt {a}",
                    p.id,
                    param.name()
                );
            }
        }
        // Kontrolle: Ein VERSTELLTES Makro muss ankommen — sonst bestuende
        // der Vergleich oben auch bei einer Abbildung, die gar nichts tut.
        let p = von_id("kick-kurz").expect("kick-kurz");
        let mut m = p.makros();
        m[Makro::Laenge.index()] = 1.0;
        let lang = p.regler_aus_makros(&m);
        assert_ne!(lang, p.regler(), "das Makro Laenge wirkt nicht");
    }

    /// Der Pegel bleibt im Bereich und geht hin und zurück.
    #[test]
    fn der_ausgangspegel_bleibt_im_bereich() {
        for m in [0.0f32, 0.25, 0.5, 0.8, 1.0] {
            let db = pegel_db(m);
            assert!((PEGEL_MIN_DB..=PEGEL_MAX_DB).contains(&db), "{m} -> {db}");
            assert!((pegel_makro(db) - m).abs() < 1e-5, "{m} -> {db} -> zurueck");
        }
        assert_eq!(pegel_db(f32::NAN), PEGEL_MIN_DB);
        assert_eq!(pegel_db(5.0), PEGEL_MAX_DB);
        assert_eq!(pegel_makro(f32::INFINITY), 0.0);
        for p in PRESETS {
            assert!(
                (super::super::STIMME_MIN_DB..=super::super::STIMME_MAX_DB).contains(&p.pegel_db),
                "{}: {} dB liegt ausserhalb des Stimmenreglers",
                p.id,
                p.pegel_db
            );
        }
    }

    /// Jedes Preset rendert eine Sekunde sauber.
    ///
    /// Kein NaN, kein Inf, und bei Ausgangspegel 0,8 keine Übersteuerung
    /// über 0 dBFS. Dazu: es klingt überhaupt — ein stilles Preset wäre ein
    /// Eintrag, der nichts tut.
    #[test]
    fn jedes_preset_rendert_eine_sekunde_ohne_uebersteuerung() {
        let pegel = stimme_faktor(pegel_db(0.8));
        for p in PRESETS {
            let w = rendere(p, 1.0);
            assert!(
                w.iter().all(|x| x.is_finite()),
                "{}: NaN oder Inf im Signal",
                p.id
            );
            let s = spitze(&w) * pegel;
            assert!(s < 1.0, "{}: uebersteuert mit {s}", p.id);
            assert!(s > 0.005, "{}: klingt gar nicht ({s})", p.id);
        }
    }

    /// In einer Rolle wechselt der Klang, nicht die Lautstärke.
    ///
    /// Jeder Schlag mit dem Pegel seines Presets über seine lautesten 400 ms: Kicks, Snares und Claps, Hats und so weiter
    /// liegen untereinander höchstens 4 LU auseinander. Bässe, Leads, Stabs und Flächen brauchen ihre Phrase.
    #[test]
    fn schlaege_sind_je_rolle_gleich_laut_und_bleiben_unter_der_decke() {
        const ROLLEN: [(&str, &[Klangart]); 7] = [
            ("Kick", &[Klangart::Kick]),
            ("Snare", &[Klangart::Snare, Klangart::Clap]),
            ("Hat", &[Klangart::HiHat, Klangart::MetalHat]),
            ("Tom", &[Klangart::Tom]),
            ("Rim", &[Klangart::Rim]),
            ("Glocke", &[Klangart::Cowbell]),
            ("Rauschen", &[Klangart::Noise]),
        ];
        let gemessen: Vec<(&Preset, f64, f32)> = PRESETS
            .iter()
            .map(|p| {
                let w = rendere(p, 2.0);
                let mut m = Lautheitsmesser::neu(FS as u32, 0);
                for x in &w {
                    m.schritt(*x, *x);
                }
                let laut = m.fertig().momentan_max_lufs.unwrap_or(-120.0);
                (p, laut, dbfs(spitze(&w)))
            })
            .collect();
        let spanne = |arten: &[Klangart], pegel: fn(&Preset, f32) -> f32| {
            let laut = gemessen
                .iter()
                .filter(|(p, ..)| arten.contains(&p.art))
                .map(|(p, laut, spitze)| laut + f64::from(pegel(p, *spitze)));
            let (leise, laut) = laut.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
            laut - leise
        };
        for (rolle, arten) in ROLLEN {
            let s = spanne(arten, |p, _| p.pegel_db);
            println!("{rolle}: {s:.1} LU");
            assert!(
                (0.0..=4.0).contains(&s),
                "{rolle}: {s:.1} LU zwischen dem lautesten und dem leisesten"
            );
        }
        assert!(spanne(ROLLEN[2].1, |_, spitze| -spitze) > 8.0, "Kontrolle");
        // Anschlag 100 liegt 2,08 dB unter dem vollen (20 · log10(100 / 127)).
        for (p, _, spitze) in &gemessen {
            let db = spitze + p.pegel_db - 2.08;
            assert!(db <= -6.0, "{}: {db:.2} dBFS", p.id);
        }
    }

    /// Die drei Kicks sind hörbar verschieden.
    ///
    /// Gefordert ist je Paar entweder mehr als 200 Hz Unterschied im
    /// spektralen Schwerpunkt oder mehr als 100 ms in der Abklingzeit.
    /// Gemessen wird beides.
    #[test]
    fn die_drei_kicks_sind_klar_verschieden() {
        let kicks: Vec<&Preset> = PRESETS
            .iter()
            .filter(|p| p.art == Klangart::Kick && p.gruppe.contains("Kick"))
            .collect();
        assert!(
            kicks.len() >= 3,
            "es braucht drei Kicks, es sind {}",
            kicks.len()
        );

        let gemessen: Vec<(&str, f32, f32)> = kicks
            .iter()
            .map(|p| {
                let w = rendere(p, 3.0);
                (p.id, schwerpunkt_hz(&w), abklingzeit(&w))
            })
            .collect();

        for (i, a) in gemessen.iter().enumerate() {
            for b in gemessen.iter().skip(i + 1) {
                let d_hz = (a.1 - b.1).abs();
                let d_s = (a.2 - b.2).abs();
                assert!(
                    d_hz > 200.0 || d_s > 0.1,
                    "{} und {} klingen gleich: {d_hz:.1} Hz, {:.0} ms",
                    a.0,
                    b.0,
                    d_s * 1000.0
                );
            }
        }

        // Die Kontrolle: Zweimal dasselbe Preset muss die Schwelle
        // reissen. Ohne sie bewiese die Schleife oben nur, dass zwei Zahlen
        // verschieden sind — das sind zwei zufaellige auch.
        let p = kicks[0];
        let eins = rendere(p, 3.0);
        let zwei = rendere(p, 3.0);
        let d_hz = (schwerpunkt_hz(&eins) - schwerpunkt_hz(&zwei)).abs();
        let d_s = (abklingzeit(&eins) - abklingzeit(&zwei)).abs();
        assert!(
            d_hz <= 200.0 && d_s <= 0.1,
            "die Messung misst nichts: dasselbe Preset gilt als verschieden ({d_hz} Hz, {d_s} s)"
        );
    }

    /// Drive ganz auf bleibt beschränkt.
    ///
    /// Alle fünf Drive-Wege (Kennlinie, Filterhüllkurve, Sägezahnzahl,
    /// FM-Index, Anschlagshärte) müssen bei 1,0 endlich und unter
    /// Vollaussteuerung bleiben — sonst wäre der Regler eine Falle.
    #[test]
    fn hoher_drive_bleibt_beschraenkt() {
        let mut gewirkt = 0;
        for p in PRESETS {
            let mut m = p.makros();
            m[Makro::Drive.index()] = 1.0;
            let voll = rendere_mit(p, p.regler_aus_makros(&m), 1.0);
            assert!(
                voll.iter().all(|x| x.is_finite()),
                "{}: Drive 1,0 entgleist",
                p.id
            );
            let s = spitze(&voll) * stimme_faktor(p.pegel_db);
            assert!(s < 1.0, "{}: Drive 1,0 uebersteuert mit {s}", p.id);

            if abbildung(p.art, Makro::Drive).is_none() {
                continue;
            }
            // Derselbe Klang einmal ganz ohne und einmal mit vollem Drive.
            let mut aus = m;
            aus[Makro::Drive.index()] = 0.0;
            let ohne = rendere_mit(p, p.regler_aus_makros(&aus), 0.5);
            let mit = rendere_mit(p, p.regler_aus_makros(&m), 0.5);
            if ohne != mit {
                gewirkt += 1;
            }
        }
        // Kontrolle: Wo ein Drive-Weg existiert, muss er auch wirken —
        // sonst bestuende der Test auch bei einem toten Regler.
        assert!(gewirkt >= 10, "nur {gewirkt} Presets reagieren auf Drive");
    }

    /// Ein Presetwechsel im Lauf klickt nicht.
    ///
    /// Ohne die Ausklangrampe in `Sequenzer::setze_klang` spränge das Signal von voller
    /// Amplitude auf null.
    #[test]
    fn ein_presetwechsel_im_lauf_klickt_nicht() {
        let alt = von_id("kick-tief").expect("kick-tief");
        let neu = von_id("acid-scharf").expect("acid-scharf");

        let mut seq = Sequenzer::neu(FS);
        let stimme = Stimme::Kick;
        let lege = |seq: &mut Sequenzer, p: &Preset| {
            seq.setze_klang(stimme, p.art);
            for (param, wert) in p.art.regler().iter().copied().zip(p.regler()) {
                seq.setze_klang_param(stimme, param, wert);
            }
        };

        lege(&mut seq, alt);
        seq.spiele_taste(stimme, 36, 1.0, 1);

        let mut werte = Vec::with_capacity(48_000);
        // Zwei Blöcke laufen lassen, dann auf der Blockgrenze wechseln.
        for _ in 0..2 {
            for _ in 0..480 {
                werte.push(seq.naechstes());
            }
            seq.saeubere();
        }
        let vor_dem_wechsel = werte
            .iter()
            .rev()
            .take(64)
            .fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(
            vor_dem_wechsel > 0.01,
            "Vorbedingung: die alte Stimme klingt gar nicht ({vor_dem_wechsel})"
        );

        lege(&mut seq, neu);
        for _ in 0..40 {
            for _ in 0..480 {
                werte.push(seq.naechstes());
            }
            seq.saeubere();
        }

        let groesster = werte
            .windows(2)
            .map(|p| (p[1] - p[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(
            groesster < 0.5,
            "der Presetwechsel klickt: groesster Sprung {groesster}"
        );
        assert!(werte.iter().all(|x| x.is_finite()));
    }

    /// Acht gleichzeitige Stimmen desselben Presets.
    ///
    /// Polyphonie über die Palette: acht Anschläge mit eigenen Instanznummern auf
    /// derselben Spur, alle endlich und zusammen unter Vollaussteuerung.
    #[test]
    fn acht_stimmen_desselben_presets_klingen_zusammen() {
        let p = von_id("schwebung-breit").expect("schwebung-breit");
        let mut seq = Sequenzer::neu(FS);
        let stimme = Stimme::Bass;
        seq.setze_spielweise(stimme, StimmenModus::Poly);
        seq.setze_klang(stimme, p.art);
        for (param, wert) in p.art.regler().iter().copied().zip(p.regler()) {
            seq.setze_klang_param(stimme, param, wert);
        }
        for i in 0..8u16 {
            seq.spiele_taste(stimme, 36 + (i as u8) * 2, 1.0, i + 1);
        }

        let mut werte = Vec::with_capacity(48_000);
        for _ in 0..100 {
            for _ in 0..480 {
                werte.push(seq.naechstes());
            }
            seq.saeubere();
        }
        assert!(
            werte.iter().all(|x| x.is_finite()),
            "acht Stimmen entgleisen"
        );
        let s = spitze(&werte);
        assert!(s > 0.02, "acht Stimmen sind still ({s})");
        assert!(s < 1.0, "acht Stimmen uebersteuern ({s})");
    }
}
