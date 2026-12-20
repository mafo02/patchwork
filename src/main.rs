use clap::{Parser, Subcommand};
mod audition_ui;
mod response_bench;
use patchwork::{
    Engine, FFT_SIZE, NoteEvent, OscMode, Preset, Wave, analyze,
    dsp::{filter::TptSvf, noise::WhiteNoise},
    graph::{
        FilterMode, ParameterUpdate, cutoff_sweep_graph, filter_tour_graph, reference_instruments,
    },
    render_events,
};
fn measure_filter_response(mode: FilterMode, input_hz: f32, cutoff_hz: f32, q: f32) -> f32 {
    let sample_rate = 48_000.0;
    let mut filter = TptSvf::default();
    let mut input_energy = 0.0_f64;
    let mut output_energy = 0.0_f64;
    for frame in 0..sample_rate as usize {
        let input = (std::f32::consts::TAU * input_hz * frame as f32 / sample_rate).sin();
        let output = filter.process(input, cutoff_hz, q, sample_rate, mode);
        if frame > 4096 {
            input_energy += (input as f64).powi(2);
            output_energy += (output as f64).powi(2);
        }
    }
    (output_energy / input_energy).sqrt() as f32
}
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
struct CallbackMetrics {
    calls: AtomicU64,
    overruns: AtomicU64,
    frames: AtomicU64,
    min_frames: AtomicU64,
    max_frames: AtomicU64,
    min_duration: AtomicU64,
    max_duration: AtomicU64,
    errors: AtomicU64,
    invalid_buffers: AtomicU64,
    rejected_events: AtomicU64,
    render_errors: AtomicU64,
    output_peak: AtomicU32,
    pre_protection_peak: AtomicU32,
    post_effects_peak: AtomicU32,
    instrument_output_peak: AtomicU32,
    polyphonic_peak: AtomicU32,
    voice_graph_peak: AtomicU32,
    rms_sum: AtomicU64,
    output_samples: AtomicU64,
    clipping_samples: AtomicU64,
    nonfinite_samples: AtomicU64,
    histogram: [AtomicU64; 1002],
    histogram_overflow: AtomicU64,
}
const CALLBACK_ENERGY_SCALE: f64 = 2_147_483_648.0;
fn dbfs(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * amplitude.log10()
    }
}
fn print_output_statistics(label: &str, stats: patchwork::graph::OutputStatistics) {
    println!(
        "{label}: samples={} peak={:.5} ({:.2} dBFS) RMS={:.5} ({:.2} dBFS) voice_peak={:.5} instrument_voice_peak={:.5} polyphonic_peak={:.5} post_effects_pre_master_peak={:.5} pre_protection_peak={:.5} clipped_samples={} nonfinite_samples={}",
        stats.samples,
        stats.peak,
        stats.peak_dbfs,
        stats.rms,
        stats.rms_dbfs,
        stats.voice_graph_peak,
        stats.instrument_output_peak,
        stats.polyphonic_peak,
        stats.post_effects_peak,
        stats.pre_protection_peak,
        stats.clipping_samples,
        stats.nonfinite_samples
    );
}
impl CallbackMetrics {
    fn new() -> Self {
        Self {
            calls: AtomicU64::new(0),
            overruns: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            min_frames: AtomicU64::new(u64::MAX),
            max_frames: AtomicU64::new(0),
            min_duration: AtomicU64::new(u64::MAX),
            max_duration: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            invalid_buffers: AtomicU64::new(0),
            rejected_events: AtomicU64::new(0),
            render_errors: AtomicU64::new(0),
            output_peak: AtomicU32::new(0),
            pre_protection_peak: AtomicU32::new(0),
            post_effects_peak: AtomicU32::new(0),
            instrument_output_peak: AtomicU32::new(0),
            polyphonic_peak: AtomicU32::new(0),
            voice_graph_peak: AtomicU32::new(0),
            rms_sum: AtomicU64::new(0),
            output_samples: AtomicU64::new(0),
            clipping_samples: AtomicU64::new(0),
            nonfinite_samples: AtomicU64::new(0),
            histogram: std::array::from_fn(|_| AtomicU64::new(0)),
            histogram_overflow: AtomicU64::new(0),
        }
    }
    fn record(&self, elapsed: u64, frames: u64, rate: u32) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.frames.fetch_add(frames, Ordering::Relaxed);
        self.min_frames.fetch_min(frames, Ordering::Relaxed);
        self.max_frames.fetch_max(frames, Ordering::Relaxed);
        self.max_duration.fetch_max(elapsed, Ordering::Relaxed);
        self.min_duration.fetch_min(elapsed, Ordering::Relaxed);
        let deadline = frames.saturating_mul(1_000_000_000) / rate.max(1) as u64;
        if elapsed > deadline {
            self.overruns.fetch_add(1, Ordering::Relaxed);
        }
        if elapsed > 100_000_000 {
            self.histogram_overflow.fetch_add(1, Ordering::Relaxed);
        }
        self.histogram[((elapsed / 100_000).min(1001)) as usize].fetch_add(1, Ordering::Relaxed);
    }
    fn percentile(&self, q: f64) -> Option<u64> {
        let calls = self.calls.load(Ordering::Relaxed);
        if calls == 0 {
            return None;
        }
        let target = (calls as f64 * q).ceil() as u64;
        let mut total = 0;
        for (i, bucket) in self.histogram.iter().enumerate() {
            total += bucket.load(Ordering::Relaxed);
            if total >= target {
                return (i < 1001).then_some((i as u64 + 1) * 100);
            }
        }
        None
    }
    fn record_output(&self, output: &[f32], engine: &Engine) {
        let mut sum = 0.0_f64;
        let mut peak = 0.0_f32;
        for &sample in output {
            if sample.is_finite() {
                peak = peak.max(sample.abs());
                sum += (sample as f64) * (sample as f64);
            }
        }
        self.output_peak
            .fetch_max(peak.to_bits(), Ordering::Relaxed);
        self.rms_sum
            .fetch_add((sum * CALLBACK_ENERGY_SCALE) as u64, Ordering::Relaxed);
        self.output_samples
            .fetch_add(output.len() as u64, Ordering::Relaxed);
        let stats = engine.output_statistics();
        self.pre_protection_peak
            .store(stats.pre_protection_peak.to_bits(), Ordering::Relaxed);
        self.post_effects_peak
            .store(stats.post_effects_peak.to_bits(), Ordering::Relaxed);
        self.instrument_output_peak
            .store(stats.instrument_output_peak.to_bits(), Ordering::Relaxed);
        self.polyphonic_peak
            .store(stats.polyphonic_peak.to_bits(), Ordering::Relaxed);
        self.voice_graph_peak
            .store(stats.voice_graph_peak.to_bits(), Ordering::Relaxed);
        self.clipping_samples
            .store(stats.clipping_samples, Ordering::Relaxed);
        self.nonfinite_samples
            .store(stats.nonfinite_samples, Ordering::Relaxed);
    }
}
#[derive(Parser)]
#[command(name = "patchwork", version, about = "Core-first musical engine")]
struct Cli {
    #[command(subcommand)]
    cmd: Command,
}
#[derive(Subcommand)]
enum Command {
    Play {
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        notes: Option<String>,
        #[arg(long)]
        demo: Option<String>,
        #[arg(long)]
        preset: Option<String>,
        #[arg(long, default_value = "baseline")]
        instrument: String,
        #[arg(long, default_value_t = 1.0)]
        volume: f32,
        #[arg(long)]
        wave: Option<String>,
        #[arg(long, default_value_t = 1.5)]
        seconds: f32,
        #[arg(long, default_value_t = 500, value_parser = clap::value_parser!(u32).range(1..=60_000))]
        gate_ms: u32,
    },
    Render {
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        notes: Option<String>,
        #[arg(long)]
        demo: Option<String>,
        #[arg(long)]
        preset: Option<String>,
        #[arg(long, default_value = "baseline")]
        instrument: String,
        #[arg(long, default_value_t = 1.0)]
        volume: f32,
        #[arg(long)]
        wave: Option<String>,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value_t = 48000)]
        sample_rate: u32,
        #[arg(long, default_value_t = 3.)]
        seconds: f32,
    },
    Analyze {
        #[arg(long, default_value = "baseline")]
        instrument: String,
        #[arg(long, default_value = "A4")]
        note: String,
        #[arg(long, default_value = "saw")]
        wave: String,
    },
    ReverbAnalysis,
    Presets {
        #[command(subcommand)]
        cmd: PresetCommand,
    },
    Instruments {
        #[command(subcommand)]
        cmd: InstrumentCommand,
    },
    Demos,
    Bench {
        #[arg(long, default_value = "baseline")]
        instrument: String,
        #[arg(long, default_value_t = 32)]
        voices: u8,
        #[arg(long, default_value_t = false)]
        populate_delay_history: bool,
        /// Continue rendering silent Reverb input for this many seconds after the warmup tail.
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..=120))]
        silent_tail_decay_seconds: u32,
    },
    Spectral,
    Stress {
        #[arg(long, default_value = "foundation")]
        instrument: String,
        #[arg(long, default_value_t = 600, value_parser = clap::value_parser!(u32).range(1..=3_600))]
        seconds: u32,
    },
    Audition {
        #[arg(long)]
        instrument: Option<String>,
        #[arg(long)]
        preset: Option<String>,
        #[arg(long, default_value_t = 0)]
        octave: i8,
        #[arg(long, default_value_t = 0.7)]
        volume: f32,
        #[arg(long)]
        buffer_frames: Option<u32>,
        #[arg(long, default_value_t = false)]
        diagnostics: bool,
    },
    BenchResponse {
        #[arg(long, default_value = "baseline")]
        instrument: String,
        #[arg(long, value_enum, default_value = "rapid-run")]
        workload: response_bench::ResponseWorkload,
        #[arg(long)]
        buffer_frames: Option<u32>,
        #[arg(long, default_value_t = 60)]
        seconds: u32,
        #[arg(long)]
        json_output: Option<PathBuf>,
        #[arg(
            long,
            default_value_t = false,
            help = "Prewarm the selected delay using 2-second buffer capacity before panic/switch measurements"
        )]
        populate_delay_history: bool,
    },
}
#[derive(Subcommand)]
enum PresetCommand {
    List,
    Validate { name: String },
}
#[derive(Subcommand)]
enum InstrumentCommand {
    List,
    Inspect { name: String },
}
fn make_engine(
    sr: u32,
    preset: Preset,
    instrument: &str,
    volume: f32,
    demo_name: Option<&str>,
) -> Result<Engine, String> {
    preset.validate()?;
    let use_modulation_tour = demo_name == Some("modulation-tour")
        && matches!(instrument, "baseline" | "velvet-circuit-ii");
    let instrument = if instrument == "baseline" {
        match demo_name {
            Some("stereo-motion") => "velvet-circuit-stereo",
            Some("parallel-effects") => "tremor-stereo",
            Some("chorus-pad") => "velvet-circuit-chorus",
            Some("delay-tour" | "echo-tails") => "glass-tide-echo",
            Some("ping-pong" | "modulated-delay") => "signal-drift-echo",
            Some("room-tour" | "stereo-width") => "velvet-circuit",
            Some("cathedral-pad" | "reverb-tails") => "glass-tide-cathedral",
            Some("spatial-echoes") => "signal-drift-horizon",
            Some("modulation-tour" | "evolving-pad") => "velvet-circuit-ii",
            Some("delayed-vibrato" | "pulse-width-sweep") => "sid-ghost",
            Some("random-steps") => "signal-drift",
            Some("rhythmic-modulation") => "tremor",
            Some("acid-sequence" | "resonance-sweep") => "acid-wire-ii",
            Some("ladder-pad") => "copper-ladder",
            Some("saturation-tour") => "velvet-circuit-driven",
            _ => instrument,
        }
    } else {
        instrument
    };
    let graph = if use_modulation_tour {
        patchwork::graph::modulation_tour_graph(&preset)
    } else if demo_name == Some("filter-tour") {
        filter_tour_graph()
    } else if demo_name == Some("resonance-sweep") {
        reference_instruments(&preset)
            .into_iter()
            .find(|(name, _)| *name == "acid-wire-ii")
            .expect("M2.9 reference catalogue includes Acid Wire II")
            .1
    } else if demo_name == Some("cutoff-sweep") {
        cutoff_sweep_graph(&preset, 0.8)
    } else if demo_name == Some("cutoff-sweep-resonant") {
        cutoff_sweep_graph(&preset, 5.0)
    } else if instrument == "baseline" {
        patchwork::graph::baseline_graph(&preset)
    } else {
        reference_instruments(&preset)
            .into_iter()
            .find(|(name, _)| *name == instrument)
            .ok_or_else(|| format!("unknown instrument {instrument}; see `instruments list`"))?
            .1
    };
    let effects_name = match demo_name {
        Some("room-tour") => "room-tour-small",
        Some("stereo-width") => "stereo-width-normal",
        Some(
            "room-tour-small"
            | "room-tour-medium"
            | "room-tour-large"
            | "stereo-width-narrow"
            | "stereo-width-normal"
            | "stereo-width-wide",
        ) => demo_name.unwrap_or(instrument),
        _ => instrument,
    };
    let definition = patchwork::graph::InstrumentDefinition {
        id: instrument.to_string(),
        voice_graph: graph,
        effects_graph: patchwork::graph::stereo_effect_graph(effects_name),
    };
    definition
        .prepare(sr as f32)?
        .instantiate(sr as f32, volume)
}

