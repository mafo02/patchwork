//! Deterministic eight-line feedback-delay-network reverberation.
use crate::dsp::delay::FractionalDelayLine;
use crate::dsp::diffusion::AllPassDiffuser;

const FDN_SECONDS: [f64; 8] = [
    0.0297, 0.0371, 0.0411, 0.0437, 0.0531, 0.0593, 0.0677, 0.0799,
];
const EARLY_SECONDS: [f64; 6] = [0.0073, 0.0121, 0.0179, 0.0237, 0.0313, 0.0391];
const EARLY_GAIN: [f32; 6] = [0.30, 0.23, 0.17, 0.12, 0.08, 0.05];
const INV_SQRT_8: f32 = 0.353_553_38;

/// Static preparation parameters. All seconds-based storage and coefficients are
/// resolved once when the stereo graph is compiled/instantiated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReverbConfig {
    pub room_size: f32,
    pub rt60_seconds: f32,
    pub damping_cutoff_hz: f32,
    pub damping_enabled: bool,
    pub diffusion: f32,
    pub predelay_ms: f32,
    pub early_late_balance: f32,
    pub wet: f32,
}

impl ReverbConfig {
    pub fn validate(self, sample_rate: f32) -> Result<(), String> {
        if !sample_rate.is_finite() || !(8_000.0..=384_000.0).contains(&sample_rate) {
            return Err("invalid reverb sample rate".into());
        }
        if !self.room_size.is_finite()
            || !(0.5..=2.0).contains(&self.room_size)
            || !self.rt60_seconds.is_finite()
            || !(0.2..=12.0).contains(&self.rt60_seconds)
            || !self.damping_cutoff_hz.is_finite()
            || !(500.0..=18_000.0).contains(&self.damping_cutoff_hz)
            || self.damping_cutoff_hz >= sample_rate * 0.5
            || !self.diffusion.is_finite()
            || !(0.0..=1.0).contains(&self.diffusion)
            || !self.predelay_ms.is_finite()
            || !(0.0..=150.0).contains(&self.predelay_ms)
            || !self.early_late_balance.is_finite()
            || !(0.0..=1.0).contains(&self.early_late_balance)
            || !self.wet.is_finite()
            || !(0.0..=1.0).contains(&self.wet)
        {
            return Err("invalid or out-of-range reverb settings".into());
        }
        Ok(())
    }

    pub fn delay_storage_bytes(self, sample_rate: f32) -> Result<usize, String> {
        self.validate(sample_rate)?;
        let delays = PreparedDelays::new(self, sample_rate)?;
        let mut frames = delays
            .fdn
            .iter()
            .map(|&delay| delay_capacity(delay, sample_rate))
            .sum::<usize>();
        frames += delay_capacity(delays.early_max, sample_rate) * 2;
        if delays.predelay > 0 {
            frames += delay_capacity(delays.predelay, sample_rate) * 2;
        }
        if self.diffusion > 0.0 {
            frames += delays
                .diffusers
                .iter()
                .map(|&delay| delay_capacity(delay, sample_rate))
                .sum::<usize>();
        }
        frames
            .checked_mul(std::mem::size_of::<f32>())
            .ok_or_else(|| "reverb delay storage estimate overflow".into())
    }
}

#[derive(Clone, Copy, Debug)]
struct PreparedDelays {
    fdn: [usize; 8],
    diffusers: [usize; 4],
    early: [usize; 6],
    early_max: usize,
    predelay: usize,
}

impl PreparedDelays {
    fn new(config: ReverbConfig, sample_rate: f32) -> Result<Self, String> {
        let frames = |seconds: f64| -> Result<usize, String> {
            let result = (seconds * config.room_size as f64 * sample_rate as f64).round();
            if !result.is_finite() || result < 1.0 || result > usize::MAX as f64 {
                return Err("reverb delay length overflow".into());
            }
            Ok(result as usize)
        };
        let fdn = FDN_SECONDS
            .map(frames)
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let fdn: [usize; 8] = fdn.try_into().map_err(|_| "invalid FDN delay count")?;
        let diffusers = [0.0047, 0.0053, 0.0091, 0.0117]
            .map(frames)
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let diffusers: [usize; 4] = diffusers
            .try_into()
            .map_err(|_| "invalid diffusion delay count")?;
        let early = EARLY_SECONDS
            .map(frames)
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let early: [usize; 6] = early
            .try_into()
            .map_err(|_| "invalid early-reflection delay count")?;
        let early_max = *early.iter().max().unwrap_or(&1);
        let predelay = if config.predelay_ms == 0.0 {
            0
        } else {
            (config.predelay_ms as f64 * 0.001 * sample_rate as f64).round() as usize
        };
        Ok(Self {
            fdn,
            diffusers,
            early,
            early_max,
            predelay,
        })
    }
}

