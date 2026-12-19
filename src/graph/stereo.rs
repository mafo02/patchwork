//! Prepared instrument-level stereo processing graphs.
use crate::dsp::modulation::{Lfo, LfoPolarity, LfoWaveform};
use std::collections::{BTreeSet, HashMap};

pub const MAX_STEREO_MODULES: usize = 64;
pub const MAX_STEREO_CONNECTIONS: usize = 128;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlUnit {
    Unitless,
    Bipolar,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StereoPort {
    Stereo,
    Control(ControlUnit),
}
#[derive(Clone, Debug)]
pub enum StereoModuleKind {
    Input,
    Output,
    Gain {
        gain: f32,
    },
    Balance {
        position: f32,
    },
    Mixer {
        gains: Vec<f32>,
    },
    Constant {
        value: f32,
        unit: ControlUnit,
    },
    Lfo {
        rate_hz: f32,
        waveform: LfoWaveform,
        polarity: LfoPolarity,
    },
    ControlScale {
        scale: f32,
        offset: f32,
        unit: ControlUnit,
    },
}
#[derive(Clone, Debug)]
pub struct StereoModule {
    pub id: String,
    pub kind: StereoModuleKind,
}
#[derive(Clone, Debug)]
pub struct StereoConnection {
    pub from: String,
    pub to: String,
    pub input: u8,
}
#[derive(Clone, Debug, Default)]
pub struct StereoGraphDef {
    pub modules: Vec<StereoModule>,
    pub connections: Vec<StereoConnection>,
    pub input: String,
    pub output: String,
}
impl StereoGraphDef {
    pub fn compile(&self, sample_rate: f32) -> Result<CompiledStereoGraph, String> {
        if !sample_rate.is_finite() || !(8000.0..=384000.0).contains(&sample_rate) {
            return Err("invalid stereo graph sample rate".into());
        }
        if self.modules.is_empty()
            || self.modules.len() > MAX_STEREO_MODULES
            || self.connections.len() > MAX_STEREO_CONNECTIONS
        {
            return Err("stereo graph capacity exceeded".into());
        }
        let mut ids = HashMap::with_capacity(self.modules.len());
        for (i, m) in self.modules.iter().enumerate() {
            if m.id.is_empty() || ids.insert(m.id.as_str(), i).is_some() {
                return Err("stereo graph module identifiers must be unique and nonempty".into());
            }
            match m.kind {
                StereoModuleKind::Gain { gain }
                    if !gain.is_finite() || !(0.0..=4.0).contains(&gain) =>
                {
                    return Err(format!("invalid stereo gain in {}", m.id));
                }
                StereoModuleKind::Balance { position }
                    if !position.is_finite() || !(-1.0..=1.0).contains(&position) =>
                {
                    return Err(format!("invalid stereo balance in {}", m.id));
                }
                StereoModuleKind::Mixer { ref gains }
                    if !(2..=4).contains(&gains.len())
                        || gains
                            .iter()
                            .any(|g| !g.is_finite() || !(-4.0..=4.0).contains(g)) =>
                {
                    return Err(format!("invalid stereo mixer in {}", m.id));
                }
                StereoModuleKind::Constant { value, .. } if !value.is_finite() => {
                    return Err(format!("invalid control constant in {}", m.id));
                }
                StereoModuleKind::Lfo { rate_hz, .. }
                    if !rate_hz.is_finite() || !(0.001..=20.0).contains(&rate_hz) =>
                {
                    return Err(format!("invalid LFO rate in {}", m.id));
                }
                StereoModuleKind::ControlScale { scale, offset, .. }
                    if !scale.is_finite()
                        || !offset.is_finite()
                        || scale.abs() > 8.0
                        || offset.abs() > 8.0 =>
                {
                    return Err(format!("invalid control scale in {}", m.id));
                }
                _ => {}
            }
        }
        let input = *ids
            .get(self.input.as_str())
            .ok_or("stereo input designation is missing")?;
        let output = *ids
            .get(self.output.as_str())
            .ok_or("stereo output designation is missing")?;
        if !matches!(self.modules[input].kind, StereoModuleKind::Input)
            || !matches!(self.modules[output].kind, StereoModuleKind::Output)
        {
            return Err("stereo input/output designation has wrong module kind".into());
        }
        if self
            .modules
            .iter()
            .filter(|m| matches!(m.kind, StereoModuleKind::Input))
            .count()
            != 1
            || self
                .modules
                .iter()
                .filter(|m| matches!(m.kind, StereoModuleKind::Output))
                .count()
                != 1
        {
            return Err("stereo graph requires exactly one input and output".into());
        }
        let mut ins = vec![Vec::<(usize, usize)>::new(); self.modules.len()];
        let mut indegree = vec![0usize; self.modules.len()];
        let mut edges = vec![Vec::new(); self.modules.len()];
        for c in &self.connections {
            let a = *ids
                .get(c.from.as_str())
                .ok_or("stereo connection source is missing")?;
            let b = *ids
                .get(c.to.as_str())
                .ok_or("stereo connection destination is missing")?;
            if matches!(self.modules[a].kind, StereoModuleKind::Output)
                || matches!(self.modules[b].kind, StereoModuleKind::Input)
            {
                return Err("invalid stereo connection direction".into());
            }
            let src = out_type(&self.modules[a].kind);
            let expected = in_type(&self.modules[b].kind, c.input)?;
            if src != expected {
                return Err("stereo graph connection type or control unit mismatch".into());
            }
            if ins[b].iter().any(|&(port, _)| port == c.input as usize) {
                return Err("stereo graph input has implicit fan-in; use a mixer".into());
            }
            ins[b].push((c.input as usize, a));
            edges[a].push(b);
            indegree[b] += 1;
        }
        for (i, m) in self.modules.iter().enumerate() {
            let valid = match m.kind {
                StereoModuleKind::Input
                | StereoModuleKind::Constant { .. }
                | StereoModuleKind::Lfo { .. } => ins[i].is_empty(),
                StereoModuleKind::Gain { .. } | StereoModuleKind::Balance { .. } => {
                    ins[i].len() == 1 || ins[i].len() == 2
                }
                StereoModuleKind::Output | StereoModuleKind::ControlScale { .. } => {
                    ins[i].len() == 1
                }
                StereoModuleKind::Mixer { ref gains } => ins[i].len() == gains.len(),
            };
            if !valid {
                return Err(format!("missing or unexpected input for {}", m.id));
            }
            ins[i].sort_unstable_by_key(|&(port, _)| port);
        }
        let mut ready: BTreeSet<usize> = (0..self.modules.len())
            .filter(|&i| indegree[i] == 0)
            .collect();
        let mut order = Vec::with_capacity(self.modules.len());
        while let Some(&i) = ready.iter().next() {
            ready.remove(&i);
            order.push(i);
            for &j in &edges[i] {
                indegree[j] -= 1;
                if indegree[j] == 0 {
                    ready.insert(j);
                }
            }
        }
        if order.len() != self.modules.len() {
            return Err("stereo graph contains a cycle".into());
        }
        Ok(CompiledStereoGraph {
            modules: self.modules.clone(),
            connections: self.connections.clone(),
            inputs: ins,
            order,
            output,
            sample_rate,
        })
    }
}
fn out_type(k: &StereoModuleKind) -> StereoPort {
    match k {
        StereoModuleKind::Input
        | StereoModuleKind::Gain { .. }
        | StereoModuleKind::Balance { .. }
        | StereoModuleKind::Mixer { .. }
        | StereoModuleKind::Output => StereoPort::Stereo,
        StereoModuleKind::Constant { unit, .. } => StereoPort::Control(*unit),
        StereoModuleKind::Lfo { polarity, .. } => {
            StereoPort::Control(if *polarity == LfoPolarity::Bipolar {
                ControlUnit::Bipolar
            } else {
                ControlUnit::Unitless
            })
        }
        StereoModuleKind::ControlScale { unit, .. } => StereoPort::Control(*unit),
    }
}
fn in_type(k: &StereoModuleKind, p: u8) -> Result<StereoPort, String> {
    match k {
        StereoModuleKind::Gain { .. } if p == 0 => Ok(StereoPort::Stereo),
        StereoModuleKind::Gain { .. } if p == 1 => Ok(StereoPort::Control(ControlUnit::Unitless)),
        StereoModuleKind::Balance { .. } if p == 0 => Ok(StereoPort::Stereo),
        StereoModuleKind::Balance { .. } if p == 1 => Ok(StereoPort::Control(ControlUnit::Bipolar)),
        StereoModuleKind::Mixer { gains } if (p as usize) < gains.len() => Ok(StereoPort::Stereo),
        StereoModuleKind::Output if p == 0 => Ok(StereoPort::Stereo),
        StereoModuleKind::ControlScale { unit, .. } if p == 0 => Ok(StereoPort::Control(*unit)),
        _ => Err("invalid stereo graph input port".into()),
    }
}
#[derive(Clone, Debug)]
pub struct CompiledStereoGraph {
    modules: Vec<StereoModule>,
    connections: Vec<StereoConnection>,
    inputs: Vec<Vec<(usize, usize)>>,
    order: Vec<usize>,
    output: usize,
    sample_rate: f32,
}
impl CompiledStereoGraph {
    pub fn module_count(&self) -> usize {
        self.modules.len()
    }
    pub fn modules(&self) -> &[StereoModule] {
        &self.modules
    }
    pub fn connections(&self) -> &[StereoConnection] {
        &self.connections
    }
    pub fn connection_type(&self, c: &StereoConnection) -> StereoPort {
        let a = self
            .modules
            .iter()
            .find(|m| m.id == c.from)
            .expect("compiled connection source");
        out_type(&a.kind)
    }
    pub fn execution_order(&self) -> Vec<&str> {
        self.order
            .iter()
            .map(|&i| self.modules[i].id.as_str())
            .collect()
    }
    pub fn memory_bytes(&self) -> usize {
        self.modules.len() * (std::mem::size_of::<Value>() + std::mem::size_of::<State>())
    }
    pub fn instantiate(&self) -> StereoGraphInstance {
        StereoGraphInstance {
            graph: self.clone(),
            values: vec![Value::default(); self.modules.len()],
            states: self.modules.iter().map(|_| State::default()).collect(),
            nonfinite: 0,
        }
    }
}
#[derive(Clone, Copy, Default)]
enum Value {
    #[default]
    Empty,
    Stereo(f32, f32),
    Control(f32),
}
#[derive(Clone, Copy, Default)]
struct State {
    lfo: Lfo,
}
pub struct StereoGraphInstance {
    graph: CompiledStereoGraph,
    values: Vec<Value>,
    states: Vec<State>,
    nonfinite: u64,
}
impl StereoGraphInstance {
    pub fn process_frame(&mut self, input: (f32, f32)) -> (f32, f32) {
        // Resolved sources are stored by input port for bounded, allocation-free execution.
        for &i in &self.graph.order {
            let kind = &self.graph.modules[i].kind;
            let value = match kind {
                StereoModuleKind::Input => Value::Stereo(input.0, input.1),
                StereoModuleKind::Output => self.source(i, 0),
                StereoModuleKind::Constant { value, .. } => Value::Control(*value),
                StereoModuleKind::Lfo {
                    rate_hz,
                    waveform,
                    polarity,
                } => Value::Control(self.states[i].lfo.tick(
                    *rate_hz,
                    self.graph.sample_rate,
                    *waveform,
                    *polarity,
                )),
                StereoModuleKind::ControlScale {
                    scale,
                    offset,
                    unit,
                } => {
                    let v = self.control(i, 0);
                    Value::Control((v * scale + offset).clamp(
                        if *unit == ControlUnit::Bipolar {
                            -1.0
                        } else {
                            0.0
                        },
                        1.0,
                    ))
                }
                StereoModuleKind::Gain { gain } => {
                    let (l, r) = self.stereo(i, 0);
                    let g = if self.graph.inputs[i].len() > 1 {
                        self.control(i, 1).clamp(0.0, 4.0)
                    } else {
                        1.0
                    };
                    Value::Stereo(l * gain * g, r * gain * g)
                }
                StereoModuleKind::Balance { position } => {
                    let (l, r) = self.stereo(i, 0);
                    let p = if self.graph.inputs[i].len() > 1 {
                        self.control(i, 1).clamp(-1.0, 1.0)
                    } else {
                        *position
                    };
                    Value::Stereo(l * (1.0 - p.max(0.0)), r * (1.0 + p.min(0.0)))
                }
                StereoModuleKind::Mixer { gains } => {
                    let (mut l, mut r) = (0.0, 0.0);
                    for (port, gain) in gains.iter().enumerate() {
                        let (a, b) = self.stereo(i, port);
                        l += a * gain;
                        r += b * gain;
                    }
                    Value::Stereo(l, r)
                }
            };
            self.values[i] = match value {
                Value::Stereo(l, r) if !l.is_finite() || !r.is_finite() => {
                    self.nonfinite = self
                        .nonfinite
                        .saturating_add((!l.is_finite()) as u64 + (!r.is_finite()) as u64);
                    Value::Stereo(
                        if l.is_finite() { l } else { 0.0 },
                        if r.is_finite() { r } else { 0.0 },
                    )
                }
                Value::Control(v) if !v.is_finite() => {
                    self.nonfinite = self.nonfinite.saturating_add(1);
                    Value::Control(0.0)
                }
                v => v,
            };
        }
        match self.values[self.graph.output] {
            Value::Stereo(l, r) => (l, r),
            _ => (0.0, 0.0),
        }
    }
    fn source(&self, node: usize, port: usize) -> Value {
        self.graph.inputs[node]
            .iter()
            .find(|&&(p, _)| p == port)
            .map_or(Value::Empty, |&(_, src)| self.values[src])
    }
    fn control(&self, node: usize, port: usize) -> f32 {
        match self.source(node, port) {
            Value::Control(v) => v,
            _ => 0.0,
        }
    }
    fn stereo(&self, node: usize, port: usize) -> (f32, f32) {
        match self.source(node, port) {
            Value::Stereo(l, r) => (l, r),
            _ => (0.0, 0.0),
        }
    }
    pub fn reset(&mut self) {
        self.values.fill(Value::Empty);
        self.states.fill(State::default());
        self.nonfinite = 0
    }
    pub fn nonfinite_samples(&self) -> u64 {
        self.nonfinite
    }
    pub fn memory_bytes(&self) -> usize {
        self.values.capacity() * std::mem::size_of::<Value>()
            + self.states.capacity() * std::mem::size_of::<State>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn route(a: &str, b: &str, input: u8) -> StereoConnection {
        StereoConnection {
            from: a.into(),
            to: b.into(),
            input,
        }
    }
    fn graph(nodes: Vec<StereoModule>, edges: Vec<StereoConnection>, out: &str) -> StereoGraphDef {
        StereoGraphDef {
            modules: nodes,
            connections: edges,
            input: "in".into(),
            output: out.into(),
        }
    }
    fn node(id: &str, kind: StereoModuleKind) -> StereoModule {
        StereoModule {
            id: id.into(),
            kind,
        }
    }
    #[test]
    fn pass_through_and_balance_preserve_stereo_and_apply_center_unity() {
        let g = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node("out", StereoModuleKind::Output),
            ],
            vec![route("in", "out", 0)],
            "out",
        );
        let mut i = g.compile(48_000.0).unwrap().instantiate();
        assert_eq!(i.process_frame((0.3, -0.2)), (0.3, -0.2));
        let g = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node("pan", StereoModuleKind::Balance { position: 0.0 }),
                node("out", StereoModuleKind::Output),
            ],
            vec![route("in", "pan", 0), route("pan", "out", 0)],
            "out",
        );
        let mut i = g.compile(48_000.0).unwrap().instantiate();
        assert_eq!(i.process_frame((0.3, -0.2)), (0.3, -0.2));
    }
    #[test]
    fn balance_endpoints_gain_and_parallel_summing_have_known_channel_values() {
        for (position, expected) in [(1.0, (0.0, 0.4)), (-1.0, (0.6, 0.0))] {
            let g = graph(
                vec![
                    node("in", StereoModuleKind::Input),
                    node("pan", StereoModuleKind::Balance { position }),
                    node("out", StereoModuleKind::Output),
                ],
                vec![route("in", "pan", 0), route("pan", "out", 0)],
                "out",
            );
            assert_eq!(
                g.compile(48_000.0)
                    .unwrap()
                    .instantiate()
                    .process_frame((0.6, 0.4)),
                expected
            );
        }
        let split = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node("dry", StereoModuleKind::Gain { gain: 0.5 }),
                node("wet", StereoModuleKind::Gain { gain: 0.25 }),
                node(
                    "mix",
                    StereoModuleKind::Mixer {
                        gains: vec![1.0, 1.0],
                    },
                ),
                node("out", StereoModuleKind::Output),
            ],
            vec![
                route("in", "dry", 0),
                route("in", "wet", 0),
                route("dry", "mix", 0),
                route("wet", "mix", 1),
                route("mix", "out", 0),
            ],
            "out",
        );
        let mut instance = split.compile(48_000.0).unwrap().instantiate();
        let result = instance.process_frame((0.8, -0.4));
        assert!((result.0 - 0.6).abs() < 1e-6 && (result.1 + 0.3).abs() < 1e-6);
    }
    #[test]
    fn dynamic_lfo_is_independent_and_ticks_when_silent() {
        let g = super::super::stereo_effect_graph("velvet-circuit-stereo")
            .unwrap()
            .compile(48_000.0)
            .unwrap();
        let mut a = g.instantiate();
        let mut b = g.instantiate();
        for _ in 0..24_000 {
            a.process_frame((0.2, 0.2));
        }
        let x = a.process_frame((0.2, 0.2));
        let y = b.process_frame((0.2, 0.2));
        assert_ne!(x, y);
        assert_ne!(x.0, x.1);
        a.reset();
        b.reset();
        assert_eq!(a.process_frame((0.0, 0.0)), b.process_frame((0.0, 0.0)));
    }
    #[test]
    fn parallel_mix_and_bad_cycles_are_validated() {
        let g = super::super::stereo_effect_graph("tremor-stereo")
            .unwrap()
            .compile(48_000.0)
            .unwrap();
        let mut i = g.instantiate();
        let (l, r) = i.process_frame((0.5, -0.25));
        assert!(l.is_finite() && r.is_finite());
        let bad = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node("out", StereoModuleKind::Output),
                node("a", StereoModuleKind::Balance { position: 0.0 }),
                node("b", StereoModuleKind::Balance { position: 0.0 }),
            ],
            vec![
                route("in", "out", 0),
                route("a", "b", 0),
                route("b", "a", 0),
            ],
            "out",
        );
        assert!(bad.compile(48_000.0).unwrap_err().contains("cycle"));
    }
    #[test]
    fn rejects_missing_duplicate_typed_fanin_and_capacity_errors() {
        let missing = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node("gain", StereoModuleKind::Gain { gain: 1.0 }),
                node("out", StereoModuleKind::Output),
            ],
            vec![route("in", "out", 0)],
            "absent",
        );
        assert!(missing.compile(48_000.0).is_err());
        let duplicate = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node("in", StereoModuleKind::Input),
                node("out", StereoModuleKind::Output),
            ],
            vec![],
            "out",
        );
        assert!(duplicate.compile(48_000.0).is_err());
        let wrong_unit = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node(
                    "lfo",
                    StereoModuleKind::Lfo {
                        rate_hz: 1.0,
                        waveform: LfoWaveform::Sine,
                        polarity: LfoPolarity::Unipolar,
                    },
                ),
                node("pan", StereoModuleKind::Balance { position: 0.0 }),
                node("out", StereoModuleKind::Output),
            ],
            vec![
                route("in", "pan", 0),
                route("lfo", "pan", 1),
                route("pan", "out", 0),
            ],
            "out",
        );
        assert!(
            wrong_unit
                .compile(48_000.0)
                .unwrap_err()
                .contains("unit mismatch")
        );
        let fanin = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node("a", StereoModuleKind::Gain { gain: 1.0 }),
                node("b", StereoModuleKind::Gain { gain: 1.0 }),
                node("out", StereoModuleKind::Output),
            ],
            vec![
                route("in", "a", 0),
                route("in", "b", 0),
                route("a", "out", 0),
                route("b", "out", 0),
            ],
            "out",
        );
        assert!(fanin.compile(48_000.0).unwrap_err().contains("fan-in"));
        let mut full = vec![
            node("in", StereoModuleKind::Input),
            node("out", StereoModuleKind::Output),
        ];
        for n in 0..63 {
            full.push(node(
                &format!("c{n}"),
                StereoModuleKind::Constant {
                    value: 0.0,
                    unit: ControlUnit::Unitless,
                },
            ))
        }
        assert!(
            graph(full, vec![route("in", "out", 0)], "out")
                .compile(48_000.0)
                .unwrap_err()
                .contains("capacity")
        );
        let invalid = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node("gain", StereoModuleKind::Gain { gain: f32::NAN }),
                node("out", StereoModuleKind::Output),
            ],
            vec![route("in", "gain", 0), route("gain", "out", 0)],
            "out",
        );
        assert!(invalid.compile(48_000.0).unwrap_err().contains("gain"));
    }
    #[test]
    fn prepared_instrument_instances_have_independent_shared_modulation_lifecycles() {
        let graph = super::super::reference_instruments(&crate::Preset::default())
            .into_iter()
            .find(|(name, _)| *name == "velvet-circuit-stereo")
            .unwrap()
            .1;
        let prepared = super::super::InstrumentDefinition {
            id: "velvet-circuit-stereo".into(),
            voice_graph: graph,
            effects_graph: super::super::stereo_effect_graph("velvet-circuit-stereo"),
        }
        .prepare(48_000.0)
        .unwrap();
        let mut advanced = prepared.instantiate(48_000.0, 1.0).unwrap();
        let mut fresh = prepared.instantiate(48_000.0, 1.0).unwrap();
        let mut silent = vec![0.0; 48_000 * 2];
        advanced.render_pre_master(&mut silent).unwrap();
        advanced.note_on(60, None).unwrap();
        fresh.note_on(60, None).unwrap();
        let mut a = [0.0; 512];
        let mut b = [0.0; 512];
        advanced.render_pre_master(&mut a).unwrap();
        fresh.render_pre_master(&mut b).unwrap();
        assert_ne!(a, b);
        assert_eq!(advanced.sample_clock(), 48_256);
        assert_eq!(fresh.sample_clock(), 256);
    }
}