fn comparison_effects(demo_name: Option<&str>) -> Option<(&'static [&'static str], f32)> {
    match demo_name? {
        "room-tour" => Some((
            &["room-tour-small", "room-tour-medium", "room-tour-large"],
            10.0,
        )),
        "stereo-width" => Some((
            &[
                "stereo-width-narrow",
                "stereo-width-normal",
                "stereo-width-wide",
            ],
            12.0,
        )),
        _ => None,
    }
}
fn schedule_demo_parameters(
    engine: &mut Engine,
    demo_name: Option<&str>,
    sr: u32,
    instrument: &str,
) -> Result<(), String> {
    match demo_name {
        Some("modulation-tour") if matches!(instrument, "baseline" | "velvet-circuit-ii") => {
            let sections = [
                (0, 0.0, 0.0, 0.0, 0.5),
                (3, 3.2, 0.0, 0.0, 0.5),
                (6, 0.0, 0.0, 0.42, 0.29),
                (9, 0.0, 0.0, 0.0, 0.5),
                (12, 0.0, 0.9, 0.0, 0.5),
                (15, 3.2, 0.9, 0.42, 0.29),
            ];
            for (second, vibrato, drift, pwm, pwm_offset) in sections {
                let sample = sr as u64 * second;
                for (module, scale) in [
                    ("vibrato-depth", vibrato),
                    ("drift-depth", drift),
                    ("pulse-width", pwm),
                    (
                        "filter-lfo-depth",
                        if second == 9 || second == 15 {
                            0.4
                        } else {
                            0.0
                        },
                    ),
                ] {
                    let offset = match module {
                        "pulse-width" => pwm_offset,
                        "filter-lfo-depth" => 0.3,
                        _ => 0.0,
                    };
                    engine.schedule_parameter(
                        sample,
                        module,
                        ParameterUpdate::ControlScale { scale, offset },
                    )?;
                }
            }
        }
        Some("filter-tour") => {
            for (second, off, on) in [(2, 0, 1), (4, 1, 2)] {
                engine.schedule_parameter(
                    sr as u64 * second,
                    "tour-mix",
                    ParameterUpdate::MixerGain {
                        input: off,
                        value: 0.0,
                    },
                )?;
                engine.schedule_parameter(
                    sr as u64 * second,
                    "tour-mix",
                    ParameterUpdate::MixerGain {
                        input: on,
                        value: 1.0,
                    },
                )?;
            }
        }
        Some("resonance-sweep") => {
            for (second, resonance) in [(0, 0.1), (2, 0.35), (4, 0.65), (6, 0.92)] {
                engine.schedule_parameter(
                    sr as u64 * second,
                    "filter",
                    ParameterUpdate::LadderResonance(resonance),
                )?;
            }
        }
        Some("acid-sequence") => {
            for (second, cutoff, resonance) in [
                (0, 220.0, 0.35),
                (2, 680.0, 0.55),
                (4, 1800.0, 0.78),
                (6, 420.0, 0.92),
            ] {
                engine.schedule_parameter(
                    sr as u64 * second,
                    "filter",
                    ParameterUpdate::LadderCutoff(cutoff),
                )?;
                engine.schedule_parameter(
                    sr as u64 * second,
                    "filter",
                    ParameterUpdate::LadderResonance(resonance),
                )?;
            }
        }
        Some("saturation-tour") => {
            for (second, drive, wet) in
                [(0, 0.0, 0.0), (2, 6.0, 0.5), (4, 12.0, 0.8), (6, 20.0, 1.0)]
            {
                engine.schedule_parameter(
                    sr as u64 * second,
                    "voice-drive",
                    ParameterUpdate::SaturationDrive(drive),
                )?;
                engine.schedule_parameter(
                    sr as u64 * second,
                    "voice-drive",
                    ParameterUpdate::SaturationWet(wet),
                )?;
            }
        }
        Some("parameter-movement") => {
            let (detune_module, level_module, level_update) = match instrument {
                "baseline" => ("osc", "amp", ParameterUpdate::AmplifierGain(0.08)),
                "twin" => (
                    "b",
                    "mix",
                    ParameterUpdate::MixerGain {
                        input: 1,
                        value: 0.25,
                    },
                ),
                "foundation" => (
                    "b",
                    "mix",
                    ParameterUpdate::MixerGain {
                        input: 2,
                        value: 0.25,
                    },
                ),
                _ => return Err(format!("unknown instrument {instrument}")),
            };
            engine.schedule_parameter(
                sr as u64 * 2,
                detune_module,
                ParameterUpdate::FineCents(18.0),
            )?;
            engine.schedule_parameter(sr as u64 * 4, level_module, level_update)?;
        }
        Some("oscillator-tour") => {
            let oscillators: &[&str] = match instrument {
                "baseline" => &["osc"],
                "twin" => &["a", "b"],
                "foundation" => &["a", "b", "c"],
                _ => return Err(format!("unknown instrument {instrument}")),
            };
            for (second, waveform) in [
                (2, Wave::Triangle),
                (4, Wave::Saw),
                (6, Wave::Pulse),
                (8, Wave::Saw),
            ] {
                for module in oscillators {
                    engine.schedule_parameter(
                        sr as u64 * second,
                        module,
                        ParameterUpdate::Waveform(waveform),
                    )?;
                }
            }
            for module in oscillators {
                engine.schedule_parameter(
                    sr as u64 * 10,
                    module,
                    ParameterUpdate::OscillatorMode(OscMode::Polyblep),
                )?;
            }
        }
        _ => {}
    }
    if demo_name == Some("stress") {
        for beat in 1..=150 {
            let movement = if beat % 2 == 0 { 7.0 } else { 14.0 };
            let (module, update) = match instrument {
                "baseline" => ("osc", ParameterUpdate::FineCents(movement)),
                "twin" | "foundation" | "velvet-circuit" => {
                    ("b", ParameterUpdate::FineCents(movement))
                }
                "deep-current" => ("saw", ParameterUpdate::FineCents(movement)),
                "acid-wire" => ("osc", ParameterUpdate::FineCents(movement)),
                "dust" => (
                    "noise",
                    ParameterUpdate::NoiseAmplitude(if beat % 2 == 0 { 0.75 } else { 1.0 }),
                ),
                _ => return Err(format!("unknown instrument {instrument}")),
            };
            engine.schedule_parameter(beat * sr as u64 * 4, module, update)?;
            if beat % 2 == 0 {
                let gain = if beat % 4 == 0 { 0.65 } else { 0.35 };
                let (module, update) = match instrument {
                    "baseline" => ("amp", ParameterUpdate::AmplifierGain(gain * 0.16)),
                    "twin" | "velvet-circuit" => (
                        "mix",
                        ParameterUpdate::MixerGain {
                            input: 1,
                            value: gain,
                        },
                    ),
                    "foundation" => (
                        "mix",
                        ParameterUpdate::MixerGain {
                            input: 2,
                            value: gain,
                        },
                    ),
                    "deep-current" => (
                        "mix",
                        ParameterUpdate::MixerGain {
                            input: 0,
                            value: gain,
                        },
                    ),
                    "acid-wire" => ("filter", ParameterUpdate::FilterResonance(gain * 8.0)),
                    "dust" => (
                        "filter",
                        ParameterUpdate::FilterCutoff(4200.0 + gain * 2000.0),
                    ),
                    _ => return Err(format!("unknown instrument {instrument}")),
                };
                engine.schedule_parameter(beat * sr as u64 * 4, module, update)?;
            }
        }
    }
    Ok(())
}
fn validate_events(events: &[NoteEvent]) -> Result<(), String> {
    if events.len() > 65_536 {
        return Err("event list exceeds 65536 entries".into());
    }
    if events.windows(2).any(|w| w[0].sample > w[1].sample) {
        return Err("events must be ordered by sample time".into());
    }
    if events.iter().any(|e| {
        e.note > 127
            || !e.velocity.is_finite()
            || !(0.0..=1.0).contains(&e.velocity)
            || (e.gate_frames > 0 && e.sample.checked_add(e.gate_frames).is_none())
    }) {
        return Err("invalid note event or gate deadline".into());
    }
    let mut start = 0;
    while start < events.len() {
        let mut end = start + 1;
        while end < events.len() && events[end].sample == events[start].sample {
            end += 1
        }
        if end - start > 256 {
            return Err("more than 256 simultaneous events".into());
        }
        start = end
    }
    Ok(())
}