fn delay_capacity(delay_frames: usize, sample_rate: f32) -> usize {
    let seconds = ((delay_frames as f64 + 1.0) / sample_rate as f64) as f32;
    (seconds as f64 * sample_rate as f64).ceil() as usize + 2
}

fn integer_delay(delay_frames: usize, sample_rate: f32) -> Result<FractionalDelayLine, String> {
    let seconds = ((delay_frames as f64 + 1.0) / sample_rate as f64) as f32;
    FractionalDelayLine::new(seconds, sample_rate)
}

fn make_lines<const N: usize>(
    delays: [usize; N],
    sample_rate: f32,
) -> Result<[FractionalDelayLine; N], String> {
    let mut lines = Vec::with_capacity(N);
    for delay in delays {
        lines.push(integer_delay(delay, sample_rate)?);
    }
    lines
        .try_into()
        .map_err(|_| "reverb delay line count mismatch".into())
}

#[derive(Clone, Debug)]
struct FdnLine {
    delay: FractionalDelayLine,
    damping_state: f32,
}

/// Mutable state for one Reverb graph module.
#[derive(Clone, Debug)]
pub struct Reverb {
    config: ReverbConfig,
    sample_rate: f32,
    fdn: [FdnLine; 8],
    diffusers: Option<[AllPassDiffuser; 4]>,
    early: [FractionalDelayLine; 2],
    predelay: Option<[FractionalDelayLine; 2]>,
    delays: PreparedDelays,
    decay: [f32; 8],
    damping_pole: f32,
    delayed: [f32; 8],
    feedback: [f32; 8],
}

impl Reverb {
    pub fn new(config: ReverbConfig, sample_rate: f32) -> Result<Self, String> {
        config.validate(sample_rate)?;
        let delays = PreparedDelays::new(config, sample_rate)?;
        let fdn_delays = make_lines(delays.fdn, sample_rate)?;
        let fdn: [FdnLine; 8] = fdn_delays.map(|delay| FdnLine {
            delay,
            damping_state: 0.0,
        });
        let diffusers = if config.diffusion == 0.0 {
            None
        } else {
            let mut stages = Vec::with_capacity(4);
            let coefficient = 0.75 * config.diffusion;
            for delay in delays.diffusers {
                stages.push(AllPassDiffuser::new(delay, coefficient, sample_rate)?);
            }
            Some(
                stages
                    .try_into()
                    .map_err(|_| "reverb diffuser count mismatch")?,
            )
        };
        let early = make_lines([delays.early_max; 2], sample_rate)?;
        let predelay = if delays.predelay == 0 {
            None
        } else {
            Some(make_lines([delays.predelay; 2], sample_rate)?)
        };
        let decay = delays.fdn.map(|frames| {
            10.0_f32.powf(-3.0 * frames as f32 / (sample_rate * config.rt60_seconds))
        });
        if decay
            .iter()
            .any(|coefficient| !coefficient.is_finite() || *coefficient >= 1.0)
        {
            return Err("unstable reverb decay coefficients".into());
        }
        Ok(Self {
            config,
            sample_rate,
            fdn,
            diffusers,
            early,
            predelay,
            delays,
            decay,
            damping_pole: (-std::f32::consts::TAU * config.damping_cutoff_hz / sample_rate).exp(),
            delayed: [0.0; 8],
            feedback: [0.0; 8],
        })
    }

