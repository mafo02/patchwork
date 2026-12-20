//! Reusable mono saturation transfer functions and smoothed runtime processor.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SaturationMode {
    #[default]
    Soft,
    Polynomial,
    Asymmetric,
}

#[derive(Clone, Copy, Debug)]
pub struct Saturator {
    sample_rate: f32,
    smoothing: f32,
    dc_coefficient: f32,
    dc_previous_input: f32,
    dc_previous_output: f32,
    current_drive: f32,
    target_drive_db: f32,
    target_drive_gain: f32,
    current_output_gain: f32,
    target_output_gain_db: f32,
    target_output_gain: f32,
    current_wet: f32,
    target_wet: f32,
    initialized: bool,
}

impl Default for Saturator {
    fn default() -> Self {
        Self::new(48_000.0).expect("fixed saturation sample rate is valid")
    }
}

impl Saturator {
    pub fn new(sample_rate: f32) -> Result<Self, String> {
        if !sample_rate.is_finite() || !(8_000.0..=384_000.0).contains(&sample_rate) {
            return Err("saturation sample rate must be in 8000..=384000 Hz".into());
        }
        Ok(Self {
            sample_rate,
            smoothing: 1.0 - (-1.0 / (sample_rate * 0.005)).exp(),
            dc_coefficient: (-std::f32::consts::TAU * 10.0 / sample_rate).exp(),
            dc_previous_input: 0.0,
            dc_previous_output: 0.0,
            current_drive: 1.0,
            target_drive_db: 0.0,
            target_drive_gain: 1.0,
            current_output_gain: 1.0,
            target_output_gain_db: 0.0,
            target_output_gain: 1.0,
            current_wet: 1.0,
            target_wet: 1.0,
            initialized: false,
        })
    }

    pub fn reset(&mut self) {
        self.dc_previous_input = 0.0;
        self.dc_previous_output = 0.0;
        self.initialized = false;
    }

    pub fn process(
        &mut self,
        input: f32,
        mode: SaturationMode,
        drive_db: f32,
        output_gain_db: f32,
        wet: f32,
        sample_rate: f32,
    ) -> f32 {
        if sample_rate.is_finite()
            && sample_rate != self.sample_rate
            && (8_000.0..=384_000.0).contains(&sample_rate)
        {
            self.sample_rate = sample_rate;
            self.smoothing = 1.0 - (-1.0 / (sample_rate * 0.005)).exp();
            self.dc_coefficient = (-std::f32::consts::TAU * 10.0 / sample_rate).exp();
        }
        if !input.is_finite() {
            self.reset();
            return 0.0;
        }
        if wet == 0.0 {
            self.target_wet = 0.0;
            self.current_wet = 0.0;
            return input;
        }
        let drive_db = if drive_db.is_finite() {
            drive_db.clamp(0.0, 24.0)
        } else {
            0.0
        };
        let output_gain_db = if output_gain_db.is_finite() {
            output_gain_db.clamp(-24.0, 12.0)
        } else {
            0.0
        };
        let wet = if wet.is_finite() {
            wet.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if drive_db != self.target_drive_db {
            self.target_drive_db = drive_db;
            self.target_drive_gain = 10.0_f32.powf(drive_db / 20.0);
        }
        if output_gain_db != self.target_output_gain_db {
            self.target_output_gain_db = output_gain_db;
            self.target_output_gain = 10.0_f32.powf(output_gain_db / 20.0);
        }
        if wet != self.target_wet {
            self.target_wet = wet;
        }
        if !self.initialized {
            self.current_drive = self.target_drive_gain;
            self.current_output_gain = self.target_output_gain;
            self.current_wet = self.target_wet;
            self.initialized = true;
        } else {
            self.current_drive += (self.target_drive_gain - self.current_drive) * self.smoothing;
            self.current_output_gain +=
                (self.target_output_gain - self.current_output_gain) * self.smoothing;
            self.current_wet += (self.target_wet - self.current_wet) * self.smoothing;
        }
        let driven = input * self.current_drive;
        let mut shaped = transfer(mode, driven) * self.current_output_gain;
        if mode == SaturationMode::Asymmetric {
            let blocked =
                shaped - self.dc_previous_input + self.dc_coefficient * self.dc_previous_output;
            self.dc_previous_input = shaped;
            self.dc_previous_output = blocked;
            shaped = blocked;
        }
        let output = input + (shaped - input) * self.current_wet;
        if output.is_finite() {
            output
        } else {
            self.reset();
            0.0
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
}

pub fn transfer(mode: SaturationMode, input: f32) -> f32 {
    if !input.is_finite() {
        return 0.0;
    }
    let x = input.clamp(-1.0e6, 1.0e6);
    match mode {
        SaturationMode::Soft => x.tanh(),
        SaturationMode::Polynomial => {
            let magnitude = x.abs();
            let clipped = magnitude.min(1.5);
            let y = clipped - (4.0 / 27.0) * clipped.powi(3);
            x.signum() * y
        }
        SaturationMode::Asymmetric => {
            if x >= 0.0 {
                x / (1.0 + 0.8 * x)
            } else {
                x / (1.0 + 1.6 * x.abs())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_functions_have_reference_symmetry_and_asymmetry() {
        for mode in [SaturationMode::Soft, SaturationMode::Polynomial] {
            assert!((transfer(mode, 0.7) + transfer(mode, -0.7)).abs() < 1e-6);
            assert!(transfer(mode, 1.0).abs() <= 1.0);
            assert!(transfer(mode, 10.0).abs() <= 1.0);
        }
        assert!((transfer(SaturationMode::Soft, 1.0) - 1.0_f32.tanh()).abs() < 1e-6);
        assert!((transfer(SaturationMode::Polynomial, 1.5) - 1.0).abs() < 1e-6);
        assert!(
            transfer(SaturationMode::Asymmetric, 0.7).abs()
                > transfer(SaturationMode::Asymmetric, -0.7).abs()
        );
        assert_eq!(transfer(SaturationMode::Asymmetric, f32::NAN), 0.0);
    }

    #[test]
    fn wet_zero_is_exact_dry_full_wet_is_bounded_and_reset_clears_dc_state() {
        let mut saturation = Saturator::new(48_000.0).unwrap();
        assert_eq!(
            saturation.process(0.37, SaturationMode::Soft, 24.0, 12.0, 0.0, 48_000.0),
            0.37
        );
        for sample in [-1.0, -0.5, 0.5, 1.0] {
            let output =
                saturation.process(sample, SaturationMode::Polynomial, 12.0, 0.0, 1.0, 48_000.0);
            assert!(output.is_finite() && output.abs() <= 1.0);
        }
        let mut asymmetric = Saturator::new(48_000.0).unwrap();
        let mut dc = 0.0_f32;
        for _ in 0..48_000 {
            dc = asymmetric.process(0.5, SaturationMode::Asymmetric, 12.0, 0.0, 1.0, 48_000.0);
        }
        assert!(dc.abs() < 1e-4, "steady-state DC output={dc}");
        asymmetric.reset();
        assert_eq!(
            asymmetric.process(0.0, SaturationMode::Asymmetric, 12.0, 0.0, 1.0, 48_000.0),
            0.0
        );
        assert!(Saturator::new(7_999.0).is_err());
    }
}