fn rescale_events(
    events: &[NoteEvent],
    from_rate: u32,
    to_rate: u32,
) -> Result<Vec<NoteEvent>, String> {
    if from_rate == 0 || to_rate == 0 {
        return Err("sample rate must be nonzero".into());
    }
    events
        .iter()
        .map(|event| {
            let scale = |frames: u64| -> Result<u64, String> {
                let scaled =
                    (frames as u128 * to_rate as u128 + from_rate as u128 / 2) / from_rate as u128;
                u64::try_from(scaled).map_err(|_| "sample-time conversion overflow".into())
            };
            Ok(NoteEvent {
                sample: scale(event.sample)?,
                gate_frames: scale(event.gate_frames)?,
                ..*event
            })
        })
        .collect()
}
fn midi(s: &str) -> Result<u8, String> {
    let s = s.trim();
    if s.is_empty() || !s.is_ascii() {
        return Err("note must be an ASCII MIDI number or note name".into());
    }
    if let Ok(n) = s.parse::<u8>() {
        if n <= 127 {
            return Ok(n);
        }
        return Err("MIDI note must be 0..127".into());
    }
    let (name, oct) = s.split_at(1);
    let sem = match name.to_ascii_uppercase().as_str() {
        "C" => 0,
        "D" => 2,
        "E" => 4,
        "F" => 5,
        "G" => 7,
        "A" => 9,
        "B" => 11,
        _ => return Err(format!("invalid note {s}")),
    };
    let (semi, tail) = if let Some(tail) = oct.strip_prefix('#') {
        (sem + 1, tail)
    } else if let Some(tail) = oct.strip_prefix('b') {
        (sem - 1, tail)
    } else {
        (sem, oct)
    };
    let o = tail
        .parse::<i32>()
        .map_err(|_| format!("invalid note {s}"))?;
    let n = 12 * (o + 1) + semi;
    if !(0..=127).contains(&n) {
        return Err("note outside MIDI range".into());
    }
    Ok(n as u8)
}
fn wave(s: &str) -> Result<Wave, String> {
    match s {
        "sine" => Ok(Wave::Sine),
        "triangle" => Ok(Wave::Triangle),
        "saw" => Ok(Wave::Saw),
        "pulse" => Ok(Wave::Pulse),
        _ => Err(format!("unknown waveform {s}")),
    }
}
fn load_preset(name: Option<String>) -> Result<Preset, String> {
    if let Some(n) = name {
        if n.is_empty()
            || n.len() > 40
            || !n
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err("invalid preset identifier; expected [a-zA-Z0-9_-]{1,40}".into());
        }
        let path = PathBuf::from("presets").join(format!("{n}.json"));
        let path = if path.exists() {
            path
        } else {
            let root = std::env::var_os("PATCHWORK_PRESET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                        .join("Library/Application Support/patchwork/presets")
                });
            root.join(format!("{n}.json"))
        };
        let data = fs::read_to_string(&path)
            .map_err(|e| format!("cannot read preset {}: {e}", path.display()))?;
        let p: Preset = serde_json::from_str(&data).map_err(|e| e.to_string())?;
        p.validate()?;
        Ok(p)
    } else {
        Ok(Preset::default())
    }
}
fn demo(name: &str, sr: u32) -> Result<(Vec<NoteEvent>, f32), String> {
    let beat = sr as u64 / 2;
    let events = match name {
        "arpeggio" | "graph-comparison" | "parameter-movement" => [60, 64, 67, 72, 67, 64, 60, 55]
            .iter()
            .enumerate()
            .map(|(i, &n)| NoteEvent {
                sample: i as u64 * beat,
                note: n,
                on: true,
                velocity: 1.0,
                gate_frames: beat * 2 / 3,
            })
            .collect(),
        "polyphony" => {
            let mut v = vec![];
            for (i, ns) in [[60, 64, 67], [57, 60, 64], [53, 57, 60], [55, 59, 62]]
                .iter()
                .enumerate()
            {
                for &n in ns {
                    v.push(NoteEvent {
                        sample: i as u64 * beat * 2,
                        note: n,
                        on: true,
                        velocity: 1.0,
                        gate_frames: beat * 3,
                    })
                }
            }
            v
        }
        "detuning" => vec![NoteEvent{sample:0,note:57,on:true,velocity:1.0,gate_frames:sr as u64*4}],
        "sub-oscillator" => [36,43,48,43].iter().enumerate().map(|(i,&note)|NoteEvent{sample:i as u64*beat*2,note,on:true,velocity:1.0,gate_frames:beat*3}).collect(),
        "oscillator-tour" => [(0,69),(2,69),(4,69),(6,69),(8,93)].iter().map(|(seconds,note)|NoteEvent{sample:*seconds as u64*sr as u64,note:*note,on:true,velocity:1.0,gate_frames:sr as u64*2}).collect(),
        "bass-phrase" => [(0,36,320),(1,36,180),(2,43,360),(4,38,220),(5,33,420),(7,36,300),(8,31,650),(11,36,500)].iter().map(|(step,note,gate)|NoteEvent{sample:*step as u64*beat,note:*note,on:true,velocity:1.0,gate_frames:sr as u64**gate/1000}).collect(),
        "pad-progression" => {
            let mut phrase = Vec::new();
            for (bar, chord) in [(0,[48,55,60,64]),(1,[45,52,57,60]),(2,[41,48,53,57]),(3,[43,50,55,59])] {
                for note in chord { phrase.push(NoteEvent{sample:bar as u64*sr as u64*2,note,on:true,velocity:0.82,gate_frames:sr as u64*3}); }
            }
            phrase
        }
        "resonant-lead" => [(0,57,420),(1,60,220),(2,64,360),(3,67,180),(4,69,520),(6,67,220),(7,64,460),(9,60,700)].iter().map(|(step,note,gate)|NoteEvent{sample:*step as u64*beat,note:*note,on:true,velocity:1.0,gate_frames:sr as u64**gate/1000}).collect(),
        "noise-percussion" => (0..24).filter(|step| ![3,7,11,15,19].contains(step)).map(|step|NoteEvent{sample:step as u64*sr as u64/4,note:60,on:true,velocity:1.0,gate_frames:sr as u64/12}).collect(),
        "filter-tour" | "resonance-sweep" => [0,2,4,6].iter().map(|second|NoteEvent{sample:*second as u64*sr as u64,note:57,on:true,velocity:1.0,gate_frames:sr as u64*9/5}).collect(),
        "acid-sequence" | "saturation-tour" | "ladder-pad" => [(0,36),(1,43),(2,48),(3,43),(4,36),(5,31),(6,36),(7,43)].iter().map(|(step,note)|NoteEvent{sample:*step as u64*beat,note:*note,on:true,velocity:0.9,gate_frames:beat*3/4}).collect(),
        "cutoff-sweep" | "cutoff-sweep-resonant" => vec![NoteEvent{sample:0,note:45,on:true,velocity:1.0,gate_frames:sr as u64*7}],
        "modulation-tour" => [
            (0, 60, 3), (3, 64, 3), (6, 67, 3), (9, 72, 3), (12, 67, 3), (15, 64, 3),
        ].iter().map(|(second, note, duration)| NoteEvent {
            sample: *second as u64 * sr as u64,
            note: *note,
            on: true,
            velocity: 0.82,
            gate_frames: *duration as u64 * sr as u64 - sr as u64 / 5,
        }).collect(),
        "delayed-vibrato" => vec![NoteEvent { sample: 0, note: 69, on: true, velocity: 0.9, gate_frames: sr as u64 * 8 }],
        "pulse-width-sweep" => [(0, 60), (2, 67), (4, 72), (6, 67)].iter().map(|(second, note)| NoteEvent {
            sample: *second as u64 * sr as u64,
            note: *note,
            on: true,
            velocity: 0.9,
            gate_frames: sr as u64 * 3 / 2,
        }).collect(),
        "evolving-pad" => [48, 55, 60, 64].iter().map(|note| NoteEvent {
            sample: 0,
            note: *note,
            on: true,
            velocity: 0.72,
            gate_frames: sr as u64 * 16,
        }).collect(),
        "random-steps" => [(0, 45), (3, 52), (6, 57), (9, 55), (12, 48), (15, 52)].iter().map(|(second, note)| NoteEvent {
            sample: *second as u64 * sr as u64,
            note: *note,
            on: true,
            velocity: 0.85,
            gate_frames: sr as u64 * 5 / 2,
        }).collect(),
        "rhythmic-modulation" => (0..16).step_by(2).map(|step| NoteEvent {
            sample: step as u64 * beat,
            note: [48, 48, 55, 53, 45, 45, 53, 48][step / 2],
            on: true,
            velocity: 0.9,
            gate_frames: beat * 3 / 2,
        }).collect(),
        "stereo-motion" => [60,64,67,72,67,64].iter().enumerate().map(|(i,&note)|NoteEvent{sample:i as u64*sr as u64*2,note,on:true,velocity:0.72,gate_frames:sr as u64*3/2}).collect(),
        "parallel-effects" => [48,55,60,64].iter().enumerate().map(|(i,&note)|NoteEvent{sample:i as u64*sr as u64*2,note,on:true,velocity:0.72,gate_frames:sr as u64*3/2}).collect(),
        // Sparse short notes let the cross-channel ping-pong repeats speak.
        "ping-pong" => [(0, 60), (2, 67), (4, 64), (6, 72)].iter().map(|(second, note)| NoteEvent {
            sample: *second as u64 * sr as u64,
            note: *note,
            on: true,
            velocity: 0.82,
            gate_frames: sr as u64 / 4,
        }).collect(),
        // Longer held notes expose the slow ±8 ms delay-time drift.
        "modulated-delay" => [(0, 60), (3, 67), (6, 64), (9, 72), (12, 67), (15, 60)].iter().map(|(second, note)| NoteEvent {
            sample: *second as u64 * sr as u64,
            note: *note,
            on: true,
            velocity: 0.82,
            gate_frames: sr as u64 * 5 / 2,
        }).collect(),
        "delay-tour" => [60, 67, 64, 72, 67, 60].iter().enumerate().map(|(i,&note)|NoteEvent{sample:i as u64*sr as u64*2/3,note,on:true,velocity:0.82,gate_frames:sr as u64/3}).collect(),
        "echo-tails" => vec![NoteEvent{sample:0,note:60,on:true,velocity:0.9,gate_frames:sr as u64*4/5}],
        "room-tour" => [(0, 60), (1, 67), (2, 64), (3, 72), (4, 67), (5, 60)].iter().map(|(second, note)| NoteEvent { sample: *second as u64 * sr as u64, note: *note, on: true, velocity: 0.78, gate_frames: sr as u64 * 4 / 5 }).collect(),
        "cathedral-pad" => {
            let chord_changes: &[(u32, &[u8])] = &[
                (0, &[48, 52, 55, 59]),
                (4, &[53, 57, 60, 64]),
                (8, &[45, 52, 55, 60]),
                (12, &[43, 50, 55, 59]),
            ];
            let mut events = Vec::with_capacity(16);
            for &(second, notes) in chord_changes {
                for &note in notes {
                    events.push(NoteEvent {
                        sample: second as u64 * sr as u64,
                        note,
                        on: true,
                        velocity: 0.68,
                        gate_frames: sr as u64 * 4,
                    });
                }
            }
            events
        }
        "reverb-tails" => vec![NoteEvent { sample: 0, note: 60, on: true, velocity: 0.8, gate_frames: sr as u64 * 3 / 5 }],
        "spatial-echoes" => [(0, 60), (2, 64), (4, 67), (6, 72), (8, 67), (10, 64)].iter().map(|(second, note)| NoteEvent { sample: *second as u64 * sr as u64, note: *note, on: true, velocity: 0.78, gate_frames: sr as u64 }).collect(),
        "stereo-width" => [48, 55, 60, 64].iter().map(|note| NoteEvent { sample: 0, note: *note, on: true, velocity: 0.68, gate_frames: sr as u64 * 9 }).collect(),
        "chorus-pad" => [48,55,60,64].iter().map(|&note|NoteEvent{sample:0,note,on:true,velocity:0.72,gate_frames:sr as u64*9}).collect(),
        _ => return Err("demos: oscillator-tour, arpeggio, polyphony, graph-comparison, detuning, sub-oscillator, parameter-movement, filter-tour, resonance-sweep, acid-sequence, saturation-tour, ladder-pad, cutoff-sweep, cutoff-sweep-resonant, bass-phrase, pad-progression, resonant-lead, noise-percussion, modulation-tour, delayed-vibrato, pulse-width-sweep, evolving-pad, random-steps, rhythmic-modulation, stereo-motion, parallel-effects, delay-tour, ping-pong, chorus-pad, echo-tails, modulated-delay, room-tour, cathedral-pad, reverb-tails, spatial-echoes, stereo-width".into()),
    };
    Ok((
        events,
        match name {
            "arpeggio" => 5.,
            "oscillator-tour" => 12.,
            "bass-phrase" => 6.5,
            "pad-progression" => 11.,
            "resonant-lead" => 6.0,
            "noise-percussion" => 6.0,
            "filter-tour" | "resonance-sweep" | "acid-sequence" | "saturation-tour"
            | "ladder-pad" => 8.0,
            "cutoff-sweep" | "cutoff-sweep-resonant" => 8.0,
            "modulation-tour" | "random-steps" => 18.0,
            "delayed-vibrato" => 10.0,
            "pulse-width-sweep" => 9.0,
            "evolving-pad" => 19.0,
            "rhythmic-modulation" => 9.0,
            "stereo-motion" | "parallel-effects" => 14.0,
            "delay-tour" => 8.0,
            "ping-pong" => 9.0,
            "modulated-delay" => 18.0,
            "room-tour" => 30.0,
            "cathedral-pad" => 22.0,
            "reverb-tails" => 30.0,
            "spatial-echoes" => 18.0,
            "stereo-width" => 36.0,
            "chorus-pad" => 12.0,
            "echo-tails" => 6.0,
            _ => 8.,
        },
    ))
}
fn stress_events(seconds: u32, sr: u32) -> Vec<NoteEvent> {
    let mut events = Vec::with_capacity(seconds as usize * 32);
    for beat in 0..seconds {
        for voice in 0..32u8 {
            events.push(NoteEvent {
                sample: beat as u64 * sr as u64 + voice as u64 * (sr as u64 / 256),
                note: 36 + ((voice as u32 * 7 + beat * 3) % 60) as u8,
                on: true,
                velocity: 1.0,
                gate_frames: sr as u64 * 2,
            });
        }
    }
    events
}
fn material(
    note: Option<String>,
    notes: Option<String>,
    d: Option<String>,
    sr: u32,
    gate: u32,
) -> Result<(Vec<NoteEvent>, f32), String> {
    if let Some(d) = d {
        return demo(&d, sr);
    }
    if gate == 0 {
        return Err("note gate duration must be at least one millisecond".into());
    }
    let list = notes.or(note).ok_or("provide --note, --notes, or --demo")?;
    let parsed = list.split(',').map(midi).collect::<Result<Vec<_>, _>>()?;
    Ok((
        parsed
            .into_iter()
            .map(|note| NoteEvent {
                sample: 0,
                note,
                on: true,
                velocity: 1.0,
                gate_frames: sr as u64 * gate as u64 / 1000,
            })
            .collect(),
        3.,
    ))
}
struct RenderConfig<'a> {
    instrument: &'a str,
    volume: f32,
    demo_name: Option<&'a str>,
}