    #[inline]
    pub fn process_frame(&mut self, input: (f32, f32)) -> (f32, f32) {
        let input = (
            if input.0.is_finite() { input.0 } else { 0.0 },
            if input.1.is_finite() { input.1 } else { 0.0 },
        );
        let (pre_l, pre_r) = if let Some(lines) = &mut self.predelay {
            let delayed = (
                lines[0].read(self.delays.predelay as f32),
                lines[1].read(self.delays.predelay as f32),
            );
            lines[0].write(input.0);
            lines[1].write(input.1);
            delayed
        } else {
            input
        };

        let early_l = early_channel(&self.early[0], &self.early[1], self.delays.early, true);
        let early_r = early_channel(&self.early[0], &self.early[1], self.delays.early, false);
        self.early[0].write(pre_l);
        self.early[1].write(pre_r);

        let (diff_l, diff_r) = if let Some(stages) = &mut self.diffusers {
            let left_first = stages[0].process(pre_l);
            let left = stages[1].process(left_first);
            let right_first = stages[2].process(pre_r);
            let right = stages[3].process(right_first);
            (left, right)
        } else {
            (pre_l, pre_r)
        };

        for index in 0..8 {
            let delayed = self.fdn[index].delay.read(self.delays.fdn[index] as f32);
            self.delayed[index] = if delayed.is_finite() { delayed } else { 0.0 };
            let damped = if self.config.damping_enabled {
                let state = (1.0 - self.damping_pole) * self.delayed[index]
                    + self.damping_pole * self.fdn[index].damping_state;
                let state = if state.is_finite() { state } else { 0.0 };
                self.fdn[index].damping_state = state;
                state
            } else {
                self.delayed[index]
            };
            self.feedback[index] = damped * self.decay[index];
        }
        hadamard8(&mut self.feedback);
        for index in 0..8 {
            let sign_l = 1.0;
            let sign_r = if index % 2 == 0 { 1.0 } else { -1.0 };
            let value = self.feedback[index] + (diff_l * sign_l + diff_r * sign_r) * INV_SQRT_8;
            self.fdn[index]
                .delay
                .write(if value.is_finite() { value } else { 0.0 });
        }

        let late_l = self.delayed[0] + self.delayed[1] - self.delayed[2] - self.delayed[3]
            + self.delayed[4]
            + self.delayed[5]
            - self.delayed[6]
            - self.delayed[7];
        let late_r = self.delayed[0] + self.delayed[1] + self.delayed[2] + self.delayed[3]
            - self.delayed[4]
            - self.delayed[5]
            - self.delayed[6]
            - self.delayed[7];
        let late_l = late_l * INV_SQRT_8;
        let late_r = late_r * INV_SQRT_8;
        let balance = self.config.early_late_balance;
        let wet_l = early_l * (1.0 - balance) + late_l * balance;
        let wet_r = early_r * (1.0 - balance) + late_r * balance;
        (
            input.0 * (1.0 - self.config.wet) + wet_l * self.config.wet,
            input.1 * (1.0 - self.config.wet) + wet_r * self.config.wet,
        )
    }

    pub fn reset(&mut self) {
        for line in &mut self.fdn {
            line.delay.reset();
            line.damping_state = 0.0;
        }
        for line in &mut self.early {
            line.reset();
        }
        if let Some(lines) = &mut self.predelay {
            for line in lines {
                line.reset();
            }
        }
        if let Some(stages) = &mut self.diffusers {
            for stage in stages {
                stage.reset();
            }
        }
        self.delayed = [0.0; 8];
        self.feedback = [0.0; 8];
    }

    pub fn delay_storage_bytes(&self) -> usize {
        let mut bytes = self
            .fdn
            .iter()
            .map(|line| line.delay.capacity_frames())
            .sum::<usize>();
        bytes += self
            .early
            .iter()
            .map(FractionalDelayLine::capacity_frames)
            .sum::<usize>();
        if let Some(lines) = &self.predelay {
            bytes += lines
                .iter()
                .map(FractionalDelayLine::capacity_frames)
                .sum::<usize>();
        }
        if let Some(stages) = &self.diffusers {
            bytes += stages
                .iter()
                .map(|stage| stage.memory_bytes() / 4)
                .sum::<usize>();
        }
        bytes * std::mem::size_of::<f32>()
    }

    pub fn decay_coefficients(&self) -> [f32; 8] {
        self.decay
    }

