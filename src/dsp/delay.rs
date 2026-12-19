//! Preallocated fractional delay storage. A frame reads history before it is written.
#[derive(Clone, Debug)]
pub struct FractionalDelayLine {
    samples: Vec<f32>,
    write: usize,
    valid: usize,
}

impl FractionalDelayLine {
    /// Allocates enough storage for `max_delay_seconds` plus interpolation margin.
    pub fn new(max_delay_seconds: f32, sample_rate: f32) -> Result<Self, String> {
        if !max_delay_seconds.is_finite()
            || max_delay_seconds <= 0.0
            || !sample_rate.is_finite()
            || !(8_000.0..=384_000.0).contains(&sample_rate)
        {
            return Err("invalid delay line dimensions".into());
        }
        let frames = (max_delay_seconds as f64 * sample_rate as f64).ceil();
        if !frames.is_finite() || frames > isize::MAX as f64 {
            return Err("delay line capacity overflow".into());
        }
        let capacity = usize::try_from(frames as u128)
            .map_err(|_| "delay line capacity overflow")?
            .checked_add(2)
            .ok_or("delay line capacity overflow")?;
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(capacity)
            .map_err(|_| "delay line allocation failed")?;
        samples.resize(capacity, 0.0);
        Ok(Self {
            samples,
            write: 0,
            valid: 0,
        })
    }

    pub fn capacity_frames(&self) -> usize {
        self.samples.len()
    }

    /// Reads `delay_frames` behind the next write position, linearly interpolated.
    pub fn read(&self, delay_frames: f32) -> f32 {
        if !delay_frames.is_finite()
            || delay_frames < 1.0
            || delay_frames > (self.samples.len() - 2) as f32
        {
            return 0.0;
        }
        let whole = delay_frames.floor() as usize;
        let fraction = delay_frames - whole as f32;
        if self.valid < whole {
            return 0.0;
        }
        let newest =
            (self.write + self.samples.len() - whole % self.samples.len()) % self.samples.len();
        let older = (newest + self.samples.len() - 1) % self.samples.len();
        let a = self.samples[newest];
        let b = if self.valid > whole {
            self.samples[older]
        } else {
            0.0
        };
        a + (b - a) * fraction
    }

    pub fn write(&mut self, sample: f32) {
        self.samples[self.write] = if sample.is_finite() { sample } else { 0.0 };
        self.write += 1;
        if self.write == self.samples.len() {
            self.write = 0;
        }
        self.valid = (self.valid + 1).min(self.samples.len());
    }

    /// Logical invalidation only: callback reset is O(1), with no buffer clearing.
    pub fn reset(&mut self) {
        self.write = 0;
        self.valid = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_and_fractional_reads_wrap_and_reset_deterministically() {
        let mut line = FractionalDelayLine::new(0.01, 8_000.0).unwrap();
        line.write(1.0);
        assert_eq!(line.read(1.0), 1.0);
        assert_eq!(line.read(1.5), 0.5);
        for i in 0..100 {
            line.write(i as f32);
        }
        assert_eq!(line.read(1.0), 99.0);
        line.reset();
        assert_eq!(line.read(1.0), 0.0);
        line.write(2.0);
        assert_eq!(line.read(1.0), 2.0);
    }

    #[test]
    fn rejects_invalid_dimensions_and_reads_outside_capacity() {
        assert!(FractionalDelayLine::new(f32::NAN, 48_000.0).is_err());
        let line = FractionalDelayLine::new(0.01, 8_000.0).unwrap();
        assert_eq!(line.read(f32::NAN), 0.0);
        assert_eq!(line.read(100.0), 0.0);
    }
}