const MAX_OFFLINE_RENDER_FRAMES: usize = 16_777_216;

fn checked_render_frames(sample_rate: u32, seconds: f32) -> Result<usize, String> {
    if !(8_000..=384_000).contains(&sample_rate) || !seconds.is_finite() || seconds <= 0.0 {
        return Err("render requires a supported sample rate and finite positive duration".into());
    }
    let frames = (seconds as f64 * sample_rate as f64).ceil();
    if frames > MAX_OFFLINE_RENDER_FRAMES as f64 {
        return Err(format!(
            "render exceeds {MAX_OFFLINE_RENDER_FRAMES} frames (bounded output allocation)"
        ));
    }
    Ok(frames as usize)
}

fn combine_render_statistics(
    audio: &[f32],
    sections: &[patchwork::graph::OutputStatistics],
) -> patchwork::graph::OutputStatistics {
    let mut peak = 0.0_f32;
    let mut sum_squares = 0.0_f64;
    for &sample in audio {
        if sample.is_finite() {
            peak = peak.max(sample.abs());
            sum_squares += (sample as f64) * (sample as f64);
        }
    }
    let rms = (sum_squares / audio.len().max(1) as f64).sqrt() as f32;
    let maximum = |value: fn(&patchwork::graph::OutputStatistics) -> f32| {
        sections.iter().map(value).fold(0.0_f32, f32::max)
    };
    patchwork::graph::OutputStatistics {
        samples: audio.len() as u64,
        peak,
        peak_dbfs: dbfs(peak),
        rms,
        rms_dbfs: dbfs(rms),
        pre_protection_peak: maximum(|stats| stats.pre_protection_peak),
        post_effects_peak: maximum(|stats| stats.post_effects_peak),
        instrument_output_peak: maximum(|stats| stats.instrument_output_peak),
        polyphonic_peak: maximum(|stats| stats.polyphonic_peak),
        voice_graph_peak: maximum(|stats| stats.voice_graph_peak),
        clipping_samples: sections.iter().map(|stats| stats.clipping_samples).sum(),
        nonfinite_samples: sections.iter().map(|stats| stats.nonfinite_samples).sum(),
    }
}

