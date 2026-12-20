//! Stable, musically inspired four-pole transistor and three-pole diode ladders.
//!
//! Both models use trapezoidal one-pole stages. Resonance feeds back from the
//! last stage through a bounded smooth nonlinearity. The transistor model is a
//! four-stage ladder with a single return path. The diode-inspired model uses
//! three stages, nonlinear inter-stage current coupling and a softer diode-pair
//! return path, giving it a distinct slope and transient response.

use crate::dsp::filter::CutoffLookup;

const MAX_STAGE_STATE: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct TransistorLadder {
    stages: [f32; 4],
}

impl TransistorLadder {
    pub fn reset(&mut self) {
        self.stages = [0.0; 4];
    }

    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        input: f32,
        cutoff_hz: f32,
        resonance: f32,
        drive_db: f32,
        output_gain_db: f32,
        sample_rate: f32,
        lookup: Option<&CutoffLookup>,
    ) -> f32 {
        if !input.is_finite() || !(8_000.0..=384_000.0).contains(&sample_rate) {
            self.reset();
            return 0.0;
        }
        let cutoff = safe_cutoff(cutoff_hz, sample_rate);
        let resonance = if resonance.is_finite() {
            resonance.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let drive = db_to_gain(drive_db.clamp(0.0, 24.0));
        let output_gain = db_to_gain(output_gain_db.clamp(-24.0, 12.0));
        let g = lookup.map_or_else(
            || (std::f32::consts::PI * cutoff / sample_rate).tan(),
            |lookup| lookup.tangent(cutoff),
        );
        let alpha = g / (1.0 + g);

        // A normalized musical resonance maps nonlinearly to the internal
        // loop gain. The final-stage feedback is saturated before subtraction.
        let feedback = resonance * (1.4 + 2.45 * resonance);
        let mut stage_input = soft_clip(input * drive - feedback * soft_clip(self.stages[3]));
        for stage in &mut self.stages {
            let old = *stage;
            let v = (stage_input - old) * alpha;
            let output = (old + v).clamp(-MAX_STAGE_STATE, MAX_STAGE_STATE);
            *stage = (output + v).clamp(-MAX_STAGE_STATE, MAX_STAGE_STATE);
            stage_input = output;
        }
        let output = stage_input * output_gain;
        if output.is_finite() {
            output
        } else {
            self.reset();
            0.0
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DiodeLadder {
    stages: [f32; 3],
}

impl DiodeLadder {
    pub fn reset(&mut self) {
        self.stages = [0.0; 3];
    }

    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        input: f32,
        cutoff_hz: f32,
        resonance: f32,
        drive_db: f32,
        output_gain_db: f32,
        sample_rate: f32,
        lookup: Option<&CutoffLookup>,
    ) -> f32 {
        if !input.is_finite() || !(8_000.0..=384_000.0).contains(&sample_rate) {
            self.reset();
            return 0.0;
        }
        let cutoff = safe_cutoff(cutoff_hz, sample_rate);
        let resonance = if resonance.is_finite() {
            resonance.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let drive = db_to_gain(drive_db.clamp(0.0, 24.0));
        let output_gain = db_to_gain(output_gain_db.clamp(-24.0, 12.0));
        let g = lookup.map_or_else(
            || (std::f32::consts::PI * cutoff / sample_rate).tan(),
            |lookup| lookup.tangent(cutoff),
        );
        let alpha = g / (1.0 + g);

        // The diode model has a three-stage current path. Its asymmetric
        // curvature is in the stage-to-stage current equations, while the
        // outer diode-pair feedback remains odd so silence stays at zero.
        let feedback = 2.8 * resonance * (0.25 + 0.75 * resonance);
        let diode_pair = symmetric_diode_pair(self.stages[2]);
        let first_input = soft_clip(input * drive - feedback * diode_pair);
        let first = tpt_stage(&mut self.stages[0], first_input, alpha);
        let coupling_12 = symmetric_diode_pair(first - self.stages[1]);
        let second_input = soft_clip(first - 0.18 * coupling_12);
        let second = tpt_stage(&mut self.stages[1], second_input, alpha);
        let coupling_23 = symmetric_diode_pair(second - self.stages[2]);
        let third_input = soft_clip(second - 0.24 * coupling_23);
        let third = tpt_stage(&mut self.stages[2], third_input, alpha);
        let output = third * output_gain;
        if output.is_finite() {
            output
        } else {
            self.reset();
            0.0
        }
    }
}

fn safe_cutoff(cutoff_hz: f32, sample_rate: f32) -> f32 {
    if cutoff_hz.is_finite() {
        cutoff_hz.clamp(20.0, 20_000.0_f32.min(sample_rate * 0.45))
    } else {
        20.0
    }
}

fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

fn soft_clip(value: f32) -> f32 {
    // A low-cost rational tanh approximation, clamped to its finite asymptote.
    let value = value.clamp(-8.0, 8.0);
    value * (27.0 + value * value) / (27.0 + 9.0 * value * value)
}

fn symmetric_diode_pair(value: f32) -> f32 {
    let value = value.clamp(-8.0, 8.0);
    value / (1.0 + value.abs())
}

fn tpt_stage(state: &mut f32, input: f32, alpha: f32) -> f32 {
    let old = *state;
    let v = (input - old) * alpha;
    let output = (old + v).clamp(-MAX_STAGE_STATE, MAX_STAGE_STATE);
    *state = (output + v).clamp(-MAX_STAGE_STATE, MAX_STAGE_STATE);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response<F>(freq: f32, mut process: F) -> f32
    where
        F: FnMut(f32) -> f32,
    {
        let sr = 48_000.0;
        let mut input_energy = 0.0_f64;
        let mut output_energy = 0.0_f64;
        for n in 0..sr as usize * 2 {
            let input = 0.05 * (std::f32::consts::TAU * freq * n as f32 / sr).sin();
            let output = process(input);
            if n > 12_000 {
                input_energy += (input as f64).powi(2);
                output_energy += (output as f64).powi(2);
            }
        }
        (output_energy / input_energy).sqrt() as f32
    }

    #[test]
    fn transistor_ladder_has_four_pole_passband_and_resonant_peak() {
        let response_at = |frequency, resonance| {
            let lookup = CutoffLookup::new(48_000.0).unwrap();
            let mut filter = TransistorLadder::default();
            response(frequency, |input| {
                filter.process(input, 1000.0, resonance, 0.0, 0.0, 48_000.0, Some(&lookup))
            })
        };
        let low = response_at(100.0, 0.1);
        let stop = response_at(8_000.0, 0.1);
        let resonant = response_at(900.0, 0.9);
        let flat = response_at(900.0, 0.1);
        assert!(low > 0.85, "low-frequency gain={low}");
        assert!(stop < 0.06, "stop-band gain={stop}");
        assert!(resonant > flat * 1.25, "resonant={resonant} flat={flat}");
    }

    #[test]
    fn both_ladders_remain_finite_at_extremes_and_reset_independently() {
        let lookup = CutoffLookup::new(48_000.0).unwrap();
        let mut transistor = TransistorLadder::default();
        let mut diode = DiodeLadder::default();
        for n in 0..500_000 {
            let input = if n % 23 == 0 { 4.0 } else { -0.75 };
            for output in [
                transistor.process(
                    input,
                    if n % 2 == 0 { 20.0 } else { 21_600.0 },
                    1.0,
                    24.0,
                    12.0,
                    48_000.0,
                    Some(&lookup),
                ),
                diode.process(
                    input,
                    if n % 2 == 0 { 20.0 } else { 21_600.0 },
                    1.0,
                    24.0,
                    12.0,
                    48_000.0,
                    Some(&lookup),
                ),
            ] {
                assert!(output.is_finite());
            }
        }
        transistor.reset();
        diode.reset();
        assert_eq!(
            transistor.process(0.0, 1000.0, 0.8, 6.0, 0.0, 48_000.0, Some(&lookup)),
            0.0
        );
        assert_eq!(
            diode.process(0.0, 1000.0, 0.8, 6.0, 0.0, 48_000.0, Some(&lookup)),
            0.0
        );
    }
}
