#[derive(Clone, Copy, Debug, Default)]
pub struct WhiteNoise {
    state: u64,
}

impl WhiteNoise {
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9e37_79b9_7f4a_7c15
            } else {
                seed
            },
        }
    }

    /// Xorshift64* has a fixed, inexpensive sequence and is not cryptographic.
    pub fn next_bipolar(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        let random = x.wrapping_mul(0x2545_f491_4f6c_dd1d);
        let unit = (random >> 40) as u32 as f32 / 16_777_216.0;
        unit * 2.0 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xorshift_noise_is_reproducible_independent_and_uniform() {
        let mut a = WhiteNoise::new(0x1234);
        let mut again = WhiteNoise::new(0x1234);
        let mut other = WhiteNoise::new(0x1235);
        let mut sum = 0.0_f64;
        let mut squares = 0.0_f64;
        let count = 200_000;
        let mut differs = false;
        for _ in 0..count {
            let x = a.next_bipolar();
            let y = again.next_bipolar();
            let z = other.next_bipolar();
            assert_eq!(x, y);
            differs |= x != z;
            assert!((-1.0..1.0).contains(&x));
            sum += x as f64;
            squares += (x as f64).powi(2);
        }
        let mean = sum / count as f64;
        let variance = squares / count as f64 - mean.powi(2);
        assert!(differs);
        assert!(mean.abs() < 0.006, "mean={mean}");
        assert!((variance - 1.0 / 3.0).abs() < 0.006, "variance={variance}");
    }
}
