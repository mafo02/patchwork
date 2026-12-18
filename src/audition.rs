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

use rtrb::{Consumer, Producer, RingBuffer};

use crate::{Engine, graph::OutputStatistics};

pub const COMMAND_CAPACITY: usize = 256;
pub const OBSERVATION_CAPACITY: usize = 32;
pub const MAX_COMMANDS_PER_CALLBACK: usize = 64;
const MAX_CROSSFADE_FRAMES: usize = 128;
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
    /// Commands queued before the most recent panic have an older generation.
    pub panic_generation: u64,
    pub kind: RealtimeCommandKind,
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
    pub statistics: OutputStatistics,
}

pub struct AuditionClient {
    commands: Producer<RealtimeCommand>,
    observations: Consumer<RealtimeObservation>,
    panic_generation: Arc<AtomicU64>,
    observation_drops: Arc<AtomicU64>,
    master_gain_target: Arc<AtomicU32>,
    failed_publications: u64,
}

impl AuditionClient {
    pub fn publish(&mut self, kind: RealtimeCommandKind) -> bool {
        if matches!(kind, RealtimeCommandKind::AllNotesOff) {
            self.panic();
            return true;
        }
        let command = RealtimeCommand {
            panic_generation: self.panic_generation.load(Ordering::Acquire),
            kind,
        };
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
    observed_panic_generation: u64,
    active_instrument: usize,
    master_gain: f32,
    crossfade_from: Option<usize>,
    crossfade_remaining: usize,
    panic_fade_remaining: usize,
    frames_until_observation: u64,
    observation_interval_frames: u64,
    failed_commands: u64,
    callback_peak: f32,
    callback_rms: f32,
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
    let (command_tx, command_rx) = RingBuffer::new(COMMAND_CAPACITY);
    let (observation_tx, observation_rx) = RingBuffer::new(OBSERVATION_CAPACITY);
    let panic_generation = Arc::new(AtomicU64::new(0));
    let observation_drops = Arc::new(AtomicU64::new(0));
    let master_gain_target = Arc::new(AtomicU32::new(initial_master_gain.to_bits()));
    let client = AuditionClient {
        commands: command_tx,
        observations: observation_rx,
        panic_generation: panic_generation.clone(),
        observation_drops: observation_drops.clone(),
        master_gain_target: master_gain_target.clone(),
        failed_publications: 0,
    };
    let audio = RealtimeAudio {
        engines,
        commands: command_rx,
        observations: observation_tx,
        panic_generation,
        observation_drops,
        master_gain_target,
        observed_panic_generation: 0,
        active_instrument: initial_instrument,
        master_gain: initial_master_gain,
        crossfade_from: None,
        crossfade_remaining: 0,
        panic_fade_remaining: 0,
        frames_until_observation: observation_interval_frames,
        observation_interval_frames,
        failed_commands: 0,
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
            return;
        }
        self.observe_panic_request();
        self.consume_commands();
        self.apply_master_gain_target();
        let mut written_frames = 0;
        let total_frames = output.len() / 2;
        while written_frames < total_frames {
            let transition_remaining = self
                .crossfade_from
                .map_or(self.panic_fade_remaining, |_| self.crossfade_remaining);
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
                    .render(&mut old[..count * 2])
                    .is_err()
                    || self.engines[self.active_instrument]
                        .render(&mut output[sample_start..sample_end])
                        .is_err()
                {
                    output[sample_start..sample_end].fill(0.0);
                    self.failed_commands = self.failed_commands.saturating_add(1);
                    self.crossfade_from = None;
                    self.crossfade_remaining = 0;
                    written_frames += count;
                    continue;
                }
                for frame in 0..count {
                    let elapsed = MAX_CROSSFADE_FRAMES - self.crossfade_remaining;
                    let mix = ((elapsed + frame + 1) as f32 / MAX_CROSSFADE_FRAMES as f32).min(1.0);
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
                }
            } else if self.engines[self.active_instrument]
                .render(&mut output[sample_start..sample_end])
                .is_err()
            {
                output[sample_start..sample_end].fill(0.0);
                self.failed_commands = self.failed_commands.saturating_add(1);
            }

            if self.panic_fade_remaining > 0 {
                let count_to_silence = count.min(self.panic_fade_remaining);
                for frame in 0..count_to_silence {
                    let gain = (self.panic_fade_remaining - frame - 1) as f32
                        / (self.panic_fade_remaining.max(1) as f32);
                    let offset = sample_start + frame * 2;
                    output[offset] *= gain;
                    output[offset + 1] *= gain;
                }
                self.panic_fade_remaining -= count_to_silence;
                if self.panic_fade_remaining == 0 {
                    self.engines[self.active_instrument].panic_immediate();
                }
            }
            written_frames += count;
        }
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

