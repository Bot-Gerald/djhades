//! Die Regler von „Aglaope“ als Auftrag (JSON der Route) mit Vorgaben und Grenzen.

use serde::{Deserialize, Serialize};

use super::zug::{self, Zug};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Skala {
    #[default]
    Moll,
    Dur,
    Harmonisch,
    Phrygisch,
    Dorisch,
    Pentatonik,
    Chromatisch,
}

impl Skala {
    /// Platz in den Leitern des Kerns.
    pub fn nummer(self) -> usize {
        self as usize
    }
}

/// Womit die Kunststimme klingt; `Gesang` heißt: keine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Art {
    #[default]
    Gesang,
    Vocoder,
    Fluestern,
    Roboter,
}

/// Welche Töne der Vocoder trägt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Traeger {
    #[default]
    Melodie,
    Akkord,
    Akkordfolge,
}

/// Durch welches Gerät die Stimme spricht.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Farbe {
    #[default]
    Klar,
    Telefon,
    Trichter,
    Funk,
}

/// Eine Harmoniestimme: Leiterschritte über (+) oder unter (−) der Melodie; 0 = aus, ±7 = Oktave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Harmonie {
    pub stufen: i32,
    pub pegel_db: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Stimmwahl {
    /// 0 = frei, 0,3 sanft nachgezogen, 1 = sofort auf dem Ton.
    pub tonfang: f32,
    /// 0 = C … 11 = H; ohne Angabe aus der Aufnahme.
    pub grundton: Option<u8>,
    pub skala: Option<Skala>,
    /// Halbtöne.
    pub tonhoehe: f32,
    /// Größe der Kehle in Halbtönen: + kleiner und heller, − größer und dunkler.
    pub kehle: f32,
    /// Wie viel vom Vibrato und Wandern der Aufnahme bleibt.
    pub vibrato: f32,
    /// Eigenes Vibrato in Cent.
    pub zittern: f32,
    pub dopplung: f32,
    pub harmonien: [Harmonie; 4],
    /// Breite der Harmonien im Stereobild 0…1.
    pub breite: f32,
    pub art: Art,
    /// 0 = nur Gesang, 1 = nur Kunststimme.
    pub art_anteil: f32,
    pub traeger: Traeger,
    pub rauheit: f32,
    pub waerme: f32,
    pub hoehen: f32,
    /// „S“ und Atem in dB.
    pub atem_db: f32,
    pub zischbremse: f32,
    pub farbe: Farbe,
    /// Die 16 Schritte des Taktes; `true` wiederholt den Schnipsel vom Anfang seiner Reihe.
    pub schnipsel: [bool; 16],
    /// Schnipsel je Takt: 8, 12, 16, 24, 32, 48 oder 64.
    pub schnipsel_raster: u32,
    /// Offener Teil je Schnipsel 0,1…1.
    pub schnipsel_tor: f32,
    /// Halbtöne, um die eine volle Viertel wiederholter Schnipsel steigt oder fällt.
    pub schnipsel_treppe: f32,
    /// Den Schnipsel auf den Anfang der nächsten Silbe setzen.
    pub schnipsel_silbe: bool,
    /// Rückwärtiger Hall, der in jeden neuen Einsatz hineinzieht.
    pub sog: f32,
    /// Wie lange er zieht, in Takten.
    pub sog_takte: f32,
    pub doppler: f32,
    /// Takte je Hin- und Rückflug.
    pub doppler_takte: f32,
    /// 0 = Original, 1 = nur geformt.
    pub mischung: f32,
    pub pegel_db: f32,
    /// Tempo der Quelle an dieser Stelle.
    pub bpm: f32,
    /// Taktlage (in Takten zu vier Vierteln) am ersten Frame des Bereichs.
    pub takt: f64,
    /// Von Hand gesetzte Töne. Eine leere Liste schreibt niemand mit: Am Text der Wahl hängt der Dateiname.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zuege: Vec<Zug>,
}

