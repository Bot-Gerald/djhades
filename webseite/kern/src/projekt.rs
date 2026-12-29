//! Vom Projekt brauchen die Geräte nur die Form ihrer Reglerliste, und die Fahrtenbank die Zahlen ihrer Kurven.
use std::collections::BTreeMap;

/// Die Zählung der Ticks.
pub mod zeit {
    pub const PPQ: u32 = 960;
}

pub type Parameters = BTreeMap<String, serde_json::Value>;

/// Die Kurven einer Fahrt, wie `engine/src/projekt/planung/ereignis.rs` sie zählt.
pub mod planung {
    pub const FAHRT_LINEAR: u8 = 0;
    pub const FAHRT_GEHALTEN: u8 = 1;
    pub const FAHRT_EXPONENTIELL: u8 = 2;
}

/// Der Clubfilter lässt sich im Programm auch als Spureffekt aus dem Projekt bauen. Hier entsteht er nur über dem Mix.
pub mod spureffekte {
    pub struct Spurwerte;

    impl Spurwerte {
        pub fn wahl(&self, _name: &str) -> usize {
            0
        }
        pub fn mix(&self) -> f32 {
            1.0
        }
        pub fn zahl(&self, _name: &str) -> f32 {
            0.0
        }
    }
}
