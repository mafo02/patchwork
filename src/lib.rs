//! Deterministic musical engine, independent of devices and presentation.
pub mod audition;
pub mod graph;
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
pub mod dsp;
pub use graph::GraphEngine as Engine;
#[derive(Clone, Copy, Debug)]
pub struct NoteEvent {
    pub sample: u64,
    pub note: u8,
    pub on: bool,
    pub velocity: f32,
    pub gate_frames: u64,
}
pub fn render_events(
    e: &mut Engine,
    out: &mut [f32],
    events: &[NoteEvent],
    block: usize,
) -> Result<(), String> {
    if !out.len().is_multiple_of(2) {
        return Err("offline output must contain stereo frames".into());
    }
    if events.len() > 65_536 {
        return Err("event list exceeds execution limit".into());
    }
    if events.windows(2).any(|w| w[0].sample > w[1].sample) {
        return Err("events must be ordered by sample time".into());
    }
    if events.iter().any(|event| {
        event.note > 127 || !event.velocity.is_finite() || !(0.0..=1.0).contains(&event.velocity)
    }) {
        return Err("invalid note event".into());
    }
    if events
        .iter()
        .any(|event| event.gate_frames > 0 && event.sample.checked_add(event.gate_frames).is_none())
    {
        return Err("note gate deadline overflow".into());
    }
    let total = out.len() / 2;
    let mut pos = 0;
    let mut ix = 0;
    while pos < total {
        while ix < events.len() && events[ix].sample < e.sample_clock() {
            ix += 1;
        }
        while ix < events.len() && events[ix].sample == e.sample_clock() {
            let x = events[ix];
            if x.on {
                let _ = e.note_on_velocity(
                    x.note,
                    x.velocity,
                    (x.gate_frames > 0).then_some(x.gate_frames),
                );
            } else {
                e.note_off(x.note)
            }
            ix += 1
        }
        let n = (total - pos).min(block.max(1)).min(
            events
                .get(ix)
                .map_or(total - pos, |x| {
                    x.sample.saturating_sub(e.sample_clock()) as usize
                })
                .max(1),
        );
        e.render(&mut out[pos * 2..(pos + n) * 2])?;
        pos += n
    }
    Ok(())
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
        x.re = dsp::osc(p, w, m, hz / 48000., pw);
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
        e.render(&mut o).unwrap();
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
        a.render(&mut x).unwrap();
        for c in y.chunks_mut(128) {
            b.render(c).unwrap()
        }
        assert_eq!(x, y)
    }
    #[test]
    fn scheduled_event_render_is_partition_independent_and_validated() {
        let events = [
            NoteEvent {
                sample: 0,
                note: 60,
                on: true,
                velocity: 0.8,
                gate_frames: 1200,
            },
            NoteEvent {
                sample: 257,
                note: 64,
                on: true,
                velocity: 1.0,
                gate_frames: 800,
            },
        ];
        let mut a = Engine::new(48000., Preset::default()).unwrap();
        let mut b = Engine::new(48000., Preset::default()).unwrap();
        let mut x = vec![0.0; 4096];
        let mut y = vec![0.0; 4096];
        render_events(&mut a, &mut x, &events, 256).unwrap();
        for block in y.chunks_mut(256) {
            render_events(&mut b, block, &events, 128).unwrap()
        }
        assert_eq!(x, y);
        let invalid = [NoteEvent {
            sample: 0,
            note: 60,
            on: true,
            velocity: f32::NAN,
            gate_frames: 0,
        }];
        assert!(render_events(&mut a, &mut [], &invalid, 64).is_err());
    }

    #[test]
    fn same_frame_note_events_preserve_submission_order_and_positive_gate_minimum() {
        let note_on = NoteEvent {
            sample: 0,
            note: 60,
            on: true,
            velocity: 0.8,
            gate_frames: 0,
        };
        let note_off = NoteEvent {
            on: false,
            ..note_on
        };
        let mut on_then_off = Engine::new(48_000.0, Preset::default()).unwrap();
        let mut off_then_on = Engine::new(48_000.0, Preset::default()).unwrap();
        let mut first = [0.0_f32; 128];
        let mut second = [0.0_f32; 128];
        render_events(&mut on_then_off, &mut first, &[note_on, note_off], 64).unwrap();
        render_events(&mut off_then_on, &mut second, &[note_off, note_on], 64).unwrap();
        assert!(first.iter().all(|sample| *sample == 0.0));
        assert!(second.iter().any(|sample| *sample != 0.0));

        let mut one_frame_gate = Engine::new(48_000.0, Preset::default()).unwrap();
        assert!(one_frame_gate.note_on(60, Some(0)).is_err());
        assert!(
            one_frame_gate
                .note_on_velocity(60, f32::NAN, Some(1))
                .is_err()
        );
        one_frame_gate.note_on(60, Some(1)).unwrap();
        let mut one_frame = [0.0_f32; 4];
        one_frame_gate.render(&mut one_frame).unwrap();
        assert_eq!(one_frame_gate.held_voices(), 0);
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
        e.render(&mut audio).unwrap();
        assert_eq!(e.held_voices(), 0);
        e.panic();
        assert_eq!(e.held_voices(), 0);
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