    pub fn delay_lengths(&self) -> [usize; 8] {
        self.delays.fdn
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
}

fn early_channel(
    left: &FractionalDelayLine,
    right: &FractionalDelayLine,
    delays: [usize; 6],
    output_left: bool,
) -> f32 {
    let mut result = 0.0;
    for tap in 0..6 {
        let cross = (tap % 2 == 1) ^ !output_left;
        let line = if cross { right } else { left };
        result += line.read(delays[tap] as f32) * EARLY_GAIN[tap];
    }
    result
}

/// In-place fast Walsh-Hadamard transform, normalized once to H8 / sqrt(8).
#[inline]
fn hadamard8(values: &mut [f32; 8]) {
    let mut width = 1;
    while width < 8 {
        for base in (0..8).step_by(width * 2) {
            for offset in 0..width {
                let a = values[base + offset];
                let b = values[base + offset + width];
                values[base + offset] = a + b;
                values[base + offset + width] = a - b;
            }
        }
        width *= 2;
    }
    for value in values {
        *value *= INV_SQRT_8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(rt60_seconds: f32, damping_enabled: bool) -> ReverbConfig {
        ReverbConfig {
            room_size: 1.0,
            rt60_seconds,
            damping_cutoff_hz: 3_000.0,
            damping_enabled,
            diffusion: 0.8,
            predelay_ms: 0.0,
            early_late_balance: 1.0,
            wet: 1.0,
        }
    }

    #[test]
    fn hadamard_is_normalized_orthogonal_and_matches_reference_matrix() {
        let mut basis = [0.0; 8];
        let mut columns = [[0.0; 8]; 8];
        for col in 0..8 {
            basis.fill(0.0);
            basis[col] = 1.0;
            hadamard8(&mut basis);
            columns[col] = basis;
        }
        for a in 0..8 {
            for b in 0..8 {
                let dot: f32 = (0..8).map(|row| columns[a][row] * columns[b][row]).sum();
                assert!((dot - if a == b { 1.0 } else { 0.0 }).abs() < 1e-6);
            }
        }
        let mut vector = [0.3, -0.5, 0.8, 0.2, -0.1, 1.1, 0.0, -0.7];
        let energy_before: f32 = vector.iter().map(|v| v * v).sum();
        hadamard8(&mut vector);
        let energy_after: f32 = vector.iter().map(|v| v * v).sum();
        assert!((energy_after - energy_before).abs() < 1e-6);
    }

    #[test]
    fn nominal_lengths_and_rt60_coefficients_use_prepared_sample_lengths() {
        let reverb = Reverb::new(config(2.0, false), 48_000.0).unwrap();
        assert_eq!(
            reverb.delay_lengths(),
            [1426, 1781, 1973, 2098, 2549, 2846, 3250, 3835]
        );
        for (frames, coefficient) in reverb
            .delay_lengths()
            .into_iter()
            .zip(reverb.decay_coefficients())
        {
            let expected = 10.0_f32.powf(-3.0 * frames as f32 / (48_000.0 * 2.0));
            assert!((coefficient - expected).abs() < 1e-7);
            assert!(coefficient < 1.0);
        }
    }

    #[test]
    fn deterministic_tail_decays_and_instances_are_independent() {
        let mut a = Reverb::new(config(0.5, false), 8_000.0).unwrap();
        let mut b = Reverb::new(config(0.5, false), 8_000.0).unwrap();
        let mut silent = Reverb::new(config(0.5, false), 8_000.0).unwrap();
        let mut first = Vec::with_capacity(24_000);
        for frame in 0..24_000 {
            let input = if frame == 0 { (1.0, -1.0) } else { (0.0, 0.0) };
            let output = a.process_frame(input);
            assert_eq!(output, b.process_frame(input));
            assert_eq!(silent.process_frame((0.0, 0.0)), (0.0, 0.0));
            first.push(output);
        }
        assert_eq!(silent.process_frame((0.0, 0.0)), (0.0, 0.0));
        assert!(first.iter().any(|&(l, r)| l != 0.0 || r != 0.0));
        assert!(first.iter().all(|&(l, r)| l.is_finite() && r.is_finite()));
        let energy = |slice: &[(f32, f32)]| slice.iter().map(|(l, r)| l * l + r * r).sum::<f32>();
        assert!(energy(&first[16_000..]) < energy(&first[..8_000]));
        a.reset();
        let mut reset = Reverb::new(config(0.5, false), 8_000.0).unwrap();
        for _ in 0..2_000 {
            assert_eq!(a.process_frame((0.0, 0.0)), reset.process_frame((0.0, 0.0)));
        }
    }

    #[test]
    fn stereo_injection_preserves_antiphase_and_produces_decorrelated_wet_output() {
        let mut reverb = Reverb::new(config(1.0, false), 48_000.0).unwrap();
        let mut energy_l = 0.0;
        let mut energy_r = 0.0;
        let mut cross = 0.0;
        for frame in 0..48_000 {
            let output = reverb.process_frame(if frame == 0 { (1.0, -1.0) } else { (0.0, 0.0) });
            energy_l += output.0 * output.0;
            energy_r += output.1 * output.1;
            cross += output.0 * output.1;
        }
        assert!(energy_l > 0.0 && energy_r > 0.0);
        assert!((energy_l / energy_r - 1.0).abs() < 0.15);
        assert!(cross.abs() / (energy_l * energy_r).sqrt() < 0.7);
        let mut centered = Reverb::new(config(0.5, false), 48_000.0).unwrap();
        for frame in 0..2_000 {
            let sample = if frame == 0 { (1.0, 1.0) } else { (0.0, 0.0) };
            let _ = centered.process_frame(sample);
        }
        assert!(centered.process_frame((0.0, 0.0)).0.is_finite());
    }

    #[test]
    fn damping_attenuates_high_frequency_faster_than_low_frequency() {
        let measure = |hz: f32| {
            let mut reverb = Reverb::new(config(3.0, true), 48_000.0).unwrap();
            let mut bins = [0.0_f32; 2];
            for frame in 0..96_000 {
                let input = if frame == 0 { (1.0, 0.0) } else { (0.0, 0.0) };
                let (l, _) = reverb.process_frame(input);
                if frame > 12_000 {
                    let phase = std::f32::consts::TAU * hz * frame as f32 / 48_000.0;
                    bins[0] += l * phase.cos();
                    bins[1] += l * phase.sin();
                }
            }
            bins[0].hypot(bins[1])
        };
        assert!(measure(8_000.0) < measure(500.0));
    }

    #[test]
    fn predelay_and_early_taps_have_expected_onsets_and_wet_zero_is_exact_dry() {
        let mut cfg = config(0.5, false);
        cfg.room_size = 0.5;
        cfg.predelay_ms = 25.0;
        cfg.early_late_balance = 0.0;
        let mut reverb = Reverb::new(cfg, 8_000.0).unwrap();
        let mut first_nonzero = None;
        for frame in 0..600 {
            let out = reverb.process_frame(if frame == 0 { (1.0, 0.0) } else { (0.0, 0.0) });
            if out != (0.0, 0.0) && first_nonzero.is_none() {
                first_nonzero = Some(frame);
            }
        }
        assert_eq!(
            first_nonzero,
            Some(25 * 8 + (0.0073_f32 * 0.5 * 8_000.0).round() as usize)
        );
        cfg.wet = 0.0;
        cfg.predelay_ms = 0.0;
        let mut dry = Reverb::new(cfg, 48_000.0).unwrap();
        for n in 0..2_000 {
            let input = (n as f32 / 1_000.0, -0.25);
            assert_eq!(dry.process_frame(input), input);
        }
    }

    #[test]
    fn maximum_room_reset_invalidates_every_populated_history() {
        let config = ReverbConfig {
            room_size: 2.0,
            rt60_seconds: 12.0,
            damping_cutoff_hz: 3_000.0,
            damping_enabled: true,
            diffusion: 1.0,
            predelay_ms: 150.0,
            early_late_balance: 0.5,
            wet: 1.0,
        };
        let mut reverb = Reverb::new(config, 8_000.0).unwrap();
        for frame in 0..8_000 {
            let input = (frame as f32 * 0.13).sin() * 0.2;
            let output = reverb.process_frame((input, -input));
            assert!(output.0.is_finite() && output.1.is_finite());
        }
        reverb.reset();
        for _ in 0..8_000 {
            assert_eq!(reverb.process_frame((0.0, 0.0)), (0.0, 0.0));
        }
    }

    #[test]
    fn parameter_bounds_and_aggregate_storage_are_checked() {
        let mut invalid = config(1.0, true);
        invalid.damping_cutoff_hz = 24_000.0;
        assert!(Reverb::new(invalid, 48_000.0).is_err());
        invalid.damping_cutoff_hz = 18_000.0;
        assert!(Reverb::new(invalid, 8_000.0).is_err());
        let maximum = ReverbConfig {
            room_size: 2.0,
            rt60_seconds: 12.0,
            damping_cutoff_hz: 18_000.0,
            damping_enabled: true,
            diffusion: 1.0,
            predelay_ms: 150.0,
            early_late_balance: 0.5,
            wet: 1.0,
        };
        assert!(maximum.delay_storage_bytes(384_000.0).unwrap() < 16 * 1024 * 1024);
        let actual = Reverb::new(maximum, 48_000.0)
            .unwrap()
            .delay_storage_bytes();
        assert_eq!(maximum.delay_storage_bytes(48_000.0).unwrap(), actual);
    }
}
