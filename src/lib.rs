//! Deterministic musical engine, independent of devices and presentation.
use rustfft::{FftPlanner, num_complex::Complex};
use serde::{Deserialize, Serialize};
pub const VOICES: usize = 32;
pub const FFT_SIZE: usize = 2048;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Wave {
    #[default]
    Sine,
    Triangle,
    Saw,
    Pulse,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OscMode {
    #[default]
    Naive,
    Polyblep,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub schema_version: u32,
    pub name: String,
    pub waveform: Wave,
    pub oscillator_mode: OscMode,
    pub pulse_width: f32,
    pub tuning_semitones: i32,
    pub fine_cents: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub gain: f32,
}
impl Default for Preset {
    fn default() -> Self {
        Self {
            schema_version: 1,
            name: "default".into(),
            waveform: Wave::Sine,
            oscillator_mode: OscMode::Naive,
            pulse_width: 0.5,
            tuning_semitones: 0,
            fine_cents: 0.,
            attack: 0.01,
            decay: 0.15,
            sustain: 0.7,
            release: 0.25,
            gain: 0.16,
        }
    }
}
impl Preset {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err("unsupported preset schema".into());
        }
        if self.name.is_empty()
            || self.name.len() > 40
            || !self
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err("invalid preset name".into());
        }
        if !(0.05..=0.95).contains(&self.pulse_width)
            || !(-24..=24).contains(&self.tuning_semitones)
            || !(-100.0..=100.0).contains(&self.fine_cents)
            || !(0.0..=5.0).contains(&self.attack)
            || !(0.0..=5.0).contains(&self.decay)
            || !(0.0..=1.0).contains(&self.sustain)
            || !(0.0..=5.0).contains(&self.release)
            || !(0.0..=0.16).contains(&self.gain)
        {
            return Err("invalid or out-of-range preset parameter".into());
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}
#[derive(Clone, Copy, Debug)]
struct Env {
    level: f32,
    stage: Stage,
    release_start: f32,
}
impl Default for Env {
    fn default() -> Self {
        Self {
            level: 0.,
            stage: Stage::Idle,
            release_start: 0.,
        }
    }
}
impl Env {
    fn on(&mut self) {
        self.level = 0.;
        self.stage = Stage::Attack
    }
    fn off(&mut self) {
        if !matches!(self.stage, Stage::Idle | Stage::Release) {
            self.release_start = self.level;
            self.stage = Stage::Release
        }
    }
    fn tick(&mut self, p: &Preset, sr: f32) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                if p.attack == 0. {
                    self.level = 1.;
                    self.stage = Stage::Decay
                } else {
                    self.level += 1. / (sr * p.attack);
                    if self.level >= 1. {
                        self.level = 1.;
                        self.stage = Stage::Decay
                    }
                }
            }
            Stage::Decay => {
                if p.decay == 0. {
                    self.level = p.sustain;
                    self.stage = Stage::Sustain
                } else {
                    self.level -= (1. - p.sustain) / (sr * p.decay);
                    if self.level <= p.sustain {
                        self.level = p.sustain;
                        self.stage = Stage::Sustain
                    }
                }
            }
            Stage::Sustain => self.level = p.sustain,
            Stage::Release => {
                if p.release == 0. {
                    self.level = 0.;
                    self.stage = Stage::Idle
                } else {
                    self.level -= self.release_start / (sr * p.release);
                    if self.level <= 0. {
                        self.level = 0.;
                        self.stage = Stage::Idle
                    }
                }
            }
        }
        self.level
    }
}
#[derive(Clone, Copy, Debug)]
struct Voice {
    phase: f64,
    hz: f32,
    target: f32,
    note: i16,
    held: bool,
    age: u64,
    gate: u64,
    env: Env,
    last: f32,
    fade_from: f32,
    fade: u32,
}
impl Default for Voice {
    fn default() -> Self {
        Self {
            phase: 0.,
            hz: 440.,
            target: 440.,
            note: -1,
            held: false,
            age: 0,
            gate: u64::MAX,
            env: Env::default(),
            last: 0.,
            fade_from: 0.,
            fade: 0,
        }
    }
}
pub struct Engine {
    pub sample_rate: f32,
    pub preset: Preset,
    voices: [Voice; VOICES],
    clock: u64,
    age: u64,
    gain: f32,
    pulse: f32,
    peak: f32,
    previous_wave: Wave,
    wave_fade: u32,
}
impl Engine {
    pub fn new(sample_rate: f32, preset: Preset) -> Result<Self, String> {
        preset.validate()?;
        if !sample_rate.is_finite() || sample_rate < 8000. {
            return Err("invalid sample rate".into());
        }
        let initial_wave = preset.waveform;
        Ok(Self {
            sample_rate,
            preset,
            voices: [Voice::default(); VOICES],
            clock: 0,
            age: 0,
            gain: 0.,
            pulse: 0.5,
            peak: 0.,
            previous_wave: initial_wave,
            wave_fade: 0,
        })
    }
    pub fn note_frequency(&self, n: u8) -> f32 {
        440. * 2f32.powf(
            (n as f32 - 69. + self.preset.tuning_semitones as f32 + self.preset.fine_cents / 100.)
                / 12.,
        )
    }
    pub fn note_on(&mut self, n: u8, gate: Option<u64>) -> Result<(), String> {
        if n > 127 {
            return Err("MIDI note outside 0..127".into());
        }
        let ix = self
            .voices
            .iter()
            .position(|v| v.note == n as i16 && v.held)
            .or_else(|| {
                self.voices
                    .iter()
                    .position(|v| matches!(v.env.stage, Stage::Idle))
            })
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| matches!(v.env.stage, Stage::Release))
                    .min_by_key(|(i, v)| (v.age, *i))
                    .map(|(i, _)| i)
            })
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(i, v)| (v.age, *i))
                    .unwrap()
                    .0
            });
        let hz = self.note_frequency(n);
        let v = &mut self.voices[ix];
        if v.note >= 0 {
            v.fade_from = v.last;
            v.fade = 64
        }
        v.note = n as i16;
        v.held = true;
        v.age = self.age;
        self.age += 1;
        v.target = hz;
        v.gate = gate.map_or(u64::MAX, |g| self.clock + g);
        v.env.on();
        Ok(())
    }
    pub fn note_off(&mut self, n: u8) {
        for v in &mut self.voices {
            if v.note == n as i16 && v.held {
                v.held = false;
                v.gate = u64::MAX;
                v.env.off()
            }
        }
    }
    pub fn panic(&mut self) {
        for v in &mut self.voices {
            v.held = false;
            v.gate = u64::MAX;
            v.env.off()
        }
    }
    pub fn reset(&mut self) {
        self.voices = [Voice::default(); VOICES];
        self.clock = 0;
        self.age = 0;
        self.peak = 0.
    }
    pub fn active_voices(&self) -> usize {
        self.voices
            .iter()
            .filter(|v| !matches!(v.env.stage, Stage::Idle))
            .count()
    }
    pub fn peak(&self) -> f32 {
        self.peak
    }
    pub fn sample_clock(&self) -> u64 {
        self.clock
    }
    pub fn update(&mut self, p: Preset) -> Result<(), String> {
        p.validate()?;
        if p.waveform != self.preset.waveform {
            self.previous_wave = self.preset.waveform;
            self.wave_fade = (self.sample_rate * 0.005) as u32;
        }
        for voice in &mut self.voices {
            if voice.note >= 0 {
                voice.target = 440.0
                    * 2.0_f32.powf(
                        (voice.note as f32 - 69.0
                            + p.tuning_semitones as f32
                            + p.fine_cents / 100.0)
                            / 12.0,
                    );
            }
        }
        self.preset = p;
        Ok(())
    }
    pub fn render(&mut self, out: &mut [f32]) {
        for frame in out.as_chunks_mut::<2>().0 {
            let mut sum = 0.;
            for v in &mut self.voices {
                if v.gate != u64::MAX && self.clock >= v.gate {
                    v.held = false;
                    v.gate = u64::MAX;
                    v.env.off()
                }
                if matches!(v.env.stage, Stage::Idle) {
                    continue;
                }
                let env = v.env.tick(&self.preset, self.sample_rate);
                let dt = (v.hz as f64 / self.sample_rate as f64).min(0.499);
                let current = osc(
                    v.phase,
                    self.preset.waveform,
                    self.preset.oscillator_mode,
                    dt,
                    self.pulse as f64,
                );
                let mut s = if self.wave_fade > 0 {
                    let old = osc(
                        v.phase,
                        self.previous_wave,
                        self.preset.oscillator_mode,
                        dt,
                        self.pulse as f64,
                    );
                    let progress =
                        1.0 - self.wave_fade as f32 / (self.sample_rate * 0.005).max(1.0);
                    old * (1.0 - progress) + current * progress
                } else {
                    current
                };
                v.phase = (v.phase + dt).rem_euclid(1.);
                v.hz += (v.target - v.hz) * 0.002;
                s *= env;
                if v.fade > 0 {
                    let t = 1. - v.fade as f32 / 64.;
                    s = v.fade_from * (1. - t) + s * t;
                    v.fade -= 1
                }
                v.last = s;
                sum += s
            }
            self.gain += (self.preset.gain - self.gain) * 0.001;
            self.pulse += (self.preset.pulse_width - self.pulse) * 0.001;
            self.wave_fade = self.wave_fade.saturating_sub(1);
            let y = (sum * (1. / (VOICES as f32).sqrt()) * self.gain).clamp(-0.95, 0.95);
            self.peak = self.peak.max(y.abs());
            frame[0] = y;
            frame[1] = y;
            self.clock += 1
        }
    }
}
fn blep(x: f64, dt: f64) -> f64 {
    if x < dt {
        let t = x / dt;
        2. * t - t * t - 1.
    } else if x > 1. - dt {
        let t = (x - 1.) / dt;
        t * t + 2. * t + 1.
    } else {
        0.
    }
}
fn osc(p: f64, w: Wave, m: OscMode, dt: f64, pw: f64) -> f32 {
    let s = match w {
        Wave::Sine => (std::f64::consts::TAU * p).sin(),
        Wave::Triangle => 1. - 4. * (p - 0.5).abs(),
        Wave::Saw => {
            let x = 2. * p - 1.;
            if m == OscMode::Polyblep {
                x - blep(p, dt)
            } else {
                x
            }
        }
        Wave::Pulse => {
            let x = if p < pw { 1. } else { -1. };
            if m == OscMode::Polyblep {
                x + blep(p, dt) - blep((p - pw).rem_euclid(1.), dt)
            } else {
                x
            }
        }
    };
    s as f32
}
#[derive(Clone, Copy, Debug)]
pub struct NoteEvent {
    pub sample: u64,
    pub note: u8,
    pub on: bool,
    pub gate_frames: u64,
}
pub fn render_events(e: &mut Engine, out: &mut [f32], events: &[NoteEvent], block: usize) {
    let total = out.len() / 2;
    let mut pos = 0;
    let mut ix = 0;
    while pos < total {
        while ix < events.len() && events[ix].sample <= e.clock {
            let x = events[ix];
            if x.on {
                let _ = e.note_on(x.note, (x.gate_frames > 0).then_some(x.gate_frames));
            } else {
                e.note_off(x.note)
            }
            ix += 1
        }
        let n = (total - pos).min(block.max(1)).min(
            events
                .get(ix)
                .map_or(total - pos, |x| x.sample.saturating_sub(e.clock) as usize)
                .max(1),
        );
        e.render(&mut out[pos * 2..(pos + n) * 2]);
        pos += n
    }
}
pub fn analyze(samples: &[f32], sr: f32) -> (f32, f32, f32) {
    let peak = samples.iter().fold(0f32, |a, x| a.max(x.abs()));
    let rms = (samples.iter().map(|x| x * x).sum::<f32>() / samples.len().max(1) as f32).sqrt();
    if peak == 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FFT_SIZE);
    let mut d = vec![Complex::new(0., 0.); FFT_SIZE];
    for (i, x) in samples.iter().take(FFT_SIZE).enumerate() {
        d[i].re = *x * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT_SIZE as f32).cos())
    }
    fft.process(&mut d);
    let k = d[..FFT_SIZE / 2]
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.norm().total_cmp(&b.1.norm()))
        .map_or(0, |(i, _)| i);
    (peak, rms, k as f32 * sr / FFT_SIZE as f32)
}
pub fn spectral_energy(w: Wave, m: OscMode, bin: usize, pw: f64) -> f64 {
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FFT_SIZE);
    let mut d = vec![Complex::new(0., 0.); FFT_SIZE];
    let hz = bin as f64 * 48000. / FFT_SIZE as f64;
    let mut p = 0.;
    for x in &mut d {
        x.re = osc(p, w, m, hz / 48000., pw);
        p = (p + hz / 48000.).rem_euclid(1.)
    }
    for (i, x) in d.iter_mut().enumerate() {
        x.re *= 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT_SIZE as f32).cos()
    }
    fft.process(&mut d);
    let harm = 1024 / bin;
    d.iter()
        .enumerate()
        .skip(1)
        .take(1023)
        .filter(|(k, _)| (1..=harm).all(|h| k.abs_diff(h * bin) > 2))
        .map(|(_, x)| (x.norm() as f64 / FFT_SIZE as f64).powi(2))
        .sum()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn midi() {
        let e = Engine::new(48000., Preset::default()).unwrap();
        assert!((e.note_frequency(69) - 440.).abs() < 0.01)
    }
    #[test]
    fn polyphony_output() {
        let mut e = Engine::new(48000., Preset::default()).unwrap();
        for n in 60..92 {
            e.note_on(n, None).unwrap()
        }
        assert_eq!(e.active_voices(), 32);
        let mut o = vec![0.; 512];
        e.render(&mut o);
        assert!(o.iter().all(|x| x.is_finite() && x.abs() <= 0.95));
        e.panic()
    }
    #[test]
    fn preset_compatible() {
        let p: Preset = serde_json::from_str(include_str!("../presets/soft-sine.json")).unwrap();
        p.validate().unwrap()
    }
    #[test]
    fn blep_spectrum() {
        for wave in [Wave::Saw, Wave::Pulse] {
            for bin in [37, 137, 341] {
                assert!(
                    spectral_energy(wave, OscMode::Polyblep, bin, 0.23)
                        < spectral_energy(wave, OscMode::Naive, bin, 0.23)
                );
            }
        }
    }
    #[test]
    fn deterministic_blocks() {
        let mut a = Engine::new(48000., Preset::default()).unwrap();
        let mut b = Engine::new(48000., Preset::default()).unwrap();
        a.note_on(60, Some(500)).unwrap();
        b.note_on(60, Some(500)).unwrap();
        let mut x = vec![0.; 2048];
        let mut y = vec![0.; 2048];
        a.render(&mut x);
        for c in y.chunks_mut(128) {
            b.render(c)
        }
        assert_eq!(x, y)
    }
    #[test]
    fn adsr_gate_and_panic() {
        let mut p = Preset {
            attack: 0.0,
            decay: 0.0,
            sustain: 1.0,
            release: 0.01,
            ..Preset::default()
        };
        let mut e = Engine::new(48000.0, p.clone()).unwrap();
        e.note_on(60, Some(8)).unwrap();
        let mut audio = [0.0; 20];
        e.render(&mut audio);
        assert!(e.voices.iter().all(|voice| !voice.held));
        e.panic();
        assert!(e.voices.iter().all(|voice| !voice.held));
        p.sustain = f32::NAN;
        assert!(p.validate().is_err());
    }
    #[test]
    fn preset_examples_and_unknown_fields() {
        for json in [
            include_str!("../presets/soft-sine.json"),
            include_str!("../presets/pulse-lead.json"),
            include_str!("../presets/saw-pad.json"),
        ] {
            serde_json::from_str::<Preset>(json)
                .unwrap()
                .validate()
                .unwrap();
        }
        assert!(serde_json::from_str::<Preset>(r#"{"schema_version":1,"name":"x","waveform":"sine","oscillator_mode":"naive","pulse_width":0.5,"tuning_semitones":0,"fine_cents":0,"attack":0,"decay":0,"sustain":1,"release":0,"gain":0,"extra":1}"#).is_err());
    }
    #[test]
    fn fft_reports_sine_and_silence() {
        let sine: Vec<f32> = (0..FFT_SIZE)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / 48000.0).sin())
            .collect();
        let (peak, rms, frequency) = analyze(&sine, 48000.0);
        assert!((peak - 1.0).abs() < 0.01);
        assert!((rms - 0.707).abs() < 0.02);
        assert!((frequency - 440.0).abs() < 24.0);
        let silence = vec![0.0; FFT_SIZE];
        assert_eq!(analyze(&silence, 48000.0), (0.0, 0.0, 0.0));
    }
}
