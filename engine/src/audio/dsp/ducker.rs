//! Ducker: Lautstärkeformer, vom Kick-Ereignis ausgelöst.
//!
//! Echtzeit-Zone. Kein Puffer, kein Haufen, `Copy`.
//!
//! Kein Kompressor und kein Pegeldetektor: Der Anschlag der Schlüsselspur (Kick) startet eine
//! gezeichnete Kurve `h` von 0 (offen) bis 1 (ganz geduckt) — framegenau, deterministisch,
//! unabhängig von der Blockgröße und gleich live wie offline. Eine [`Duckkurve`] je Sequenzer bedient
//! beliebig viele Ziele: je Spur und je Return ein [`DuckZiel`] mit eigener Tiefe,
//! Gewinn `g = 1 - T * h` mit `T = 1 - 10^(-depthDb/20)`.

use super::mixkern::{Glatt, Regler};

/// Die Reglertafel der Kurve (eine je Sequenzer). Zeiten gelten ab dem nächsten Anschlag. `duck.releaseMs` rechnet
/// der Steuerpfad aus dem Tempo: `0,45 * 60000 / bpm` (190 ms bei 142 BPM).
pub const DUCK_REGLER: [Regler; 5] = [
    Regler {
        kennung: "duck.attackMs",
        min: 0.5,
        max: 50.0,
        vorgabe: 2.0,
        einheit: "ms",
    },
    Regler {
        kennung: "duck.holdMs",
        min: 0.0,
        max: 200.0,
        vorgabe: 15.0,
        einheit: "ms",
    },
    Regler {
        kennung: "duck.releaseMs",
        min: 10.0,
        max: 1_000.0,
        vorgabe: 190.0,
        einheit: "ms",
    },
    Regler {
        kennung: "duck.curve",
        min: -1.0,
        max: 1.0,
        vorgabe: 0.3,
        einheit: "",
    },
    Regler {
        kennung: "duck.velocity",
        min: 0.0,
        max: 1.0,
        vorgabe: 0.0,
        einheit: "",
    },
];

/// Die Tiefe eines Ziels (je Spur, je Return). 0 heißt: nicht gerechnet, bitgleich.
pub const DUCK_TIEFE: Regler = Regler {
    kennung: "duck.depthDb",
    min: 0.0,
    max: 30.0,
    vorgabe: 0.0,
    einheit: "dB",
};

/// Die Länge eines Ziels (je Spur): ein Faktor auf Halten und Loslassen. 1 heißt: die gemeinsame Kurve, bitgleich.
pub const DUCK_LAENGE: Regler = Regler {
    kennung: "duck.length",
    min: 0.25,
    max: 4.0,
    vorgabe: 1.0,
    einheit: "×",
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Abschnitt {
    Ruhe,
    Attack,
    Hold,
    Release,
}

/// Vorgerechnete Form eines Durchgangs.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Form {
    attack_n: u32,
    hold_n: u32,
    release_n: u32,
    /// Krümmung des Release: 0 linear, sonst exponentiell mit `q` je Frame und Normierung `norm`.
    gekruemmt: bool,
    q: f32,
    norm: f32,
}

impl Form {
    fn rechne(fs: f32, attack_ms: f32, hold_ms: f32, release_ms: f32, kurve: f32) -> Self {
        let fs = f64::from(fs);
        let attack_n = ((f64::from(attack_ms) * 0.001 * fs).round() as u32).max(1);
        let hold_n = (f64::from(hold_ms) * 0.001 * fs).round() as u32;
        let release_n = ((f64::from(release_ms) * 0.001 * fs).round() as u32).max(1);
        let k = 6.0 * f64::from(kurve);
        if k.abs() < 1e-3 {
            Self {
                attack_n,
                hold_n,
                release_n,
                gekruemmt: false,
                q: 1.0,
                norm: 1.0,
            }
        } else {
            Self {
                attack_n,
                hold_n,
                release_n,
                gekruemmt: true,
                q: (-k / f64::from(release_n)).exp() as f32,
                norm: (1.0 / (1.0 - (-k).exp())) as f32,
            }
        }
    }
}

