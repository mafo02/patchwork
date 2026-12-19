//! Delay-based all-pass diffusion used to increase reverb echo density.
use crate::dsp::delay::FractionalDelayLine;

/// A Schroeder all-pass stage: `y = d - g*x`, then `d.write(x + g*y)`.
/// The immutable delay and coefficient are prepared before rendering.
#[derive(Clone, Debug)]
pub struct AllPassDiffuser {
    delay: FractionalDelayLine,
    delay_frames: usize,
    coefficient: f32,
}

impl AllPassDiffuser {
    pub fn new(delay_frames: usize, coefficient: f32, sample_rate: f32) -> Result<Self, String> {
        if delay_frames == 0
            || !coefficient.is_finite()
            || coefficient.abs() >= 1.0
            || !sample_rate.is_finite()
            || !(8_000.0..=384_000.0).contains(&sample_rate)
        {
            return Err("invalid all-pass diffuser settings".into());
        }
        let seconds = (delay_frames as f64 + 1.0) / sample_rate as f64;
        let delay = FractionalDelayLine::new(seconds as f32, sample_rate)?;
        Ok(Self {
            delay,
            delay_frames,
            coefficient,
        })
    }

    #[inline]
    pub fn process(&mut self, input: f32) -> f32 {
        let input = if input.is_finite() { input } else { 0.0 };
        let delayed = self.delay.read(self.delay_frames as f32);
        let output = delayed - self.coefficient * input;
        self.delay.write(input + self.coefficient * output);
        if output.is_finite() { output } else { 0.0 }
    }

    pub fn reset(&mut self) {
        self.delay.reset();
    }

    pub fn delay_frames(&self) -> usize {
        self.delay_frames
    }

    pub fn coefficient(&self) -> f32 {
        self.coefficient
    }

    pub fn memory_bytes(&self) -> usize {
        self.delay.capacity_frames() * std::mem::size_of::<f32>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impulse_is_correct_and_reset_reproduces_it() {
        let mut stage = AllPassDiffuser::new(4, 0.6, 48_000.0).unwrap();
        let first = (0..12)
            .map(|n| stage.process(if n == 0 { 1.0 } else { 0.0 }))
            .collect::<Vec<_>>();
        assert_eq!(first[0], -0.6);
        assert_eq!(first[4], 0.64);
        assert_eq!(first[8], 0.384);
        assert!(first.iter().all(|sample| sample.is_finite()));
        stage.reset();
        let second = (0..12)
            .map(|n| stage.process(if n == 0 { 1.0 } else { 0.0 }))
            .collect::<Vec<_>>();
        assert_eq!(first, second);
    }

    #[test]
    fn magnitude_is_unity_and_invalid_coefficients_are_rejected() {
        let mut stage = AllPassDiffuser::new(47, 0.72, 48_000.0).unwrap();
        let mut x = Vec::with_capacity(16_384);
        let mut y = Vec::with_capacity(16_384);
        for n in 0..16_384 {
            let input = (std::f32::consts::TAU * 997.0 * n as f32 / 48_000.0).sin();
            let output = stage.process(input);
            if n > 1024 {
                x.push(input);
                y.push(output);
            }
        }
        let magnitude = |signal: &[f32]| {
            let (mut real, mut imag) = (0.0, 0.0);
            for (n, sample) in signal.iter().enumerate() {
                let phase = std::f32::consts::TAU * 997.0 * (n + 1024) as f32 / 48_000.0;
                real += sample * phase.cos();
                imag += sample * phase.sin();
            }
            real.hypot(imag)
        };
        assert!((magnitude(&y) / magnitude(&x) - 1.0).abs() < 0.002);
        assert!(AllPassDiffuser::new(4, 1.0, 48_000.0).is_err());
        assert!(AllPassDiffuser::new(4, f32::NAN, 48_000.0).is_err());
    }
}