fn render(
    path: &PathBuf,
    sr: u32,
    seconds: f32,
    events: &[NoteEvent],
    p: Preset,
    config: RenderConfig<'_>,
) -> Result<(), String> {
    let total_frames = checked_render_frames(sr, seconds)?;
    p.validate()?;
    let (data, stats) = if let Some((effects, _)) = comparison_effects(config.demo_name) {
        let section_frames = total_frames / effects.len();
        let voice_instrument = if config.instrument == "baseline" {
            "velvet-circuit"
        } else {
            config.instrument
        };
        let mut data = vec![0.0_f32; section_frames * effects.len() * 2];
        let mut sections = Vec::with_capacity(effects.len());
        for (index, effect) in effects.iter().enumerate() {
            let mut engine =
                make_engine(sr, p.clone(), voice_instrument, config.volume, Some(effect))?;
            schedule_demo_parameters(&mut engine, Some(effect), sr, voice_instrument)?;
            let begin = index * section_frames * 2;
            let end = begin + section_frames * 2;
            render_events(&mut engine, &mut data[begin..end], events, 256)?;
            sections.push(engine.output_statistics());
        }
        let stats = combine_render_statistics(&data, &sections);
        (data, stats)
    } else {
        let mut engine = make_engine(sr, p, config.instrument, config.volume, config.demo_name)?;
        schedule_demo_parameters(&mut engine, config.demo_name, sr, config.instrument)?;
        let mut data = vec![0f32; total_frames * 2];
        render_events(&mut engine, &mut data, events, 256)?;
        let stats = engine.output_statistics();
        (data, stats)
    };
    print_output_statistics("WAV render", stats);
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: sr,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for x in data {
        w.write_sample((x.clamp(-1., 1.) * 32767.) as i16)
            .map_err(|e| e.to_string())?
    }
    w.finalize().map_err(|e| e.to_string())
}
fn play(
    sr: u32,
    events: Vec<NoteEvent>,
    seconds: f32,
    p: Preset,
    instrument: &str,
    volume: f32,
    demo_name: Option<&str>,
) -> Result<(), String> {
    validate_events(&events)?;
    if !seconds.is_finite() || !(0.1..=3_600.0).contains(&seconds) {
        return Err("playback duration must be finite and in 0.1..=3600 seconds".into());
    }
    if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
        return Err("master volume must be finite and in 0..=1".into());
    }
    if let Some((effects, _)) = comparison_effects(demo_name) {
        let section_seconds = seconds / effects.len() as f32;
        let voice_instrument = if instrument == "baseline" {
            "velvet-circuit"
        } else {
            instrument
        };
        for (index, effect) in effects.iter().enumerate() {
            println!(
                "Comparison section {}/{}: {effect}",
                index + 1,
                effects.len()
            );
            play(
                sr,
                events.clone(),
                section_seconds,
                p.clone(),
                voice_instrument,
                volume,
                Some(effect),
            )?;
        }
        return Ok(());
    }
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or("no default audio output device")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = config.sample_rate().0;
    let channels = config.channels() as usize;
    if config.sample_format() != cpal::SampleFormat::F32 || channels != 2 {
        return Err(format!(
            "default device format {:?}, {channels} channels is unsupported (need f32 stereo)",
            config.sample_format()
        ));
    }
    let mut engine = make_engine(rate, p, instrument, volume, demo_name)?;
    schedule_demo_parameters(&mut engine, demo_name, rate, instrument)?;
    let events = rescale_events(&events, sr, rate)?;
    let mut event_index = 0usize;
    let metrics = Arc::new(CallbackMetrics::new());
    let callback_metrics = metrics.clone();
    let error_metrics = metrics.clone();
    let stream = device
        .build_output_stream(
            &config.into(),
            move |out: &mut [f32], _| {
                let start = Instant::now();
                let frames = out.len() / 2;
                if !out.len().is_multiple_of(2) {
                    out.fill(0.0);
                    callback_metrics
                        .invalid_buffers
                        .fetch_add(1, Ordering::Relaxed);
                } else {
                    let mut written = 0;
                    while written < frames {
                        while event_index < events.len()
                            && events[event_index].sample <= engine.sample_clock()
                        {
                            let event = events[event_index];
                            if event.on {
                                let gate = (event.gate_frames > 0).then_some(event.gate_frames);
                                let valid = event.note <= 127
                                    && event.velocity.is_finite()
                                    && (0.0..=1.0).contains(&event.velocity)
                                    && gate.is_none_or(|duration| {
                                        duration > 0
                                            && engine.sample_clock().checked_add(duration).is_some()
                                    });
                                if !valid
                                    || engine
                                        .note_on_velocity(event.note, event.velocity, gate)
                                        .is_err()
                                {
                                    callback_metrics
                                        .rejected_events
                                        .fetch_add(1, Ordering::Relaxed);
                                }
                            } else {
                                if event.note <= 127 {
                                    engine.note_off(event.note);
                                } else {
                                    callback_metrics
                                        .rejected_events
                                        .fetch_add(1, Ordering::Relaxed);
                                }
                            }
                            event_index += 1;
                        }
                        let waiting = events.get(event_index).map_or(frames - written, |event| {
                            event.sample.saturating_sub(engine.sample_clock()) as usize
                        });
                        let count = (frames - written).min(waiting.max(1));
                        if engine
                            .render(&mut out[written * 2..(written + count) * 2])
                            .is_err()
                        {
                            out.fill(0.0);
                            callback_metrics
                                .render_errors
                                .fetch_add(1, Ordering::Relaxed);
                            engine.panic_immediate();
                            break;
                        }
                        written += count;
                    }
                }
                callback_metrics.record_output(out, &engine);
                callback_metrics.record(
                    start.elapsed().as_nanos().min(u64::MAX as u128) as u64,
                    frames as u64,
                    rate,
                );
            },
            move |err| {
                error_metrics.errors.fetch_add(1, Ordering::Relaxed);
                let _ = err;
            },
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    println!(
        "Live output: {rate} Hz f32, {channels} channels (requested {sr} Hz). Ctrl-C to stop."
    );
    let session_start = Instant::now();
    std::thread::sleep(Duration::from_secs_f32(seconds.max(0.1)));
    drop(stream);
    let elapsed = session_start.elapsed().as_secs_f64();
    let calls = metrics.calls.load(Ordering::Relaxed);
    let output_samples = metrics.output_samples.load(Ordering::Relaxed);
    let rms = if output_samples == 0 {
        0.0
    } else {
        (metrics.rms_sum.load(Ordering::Relaxed) as f64
            / CALLBACK_ENERGY_SCALE
            / output_samples as f64)
            .sqrt() as f32
    };
    println!(
        "Session: {:.2}s, callbacks={calls}, rate={rate}Hz, frames min/avg/max={}/{}/{} budget_avg={:.2}us duration min/p50/p99/max={:?}/{:?}/{:?}/{}us histogram_overflow={} overruns={} device_errors={} invalid_buffers={} rejected_events={} render_errors={}",
        elapsed,
        metrics.min_frames.load(Ordering::Relaxed),
        metrics
            .frames
            .load(Ordering::Relaxed)
            .checked_div(calls)
            .unwrap_or(0),
        metrics.max_frames.load(Ordering::Relaxed),
        metrics
            .frames
            .load(Ordering::Relaxed)
            .checked_div(calls)
            .unwrap_or(0) as f64
            * 1_000_000.0
            / rate.max(1) as f64,
        (calls > 0).then(|| metrics.min_duration.load(Ordering::Relaxed) as f64 / 1000.0),
        metrics.percentile(0.50),
        metrics.percentile(0.99),
        metrics.max_duration.load(Ordering::Relaxed) / 1000,
        metrics.histogram_overflow.load(Ordering::Relaxed),
        metrics.overruns.load(Ordering::Relaxed),
        metrics.errors.load(Ordering::Relaxed),
        metrics.invalid_buffers.load(Ordering::Relaxed),
        metrics.rejected_events.load(Ordering::Relaxed),
        metrics.render_errors.load(Ordering::Relaxed),
    );
    println!(
        "Output: volume={volume:.3} peak={:.5} ({:.2} dBFS) RMS={rms:.5} ({:.2} dBFS) voice_peak={:.5} instrument_voice_peak={:.5} polyphonic_peak={:.5} post_effects_pre_master_peak={:.5} pre_protection_peak={:.5} clipped_samples={} nonfinite_samples={}",
        f32::from_bits(metrics.output_peak.load(Ordering::Relaxed)),
        dbfs(f32::from_bits(metrics.output_peak.load(Ordering::Relaxed))),
        dbfs(rms),
        f32::from_bits(metrics.voice_graph_peak.load(Ordering::Relaxed)),
        f32::from_bits(metrics.instrument_output_peak.load(Ordering::Relaxed)),
        f32::from_bits(metrics.polyphonic_peak.load(Ordering::Relaxed)),
        f32::from_bits(metrics.post_effects_peak.load(Ordering::Relaxed)),
        f32::from_bits(metrics.pre_protection_peak.load(Ordering::Relaxed)),
        metrics.clipping_samples.load(Ordering::Relaxed),
        metrics.nonfinite_samples.load(Ordering::Relaxed),
    );
    Ok(())
}
fn integrated_decay_rt60(
    samples: &[(f32, f32)],
    sample_rate: f32,
    band_hz: Option<f32>,
) -> Option<f32> {
    let mut energy = Vec::with_capacity(samples.len());
    let mut low_state = (0.0_f32, 0.0_f32);
    let pole = band_hz.map(|cutoff| (-std::f32::consts::TAU * cutoff / sample_rate).exp());
    for &(left, right) in samples {
        let (left, right) = if let Some(pole) = pole {
            low_state.0 += (1.0 - pole) * (left - low_state.0);
            low_state.1 += (1.0 - pole) * (right - low_state.1);
            if band_hz.is_some_and(|cutoff| cutoff < 2_000.0) {
                low_state
            } else {
                (left - low_state.0, right - low_state.1)
            }
        } else {
            (left, right)
        };
        energy.push(left as f64 * left as f64 + right as f64 * right as f64);
    }
    let mut integrated = 0.0;
    for value in energy.iter_mut().rev() {
        integrated += *value;
        *value = integrated;
    }
    let initial = *energy.first()?;
    if initial <= 0.0 {
        return None;
    }
    let mut count = 0.0;
    let mut sum_t = 0.0;
    let mut sum_db = 0.0;
    let mut sum_t2 = 0.0;
    let mut sum_t_db = 0.0;
    for (frame, value) in energy.iter().enumerate() {
        if *value <= 0.0 {
            continue;
        }
        let db = 10.0 * (*value / initial).log10();
        if (-25.0..=-5.0).contains(&db) {
            let t = frame as f64 / sample_rate as f64;
            count += 1.0;
            sum_t += t;
            sum_db += db;
            sum_t2 += t * t;
            sum_t_db += t * db;
        }
    }
    let denominator = count * sum_t2 - sum_t * sum_t;
    if count < 10.0 || denominator <= 0.0 {
        return None;
    }
    let slope = (count * sum_t_db - sum_t * sum_db) / denominator;
    (slope < 0.0).then_some((-60.0 / slope) as f32)
}