/// Ein Durchgang durch die Kurve und wo er steht. Die gemeinsame Kurve trägt einen, und jede Spur mit eigener Länge ihren.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Durchgang {
    /// Gilt im laufenden Durchgang.
    lauf: Form,
    abschnitt: Abschnitt,
    pos: u32,
    start: f32,
    /// Wie hoch dieser Durchgang steigt: 1 beim vollen Anschlag.
    gipfel: f32,
    e: f32,
    roh: f32,
    glatt: f32,
}

impl Durchgang {
    fn neu(form: Form) -> Self {
        Self {
            lauf: form,
            abschnitt: Abschnitt::Ruhe,
            pos: 0,
            start: 0.0,
            gipfel: 1.0,
            e: 1.0,
            roh: 0.0,
            glatt: 0.0,
        }
    }

    /// Aus einem laufenden Durchgang heraus ohne Sprung. Ein Anschlag unter der laufenden Höhe zählt nicht.
    #[inline]
    fn anschlag(&mut self, form: Form, gipfel: f32) {
        if gipfel < self.roh {
            return;
        }
        self.lauf = form;
        self.start = self.roh;
        self.gipfel = gipfel;
        self.abschnitt = Abschnitt::Attack;
        self.pos = 0;
    }

    /// Die Höhe des nächsten Frames, 0 (offen) bis `gipfel`. Einmal je Frame.
    #[inline]
    fn naechstes(&mut self, glatt_k: f32) -> f32 {
        self.roh = match self.abschnitt {
            Abschnitt::Ruhe => 0.0,
            Abschnitt::Attack => {
                self.pos += 1;
                if self.pos >= self.lauf.attack_n {
                    self.abschnitt = if self.lauf.hold_n > 0 {
                        Abschnitt::Hold
                    } else {
                        Abschnitt::Release
                    };
                    self.pos = 0;
                    self.e = 1.0;
                    self.gipfel
                } else {
                    let x = self.pos as f32 / self.lauf.attack_n as f32;
                    let w = 0.5 - 0.5 * (core::f32::consts::PI * x).cos();
                    self.start + (self.gipfel - self.start) * w
                }
            }
            Abschnitt::Hold => {
                self.pos += 1;
                if self.pos >= self.lauf.hold_n {
                    self.abschnitt = Abschnitt::Release;
                    self.pos = 0;
                    self.e = 1.0;
                }
                self.gipfel
            }
            // Bei Gipfel 1 ist das Produkt Bit für Bit die Kurve selbst.
            Abschnitt::Release => {
                self.pos += 1;
                if self.pos >= self.lauf.release_n {
                    self.abschnitt = Abschnitt::Ruhe;
                    0.0
                } else if self.lauf.gekruemmt {
                    self.e *= self.lauf.q;
                    (1.0 - (1.0 - self.e) * self.lauf.norm) * self.gipfel
                } else {
                    (1.0 - self.pos as f32 / self.lauf.release_n as f32) * self.gipfel
                }
            }
        };
        self.glatt += (self.roh - self.glatt) * glatt_k;
        if self.abschnitt == Abschnitt::Ruhe && self.glatt < 1e-6 {
            self.glatt = 0.0;
        }
        self.glatt
    }

    fn ruht(&self) -> bool {
        self.abschnitt == Abschnitt::Ruhe && self.glatt == 0.0
    }
}

/// Die Kurve: eine je Sequenzer, für alle Ziele.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Duckkurve {
    fs: f32,
    attack_ms: f32,
    hold_ms: f32,
    release_ms: f32,
    kurve: f32,
    /// Wie weit der Gipfel der Stärke des Anschlags folgt, 0 bis 1.
    velocity: f32,
    /// Gilt ab dem nächsten Anschlag.
    bereit: Form,
    durchgang: Durchgang,
    glatt_k: f32,
}

