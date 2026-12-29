//! Effektketten je Spur gibt es im kleinen Studio nicht. Das Messbild hat trotzdem Plätze dafür; sie bleiben leer.
pub const MAX_KANAL_EFFEKTE: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kettenplatz {
    pub kurz: u32,
    pub pegel: f32,
    pub jetzt: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kette {
    pub ein: f32,
    pub plaetze: [Kettenplatz; MAX_KANAL_EFFEKTE],
}

impl Kette {
    pub const KEINE: Self = Self {
        ein: f32::NAN,
        plaetze: [Kettenplatz {
            kurz: 0,
            pegel: 0.0,
            jetzt: f32::NAN,
        }; MAX_KANAL_EFFEKTE],
    };
}
