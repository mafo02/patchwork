//! Bounded real-time transport and application state for instrument audition.
//!
//! The UI is the sole command producer and observation consumer. The audio
//! callback is the sole command consumer and observation producer. Both rings
//! are fixed-capacity SPSC queues; overflow never waits. Panic uses an atomic
//! generation independent of the command queue.

use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicU64, Ordering},
};
use std::time::Instant;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::{
    Engine,
    graph::{MasterOutput, OutputStatistics},
};

pub const COMMAND_CAPACITY: usize = 256;
pub const OBSERVATION_CAPACITY: usize = 32;
pub const MAX_COMMANDS_PER_CALLBACK: usize = 64;
pub const TIMING_CAPACITY: usize = 1_024;
const MAX_CROSSFADE_FRAMES: usize = 128;
const PANIC_FADE_FRAMES: usize = 64;
const MAX_RENDER_CHUNK_FRAMES: usize = 256;
const OBSERVATION_INTERVAL_SECONDS: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RealtimeCommandKind {
    NoteOn {
        note: u8,
        velocity: f32,
    },
    NoteOff {
        note: u8,
    },
    TriggerNote {
        note: u8,
        velocity: f32,
        gate_frames: u64,
    },
    SetMasterGain {
        gain: f32,
    },
    AllNotesOff,
    ActivateInstrument {
        index: u8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RealtimeCommand {
    pub sequence: u64,
    /// Commands queued before the most recent panic have an older generation.
    pub panic_generation: u64,
    pub input_received_ns: u64,
    pub published_ns: u64,
    pub kind: RealtimeCommandKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandTimingKind {
    NoteOn,
    NoteOff,
    TriggerNote,
    SetMasterGain,
    ActivateInstrument,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandOutcome {
    Applied,
    InvalidatedByPanic,
    Rejected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct CommandTiming {
    pub sequence: u64,
    pub kind: CommandTimingKind,
    pub outcome: CommandOutcome,
    pub input_to_publish_ns: u64,
    pub publish_to_callback_ns: u64,
    pub input_to_callback_ns: u64,
    /// Sample clock at command application; the next rendered frame uses this clock.
    pub first_affected_sample_clock: u64,
    pub callback_frames: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RealtimeObservation {
    pub panic_generation: u64,
    pub sample_clock: u64,
    pub instrument_index: u8,
    pub active_voices: u8,
    pub held_voices: u8,
    pub master_gain: f32,
    pub callback_peak: f32,
    pub callback_rms: f32,
    pub invalid_buffers: u64,
    pub invalid_commands: u64,
    pub render_errors: u64,
    pub statistics: OutputStatistics,
}

pub struct AuditionClient {
    commands: Producer<RealtimeCommand>,
    observations: Consumer<RealtimeObservation>,
    panic_generation: Arc<AtomicU64>,
    observation_drops: Arc<AtomicU64>,
    master_gain_target: Arc<AtomicU32>,
    time_origin: Arc<Instant>,
    timings: Consumer<CommandTiming>,
    timing_drops: Arc<AtomicU64>,
    next_sequence: u64,
    input_received_ns: Option<u64>,
    failed_publications: u64,
}

impl AuditionClient {
    pub fn publish(&mut self, kind: RealtimeCommandKind) -> bool {
        if matches!(kind, RealtimeCommandKind::AllNotesOff) {
            self.panic();
            return true;
        }
        if let RealtimeCommandKind::SetMasterGain { gain } = kind {
            return self.set_master_gain_target(gain);
        }
        let published_ns = self.monotonic_ns();
        let input_received_ns = self.input_received_ns.take().unwrap_or(published_ns);
        let command = RealtimeCommand {
            sequence: self.next_sequence,
            panic_generation: self.panic_generation.load(Ordering::Acquire),
            input_received_ns,
            published_ns,
            kind,
        };
        self.next_sequence = self.next_sequence.wrapping_add(1);
        if self.commands.push(command).is_ok() {
            true
        } else {
            self.failed_publications = self.failed_publications.saturating_add(1);
            if matches!(kind, RealtimeCommandKind::NoteOff { .. }) {
                self.panic();
            }
            false
        }
    }

    /// Requests panic even when the ordinary command queue is full.
    pub fn panic(&mut self) {
        self.panic_generation.fetch_add(1, Ordering::AcqRel);
    }

    pub fn panic_generation(&self) -> u64 {
        self.panic_generation.load(Ordering::Acquire)
    }

    /// Marks terminal event receipt for the next command published by this client.
    pub fn mark_input_received(&mut self) {
        self.input_received_ns = Some(self.monotonic_ns());
    }

    pub fn clear_input_received(&mut self) {
        self.input_received_ns = None;
    }

    pub fn monotonic_ns(&self) -> u64 {
        self.time_origin.elapsed().as_nanos().min(u64::MAX as u128) as u64
    }

    pub fn pop_timing(&mut self) -> Option<CommandTiming> {
        self.timings.pop().ok()
    }

    pub fn timing_drops(&self) -> u64 {
        self.timing_drops.load(Ordering::Relaxed)
    }

    /// A lost release can leave a voice sounding, so recover through panic.
    pub fn note_off(&mut self, note: u8) -> bool {
        self.publish(RealtimeCommandKind::NoteOff { note })
    }

    pub fn failed_publications(&self) -> u64 {
        self.failed_publications
    }

    pub fn observation_drops(&self) -> u64 {
        self.observation_drops.load(Ordering::Relaxed)
    }

    /// Coalesces rapid volume changes into one latest value for the next callback.
    pub fn set_master_gain_target(&mut self, gain: f32) -> bool {
        if !gain.is_finite() || !(0.0..=1.0).contains(&gain) {
            return false;
        }
        self.master_gain_target
            .store(gain.to_bits(), Ordering::Release);
        true
    }

    pub fn latest_observation(&mut self) -> Option<RealtimeObservation> {
        let mut latest = None;
        loop {
            match self.observations.pop() {
                Ok(observation) => latest = Some(observation),
                Err(_) => return latest,
            }
        }
    }
}

pub struct RealtimeAudio {
    engines: Vec<Engine>,
    commands: Consumer<RealtimeCommand>,
    observations: Producer<RealtimeObservation>,
    panic_generation: Arc<AtomicU64>,
    observation_drops: Arc<AtomicU64>,
    master_gain_target: Arc<AtomicU32>,
    time_origin: Arc<Instant>,
    timings: Producer<CommandTiming>,
    timing_drops: Arc<AtomicU64>,
    observed_panic_generation: u64,
    active_instrument: usize,
    master_gain: f32,
    master_output: MasterOutput,
    crossfade_from: Option<usize>,
    crossfade_remaining: usize,
    crossfade_total: usize,
    pending_activation: Option<usize>,
    panic_fade_remaining: usize,
    panic_fade_total: usize,
    frames_until_observation: u64,
    observation_interval_frames: u64,
    failed_commands: u64,
    invalid_buffers: u64,
    invalid_commands: u64,
    render_errors: u64,
    callback_peak: f32,
    callback_rms: f32,
}

fn transition_frames(sample_rate: f32, reference_frames: usize) -> usize {
    ((reference_frames as f64 * sample_rate as f64 / 48_000.0).round() as usize).max(1)
}

fn panic_fade_gain(remaining_frames_including_current: usize, total_frames: usize) -> f32 {
    remaining_frames_including_current.saturating_sub(1) as f32 / total_frames.max(1) as f32
}

pub fn realtime_channel(
    engines: Vec<Engine>,
    initial_instrument: usize,
    initial_master_gain: f32,
) -> Result<(AuditionClient, RealtimeAudio), String> {
    if engines.is_empty()
        || engines.len() > u8::MAX as usize + 1
        || initial_instrument >= engines.len()
        || !initial_master_gain.is_finite()
        || !(0.0..=1.0).contains(&initial_master_gain)
    {
        return Err("invalid audition engine bank".into());
    }
    for engine in &engines {
        if (engine.master_gain_target() - initial_master_gain).abs() > f32::EPSILON {
            return Err("all audition engines must use the initial master volume".into());
        }
    }
    let sample_rate = engines[initial_instrument].sample_rate();
    if engines
        .iter()
        .any(|engine| engine.sample_rate() != sample_rate)
    {
        return Err("all audition engines must use the same sample rate".into());
    }
    let observation_interval_frames =
        (engines[initial_instrument].sample_rate() * OBSERVATION_INTERVAL_SECONDS).ceil() as u64;
    let master_output = MasterOutput::new(sample_rate, initial_master_gain)?;
    let (command_tx, command_rx) = RingBuffer::new(COMMAND_CAPACITY);
    let (observation_tx, observation_rx) = RingBuffer::new(OBSERVATION_CAPACITY);
    let (timing_tx, timing_rx) = RingBuffer::new(TIMING_CAPACITY);
    let panic_generation = Arc::new(AtomicU64::new(0));
    let observation_drops = Arc::new(AtomicU64::new(0));
    let master_gain_target = Arc::new(AtomicU32::new(initial_master_gain.to_bits()));
    let time_origin = Arc::new(Instant::now());
    let timing_drops = Arc::new(AtomicU64::new(0));
    let client = AuditionClient {
        commands: command_tx,
        observations: observation_rx,
        panic_generation: panic_generation.clone(),
        observation_drops: observation_drops.clone(),
        master_gain_target: master_gain_target.clone(),
        time_origin: time_origin.clone(),
        timings: timing_rx,
        timing_drops: timing_drops.clone(),
        next_sequence: 0,
        input_received_ns: None,
        failed_publications: 0,
    };
    let audio = RealtimeAudio {
        engines,
        commands: command_rx,
        observations: observation_tx,
        panic_generation,
        observation_drops,
        master_gain_target,
        time_origin,
        timings: timing_tx,
        timing_drops,
        observed_panic_generation: 0,
        active_instrument: initial_instrument,
        master_gain: initial_master_gain,
        master_output,
        crossfade_from: None,
        crossfade_remaining: 0,
        crossfade_total: transition_frames(sample_rate, MAX_CROSSFADE_FRAMES),
        pending_activation: None,
        panic_fade_remaining: 0,
        panic_fade_total: transition_frames(sample_rate, PANIC_FADE_FRAMES),
        frames_until_observation: observation_interval_frames,
        observation_interval_frames,
        failed_commands: 0,
        invalid_buffers: 0,
        invalid_commands: 0,
        render_errors: 0,
        callback_peak: 0.0,
        callback_rms: 0.0,
    };
    Ok((client, audio))
}

impl RealtimeAudio {
    /// Executes one device callback. Queue work is capped, and rendering uses
    /// the prebuilt engine bank plus fixed-size stack scratch storage.
    pub fn process(&mut self, output: &mut [f32]) {
        if !output.len().is_multiple_of(2) {
            output.fill(0.0);
            self.invalid_buffers = self.invalid_buffers.saturating_add(1);
            return;
        }
        let callback_started_ns = self.monotonic_ns();
        self.observe_panic_request();
        let callback_frames = output.len() as u32 / 2;
        self.consume_commands(callback_started_ns, callback_frames);
        let mut written_frames = 0;
        let total_frames = output.len() / 2;
        while written_frames < total_frames {
            let transition_remaining = self
                .crossfade_from
                .map_or(self.panic_fade_remaining, |_| self.crossfade_remaining);
            let transition_remaining = if self.panic_fade_remaining > 0 {
                transition_remaining.min(self.panic_fade_remaining)
            } else {
                transition_remaining
            };
            let count = (total_frames - written_frames)
                .min(MAX_RENDER_CHUNK_FRAMES)
                .min(if transition_remaining > 0 {
                    transition_remaining
                } else {
                    usize::MAX
                });
            let sample_start = written_frames * 2;
            let sample_end = (written_frames + count) * 2;
            if let Some(old_index) = self.crossfade_from {
                let mut old = [0.0_f32; MAX_RENDER_CHUNK_FRAMES * 2];
                if self.engines[old_index]
                    .render_pre_master(&mut old[..count * 2])
                    .is_err()
                    || self.engines[self.active_instrument]
                        .render_pre_master(&mut output[sample_start..sample_end])
                        .is_err()
                {
                    output[sample_start..sample_end].fill(0.0);
                    self.failed_commands = self.failed_commands.saturating_add(1);
                    self.render_errors = self.render_errors.saturating_add(1);
                    for engine in &mut self.engines {
                        engine.panic_immediate();
                    }
                    self.crossfade_from = None;
                    self.crossfade_remaining = 0;
                    self.pending_activation = None;
                    written_frames += count;
                    continue;
                }
                for frame in 0..count {
                    let elapsed = self.crossfade_total - self.crossfade_remaining;
                    let mix = ((elapsed + frame + 1) as f32 / self.crossfade_total as f32).min(1.0);
                    for channel in 0..2 {
                        let offset = frame * 2 + channel;
                        output[sample_start + offset] =
                            old[offset] * (1.0 - mix) + output[sample_start + offset] * mix;
                    }
                }
                self.crossfade_remaining -= count;
                if self.crossfade_remaining == 0 {
                    self.engines[old_index].panic_immediate();
                    self.crossfade_from = None;
                    self.start_pending_activation();
                }
            } else if self.engines[self.active_instrument]
                .render_pre_master(&mut output[sample_start..sample_end])
                .is_err()
            {
                output[sample_start..sample_end].fill(0.0);
                self.failed_commands = self.failed_commands.saturating_add(1);
                self.render_errors = self.render_errors.saturating_add(1);
                self.engines[self.active_instrument].panic_immediate();
            }

            if self.panic_fade_remaining > 0 {
                let count_to_silence = count.min(self.panic_fade_remaining);
                for frame in 0..count_to_silence {
                    let gain =
                        panic_fade_gain(self.panic_fade_remaining - frame, self.panic_fade_total);
                    let offset = sample_start + frame * 2;
                    output[offset] *= gain;
                    output[offset + 1] *= gain;
                }
                self.panic_fade_remaining -= count_to_silence;
                if self.panic_fade_remaining == 0 {
                    for engine in &mut self.engines {
                        engine.panic_immediate();
                    }
                    self.crossfade_from = None;
                    self.crossfade_remaining = 0;
                    self.start_pending_activation();
                }
            }
            written_frames += count;
        }
        // One master stage follows instrument rendering and the stereo crossfade.
        let target = f32::from_bits(self.master_gain_target.load(Ordering::Acquire));
        if target.is_finite() && (0.0..=1.0).contains(&target) {
            self.master_gain = target;
            let _ = self.master_output.set_gain(target);
        }
        self.master_output.process(output);
        let mut square_sum = 0.0_f64;
        self.callback_peak = 0.0;
        for sample in output.iter().copied().filter(|sample| sample.is_finite()) {
            self.callback_peak = self.callback_peak.max(sample.abs());
            square_sum += (sample as f64) * (sample as f64);
        }
        self.callback_rms = (square_sum / output.len().max(1) as f64).sqrt() as f32;
        self.publish_observation(output.len() as u64 / 2);
    }

    pub fn active_instrument(&self) -> usize {
        self.active_instrument
    }

    pub fn active_voices(&self) -> usize {
        self.engines[self.active_instrument].active_voices()
    }

    pub fn held_voices(&self) -> usize {
        self.engines[self.active_instrument].held_voices()
    }

    pub fn output_statistics(&self) -> OutputStatistics {
        self.master_output
            .statistics(self.engines[self.active_instrument].output_statistics())
    }

    fn monotonic_ns(&self) -> u64 {
        self.time_origin.elapsed().as_nanos().min(u64::MAX as u128) as u64
    }

    pub fn failed_commands(&self) -> u64 {
        self.failed_commands
    }

    pub fn timing_drops(&self) -> u64 {
        self.timing_drops.load(Ordering::Relaxed)
    }

    fn observe_panic_request(&mut self) {
        let requested = self.panic_generation.load(Ordering::Acquire);
        if requested == self.observed_panic_generation {
            return;
        }
        self.observed_panic_generation = requested;
        if let Some(old) = self.crossfade_from {
            self.engines[old].panic();
        }
        self.engines[self.active_instrument].panic();
        self.pending_activation = None;
        self.panic_fade_remaining = self.panic_fade_total;
    }

    fn consume_commands(&mut self, callback_started_ns: u64, callback_frames: u32) {
        for _ in 0..MAX_COMMANDS_PER_CALLBACK {
            let command = match self.commands.pop() {
                Ok(command) => command,
                Err(_) => break,
            };
            let current_generation = self.panic_generation.load(Ordering::Acquire);
            if command.panic_generation != current_generation {
                if self.observed_panic_generation != current_generation {
                    self.observe_panic_request();
                }
                self.record_timing(
                    command,
                    callback_started_ns,
                    callback_frames,
                    CommandOutcome::InvalidatedByPanic,
                );
                continue;
            }
            let outcome = match command.kind {
                RealtimeCommandKind::NoteOn { note, velocity } => {
                    if !valid_trigger(&self.engines[self.active_instrument], note, velocity, None)
                        || self.engines[self.active_instrument]
                            .note_on_velocity(note, velocity, None)
                            .is_err()
                    {
                        self.failed_commands = self.failed_commands.saturating_add(1);
                        self.invalid_commands = self.invalid_commands.saturating_add(1);
                        CommandOutcome::Rejected
                    } else {
                        CommandOutcome::Applied
                    }
                }
                RealtimeCommandKind::NoteOff { note } => {
                    if note > 127 {
                        self.failed_commands = self.failed_commands.saturating_add(1);
                        self.invalid_commands = self.invalid_commands.saturating_add(1);
                        CommandOutcome::Rejected
                    } else {
                        self.engines[self.active_instrument].note_off(note);
                        CommandOutcome::Applied
                    }
                }
                RealtimeCommandKind::TriggerNote {
                    note,
                    velocity,
                    gate_frames,
                } => {
                    if !valid_trigger(
                        &self.engines[self.active_instrument],
                        note,
                        velocity,
                        Some(gate_frames),
                    ) || self.engines[self.active_instrument]
                        .note_on_velocity(note, velocity, Some(gate_frames))
                        .is_err()
                    {
                        self.failed_commands = self.failed_commands.saturating_add(1);
                        self.invalid_commands = self.invalid_commands.saturating_add(1);
                        CommandOutcome::Rejected
                    } else {
                        CommandOutcome::Applied
                    }
                }
                RealtimeCommandKind::SetMasterGain { gain } => {
                    if gain.is_finite() && (0.0..=1.0).contains(&gain) {
                        CommandOutcome::Applied
                    } else {
                        self.failed_commands = self.failed_commands.saturating_add(1);
                        self.invalid_commands = self.invalid_commands.saturating_add(1);
                        CommandOutcome::Rejected
                    }
                }
                RealtimeCommandKind::AllNotesOff => {
                    self.panic_generation.fetch_add(1, Ordering::AcqRel);
                    self.observe_panic_request();
                    CommandOutcome::Applied
                }
                RealtimeCommandKind::ActivateInstrument { index } => {
                    let new_index = index as usize;
                    if new_index >= self.engines.len() {
                        self.failed_commands = self.failed_commands.saturating_add(1);
                        self.invalid_commands = self.invalid_commands.saturating_add(1);
                        CommandOutcome::Rejected
                    } else if self.panic_fade_remaining > 0 || self.crossfade_from.is_some() {
                        self.pending_activation = Some(new_index);
                        CommandOutcome::Applied
                    } else if new_index != self.active_instrument {
                        self.begin_activation(new_index);
                        CommandOutcome::Applied
                    } else {
                        CommandOutcome::Applied
                    }
                }
            };
            self.record_timing(command, callback_started_ns, callback_frames, outcome);
        }
    }

    fn begin_activation(&mut self, new_index: usize) {
        if new_index == self.active_instrument {
            return;
        }
        let old_index = self.active_instrument;
        self.engines[old_index].panic();
        self.engines[new_index].panic_immediate();
        self.active_instrument = new_index;
        self.crossfade_from = Some(old_index);
        self.crossfade_total =
            transition_frames(self.engines[new_index].sample_rate(), MAX_CROSSFADE_FRAMES);
        self.crossfade_remaining = self.crossfade_total;
    }

    fn start_pending_activation(&mut self) {
        if self.panic_fade_remaining == 0
            && self.crossfade_from.is_none()
            && let Some(index) = self.pending_activation.take()
        {
            self.begin_activation(index);
        }
    }

    fn record_timing(
        &mut self,
        command: RealtimeCommand,
        callback_started_ns: u64,
        callback_frames: u32,
        outcome: CommandOutcome,
    ) {
        let kind = match command.kind {
            RealtimeCommandKind::NoteOn { .. } => CommandTimingKind::NoteOn,
            RealtimeCommandKind::NoteOff { .. } => CommandTimingKind::NoteOff,
            RealtimeCommandKind::TriggerNote { .. } => CommandTimingKind::TriggerNote,
            RealtimeCommandKind::SetMasterGain { .. } => CommandTimingKind::SetMasterGain,
            RealtimeCommandKind::ActivateInstrument { .. } => CommandTimingKind::ActivateInstrument,
            RealtimeCommandKind::AllNotesOff => return,
        };
        let timing = CommandTiming {
            sequence: command.sequence,
            kind,
            outcome,
            input_to_publish_ns: command
                .published_ns
                .saturating_sub(command.input_received_ns),
            publish_to_callback_ns: callback_started_ns.saturating_sub(command.published_ns),
            input_to_callback_ns: callback_started_ns.saturating_sub(command.input_received_ns),
            first_affected_sample_clock: self.engines[self.active_instrument].sample_clock(),
            callback_frames,
        };
        if self.timings.push(timing).is_err() {
            self.timing_drops.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn publish_observation(&mut self, rendered_frames: u64) {
        self.frames_until_observation = self
            .frames_until_observation
            .saturating_sub(rendered_frames);
        if self.frames_until_observation > 0 {
            return;
        }
        self.frames_until_observation = self.observation_interval_frames;
        let engine = &self.engines[self.active_instrument];
        let observation = RealtimeObservation {
            panic_generation: self.observed_panic_generation,
            sample_clock: engine.sample_clock(),
            instrument_index: self.active_instrument as u8,
            active_voices: engine.active_voices().min(u8::MAX as usize) as u8,
            held_voices: engine.held_voices().min(u8::MAX as usize) as u8,
            master_gain: self.master_output.gain(),
            callback_peak: self.callback_peak,
            callback_rms: self.callback_rms,
            invalid_buffers: self.invalid_buffers,
            invalid_commands: self.invalid_commands,
            render_errors: self.render_errors,
            statistics: self.output_statistics(),
        };
        if self.observations.push(observation).is_err() {
            self.observation_drops.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn valid_trigger(engine: &Engine, note: u8, velocity: f32, gate: Option<u64>) -> bool {
    note <= 127
        && velocity.is_finite()
        && (0.0..=1.0).contains(&velocity)
        && gate
            .is_none_or(|frames| frames > 0 && engine.sample_clock().checked_add(frames).is_some())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PerformanceMode {
    #[default]
    Timed,
    Latch,
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AuditionAction {
    NoteDown(u8),
    NoteUp(u8),
    Panic,
    SelectInstrument(usize),
    ChangeOctave(i8),
    ChangeGate(i32),
    ChangeVolume(f32),
    SetMode(PerformanceMode),
}

pub struct AuditionState {
    pub instrument_names: Vec<String>,
    pub requested_instrument: usize,
    pub observed: Option<RealtimeObservation>,
    pub octave: i8,
    pub gate_ms: u16,
    pub volume: f32,
    pub mode: PerformanceMode,
    pub notes: Vec<u8>,
    pub last_error: Option<&'static str>,
}

impl AuditionState {
    pub fn new(instrument_names: Vec<String>, selected: usize, volume: f32) -> Self {
        Self {
            instrument_names,
            requested_instrument: selected,
            observed: None,
            octave: 0,
            gate_ms: 500,
            volume,
            mode: PerformanceMode::Timed,
            notes: Vec::with_capacity(32),
            last_error: None,
        }
    }

    pub fn update_observation(&mut self, observation: RealtimeObservation) {
        self.observed = Some(observation);
    }

    pub fn apply(&mut self, action: AuditionAction, client: &mut AuditionClient, sample_rate: u32) {
        self.last_error = None;
        match action {
            AuditionAction::NoteDown(note) => self.note_down(note, client, sample_rate),
            AuditionAction::NoteUp(note) => self.note_up(note, client),
            AuditionAction::Panic => self.panic(client),
            AuditionAction::SelectInstrument(index) => {
                if index >= self.instrument_names.len() || index > u8::MAX as usize {
                    self.last_error = Some("instrument index is unavailable");
                } else if client
                    .publish(RealtimeCommandKind::ActivateInstrument { index: index as u8 })
                {
                    self.requested_instrument = index;
                    self.notes.clear();
                } else {
                    self.last_error = Some("command queue full; panic requested");
                    client.panic();
                    self.notes.clear();
                }
            }
            AuditionAction::ChangeOctave(delta) => {
                self.octave = self.octave.saturating_add(delta).clamp(-3, 3);
            }
            AuditionAction::ChangeGate(delta) => {
                self.gate_ms = (self.gate_ms as i32 + delta).clamp(50, 2_000) as u16;
            }
            AuditionAction::ChangeVolume(delta) => {
                let volume = (self.volume + delta).clamp(0.0, 1.0);
                if client.set_master_gain_target(volume) {
                    self.volume = volume;
                } else {
                    self.last_error = Some("invalid master volume");
                }
            }
            AuditionAction::SetMode(mode) => self.mode = mode,
        }
    }

    pub fn panic(&mut self, client: &mut AuditionClient) {
        client.panic();
        self.notes.clear();
    }

    fn note_down(&mut self, note: u8, client: &mut AuditionClient, sample_rate: u32) {
        match self.mode {
            PerformanceMode::Timed => {
                let gate_frames = (self.gate_ms as u64 * sample_rate as u64) / 1_000;
                if !client.publish(RealtimeCommandKind::TriggerNote {
                    note,
                    velocity: 0.85,
                    gate_frames,
                }) {
                    self.last_error = Some("command queue full; note was not triggered");
                }
            }
            PerformanceMode::Latch if self.notes.contains(&note) => self.note_up(note, client),
            PerformanceMode::Latch | PerformanceMode::Hold => {
                if client.publish(RealtimeCommandKind::NoteOn {
                    note,
                    velocity: 0.85,
                }) {
                    if !self.notes.contains(&note) {
                        self.notes.push(note);
                    }
                } else {
                    self.last_error = Some("command queue full; note was not accepted");
                }
            }
        }
    }

    fn note_up(&mut self, note: u8, client: &mut AuditionClient) {
        if self.notes.contains(&note) {
            if client.note_off(note) {
                self.notes.retain(|active| *active != note);
            } else {
                self.last_error = Some("note release lost; panic requested");
                self.notes.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Preset,
        graph::{InstrumentDefinition, baseline_graph, reference_instruments, stereo_effect_graph},
    };

    fn test_channel(capacity: usize) -> (AuditionClient, RealtimeAudio) {
        let preset = Preset::default();
        let engines: Vec<_> = reference_instruments(&preset)
            .into_iter()
            .take(2)
            .map(|(_, def)| Engine::from_graph(48_000.0, def.compile().unwrap(), 0.7).unwrap())
            .collect();
        if capacity == COMMAND_CAPACITY {
            realtime_channel(engines, 0, 0.7).unwrap()
        } else {
            let (command_tx, command_rx) = RingBuffer::new(capacity);
            let (observation_tx, observation_rx) = RingBuffer::new(OBSERVATION_CAPACITY);
            let (timing_tx, timing_rx) = RingBuffer::new(TIMING_CAPACITY);
            let panic_generation = Arc::new(AtomicU64::new(0));
            let observation_drops = Arc::new(AtomicU64::new(0));
            let master_gain_target = Arc::new(AtomicU32::new(0.7_f32.to_bits()));
            let time_origin = Arc::new(Instant::now());
            let timing_drops = Arc::new(AtomicU64::new(0));
            (
                AuditionClient {
                    commands: command_tx,
                    observations: observation_rx,
                    panic_generation: panic_generation.clone(),
                    observation_drops: observation_drops.clone(),
                    master_gain_target: master_gain_target.clone(),
                    time_origin: time_origin.clone(),
                    timings: timing_rx,
                    timing_drops: timing_drops.clone(),
                    next_sequence: 0,
                    input_received_ns: None,
                    failed_publications: 0,
                },
                RealtimeAudio {
                    engines,
                    commands: command_rx,
                    observations: observation_tx,
                    panic_generation,
                    observation_drops,
                    master_gain_target,
                    time_origin,
                    timings: timing_tx,
                    timing_drops,
                    observed_panic_generation: 0,
                    active_instrument: 0,
                    master_gain: 0.7,
                    master_output: MasterOutput::new(48_000.0, 0.7).unwrap(),
                    crossfade_from: None,
                    crossfade_remaining: 0,
                    crossfade_total: transition_frames(48_000.0, MAX_CROSSFADE_FRAMES),
                    pending_activation: None,
                    panic_fade_remaining: 0,
                    panic_fade_total: transition_frames(48_000.0, PANIC_FADE_FRAMES),
                    frames_until_observation: 2_400,
                    observation_interval_frames: 2_400,
                    failed_commands: 0,
                    invalid_buffers: 0,
                    invalid_commands: 0,
                    render_errors: 0,
                    callback_peak: 0.0,
                    callback_rms: 0.0,
                },
            )
        }
    }

    fn reverb_lifecycle_channel() -> (AuditionClient, RealtimeAudio) {
        let preset = Preset::default();
        let voice = baseline_graph(&preset);
        let chamber = InstrumentDefinition {
            id: "lifecycle-chamber".into(),
            voice_graph: voice.clone(),
            effects_graph: stereo_effect_graph("glass-tide-cathedral"),
        }
        .prepare(48_000.0)
        .unwrap()
        .instantiate(48_000.0, 0.7)
        .unwrap();
        let dry = InstrumentDefinition {
            id: "lifecycle-dry".into(),
            voice_graph: voice,
            effects_graph: None,
        }
        .prepare(48_000.0)
        .unwrap()
        .instantiate(48_000.0, 0.7)
        .unwrap();
        realtime_channel(vec![chamber, dry], 0, 0.7).unwrap()
    }

    fn render_until_chamber_tail(client: &mut AuditionClient, audio: &mut RealtimeAudio) {
        assert!(client.publish(RealtimeCommandKind::TriggerNote {
            note: 60,
            velocity: 0.9,
            gate_frames: 4_800,
        }));
        let mut block = [0.0_f32; 256];
        for _ in 0..300 {
            audio.process(&mut block);
        }
        assert_eq!(audio.active_voices(), 0, "voice release must finish first");
        let mut audible_tail = false;
        for _ in 0..16 {
            audio.process(&mut block);
            audible_tail |= block.iter().any(|sample| sample.abs() > 1e-6);
        }
        assert!(
            audible_tail,
            "instrument-level reverb must outlive its voices"
        );
    }

    #[test]
    fn commands_trigger_gates_volume_and_instrument_activation() {
        let (mut client, mut audio) = test_channel(COMMAND_CAPACITY);
        assert!(client.publish(RealtimeCommandKind::TriggerNote {
            note: 60,
            velocity: 0.8,
            gate_frames: 480,
        }));
        let mut output = [0.0; 1024];
        audio.process(&mut output);
        assert!(audio.engines[0].sample_clock() >= 480);
        assert!(audio.engines[0].held_voices() == 0);
        assert!(client.publish(RealtimeCommandKind::SetMasterGain { gain: 0.4 }));
        assert!(client.publish(RealtimeCommandKind::ActivateInstrument { index: 1 }));
        audio.process(&mut output);
        assert_eq!(audio.active_instrument(), 1);
        assert_eq!(audio.master_gain, 0.4);
    }

    #[test]
    fn newest_master_gain_target_survives_queue_pressure_switching_and_panic() {
        let (mut client, mut audio) = test_channel(COMMAND_CAPACITY);
        assert!(client.publish(RealtimeCommandKind::SetMasterGain { gain: 0.2 }));
        for _ in 0..COMMAND_CAPACITY {
            assert!(client.publish(RealtimeCommandKind::NoteOn {
                note: 60,
                velocity: 0.5,
            }));
        }
        assert!(client.publish(RealtimeCommandKind::SetMasterGain { gain: 0.83 }));
        let mut block = [0.0_f32; 2_048];
        for _ in 0..4 {
            audio.process(&mut block);
        }
        assert_eq!(audio.master_gain, 0.83);

        assert!(client.publish(RealtimeCommandKind::ActivateInstrument { index: 1 }));
        audio.process(&mut block);
        assert_eq!(audio.master_gain, 0.83);
        client.panic();
        audio.process(&mut block);
        assert_eq!(audio.master_gain, 0.83);
    }

    #[test]
    fn repeated_activation_coalesces_to_latest_after_bounded_crossfades() {
        let preset = Preset::default();
        let engines = reference_instruments(&preset)
            .into_iter()
            .take(3)
            .map(|(_, graph)| Engine::from_graph(48_000.0, graph.compile().unwrap(), 0.7).unwrap())
            .collect();
        let (mut client, mut audio) = realtime_channel(engines, 0, 0.7).unwrap();
        let mut block = [0.0_f32; 256];
        assert!(client.publish(RealtimeCommandKind::ActivateInstrument { index: 1 }));
        assert!(client.publish(RealtimeCommandKind::ActivateInstrument { index: 2 }));
        audio.process(&mut block);
        assert_eq!(audio.active_instrument(), 2);
        assert!(audio.crossfade_from.is_some());
        audio.process(&mut block);
        assert!(audio.crossfade_from.is_none());
        assert_eq!(audio.active_instrument(), 2);
    }

    #[test]
    fn panic_during_crossfade_fades_combined_signal_then_honours_new_activation() {
        let (mut client, mut audio) = test_channel(COMMAND_CAPACITY);
        let mut short = [0.0_f32; 128];
        assert!(client.publish(RealtimeCommandKind::ActivateInstrument { index: 1 }));
        audio.process(&mut short); // half of the 128-frame crossfade
        assert!(audio.crossfade_from.is_some());
        client.panic();
        assert!(client.publish(RealtimeCommandKind::ActivateInstrument { index: 0 }));
        let mut block = [0.0_f32; 256];
        audio.process(&mut block);
        assert_eq!(audio.active_instrument(), 0);
        assert!(audio.crossfade_from.is_some());
        audio.process(&mut block);
        assert!(audio.crossfade_from.is_none());
    }

    #[test]
    fn panic_fade_is_partition_independent_and_completes_at_reference_duration() {
        fn render(parts: &[usize]) -> Vec<f32> {
            let (mut client, mut audio) = test_channel(COMMAND_CAPACITY);
            assert!(client.publish(RealtimeCommandKind::NoteOn {
                note: 60,
                velocity: 0.9
            }));
            audio.process(&mut [0.0_f32; 256]);
            client.panic();
            let mut output = Vec::new();
            let mut block = [0.0_f32; 1024];
            let mut left = 96;
            let mut ix = 0;
            while left > 0 {
                let frames = parts[ix % parts.len()].min(left);
                audio.process(&mut block[..frames * 2]);
                output.extend_from_slice(&block[..frames * 2]);
                left -= frames;
                ix += 1;
            }
            output
        }
        let one = render(&[96]);
        let irregular = render(&[1, 7, 16, 31, 32, 9]);
        assert_eq!(one, irregular);
        assert!(one[128..].iter().all(|sample| *sample == 0.0));
        assert_eq!(transition_frames(48_000.0, PANIC_FADE_FRAMES), 64);
        assert_eq!(transition_frames(96_000.0, PANIC_FADE_FRAMES), 128);
        for total in [1, 7, 16, 31, 32, 63, 64, 65, 128, 256, 512] {
            let gains = (1..=total)
                .rev()
                .map(|remaining| panic_fade_gain(remaining, total))
                .collect::<Vec<_>>();
            assert_eq!(
                gains.first().copied(),
                Some((total - 1) as f32 / total as f32)
            );
            assert_eq!(gains.last().copied(), Some(0.0));
            assert!(gains.windows(2).all(|pair| pair[1] <= pair[0]));
        }
    }

    #[test]
    fn engine_level_reverb_tail_survives_idle_then_panic_and_switch_clear_it() {
        let (mut client, mut audio) = reverb_lifecycle_channel();
        let mut block = [0.0_f32; 256];

        render_until_chamber_tail(&mut client, &mut audio);
        client.panic();
        audio.process(&mut block);
        block.fill(1.0);
        audio.process(&mut block);
        assert!(
            block.iter().all(|sample| *sample == 0.0),
            "panic must clear reverb history after its bounded fade"
        );

        render_until_chamber_tail(&mut client, &mut audio);
        assert!(client.publish(RealtimeCommandKind::ActivateInstrument { index: 1 }));
        audio.process(&mut block);
        assert_eq!(audio.active_instrument(), 1);
        assert!(client.publish(RealtimeCommandKind::ActivateInstrument { index: 0 }));
        audio.process(&mut block);
        assert_eq!(audio.active_instrument(), 0);
        for _ in 0..4 {
            audio.process(&mut block);
            assert!(
                block.iter().all(|sample| *sample == 0.0),
                "switching away and back must not resurrect the old reverb tail"
            );
        }
    }

    #[test]
    fn command_timing_records_callback_boundary_and_sample_clock() {
        let (mut client, mut audio) = test_channel(COMMAND_CAPACITY);
        client.mark_input_received();
        assert!(client.publish(RealtimeCommandKind::NoteOn {
            note: 60,
            velocity: 0.8,
        }));
        let mut output = [0.0; 256];
        audio.process(&mut output);
        let timing = client.pop_timing().unwrap();
        assert_eq!(timing.sequence, 0);
        assert_eq!(timing.kind, CommandTimingKind::NoteOn);
        assert_eq!(timing.outcome, CommandOutcome::Applied);
        assert_eq!(timing.callback_frames, 128);
        assert_eq!(timing.first_affected_sample_clock, 0);
        assert!(timing.input_to_callback_ns >= timing.publish_to_callback_ns);
        assert!(timing.input_to_callback_ns >= timing.input_to_publish_ns);
    }

    #[test]
    fn full_command_queue_does_not_block_and_panic_invalidates_queued_notes() {
        let (mut client, mut audio) = test_channel(COMMAND_CAPACITY);
        for note in 0..COMMAND_CAPACITY {
            assert!(client.publish(RealtimeCommandKind::NoteOn {
                note: (note % 128) as u8,
                velocity: 1.0,
            }));
        }
        assert!(!client.publish(RealtimeCommandKind::NoteOn {
            note: 60,
            velocity: 1.0,
        }));
        assert!(client.publish(RealtimeCommandKind::AllNotesOff));
        let mut output = [0.0; 256];
        for _ in 0..=COMMAND_CAPACITY / MAX_COMMANDS_PER_CALLBACK {
            audio.process(&mut output);
        }
        assert_eq!(audio.engines[0].held_voices(), 0);
        assert_eq!(audio.engines[0].active_voices(), 0);
        assert!(audio.failed_commands() == 0);
        assert_eq!(client.failed_publications(), 1);
    }

    #[test]
    fn lost_note_off_requests_independent_panic_and_app_tracks_only_accepted_notes() {
        let (mut client, mut audio) = test_channel(1);
        let mut app = AuditionState::new(vec!["a".into(), "b".into()], 0, 0.7);
        app.mode = PerformanceMode::Hold;
        app.apply(AuditionAction::NoteDown(60), &mut client, 48_000);
        assert_eq!(app.notes, vec![60]);
        app.apply(AuditionAction::NoteDown(64), &mut client, 48_000);
        assert_eq!(app.notes, vec![60]);
        app.apply(AuditionAction::NoteUp(60), &mut client, 48_000);
        assert!(app.notes.is_empty());
        let mut output = [0.0; 256];
        audio.process(&mut output);
        assert_eq!(audio.engines[0].held_voices(), 0);
    }

    #[test]
    fn state_controls_bound_volume_gate_and_octave() {
        let (mut client, _) = test_channel(COMMAND_CAPACITY);
        let mut app = AuditionState::new(vec!["a".into()], 0, 0.7);
        app.apply(AuditionAction::ChangeOctave(9), &mut client, 48_000);
        app.apply(AuditionAction::ChangeGate(10_000), &mut client, 48_000);
        app.apply(AuditionAction::ChangeVolume(2.0), &mut client, 48_000);
        assert_eq!(app.octave, 3);
        assert_eq!(app.gate_ms, 2_000);
        assert_eq!(app.volume, 1.0);
    }

    #[test]
    fn panic_uses_a_short_fade_and_clears_sounding_voices() {
        let (mut client, mut audio) = test_channel(COMMAND_CAPACITY);
        assert!(client.publish(RealtimeCommandKind::NoteOn {
            note: 60,
            velocity: 1.0,
        }));
        let mut start = [0.0; 512];
        audio.process(&mut start);
        assert!(start.iter().any(|sample| sample.abs() > 0.001));
        client.panic();
        let mut faded = [0.0; 256];
        audio.process(&mut faded);
        assert!(
            faded
                .iter()
                .all(|sample| sample.is_finite() && sample.abs() <= 0.95)
        );
        assert!(faded[..128].iter().any(|sample| sample.abs() > 0.001));
        assert!(faded[128..].iter().all(|sample| *sample == 0.0));
        assert_eq!(audio.engines[0].active_voices(), 0);
    }

    #[test]
    fn observation_queue_drops_are_counted_without_blocking() {
        let (mut client, mut audio) = test_channel(COMMAND_CAPACITY);
        let mut block = vec![0.0; 2_400 * 2];
        for _ in 0..=OBSERVATION_CAPACITY {
            audio.process(&mut block);
        }
        assert_eq!(client.observation_drops(), 1);
        assert!(client.latest_observation().is_some());
    }
}
