use crate::{OscMode, Wave};
fn polyblep(x: f64, dt: f64) -> f64 {
    if x < dt {
        let t = x / dt;
        2.0 * t - t * t - 1.0
    } else if x > 1.0 - dt {
        let t = (x - 1.0) / dt;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}
pub(crate) fn sample(phase: f64, wave: Wave, mode: OscMode, dt: f64, pulse_width: f64) -> f32 {
    let value = match wave {
        Wave::Sine => (std::f64::consts::TAU * phase).sin(),
        Wave::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
        Wave::Saw => {
            let naive = 2.0 * phase - 1.0;
            if mode == OscMode::Polyblep {
                naive - polyblep(phase, dt)
            } else {
                naive
            }
        }
        Wave::Pulse => {
            let naive = if phase < pulse_width { 1.0 } else { -1.0 };
            if mode == OscMode::Polyblep {
                naive + polyblep(phase, dt) - polyblep((phase - pulse_width).rem_euclid(1.0), dt)
            } else {
                naive
            }
        }
    };
    value as f32
}
