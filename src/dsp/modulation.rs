//! Deterministic control-rate and audio-rate modulation building blocks.
use super::noise::WhiteNoise;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoWaveform {
    Sine,
    Triangle,
    Saw,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoPolarity {
    Bipolar,
    Unipolar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhasePolicy {
    /// Begin each new note at phase zero.
    Retrigger,
    /// Keep this voice's phase across note events. It is not shared with other voices.
    PerVoiceContinuous,
    /// Start at a repeatable, voice-specific phase derived from the module seed.
    Randomized,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlCurveKind {
    Linear,
    Power,
    Exponential,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Lfo {
    phase: f64,
}

impl Lfo {
    pub fn from_phase(phase: f64) -> Self {
        Self {
            phase: phase.rem_euclid(1.0),
        }
    }

    pub fn phase(&self) -> f64 {
        self.phase
    }

    pub fn set_phase(&mut self, phase: f64) {
        self.phase = phase.rem_euclid(1.0);
    }

    /// Emit the current phase, then advance using the engine sample clock.
    pub fn tick(
        &mut self,
        rate_hz: f32,
        sample_rate: f32,
        waveform: LfoWaveform,
        polarity: LfoPolarity,
    ) -> f32 {
        let cycle = self.phase;
        self.phase = (self.phase + rate_hz as f64 / sample_rate as f64).rem_euclid(1.0);
        let bipolar = match waveform {
            LfoWaveform::Sine => (std::f64::consts::TAU * cycle).sin() as f32,
            LfoWaveform::Triangle => (1.0 - 4.0 * (cycle - 0.5).abs()) as f32,
            LfoWaveform::Saw => (2.0 * cycle - 1.0) as f32,
            LfoWaveform::Square => {
                if cycle < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
        };
        match polarity {
            LfoPolarity::Bipolar => bipolar,
            LfoPolarity::Unipolar => (bipolar + 1.0) * 0.5,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SampleHold {
    phase: f64,
    value: f32,
    initialized: bool,
}

impl SampleHold {
    /// Capture the input on the first sample, then at each periodic phase wrap.
    pub fn tick(&mut self, input: f32, rate_hz: f32, sample_rate: f32) -> f32 {
        let input = if input.is_finite() { input } else { 0.0 };
        if !self.initialized {
            self.value = input;
            self.initialized = true;
        }
        self.phase += rate_hz as f64 / sample_rate as f64;
        if self.phase >= 1.0 {
            self.phase = self.phase.rem_euclid(1.0);
            self.value = input;
        }
        self.value
    }

    pub fn value(&self) -> f32 {
        self.value
    }
}

pub fn pitch_ratio_cents(cents: f32) -> f32 {
    2.0_f32.powf(cents / 1200.0)
}

pub fn pitch_ratio_semitones(semitones: f32) -> f32 {
    2.0_f32.powf(semitones / 12.0)
}

pub fn map_control(
    value: f32,
    kind: ControlCurveKind,
    minimum: f32,
    maximum: f32,
    exponent: f32,
) -> f32 {
    if !minimum.is_finite()
        || !maximum.is_finite()
        || minimum >= maximum
        || !value.is_finite()
        || !exponent.is_finite()
        || !(0.05..=20.0).contains(&exponent)
        || (kind == ControlCurveKind::Exponential && minimum <= 0.0)
    {
        return 0.0;
    }
    let x = value.clamp(0.0, 1.0);
    match kind {
        ControlCurveKind::Linear => minimum + (maximum - minimum) * x,
        ControlCurveKind::Power => minimum + (maximum - minimum) * x.powf(exponent),
        ControlCurveKind::Exponential => minimum * (maximum / minimum).powf(x),
    }
}

pub fn derive_modulation_seed(seed: u64, module_id: &str, voice_id: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ seed ^ voice_id.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for byte in module_id.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    if hash == 0 {
        0x9e37_79b9_7f4a_7c15
    } else {
        hash
    }
}

pub fn randomized_phase(seed: u64, module_id: &str, voice_id: u64) -> f64 {
    let mut random = WhiteNoise::new(derive_modulation_seed(seed, module_id, voice_id));
    ((random.next_bipolar() as f64 + 1.0) * 0.5).rem_euclid(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lfo_waveforms_are_bounded_and_unipolar_is_the_bipolar_affine_map() {
        for waveform in [
            LfoWaveform::Sine,
            LfoWaveform::Triangle,
            LfoWaveform::Saw,
            LfoWaveform::Square,
        ] {
            let mut bipolar = Lfo::default();
            let mut unipolar = Lfo::default();
            for _ in 0..48_000 {
                let b = bipolar.tick(3.0, 48_000.0, waveform, LfoPolarity::Bipolar);
                let u = unipolar.tick(3.0, 48_000.0, waveform, LfoPolarity::Unipolar);
                assert!((-1.0..=1.0).contains(&b));
                assert!((0.0..=1.0).contains(&u));
                assert!((u - (b + 1.0) * 0.5).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn lfo_frequency_phase_wrap_and_rate_change_are_sample_clocked() {
        let mut lfo = Lfo::default();
        for _ in 0..12_000 {
            lfo.tick(2.0, 48_000.0, LfoWaveform::Saw, LfoPolarity::Bipolar);
        }
        assert!((lfo.phase() - 0.5).abs() < 1e-9);
        let phase = lfo.phase();
        lfo.tick(8.0, 48_000.0, LfoWaveform::Sine, LfoPolarity::Bipolar);
        assert!(lfo.phase() > phase);
        lfo.set_phase(1.25);
        assert!((lfo.phase() - 0.25).abs() < 1e-12);
    }

    #[test]
    fn sample_hold_captures_first_value_then_only_on_periodic_boundaries() {
        let mut hold = SampleHold::default();
        assert_eq!(hold.tick(0.25, 2.0, 8.0), 0.25);
        assert_eq!(hold.tick(-0.5, 2.0, 8.0), 0.25);
        assert_eq!(hold.tick(0.75, 2.0, 8.0), 0.25);
        assert_eq!(hold.tick(-0.25, 2.0, 8.0), -0.25);
    }

    #[test]
    fn sample_hold_recovers_nonfinite_inputs_instead_of_retaining_them() {
        let mut hold = SampleHold::default();
        assert_eq!(hold.tick(f32::NAN, 1.0, 4.0), 0.0);
        assert_eq!(hold.tick(2.0, 0.1, 4.0), 0.0);
        assert!(hold.tick(f32::INFINITY, 4.0, 4.0).is_finite());
        assert_eq!(hold.tick(3.0, 4.0, 4.0), 3.0);
    }

    #[test]
    fn exponential_curve_public_helper_rejects_nonpositive_domain() {
        assert_eq!(
            map_control(0.5, ControlCurveKind::Exponential, 0.0, 10.0, 1.0),
            0.0
        );
        assert_eq!(
            map_control(0.5, ControlCurveKind::Exponential, -1.0, 10.0, 1.0),
            0.0
        );
        assert!(map_control(0.5, ControlCurveKind::Exponential, 1.0, 10.0, 1.0).is_finite());
    }

    #[test]
    fn curves_and_pitch_conversion_have_expected_endpoints_and_midpoints() {
        for kind in [ControlCurveKind::Linear, ControlCurveKind::Power] {
            assert!((map_control(0.0, kind, 100.0, 8100.0, 2.0) - 100.0).abs() < 1e-4);
            assert!((map_control(1.0, kind, 100.0, 8100.0, 2.0) - 8100.0).abs() < 1e-3);
        }
        assert!(
            (map_control(0.5, ControlCurveKind::Exponential, 100.0, 8100.0, 1.0) - 900.0).abs()
                < 0.01
        );
        assert!((pitch_ratio_cents(1200.0) - 2.0).abs() < 1e-6);
        assert!((pitch_ratio_semitones(-12.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn randomized_voice_phases_repeat_and_differ_by_voice() {
        let a = randomized_phase(7, "lfo", 0);
        assert_eq!(a, randomized_phase(7, "lfo", 0));
        assert_ne!(a, randomized_phase(7, "lfo", 1));
    }
}