fn run_reverb_analysis() -> Result<(), String> {
    use patchwork::dsp::reverb::{Reverb, ReverbConfig};
    let sample_rate = 48_000.0;
    println!(
        "Reverb characterization: 48 kHz impulse, late path only, diffusion off, damping off, 4×RT60 render; T20 fit from −5 to −25 dB using backward-integrated stereo energy."
    );
    for requested in [0.5_f32, 2.0, 6.0, 12.0] {
        let config = ReverbConfig {
            room_size: 1.0,
            rt60_seconds: requested,
            damping_cutoff_hz: 12_000.0,
            damping_enabled: false,
            diffusion: 0.0,
            predelay_ms: 0.0,
            early_late_balance: 1.0,
            wet: 1.0,
        };
        let mut reverb = Reverb::new(config, sample_rate)?;
        let frames = (requested * 4.0 * sample_rate) as usize;
        let start = Instant::now();
        let mut output = Vec::with_capacity(frames);
        for frame in 0..frames {
            output.push(reverb.process_frame(if frame == 0 { (1.0, 0.0) } else { (0.0, 0.0) }));
        }
        let elapsed = start.elapsed().as_secs_f64();
        let mut peak = 0.0_f32;
        let (mut energy_l, mut energy_r, mut cross) = (0.0_f64, 0.0_f64, 0.0_f64);
        for &(left, right) in &output {
            peak = peak.max(left.abs()).max(right.abs());
            energy_l += (left as f64).powi(2);
            energy_r += (right as f64).powi(2);
            cross += left as f64 * right as f64;
        }
        let correlation = cross / (energy_l * energy_r).sqrt().max(f64::MIN_POSITIVE);
        let density = |window_ms: usize| {
            let end = (sample_rate as usize * window_ms / 1000).min(output.len());
            if end == 0 {
                0.0
            } else {
                output[..end]
                    .iter()
                    .filter(|(left, right)| left.abs().max(right.abs()) > 1e-5)
                    .count() as f32
                    / end as f32
            }
        };
        let broadband = integrated_decay_rt60(&output, sample_rate, None);
        let low = integrated_decay_rt60(&output, sample_rate, Some(1_000.0));
        let high = integrated_decay_rt60(&output, sample_rate, Some(4_000.0));
        println!(
            "RT60 requested={requested:.2}s measured={:.3?}s low<1k={:.3?}s high>4k={:.3?}s peak={peak:.6} integrated_energy={:.6} correlation={correlation:.4} L/R_energy={:.4} density_20/100/500ms={:.3}/{:.3}/{:.3} delay_bytes={} elapsed={elapsed:.3}s throughput={:.1}x",
            broadband,
            low,
            high,
            energy_l + energy_r,
            energy_l / energy_r.max(f64::MIN_POSITIVE),
            density(20),
            density(100),
            density(500),
            config.delay_storage_bytes(sample_rate)?,
            frames as f64 / sample_rate as f64 / elapsed,
        );
    }
    let damping = ReverbConfig {
        room_size: 1.0,
        rt60_seconds: 3.0,
        damping_cutoff_hz: 4_200.0,
        damping_enabled: true,
        diffusion: 0.0,
        predelay_ms: 0.0,
        early_late_balance: 1.0,
        wet: 1.0,
    };
    let mut reverb = Reverb::new(damping, sample_rate)?;
    let mut output = Vec::with_capacity(sample_rate as usize * 12);
    for frame in 0..sample_rate as usize * 12 {
        output.push(reverb.process_frame(if frame == 0 { (1.0, 0.0) } else { (0.0, 0.0) }));
    }
    println!(
        "Damping characterization: RT60=3.0s cutoff=4.2kHz measured broadband={:.3?}s low<1k={:.3?}s high>4k={:.3?}s",
        integrated_decay_rt60(&output, sample_rate, None),
        integrated_decay_rt60(&output, sample_rate, Some(1_000.0)),
        integrated_decay_rt60(&output, sample_rate, Some(4_000.0)),
    );
    println!(
        "Reset characterization: separate empty, populated and maximum-populated histories; excitation is outside timed reset intervals."
    );
    for (name, config) in [
        (
            "small",
            ReverbConfig {
                room_size: 0.5,
                rt60_seconds: 0.5,
                damping_cutoff_hz: 12_000.0,
                damping_enabled: false,
                diffusion: 0.0,
                predelay_ms: 0.0,
                early_late_balance: 1.0,
                wet: 1.0,
            },
        ),
        (
            "maximum",
            ReverbConfig {
                room_size: 2.0,
                rt60_seconds: 12.0,
                damping_cutoff_hz: 4_200.0,
                damping_enabled: true,
                diffusion: 1.0,
                predelay_ms: 150.0,
                early_late_balance: 0.5,
                wet: 1.0,
            },
        ),
    ] {
        const INSTANCES: usize = 32;
        const BATCHES: usize = 30;
        const HISTORY_FRAMES: usize = 12_000;
        let mut reverbs = (0..INSTANCES)
            .map(|_| Reverb::new(config, sample_rate))
            .collect::<Result<Vec<_>, _>>()?;
        // Empty-state reset: no excitation occurs inside the timed interval.
        let empty_start = Instant::now();
        for _ in 0..BATCHES {
            for reverb in &mut reverbs {
                reverb.reset();
                std::hint::black_box(&*reverb);
            }
        }
        let empty_elapsed = empty_start.elapsed();
        println!(
            "Reverb reset: {name}-empty delay_bytes={} calls={} elapsed={:.6}s ns_per_reset={:.1}",
            config.delay_storage_bytes(sample_rate)?,
            INSTANCES * BATCHES,
            empty_elapsed.as_secs_f64(),
            empty_elapsed.as_secs_f64() * 1.0e9 / (INSTANCES * BATCHES) as f64,
        );

        let mut measured_reset_time = Duration::ZERO;
        let mut verified_history_peak = 0.0_f32;
        for _ in 0..BATCHES {
            for frame in 0..HISTORY_FRAMES {
                let sample = if frame % 2 == 0 { 0.25 } else { -0.25 };
                for reverb in &mut reverbs {
                    let output = reverb.process_frame((sample, -sample * 0.71));
                    verified_history_peak = verified_history_peak
                        .max(output.0.abs())
                        .max(output.1.abs());
                }
            }
            let start = Instant::now();
            for reverb in &mut reverbs {
                reverb.reset();
                std::hint::black_box(&*reverb);
            }
            measured_reset_time += start.elapsed();
        }
        if verified_history_peak <= 0.0 {
            return Err(format!(
                "{name} reset workload failed to excite the reverb network"
            ));
        }
        let reset_calls = INSTANCES * BATCHES;
        let elapsed = measured_reset_time.as_secs_f64();
        println!(
            "Reverb reset: {name}-populated delay_bytes={} calls={reset_calls} history_frames_per_batch={HISTORY_FRAMES} verified_output_peak={verified_history_peak:.6} elapsed={elapsed:.6}s ns_per_reset={:.1}",
            config.delay_storage_bytes(sample_rate)?,
            elapsed * 1.0e9 / reset_calls as f64,
        );
    }
    Ok(())
}