impl Duckkurve {
    /// Eine Kurve mit den Vorgaben der Reglertafel, offen.
    pub fn neu(abtastrate: f32) -> Self {
        let fs = abtastrate.max(8_000.0);
        let v = |i: usize| DUCK_REGLER[i].vorgabe;
        let form = Form::rechne(fs, v(0), v(1), v(2), v(3));
        Self {
            fs,
            attack_ms: v(0),
            hold_ms: v(1),
            release_ms: v(2),
            kurve: v(3),
            velocity: v(4),
            bereit: form,
            durchgang: Durchgang::neu(form),
            glatt_k: (1.0 - (-1.0 / (0.0015 * f64::from(fs))).exp()) as f32,
        }
    }

    /// Stellt einen Regler der [`DUCK_REGLER`]-Tafel. `false`: unbekannte Kennung oder kein Wert.
    pub fn setze(&mut self, kennung: &str, wert: f32) -> bool {
        if !wert.is_finite() {
            return false;
        }
        match kennung {
            "duck.attackMs" => self.attack_ms = wert.clamp(0.5, 50.0),
            "duck.holdMs" => self.hold_ms = wert.clamp(0.0, 200.0),
            "duck.releaseMs" => self.release_ms = wert.clamp(10.0, 1_000.0),
            "duck.curve" => self.kurve = wert.clamp(-1.0, 1.0),
            "duck.velocity" => {
                self.velocity = wert.clamp(0.0, 1.0);
                return true;
            }
            _ => return false,
        }
        self.bereit = Form::rechne(
            self.fs,
            self.attack_ms,
            self.hold_ms,
            self.release_ms,
            self.kurve,
        );
        true
    }

    /// Wie hoch die Kurve bei einem Anschlag dieser Stärke (1 bis 127) steigt. Ab 100 ganz; darunter fällt sie mit
    /// `(Stärke / 100)^1,5`, soweit `duck.velocity` es sagt: 46 ergibt bei Tiefe 12 dB rund 2,3 dB statt 12.
    #[inline]
    fn gipfel(&self, staerke: u8) -> f32 {
        let v = (f32::from(staerke) / 100.0).min(1.0);
        1.0 - self.velocity * (1.0 - v * v.sqrt())
    }

    /// Der Anschlag der Schlüsselspur mit seiner Stärke. Gibt den Gipfel, den auch die Ziele mit eigener Länge bekommen
    /// ([`DuckZiel::anschlag`]).
    #[inline]
    pub fn anschlag(&mut self, staerke: u8) -> f32 {
        let gipfel = self.gipfel(staerke);
        self.durchgang.anschlag(self.bereit, gipfel);
        gipfel
    }

    /// Die Kurvenhöhe des nächsten Frames, 0 (offen) bis 1 (geduckt). Einmal je Frame rufen.
    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        self.durchgang.naechstes(self.glatt_k)
    }

    /// Die Form mit Halten und Loslassen mal `laenge`, zusammen höchstens `grenze_ms`: Sonst stünde eine lange Spur bei
    /// jedem Schlag schon wieder unten, ohne je aufgegangen zu sein.
    fn form(&self, laenge: f32, grenze_ms: f32) -> Form {
        let lang = (self.hold_ms + self.release_ms) * laenge;
        let z = if lang > grenze_ms {
            laenge * grenze_ms / lang
        } else {
            laenge
        };
        Form::rechne(
            self.fs,
            self.attack_ms,
            self.hold_ms * z,
            self.release_ms * z,
            self.kurve,
        )
    }

    /// Einmal je Block.
    pub fn saeubere(&mut self) {
        if self.durchgang.glatt.is_subnormal() {
            self.durchgang.glatt = 0.0;
        }
    }

    /// Kein Durchgang läuft, die Kurve steht offen auf exakt 0.
    pub fn ruht(&self) -> bool {
        self.durchgang.ruht()
    }

    /// Offen, ohne Rest. Nur Tests (`ruht` nach `leeren`): Der Sequenzer leert Raum, Delay und Kurve
    /// nicht — ihre Fahne klingt nach Stopp aus wie die des Effektpaars.
    #[cfg(test)]
    pub fn leeren(&mut self) {
        self.durchgang = Durchgang::neu(self.bereit);
    }
}

