use std::{
    collections::{HashMap, HashSet},
    io::{self, Stdout},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use cpal::BufferSize;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossterm::{
    event::{
        self, Event, KeyCode, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags,
        PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use patchwork::{
    Preset,
    audition::{AuditionAction, AuditionState, PerformanceMode, realtime_channel},
    graph::reference_instruments,
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Gauge, Paragraph},
};

const UI_TICK: Duration = Duration::from_millis(33);
const MAX_INPUT_EVENTS_PER_REFRESH: usize = 32;
const CALLBACK_HISTOGRAM_BUCKETS: usize = 1_002;

struct LiveMetrics {
    sample_rate_hz: u32,
    audio_errors: AtomicU64,
    callback_count: AtomicU64,
    callback_total_frames: AtomicU64,
    callback_min_frames: AtomicU64,
    callback_max_frames: AtomicU64,
    callback_max_duration_ns: AtomicU64,
    callback_min_duration_ns: AtomicU64,
    callback_deadline_exceedances: AtomicU64,
    callback_histogram_overflow: AtomicU64,
    callback_duration_histogram: [AtomicU64; CALLBACK_HISTOGRAM_BUCKETS],
}

impl LiveMetrics {
    fn new(sample_rate_hz: u32) -> Self {
        Self {
            sample_rate_hz,
            audio_errors: AtomicU64::new(0),
            callback_count: AtomicU64::new(0),
            callback_total_frames: AtomicU64::new(0),
            callback_min_frames: AtomicU64::new(u64::MAX),
            callback_max_frames: AtomicU64::new(0),
            callback_max_duration_ns: AtomicU64::new(0),
            callback_min_duration_ns: AtomicU64::new(u64::MAX),
            callback_deadline_exceedances: AtomicU64::new(0),
            callback_histogram_overflow: AtomicU64::new(0),
            callback_duration_histogram: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }

    fn record_callback(&self, frames: u64, sample_rate: u32, duration_ns: u64) {
        self.callback_count.fetch_add(1, Ordering::Relaxed);
        self.callback_total_frames
            .fetch_add(frames, Ordering::Relaxed);
        self.callback_min_frames
            .fetch_min(frames, Ordering::Relaxed);
        self.callback_max_frames
            .fetch_max(frames, Ordering::Relaxed);
        self.callback_max_duration_ns
            .fetch_max(duration_ns, Ordering::Relaxed);
        self.callback_min_duration_ns
            .fetch_min(duration_ns, Ordering::Relaxed);
        let deadline_ns = frames.saturating_mul(1_000_000_000) / sample_rate.max(1) as u64;
        if duration_ns > deadline_ns {
            self.callback_deadline_exceedances
                .fetch_add(1, Ordering::Relaxed);
        }
        if duration_ns > 100_000_000 {
            self.callback_histogram_overflow
                .fetch_add(1, Ordering::Relaxed);
        }
        self.callback_duration_histogram[((duration_ns / 100_000).min(1_001)) as usize]
            .fetch_add(1, Ordering::Relaxed);
    }

    fn snapshot(&self) -> LiveSnapshot {
        let callback_count = self.callback_count.load(Ordering::Relaxed);
        let callback_min_frames = self.callback_min_frames.load(Ordering::Relaxed);
        LiveSnapshot {
            sample_rate_hz: self.sample_rate_hz,
            audio_errors: self.audio_errors.load(Ordering::Relaxed),
            callback_count,
            callback_min_frames: (callback_min_frames != u64::MAX).then_some(callback_min_frames),
            callback_average_frames: (callback_count > 0).then(|| {
                self.callback_total_frames.load(Ordering::Relaxed) as f64 / callback_count as f64
            }),
            callback_max_frames: (callback_count > 0)
                .then(|| self.callback_max_frames.load(Ordering::Relaxed)),
            callback_p50_us: self.duration_percentile_us(callback_count, 0.50),
            callback_p95_us: self.duration_percentile_us(callback_count, 0.95),
            callback_p99_us: self.duration_percentile_us(callback_count, 0.99),
            callback_max_duration_us: (callback_count > 0)
                .then(|| self.callback_max_duration_ns.load(Ordering::Relaxed) as f64 / 1_000.0),
            callback_min_duration_us: (callback_count > 0)
                .then(|| self.callback_min_duration_ns.load(Ordering::Relaxed) as f64 / 1_000.0),
            callback_deadline_exceedances: self
                .callback_deadline_exceedances
                .load(Ordering::Relaxed),
            callback_histogram_overflow: self.callback_histogram_overflow.load(Ordering::Relaxed),
        }
    }

    fn duration_percentile_us(&self, count: u64, quantile: f64) -> Option<f64> {
        if count == 0 {
            return None;
        }
        let target = (count as f64 * quantile).ceil() as u64;
        let mut accumulated = 0;
        for (bucket, samples) in self.callback_duration_histogram.iter().enumerate() {
            accumulated += samples.load(Ordering::Relaxed);
            if accumulated >= target {
                return (bucket < 1_001).then_some((bucket as f64 + 1.0) * 100.0);
            }
        }
        None
    }
}

#[derive(Clone, Copy, Default)]
struct LiveSnapshot {
    sample_rate_hz: u32,
    audio_errors: u64,
    callback_count: u64,
    callback_min_frames: Option<u64>,
    callback_average_frames: Option<f64>,
    callback_max_frames: Option<u64>,
    callback_p50_us: Option<f64>,
    callback_p95_us: Option<f64>,
    callback_p99_us: Option<f64>,
    callback_max_duration_us: Option<f64>,
    callback_min_duration_us: Option<f64>,
    callback_deadline_exceedances: u64,
    callback_histogram_overflow: u64,
}

pub fn run_audition(
    preset: Preset,
    preset_label: Option<String>,
    instrument: Option<String>,
    octave: i8,
    volume: f32,
    buffer_frames: Option<u32>,
    diagnostics: bool,
) -> Result<(), String> {
    if !(-3..=3).contains(&octave) {
        return Err("audition octave must be in -3..=3".into());
    }
    if let Some(frames) = buffer_frames
        && ![64, 128, 256, 512].contains(&frames)
    {
        return Err("buffer frames must be one of 64, 128, 256 or 512".into());
    }
    preset.validate()?;
    if !(-3..=3).contains(&octave) {
        return Err("octave must be in -3..=3".into());
    }
    if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
        return Err("master volume must be finite and in 0..=1".into());
    }
    if preset_label.is_some() && instrument.as_deref().is_some_and(|name| name != "baseline") {
        return Err("a version-1 preset can only be auditioned with --instrument baseline".into());
    }
    let graph_definitions = reference_instruments(&preset);
    if let Some(requested) = instrument.as_deref()
        && requested != "baseline"
        && !graph_definitions.iter().any(|(name, _)| *name == requested)
    {
        return Err(format!(
            "unknown instrument {requested}; use `instruments list`"
        ));
    }

    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or("no default audio output device")?;
    let device_config = device
        .default_output_config()
        .map_err(|error| error.to_string())?;
    if device_config.sample_format() != cpal::SampleFormat::F32 || device_config.channels() != 2 {
        return Err(format!(
            "default device format {:?}, {} channels is unsupported (need f32 stereo)",
            device_config.sample_format(),
            device_config.channels()
        ));
    }
    let sample_rate = device_config.sample_rate().0;
    let mut stream_config: cpal::StreamConfig = device_config.clone().into();
    if let Some(frames) = buffer_frames {
        stream_config.buffer_size = BufferSize::Fixed(frames);
    }
    let mut names = Vec::new();
    let mut engines = Vec::new();
    let mut selected = 0;
    for (name, graph) in graph_definitions {
        let label = if name == "baseline" {
            preset_label
                .as_ref()
                .map_or_else(|| name.to_string(), |preset| format!("preset:{preset}"))
        } else {
            name.to_string()
        };
        if let Some(requested) = instrument.as_deref() {
            if requested == name {
                selected = names.len();
            }
        } else if preset_label.is_none() && name == "velvet-circuit" {
            selected = names.len();
        }
        let definition = patchwork::graph::InstrumentDefinition {
            id: name.to_string(),
            voice_graph: graph,
            effects_graph: patchwork::graph::stereo_effect_graph(name),
        };
        let engine = definition
            .prepare(sample_rate as f32)?
            .instantiate(sample_rate as f32, volume)?;
        engines.push(engine);
        names.push(label);
    }
    let (mut client, audio) = realtime_channel(engines, selected, volume)?;
    let metrics = Arc::new(LiveMetrics::new(sample_rate));
    let callback_metrics = metrics.clone();
    let error_metrics = metrics.clone();
    let mut realtime = Some(audio);
    let stream = device
        .build_output_stream(
            &stream_config,
            move |output: &mut [f32], _| {
                let started = Instant::now();
                let frames = (output.len() / 2) as u64;
                if let Some(audio) = realtime.as_mut() {
                    audio.process(output);
                } else {
                    output.fill(0.0);
                }
                callback_metrics.record_callback(
                    frames,
                    sample_rate,
                    started.elapsed().as_nanos().min(u64::MAX as u128) as u64,
                );
            },
            move |error| {
                error_metrics.audio_errors.fetch_add(1, Ordering::Relaxed);
                let _ = error;
            },
            None,
        )
        .map_err(|error| error.to_string())?;
    stream.play().map_err(|error| error.to_string())?;

    let mut app = AuditionState::new(names, selected, volume);
    app.octave = octave;
    run_terminal(
        &mut app,
        &mut client,
        sample_rate,
        &metrics,
        buffer_frames,
        diagnostics,
    )
}

struct TerminalGuard {
    stdout: Stdout,
}

impl TerminalGuard {
    fn enter() -> Result<Self, String> {
        enable_raw_mode().map_err(|error| error.to_string())?;
        let mut stdout = io::stdout();
        if let Err(error) = execute!(stdout, EnterAlternateScreen, crossterm::cursor::Hide) {
            let _ = disable_raw_mode();
            return Err(error.to_string());
        }
        let _ = execute!(
            stdout,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::REPORT_EVENT_TYPES)
        );
        Ok(Self { stdout })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(
            self.stdout,
            PopKeyboardEnhancementFlags,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
    }
}

fn run_terminal(
    app: &mut AuditionState,
    client: &mut patchwork::audition::AuditionClient,
    sample_rate: u32,
    metrics: &LiveMetrics,
    requested_buffer: Option<u32>,
    diagnostics: bool,
) -> Result<(), String> {
    let (loop_result, latency) = {
        let _guard = TerminalGuard::enter()?;
        let backend = CrosstermBackend::new(io::stdout());
        let mut terminal = Terminal::new(backend).map_err(|error| error.to_string())?;
        let (loop_result, latency) = event_loop(
            &mut terminal,
            app,
            client,
            sample_rate,
            metrics,
            requested_buffer,
        );
        app.apply(AuditionAction::Panic, client, sample_rate);
        let panic_generation = client.panic_generation();
        let shutdown_deadline = Instant::now() + Duration::from_millis(250);
        while Instant::now() < shutdown_deadline {
            if client.latest_observation().is_some_and(|observation| {
                observation.panic_generation == panic_generation
                    && observation.active_voices == 0
                    && observation.callback_peak <= 0.0001
            }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (loop_result, latency)
    };
    if diagnostics {
        let snapshot = metrics.snapshot();
        eprintln!(
            "\nAudition diagnostics: {} Hz stereo f32; requested buffer={} frames; callbacks={} frames min/avg/max={:?}/{:?}/{:?}, budget(avg)={:?} us; execution min/p50/p95/p99/max={:?}/{:?}/{:?}/{:?}/{:?} us (100 us bins, >100 ms percentile unavailable, overflow={}); deadline exceedances={}; audio errors={}",
            snapshot.sample_rate_hz,
            requested_buffer.map_or_else(|| "default".into(), |frames| frames.to_string()),
            snapshot.callback_count,
            snapshot.callback_min_frames,
            snapshot.callback_average_frames,
            snapshot.callback_max_frames,
            snapshot
                .callback_average_frames
                .map(|frames| frames * 1_000_000.0 / snapshot.sample_rate_hz.max(1) as f64),
            snapshot.callback_min_duration_us,
            snapshot.callback_p50_us,
            snapshot.callback_p95_us,
            snapshot.callback_p99_us,
            snapshot.callback_max_duration_us,
            snapshot.callback_histogram_overflow,
            snapshot.callback_deadline_exceedances,
            snapshot.audio_errors,
        );
        latency.print();
    }
    loop_result
}

#[derive(Default)]
struct InteractiveLatency {
    input_to_publish_ns: LatencyWindow,
    input_to_callback_ns: LatencyWindow,
    dropped: u64,
}

struct LatencyWindow {
    values: [u64; 1024],
    next: usize,
    len: usize,
}

impl Default for LatencyWindow {
    fn default() -> Self {
        Self {
            values: [0; 1024],
            next: 0,
            len: 0,
        }
    }
}

impl LatencyWindow {
    fn push(&mut self, value: u64) {
        self.values[self.next] = value;
        self.next = (self.next + 1) % self.values.len();
        self.len = (self.len + 1).min(self.values.len());
    }

    fn samples(&self) -> &[u64] {
        &self.values[..self.len]
    }
}

impl InteractiveLatency {
    fn collect(&mut self, client: &mut patchwork::audition::AuditionClient) {
        while let Some(timing) = client.pop_timing() {
            if timing.outcome == patchwork::audition::CommandOutcome::Applied {
                self.input_to_publish_ns.push(timing.input_to_publish_ns);
                self.input_to_callback_ns.push(timing.input_to_callback_ns);
            }
        }
        self.dropped = client.timing_drops();
    }

    fn print(&self) {
        eprintln!(
            "Command latency (microseconds): applied={} dropped_samples={} input→publish p50/p95/p99={:?}/{:?}/{:?}; input→callback p50/p95/p99={:?}/{:?}/{:?}",
            self.input_to_callback_ns.len,
            self.dropped,
            percentile_us(self.input_to_publish_ns.samples(), 0.50),
            percentile_us(self.input_to_publish_ns.samples(), 0.95),
            percentile_us(self.input_to_publish_ns.samples(), 0.99),
            percentile_us(self.input_to_callback_ns.samples(), 0.50),
            percentile_us(self.input_to_callback_ns.samples(), 0.95),
            percentile_us(self.input_to_callback_ns.samples(), 0.99)
        );
    }
}

fn percentile_us(values: &[u64], quantile: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut ordered = values.to_vec();
    ordered.sort_unstable();
    let index = ((ordered.len() as f64 * quantile).ceil() as usize)
        .saturating_sub(1)
        .min(ordered.len() - 1);
    Some(ordered[index] as f64 / 1_000.0)
}

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut AuditionState,
    client: &mut patchwork::audition::AuditionClient,
    sample_rate: u32,
    metrics: &LiveMetrics,
    requested_buffer: Option<u32>,
) -> (Result<(), String>, InteractiveLatency) {
    let mut pressed_keys = HashSet::with_capacity(32);
    let mut held_notes: HashMap<KeyCode, PhysicalPress> = HashMap::with_capacity(32);
    let mut note_owners: HashMap<u8, usize> = HashMap::with_capacity(32);
    let mut latency = InteractiveLatency::default();
    let mut hold_supported = false;
    let mut show_help = false;
    let mut quit = false;
    let result = (|| -> Result<(), String> {
        while !quit {
            latency.collect(client);
            if let Some(observation) = client.latest_observation() {
                app.update_observation(observation);
            }
            terminal
                .draw(|frame| {
                    draw(
                        frame,
                        app,
                        client,
                        metrics.snapshot(),
                        ViewState {
                            hold_supported,
                            show_help,
                            requested_buffer,
                            latency: &latency,
                        },
                    )
                })
                .map_err(|error| error.to_string())?;
            for event_index in 0..MAX_INPUT_EVENTS_PER_REFRESH {
                let timeout = if event_index == 0 {
                    UI_TICK
                } else {
                    Duration::ZERO
                };
                if !event::poll(timeout).map_err(|error| error.to_string())? {
                    break;
                }
                let event = event::read().map_err(|error| error.to_string())?;
                match event {
                    Event::Key(key) => {
                        client.mark_input_received();
                        let code = normalize_key_code(key.code);
                        if key.kind == KeyEventKind::Release {
                            hold_supported = true;
                        }
                        if code == KeyCode::Esc {
                            app.apply(AuditionAction::Panic, client, sample_rate);
                            pressed_keys.clear();
                            held_notes.clear();
                            note_owners.clear();
                            client.clear_input_received();
                            continue;
                        }
                        if key.kind == KeyEventKind::Release {
                            if let Some(press) = held_notes.remove(&code)
                                && let Some(note) = release_note_owner(press, &mut note_owners)
                            {
                                app.apply(AuditionAction::NoteUp(note), client, sample_rate);
                            }
                            pressed_keys.remove(&code);
                            client.clear_input_received();
                            continue;
                        }
                        if key.kind == KeyEventKind::Repeat {
                            if app.mode == PerformanceMode::Timed
                                && let Some(note) = key_note(code, app.octave)
                            {
                                app.apply(AuditionAction::NoteDown(note), client, sample_rate);
                            }
                            client.clear_input_received();
                            continue;
                        }
                        if key.kind != KeyEventKind::Press || !pressed_keys.insert(code) {
                            client.clear_input_received();
                            continue;
                        }
                        quit = handle_key(
                            code,
                            key.modifiers,
                            app,
                            client,
                            sample_rate,
                            &mut held_notes,
                            &mut note_owners,
                            &mut show_help,
                            hold_supported,
                        );
                        if code == KeyCode::Char(' ') {
                            pressed_keys.clear();
                            held_notes.clear();
                            note_owners.clear();
                        }
                        client.clear_input_received();
                    }
                    Event::Resize(_, _) => {}
                    _ => {}
                }
            }
        }
        Ok(())
    })();
    (result, latency)
}

#[derive(Clone, Copy)]
struct PhysicalPress {
    note: u8,
    mode: PerformanceMode,
}

fn register_note_owner(note: u8, owners: &mut HashMap<u8, usize>) -> bool {
    if let Some(count) = owners.get_mut(&note) {
        *count += 1;
        false
    } else {
        owners.insert(note, 1);
        true
    }
}

fn release_note_owner(press: PhysicalPress, owners: &mut HashMap<u8, usize>) -> Option<u8> {
    if press.mode != PerformanceMode::Hold {
        return None;
    }
    let count = owners.get_mut(&press.note)?;
    *count = count.saturating_sub(1);
    if *count == 0 {
        owners.remove(&press.note);
        Some(press.note)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_key(
    key: KeyCode,
    modifiers: KeyModifiers,
    app: &mut AuditionState,
    client: &mut patchwork::audition::AuditionClient,
    sample_rate: u32,
    held_notes: &mut HashMap<KeyCode, PhysicalPress>,
    note_owners: &mut HashMap<u8, usize>,
    show_help: &mut bool,
    hold_supported: bool,
) -> bool {
    if key == KeyCode::Char('q') && modifiers.contains(KeyModifiers::CONTROL) {
        return true;
    }
    match key {
        KeyCode::Up => {
            select_instrument(app, client, -1, sample_rate);
            held_notes.clear();
            note_owners.clear();
        }
        KeyCode::Down => {
            select_instrument(app, client, 1, sample_rate);
            held_notes.clear();
            note_owners.clear();
        }
        KeyCode::Left | KeyCode::PageDown => {
            app.apply(AuditionAction::ChangeOctave(-1), client, sample_rate)
        }
        KeyCode::Right | KeyCode::PageUp => {
            app.apply(AuditionAction::ChangeOctave(1), client, sample_rate)
        }
        KeyCode::F(1) => *show_help = !*show_help,
        KeyCode::F(5) | KeyCode::Home => {
            app.apply(AuditionAction::ChangeGate(-50), client, sample_rate)
        }
        KeyCode::F(6) | KeyCode::End => {
            app.apply(AuditionAction::ChangeGate(50), client, sample_rate)
        }
        KeyCode::F(7) => app.apply(AuditionAction::ChangeVolume(-0.05), client, sample_rate),
        KeyCode::F(8) => app.apply(AuditionAction::ChangeVolume(0.05), client, sample_rate),
        KeyCode::Tab => {
            let next = next_mode(app.mode, hold_supported);
            if app.mode != next && !app.notes.is_empty() {
                app.apply(AuditionAction::Panic, client, sample_rate);
            }
            app.apply(AuditionAction::SetMode(next), client, sample_rate);
            held_notes.clear();
            note_owners.clear();
        }
        KeyCode::Char(' ') => {
            app.apply(
                AuditionAction::SetMode(space_mode(app.mode)),
                client,
                sample_rate,
            );
            if !app.notes.is_empty() {
                app.apply(AuditionAction::Panic, client, sample_rate);
            }
            held_notes.clear();
            note_owners.clear();
        }
        KeyCode::Char('-') => app.apply(AuditionAction::ChangeGate(-50), client, sample_rate),
        KeyCode::Char('=') | KeyCode::Char('+') => {
            app.apply(AuditionAction::ChangeGate(50), client, sample_rate)
        }
        _ => {
            if let Some(note) = key_note(key, app.octave) {
                if app.mode == PerformanceMode::Hold && !register_note_owner(note, note_owners) {
                    held_notes.insert(
                        key,
                        PhysicalPress {
                            note,
                            mode: app.mode,
                        },
                    );
                    return false;
                }
                app.apply(AuditionAction::NoteDown(note), client, sample_rate);
                if app.last_error.is_none() {
                    held_notes.insert(
                        key,
                        PhysicalPress {
                            note,
                            mode: app.mode,
                        },
                    );
                    if app.mode == PerformanceMode::Hold {
                        note_owners.insert(note, 1);
                    }
                }
            }
        }
    }
    false
}

fn next_mode(mode: PerformanceMode, hold_supported: bool) -> PerformanceMode {
    match mode {
        PerformanceMode::Timed => PerformanceMode::Latch,
        PerformanceMode::Latch if hold_supported => PerformanceMode::Hold,
        PerformanceMode::Latch | PerformanceMode::Hold => PerformanceMode::Timed,
    }
}

fn space_mode(mode: PerformanceMode) -> PerformanceMode {
    if mode == PerformanceMode::Latch {
        PerformanceMode::Timed
    } else {
        PerformanceMode::Latch
    }
}

fn select_instrument(
    app: &mut AuditionState,
    client: &mut patchwork::audition::AuditionClient,
    direction: isize,
    sample_rate: u32,
) {
    if app.instrument_names.is_empty() {
        return;
    }
    let next = (app.requested_instrument as isize + direction)
        .rem_euclid(app.instrument_names.len() as isize) as usize;
    app.apply(AuditionAction::SelectInstrument(next), client, sample_rate);
}

pub fn key_note(key: KeyCode, octave: i8) -> Option<u8> {
    let semitone = match key {
        KeyCode::Char('z') | KeyCode::Char('Z') => 0,
        KeyCode::Char('s') | KeyCode::Char('S') => 1,
        KeyCode::Char('x') | KeyCode::Char('X') => 2,
        KeyCode::Char('d') | KeyCode::Char('D') => 3,
        KeyCode::Char('c') | KeyCode::Char('C') => 4,
        KeyCode::Char('v') | KeyCode::Char('V') => 5,
        KeyCode::Char('g') | KeyCode::Char('G') => 6,
        KeyCode::Char('b') | KeyCode::Char('B') => 7,
        KeyCode::Char('h') | KeyCode::Char('H') => 8,
        KeyCode::Char('n') | KeyCode::Char('N') => 9,
        KeyCode::Char('j') | KeyCode::Char('J') => 10,
        KeyCode::Char('m') | KeyCode::Char('M') => 11,
        KeyCode::Char(',') => 12,
        KeyCode::Char('q') | KeyCode::Char('Q') => 12,
        KeyCode::Char('2') => 13,
        KeyCode::Char('w') | KeyCode::Char('W') => 14,
        KeyCode::Char('3') => 15,
        KeyCode::Char('e') | KeyCode::Char('E') => 16,
        KeyCode::Char('r') | KeyCode::Char('R') => 17,
        KeyCode::Char('5') => 18,
        KeyCode::Char('t') | KeyCode::Char('T') => 19,
        KeyCode::Char('6') => 20,
        KeyCode::Char('y') | KeyCode::Char('Y') => 21,
        KeyCode::Char('7') => 22,
        KeyCode::Char('u') | KeyCode::Char('U') => 23,
        KeyCode::Char('i') | KeyCode::Char('I') => 24,
        _ => return None,
    };
    let note = 60_i16 + octave as i16 * 12 + semitone;
    (0..=127).contains(&note).then_some(note as u8)
}

struct ViewState<'a> {
    hold_supported: bool,
    show_help: bool,
    requested_buffer: Option<u32>,
    latency: &'a InteractiveLatency,
}

fn draw(
    frame: &mut ratatui::Frame<'_>,
    app: &AuditionState,
    client: &patchwork::audition::AuditionClient,
    metrics: LiveSnapshot,
    view: ViewState<'_>,
) {
    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(5),
            Constraint::Length(5),
            Constraint::Length(5),
            Constraint::Length(6),
        ])
        .split(frame.area());
    let observed_name = app
        .observed
        .and_then(|observation| {
            app.instrument_names
                .get(observation.instrument_index as usize)
        })
        .map_or("starting", String::as_str);
    let requested_name = app
        .instrument_names
        .get(app.requested_instrument)
        .map_or("unknown", String::as_str);
    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            " PATCHWORK AUDITION ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            "  requested: {requested_name}  active: {observed_name}"
        )),
    ]))
    .block(Block::default().borders(Borders::ALL));
    frame.render_widget(header, areas[0]);

    let observation = app.observed;
    let peak = observation.map_or(0.0, |value| value.callback_peak);
    let rms = observation.map_or(0.0, |value| value.callback_rms);
    let meter = Gauge::default()
        .block(Block::default().title("Output meter").borders(Borders::ALL))
        .gauge_style(Style::default().fg(if peak > 0.85 {
            Color::Red
        } else {
            Color::Green
        }))
        .ratio((peak / 0.95).clamp(0.0, 1.0) as f64)
        .label(format!(
            "peak {peak:.3} ({:.1} dBFS)  RMS {rms:.3} ({:.1} dBFS)",
            dbfs(peak),
            dbfs(rms),
        ));
    frame.render_widget(meter, areas[1]);

    let voices = observation.map_or((0, 0), |value| (value.active_voices, value.held_voices));
    let active_notes = app
        .notes
        .iter()
        .map(|&note| note_name(note))
        .collect::<Vec<_>>()
        .join(" ");
    let observed_volume = observation.map_or(app.volume, |value| value.master_gain);
    let status = Paragraph::new(vec![
        Line::from(format!(
            "Mode: {:?}   Notes held: {} [{}]   Voices active/held: {}/{}",
            app.mode,
            app.notes.len(),
            active_notes,
            voices.0,
            voices.1
        )),
        Line::from(format!(
            "Octave: {}   Gate: {} ms   Master requested/active: {:.2}/{:.2}   Cmd drops: {}   Obs drops: {}   Audio errors: {}",
            app.octave,
            app.gate_ms,
            app.volume,
            observed_volume,
            client.failed_publications(),
            client.observation_drops(),
            metrics.audio_errors
        )),
        app.last_error.map_or_else(
            || Line::from(""),
            |error| Line::from(Span::styled(error, Style::default().fg(Color::Yellow))),
        ),
    ])
    .block(Block::default().title("Performance").borders(Borders::ALL));
    frame.render_widget(status, areas[2]);

    let notes = Paragraph::new(vec![
        Line::from(vec![
            Span::styled("Upper row  ", Style::default().fg(Color::Cyan)),
            Span::raw("Q 2 W 3 E R 5 T 6 Y 7 U I  (C to C)"),
        ]),
        Line::from(vec![
            Span::styled("Lower row  ", Style::default().fg(Color::Cyan)),
            Span::raw("Z S X D C V G B H N J M ,  (C to C)"),
        ]),
        Line::from(if view.hold_supported {
            "Hold is available: key releases detected."
        } else {
            "Hold unavailable until key releases are detected."
        }),
    ])
    .block(
        Block::default()
            .title("Keyboard performance")
            .borders(Borders::ALL),
    );
    frame.render_widget(notes, areas[3]);

    let buffer_text = view
        .requested_buffer
        .map_or_else(|| "default".into(), |frames| frames.to_string());
    let controls_lines = if view.show_help {
        vec![
            Line::from("↑/↓ instrument  ←/→ octave  Tab mode  Space timed/latch"),
            Line::from("Esc panic  Ctrl-Q quit  F1 close help  F5/F6 gate  F7/F8 volume"),
            Line::from("PageUp/PageDown octave  Home/End gate  Hold needs key-release support"),
        ]
    } else {
        vec![
            Line::from(
                "↑/↓ instrument ←/→ octave Tab mode Space timed/latch Esc panic Ctrl-Q quit",
            ),
            Line::from(format!(
                "F5/F6 gate F7/F8 volume F1 help | buffer {buffer_text}; {} Hz stereo f32",
                metrics.sample_rate_hz
            )),
            Line::from(format!(
                "Frames min/avg/max {}/{:.0}/{} | exec p99/max {}/{} µs | late {}",
                metrics.callback_min_frames.unwrap_or(0),
                metrics.callback_average_frames.unwrap_or(0.0),
                metrics.callback_max_frames.unwrap_or(0),
                display_metric(metrics.callback_p99_us),
                display_metric(metrics.callback_max_duration_us),
                metrics.callback_deadline_exceedances
            )),
        ]
    };
    let latency_line = format!(
        "Input→CB ms p50/p95/p99 {}/{}/{} n={} drop={}",
        display_metric(
            percentile_us(view.latency.input_to_callback_ns.samples(), 0.50).map(|v| v / 1000.0)
        ),
        display_metric(
            percentile_us(view.latency.input_to_callback_ns.samples(), 0.95).map(|v| v / 1000.0)
        ),
        display_metric(
            percentile_us(view.latency.input_to_callback_ns.samples(), 0.99).map(|v| v / 1000.0)
        ),
        view.latency.input_to_callback_ns.len,
        view.latency.dropped
    );
    let mut controls_lines = controls_lines;
    controls_lines.push(Line::from(latency_line));
    let controls = Paragraph::new(controls_lines).block(Block::default().borders(Borders::ALL));
    frame.render_widget(controls, areas[4]);
}

