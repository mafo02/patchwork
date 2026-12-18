use crate::graph::FilterMode;

#[derive(Clone, Copy, Debug, Default)]
pub struct TptSvf {
    ic1eq: f32,
    ic2eq: f32,
    cutoff: f32,
    q: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
    initialized: bool,
}

impl TptSvf {
    pub fn reset(&mut self) {
        self.ic1eq = 0.0;
        self.ic2eq = 0.0;
        self.initialized = false;
    }

    pub fn process(
        &mut self,
        input: f32,
        cutoff_hz: f32,
        q: f32,
        sample_rate: f32,
        mode: FilterMode,
    ) -> f32 {
        if !sample_rate.is_finite() || sample_rate < 8_000.0 || !input.is_finite() {
            self.reset();
            return 0.0;
        }
        let max_cutoff = 20_000.0_f32.min(sample_rate * 0.45);
        let cutoff = if cutoff_hz.is_finite() {
            cutoff_hz.clamp(20.0, max_cutoff)
        } else {
            self.cutoff.clamp(20.0, max_cutoff)
        };
        let q = if q.is_finite() {
            q.clamp(0.5, 10.0)
        } else {
            self.q.clamp(0.5, 10.0)
        };
        if !self.initialized || cutoff != self.cutoff || q != self.q {
            let g = (std::f32::consts::PI * cutoff / sample_rate).tan();
            self.k = 1.0 / q;
            self.a1 = 1.0 / (1.0 + g * (g + self.k));
            self.a2 = g * self.a1;
            self.a3 = g * self.a2;
            self.cutoff = cutoff;
            self.q = q;
            self.initialized = true;
        }

        let v3 = input - self.ic2eq;
        let v1 = self.a1 * self.ic1eq + self.a2 * v3;
        let v2 = self.ic2eq + self.a2 * self.ic1eq + self.a3 * v3;
        self.ic1eq = 2.0 * v1 - self.ic1eq;
        self.ic2eq = 2.0 * v2 - self.ic2eq;

        let output = match mode {
            FilterMode::LowPass => v2,
            FilterMode::BandPass => v1,
            FilterMode::HighPass => input - self.k * v1 - v2,
        };
        if output.is_finite() && self.ic1eq.is_finite() && self.ic2eq.is_finite() {
            output
        } else {
            self.reset();
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(input_hz: f32, cutoff_hz: f32, q: f32, mode: FilterMode) -> f32 {
        let sr = 48_000.0;
        let mut filter = TptSvf::default();
        let mut input_energy = 0.0_f64;
        let mut output_energy = 0.0_f64;
        for n in 0..sr as usize {
            let input = (std::f32::consts::TAU * input_hz * n as f32 / sr).sin();
            let output = filter.process(input, cutoff_hz, q, sr, mode);
            if n > 4000 {
                input_energy += (input as f64).powi(2);
                output_energy += (output as f64).powi(2);
            }
        }
        (output_energy / input_energy).sqrt() as f32
    }

    #[test]
    fn three_modes_have_expected_frequency_responses() {
        assert!(
            response(
                100.0,
                1000.0,
                std::f32::consts::FRAC_1_SQRT_2,
                FilterMode::LowPass
            ) > 0.98
        );
        assert!(
            response(
                8000.0,
                1000.0,
                std::f32::consts::FRAC_1_SQRT_2,
                FilterMode::LowPass
            ) < 0.08
        );
        assert!(
            response(
                100.0,
                1000.0,
                std::f32::consts::FRAC_1_SQRT_2,
                FilterMode::HighPass
            ) < 0.08
        );
        assert!(
            response(
                8000.0,
                1000.0,
                std::f32::consts::FRAC_1_SQRT_2,
                FilterMode::HighPass
            ) > 0.98
        );
        assert!(
            response(
                1000.0,
                1000.0,
                std::f32::consts::FRAC_1_SQRT_2,
                FilterMode::BandPass
            ) > 0.65
        );
        assert!(
            response(1000.0, 1000.0, 8.0, FilterMode::LowPass)
                > response(
                    1000.0,
                    1000.0,
                    std::f32::consts::FRAC_1_SQRT_2,
                    FilterMode::LowPass
                ) * 2.0
        );
    }

    #[test]
    fn impulse_modulation_and_reset_remain_finite() {
        let mut filter = TptSvf::default();
        for n in 0..48_000 {
            let input = if n == 0 { 1.0 } else { 0.0 };
            let output = filter.process(
                input,
                if n % 2 == 0 { 20.0 } else { 20_000.0 },
                10.0,
                48_000.0,
                FilterMode::BandPass,
            );
            assert!(output.is_finite());
        }
        filter.reset();
        assert_eq!(
            filter.process(
                0.0,
                1000.0,
                std::f32::consts::FRAC_1_SQRT_2,
                48_000.0,
                FilterMode::LowPass
            ),
            0.0
        );
    }

    #[test]
    fn invalid_dynamic_values_are_clamped_or_replaced() {
        let mut filter = TptSvf::default();
        let safe = filter.process(
            1.0,
            1000.0,
            std::f32::consts::FRAC_1_SQRT_2,
            48_000.0,
            FilterMode::LowPass,
        );
        assert!(
            filter
                .process(0.0, f32::NAN, f32::INFINITY, 48_000.0, FilterMode::LowPass)
                .is_finite()
        );
        filter.reset();
        let clamped = filter.process(1.0, 90_000.0, 50.0, 48_000.0, FilterMode::LowPass);
        let at_limit = filter.process(1.0, 20_000.0, 10.0, 48_000.0, FilterMode::LowPass);
        assert!(safe.is_finite() && clamped.is_finite() && at_limit.is_finite());
    }

    #[test]
    fn filter_state_is_independent_and_sample_order_is_partition_free() {
        let mut a = TptSvf::default();
        let mut b = TptSvf::default();
        let mut input = Vec::with_capacity(4096);
        for n in 0..4096 {
            input.push(if n == 0 { 1.0 } else { 0.0 });
        }
        let mut whole = Vec::with_capacity(input.len());
        for sample in &input {
            whole.push(a.process(*sample, 700.0, 3.0, 48_000.0, FilterMode::LowPass));
        }
        let mut partitioned = Vec::with_capacity(input.len());
        let mut start = 0;
        for block in [17, 256, 511, 1024, 2288] {
            let end = (start + block).min(input.len());
            for sample in &input[start..end] {
                partitioned.push(b.process(*sample, 700.0, 3.0, 48_000.0, FilterMode::LowPass));
            }
            start = end;
        }
        assert_eq!(whole, partitioned);
        let mut driven = TptSvf::default();
        let mut independent = TptSvf::default();
        let _ = driven.process(1.0, 700.0, 3.0, 48_000.0, FilterMode::LowPass);
        assert_eq!(
            independent.process(0.0, 700.0, 3.0, 48_000.0, FilterMode::LowPass),
            0.0
        );
        assert_eq!(independent.ic1eq, 0.0);
        assert_eq!(independent.ic2eq, 0.0);
    }
}
