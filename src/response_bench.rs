use std::{
    process::Command,
    thread,
    time::{Duration, Instant},
};

use clap::ValueEnum;
use patchwork::{
    Preset,
    audition::{
        COMMAND_CAPACITY, CommandOutcome, CommandTiming, RealtimeCommandKind, realtime_channel,
    },
    graph::reference_instruments,
};
use ratatui::{
    Terminal,
    backend::TestBackend,
    layout::{Constraint, Direction, Layout},
    widgets::{Block, Borders, Gauge, Paragraph},
};
use serde::Serialize;

pub const RESPONSE_SAMPLE_RATE: u32 = 48_000;
const DEFAULT_SIMULATED_BUFFER: u32 = 256;
const WARMUP_CALLBACKS: usize = 10;

#[derive(Clone, Copy, Debug, ValueEnum, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResponseWorkload {
    RapidRun,
    RepeatedNote,
    Polyphonic,
    InstrumentSwitch,
    UiPressure,
    Saturation,
}

impl ResponseWorkload {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RapidRun => "rapid-run",
            Self::RepeatedNote => "repeated-note",
            Self::Polyphonic => "polyphonic",
            Self::InstrumentSwitch => "instrument-switch",
            Self::UiPressure => "ui-pressure",
            Self::Saturation => "saturation",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stimulus {
    at: Duration,
    command: RealtimeCommandKind,
}

#[derive(Serialize)]
pub struct ResponseReport {
    pub schema_version: u32,
    pub revision: Option<String>,
    pub rust_toolchain: Option<String>,
    pub environment: EnvironmentReport,
    pub configuration: ConfigurationReport,
    pub workload: WorkloadReport,
    pub command_counts: CommandCounts,
    pub latency_statistics: LatencyReport,
    pub callback_statistics: CallbackReport,
    pub queue_statistics: QueueReport,
    pub audio_statistics: AudioReport,
    pub limitations: Vec<String>,
}

fn prepare_instrument_bank(
    preset: &Preset,
    sample_rate: f32,
    gain: f32,
    max_delay_instrument: Option<&str>,
) -> Result<(Vec<&'static str>, Vec<patchwork::graph::GraphEngine>), String> {
    let mut names = Vec::new();
    let mut engines = Vec::new();
    for (id, definition) in reference_instruments(preset) {
        let mut effects_graph = patchwork::graph::stereo_effect_graph(id);
        if max_delay_instrument == Some(id)
            && let Some(graph) = &mut effects_graph
        {
            // Measure reset with the full supported line capacity without changing audible times.
            for module in &mut graph.modules {
                if let patchwork::graph::stereo::StereoModuleKind::Delay { max_seconds, .. } =
                    &mut module.kind
                {
                    *max_seconds = 2.0;
                } else if let patchwork::graph::stereo::StereoModuleKind::Reverb { config } =
                    &mut module.kind
                {
                    config.room_size = 2.0;
                    config.rt60_seconds = 12.0;
                    config.diffusion = 1.0;
                    config.predelay_ms = 150.0;
                    config.early_late_balance = 0.5;
                    config.wet = 1.0;
                }
            }
        }
        let prepared = patchwork::graph::InstrumentDefinition {
            id: id.into(),
            voice_graph: definition,
            effects_graph,
        }
        .prepare(sample_rate)?;
        engines.push(prepared.instantiate(sample_rate, gain)?);
        names.push(id);
    }
    Ok((names, engines))
}

#[derive(Serialize)]
pub struct EnvironmentReport {
    pub operating_system: String,
    pub architecture: String,
    pub cpu_model: Option<String>,
    pub execution_mode: &'static str,
    pub working_tree_dirty: Option<bool>,
}

#[derive(Serialize)]
pub struct ConfigurationReport {
    pub build_profile: &'static str,
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub sample_format: &'static str,
    pub requested_buffer_frames: Option<u32>,
    pub simulated_callback_frames: u32,
}

#[derive(Serialize)]
pub struct WorkloadReport {
    pub name: ResponseWorkload,
    pub instrument: String,
    pub duration_ms: f64,
    pub requested_measurement_seconds: Option<u32>,
    pub scheduled_commands: usize,
    pub synthetic_ui_frames: u64,
    pub delay_history_prepopulated: bool,
    pub reverb_history_prepopulated: bool,
    pub maximum_delay_capacity_seconds: Option<f32>,
    pub effect_scenario: &'static str,
    pub effect_configuration: String,
    pub selected_effect_runtime_bytes: usize,
}

#[derive(Serialize)]
pub struct CommandCounts {
    pub published: u64,
    pub timing_eligible: u64,
    pub timings_recorded: u64,
    pub timing_drops: u64,
    pub commands_without_timing: u64,
    pub applied: u64,
    pub rejected: u64,
    pub invalidated_by_panic: u64,
    pub publication_failures: u64,
}

#[derive(Serialize, Default)]
pub struct LatencyReport {
    pub sample_count: usize,
    pub input_to_publish: LatencyStatistics,
    pub publish_to_callback: LatencyStatistics,
    pub input_to_callback: LatencyStatistics,
    pub dropped_timing_samples: u64,
}

#[derive(Serialize, Default)]
pub struct LatencyStatistics {
    pub unit: &'static str,
    pub min_us: Option<f64>,
    pub mean_us: Option<f64>,
    pub p50_us: Option<f64>,
    pub p95_us: Option<f64>,
    pub p99_us: Option<f64>,
    pub max_us: Option<f64>,
    pub p99_minus_p50_us: Option<f64>,
}

#[derive(Serialize)]
pub struct CallbackReport {
    pub count: u64,
    pub frames_min: Option<u32>,
    pub frames_average: Option<f64>,
    pub frames_max: Option<u32>,
    pub execution_duration: LatencyStatistics,
    pub utilization_percent_p50: Option<f64>,
    pub utilization_percent_p99: Option<f64>,
    pub deadline_exceedances: u64,
    pub observable_device_errors: Option<u64>,
}

#[derive(Serialize)]
pub struct QueueReport {
    pub command_capacity: usize,
    pub maximum_commands_per_callback: usize,
    pub command_publication_failures: u64,
    pub observation_drops: u64,
    pub timing_sample_drops: u64,
}

#[derive(Serialize)]
pub struct AudioReport {
    pub output_peak: f32,
    pub output_rms: f32,
    pub post_effects_pre_master_peak: f32,
    pub clipping_samples: u64,
    pub nonfinite_samples: u64,
    pub active_voices_at_end: usize,
    pub held_voices_at_end: usize,
    pub recovered_after_panic: Option<bool>,
}

#[derive(Default)]
struct CallbackSamples {
    durations_ns: Vec<u64>,
    utilizations: Vec<f64>,
    frames: Vec<u32>,
    deadline_exceedances: u64,
}

impl CallbackSamples {
    fn record(&mut self, frames: u32, duration_ns: u64) {
        let deadline_ns = frames as u64 * 1_000_000_000 / RESPONSE_SAMPLE_RATE as u64;
        if duration_ns > deadline_ns {
            self.deadline_exceedances += 1;
        }
        self.durations_ns.push(duration_ns);
        self.utilizations
            .push(duration_ns as f64 / deadline_ns.max(1) as f64 * 100.0);
        self.frames.push(frames);
    }