fn dbfs(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * amplitude.log10()
    }
}

fn display_metric(value: Option<f64>) -> String {
    value.map_or_else(|| "n/a".to_string(), |value| format!("{value:.2}"))
}

fn note_name(note: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[note as usize % 12], note as i16 / 12 - 1)
}

fn normalize_key_code(key: KeyCode) -> KeyCode {
    match key {
        KeyCode::Char(character) if character.is_ascii() => {
            KeyCode::Char(character.to_ascii_lowercase())
        }
        _ => key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_callback_histogram_reports_empty_and_overflow_explicitly() {
        let metrics = LiveMetrics::new(48_000);
        assert_eq!(metrics.snapshot().callback_p50_us, None);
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
            metrics.record_callback(128, 48_000, duration);
        }
        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.callback_p50_us, Some(2_700.0));
        assert_eq!(snapshot.callback_p99_us, None);
        assert_eq!(snapshot.callback_histogram_overflow, 1);
        assert_eq!(snapshot.callback_max_duration_us, Some(100_100.0));
    }

    #[test]
    fn keyboard_rows_are_chromatic_and_follow_octave() {
        let lower: Vec<_> = "zsxdcvgbhnjm,"
            .chars()
            .map(|key| key_note(KeyCode::Char(key), 0).unwrap())
            .collect();
        assert_eq!(lower, (60..=72).collect::<Vec<_>>());
        let upper: Vec<_> = [
            'q', '2', 'w', '3', 'e', 'r', '5', 't', '6', 'y', '7', 'u', 'i',
        ]
        .into_iter()
        .map(|key| key_note(KeyCode::Char(key), 0).unwrap())
        .collect();
        assert_eq!(upper, (72..=84).collect::<Vec<_>>());
        assert_eq!(key_note(KeyCode::Char('z'), 1), Some(72));
        assert_eq!(key_note(KeyCode::Char('z'), 6), None);
        assert_eq!(key_note(KeyCode::Char(','), 0), Some(72));
        assert_eq!(key_note(KeyCode::Char('i'), 0), Some(84));
        assert_eq!(key_note(KeyCode::Char('Z'), 0), Some(60));
    }

    #[test]
    fn key_release_normalization_and_note_names_cover_all_midi_values() {
        assert_eq!(normalize_key_code(KeyCode::Char('Z')), KeyCode::Char('z'));
        assert_eq!(normalize_key_code(KeyCode::Char('2')), KeyCode::Char('2'));
        assert_eq!(note_name(0), "C-1");
        assert_eq!(note_name(12), "C0");
        assert_eq!(note_name(60), "C4");
        assert_eq!(note_name(127), "G9");
        for note in 0..=127 {
            assert!(!note_name(note).is_empty());
        }
    }

    #[test]
    fn tab_only_offers_hold_after_terminal_release_support_is_observed() {
        assert_eq!(
            next_mode(PerformanceMode::Timed, false),
            PerformanceMode::Latch
        );
        assert_eq!(
            next_mode(PerformanceMode::Latch, false),
            PerformanceMode::Timed
        );
        assert_eq!(
            next_mode(PerformanceMode::Latch, true),
            PerformanceMode::Hold
        );
        assert_eq!(
            next_mode(PerformanceMode::Hold, true),
            PerformanceMode::Timed
        );
        assert_eq!(space_mode(PerformanceMode::Timed), PerformanceMode::Latch);
        assert_eq!(space_mode(PerformanceMode::Hold), PerformanceMode::Latch);
        assert_eq!(space_mode(PerformanceMode::Latch), PerformanceMode::Timed);
    }

    #[test]
    fn held_pitch_releases_after_its_last_physical_key_owner() {
        let mut owners = HashMap::new();
        assert!(register_note_owner(60, &mut owners));
        assert!(!register_note_owner(60, &mut owners));
        let press = PhysicalPress {
            note: 60,
            mode: PerformanceMode::Hold,
        };
        assert_eq!(release_note_owner(press, &mut owners), None);
        assert_eq!(owners.get(&60), Some(&1));
        assert_eq!(release_note_owner(press, &mut owners), Some(60));
        assert!(!owners.contains_key(&60));
        assert_eq!(
            release_note_owner(
                PhysicalPress {
                    note: 60,
                    mode: PerformanceMode::Timed,
                },
                &mut owners,
            ),
            None
        );
    }

    #[test]
    fn interactive_latency_window_is_bounded_and_percentiles_handle_empty_input() {
        let mut window = LatencyWindow::default();
        assert_eq!(percentile_us(window.samples(), 0.99), None);
        for value in 1..=1025 {
            window.push(value);
        }
        assert_eq!(window.len, 1024);
        assert_eq!(percentile_us(window.samples(), 0.50), Some(0.513));
    }

    #[test]
    fn live_callback_metrics_use_observed_frames_for_deadlines() {
        let metrics = LiveMetrics::new(48_000);
        metrics.record_callback(64, 48_000, 1_000_000);
        metrics.record_callback(128, 48_000, 3_000_000);
        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.callback_count, 2);
        assert_eq!(snapshot.sample_rate_hz, 48_000);
        assert_eq!(snapshot.callback_min_frames, Some(64));
        assert_eq!(snapshot.callback_average_frames, Some(96.0));
        assert_eq!(snapshot.callback_max_frames, Some(128));
        assert_eq!(snapshot.callback_deadline_exceedances, 1);
        assert_eq!(snapshot.callback_max_duration_us, Some(3_000.0));
    }
}