fn run() -> Result<(), String> {
    match Cli::parse().cmd {
        Command::Demos => {
            println!(
                "oscillator-tour\narpeggio\npolyphony\ngraph-comparison\ndetuning\nsub-oscillator\nparameter-movement\nfilter-tour\ncutoff-sweep\ncutoff-sweep-resonant\nbass-phrase\npad-progression\nresonant-lead\nnoise-percussion\nmodulation-tour\ndelayed-vibrato\npulse-width-sweep\nevolving-pad\nrandom-steps\nrhythmic-modulation\nstereo-motion\nparallel-effects\ndelay-tour\nping-pong\nchorus-pad\necho-tails\nmodulated-delay\nroom-tour\ncathedral-pad\nreverb-tails\nspatial-echoes\nstereo-width"
            );
            Ok(())
        }
        Command::Presets {
            cmd: PresetCommand::List,
        } => {
            for n in ["soft-sine", "pulse-lead", "saw-pad"] {
                println!("{n}")
            }
            Ok(())
        }
        Command::Presets {
            cmd: PresetCommand::Validate { name },
        } => {
            let p = load_preset(Some(name))?;
            p.validate()?;
            println!("Valid preset: {}", p.name);
            Ok(())
        }
        Command::Instruments {
            cmd: InstrumentCommand::List,
        } => {
            for (name, _) in reference_instruments(&Preset::default()) {
                println!("{name}");
            }
            Ok(())
        }
        Command::Instruments {
            cmd: InstrumentCommand::Inspect { name },
        } => {
            let graphs = reference_instruments(&Preset::default());
            let (_, definition) = graphs
                .into_iter()
                .find(|(candidate, _)| *candidate == name)
                .ok_or_else(|| format!("unknown instrument {name}"))?;
            let compiled = definition.compile().map_err(|e| e.to_string())?;
            println!(
                "instrument: {name}\ninstrument output gain: {:.3}\nmodules:",
                compiled.instrument_gain()
            );
            for module in compiled.modules() {
                println!("  {}: {:?}", module.id, module.kind);
            }
            println!("connections:");
            for c in compiled.connections() {
                println!(
                    "  {}.{} -> {}.{}",
                    compiled.modules()[c.source].id,
                    c.source_port,
                    compiled.modules()[c.destination].id,
                    c.destination_port
                );
            }
            println!(
                "execution order: {}\nmodules/voice: {}\nmemory/voice: {} bytes\n32-voice graph state: {} bytes",
                compiled
                    .order()
                    .iter()
                    .map(|i| compiled.modules()[*i].id.as_str())
                    .collect::<Vec<_>>()
                    .join(" -> "),
                compiled.modules().len(),
                compiled.memory_per_voice(),
                compiled.memory_per_voice() * 32
            );
            if let Some(effects) = patchwork::graph::stereo_effect_graph(&name) {
                let effects = effects.compile(48_000.0).map_err(|e| e.to_string())?;
                println!(
                    "stereo effects graph: {} modules; compiled graph: {} bytes; runtime state: {} bytes; combined: {} bytes",
                    effects.module_count(),
                    effects.compiled_storage_bytes(),
                    effects.runtime_state_bytes(),
                    effects.memory_bytes()
                );
                for module in effects.modules() {
                    println!("  {}: {:?}", module.id, module.kind);
                }
                println!("typed routes:");
                for route in effects.connections() {
                    println!(
                        "  {}.out -> {}.in{} ({:?})",
                        route.from,
                        route.to,
                        route.input,
                        effects.connection_type(route)
                    );
                }
                println!(
                    "execution order: {}",
                    effects.execution_order().join(" -> ")
                );
            } else {
                println!("stereo effects graph: none (direct stereo pass-through)");
            }
            Ok(())
        }
        Command::Render {
            note,
            notes,
            demo: d,
            preset,
            instrument,
            volume,
            wave: w,
            output,
            sample_rate,
            seconds,
        } => {
            let (ev, dur) = material(note, notes, d.clone(), sample_rate, 500)?;
            let mut p = load_preset(preset)?;
            if let Some(w) = w {
                p.waveform = wave(&w)?
            }
            let render_seconds = if d.is_some() {
                seconds.max(dur)
            } else {
                seconds
            };
            render(
                &output,
                sample_rate,
                render_seconds,
                &ev,
                p,
                RenderConfig {
                    instrument: &instrument,
                    volume,
                    demo_name: d.as_deref(),
                },
            )?;
            println!("Wrote {}", output.display());
            Ok(())
        }
        Command::Play {
            note,
            notes,
            demo: d,
            preset,
            instrument,
            volume,
            wave: w,
            seconds,
            gate_ms,
        } => {
            let sr = 48000;
            let (mut ev, duration) = material(note, notes, d.clone(), sr, gate_ms)?;
            let playback_seconds = if d.is_some() {
                seconds.max(duration)
            } else {
                seconds
            };
            let p0 = load_preset(preset)?;
            if let Some(w) = w {
                let mut p = p0;
                p.waveform = wave(&w)?;
                play(
                    sr,
                    ev,
                    playback_seconds,
                    p,
                    &instrument,
                    volume,
                    d.as_deref(),
                )
            } else {
                play(
                    sr,
                    std::mem::take(&mut ev),
                    playback_seconds,
                    p0,
                    &instrument,
                    volume,
                    d.as_deref(),
                )
            }
        }
        Command::Audition {
            instrument,
            preset,
            octave,
            volume,
            buffer_frames,
            diagnostics,
        } => {
            let loaded = load_preset(preset.clone())?;
            let preset_label = preset.map(|_| loaded.name.clone());
            audition_ui::run_audition(
                loaded,
                preset_label,
                instrument,
                octave,
                volume,
                buffer_frames,
                diagnostics,
            )
        }
        Command::BenchResponse {
            instrument,
            workload,
            buffer_frames,
            seconds,
            json_output,
            populate_delay_history,
        } => {
            let _ = response_bench::run_response_benchmark(
                workload,
                &instrument,
                buffer_frames,
                seconds,
                json_output.as_deref(),
                populate_delay_history,
            )?;
            Ok(())
        }
        Command::Analyze {
            note,
            wave: w,
            instrument,
        } => {
            let p = Preset {
                waveform: wave(&w)?,
                ..Preset::default()
            };
            let ev = vec![NoteEvent {
                sample: 0,
                note: midi(&note)?,
                on: true,
                velocity: 1.0,
                gate_frames: 0,
            }];
            let mut e = make_engine(48000, p, &instrument, 1.0, None)?;
            let mut x = vec![0.; FFT_SIZE * 2];
            render_events(&mut e, &mut x, &ev, 256)?;
            let mono: Vec<f32> = x.as_chunks::<2>().0.iter().map(|frame| frame[0]).collect();
            let (pk, rms, hz) = analyze(&mono, 48000.);
            println!(
                "peak={pk:0.5} RMS={rms:0.5} dominant={hz:0.2} Hz resolution={:0.2} Hz",
                48000. / FFT_SIZE as f32
            );
            Ok(())
        }
        Command::ReverbAnalysis => run_reverb_analysis(),
        Command::Bench {
            instrument,
            voices,
            populate_delay_history,
            silent_tail_decay_seconds,
        } => {
            if voices as usize > patchwork::VOICES {
                return Err("bench voices must be in 0..=32".into());
            }
            let p = Preset {
                gain: 0.16,
                ..Preset::default()
            };
            let isolated_effect_benchmark = matches!(
                instrument.as_str(),
                "bench-reverb"
                    | "bench-width"
                    | "bench-chorus-reverb"
                    | "bench-delay"
                    | "bench-delay-reverb"
            );
            let graph = if instrument == "filter-sweep" {
                cutoff_sweep_graph(&p, 0.8)
            } else if isolated_effect_benchmark {
                reference_instruments(&p)
                    .into_iter()
                    .find(|(name, _)| *name == "velvet-circuit")
                    .ok_or("missing Velvet Circuit benchmark voice graph")?
                    .1
            } else {
                reference_instruments(&p)
                    .into_iter()
                    .find(|(name, _)| *name == instrument)
                    .ok_or_else(|| format!("unknown instrument {instrument}"))?
                    .1
            };
            let definition = patchwork::graph::InstrumentDefinition {
                id: instrument.clone(),
                voice_graph: graph,
                effects_graph: patchwork::graph::stereo_effect_graph(&instrument),
            };
            let compile_start = Instant::now();
            let prepared = definition.prepare(48_000.0)?;
            let compile_time = compile_start.elapsed().as_secs_f64();
            let memory = prepared.voice_memory_bytes();
            let effects_memory = prepared.effects_memory_bytes();
            let effects_graph_memory = prepared.effects_graph_memory_bytes();
            let effects_runtime_memory = prepared.effects_runtime_state_bytes();
            let prepare_start = Instant::now();
            let mut e = prepared.instantiate(48000., 1.0)?;
            let history_populated = populate_delay_history || silent_tail_decay_seconds > 0;
            if history_populated {
                if patchwork::graph::stereo_effect_graph(&instrument).is_none() {
                    return Err("--populate-delay-history requires an effect instrument".into());
                }
                if silent_tail_decay_seconds > 0
                    && !matches!(
                        instrument.as_str(),
                        "bench-reverb"
                            | "velvet-circuit-chamber"
                            | "glass-tide-cathedral"
                            | "signal-drift-horizon"
                    )
                {
                    return Err(
                        "--silent-tail-decay-seconds requires an instrument with Reverb".into(),
                    );
                }
                e.note_on(60, None)?;
                let mut warm = vec![0.0; 512];
                for _ in 0..(48_000 * 2 / 256) {
                    e.render(&mut warm)?;
                }
                e.note_off(60);
                for _ in 0..(48_000 * 3 / 256) {
                    e.render(&mut warm)?;
                }
                for _ in 0..(48_000 * silent_tail_decay_seconds as usize / 256) {
                    e.render(&mut warm)?;
                }
                if e.active_voices() != 0 {
                    return Err("delay-history warmup did not release all voices".into());
                }
            }
            let prepare_time = prepare_start.elapsed().as_secs_f64();
            for n in 36..36 + voices {
                e.note_on(n, None)?
            }
            let mut b = vec![0.; 512];
            let mut final_window_peak = 0.0_f32;
            let mut final_window_sum_squares = 0.0_f64;
            let mut final_window_nonfinite = 0_u64;
            let mut final_window_clips = 0_u64;
            let mut final_window_samples = 0_u64;
            let start = Instant::now();
            for _ in 0..(48000 * 10 / 256) {
                e.render(&mut b)?;
                if silent_tail_decay_seconds > 0 {
                    for &sample in &b {
                        final_window_samples += 1;
                        if sample.is_finite() {
                            final_window_peak = final_window_peak.max(sample.abs());
                            final_window_sum_squares += (sample as f64) * (sample as f64);
                            final_window_clips += u64::from(sample.abs() >= 0.95);
                        } else {
                            final_window_nonfinite += 1;
                        }
                    }
                }
            }
            let t = start.elapsed().as_secs_f64();
            let lookup_memory = e.filter_lookup_memory_bytes();
            let frames = 48000 * 10;
            let mut audition_bank_memory = 0usize;
            for (id, voice_graph) in reference_instruments(&p) {
                let prepared = patchwork::graph::InstrumentDefinition {
                    id: id.into(),
                    voice_graph,
                    effects_graph: patchwork::graph::stereo_effect_graph(id),
                }
                .prepare(48_000.0)?;
                let instance = prepared.instantiate(48_000.0, 0.7)?;
                audition_bank_memory += instance.graph_memory_per_voice() * patchwork::VOICES
                    + instance.filter_lookup_memory_bytes()
                    + instance.stereo_effect_memory_bytes();
            }
            // RealtimeAudio uses two fixed 256-frame stack buffers during a switch.
            audition_bank_memory += 2 * 256 * 2 * std::mem::size_of::<f32>();
            print_output_statistics("Benchmark output", e.output_statistics());
            if silent_tail_decay_seconds > 0 {
                let rms = (final_window_sum_squares / final_window_samples.max(1) as f64).sqrt();
                println!(
                    "Final zero-voice window after {silent_tail_decay_seconds}s additional silence: peak={final_window_peak:.8} RMS={rms:.8} clips={final_window_clips} nonfinite={final_window_nonfinite} samples={final_window_samples}",
                );
            }
            println!(
                "instrument={instrument} voices={voices} frames={frames} block_frames=256 voice_state={memory}B effects_graph={effects_graph_memory}B effects_runtime_state={effects_runtime_memory}B effects_total={effects_memory}B cutoff_lookup={lookup_memory}B prepared_state_total={}B audition_bank_runtime_dsp_and_scratch={}B effect_history_populated={history_populated} silent_tail_decay_seconds={silent_tail_decay_seconds} compile={compile_time:.6}s prepare={prepare_time:.6}s render_10s={t:.6}s throughput={:.2}x",
                memory + effects_memory + lookup_memory,
                audition_bank_memory,
                10. / t
            );
            Ok(())
        }
        Command::Spectral => {
            for (w, n) in [(Wave::Saw, "saw"), (Wave::Pulse, "pulse")] {
                for b in [37, 137, 341] {
                    let a = patchwork::spectral_energy(w, OscMode::Naive, b, 0.23);
                    let z = patchwork::spectral_energy(w, OscMode::Polyblep, b, 0.23);
                    println!(
                        "{n} bin={b} naive={a:0.8} polyblep={z:0.8} reduction={:0.2}%",
                        (1. - z / a) * 100.
                    )
                }
            }
            for (mode, input, q) in [
                (FilterMode::LowPass, 100.0, std::f32::consts::FRAC_1_SQRT_2),
                (FilterMode::LowPass, 8000.0, std::f32::consts::FRAC_1_SQRT_2),
                (FilterMode::LowPass, 1000.0, 5.0),
                (FilterMode::LowPass, 1000.0, std::f32::consts::FRAC_1_SQRT_2),
                (FilterMode::HighPass, 100.0, std::f32::consts::FRAC_1_SQRT_2),
                (
                    FilterMode::HighPass,
                    8000.0,
                    std::f32::consts::FRAC_1_SQRT_2,
                ),
                (
                    FilterMode::BandPass,
                    1000.0,
                    std::f32::consts::FRAC_1_SQRT_2,
                ),
            ] {
                let gain = measure_filter_response(mode, input, 1000.0, q);
                println!(
                    "filter={mode:?} input={input:.0}Hz cutoff=1000Hz Q={q:.3} gain={gain:.5}"
                );
            }
            let mut noise = WhiteNoise::new(0x7061_7463_6877_6f72);
            let mut sum = 0.0_f64;
            let mut squares = 0.0_f64;
            for _ in 0..65_536 {
                let sample = noise.next_bipolar() as f64;
                sum += sample;
                squares += sample * sample;
            }
            let mean = sum / 65_536.0;
            let variance = squares / 65_536.0 - mean * mean;
            println!(
                "white-noise mean={mean:.6} variance={variance:.6} expected_variance={:.6}",
                1.0 / 3.0
            );
            Ok(())
        }
        Command::Stress {
            instrument,
            seconds,
        } => play(
            48000,
            stress_events(seconds, 48000),
            seconds as f32,
            load_preset(None)?,
            &instrument,
            1.0,
            Some("stress"),
        ),
    }
}
fn main() {
    if let Err(e) = run() {
        eprintln!("patchwork: {e}");
        std::process::exit(2)
    }
}

