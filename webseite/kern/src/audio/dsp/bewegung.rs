//! Zwei Helfer aus `engine/src/audio/dsp/bewegung.rs`, die der Clubfilter mitbenutzt. Die Bewegungseffekte selbst gibt es hier nicht.

pub(super) const GROSS: f32 = 1.0e6;
const RUHE: f32 = 1.0e-12;

/// `sin(2π · phase)`. Auf der Seite bewegt sich der Filter nur von Hand; die Schwingung fragt hier niemand schnell.
#[inline]
pub(super) fn sinus(phase: u32) -> f32 {
    (f64::from(phase) / 4_294_967_296.0 * std::f64::consts::TAU).sin() as f32
}

/// Räumt Reste unter der Hörschwelle und Unsinn weg; wahr, wenn danach alles leer ist.
pub(super) fn raeume<const B: usize>(zustaende: &mut [[f32; B]]) -> bool {
    let mut leer = true;
    for z in zustaende.iter_mut().flatten() {
        // Verneint verglichen fällt auch NaN hierher.
        if !(z.abs() >= RUHE && z.abs() < GROSS) {
            *z = 0.0;
        } else {
            leer = false;
        }
    }
    leer
}