    fn report(&mut self) -> CallbackReport {
        let count = self.durations_ns.len() as u64;
        let mut frame_values = self.frames.clone();
        frame_values.sort_unstable();
        let mut utilization = self.utilizations.clone();
        utilization.sort_by(f64::total_cmp);
        CallbackReport {
            count,
            frames_min: frame_values.first().copied(),
            frames_average: (!frame_values.is_empty()).then(|| {
                frame_values.iter().map(|value| *value as u64).sum::<u64>() as f64
                    / frame_values.len() as f64
            }),
            frames_max: frame_values.last().copied(),
            execution_duration: statistics(&self.durations_ns),
            utilization_percent_p50: percentile_f64(&utilization, 0.50),
            utilization_percent_p99: percentile_f64(&utilization, 0.99),
            deadline_exceedances: self.deadline_exceedances,
            observable_device_errors: None,
        }
    }
}

pub fn run_response_benchmark(
    workload: ResponseWorkload,
    instrument_name: &str,
    requested_buffer_frames: Option<u32>,
    duration_seconds: u32,
    json_output: Option<&std::path::Path>,
    populate_delay_history: bool,
) -> Result<ResponseReport, String> {
    if cfg!(debug_assertions) {
        eprintln!(
            "warning: response benchmark is running a debug build; compare only with the same profile"
        );
    }
    if let Some(frames) = requested_buffer_frames
        && ![64, 128, 256, 512].contains(&frames)
    {
        return Err("buffer frames must be one of 64, 128, 256 or 512".into());
    }
    let simulated_frames = requested_buffer_frames.unwrap_or(DEFAULT_SIMULATED_BUFFER);
    if duration_seconds < 60 && !matches!(workload, ResponseWorkload::Saturation) {
        return Err("paced responsiveness workloads require at least 60 seconds".into());
    }
    if duration_seconds > 3_600 && !matches!(workload, ResponseWorkload::Saturation) {
        return Err("paced responsiveness workloads are limited to one hour".into());
    }
    let preset = Preset::default();
    let graph_definitions = reference_instruments(&preset);
    let selected = graph_definitions
        .iter()
        .position(|(name, _)| *name == instrument_name)
        .ok_or_else(|| format!("unknown instrument {instrument_name}"))?;
    let (has_delay, has_reverb) = patchwork::graph::stereo_effect_graph(instrument_name)
        .map(|graph| {
            graph
                .modules
                .into_iter()
                .fold((false, false), |(delay, reverb), module| {
                    (
                        delay
                            || matches!(
                                module.kind,
                                patchwork::graph::stereo::StereoModuleKind::Delay { .. }
                            ),
                        reverb
                            || matches!(
                                module.kind,
                                patchwork::graph::stereo::StereoModuleKind::Reverb { .. }
                            ),
                    )
                })
        })
        .unwrap_or((false, false));
    let delay_history_prepopulated = populate_delay_history && has_delay;
    let reverb_history_prepopulated = populate_delay_history && has_reverb;
    if populate_delay_history && !has_delay && !has_reverb {
        return Err("--populate-delay-history requires a Delay or Reverb module".into());
    }
    let (names, mut engines) = prepare_instrument_bank(
        &preset,
        RESPONSE_SAMPLE_RATE as f32,
        0.7,
        populate_delay_history.then_some(instrument_name),
    )?;
    let selected_effect_runtime_bytes = engines[selected].stereo_effect_memory_bytes();
    if populate_delay_history {
        if patchwork::graph::stereo_effect_graph(instrument_name).is_none() {
            return Err("--populate-delay-history requires an effect instrument".into());
        }
        let engine = &mut engines[selected];
        engine.note_on(60, None)?;
        let mut warm = vec![0.0_f32; 512];
        for _ in 0..(RESPONSE_SAMPLE_RATE * 2 / 256) {
            engine
                .render_pre_master(&mut warm)
                .map_err(str::to_string)?;
        }
        engine.note_off(60);
        for _ in 0..(RESPONSE_SAMPLE_RATE * 3 / 256) {
            engine
                .render_pre_master(&mut warm)
                .map_err(str::to_string)?;
        }
        if engine.active_voices() != 0 {
            return Err("delay-history warmup did not release all voices".into());
        }
    }
    let (mut client, mut audio) = realtime_channel(engines, selected, 0.7)?;
    let mut output = vec![0.0_f32; simulated_frames as usize * 2];

    for _ in 0..WARMUP_CALLBACKS {
        audio.process(&mut output);
        let _ = client.latest_observation();
        while client.pop_timing().is_some() {}
    }

    if matches!(workload, ResponseWorkload::Saturation) {
        return saturation_report(
            workload,
            instrument_name,
            requested_buffer_frames,
            simulated_frames,
            client,
            audio,
            output,
            names,
            json_output,
            delay_history_prepopulated,
            reverb_history_prepopulated,
            selected_effect_runtime_bytes,
        );
    }

    let stimuli = repeated_stimuli(
        workload,
        RESPONSE_SAMPLE_RATE,
        names.len(),
        Duration::from_secs(duration_seconds as u64),
    );
    let scheduled_commands = stimuli.len();
    let period =
        Duration::from_nanos(simulated_frames as u64 * 1_000_000_000 / RESPONSE_SAMPLE_RATE as u64);
    let start = Instant::now();
    let mut next_callback = start + period;
    let settle = Duration::from_millis(2_500);
    let measurement_end = start + Duration::from_secs(duration_seconds as u64);
    let settle_frames = (settle.as_secs_f64() * RESPONSE_SAMPLE_RATE as f64) as u64;
    let mut rendered_tail_frames = 0_u64;
    let mut next_stimulus = 0;
    let mut published = 0_u64;
    let mut publication_failures = 0_u64;
    let mut timings = Vec::with_capacity(scheduled_commands);
    let mut callback_samples = CallbackSamples::default();
    let mut synthetic_ui_frames = 0_u64;
    let mut test_terminal = if matches!(workload, ResponseWorkload::UiPressure) {
        Some(Terminal::new(TestBackend::new(80, 24)).unwrap_or_else(|never| match never {}))
    } else {
        None
    };
    let termination_deadline = measurement_end + settle + Duration::from_secs(5);

    while next_stimulus < stimuli.len()
        || Instant::now() < measurement_end
        || rendered_tail_frames < settle_frames
    {
        let now = Instant::now();
        if now >= termination_deadline && next_stimulus == stimuli.len() {
            let accounted = timings.len() as u64 + client.timing_drops();
            if accounted < published {
                return Err(format!(
                    "response benchmark timed out: timing-eligible={published}, recorded={}, dropped={}, missing={}",
                    timings.len(),
                    client.timing_drops(),
                    published.saturating_sub(accounted)
                ));
            }
        }
        if next_stimulus < stimuli.len() && now >= start + stimuli[next_stimulus].at {
            client.mark_input_received();
            if client.publish(stimuli[next_stimulus].command) {
                published += 1;
            } else {
                publication_failures += 1;
            }
            next_stimulus += 1;
            if let Some(terminal) = test_terminal.as_mut() {
                let _ = terminal
                    .draw(|frame| {
                        let rows = Layout::default()
                            .direction(Direction::Vertical)
                            .constraints([Constraint::Length(3), Constraint::Min(2)])
                            .split(frame.area());
                        frame.render_widget(
                            Paragraph::new("Synthetic audition status refresh")
                                .block(Block::default().borders(Borders::ALL)),
                            rows[0],
                        );
                        frame.render_widget(
                            Gauge::default()
                                .ratio((next_stimulus % 100) as f64 / 100.0)
                                .block(Block::default().borders(Borders::ALL)),
                            rows[1],
                        );
                    })
                    .unwrap_or_else(|never| match never {});
                synthetic_ui_frames += 1;
            }
        }
        let now = Instant::now();
        if now >= next_callback {
            let callback_start = Instant::now();
            audio.process(&mut output);
            std::hint::black_box(&output);
            let elapsed = callback_start.elapsed().as_nanos().min(u64::MAX as u128) as u64;
            callback_samples.record(simulated_frames, elapsed);
            next_callback += period;
            let _ = client.latest_observation();
            while let Some(timing) = client.pop_timing() {
                timings.push(timing);
            }
            let all_commands_applied = timings.len() as u64 + client.timing_drops() >= published;
            if callback_start >= measurement_end
                && next_stimulus == stimuli.len()
                && all_commands_applied
            {
                rendered_tail_frames = rendered_tail_frames.saturating_add(simulated_frames as u64);
            }
            continue;
        }
        let next_event = stimuli.get(next_stimulus).map(|event| start + event.at);
        let wake_at = next_event.map_or(next_callback, |event| event.min(next_callback));
        if wake_at > now {
            thread::sleep(wake_at.duration_since(now));
        }
    }

    let counts = count_outcomes(
        &timings,
        published,
        publication_failures,
        client.timing_drops(),
    );
    let latency = latency_report(&timings, client.timing_drops());
    let stats = audio.output_statistics();
    let audio_report = AudioReport {
        output_peak: stats.peak,
        output_rms: stats.rms,
        post_effects_pre_master_peak: stats.post_effects_peak,
        clipping_samples: stats.clipping_samples,
        nonfinite_samples: stats.nonfinite_samples,
        active_voices_at_end: audio.active_voices(),
        held_voices_at_end: audio.held_voices(),
        recovered_after_panic: None,
    };
    let elapsed_ms = start.elapsed().as_secs_f64() * 1_000.0;
    let report = make_report(
        workload,
        instrument_name,
        requested_buffer_frames,
        simulated_frames,
        elapsed_ms,
        Some(duration_seconds),
        scheduled_commands,
        synthetic_ui_frames,
        counts,
        latency,
        callback_samples.report(),
        client.failed_publications(),
        client.observation_drops(),
        audio.timing_drops(),
        audio_report,
        delay_history_prepopulated,
        reverb_history_prepopulated,
        delay_history_prepopulated.then_some(2.0),
        selected_effect_runtime_bytes,
    );
    output_report(&report, json_output)?;
    Ok(report)
}

#[cfg(test)]
mod bank_tests {
    use super::*;