#[cfg(test)]
mod demo_tests {
    use super::{
        CallbackMetrics, checked_render_frames, comparison_effects, demo, load_preset, make_engine,
        midi, rescale_events,
    };
    use patchwork::NoteEvent;

    #[test]
    fn callback_histogram_reports_bounded_percentiles_and_empty_state() {
        let metrics = CallbackMetrics::new();
        assert_eq!(metrics.percentile(0.50), None);
        for duration in [
            100_000,
            999_000,
            1_000_000,
            1_001_000,
            2_667_000,
            5_333_000,
            10_667_000,
            25_000_000,
            100_000_000,
            100_100_000,
        ] {
            metrics.record(duration, 128, 48_000);
        }
        assert_eq!(metrics.percentile(0.50), Some(2_700));
        assert_eq!(metrics.percentile(0.90), Some(100_100));
        assert_eq!(metrics.percentile(1.0), None);
        assert_eq!(
            metrics
                .histogram_overflow
                .load(std::sync::atomic::Ordering::Relaxed),
            1
        );
        assert_eq!(
            metrics
                .max_duration
                .load(std::sync::atomic::Ordering::Relaxed),
            100_100_000
        );
    }

    #[test]
    fn external_identifiers_notes_durations_and_event_scaling_are_checked() {
        assert_eq!(midi(" A4 ").unwrap(), 69);
        assert_eq!(midi("C-1").unwrap(), 0);
        assert_eq!(midi("G9").unwrap(), 127);
        for value in ["", " ", "C##4", "C100", "128", "é4", "🪕", "/etc/passwd"] {
            assert!(midi(value).is_err(), "accepted malformed note {value:?}");
        }
        for value in ["../escape", "", "a/b", "a\\b", "é", "x".repeat(41).as_str()] {
            assert!(
                load_preset(Some(value.into())).is_err(),
                "accepted preset id {value:?}"
            );
        }
        assert_eq!(checked_render_frames(48_000, 1.5).unwrap(), 72_000);
        for (rate, seconds) in [
            (0, 1.0),
            (48_000, f32::NAN),
            (48_000, f32::INFINITY),
            (384_000, 1000.0),
        ] {
            assert!(checked_render_frames(rate, seconds).is_err());
        }
        let events = [NoteEvent {
            sample: 44_100,
            note: 60,
            on: true,
            velocity: 0.8,
            gate_frames: 22_050,
        }];
        let scaled = rescale_events(&events, 44_100, 48_000).unwrap();
        assert_eq!(scaled[0].sample, 48_000);
        assert_eq!(scaled[0].gate_frames, 24_000);
    }

    #[test]
    fn ping_pong_and_modulated_delay_demonstrations_have_distinct_phrasing() {
        let (ping_pong, ping_duration) = demo("ping-pong", 48_000).unwrap();
        let (modulated, modulated_duration) = demo("modulated-delay", 48_000).unwrap();
        assert_eq!(ping_pong.len(), 4);
        assert_eq!(
            ping_pong
                .iter()
                .map(|event| event.sample)
                .collect::<Vec<_>>(),
            [0, 96_000, 192_000, 288_000]
        );
        assert_eq!(ping_pong[0].gate_frames, 12_000);
        assert_eq!(ping_duration, 9.0);
        assert_eq!(modulated.len(), 6);
        assert_eq!(
            modulated
                .iter()
                .map(|event| event.sample)
                .collect::<Vec<_>>(),
            [0, 144_000, 288_000, 432_000, 576_000, 720_000]
        );
        assert_eq!(modulated[0].gate_frames, 120_000);
        assert_eq!(modulated_duration, 18.0);
    }

    #[test]
    fn reference_demos_select_valid_graphs_and_have_reproducible_material() {
        for name in [
            "room-tour",
            "cathedral-pad",
            "reverb-tails",
            "spatial-echoes",
            "stereo-width",
            "filter-tour",
            "resonance-sweep",
            "acid-sequence",
            "saturation-tour",
            "ladder-pad",
        ] {
            let (events, seconds) = demo(name, 48_000).unwrap();
            assert!(!events.is_empty(), "{name}");
            assert!(seconds > 0.0, "{name}");
            let mut engine = make_engine(48_000, Default::default(), "baseline", 1.0, Some(name))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            super::schedule_demo_parameters(&mut engine, Some(name), 48_000, "baseline")
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert!(engine.render(&mut [0.0, 0.0]).is_ok(), "{name}");
        }
    }

    #[test]
    fn room_and_width_demos_use_sequential_single_setting_graphs() {
        let (room_graphs, room_seconds) = comparison_effects(Some("room-tour")).unwrap();
        assert_eq!(room_seconds, 10.0);
        assert_eq!(room_graphs.len(), 3);
        for name in room_graphs {
            let graph = patchwork::graph::stereo_effect_graph(name)
                .unwrap()
                .compile(48_000.0)
                .unwrap();
            assert_eq!(
                graph
                    .modules()
                    .iter()
                    .filter(|module| matches!(
                        module.kind,
                        patchwork::graph::stereo::StereoModuleKind::Reverb { .. }
                    ))
                    .count(),
                1,
                "{name} contains only the room under comparison"
            );
        }

        let (width_graphs, width_seconds) = comparison_effects(Some("stereo-width")).unwrap();
        assert_eq!(width_seconds, 12.0);
        assert_eq!(width_graphs.len(), 3);
        let widths: Vec<_> = width_graphs
            .iter()
            .map(|name| {
                let graph = patchwork::graph::stereo_effect_graph(name).unwrap();
                graph
                    .modules
                    .iter()
                    .find_map(|module| match module.kind {
                        patchwork::graph::stereo::StereoModuleKind::StereoWidth { width } => {
                            Some(width)
                        }
                        _ => None,
                    })
                    .unwrap()
            })
            .collect();
        assert_eq!(widths, [0.0, 1.0, 1.75]);
    }

    #[test]
    fn cathedral_pad_changes_four_chords_over_the_same_sustained_phrase() {
        let (events, seconds) = demo("cathedral-pad", 48_000).unwrap();
        assert_eq!(seconds, 22.0);
        assert_eq!(events.len(), 16);
        let changes: Vec<_> = events
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chord| {
                (
                    chord[0].sample,
                    chord.iter().map(|event| event.note).collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            changes,
            [
                (0, vec![48, 52, 55, 59]),
                (192_000, vec![53, 57, 60, 64]),
                (384_000, vec![45, 52, 55, 60]),
                (576_000, vec![43, 50, 55, 59]),
            ]
        );
        assert!(events.iter().all(|event| event.gate_frames == 192_000));
    }
}
