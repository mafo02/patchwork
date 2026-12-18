//! Typed instrument graph definitions, validation and deterministic compilation.
use crate::{OscMode, Wave};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_MODULES: usize = 64;
pub const MAX_CONNECTIONS: usize = 128;
pub const MAX_VOICES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalType {
    Audio,
    Control(ControlUnit),
    Event,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlUnit {
    Hertz,
    Normalized,
    Unitless,
    Semitones,
    Cents,
    Quality,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterMode {
    LowPass,
    HighPass,
    BandPass,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Input,
    Output,
}
#[derive(Clone, Debug, PartialEq)]
pub enum ModuleKind {
    NoteInput,
    Oscillator {
        waveform: Wave,
        mode: OscMode,
        coarse_semitones: i32,
        fine_cents: f32,
        pulse_width: f32,
    },
    Adsr {
        attack: f32,
        decay: f32,
        sustain: f32,
        release: f32,
    },
    Constant {
        value: f32,
        unit: ControlUnit,
    },
    Mixer {
        gains: Vec<f32>,
    },
    Amplifier {
        fixed_gain: f32,
    },
    Noise {
        seed: u64,
        amplitude: f32,
    },
    Filter {
        mode: FilterMode,
        cutoff_hz: f32,
        resonance: f32,
        output_gain: f32,
    },
    ControlScale {
        scale: f32,
        offset: f32,
        input_unit: ControlUnit,
        output_unit: ControlUnit,
    },
    ControlMixer {
        gains: Vec<f32>,
        unit: ControlUnit,
    },
    Output,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ModuleDef {
    pub id: String,
    pub kind: ModuleKind,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub module: String,
    pub port: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub from: Endpoint,
    pub to: Endpoint,
}
#[derive(Clone, Debug, PartialEq)]
pub struct GraphDef {
    pub modules: Vec<ModuleDef>,
    pub connections: Vec<Connection>,
    pub output: String,
    pub lifecycle_envelope: String,
    pub instrument_gain: f32,
}
impl Endpoint {
    pub fn new(module: impl Into<String>, port: impl Into<String>) -> Self {
        Self {
            module: module.into(),
            port: port.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Port {
    pub name: &'static str,
    pub direction: Direction,
    pub signal: SignalType,
    pub required: bool,
}
fn ports(kind: &ModuleKind) -> Vec<Port> {
    use ControlUnit::*;
    use Direction::*;
    use SignalType::*;
    match kind {
        ModuleKind::NoteInput => vec![
            Port {
                name: "frequency",
                direction: Output,
                signal: Control(Hertz),
                required: false,
            },
            Port {
                name: "gate",
                direction: Output,
                signal: Control(Normalized),
                required: false,
            },
            Port {
                name: "velocity",
                direction: Output,
                signal: Control(Normalized),
                required: false,
            },
            Port {
                name: "events",
                direction: Output,
                signal: Event,
                required: false,
            },
        ],
        ModuleKind::Oscillator { .. } => vec![
            Port {
                name: "frequency",
                direction: Input,
                signal: Control(Hertz),
                required: true,
            },
            Port {
                name: "pulse_width",
                direction: Input,
                signal: Control(Normalized),
                required: false,
            },
            Port {
                name: "signal",
                direction: Output,
                signal: Audio,
                required: false,
            },
        ],
        ModuleKind::Adsr { .. } => vec![
            Port {
                name: "events",
                direction: Input,
                signal: Event,
                required: true,
            },
            Port {
                name: "envelope",
                direction: Output,
                signal: Control(Normalized),
                required: false,
            },
        ],
        ModuleKind::Constant { unit, .. } => vec![Port {
            name: "value",
            direction: Output,
            signal: Control(*unit),
            required: false,
        }],
        ModuleKind::Mixer { gains } => {
            let mut p = Vec::new();
            for i in 0..gains.len() {
                p.push(Port {
                    name: match i {
                        0 => "in0",
                        1 => "in1",
                        2 => "in2",
                        _ => "in3",
                    },
                    direction: Input,
                    signal: Audio,
                    required: true,
                })
            }
            p.push(Port {
                name: "signal",
                direction: Output,
                signal: Audio,
                required: false,
            });
            p
        }
        ModuleKind::Amplifier { .. } => vec![
            Port {
                name: "signal",
                direction: Input,
                signal: Audio,
                required: true,
            },
            Port {
                name: "gain",
                direction: Input,
                signal: Control(Normalized),
                required: true,
            },
            Port {
                name: "output",
                direction: Output,
                signal: Audio,
                required: false,
            },
        ],
        ModuleKind::Noise { .. } => vec![Port {
            name: "signal",
            direction: Output,
            signal: Audio,
            required: false,
        }],
        ModuleKind::Filter { .. } => vec![
            Port {
                name: "signal",
                direction: Input,
                signal: Audio,
                required: true,
            },
            Port {
                name: "cutoff",
                direction: Input,
                signal: Control(Hertz),
                required: false,
            },
            Port {
                name: "resonance",
                direction: Input,
                signal: Control(Quality),
                required: false,
            },
            Port {
                name: "output",
                direction: Output,
                signal: Audio,
                required: false,
            },
        ],
        ModuleKind::ControlScale {
            input_unit,
            output_unit,
            ..
        } => vec![
            Port {
                name: "signal",
                direction: Input,
                signal: Control(*input_unit),
                required: true,
            },
            Port {
                name: "output",
                direction: Output,
                signal: Control(*output_unit),
                required: false,
            },
        ],
        ModuleKind::ControlMixer { gains, unit } => {
            let mut p = Vec::new();
            for i in 0..gains.len() {
                p.push(Port {
                    name: match i {
                        0 => "in0",
                        1 => "in1",
                        2 => "in2",
                        _ => "in3",
                    },
                    direction: Input,
                    signal: Control(*unit),
                    required: true,
                });
            }
            p.push(Port {
                name: "output",
                direction: Output,
                signal: Control(*unit),
                required: false,
            });
            p
        }
        ModuleKind::Output => vec![Port {
            name: "signal",
            direction: Input,
            signal: Audio,
            required: true,
        }],
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompileError {
    ResourceLimit(String),
    DuplicateModule(String),
    UnknownModule(String),
    UnknownPort(String),
    Direction(String),
    TypeMismatch(String),
    ControlUnitMismatch(String),
    InputAlreadyConnected(String),
    MissingInput(String),
    InvalidParameter(String),
    InvalidOutput(String),
    InvalidLifecycle(String),
    Cycle(Vec<String>),
}
impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for CompileError {}
#[derive(Clone, Debug)]
pub struct CompiledGraph {
    modules: Vec<ModuleDef>,
    order: Vec<usize>,
    connections: Vec<ResolvedConnection>,
    output: usize,
    lifecycle: usize,
    signal_slots: usize,
    memory_per_voice: usize,
    inputs: Vec<[Option<Source>; 4]>,
    instrument_gain: f32,
}
impl CompiledGraph {
    pub fn modules(&self) -> &[ModuleDef] {
        &self.modules
    }
    pub fn order(&self) -> &[usize] {
        &self.order
    }
    pub fn connections(&self) -> &[ResolvedConnection] {
        &self.connections
    }
    pub fn memory_per_voice(&self) -> usize {
        self.memory_per_voice
    }
    pub fn instrument_gain(&self) -> f32 {
        self.instrument_gain
    }
    pub fn signal_slots(&self) -> usize {
        self.signal_slots
    }
}
#[derive(Clone, Copy, Debug)]
struct Source {
    module: usize,
    port: OutputPort,
}
#[derive(Clone, Copy, Debug)]
enum OutputPort {
    Audio,
    Control,
    Frequency,
    Gate,
    Velocity,
    Event,
}
#[derive(Clone, Copy, Debug)]
pub struct ResolvedConnection {
    pub source: usize,
    pub source_port: &'static str,
    pub destination: usize,
    pub destination_port: &'static str,
    pub signal: SignalType,
}
fn port(kind: &ModuleKind, name: &str) -> Option<Port> {
    ports(kind).into_iter().find(|p| p.name == name)
}
impl GraphDef {
    pub fn compile(&self) -> Result<CompiledGraph, CompileError> {
        if !self.instrument_gain.is_finite() || !(0.0..=4.0).contains(&self.instrument_gain) {
            return Err(CompileError::InvalidParameter("instrument_gain".into()));
        }
        if self.modules.is_empty() || self.modules.len() > MAX_MODULES {
            return Err(CompileError::ResourceLimit(format!(
                "module count must be 1..={MAX_MODULES}"
            )));
        }
        if self.connections.len() > MAX_CONNECTIONS {
            return Err(CompileError::ResourceLimit(format!(
                "connection count exceeds {MAX_CONNECTIONS}"
            )));
        }
        let mut by_id = BTreeMap::new();
        for (i, m) in self.modules.iter().enumerate() {
            if by_id.insert(m.id.as_str(), i).is_some() {
                return Err(CompileError::DuplicateModule(m.id.clone()));
            }
            validate_kind(&m.kind, &m.id)?;
        }
        let mut incoming = BTreeSet::new();
        let mut edges = vec![BTreeSet::new(); self.modules.len()];
        let mut indegree = vec![0usize; self.modules.len()];
        let mut resolved = Vec::new();
        for c in &self.connections {
            let Some(&a) = by_id.get(c.from.module.as_str()) else {
                return Err(CompileError::UnknownModule(c.from.module.clone()));
            };
            let Some(&b) = by_id.get(c.to.module.as_str()) else {
                return Err(CompileError::UnknownModule(c.to.module.clone()));
            };
            let Some(pa) = port(&self.modules[a].kind, &c.from.port) else {
                return Err(CompileError::UnknownPort(format!(
                    "{}.{}",
                    c.from.module, c.from.port
                )));
            };
            let Some(pb) = port(&self.modules[b].kind, &c.to.port) else {
                return Err(CompileError::UnknownPort(format!(
                    "{}.{}",
                    c.to.module, c.to.port
                )));
            };
            if pa.direction != Direction::Output || pb.direction != Direction::Input {
                return Err(CompileError::Direction(format!(
                    "{}.{} -> {}.{}",
                    c.from.module, c.from.port, c.to.module, c.to.port
                )));
            }
            if pa.signal != pb.signal {
                return Err(match (pa.signal, pb.signal) {
                    (SignalType::Control(x), SignalType::Control(y)) => {
                        CompileError::ControlUnitMismatch(format!("{x:?} -> {y:?}"))
                    }
                    _ => {
                        CompileError::TypeMismatch(format!("{} -> {}", c.from.module, c.to.module))
                    }
                });
            }
            if !incoming.insert((b, c.to.port.as_str())) {
                return Err(CompileError::InputAlreadyConnected(format!(
                    "{}.{}",
                    c.to.module, c.to.port
                )));
            }
            if edges[a].insert(b) {
                indegree[b] += 1
            }
            resolved.push(ResolvedConnection {
                source: a,
                source_port: pa.name,
                destination: b,
                destination_port: pb.name,
                signal: pa.signal,
            });
        }
        for (i, m) in self.modules.iter().enumerate() {
            for p in ports(&m.kind) {
                if p.direction == Direction::Input && p.required && !incoming.contains(&(i, p.name))
                {
                    return Err(CompileError::MissingInput(format!("{}.{}", m.id, p.name)));
                }
            }
        }
        let mut ready: BTreeSet<(String, usize)> = indegree
            .iter()
            .enumerate()
            .filter(|(_, d)| **d == 0)
            .map(|(i, _)| (self.modules[i].id.clone(), i))
            .collect();
        let mut order = Vec::new();
        while let Some((id, i)) = ready.pop_first() {
            let _ = id;
            order.push(i);
            for &next in &edges[i] {
                indegree[next] -= 1;
                if indegree[next] == 0 {
                    ready.insert((self.modules[next].id.clone(), next));
                }
            }
        }
        if order.len() != self.modules.len() {
            let cycle = indegree
                .iter()
                .enumerate()
                .filter(|(_, d)| **d > 0)
                .map(|(i, _)| self.modules[i].id.clone())
                .collect();
            return Err(CompileError::Cycle(cycle));
        }
        let Some(&output) = by_id.get(self.output.as_str()) else {
            return Err(CompileError::InvalidOutput(self.output.clone()));
        };
        if !matches!(self.modules[output].kind, ModuleKind::Output) {
            return Err(CompileError::InvalidOutput(self.output.clone()));
        }
        if self
            .modules
            .iter()
            .filter(|m| matches!(m.kind, ModuleKind::Output))
            .count()
            != 1
        {
            return Err(CompileError::InvalidOutput(
                "graph must designate exactly one Output module".into(),
            ));
        }
        let Some(&lifecycle) = by_id.get(self.lifecycle_envelope.as_str()) else {
            return Err(CompileError::InvalidLifecycle(
                self.lifecycle_envelope.clone(),
            ));
        };
        if !matches!(self.modules[lifecycle].kind, ModuleKind::Adsr { .. }) {
            return Err(CompileError::InvalidLifecycle(
                self.lifecycle_envelope.clone(),
            ));
        }
        let event_edges: Vec<_> = resolved
            .iter()
            .filter(|c| c.signal == SignalType::Event)
            .collect();
        if !event_edges
            .iter()
            .any(|c| c.source_port == "events" && c.destination == lifecycle)
        {
            return Err(CompileError::InvalidLifecycle(
                self.lifecycle_envelope.clone(),
            ));
        }
        let _ = edges;
        let mut inputs = vec![[None; 4]; self.modules.len()];
        for connection in &resolved {
            let slot = match connection.destination_port {
                "frequency" | "signal" | "events" | "in0" => 0,
                "pulse_width" | "gain" | "cutoff" | "in1" => 1,
                "resonance" | "in2" => 2,
                "in3" => 3,
                _ => continue,
            };
            let output_port = match connection.source_port {
                "frequency" => OutputPort::Frequency,
                "gate" => OutputPort::Gate,
                "velocity" => OutputPort::Velocity,
                "events" => OutputPort::Event,
                _ => match connection.signal {
                    SignalType::Audio => OutputPort::Audio,
                    SignalType::Control(_) => OutputPort::Control,
                    SignalType::Event => OutputPort::Event,
                },
            };
            inputs[connection.destination][slot] = Some(Source {
                module: connection.source,
                port: output_port,
            });
        }
        let slots = self.modules.len();
        let parameter_bytes: usize = self
            .modules
            .iter()
            .map(|m| match &m.kind {
                ModuleKind::Mixer { gains } | ModuleKind::ControlMixer { gains, .. } => {
                    gains.len() * std::mem::size_of::<f32>()
                }
                _ => 0,
            })
            .sum();
        let bytes_per_voice = 3 * std::mem::size_of::<Vec<u8>>()
            + slots
                * (std::mem::size_of::<ModuleSignal>()
                    + std::mem::size_of::<ModuleState>()
                    + std::mem::size_of::<ModuleKind>())
            + parameter_bytes;
        Ok(CompiledGraph {
            modules: self.modules.clone(),
            order,
            connections: resolved,
            output,
            lifecycle,
            signal_slots: slots,
            memory_per_voice: bytes_per_voice,
            inputs,
            instrument_gain: self.instrument_gain,
        })
    }
}
fn validate_kind(k: &ModuleKind, id: &str) -> Result<(), CompileError> {
    let bad = match k {
        ModuleKind::Oscillator {
            coarse_semitones,
            fine_cents,
            pulse_width,
            ..
        } => {
            !(-24..=24).contains(coarse_semitones)
                || !(-100.0..=100.0).contains(fine_cents)
                || !(0.05..=0.95).contains(pulse_width)
        }
        ModuleKind::Adsr {
            attack,
            decay,
            sustain,
            release,
        } => {
            !(0.0..=5.0).contains(attack)
                || !(0.0..=5.0).contains(decay)
                || !(0.0..=1.0).contains(sustain)
                || !(0.0..=5.0).contains(release)
        }
        ModuleKind::Constant { value, .. } => !value.is_finite(),
        ModuleKind::Mixer { gains } => {
            gains.len() < 2
                || gains.len() > 4
                || gains.iter().any(|v| !v.is_finite() || v.abs() > 4.0)
        }
        ModuleKind::Amplifier { fixed_gain } => !fixed_gain.is_finite() || fixed_gain.abs() > 4.0,
        ModuleKind::Noise { amplitude, .. } => {
            !amplitude.is_finite() || !(0.0..=4.0).contains(amplitude)
        }
        ModuleKind::Filter {
            cutoff_hz,
            resonance,
            output_gain,
            ..
        } => {
            !cutoff_hz.is_finite()
                || !(20.0..=20_000.0).contains(cutoff_hz)
                || !resonance.is_finite()
                || !(0.5..=10.0).contains(resonance)
                || !output_gain.is_finite()
                || !(0.0..=4.0).contains(output_gain)
        }
        ModuleKind::ControlScale { scale, offset, .. } => {
            !scale.is_finite()
                || scale.abs() > 10_000.0
                || !offset.is_finite()
                || offset.abs() > 20_000.0
        }
        ModuleKind::ControlMixer { gains, .. } => {
            gains.len() < 3
                || gains.len() > 4
                || gains
                    .iter()
                    .any(|gain| !gain.is_finite() || gain.abs() > 4.0)
        }
        _ => false,
    };
    if bad {
        Err(CompileError::InvalidParameter(id.to_owned()))
    } else {
        Ok(())
    }
}

/// Canonical preset-compatible single oscillator topology.
pub fn baseline_graph(preset: &crate::Preset) -> GraphDef {
    let p = preset;
    GraphDef {
        modules: vec![
            ModuleDef {
                id: "note".into(),
                kind: ModuleKind::NoteInput,
            },
            ModuleDef {
                id: "osc".into(),
                kind: ModuleKind::Oscillator {
                    waveform: p.waveform,
                    mode: p.oscillator_mode,
                    coarse_semitones: p.tuning_semitones,
                    fine_cents: p.fine_cents,
                    pulse_width: p.pulse_width,
                },
            },
            ModuleDef {
                id: "env".into(),
                kind: ModuleKind::Adsr {
                    attack: p.attack,
                    decay: p.decay,
                    sustain: p.sustain,
                    release: p.release,
                },
            },
            ModuleDef {
                id: "amp".into(),
                kind: ModuleKind::Amplifier { fixed_gain: 1.0 },
            },
            ModuleDef {
                id: "out".into(),
                kind: ModuleKind::Output,
            },
        ],
        connections: vec![
            Connection {
                from: Endpoint::new("note", "frequency"),
                to: Endpoint::new("osc", "frequency"),
            },
            Connection {
                from: Endpoint::new("note", "events"),
                to: Endpoint::new("env", "events"),
            },
            Connection {
                from: Endpoint::new("osc", "signal"),
                to: Endpoint::new("amp", "signal"),
            },
            Connection {
                from: Endpoint::new("env", "envelope"),
                to: Endpoint::new("amp", "gain"),
            },
            Connection {
                from: Endpoint::new("amp", "output"),
                to: Endpoint::new("out", "signal"),
            },
        ],
        output: "out".into(),
        lifecycle_envelope: "env".into(),
        instrument_gain: p.gain * 0.84,
    }
}

fn edge(from: &str, from_port: &str, to: &str, to_port: &str) -> Connection {
    Connection {
        from: Endpoint::new(from, from_port),
        to: Endpoint::new(to, to_port),
    }
}

/// Reference instruments compiled by the shared eleven-module graph executor.
pub fn reference_instruments(preset: &crate::Preset) -> Vec<(&'static str, GraphDef)> {
    let baseline = baseline_graph(preset);
    let mut twin = GraphDef {
        modules: vec![
            ModuleDef {
                id: "note".into(),
                kind: ModuleKind::NoteInput,
            },
            ModuleDef {
                id: "a".into(),
                kind: ModuleKind::Oscillator {
                    waveform: Wave::Saw,
                    mode: OscMode::Polyblep,
                    coarse_semitones: 0,
                    fine_cents: 0.,
                    pulse_width: 0.5,
                },
            },
            ModuleDef {
                id: "b".into(),
                kind: ModuleKind::Oscillator {
                    waveform: Wave::Pulse,
                    mode: OscMode::Polyblep,
                    coarse_semitones: 0,
                    fine_cents: 7.,
                    pulse_width: 0.36,
                },
            },
            ModuleDef {
                id: "mix".into(),
                kind: ModuleKind::Mixer {
                    gains: vec![0.55, 0.55],
                },
            },
            ModuleDef {
                id: "env".into(),
                kind: ModuleKind::Adsr {
                    attack: 0.02,
                    decay: 0.2,
                    sustain: 0.7,
                    release: 0.35,
                },
            },
            ModuleDef {
                id: "amp".into(),
                kind: ModuleKind::Amplifier { fixed_gain: 1.6 },
            },
            ModuleDef {
                id: "out".into(),
                kind: ModuleKind::Output,
            },
        ],
        connections: vec![],
        output: "out".into(),
        lifecycle_envelope: "env".into(),
        instrument_gain: 0.092,
    };
    let mut connect = |from: &str, fp: &str, to: &str, tp: &str| {
        twin.connections.push(Connection {
            from: Endpoint::new(from, fp),
            to: Endpoint::new(to, tp),
        })
    };
    for osc in ["a", "b"] {
        connect("note", "frequency", osc, "frequency");
    }
    connect("a", "signal", "mix", "in0");
    connect("b", "signal", "mix", "in1");
    connect("note", "events", "env", "events");
    connect("mix", "signal", "amp", "signal");
    connect("env", "envelope", "amp", "gain");
    connect("amp", "output", "out", "signal");
    drop(connect);
    let mut foundation = twin.clone();
    foundation
        .modules
        .iter_mut()
        .find(|m| m.id == "b")
        .unwrap()
        .kind = ModuleKind::Oscillator {
        waveform: Wave::Saw,
        mode: OscMode::Polyblep,
        coarse_semitones: 0,
        fine_cents: 7.,
        pulse_width: 0.5,
    };
    foundation.modules.push(ModuleDef {
        id: "c".into(),
        kind: ModuleKind::Oscillator {
            waveform: Wave::Sine,
            mode: OscMode::Naive,
            coarse_semitones: -12,
            fine_cents: 0.,
            pulse_width: 0.5,
        },
    });
    if let ModuleKind::Mixer { gains } = &mut foundation
        .modules
        .iter_mut()
        .find(|m| m.id == "mix")
        .unwrap()
        .kind
    {
        gains.push(0.7)
    }
    foundation.connections.push(Connection {
        from: Endpoint::new("note", "frequency"),
        to: Endpoint::new("c", "frequency"),
    });
    foundation.instrument_gain = 0.082;
    foundation.connections.push(Connection {
        from: Endpoint::new("c", "signal"),
        to: Endpoint::new("mix", "in2"),
    });
    let deep_current = GraphDef {
        modules: vec![
            ModuleDef {
                id: "note".into(),
                kind: ModuleKind::NoteInput,
            },
            ModuleDef {
                id: "saw".into(),
                kind: ModuleKind::Oscillator {
                    waveform: Wave::Saw,
                    mode: OscMode::Polyblep,
                    coarse_semitones: 0,
                    fine_cents: 0.0,
                    pulse_width: 0.5,
                },
            },
            ModuleDef {
                id: "sub".into(),
                kind: ModuleKind::Oscillator {
                    waveform: Wave::Sine,
                    mode: OscMode::Naive,
                    coarse_semitones: -12,
                    fine_cents: 0.0,
                    pulse_width: 0.5,
                },
            },
            ModuleDef {
                id: "mix".into(),
                kind: ModuleKind::Mixer {
                    gains: vec![0.8, 0.35],
                },
            },
            ModuleDef {
                id: "filter-env".into(),
                kind: ModuleKind::Adsr {
                    attack: 0.003,
                    decay: 0.22,
                    sustain: 0.12,
                    release: 0.12,
                },
            },
            ModuleDef {
                id: "cutoff".into(),
                kind: ModuleKind::ControlScale {
                    scale: 2100.0,
                    offset: 160.0,
                    input_unit: ControlUnit::Normalized,
                    output_unit: ControlUnit::Hertz,
                },
            },
            ModuleDef {
                id: "filter".into(),
                kind: ModuleKind::Filter {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 160.0,
                    resonance: 2.2,
                    output_gain: 1.0,
                },
            },
            ModuleDef {
                id: "amp-env".into(),
                kind: ModuleKind::Adsr {
                    attack: 0.004,
                    decay: 0.18,
                    sustain: 0.68,
                    release: 0.2,
                },
            },
            ModuleDef {
                id: "amp".into(),
                kind: ModuleKind::Amplifier { fixed_gain: 1.0 },
            },
            ModuleDef {
                id: "out".into(),
                kind: ModuleKind::Output,
            },
        ],
        connections: vec![
            edge("note", "frequency", "saw", "frequency"),
            edge("note", "frequency", "sub", "frequency"),
            edge("saw", "signal", "mix", "in0"),
            edge("sub", "signal", "mix", "in1"),
            edge("mix", "signal", "filter", "signal"),
            edge("note", "events", "filter-env", "events"),
            edge("filter-env", "envelope", "cutoff", "signal"),
            edge("cutoff", "output", "filter", "cutoff"),
            edge("note", "events", "amp-env", "events"),
            edge("filter", "output", "amp", "signal"),
            edge("amp-env", "envelope", "amp", "gain"),
            edge("amp", "output", "out", "signal"),
        ],
        output: "out".into(),
        lifecycle_envelope: "amp-env".into(),
        instrument_gain: 0.40,
    };
    let velvet_circuit = GraphDef {
        modules: vec![
            ModuleDef {
                id: "note".into(),
                kind: ModuleKind::NoteInput,
            },
            ModuleDef {
                id: "a".into(),
                kind: ModuleKind::Oscillator {
                    waveform: Wave::Saw,
                    mode: OscMode::Polyblep,
                    coarse_semitones: 0,
                    fine_cents: -5.0,
                    pulse_width: 0.5,
                },
            },
            ModuleDef {
                id: "b".into(),
                kind: ModuleKind::Oscillator {
                    waveform: Wave::Saw,
                    mode: OscMode::Polyblep,
                    coarse_semitones: 0,
                    fine_cents: 5.0,
                    pulse_width: 0.5,
                },
            },
            ModuleDef {
                id: "noise".into(),
                kind: ModuleKind::Noise {
                    seed: 0x5645_4c56_4554,
                    amplitude: 0.035,
                },
            },
            ModuleDef {
                id: "mix".into(),
                kind: ModuleKind::Mixer {
                    gains: vec![0.48, 0.48, 0.3],
                },
            },
            ModuleDef {
                id: "filter-env".into(),
                kind: ModuleKind::Adsr {
                    attack: 0.8,
                    decay: 1.2,
                    sustain: 0.35,
                    release: 1.4,
                },
            },
            ModuleDef {
                id: "cutoff".into(),
                kind: ModuleKind::ControlScale {
                    scale: 1200.0,
                    offset: 1500.0,
                    input_unit: ControlUnit::Normalized,
                    output_unit: ControlUnit::Hertz,
                },
            },
            ModuleDef {
                id: "filter".into(),
                kind: ModuleKind::Filter {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 1500.0,
                    resonance: 0.8,
                    output_gain: 1.0,
                },
            },
            ModuleDef {
                id: "amp-env".into(),
                kind: ModuleKind::Adsr {
                    attack: 0.65,
                    decay: 0.5,
                    sustain: 0.72,
                    release: 1.8,
                },
            },
            ModuleDef {
                id: "amp".into(),
                kind: ModuleKind::Amplifier { fixed_gain: 1.0 },
            },
            ModuleDef {
                id: "out".into(),
                kind: ModuleKind::Output,
            },
        ],
        connections: vec![
            edge("note", "frequency", "a", "frequency"),
            edge("note", "frequency", "b", "frequency"),
            edge("a", "signal", "mix", "in0"),
            edge("b", "signal", "mix", "in1"),
            edge("noise", "signal", "mix", "in2"),
            edge("mix", "signal", "filter", "signal"),
            edge("note", "events", "filter-env", "events"),
            edge("filter-env", "envelope", "cutoff", "signal"),
            edge("cutoff", "output", "filter", "cutoff"),
            edge("note", "events", "amp-env", "events"),
            edge("filter", "output", "amp", "signal"),
            edge("amp-env", "envelope", "amp", "gain"),
            edge("amp", "output", "out", "signal"),
        ],
        output: "out".into(),
        lifecycle_envelope: "amp-env".into(),
        instrument_gain: 0.20,
    };
    let acid_wire = GraphDef {
        modules: vec![
            ModuleDef {
                id: "note".into(),
                kind: ModuleKind::NoteInput,
            },
            ModuleDef {
                id: "osc".into(),
                kind: ModuleKind::Oscillator {
                    waveform: Wave::Saw,
                    mode: OscMode::Polyblep,
                    coarse_semitones: 0,
                    fine_cents: 0.0,
                    pulse_width: 0.5,
                },
            },
            ModuleDef {
                id: "filter-env".into(),
                kind: ModuleKind::Adsr {
                    attack: 0.002,
                    decay: 0.34,
                    sustain: 0.08,
                    release: 0.16,
                },
            },
            ModuleDef {
                id: "cutoff".into(),
                kind: ModuleKind::ControlScale {
                    scale: 3000.0,
                    offset: 0.0,
                    input_unit: ControlUnit::Normalized,
                    output_unit: ControlUnit::Hertz,
                },
            },
            ModuleDef {
                id: "base-cutoff".into(),
                kind: ModuleKind::Constant {
                    value: 240.0,
                    unit: ControlUnit::Hertz,
                },
            },
            ModuleDef {
                id: "zero".into(),
                kind: ModuleKind::Constant {
                    value: 0.0,
                    unit: ControlUnit::Hertz,
                },
            },
            ModuleDef {
                id: "cutoff-mix".into(),
                kind: ModuleKind::ControlMixer {
                    gains: vec![1.0, 1.0, 1.0],
                    unit: ControlUnit::Hertz,
                },
            },
            ModuleDef {
                id: "filter".into(),
                kind: ModuleKind::Filter {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 240.0,
                    resonance: 4.5,
                    output_gain: 1.0,
                },
            },
            ModuleDef {
                id: "amp-env".into(),
                kind: ModuleKind::Adsr {
                    attack: 0.003,
                    decay: 0.18,
                    sustain: 0.55,
                    release: 0.18,
                },
            },
            ModuleDef {
                id: "amp".into(),
                kind: ModuleKind::Amplifier { fixed_gain: 1.0 },
            },
            ModuleDef {
                id: "out".into(),
                kind: ModuleKind::Output,
            },
        ],
        connections: vec![
            edge("note", "frequency", "osc", "frequency"),
            edge("osc", "signal", "filter", "signal"),
            edge("note", "events", "filter-env", "events"),
            edge("filter-env", "envelope", "cutoff", "signal"),
            edge("base-cutoff", "value", "cutoff-mix", "in0"),
            edge("cutoff", "output", "cutoff-mix", "in1"),
            edge("zero", "value", "cutoff-mix", "in2"),
            edge("cutoff-mix", "output", "filter", "cutoff"),
            edge("note", "events", "amp-env", "events"),
            edge("filter", "output", "amp", "signal"),
            edge("amp-env", "envelope", "amp", "gain"),
            edge("amp", "output", "out", "signal"),
        ],
        output: "out".into(),
        lifecycle_envelope: "amp-env".into(),
        instrument_gain: 0.28,
    };
    let dust = GraphDef {
        modules: vec![
            ModuleDef {
                id: "note".into(),
                kind: ModuleKind::NoteInput,
            },
            ModuleDef {
                id: "noise".into(),
                kind: ModuleKind::Noise {
                    seed: 0x4455_5354,
                    amplitude: 1.0,
                },
            },
            ModuleDef {
                id: "filter".into(),
                kind: ModuleKind::Filter {
                    mode: FilterMode::HighPass,
                    cutoff_hz: 5200.0,
                    resonance: 0.9,
                    output_gain: 1.0,
                },
            },
            ModuleDef {
                id: "amp-env".into(),
                kind: ModuleKind::Adsr {
                    attack: 0.0,
                    decay: 0.075,
                    sustain: 0.0,
                    release: 0.035,
                },
            },
            ModuleDef {
                id: "amp".into(),
                kind: ModuleKind::Amplifier { fixed_gain: 1.0 },
            },
            ModuleDef {
                id: "out".into(),
                kind: ModuleKind::Output,
            },
        ],
        connections: vec![
            edge("noise", "signal", "filter", "signal"),
            edge("note", "events", "amp-env", "events"),
            edge("filter", "output", "amp", "signal"),
            edge("amp-env", "envelope", "amp", "gain"),
            edge("amp", "output", "out", "signal"),
        ],
        output: "out".into(),
        lifecycle_envelope: "amp-env".into(),
        instrument_gain: 0.40,
    };
    vec![
        ("baseline", baseline),
        ("twin", twin),
        ("foundation", foundation),
        ("deep-current", deep_current),
        ("velvet-circuit", velvet_circuit),
        ("acid-wire", acid_wire),
        ("dust", dust),
    ]
}

pub fn filter_tour_graph() -> GraphDef {
    GraphDef {
        modules: vec![
            ModuleDef {
                id: "note".into(),
                kind: ModuleKind::NoteInput,
            },
            ModuleDef {
                id: "osc".into(),
                kind: ModuleKind::Oscillator {
                    waveform: Wave::Saw,
                    mode: OscMode::Polyblep,
                    coarse_semitones: 0,
                    fine_cents: 0.0,
                    pulse_width: 0.5,
                },
            },
            ModuleDef {
                id: "lp-low".into(),
                kind: ModuleKind::Filter {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 700.0,
                    resonance: std::f32::consts::FRAC_1_SQRT_2,
                    output_gain: 1.0,
                },
            },
            ModuleDef {
                id: "lp-resonant".into(),
                kind: ModuleKind::Filter {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 1500.0,
                    resonance: 5.0,
                    output_gain: 1.0,
                },
            },
            ModuleDef {
                id: "hp".into(),
                kind: ModuleKind::Filter {
                    mode: FilterMode::HighPass,
                    cutoff_hz: 1800.0,
                    resonance: std::f32::consts::FRAC_1_SQRT_2,
                    output_gain: 1.0,
                },
            },
            ModuleDef {
                id: "bp".into(),
                kind: ModuleKind::Filter {
                    mode: FilterMode::BandPass,
                    cutoff_hz: 900.0,
                    resonance: 3.0,
                    output_gain: 1.0,
                },
            },
            ModuleDef {
                id: "tour-mix".into(),
                kind: ModuleKind::Mixer {
                    gains: vec![1.0, 0.0, 0.0, 0.0],
                },
            },
            ModuleDef {
                id: "env".into(),
                kind: ModuleKind::Adsr {
                    attack: 0.003,
                    decay: 0.2,
                    sustain: 0.8,
                    release: 0.12,
                },
            },
            ModuleDef {
                id: "amp".into(),
                kind: ModuleKind::Amplifier { fixed_gain: 1.0 },
            },
            ModuleDef {
                id: "out".into(),
                kind: ModuleKind::Output,
            },
        ],
        connections: vec![
            edge("note", "frequency", "osc", "frequency"),
            edge("note", "events", "env", "events"),
            edge("osc", "signal", "lp-low", "signal"),
            edge("osc", "signal", "lp-resonant", "signal"),
            edge("osc", "signal", "hp", "signal"),
            edge("osc", "signal", "bp", "signal"),
            edge("lp-low", "output", "tour-mix", "in0"),
            edge("lp-resonant", "output", "tour-mix", "in1"),
            edge("hp", "output", "tour-mix", "in2"),
            edge("bp", "output", "tour-mix", "in3"),
            edge("tour-mix", "signal", "amp", "signal"),
            edge("env", "envelope", "amp", "gain"),
            edge("amp", "output", "out", "signal"),
        ],
        output: "out".into(),
        lifecycle_envelope: "env".into(),
        instrument_gain: 0.28,
    }
}

pub fn cutoff_sweep_graph(preset: &crate::Preset, resonance: f32) -> GraphDef {
    let mut graph = reference_instruments(preset)
        .into_iter()
        .find(|(name, _)| *name == "acid-wire")
        .map(|(_, graph)| graph)
        .unwrap_or_else(|| baseline_graph(preset));
    if let Some(module) = graph
        .modules
        .iter_mut()
        .find(|module| module.id == "filter-env")
        && let ModuleKind::Adsr {
            attack,
            decay,
            sustain,
            release,
        } = &mut module.kind
    {
        *attack = 5.0;
        *decay = 0.0;
        *sustain = 1.0;
        *release = 0.15;
    }
    if let Some(module) = graph
        .modules
        .iter_mut()
        .find(|module| module.id == "cutoff")
        && let ModuleKind::ControlScale { scale, offset, .. } = &mut module.kind
    {
        *scale = 4300.0;
        *offset = 120.0;
    }
    if let Some(module) = graph
        .modules
        .iter_mut()
        .find(|module| module.id == "filter")
        && let ModuleKind::Filter { resonance: q, .. } = &mut module.kind
    {
        *q = resonance;
    }
    graph.instrument_gain = 0.32;
    graph
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn baseline_compiles_with_stable_order() {
        let graph = baseline_graph(&crate::Preset::default()).compile().unwrap();
        assert_eq!(graph.modules[graph.order[0]].id, "note");
        assert_eq!(graph.modules[graph.output].id, "out");
    }
    #[test]
    fn duplicate_and_cycle_rejected() {
        let mut g = baseline_graph(&crate::Preset::default());
        g.modules.push(g.modules[0].clone());
        assert!(matches!(g.compile(), Err(CompileError::DuplicateModule(_))));
        let mut g = baseline_graph(&crate::Preset::default());
        g.connections.push(Connection {
            from: Endpoint::new("amp", "output"),
            to: Endpoint::new("osc", "frequency"),
        });
        assert!(g.compile().is_err());
    }
    #[test]
    fn compiler_rejects_bad_ports_types_inputs_and_output() {
        let preset = crate::Preset::default();
        let mut g = baseline_graph(&preset);
        g.connections[0].to.port = "missing".into();
        assert!(matches!(g.compile(), Err(CompileError::UnknownPort(_))));
        let mut g = baseline_graph(&preset);
        g.connections.retain(|c| c.to.port != "events");
        assert!(matches!(g.compile(), Err(CompileError::MissingInput(_))));
        let mut g = baseline_graph(&preset);
        g.connections[0].from.port = "gate".into();
        assert!(matches!(
            g.compile(),
            Err(CompileError::ControlUnitMismatch(_))
        ));
        let mut g = baseline_graph(&preset);
        g.output = "osc".into();
        assert!(matches!(g.compile(), Err(CompileError::InvalidOutput(_))));
        let mut g = baseline_graph(&preset);
        g.lifecycle_envelope = "osc".into();
        assert!(matches!(
            g.compile(),
            Err(CompileError::InvalidLifecycle(_))
        ));
    }
}

#[derive(Clone, Copy, Default)]
struct ModuleSignal {
    audio: f32,
    control: f32,
    frequency: f32,
    gate: f32,
    velocity: f32,
    event: f32,
}
impl ModuleSignal {
    fn get(self, port: OutputPort) -> f32 {
        match port {
            OutputPort::Audio => self.audio,
            OutputPort::Control => self.control,
            OutputPort::Frequency => self.frequency,
            OutputPort::Gate => self.gate,
            OutputPort::Velocity => self.velocity,
            OutputPort::Event => self.event,
        }
    }
}
#[derive(Clone, Copy)]
struct ModuleState {
    phase: f64,
    hz: f32,
    pulse: f32,
    started: bool,
    previous_wave: Wave,
    wave_fade: u32,
    env: crate::dsp::Envelope,
    filter: crate::dsp::filter::TptSvf,
    filter_cutoff: f32,
    filter_q: f32,
    filter_smoothing: f32,
    filter_parameters_started: bool,
    noise: crate::dsp::noise::WhiteNoise,
}
impl Default for ModuleState {
    fn default() -> Self {
        Self {
            phase: 0.,
            hz: 0.,
            pulse: 0.5,
            started: false,
            previous_wave: Wave::Sine,
            wave_fade: 0,
            env: crate::dsp::Envelope::default(),
            filter: crate::dsp::filter::TptSvf::default(),
            filter_cutoff: 0.0,
            filter_q: 0.0,
            filter_smoothing: 0.0,
            filter_parameters_started: false,
            noise: crate::dsp::noise::WhiteNoise::new(1),
        }
    }
}
pub struct GraphInstance {
    graph: std::sync::Arc<CompiledGraph>,
    parameters: Vec<ModuleKind>,
    values: Vec<ModuleSignal>,
    states: Vec<ModuleState>,
    note_frequency: f32,
    velocity: f32,
    gate: f32,
    note_on: bool,
    note_off: bool,
    voice_id: u64,
    nonfinite_values: u64,
}
impl GraphInstance {
    pub fn new(graph: std::sync::Arc<CompiledGraph>, voice_id: u64) -> Self {
        let n = graph.modules.len();
        let parameters = graph.modules.iter().map(|m| m.kind.clone()).collect();
        let mut instance = Self {
            graph,
            parameters,
            values: vec![ModuleSignal::default(); n],
            states: vec![ModuleState::default(); n],
            note_frequency: 440.,
            velocity: 0.,
            gate: 0.,
            note_on: false,
            note_off: false,
            voice_id,
            nonfinite_values: 0,
        };
        instance.reset();
        instance
    }
    pub fn reset(&mut self) {
        self.values.fill(ModuleSignal::default());
        self.states.fill(ModuleState::default());
        for (index, module) in self.graph.modules.iter().enumerate() {
            if let ModuleKind::Noise { seed, .. } = &module.kind {
                self.states[index].noise = crate::dsp::noise::WhiteNoise::new(derive_noise_seed(
                    *seed,
                    &module.id,
                    self.voice_id,
                ));
            }
        }
        self.note_frequency = 440.;
        self.velocity = 0.;
        self.gate = 0.;
        self.note_on = false;
        self.note_off = false;
        self.nonfinite_values = 0;
    }
    fn restore_parameters(&mut self) {
        for (i, module) in self.graph.modules.iter().enumerate() {
            self.parameters[i] = module.kind.clone();
        }
    }
    pub fn note_on(&mut self, hz: f32, velocity: f32) {
        self.note_frequency = hz;
        self.velocity = velocity.clamp(0., 1.);
        self.gate = 1.;
        self.note_on = true;
        self.note_off = false;
        for s in &mut self.states {
            s.started = false;
        }
    }
    pub fn note_off(&mut self) {
        self.gate = 0.;
        self.note_off = true;
        self.note_on = false;
    }
    fn input(&self, module: usize, slot: usize) -> f32 {
        self.graph.inputs[module][slot].map_or(0., |s| self.values[s.module].get(s.port))
    }
    pub fn render_sample(&mut self, sample_rate: f32) -> f32 {
        for &index in &self.graph.order {
            let kind = &self.parameters[index];
            let inputs = self.graph.inputs[index];
            let mut out = ModuleSignal::default();
            match kind {
                ModuleKind::NoteInput => {
                    out.frequency = self.note_frequency;
                    out.gate = self.gate;
                    out.velocity = self.velocity;
                    out.event = if self.note_on || self.note_off {
                        1.
                    } else {
                        0.
                    };
                }
                ModuleKind::Oscillator {
                    waveform,
                    mode,
                    coarse_semitones,
                    fine_cents,
                    pulse_width,
                } => {
                    let base = inputs[0].map_or(self.note_frequency, |src| {
                        self.values[src.module].get(src.port)
                    });
                    let target =
                        base * 2f32.powf((*coarse_semitones as f32 + *fine_cents / 100.) / 12.);
                    let state = &mut self.states[index];
                    if !state.started {
                        state.hz = target;
                        state.pulse = *pulse_width;
                        state.started = true;
                    }
                    state.hz += (target - state.hz) * 0.002;
                    let width = inputs[1]
                        .map_or(*pulse_width, |src| self.values[src.module].get(src.port))
                        .clamp(0.05, 0.95);
                    state.pulse += (width - state.pulse) * 0.001;
                    let dt = (state.hz as f64 / sample_rate as f64).clamp(0., 0.499);
                    let current =
                        crate::dsp::osc(state.phase, *waveform, *mode, dt, state.pulse as f64);
                    out.audio = if state.wave_fade > 0 {
                        let previous = crate::dsp::osc(
                            state.phase,
                            state.previous_wave,
                            *mode,
                            dt,
                            state.pulse as f64,
                        );
                        let t = 1. - state.wave_fade as f32 / (sample_rate * 0.005).max(1.);
                        state.wave_fade -= 1;
                        previous * (1. - t) + current * t
                    } else {
                        current
                    };
                    state.phase = (state.phase + dt).rem_euclid(1.);
                }
                ModuleKind::Adsr {
                    attack,
                    decay,
                    sustain,
                    release,
                } => {
                    let connected = inputs[0].is_some();
                    let state = &mut self.states[index];
                    if connected {
                        if self.note_on {
                            state.env.on()
                        }
                        if self.note_off {
                            state.env.off()
                        }
                    }
                    out.control = state
                        .env
                        .tick(*attack, *decay, *sustain, *release, sample_rate);
                }
                ModuleKind::Constant { value, .. } => out.control = *value,
                ModuleKind::Mixer { gains } => {
                    for (i, gain) in gains.iter().enumerate() {
                        out.audio += self.input(index, i) * *gain;
                    }
                }
                ModuleKind::Amplifier { fixed_gain } => {
                    out.audio = self.input(index, 0) * self.input(index, 1) * *fixed_gain
                }
                ModuleKind::Noise { amplitude, .. } => {
                    out.audio = self.states[index].noise.next_bipolar() * *amplitude;
                }
                ModuleKind::Filter {
                    mode,
                    cutoff_hz,
                    resonance,
                    output_gain,
                } => {
                    let target_cutoff = inputs[1]
                        .map(|src| self.values[src.module].get(src.port))
                        .filter(|value| value.is_finite())
                        .unwrap_or(*cutoff_hz);
                    let target_q = inputs[2]
                        .map(|src| self.values[src.module].get(src.port))
                        .filter(|value| value.is_finite())
                        .unwrap_or(*resonance);
                    let signal = self.input(index, 0);
                    let state = &mut self.states[index];
                    if !state.filter_parameters_started {
                        state.filter_cutoff = *cutoff_hz;
                        state.filter_q = *resonance;
                        state.filter_smoothing = 1.0 - (-1.0 / (sample_rate * 0.005)).exp();
                        state.filter_parameters_started = true;
                    }
                    let dynamic_cutoff = if inputs[1].is_some() {
                        target_cutoff
                    } else {
                        state.filter_cutoff +=
                            (target_cutoff - state.filter_cutoff) * state.filter_smoothing;
                        state.filter_cutoff
                    };
                    let dynamic_q = if inputs[2].is_some() {
                        target_q
                    } else {
                        state.filter_q += (target_q - state.filter_q) * state.filter_smoothing;
                        state.filter_q
                    };
                    let filtered =
                        state
                            .filter
                            .process(signal, dynamic_cutoff, dynamic_q, sample_rate, *mode);
                    out.audio = filtered * *output_gain;
                }
                ModuleKind::ControlScale { scale, offset, .. } => {
                    out.control = self.input(index, 0) * *scale + *offset;
                }
                ModuleKind::ControlMixer { gains, .. } => {
                    for (input, gain) in gains.iter().enumerate() {
                        out.control += self.input(index, input) * *gain;
                    }
                }
                ModuleKind::Output => out.audio = self.input(index, 0),
            }
            if !out.audio.is_finite() {
                out.audio = 0.0;
                self.states[index].filter.reset();
                self.nonfinite_values = self.nonfinite_values.saturating_add(1);
            }
            if !out.control.is_finite() {
                out.control = 0.0;
                self.nonfinite_values = self.nonfinite_values.saturating_add(1);
            }
            self.values[index] = out;
        }
        self.note_on = false;
        self.note_off = false;
        self.values[self.graph.output].audio
    }
    fn take_nonfinite_values(&mut self) -> u64 {
        std::mem::take(&mut self.nonfinite_values)
    }
    pub fn lifecycle_idle(&self) -> bool {
        self.states[self.graph.lifecycle].env.is_idle()
    }
}

fn derive_noise_seed(seed: u64, module_id: &str, voice_id: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ seed ^ voice_id.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for byte in module_id.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    if hash == 0 {
        0x9e37_79b9_7f4a_7c15
    } else {
        hash
    }
}

#[derive(Clone, Copy)]
struct VoiceSlot {
    note: i16,
    held: bool,
    age: u64,
    gate_off: u64,
    last: f32,
    fade_from: f32,
    fade: u32,
}
impl Default for VoiceSlot {
    fn default() -> Self {
        Self {
            note: -1,
            held: false,
            age: 0,
            gate_off: u64::MAX,
            last: 0.,
            fade_from: 0.,
            fade: 0,
        }
    }
}
pub struct GraphEngine {
    sample_rate: f32,
    graph: std::sync::Arc<CompiledGraph>,
    voices: Vec<(VoiceSlot, GraphInstance)>,
    clock: u64,
    age: u64,
    master_gain: f32,
    master_gain_target: f32,
    master_gain_step: f32,
    peak: f32,
    voice_graph_peak: f32,
    instrument_output_peak: f32,
    polyphonic_peak: f32,
    pre_protection_peak: f32,
    sum_squares: f64,
    samples: u64,
    clipping_samples: u64,
    nonfinite_samples: u64,
    parameters: Vec<ScheduledParameter>,
    parameter_cursor: usize,
}
impl GraphEngine {
    pub fn from_graph(
        sample_rate: f32,
        graph: CompiledGraph,
        master_gain: f32,
    ) -> Result<Self, String> {
        if !sample_rate.is_finite()
            || sample_rate < 8000.
            || !master_gain.is_finite()
            || !(0.0..=1.0).contains(&master_gain)
        {
            return Err("invalid graph engine configuration".into());
        }
        let graph = std::sync::Arc::new(graph);
        let mut voices = Vec::with_capacity(MAX_VOICES);
        for voice_id in 0..MAX_VOICES {
            voices.push((
                VoiceSlot::default(),
                GraphInstance::new(graph.clone(), voice_id as u64),
            ))
        }
        let master_gain_step = 1.0 - (-1.0 / (sample_rate * MASTER_SMOOTHING_SECONDS)).exp();
        Ok(Self {
            sample_rate,
            graph,
            voices,
            clock: 0,
            age: 0,
            master_gain,
            master_gain_target: master_gain,
            master_gain_step,
            peak: 0.,
            voice_graph_peak: 0.0,
            instrument_output_peak: 0.0,
            polyphonic_peak: 0.0,
            pre_protection_peak: 0.0,
            sum_squares: 0.0,
            samples: 0,
            clipping_samples: 0,
            nonfinite_samples: 0,
            parameters: Vec::with_capacity(MAX_PARAMETER_EVENTS),
            parameter_cursor: 0,
        })
    }
    pub fn new(sample_rate: f32, preset: crate::Preset) -> Result<Self, String> {
        preset.validate()?;
        let graph = baseline_graph(&preset)
            .compile()
            .map_err(|e| e.to_string())?;
        Self::from_graph(sample_rate, graph, 1.0)
    }
    pub fn sample_clock(&self) -> u64 {
        self.clock
    }
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
    pub fn note_frequency(&self, note: u8) -> f32 {
        440.0 * 2.0_f32.powf((note as f32 - 69.0) / 12.0)
    }
    pub fn held_voices(&self) -> usize {
        self.voices.iter().filter(|(slot, _)| slot.held).count()
    }
    pub fn active_voices(&self) -> usize {
        self.voices
            .iter()
            .filter(|(slot, instance)| slot.note >= 0 && (slot.held || !instance.lifecycle_idle()))
            .count()
    }
    pub fn peak(&self) -> f32 {
        self.peak
    }
    pub fn master_gain(&self) -> f32 {
        self.master_gain
    }
    pub fn master_gain_target(&self) -> f32 {
        self.master_gain_target
    }
    pub fn instrument_gain(&self) -> f32 {
        self.graph.instrument_gain
    }
    pub fn set_master_gain(&mut self, gain: f32) -> Result<(), String> {
        if !gain.is_finite() || !(0.0..=1.0).contains(&gain) {
            return Err("master volume must be finite and in 0..=1".into());
        }
        self.master_gain_target = gain;
        Ok(())
    }
    pub fn output_statistics(&self) -> OutputStatistics {
        let rms = if self.samples == 0 {
            0.0
        } else {
            (self.sum_squares / self.samples as f64).sqrt() as f32
        };
        OutputStatistics {
            samples: self.samples,
            peak: self.peak,
            peak_dbfs: dbfs(self.peak),
            rms,
            rms_dbfs: dbfs(rms),
            pre_protection_peak: self.pre_protection_peak,
            instrument_output_peak: self.instrument_output_peak,
            polyphonic_peak: self.polyphonic_peak,
            voice_graph_peak: self.voice_graph_peak,
            clipping_samples: self.clipping_samples,
            nonfinite_samples: self.nonfinite_samples,
        }
    }
    pub fn compiled_graph(&self) -> &CompiledGraph {
        &self.graph
    }
    pub fn graph_modules(&self) -> &[ModuleDef] {
        &self.graph.modules
    }
    pub fn graph_order(&self) -> &[usize] {
        &self.graph.order
    }
    pub fn graph_connections(&self) -> &[ResolvedConnection] {
        &self.graph.connections
    }
    pub fn graph_memory_per_voice(&self) -> usize {
        self.graph.memory_per_voice
    }
    /// Resolve and validate an update outside rendering; bounded queue stores only compact indices/enums.
    pub fn schedule_parameter(
        &mut self,
        sample: u64,
        module_id: &str,
        update: ParameterUpdate,
    ) -> Result<(), String> {
        if sample < self.clock {
            return Err("parameter event is in the past".into());
        }
        if self.parameters.len() >= MAX_PARAMETER_EVENTS {
            return Err("parameter event capacity exceeded".into());
        }
        let module = self
            .graph
            .modules
            .iter()
            .position(|m| m.id == module_id)
            .ok_or_else(|| format!("unknown module {module_id}"))?;
        let kind = &self.graph.modules[module].kind;
        let valid = match (kind, update) {
            (
                ModuleKind::Oscillator { .. },
                ParameterUpdate::Waveform(_) | ParameterUpdate::OscillatorMode(_),
            ) => true,
            (ModuleKind::Oscillator { .. }, ParameterUpdate::CoarseSemitones(v)) => {
                (-24..=24).contains(&v)
            }
            (ModuleKind::Oscillator { .. }, ParameterUpdate::FineCents(v)) => {
                v.is_finite() && (-100.0..=100.0).contains(&v)
            }
            (ModuleKind::Oscillator { .. }, ParameterUpdate::PulseWidth(v)) => {
                v.is_finite() && (0.05..=0.95).contains(&v)
            }
            (
                ModuleKind::Adsr { .. },
                ParameterUpdate::Attack(v)
                | ParameterUpdate::Decay(v)
                | ParameterUpdate::Release(v),
            ) => v.is_finite() && (0.0..=5.0).contains(&v),
            (ModuleKind::Adsr { .. }, ParameterUpdate::Sustain(v)) => {
                v.is_finite() && (0.0..=1.0).contains(&v)
            }
            (ModuleKind::Constant { .. }, ParameterUpdate::ConstantValue(v)) => v.is_finite(),
            (ModuleKind::Mixer { gains }, ParameterUpdate::MixerGain { input, value }) => {
                value.is_finite() && value.abs() <= 4.0 && (input as usize) < gains.len()
            }
            (ModuleKind::Amplifier { .. }, ParameterUpdate::AmplifierGain(v)) => {
                v.is_finite() && v.abs() <= 4.0
            }
            (ModuleKind::Noise { .. }, ParameterUpdate::NoiseAmplitude(v)) => {
                v.is_finite() && (0.0..=4.0).contains(&v)
            }
            (ModuleKind::Filter { .. }, ParameterUpdate::FilterCutoff(v)) => {
                v.is_finite() && (20.0..=20_000.0).contains(&v)
            }
            (ModuleKind::Filter { .. }, ParameterUpdate::FilterResonance(v)) => {
                v.is_finite() && (0.5..=10.0).contains(&v)
            }
            (ModuleKind::Filter { .. }, ParameterUpdate::FilterOutputGain(v)) => {
                v.is_finite() && (0.0..=4.0).contains(&v)
            }
            (ModuleKind::ControlScale { .. }, ParameterUpdate::ControlScale { scale, offset }) => {
                scale.is_finite()
                    && scale.abs() <= 10_000.0
                    && offset.is_finite()
                    && offset.abs() <= 20_000.0
            }
            (
                ModuleKind::ControlMixer { gains, .. },
                ParameterUpdate::ControlMixerGain { input, value },
            ) => value.is_finite() && value.abs() <= 4.0 && (input as usize) < gains.len(),
            _ => false,
        };
        if !valid {
            return Err(format!("invalid update {update:?} for module {module_id}"));
        }
        let at = self
            .parameters
            .partition_point(|event| event.sample <= sample);
        self.parameters.insert(
            at,
            ScheduledParameter {
                sample,
                module,
                update,
            },
        );
        Ok(())
    }
    pub fn note_on(&mut self, note: u8, gate: Option<u64>) -> Result<(), String> {
        self.note_on_velocity(note, 1.0, gate)
    }
    pub fn note_on_velocity(
        &mut self,
        note: u8,
        velocity: f32,
        gate: Option<u64>,
    ) -> Result<(), String> {
        if note > 127 {
            return Err("MIDI note outside 0..127".into());
        }
        if !velocity.is_finite() || !(0.0..=1.0).contains(&velocity) {
            return Err("velocity must be finite and in 0..=1".into());
        }
        if gate.is_some_and(|frames| self.clock.checked_add(frames).is_none()) {
            return Err("gate deadline overflow".into());
        }
        let idx = self
            .voices
            .iter()
            .position(|(v, _)| v.note == note as i16 && v.held)
            .or_else(|| {
                self.voices
                    .iter()
                    .position(|(v, g)| !v.held && g.lifecycle_idle())
            })
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, g))| !g.lifecycle_idle())
                    .filter(|(_, (v, _))| !v.held)
                    .min_by_key(|(i, (v, _))| (v.age, *i))
                    .map(|(i, _)| i)
            })
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(i, (v, _))| (v.age, *i))
                    .unwrap()
                    .0
            });
        let note_hz = 440. * 2f32.powf((note as f32 - 69.) / 12.);
        let (slot, instance) = &mut self.voices[idx];
        if slot.note >= 0 {
            slot.fade_from = slot.last;
            slot.fade = 64;
        } else {
            slot.fade = 0;
        }
        instance.reset();
        instance.note_on(note_hz, velocity);
        slot.note = note as i16;
        slot.held = true;
        slot.age = self.age;
        self.age += 1;
        slot.gate_off = gate.map_or(u64::MAX, |g| self.clock.saturating_add(g));
        Ok(())
    }
    pub fn note_off(&mut self, note: u8) {
        for (slot, instance) in &mut self.voices {
            if slot.note == note as i16 && slot.held {
                slot.held = false;
                slot.gate_off = u64::MAX;
                instance.note_off()
            }
        }
    }
    pub fn panic(&mut self) {
        for (slot, instance) in &mut self.voices {
            if slot.held {
                slot.held = false;
                slot.gate_off = u64::MAX;
                instance.note_off()
            }
        }
    }
    /// Immediately clears active and releasing voices without rewinding the engine clock.
    /// Use after an outer output fade has reached silence.
    pub fn panic_immediate(&mut self) {
        for (slot, instance) in &mut self.voices {
            *slot = VoiceSlot::default();
            instance.reset();
            instance.restore_parameters();
        }
    }
    pub fn reset(&mut self) {
        self.clock = 0;
        self.age = 0;
        self.peak = 0.;
        self.voice_graph_peak = 0.0;
        self.instrument_output_peak = 0.0;
        self.polyphonic_peak = 0.0;
        self.pre_protection_peak = 0.0;
        self.sum_squares = 0.0;
        self.samples = 0;
        self.clipping_samples = 0;
        self.nonfinite_samples = 0;
        self.parameter_cursor = 0;
        for (slot, instance) in &mut self.voices {
            *slot = VoiceSlot::default();
            instance.reset();
            instance.restore_parameters();
        }
    }
    pub fn render(&mut self, out: &mut [f32]) -> Result<(), &'static str> {
        if !out.len().is_multiple_of(2) {
            return Err("render buffer must contain interleaved stereo frames");
        }
        for frame in out.as_chunks_mut::<2>().0 {
            while self.parameter_cursor < self.parameters.len()
                && self.parameters[self.parameter_cursor].sample <= self.clock
            {
                let event = self.parameters[self.parameter_cursor];
                for (_, instance) in &mut self.voices {
                    instance.apply_parameter(event.module, event.update, self.sample_rate)
                }
                self.parameter_cursor += 1;
            }
            let mut sum = 0.;
            for (slot, instance) in &mut self.voices {
                if slot.gate_off != u64::MAX && self.clock >= slot.gate_off {
                    slot.held = false;
                    slot.gate_off = u64::MAX;
                    instance.note_off()
                }
                if instance.lifecycle_idle() && !slot.held {
                    continue;
                }
                let mut s = instance.render_sample(self.sample_rate);
                self.nonfinite_samples = self
                    .nonfinite_samples
                    .saturating_add(instance.take_nonfinite_values().saturating_mul(2));
                if !s.is_finite() {
                    self.nonfinite_samples = self.nonfinite_samples.saturating_add(2);
                    s = 0.
                }
                self.voice_graph_peak = self.voice_graph_peak.max(s.abs());
                s *= self.graph.instrument_gain;
                self.instrument_output_peak = self.instrument_output_peak.max(s.abs());
                if slot.fade > 0 {
                    let t = 1. - slot.fade as f32 / 64.;
                    s = slot.fade_from * (1. - t) + s * t;
                    slot.fade -= 1
                }
                slot.last = s;
                sum += s;
            }
            self.polyphonic_peak = self.polyphonic_peak.max(sum.abs());
            self.master_gain +=
                (self.master_gain_target - self.master_gain) * self.master_gain_step;
            let mut pre_protection = sum * self.master_gain;
            if !pre_protection.is_finite() {
                self.nonfinite_samples = self.nonfinite_samples.saturating_add(2);
                pre_protection = 0.0;
            }
            self.pre_protection_peak = self.pre_protection_peak.max(pre_protection.abs());
            if pre_protection.abs() > OUTPUT_CEILING {
                self.clipping_samples = self.clipping_samples.saturating_add(2);
            }
            let y = pre_protection.clamp(-OUTPUT_CEILING, OUTPUT_CEILING);
            self.peak = self.peak.max(y.abs());
            self.sum_squares += y as f64 * y as f64 * 2.0;
            self.samples = self.samples.saturating_add(2);
            frame[0] = y;
            frame[1] = y;
            self.clock = self.clock.checked_add(1).ok_or("sample clock overflow")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ParameterUpdate {
    Waveform(Wave),
    OscillatorMode(OscMode),
    CoarseSemitones(i32),
    FineCents(f32),
    PulseWidth(f32),
    Attack(f32),
    Decay(f32),
    Sustain(f32),
    Release(f32),
    ConstantValue(f32),
    MixerGain { input: u8, value: f32 },
    AmplifierGain(f32),
    NoiseAmplitude(f32),
    FilterCutoff(f32),
    FilterResonance(f32),
    FilterOutputGain(f32),
    ControlScale { scale: f32, offset: f32 },
    ControlMixerGain { input: u8, value: f32 },
}
#[derive(Clone, Copy)]
struct ScheduledParameter {
    sample: u64,
    module: usize,
    update: ParameterUpdate,
}
pub const MAX_PARAMETER_EVENTS: usize = 256;
const OUTPUT_CEILING: f32 = 0.95;
const MASTER_SMOOTHING_SECONDS: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutputStatistics {
    /// Number of individual channel samples in the measurement interval.
    pub samples: u64,
    pub peak: f32,
    pub peak_dbfs: f32,
    pub rms: f32,
    pub rms_dbfs: f32,
    pub pre_protection_peak: f32,
    pub instrument_output_peak: f32,
    pub polyphonic_peak: f32,
    pub voice_graph_peak: f32,
    /// Clipped channel samples; both duplicated output channels are counted.
    pub clipping_samples: u64,
    /// Non-finite internal or master-output channel samples replaced with silence.
    pub nonfinite_samples: u64,
}
fn dbfs(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * amplitude.log10()
    }
}
impl GraphInstance {
    fn apply_parameter(&mut self, module: usize, update: ParameterUpdate, sample_rate: f32) {
        let kind = &mut self.parameters[module];
        match (kind, update) {
            (ModuleKind::Oscillator { waveform, .. }, ParameterUpdate::Waveform(value)) => {
                let state = &mut self.states[module];
                state.previous_wave = *waveform;
                state.wave_fade = (sample_rate * 0.005) as u32;
                *waveform = value
            }
            (ModuleKind::Oscillator { mode, .. }, ParameterUpdate::OscillatorMode(value)) => {
                *mode = value
            }
            (
                ModuleKind::Oscillator {
                    coarse_semitones, ..
                },
                ParameterUpdate::CoarseSemitones(value),
            ) => *coarse_semitones = value,
            (ModuleKind::Oscillator { fine_cents, .. }, ParameterUpdate::FineCents(value)) => {
                *fine_cents = value
            }
            (ModuleKind::Oscillator { pulse_width, .. }, ParameterUpdate::PulseWidth(value)) => {
                *pulse_width = value
            }
            (ModuleKind::Adsr { attack, .. }, ParameterUpdate::Attack(value)) => *attack = value,
            (ModuleKind::Adsr { decay, .. }, ParameterUpdate::Decay(value)) => *decay = value,
            (ModuleKind::Adsr { sustain, .. }, ParameterUpdate::Sustain(value)) => *sustain = value,
            (ModuleKind::Adsr { release, .. }, ParameterUpdate::Release(value)) => *release = value,
            (ModuleKind::Constant { value, .. }, ParameterUpdate::ConstantValue(next)) => {
                *value = next
            }
            (ModuleKind::Mixer { gains }, ParameterUpdate::MixerGain { input, value }) => {
                gains[input as usize] = value
            }
            (ModuleKind::Amplifier { fixed_gain }, ParameterUpdate::AmplifierGain(value)) => {
                *fixed_gain = value
            }
            (ModuleKind::Noise { amplitude, .. }, ParameterUpdate::NoiseAmplitude(value)) => {
                *amplitude = value
            }
            (ModuleKind::Filter { cutoff_hz, .. }, ParameterUpdate::FilterCutoff(value)) => {
                *cutoff_hz = value
            }
            (ModuleKind::Filter { resonance, .. }, ParameterUpdate::FilterResonance(value)) => {
                *resonance = value
            }
            (ModuleKind::Filter { output_gain, .. }, ParameterUpdate::FilterOutputGain(value)) => {
                *output_gain = value
            }
            (
                ModuleKind::ControlScale { scale, offset, .. },
                ParameterUpdate::ControlScale {
                    scale: next_scale,
                    offset: next_offset,
                },
            ) => {
                *scale = next_scale;
                *offset = next_offset;
            }
            (
                ModuleKind::ControlMixer { gains, .. },
                ParameterUpdate::ControlMixerGain { input, value },
            ) => gains[input as usize] = value,
            _ => {}
        }
    }
}

#[cfg(test)]
mod runtime_tests {
    use super::*;
    #[test]
    fn all_references_compile_and_render() {
        for (name, definition) in reference_instruments(&crate::Preset::default()) {
            let compiled = definition
                .compile()
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let mut engine = GraphEngine::from_graph(48000., compiled, 1.).unwrap();
            engine.note_on(57, Some(24000)).unwrap();
            let mut audio = vec![0.; 512];
            engine.render(&mut audio).unwrap();
            assert!(audio.iter().all(|x| x.is_finite() && x.abs() <= 0.95));
            assert!(engine.peak() > 0.0, "{name} silent");
        }
    }
    #[test]
    fn oscillator_instances_are_independent_and_pitch_starts_directly() {
        let graph = baseline_graph(&crate::Preset::default()).compile().unwrap();
        let mut engine = GraphEngine::from_graph(48000., graph, 1.).unwrap();
        engine.note_on(69, None).unwrap();
        engine.note_on(57, None).unwrap();
        let mut audio = [0.; 2];
        engine.render(&mut audio).unwrap();
        let phases: Vec<_> = engine
            .voices
            .iter()
            .filter(|(s, _)| s.held)
            .map(|(_, i)| i.states.iter().find(|_| true).map(|s| s.phase))
            .collect();
        assert_eq!(phases.len(), 2);
        let osc_index = engine
            .graph
            .modules
            .iter()
            .position(|m| m.id == "osc")
            .unwrap();
        let hz: Vec<_> = engine
            .voices
            .iter()
            .filter(|(s, _)| s.held)
            .map(|(_, i)| i.states[osc_index].hz)
            .collect();
        assert!((hz[0] - 440.).abs() < 0.01);
        assert!((hz[1] - 220.).abs() < 0.01);
    }
    #[test]
    fn sample_timed_parameter_updates_apply_to_all_voices() {
        let graph = reference_instruments(&crate::Preset::default())
            .into_iter()
            .find(|(n, _)| *n == "twin")
            .unwrap()
            .1
            .compile()
            .unwrap();
        let mut e = GraphEngine::from_graph(48000., graph, 1.).unwrap();
        e.schedule_parameter(8, "a", ParameterUpdate::FineCents(4.))
            .unwrap();
        assert!(
            e.schedule_parameter(10, "a", ParameterUpdate::PulseWidth(2.))
                .is_err()
        );
        e.note_on(60, None).unwrap();
        let mut audio = [0.; 32];
        e.render(&mut audio).unwrap();
        let ix = e.graph.modules.iter().position(|m| m.id == "a").unwrap();
        assert!(e.voices.iter().all(|(_,v)|matches!(v.parameters[ix],ModuleKind::Oscillator{fine_cents,..}if fine_cents==4.)));
    }

    #[test]
    fn reset_reproduces_initial_render_and_resource_limits_are_enforced() {
        let preset = crate::Preset::default();
        let graph = baseline_graph(&preset).compile().unwrap();
        let mut engine = GraphEngine::from_graph(48000., graph, 1.).unwrap();
        engine.note_on(69, None).unwrap();
        let mut first = [0.; 512];
        engine.render(&mut first).unwrap();
        engine.reset();
        engine.note_on(69, None).unwrap();
        let mut repeated = [0.; 512];
        engine.render(&mut repeated).unwrap();
        assert_eq!(first, repeated);

        let oversized = GraphDef {
            modules: (0..=MAX_MODULES)
                .map(|n| ModuleDef {
                    id: format!("m{n}"),
                    kind: ModuleKind::NoteInput,
                })
                .collect(),
            connections: Vec::new(),
            output: "out".into(),
            lifecycle_envelope: "env".into(),
            instrument_gain: 1.0,
        };
        assert!(matches!(
            oversized.compile(),
            Err(CompileError::ResourceLimit(_))
        ));
    }

    #[test]
    fn control_scale_and_mixer_compute_typed_affine_signal() {
        let preset = crate::Preset::default();
        let graph = reference_instruments(&preset)
            .into_iter()
            .find(|(name, _)| *name == "acid-wire")
            .unwrap()
            .1
            .compile()
            .unwrap();
        let mut instance = GraphInstance::new(std::sync::Arc::new(graph), 0);
        instance.note_on(440.0, 1.0);
        let _ = instance.render_sample(48_000.0);
        let scale = instance
            .graph
            .modules
            .iter()
            .position(|m| m.id == "cutoff")
            .unwrap();
        let mixer = instance
            .graph
            .modules
            .iter()
            .position(|m| m.id == "cutoff-mix")
            .unwrap();
        assert!((instance.values[scale].control - 31.25).abs() < 0.001);
        assert!((instance.values[mixer].control - 271.25).abs() < 0.001);

        let mut invalid = reference_instruments(&preset)
            .into_iter()
            .find(|(name, _)| *name == "acid-wire")
            .unwrap()
            .1;
        let scale = invalid
            .modules
            .iter_mut()
            .find(|m| m.id == "cutoff")
            .unwrap();
        if let ModuleKind::ControlScale { input_unit, .. } = &mut scale.kind {
            *input_unit = ControlUnit::Hertz;
        }
        assert!(matches!(
            invalid.compile(),
            Err(CompileError::ControlUnitMismatch(_))
        ));

        let definition = reference_instruments(&preset)
            .into_iter()
            .find(|(name, _)| *name == "acid-wire")
            .unwrap()
            .1
            .compile()
            .unwrap();
        let mut inverted = GraphInstance::new(std::sync::Arc::new(definition), 0);
        let scale = inverted
            .graph
            .modules
            .iter()
            .position(|m| m.id == "cutoff")
            .unwrap();
        inverted.parameters[scale] = ModuleKind::ControlScale {
            scale: -1000.0,
            offset: 2000.0,
            input_unit: ControlUnit::Normalized,
            output_unit: ControlUnit::Hertz,
        };
        inverted.note_on(440.0, 1.0);
        let _ = inverted.render_sample(48_000.0);
        assert!((inverted.values[scale].control - 1989.5833).abs() < 0.01);
    }

    #[test]
    fn new_module_parameters_are_checked_at_compile_time() {
        let preset = crate::Preset::default();
        let mut graph = reference_instruments(&preset)
            .into_iter()
            .find(|(name, _)| *name == "deep-current")
            .unwrap()
            .1;
        let filter = graph
            .modules
            .iter_mut()
            .find(|module| module.id == "filter")
            .unwrap();
        if let ModuleKind::Filter { cutoff_hz, .. } = &mut filter.kind {
            *cutoff_hz = 10.0;
        }
        assert!(matches!(
            graph.compile(),
            Err(CompileError::InvalidParameter(_))
        ));

        let mut graph = reference_instruments(&preset)
            .into_iter()
            .find(|(name, _)| *name == "acid-wire")
            .unwrap()
            .1;
        let mixer = graph
            .modules
            .iter_mut()
            .find(|module| module.id == "cutoff-mix")
            .unwrap();
        if let ModuleKind::ControlMixer { gains, .. } = &mut mixer.kind {
            gains.pop();
        }
        assert!(matches!(
            graph.compile(),
            Err(CompileError::InvalidParameter(_))
        ));
    }

    #[test]
    fn preset_gain_maps_to_instrument_gain_and_master_volume_is_separate() {
        let preset = crate::Preset::default();
        let compiled = baseline_graph(&preset).compile().unwrap();
        assert!((compiled.instrument_gain() - preset.gain * 0.84).abs() < f32::EPSILON);
        assert!(matches!(
            compiled
                .modules
                .iter()
                .find(|module| module.id == "amp")
                .unwrap()
                .kind,
            ModuleKind::Amplifier { fixed_gain: 1.0 }
        ));
        let mut full = GraphEngine::from_graph(48_000.0, compiled.clone(), 0.8).unwrap();
        let mut half = GraphEngine::from_graph(48_000.0, compiled, 0.4).unwrap();
        assert!(
            GraphEngine::from_graph(48_000.0, baseline_graph(&preset).compile().unwrap(), 1.01)
                .is_err()
        );
        assert!(full.set_master_gain(f32::NAN).is_err());
        assert_eq!(full.master_gain_target(), 0.8);
        full.note_on(69, None).unwrap();
        half.note_on(69, None).unwrap();
        let mut full_audio = [0.0; 2048];
        let mut half_audio = [0.0; 2048];
        full.render(&mut full_audio).unwrap();
        half.render(&mut half_audio).unwrap();
        for (a, b) in full_audio.iter().zip(half_audio) {
            assert!((a * 0.5 - b).abs() < 1e-6);
        }
    }

    #[test]
    fn calibrated_baseline_single_and_chord_report_unclipped_levels() {
        let preset = crate::Preset::default();
        let mut single = GraphEngine::new(48_000.0, preset.clone()).unwrap();
        single.note_on(69, None).unwrap();
        let mut audio = vec![0.0; 48_000 * 2];
        single.render(&mut audio).unwrap();
        let stats = single.output_statistics();
        assert!((-18.0..=-12.0).contains(&stats.peak_dbfs));
        assert_eq!(stats.clipping_samples, 0);
        assert_eq!(stats.nonfinite_samples, 0);
        assert!(stats.voice_graph_peak > stats.instrument_output_peak);
        assert_eq!(stats.samples, audio.len() as u64);
        let measured_rms =
            (audio.iter().map(|x| (x * x) as f64).sum::<f64>() / audio.len() as f64).sqrt() as f32;
        assert!((stats.rms - measured_rms).abs() < 1e-6);

        let mut chord = GraphEngine::new(48_000.0, preset).unwrap();
        for note in [60, 64, 67, 72] {
            chord.note_on(note, None).unwrap();
        }
        chord.render(&mut audio).unwrap();
        let chord_stats = chord.output_statistics();
        assert!((-12.0..=-6.0).contains(&chord_stats.peak_dbfs));
        assert_eq!(chord_stats.clipping_samples, 0);
        assert!(
            audio
                .iter()
                .all(|sample| sample.is_finite() && sample.abs() <= OUTPUT_CEILING)
        );
    }

    #[test]
    fn master_gain_changes_smoothly() {
        let mut engine = GraphEngine::new(48_000.0, crate::Preset::default()).unwrap();
        engine.note_on(69, None).unwrap();
        let mut initial = [0.0; 1024];
        engine.render(&mut initial).unwrap();
        engine.set_master_gain(0.0).unwrap();
        let mut fade = vec![0.0; 48_000 * 2];
        engine.render(&mut fade).unwrap();
        let first = (fade[..1024]
            .iter()
            .map(|sample| (*sample as f64).powi(2))
            .sum::<f64>()
            / 1024.0)
            .sqrt();
        let last = (fade[fade.len() - 1024..]
            .iter()
            .map(|sample| (*sample as f64).powi(2))
            .sum::<f64>()
            / 1024.0)
            .sqrt();
        assert!(first > 0.01);
        assert!(last < first * 0.01);
    }

    #[test]
    fn output_limiter_reports_clipping_and_sanitizes_nonfinite_graph_values() {
        let preset = crate::Preset::default();
        let mut graph = baseline_graph(&preset);
        graph.instrument_gain = 4.0;
        let mut engine = GraphEngine::from_graph(48_000.0, graph.compile().unwrap(), 1.0).unwrap();
        engine.note_on(69, None).unwrap();
        let mut audio = [0.0; 4096];
        engine.render(&mut audio).unwrap();
        let stats = engine.output_statistics();
        assert!(stats.pre_protection_peak > OUTPUT_CEILING);
        assert!(stats.clipping_samples > 0);
        assert!(
            audio
                .iter()
                .all(|sample| sample.is_finite() && sample.abs() <= OUTPUT_CEILING)
        );

        let mut nonfinite = GraphEngine::new(48_000.0, preset).unwrap();
        let amp = nonfinite
            .graph
            .modules
            .iter()
            .position(|module| module.id == "amp")
            .unwrap();
        nonfinite.voices[0].1.parameters[amp] = ModuleKind::Amplifier {
            fixed_gain: f32::INFINITY,
        };
        nonfinite.note_on(69, None).unwrap();
        nonfinite.render(&mut audio).unwrap();
        assert!(audio.iter().all(|sample| sample.is_finite()));
        assert!(nonfinite.output_statistics().nonfinite_samples > 0);
    }

    #[test]
    fn baseline_signal_stages_are_calibrated_and_finite() {
        let definition = baseline_graph(&crate::Preset::default());
        let instrument_gain = definition.instrument_gain;
        let mut instance =
            GraphInstance::new(std::sync::Arc::new(definition.compile().unwrap()), 0);
        instance.note_on(440.0, 1.0);
        let oscillator = instance
            .graph
            .modules
            .iter()
            .position(|m| m.id == "osc")
            .unwrap();
        let amplifier = instance
            .graph
            .modules
            .iter()
            .position(|m| m.id == "amp")
            .unwrap();
        let mut oscillator_peak = 0.0_f32;
        let mut voice_peak = 0.0_f32;
        for _ in 0..48_000 {
            instance.render_sample(48_000.0);
            oscillator_peak = oscillator_peak.max(instance.values[oscillator].audio.abs());
            voice_peak = voice_peak.max(instance.values[amplifier].audio.abs());
        }
        assert!(oscillator_peak > 0.99 && oscillator_peak <= 1.0);
        assert!(voice_peak > 0.99 && voice_peak <= 1.0);
        println!(
            "baseline stages: oscillator={oscillator_peak:.5}, voice graph={voice_peak:.5}, instrument voice={:.5}, master unity",
            voice_peak * instrument_gain
        );
    }

    #[test]
    fn deep_current_mixer_filter_and_voice_stages_are_measured() {
        let definition = reference_instruments(&crate::Preset::default())
            .into_iter()
            .find(|(name, _)| *name == "deep-current")
            .unwrap()
            .1;
        let gain = definition.instrument_gain;
        let mut instance =
            GraphInstance::new(std::sync::Arc::new(definition.compile().unwrap()), 0);
        instance.note_on(65.4064, 1.0);
        let index = |name: &str| {
            instance
                .graph
                .modules
                .iter()
                .position(|m| m.id == name)
                .unwrap()
        };
        let saw = index("saw");
        let sub = index("sub");
        let mixer = index("mix");
        let filter = index("filter");
        let amp = index("amp");
        let mut peaks = [0.0_f32; 5];
        for _ in 0..48_000 {
            instance.render_sample(48_000.0);
            for (slot, module) in [saw, sub, mixer, filter, amp].into_iter().enumerate() {
                peaks[slot] = peaks[slot].max(instance.values[module].audio.abs());
            }
        }
        assert!(peaks.iter().all(|peak| peak.is_finite() && *peak > 0.0));
        println!(
            "deep-current stages: saw={:.5}, sub={:.5}, mixer={:.5}, filter={:.5}, voice graph={:.5}, instrument voice={:.5}",
            peaks[0],
            peaks[1],
            peaks[2],
            peaks[3],
            peaks[4],
            peaks[4] * gain
        );
    }

    #[test]
    fn noise_voices_are_independent_and_reset_reproduces_the_same_streams() {
        let graph = reference_instruments(&crate::Preset::default())
            .into_iter()
            .find(|(name, _)| *name == "dust")
            .unwrap()
            .1
            .compile()
            .unwrap();
        let mut engine = GraphEngine::from_graph(48_000.0, graph, 1.0).unwrap();
        engine.note_on(60, None).unwrap();
        engine.note_on(64, None).unwrap();
        let mut first = [0.0; 512];
        engine.render(&mut first).unwrap();
        let noise = engine
            .graph
            .modules
            .iter()
            .position(|m| m.id == "noise")
            .unwrap();
        let outputs = engine
            .voices
            .iter()
            .filter(|(slot, _)| slot.held)
            .map(|(_, instance)| instance.values[noise].audio)
            .collect::<Vec<_>>();
        assert_eq!(outputs.len(), 2);
        assert_ne!(outputs[0], outputs[1]);

        engine.reset();
        engine.note_on(60, None).unwrap();
        engine.note_on(64, None).unwrap();
        let mut repeated = [0.0; 512];
        engine.render(&mut repeated).unwrap();
        assert_eq!(first, repeated);
    }
}