/// Ein Ziel der Kurve (Spur oder Return) mit gleitender Tiefe, und auf Wunsch mit eigener Länge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DuckZiel {
    tiefe: Glatt,
    /// Der Faktor auf Halten und Loslassen ([`DUCK_LAENGE`]).
    laenge: f32,
    /// Der eigene Durchgang. Ihn führt der Mix, solange das Ziel seinen eigenen Weg geht (`sequenzer/mix.rs`).
    eigener: Durchgang,
}

impl DuckZiel {
    /// Tiefe 0: nicht gerechnet.
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            tiefe: Glatt::neu(abtastrate, 12.0, 1, 0.0),
            laenge: DUCK_LAENGE.vorgabe,
            eigener: Durchgang::neu(Duckkurve::neu(abtastrate).bereit),
        }
    }

    /// Die Länge dieses Ziels; gilt ab dem nächsten Anschlag. `false`: kein Wert.
    pub fn setze_laenge(&mut self, faktor: f32) -> bool {
        if faktor.is_finite() {
            self.laenge = faktor.clamp(DUCK_LAENGE.min, DUCK_LAENGE.max);
        }
        faktor.is_finite()
    }

    /// Ob dieses Ziel eine andere Länge hat als die gemeinsame Kurve.
    #[inline]
    pub fn eigene_laenge(&self) -> bool {
        self.laenge != DUCK_LAENGE.vorgabe
    }

    /// Ab hier geht das Ziel seinen eigenen Weg: Es übernimmt den laufenden Durchgang, damit nichts springt.
    pub fn uebernimm(&mut self, kurve: &Duckkurve) {
        self.eigener = kurve.durchgang;
    }

    /// Derselbe Anschlag wie an der gemeinsamen Kurve, in der Länge dieses Ziels. `schlag_ms`: So lange dauert ein
    /// Schlag; Halten und Loslassen gehen zusammen über höchstens vier.
    pub fn anschlag(&mut self, kurve: &Duckkurve, gipfel: f32, schlag_ms: f32) {
        self.eigener
            .anschlag(kurve.form(self.laenge, 4.0 * schlag_ms), gipfel);
    }

    /// Zieht den eigenen Durchgang um einen Frame weiter, auch wenn die Spur schweigt: Ein Akkord mitten im Schlag
    /// findet das Loch dort, wo es ist. `false`: Er ruht.
    #[inline]
    pub fn eigene_naechstes(&mut self, kurve: &Duckkurve) -> bool {
        self.eigener.naechstes(kurve.glatt_k);
        !self.eigener.ruht()
    }

    /// Die Höhe des eigenen Durchgangs in diesem Frame.
    #[inline]
    pub fn eigene_hoehe(&self) -> f32 {
        self.eigener.glatt
    }

    /// Die Tiefe in dB Absenkung bei voller Kurve (0 bis 30); gleitet in 12 ms.
    pub fn setze_tiefe_db(&mut self, db: f32) {
        if db.is_finite() {
            let db = db.clamp(0.0, 30.0);
            self.tiefe.setze(if db == 0.0 {
                0.0
            } else {
                1.0 - 10f32.powf(-db / 20.0)
            });
        }
    }

    /// Ob dieses Ziel gerechnet werden muss. Sonst überspringt der Aufrufer die Zeile: bitgleich.
    #[inline]
    pub fn aktiv(&self) -> bool {
        self.tiefe.wert() != 0.0 || self.tiefe.ziel() != 0.0
    }

    /// Der Gewinn bei Kurvenhöhe `hoehe`; führt die Rampe der Tiefe. Einmal je Frame je Ziel.
    #[inline]
    pub fn gewinn(&mut self, hoehe: f32) -> f32 {
        1.0 - self.tiefe.naechstes() * hoehe
    }

    /// Rampe am Ziel (Stopp, Laden).
    pub fn leeren(&mut self) {
        self.tiefe.einrasten();
    }
}
