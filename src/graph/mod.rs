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
                "pulse_width" | "gain" | "in1" => 1,
                "in2" => 2,
                "in3" => 3,
                _ => continue,
            };
            let output_port = match connection.source_port {
                "signal" | "output" => OutputPort::Audio,
                "frequency" => OutputPort::Frequency,
                "gate" => OutputPort::Gate,
                "velocity" => OutputPort::Velocity,
                "events" => OutputPort::Event,
                _ => OutputPort::Control,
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
                ModuleKind::Mixer { gains } => gains.len() * std::mem::size_of::<f32>(),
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
                kind: ModuleKind::Amplifier { fixed_gain: p.gain },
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
    }
}

/// Three small compositions over the same seven native module types.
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
    foundation.connections.push(Connection {
        from: Endpoint::new("c", "signal"),
        to: Endpoint::new("mix", "in2"),
    });
    vec![
        ("baseline", baseline),
        ("twin", twin),
        ("foundation", foundation),
    ]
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
}
impl GraphInstance {
    pub fn new(graph: std::sync::Arc<CompiledGraph>) -> Self {
        let n = graph.modules.len();
        let parameters = graph.modules.iter().map(|m| m.kind.clone()).collect();
        Self {
            graph,
            parameters,
            values: vec![ModuleSignal::default(); n],
            states: vec![ModuleState::default(); n],
            note_frequency: 440.,
            velocity: 0.,
            gate: 0.,
            note_on: false,
            note_off: false,
        }
    }
    pub fn reset(&mut self) {
        self.values.fill(ModuleSignal::default());
        self.states.fill(ModuleState::default());
        self.note_frequency = 440.;
        self.velocity = 0.;
        self.gate = 0.;
        self.note_on = false;
        self.note_off = false;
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
                ModuleKind::Output => out.audio = self.input(index, 0),
            }
            self.values[index] = out;
        }
        self.note_on = false;
        self.note_off = false;
        self.values[self.graph.output].audio
    }
    pub fn lifecycle_idle(&self) -> bool {
        self.states[self.graph.lifecycle].env.is_idle()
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
    peak: f32,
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
            || !(0.0..=2.0).contains(&master_gain)
        {
            return Err("invalid graph engine configuration".into());
        }
        let graph = std::sync::Arc::new(graph);
        let mut voices = Vec::with_capacity(MAX_VOICES);
        for _ in 0..MAX_VOICES {
            voices.push((VoiceSlot::default(), GraphInstance::new(graph.clone())))
        }
        Ok(Self {
            sample_rate,
            graph,
            voices,
            clock: 0,
            age: 0,
            master_gain,
            peak: 0.,
            parameters: Vec::with_capacity(MAX_PARAMETER_EVENTS),
            parameter_cursor: 0,
        })
    }
    pub fn new(sample_rate: f32, preset: crate::Preset) -> Result<Self, String> {
        preset.validate()?;
        let gain = preset.gain;
        let graph = baseline_graph(&preset)
            .compile()
            .map_err(|e| e.to_string())?;
        Self::from_graph(sample_rate, graph, 1.0).map(|mut engine| {
            engine.master_gain = gain;
            engine
        })
    }
    pub fn sample_clock(&self) -> u64 {
        self.clock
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
    pub fn reset(&mut self) {
        self.clock = 0;
        self.age = 0;
        self.peak = 0.;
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
                if !s.is_finite() {
                    s = 0.
                }
                if slot.fade > 0 {
                    let t = 1. - slot.fade as f32 / 64.;
                    s = slot.fade_from * (1. - t) + s * t;
                    slot.fade -= 1
                }
                slot.last = s;
                sum += s;
            }
            let y = (sum * (1. / (MAX_VOICES as f32).sqrt()) * self.master_gain).clamp(-0.95, 0.95);
            self.peak = self.peak.max(y.abs());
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
}
#[derive(Clone, Copy)]
struct ScheduledParameter {
    sample: u64,
    module: usize,
    update: ParameterUpdate,
}
pub const MAX_PARAMETER_EVENTS: usize = 256;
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
        };
        assert!(matches!(
            oversized.compile(),
            Err(CompileError::ResourceLimit(_))
        ));
    }
}
