//! Die Uhr stellt hier der AudioWorklet: Er schickt zu jedem Stück Ton seinen Tick mit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zeit {
    pub tick: f64,
    pub ticks_je_s: f64,
}