impl Default for Stimmwahl {
    fn default() -> Self {
        Self {
            tonfang: 0.0,
            grundton: None,
            skala: None,
            tonhoehe: 0.0,
            kehle: 0.0,
            vibrato: 1.0,
            zittern: 0.0,
            dopplung: 0.0,
            harmonien: [Harmonie::default(); 4],
            breite: 0.8,
            art: Art::Gesang,
            art_anteil: 1.0,
            traeger: Traeger::Melodie,
            rauheit: 0.0,
            waerme: 0.0,
            hoehen: 0.0,
            atem_db: 0.0,
            zischbremse: 0.0,
            farbe: Farbe::Klar,
            schnipsel: [false; 16],
            schnipsel_raster: 16,
            schnipsel_tor: 0.9,
            schnipsel_treppe: 0.0,
            schnipsel_silbe: true,
            sog: 0.0,
            sog_takte: 1.0,
            doppler: 0.0,
            doppler_takte: 2.0,
            mischung: 1.0,
            pegel_db: 0.0,
            bpm: 120.0,
            takt: 0.0,
            zuege: Vec::new(),
        }
    }
}

impl Stimmwahl {
    /// Klemmt jeden Wert auf seinen Bereich; Nicht-Endliches fällt auf die Vorgabe.
    pub fn sauber(&self) -> Self {
        let v = Self::default();
        let k = |x: f32, von: f32, bis: f32, vorgabe: f32| {
            if x.is_finite() {
                x.clamp(von, bis)
            } else {
                vorgabe
            }
        };
        let mut w = self.clone();
        w.tonfang = k(w.tonfang, 0.0, 1.0, v.tonfang);
        w.grundton = w.grundton.map(|g| g % 12);
        w.tonhoehe = k(w.tonhoehe, -24.0, 24.0, 0.0);
        w.kehle = k(w.kehle, -12.0, 12.0, 0.0);
        w.vibrato = k(w.vibrato, 0.0, 2.0, 1.0);
        w.zittern = k(w.zittern, 0.0, 100.0, 0.0);
        w.dopplung = k(w.dopplung, 0.0, 1.0, 0.0);
        for h in &mut w.harmonien {
            h.stufen = h.stufen.clamp(-14, 14);
            h.pegel_db = k(h.pegel_db, -36.0, 6.0, 0.0);
        }
        w.breite = k(w.breite, 0.0, 1.0, v.breite);
        w.art_anteil = k(w.art_anteil, 0.0, 1.0, 1.0);
        w.rauheit = k(w.rauheit, 0.0, 1.0, 0.0);
        w.waerme = k(w.waerme, 0.0, 1.0, 0.0);
        w.hoehen = k(w.hoehen, -1.0, 1.0, 0.0);
        w.atem_db = k(w.atem_db, -36.0, 9.0, 0.0);
        w.zischbremse = k(w.zischbremse, 0.0, 1.0, 0.0);
        w.schnipsel_raster = w.schnipsel_raster.clamp(4, 64);
        w.schnipsel_tor = k(w.schnipsel_tor, 0.1, 1.0, v.schnipsel_tor);
        w.schnipsel_treppe = k(w.schnipsel_treppe, -12.0, 12.0, 0.0);
        w.sog = k(w.sog, 0.0, 1.0, 0.0);
        w.sog_takte = k(w.sog_takte, 0.25, 4.0, 1.0);
        w.doppler = k(w.doppler, 0.0, 1.0, 0.0);
        w.doppler_takte = k(w.doppler_takte, 0.25, 16.0, v.doppler_takte);
        w.mischung = k(w.mischung, 0.0, 1.0, 1.0);
        w.pegel_db = k(w.pegel_db, -24.0, 12.0, 0.0);
        w.bpm = k(w.bpm, 40.0, 300.0, v.bpm);
        w.takt = if w.takt.is_finite() {
            w.takt.clamp(-1e6, 1e6)
        } else {
            0.0
        };
        w.zuege = zug::sauber(&w.zuege);
        w
    }

    /// Dieselbe Wahl für ein Stück, das `s` Sekunden später beginnt: Taktlage und Züge zählen ab dort.
    pub fn ab(&self, s: f64) -> Self {
        let mut w = self.clone();
        w.takt += s / self.takt_s();
        for z in &mut w.zuege {
            z.von_s -= s;
            z.bis_s -= s;
        }
        w
    }

    pub fn schnipsel_an(&self) -> bool {
        self.schnipsel.iter().any(|s| *s)
    }

    /// Sekunden je Takt.
    pub fn takt_s(&self) -> f64 {
        240.0 / f64::from(self.bpm)
    }

    /// Länge des Sogs in Sekunden; darüber zöge er am Hörer vorbei.
    pub fn sog_s(&self) -> f64 {
        (self.takt_s() * f64::from(self.sog_takte)).min(10.0)
    }

    /// Taktlage zu einer Zeit im Bereich.
    pub fn takt_bei(&self, sekunden: f32) -> f64 {
        self.takt + f64::from(sekunden) / self.takt_s()
    }
}