    #[test]
    fn response_bank_attaches_effects_only_to_their_named_instruments() {
        let (names, engines) =
            prepare_instrument_bank(&Preset::default(), 48_000.0, 0.7, None).unwrap();
        assert_eq!(names.len(), engines.len());
        let memory: Vec<_> = engines
            .iter()
            .map(|engine| engine.stereo_effect_memory_bytes())
            .collect();
        for id in ["baseline", "glass-tide", "signal-drift"] {
            let i = names.iter().position(|name| *name == id).unwrap();
            assert_eq!(memory[i], 0, "{id} unexpectedly has effect buffers");
        }
        for id in [
            "velvet-circuit-stereo",
            "tremor-stereo",
            "velvet-circuit-chorus",
            "glass-tide-echo",
            "signal-drift-echo",
        ] {
            let i = names.iter().position(|name| *name == id).unwrap();
            assert!(memory[i] > 0, "{id} is missing effect state");
        }
    }

    #[test]
    fn maximum_delay_reset_workload_compiles_full_capacity_only_for_selected_instance() {
        let (_, standard) =
            prepare_instrument_bank(&Preset::default(), 48_000.0, 0.7, None).unwrap();
        let (names, maximum) =
            prepare_instrument_bank(&Preset::default(), 48_000.0, 0.7, Some("glass-tide-echo"))
                .unwrap();
        let index = names
            .iter()
            .position(|name| *name == "glass-tide-echo")
            .unwrap();
        assert!(
            maximum[index].stereo_effect_memory_bytes()
                - standard[index].stereo_effect_memory_bytes()
                >= 500_000
        );
        let baseline = names.iter().position(|name| *name == "baseline").unwrap();
        assert_eq!(maximum[baseline].stereo_effect_memory_bytes(), 0);
    }
}

fn make_stimuli(workload: ResponseWorkload, sample_rate: u32, instruments: usize) -> Vec<Stimulus> {
    let mut stimuli = Vec::new();
    let intervals_ms = [125.0, 62.5, 31.25, 15.625];
    match workload {
        ResponseWorkload::RapidRun | ResponseWorkload::UiPressure => {
            let notes: Vec<u8> = (60..=84).chain((60..84).rev()).collect();
            let mut cursor = Duration::ZERO;
            for interval_ms in intervals_ms {
                let interval = Duration::from_secs_f64(interval_ms / 1_000.0);
                let gate = (interval.as_secs_f64() * sample_rate as f64 * 0.8) as u64;
                for note in &notes {
                    stimuli.push(Stimulus {
                        at: cursor,
                        command: RealtimeCommandKind::TriggerNote {
                            note: *note,
                            velocity: 0.8,
                            gate_frames: gate,
                        },
                    });
                    cursor += interval;
                }
                cursor += Duration::from_millis(250);
            }
        }
        ResponseWorkload::RepeatedNote => {
            let mut cursor = Duration::ZERO;
            for interval_ms in intervals_ms {
                let interval = Duration::from_secs_f64(interval_ms / 1_000.0);
                let gate = (interval.as_secs_f64() * sample_rate as f64 * 0.9) as u64;
                for _ in 0..32 {
                    stimuli.push(Stimulus {
                        at: cursor,
                        command: RealtimeCommandKind::TriggerNote {
                            note: 60,
                            velocity: 0.8,
                            gate_frames: gate,
                        },
                    });
                    cursor += interval;
                }
                cursor += Duration::from_millis(250);
            }
        }
        ResponseWorkload::Polyphonic => {
            let interval = Duration::from_millis(20);
            for note_index in 0..40_u8 {
                let note = 48 + note_index;
                let at = interval * note_index as u32;
                stimuli.push(Stimulus {
                    at,
                    command: RealtimeCommandKind::NoteOn {
                        note,
                        velocity: 0.75,
                    },
                });
                if note_index >= 8 {
                    stimuli.push(Stimulus {
                        at: at + Duration::from_millis(5),
                        command: RealtimeCommandKind::NoteOff { note: note - 8 },
                    });
                }
            }
            for note in 48..88 {
                stimuli.push(Stimulus {
                    at: Duration::from_millis(1_000 + (note as u64 - 48) * 5),
                    command: RealtimeCommandKind::NoteOff { note },
                });
            }
        }
        ResponseWorkload::InstrumentSwitch => {
            for index in 0..32_usize {
                let at = Duration::from_millis(index as u64 * 125);
                stimuli.push(Stimulus {
                    at,
                    command: RealtimeCommandKind::NoteOn {
                        note: 48 + (index % 24) as u8,
                        velocity: 0.8,
                    },
                });
                stimuli.push(Stimulus {
                    at: at + Duration::from_millis(25),
                    command: RealtimeCommandKind::ActivateInstrument {
                        index: (index % instruments) as u8,
                    },
                });
                stimuli.push(Stimulus {
                    at: at + Duration::from_millis(100),
                    command: RealtimeCommandKind::NoteOff {
                        note: 48 + (index % 24) as u8,
                    },
                });
            }
        }
        ResponseWorkload::Saturation => {}
    }
    stimuli.sort_by_key(|event| event.at);
    stimuli
}

fn repeated_stimuli(
    workload: ResponseWorkload,
    sample_rate: u32,
    instruments: usize,
    measurement_duration: Duration,
) -> Vec<Stimulus> {
    let schedule = make_stimuli(workload, sample_rate, instruments);
    if schedule.is_empty() {
        return schedule;
    }
    let cycle_duration =
        schedule.last().expect("nonempty schedule").at + Duration::from_millis(500);
    let cycle_count = measurement_duration
        .as_nanos()
        .div_ceil(cycle_duration.as_nanos()) as usize;
    let mut repeated = Vec::with_capacity(schedule.len().saturating_mul(cycle_count));
    for cycle in 0..cycle_count {
        let offset = cycle_duration * cycle as u32;
        repeated.extend(schedule.iter().filter_map(|stimulus| {
            let at = offset + stimulus.at;
            (at < measurement_duration).then_some(Stimulus {
                at,
                command: stimulus.command,
            })
        }));
    }
    repeated
}

#[allow(clippy::too_many_arguments)]
fn saturation_report(
    workload: ResponseWorkload,
    instrument_name: &str,
    requested_buffer_frames: Option<u32>,
    simulated_frames: u32,
    mut client: patchwork::audition::AuditionClient,
    mut audio: patchwork::audition::RealtimeAudio,
    mut output: Vec<f32>,
    _names: Vec<&str>,
    json_output: Option<&std::path::Path>,
    delay_history_prepopulated: bool,
    reverb_history_prepopulated: bool,
    selected_effect_runtime_bytes: usize,
) -> Result<ResponseReport, String> {
    let start = Instant::now();
    let mut published = 0_u64;
    let mut timings = Vec::with_capacity(COMMAND_CAPACITY + 1);
    let mut callbacks = CallbackSamples::default();
    for note in 0..COMMAND_CAPACITY {
        if client.publish(RealtimeCommandKind::NoteOn {
            note: (note % 128) as u8,
            velocity: 0.7,
        }) {
            published += 1;
        }
    }
    if client.publish(RealtimeCommandKind::NoteOn {
        note: 60,
        velocity: 0.7,
    }) {
        published += 1;
    }
    let publication_failures = client.failed_publications();
    client.publish(RealtimeCommandKind::AllNotesOff);
    for _ in 0..=COMMAND_CAPACITY / patchwork::audition::MAX_COMMANDS_PER_CALLBACK {
        let before = Instant::now();
        audio.process(&mut output);
        std::hint::black_box(&output);
        callbacks.record(
            simulated_frames,
            before.elapsed().as_nanos().min(u64::MAX as u128) as u64,
        );
        let _ = client.latest_observation();
        while let Some(timing) = client.pop_timing() {
            timings.push(timing);
        }
    }
    let recovered = client.publish(RealtimeCommandKind::NoteOn {
        note: 60,
        velocity: 0.7,
    });
    published += u64::from(recovered);
    let before = Instant::now();
    audio.process(&mut output);
    std::hint::black_box(&output);
    callbacks.record(
        simulated_frames,
        before.elapsed().as_nanos().min(u64::MAX as u128) as u64,
    );
    while let Some(timing) = client.pop_timing() {
        timings.push(timing);
    }
    let recovered_after_panic = recovered && audio.active_voices() > 0;
    client.publish(RealtimeCommandKind::AllNotesOff);
    for _ in 0..2 {
        audio.process(&mut output);
        while let Some(timing) = client.pop_timing() {
            timings.push(timing);
        }
    }
    let counts = count_outcomes(
        &timings,
        published,
        publication_failures,
        client.timing_drops(),
    );
    let latency = latency_report(&timings, client.timing_drops());
    let stats = audio.output_statistics();
    let report = make_report(
        workload,
        instrument_name,
        requested_buffer_frames,
        simulated_frames,
        start.elapsed().as_secs_f64() * 1_000.0,
        None,
        COMMAND_CAPACITY + 2,
        0,
        counts,
        latency,
        callbacks.report(),
        client.failed_publications(),
        client.observation_drops(),
        audio.timing_drops(),
        AudioReport {
            output_peak: stats.peak,
            output_rms: stats.rms,
            post_effects_pre_master_peak: stats.post_effects_peak,
            clipping_samples: stats.clipping_samples,
            nonfinite_samples: stats.nonfinite_samples,
            active_voices_at_end: audio.active_voices(),
            held_voices_at_end: audio.held_voices(),
            recovered_after_panic: Some(recovered_after_panic),
        },
        delay_history_prepopulated,
        reverb_history_prepopulated,
        (delay_history_prepopulated).then_some(2.0),
        selected_effect_runtime_bytes,
    );
    output_report(&report, json_output)?;
    Ok(report)
}

fn count_outcomes(
    timings: &[CommandTiming],
    published: u64,
    publication_failures: u64,
    timing_drops: u64,
) -> CommandCounts {
    CommandCounts {
        published,
        timing_eligible: published,
        timings_recorded: timings.len() as u64,
        timing_drops,
        commands_without_timing: published.saturating_sub(timings.len() as u64 + timing_drops),
        applied: timings
            .iter()
            .filter(|timing| timing.outcome == CommandOutcome::Applied)
            .count() as u64,
        rejected: timings
            .iter()
            .filter(|timing| timing.outcome == CommandOutcome::Rejected)
            .count() as u64,
        invalidated_by_panic: timings
            .iter()
            .filter(|timing| timing.outcome == CommandOutcome::InvalidatedByPanic)
            .count() as u64,
        publication_failures,
    }
}

fn latency_report(timings: &[CommandTiming], dropped: u64) -> LatencyReport {
    let successful: Vec<_> = timings
        .iter()
        .filter(|timing| timing.outcome == CommandOutcome::Applied)
        .collect();
    LatencyReport {
        sample_count: successful.len(),
        input_to_publish: statistics(
            &successful
                .iter()
                .map(|timing| timing.input_to_publish_ns)
                .collect::<Vec<_>>(),
        ),
        publish_to_callback: statistics(
            &successful
                .iter()
                .map(|timing| timing.publish_to_callback_ns)
                .collect::<Vec<_>>(),
        ),
        input_to_callback: statistics(
            &successful
                .iter()
                .map(|timing| timing.input_to_callback_ns)
                .collect::<Vec<_>>(),
        ),
        dropped_timing_samples: dropped,
    }
}

fn statistics(values_ns: &[u64]) -> LatencyStatistics {
    if values_ns.is_empty() {
        return LatencyStatistics {
            unit: "microseconds",
            ..LatencyStatistics::default()
        };
    }
    let mut sorted = values_ns.to_vec();
    sorted.sort_unstable();
    let p50 = percentile_u64(&sorted, 0.50).unwrap_or(0) as f64 / 1_000.0;
    let p99 = percentile_u64(&sorted, 0.99).unwrap_or(0) as f64 / 1_000.0;
    LatencyStatistics {
        unit: "microseconds",
        min_us: sorted.first().map(|value| *value as f64 / 1_000.0),
        mean_us: Some(
            sorted.iter().map(|value| *value as f64).sum::<f64>() / sorted.len() as f64 / 1_000.0,
        ),
        p50_us: Some(p50),
        p95_us: percentile_u64(&sorted, 0.95).map(|value| value as f64 / 1_000.0),
        p99_us: Some(p99),
        max_us: sorted.last().map(|value| *value as f64 / 1_000.0),
        p99_minus_p50_us: Some(p99 - p50),
    }
}

fn percentile_u64(sorted: &[u64], quantile: f64) -> Option<u64> {
    if sorted.is_empty() {
        None
    } else {
        let index = ((sorted.len() as f64 * quantile).ceil() as usize)
            .saturating_sub(1)
            .min(sorted.len() - 1);
        Some(sorted[index])
    }
}

fn percentile_f64(sorted: &[f64], quantile: f64) -> Option<f64> {
    if sorted.is_empty() {
        None
    } else {
        let index = ((sorted.len() as f64 * quantile).ceil() as usize)
            .saturating_sub(1)
            .min(sorted.len() - 1);
        Some(sorted[index])
    }
}

#[allow(clippy::too_many_arguments)]
fn make_report(
    workload: ResponseWorkload,
    instrument: &str,
    requested_buffer_frames: Option<u32>,
    simulated_callback_frames: u32,
    duration_ms: f64,
    requested_measurement_seconds: Option<u32>,
    scheduled_commands: usize,
    synthetic_ui_frames: u64,
    command_counts: CommandCounts,
    latency_statistics: LatencyReport,
    callback_statistics: CallbackReport,
    command_publication_failures: u64,
    observation_drops: u64,
    timing_sample_drops: u64,
    audio_statistics: AudioReport,
    delay_history_prepopulated: bool,
    reverb_history_prepopulated: bool,
    maximum_delay_capacity_seconds: Option<f32>,
    selected_effect_runtime_bytes: usize,
) -> ResponseReport {
    ResponseReport {
        schema_version: 1,
        revision: command_output("git", &["rev-parse", "--short", "HEAD"]),
        rust_toolchain: command_output("rustc", &["--version"]),
        environment: EnvironmentReport {
            operating_system: format!("{} {}", std::env::consts::OS, std::env::consts::FAMILY),
            architecture: std::env::consts::ARCH.into(),
            cpu_model: command_output("sysctl", &["-n", "machdep.cpu.brand_string"]),
            execution_mode: "paced_callback_simulation",
            working_tree_dirty: git_worktree_dirty(),
        },
        configuration: ConfigurationReport {
            build_profile: if cfg!(debug_assertions) { "debug" } else { "release" },
            sample_rate_hz: RESPONSE_SAMPLE_RATE,
            channels: 2,
            sample_format: "f32",
            requested_buffer_frames,
            simulated_callback_frames,
        },
        workload: WorkloadReport {
            name: workload,
            instrument: instrument.to_string(),
            duration_ms,
            requested_measurement_seconds,
            scheduled_commands,
            synthetic_ui_frames,
            delay_history_prepopulated,
            reverb_history_prepopulated,
            maximum_delay_capacity_seconds,
            effect_scenario: if delay_history_prepopulated || reverb_history_prepopulated {
                "maximum_effect_capacity_stress"
            } else {
                "musical_defaults"
            },
            effect_configuration: match (delay_history_prepopulated, reverb_history_prepopulated) {
                (true, true) => "Delay max_seconds=2.0; Reverb room_size=2.0, rt60_seconds=12.0, diffusion=1.0, predelay_ms=150.0, early_late_balance=0.5, wet=1.0".into(),
                (true, false) => "Delay max_seconds=2.0".into(),
                (false, true) => "Reverb room_size=2.0, rt60_seconds=12.0, diffusion=1.0, predelay_ms=150.0, early_late_balance=0.5, wet=1.0".into(),
                (false, false) => "unmodified reference-instrument effect parameters".into(),
            },
            selected_effect_runtime_bytes,
        },
        command_counts,
        latency_statistics,
        callback_statistics,
        queue_statistics: QueueReport {
            command_capacity: COMMAND_CAPACITY,
            maximum_commands_per_callback: patchwork::audition::MAX_COMMANDS_PER_CALLBACK,
            command_publication_failures,
            observation_drops,
            timing_sample_drops,
        },
        audio_statistics,
        limitations: vec![
            "Paced callback simulation; not a physical CoreAudio callback or speaker-latency measurement.".into(),
            "Input receipt is the benchmark stimulus timestamp, not physical keyboard actuation or terminal delivery.".into(),
            "Simulated buffer size is a callback cadence setting; it is not a negotiated hardware buffer.".into(),
            "Callback deadline exceedances in this harness do not establish device underruns.".into(),
            "UI-pressure is a synchronous terminal stall-injection scenario on the stimulus thread, not measured production audio-thread UI contention.".into(),
        ],
    }
}

fn command_output(command: &str, args: &[&str]) -> Option<String> {
    Command::new(command)
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|value| !value.is_empty())
}