    pub fn failed_commands(&self) -> u64 {
        self.failed_commands
    }

    fn apply_master_gain_target(&mut self) {
        let target = f32::from_bits(self.master_gain_target.load(Ordering::Acquire));
        if target.is_finite() && (0.0..=1.0).contains(&target) && target != self.master_gain {
            self.master_gain = target;
            for engine in &mut self.engines {
                let _ = engine.set_master_gain(target);
            }
        }
    }

    fn observe_panic_request(&mut self) {
        let requested = self.panic_generation.load(Ordering::Acquire);
        if requested == self.observed_panic_generation {
            return;
        }
        self.observed_panic_generation = requested;
        for (index, engine) in self.engines.iter_mut().enumerate() {
            if index == self.active_instrument {
                engine.panic();
            } else {
                engine.panic_immediate();
            }
        }
        self.crossfade_from = None;
        self.crossfade_remaining = 0;
        self.panic_fade_remaining = 64;
    }

    fn consume_commands(&mut self) {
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
                continue;
            }
            match command.kind {
                RealtimeCommandKind::NoteOn { note, velocity } => {
                    if self.engines[self.active_instrument]
                        .note_on_velocity(note, velocity, None)
                        .is_err()
                    {
                        self.failed_commands = self.failed_commands.saturating_add(1);
                    }
                }
                RealtimeCommandKind::NoteOff { note } => {
                    self.engines[self.active_instrument].note_off(note);
                }
                RealtimeCommandKind::TriggerNote {
                    note,
                    velocity,
                    gate_frames,
                } => {
                    if self.engines[self.active_instrument]
                        .note_on_velocity(note, velocity, Some(gate_frames))
                        .is_err()
                    {
                        self.failed_commands = self.failed_commands.saturating_add(1);
                    }
                }
                RealtimeCommandKind::SetMasterGain { gain } => {
                    if gain.is_finite() && (0.0..=1.0).contains(&gain) {
                        self.master_gain_target
                            .store(gain.to_bits(), Ordering::Release);
                    } else {
                        self.failed_commands = self.failed_commands.saturating_add(1);
                    }
                }
                RealtimeCommandKind::AllNotesOff => {
                    self.panic_generation.fetch_add(1, Ordering::AcqRel);
                    self.observe_panic_request();
                }
                RealtimeCommandKind::ActivateInstrument { index } => {
                    let new_index = index as usize;
                    if new_index >= self.engines.len() {
                        self.failed_commands = self.failed_commands.saturating_add(1);
                        continue;
                    }
                    if new_index != self.active_instrument {
                        if let Some(previous_crossfade) = self.crossfade_from.take() {
                            self.engines[previous_crossfade].panic_immediate();
                        }
                        let old_index = self.active_instrument;
                        self.engines[old_index].panic();
                        self.engines[new_index].panic_immediate();
                        let _ = self.engines[new_index].set_master_gain(self.master_gain);
                        self.active_instrument = new_index;
                        self.crossfade_from = Some(old_index);
                        self.crossfade_remaining = MAX_CROSSFADE_FRAMES;
                        self.panic_fade_remaining = 0;
                    }
                }
            }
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
            master_gain: engine.master_gain(),
            callback_peak: self.callback_peak,
            callback_rms: self.callback_rms,
            statistics: engine.output_statistics(),
        };
        if self.observations.push(observation).is_err() {
            self.observation_drops.fetch_add(1, Ordering::Relaxed);
        }
    }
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
    use crate::{Preset, graph::reference_instruments};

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
            let panic_generation = Arc::new(AtomicU64::new(0));
            let observation_drops = Arc::new(AtomicU64::new(0));
            let master_gain_target = Arc::new(AtomicU32::new(0.7_f32.to_bits()));
            (
                AuditionClient {
                    commands: command_tx,
                    observations: observation_rx,
                    panic_generation: panic_generation.clone(),
                    observation_drops: observation_drops.clone(),
                    master_gain_target: master_gain_target.clone(),
                    failed_publications: 0,
                },
                RealtimeAudio {
                    engines,
                    commands: command_rx,
                    observations: observation_tx,
                    panic_generation,
                    observation_drops,
                    master_gain_target,
                    observed_panic_generation: 0,
                    active_instrument: 0,
                    master_gain: 0.7,
                    crossfade_from: None,
                    crossfade_remaining: 0,
                    panic_fade_remaining: 0,
                    frames_until_observation: 2_400,
                    observation_interval_frames: 2_400,
                    failed_commands: 0,
                    callback_peak: 0.0,
                    callback_rms: 0.0,
                },
            )
        }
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