fn git_worktree_dirty() -> Option<bool> {
    Command::new("git")
        .args(["status", "--porcelain"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| !output.stdout.is_empty())
}

fn output_report(
    report: &ResponseReport,
    json_output: Option<&std::path::Path>,
) -> Result<(), String> {
    let json = serde_json::to_string_pretty(report).map_err(|error| error.to_string())?;
    if let Some(path) = json_output {
        std::fs::write(path, &json).map_err(|error| error.to_string())?;
    }
    print_human(report);
    println!("\nJSON report:\n{json}");
    if let Some(path) = json_output {
        println!("\nWrote JSON report to {}", path.display());
    }
    Ok(())
}

fn print_human(report: &ResponseReport) {
    println!(
        "Response benchmark: {} | {} | {:.0} ms | {:?} build | paced callback simulation | {:?} frames requested / {} simulated",
        report.workload.name.as_str(),
        report.workload.instrument,
        report.workload.duration_ms,
        report.configuration.build_profile,
        report.configuration.requested_buffer_frames,
        report.configuration.simulated_callback_frames,
    );
    println!(
        "{} callbacks; frames min/avg/max {:?}/{:?}/{:?}; deadline exceedances {}; timing samples {} (dropped {})",
        report.callback_statistics.count,
        report.callback_statistics.frames_min,
        report.callback_statistics.frames_average,
        report.callback_statistics.frames_max,
        report.callback_statistics.deadline_exceedances,
        report.latency_statistics.sample_count,
        report.latency_statistics.dropped_timing_samples,
    );
    println!(
        "callback execution p50/p95/p99/max {:?}/{:?}/{:?}/{:?} us; utilization p50/p99 {:?}/{:?}%; device errors {:?}",
        report.callback_statistics.execution_duration.p50_us,
        report.callback_statistics.execution_duration.p95_us,
        report.callback_statistics.execution_duration.p99_us,
        report.callback_statistics.execution_duration.max_us,
        report.callback_statistics.utilization_percent_p50,
        report.callback_statistics.utilization_percent_p99,
        report.callback_statistics.observable_device_errors,
    );
    print_latency(
        "event receipt -> command publication",
        &report.latency_statistics.input_to_publish,
        report.latency_statistics.sample_count,
    );
    print_latency(
        "publication -> callback application",
        &report.latency_statistics.publish_to_callback,
        report.latency_statistics.sample_count,
    );
    print_latency(
        "event receipt -> callback application",
        &report.latency_statistics.input_to_callback,
        report.latency_statistics.sample_count,
    );
    println!(
        "commands published/applied/rejected/invalidated/publication-dropped: {}/{}/{}/{}/{}; timing eligible/recorded/dropped/missing: {}/{}/{}/{}; audio peak {:.4}, RMS {:.4}, clipping {}, nonfinite {}",
        report.command_counts.published,
        report.command_counts.applied,
        report.command_counts.rejected,
        report.command_counts.invalidated_by_panic,
        report.queue_statistics.command_publication_failures,
        report.command_counts.timing_eligible,
        report.command_counts.timings_recorded,
        report.command_counts.timing_drops,
        report.command_counts.commands_without_timing,
        report.audio_statistics.output_peak,
        report.audio_statistics.output_rms,
        report.audio_statistics.clipping_samples,
        report.audio_statistics.nonfinite_samples,
    );
}

fn print_latency(label: &str, statistics: &LatencyStatistics, sample_count: usize) {
    println!(
        "{label}: n={} p50/p95/p99/max={:?}/{:?}/{:?}/{:?} us",
        sample_count, statistics.p50_us, statistics.p95_us, statistics.p99_us, statistics.max_us,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responsiveness_workload_schedules_are_ordered_and_reproducible() {
        let expected = [
            (ResponseWorkload::RapidRun, 196),
            (ResponseWorkload::RepeatedNote, 128),
            (ResponseWorkload::Polyphonic, 112),
            (ResponseWorkload::InstrumentSwitch, 96),
            (ResponseWorkload::UiPressure, 196),
            (ResponseWorkload::Saturation, 0),
        ];
        for (workload, count) in expected {
            let first = make_stimuli(workload, RESPONSE_SAMPLE_RATE, 7);
            let second = make_stimuli(workload, RESPONSE_SAMPLE_RATE, 7);
            assert_eq!(first.len(), count);
            assert_eq!(first, second);
            assert!(first.windows(2).all(|pair| pair[0].at <= pair[1].at));
        }
    }

    #[test]
    fn sixty_second_workload_repeats_the_complete_schedule_deterministically() {
        let duration = Duration::from_secs(60);
        let first = repeated_stimuli(
            ResponseWorkload::RapidRun,
            RESPONSE_SAMPLE_RATE,
            7,
            duration,
        );
        let second = repeated_stimuli(
            ResponseWorkload::RapidRun,
            RESPONSE_SAMPLE_RATE,
            7,
            duration,
        );
        assert!(first.len() > 196);
        assert_eq!(first, second);
        assert!(first.last().is_some_and(|event| event.at < duration));
        assert!(first.windows(2).all(|pair| pair[0].at <= pair[1].at));
    }

    #[test]
    fn report_percentiles_handle_empty_and_single_sample_windows() {
        assert_eq!(statistics(&[]).p99_us, None);
        assert_eq!(statistics(&[1_500]).p50_us, Some(1.5));
        assert_eq!(statistics(&[1_500]).max_us, Some(1.5));
    }

    #[test]
    fn saturation_workload_accounts_for_all_notes_off_and_recovery() {
        let report = run_response_benchmark(
            ResponseWorkload::Saturation,
            "glass-tide-cathedral",
            Some(128),
            1,
            None,
            true,
        )
        .unwrap();
        assert!(report.audio_statistics.recovered_after_panic.unwrap());
        assert_eq!(report.audio_statistics.active_voices_at_end, 0);
        assert_eq!(
            report.command_counts.timing_eligible,
            report.command_counts.published
        );
        assert_eq!(report.command_counts.commands_without_timing, 0);
        assert_eq!(report.command_counts.timing_drops, 0);
        assert_eq!(
            report.workload.effect_scenario,
            "maximum_effect_capacity_stress"
        );
        assert!(report.workload.selected_effect_runtime_bytes > 0);
    }

    #[test]
    fn workload_names_serialize_in_the_versioned_machine_report() {
        assert_eq!(
            serde_json::to_value(ResponseWorkload::RapidRun).unwrap(),
            serde_json::json!("rapid_run")
        );
        assert_eq!(ResponseWorkload::RapidRun.as_str(), "rapid-run");
    }
}
