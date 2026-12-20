//! Prepared instrument-level stereo processing graphs.
use crate::dsp::delay::FractionalDelayLine;
use crate::dsp::modulation::{Lfo, LfoPolarity, LfoWaveform};
use crate::dsp::reverb::{Reverb, ReverbConfig};
use crate::dsp::saturation::{SaturationMode, Saturator};
use crate::dsp::stereo_width::StereoWidth;
use std::collections::{BTreeSet, HashMap};

pub const MAX_STEREO_MODULES: usize = 64;
pub const MAX_STEREO_CONNECTIONS: usize = 128;
pub const MAX_EFFECT_DELAY_BYTES: usize = 16 * 1024 * 1024;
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
    Delay {
        left_seconds: f32,
        right_seconds: f32,
        max_seconds: f32,
        feedback: f32,
        wet: f32,
        cross_channel: bool,
        modulation_depth_seconds: f32,
    },
    Chorus {
        base_ms: f32,
        depth_ms: f32,
        rate_hz: f32,
        phase_offset_cycles: f32,
        wet: f32,
    },
    Reverb {
        config: ReverbConfig,
    },
    StereoWidth {
        width: f32,
    },
    Saturation {
        mode: SaturationMode,
        drive_db: f32,
        output_gain_db: f32,
        wet: f32,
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
                StereoModuleKind::Delay {
                    left_seconds,
                    right_seconds,
                    max_seconds,
                    feedback,
                    wet,
                    modulation_depth_seconds,
                    ..
                } if !left_seconds.is_finite()
                    || !right_seconds.is_finite()
                    || !max_seconds.is_finite()
                    || !feedback.is_finite()
                    || !wet.is_finite()
                    || !modulation_depth_seconds.is_finite()
                    || !(0.001..=2.0).contains(&max_seconds)
                    || left_seconds < 1.0 / sample_rate
                    || right_seconds < 1.0 / sample_rate
                    || left_seconds > max_seconds
                    || right_seconds > max_seconds
                    || !(0.0..=0.95).contains(&feedback)
                    || !(0.0..=1.0).contains(&wet)
                    || !(0.0..=max_seconds).contains(&modulation_depth_seconds) =>
                {
                    return Err(format!("invalid delay settings in {}", m.id));
                }
                StereoModuleKind::Chorus {
                    base_ms,
                    depth_ms,
                    rate_hz,
                    phase_offset_cycles,
                    wet,
                } if !base_ms.is_finite()
                    || !depth_ms.is_finite()
                    || !rate_hz.is_finite()
                    || !phase_offset_cycles.is_finite()
                    || !wet.is_finite()
                    || !(5.0..=30.0).contains(&base_ms)
                    || !(0.0..=10.0).contains(&depth_ms)
                    || !(0.05..=5.0).contains(&rate_hz)
                    || !(0.0..=1.0).contains(&phase_offset_cycles)
                    || !(0.0..=1.0).contains(&wet)
                    || base_ms - depth_ms < 1000.0 / sample_rate =>
                {
                    return Err(format!("invalid chorus settings in {}", m.id));
                }
                StereoModuleKind::Reverb { config } => config
                    .validate(sample_rate)
                    .map_err(|error| format!("invalid reverb settings in {}: {error}", m.id))?,
                StereoModuleKind::StereoWidth { width }
                    if !width.is_finite() || !(0.0..=2.0).contains(&width) =>
                {
                    return Err(format!("invalid stereo width in {}", m.id));
                }
                StereoModuleKind::Saturation {
                    drive_db,
                    output_gain_db,
                    wet,
                    ..
                } if !drive_db.is_finite()
                    || !(0.0..=24.0).contains(&drive_db)
                    || !output_gain_db.is_finite()
                    || !(-24.0..=12.0).contains(&output_gain_db)
                    || !wet.is_finite()
                    || !(0.0..=1.0).contains(&wet) =>
                {
                    return Err(format!("invalid stereo saturation parameters in {}", m.id));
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
                    ins[i].iter().any(|&(port, _)| port == 0) && ins[i].len() <= 2
                }
                StereoModuleKind::Delay { .. }
                | StereoModuleKind::Chorus { .. }
                | StereoModuleKind::Reverb { .. }
                | StereoModuleKind::StereoWidth { .. }
                | StereoModuleKind::Saturation { .. } => {
                    ins[i].iter().any(|&(port, _)| port == 0) && ins[i].len() <= 2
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
        let delay_bytes =
            self.modules
                .iter()
                .try_fold(0usize, |total, module| -> Result<usize, String> {
                    let seconds = match module.kind {
                        StereoModuleKind::Delay { max_seconds, .. } => Some(max_seconds),
                        StereoModuleKind::Chorus { .. } => Some(0.040),
                        _ => None,
                    };
                    let extra = if let StereoModuleKind::Reverb { config } = module.kind {
                        config.delay_storage_bytes(sample_rate)?
                    } else if let Some(seconds) = seconds {
                        let frames = (seconds as f64 * sample_rate as f64).ceil() as usize + 2;
                        frames
                            .checked_mul(8)
                            .ok_or("effect delay memory estimate overflow")?
                    } else {
                        0
                    };
                    total
                        .checked_add(extra)
                        .ok_or_else(|| "effect delay memory estimate overflow".into())
                })?;
        if delay_bytes > MAX_EFFECT_DELAY_BYTES {
            return Err("effect delay storage exceeds 16 MiB per graph".into());
        }
        Ok(CompiledStereoGraph {
            modules: self.modules.clone(),
            connections: self.connections.clone(),
            inputs: ins,
            order,
            output,
            sample_rate,
            delay_bytes,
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
        StereoModuleKind::Delay { .. } | StereoModuleKind::Chorus { .. } => StereoPort::Stereo,
        StereoModuleKind::Reverb { .. } | StereoModuleKind::StereoWidth { .. } => {
            StereoPort::Stereo
        }
        StereoModuleKind::Saturation { .. } => StereoPort::Stereo,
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
        StereoModuleKind::Delay { .. } if p == 0 => Ok(StereoPort::Stereo),
        StereoModuleKind::Delay { .. } if p == 1 => Ok(StereoPort::Control(ControlUnit::Bipolar)),
        StereoModuleKind::Chorus { .. } if p == 0 => Ok(StereoPort::Stereo),
        StereoModuleKind::Reverb { .. } if p == 0 => Ok(StereoPort::Stereo),
        StereoModuleKind::StereoWidth { .. } if p == 0 => Ok(StereoPort::Stereo),
        StereoModuleKind::Saturation { .. } if p == 0 => Ok(StereoPort::Stereo),
        StereoModuleKind::StereoWidth { .. } if p == 1 => {
            Ok(StereoPort::Control(ControlUnit::Unitless))
        }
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
    delay_bytes: usize,
}
impl CompiledStereoGraph {
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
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
        self.compiled_storage_bytes() + self.runtime_state_bytes()
    }
    pub fn compiled_storage_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.modules.capacity() * std::mem::size_of::<StereoModule>()
            + self
                .modules
                .iter()
                .map(|m| {
                    m.id.capacity()
                        + match &m.kind {
                            StereoModuleKind::Mixer { gains } => {
                                gains.capacity() * std::mem::size_of::<f32>()
                            }
                            _ => 0,
                        }
                })
                .sum::<usize>()
            + self.connections.capacity() * std::mem::size_of::<StereoConnection>()
            + self
                .connections
                .iter()
                .map(|c| c.from.capacity() + c.to.capacity())
                .sum::<usize>()
            + self.inputs.capacity() * std::mem::size_of::<Vec<(usize, usize)>>()
            + self
                .inputs
                .iter()
                .map(|v| v.capacity() * std::mem::size_of::<(usize, usize)>())
                .sum::<usize>()
            + self.order.capacity() * std::mem::size_of::<usize>()
    }
    pub fn runtime_state_bytes(&self) -> usize {
        self.modules.len() * (std::mem::size_of::<Value>() + std::mem::size_of::<State>())
            + self.delay_bytes
    }
    pub fn instantiate(&self) -> StereoGraphInstance {
        StereoGraphInstance {
            graph: self.clone(),
            values: vec![Value::default(); self.modules.len()],
            states: self
                .modules
                .iter()
                .map(|m| State::new(&m.kind, self.sample_rate))
                .collect::<Result<Vec<_>, _>>()
                .expect("validated effect delay allocation"),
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
// Reverb owns fixed-size filter and work vectors inline. Keeping that concrete
// state in the already-prepared state table avoids a per-module heap box.
#[allow(clippy::large_enum_variant)]
enum State {
    Empty,
    Lfo(Lfo),
    Reverb(Reverb),
    StereoWidth(StereoWidth),
    Saturation {
        left: Saturator,
        right: Saturator,
    },
    Delay {
        left: FractionalDelayLine,
        right: FractionalDelayLine,
    },
    Chorus {
        left: FractionalDelayLine,
        right: FractionalDelayLine,
        phase: f64,
    },
}
impl State {
    fn new(kind: &StereoModuleKind, sr: f32) -> Result<Self, String> {
        match kind {
            StereoModuleKind::Lfo { .. } => Ok(Self::Lfo(Lfo::default())),
            StereoModuleKind::Delay { max_seconds, .. } => Ok(Self::Delay {
                left: FractionalDelayLine::new(*max_seconds, sr)?,
                right: FractionalDelayLine::new(*max_seconds, sr)?,
            }),
            StereoModuleKind::Chorus { .. } => Ok(Self::Chorus {
                left: FractionalDelayLine::new(0.040, sr)?,
                right: FractionalDelayLine::new(0.040, sr)?,
                phase: 0.0,
            }),
            StereoModuleKind::Reverb { config } => Ok(Self::Reverb(Reverb::new(*config, sr)?)),
            StereoModuleKind::StereoWidth { width } => {
                Ok(Self::StereoWidth(StereoWidth::new(*width)?))
            }
            StereoModuleKind::Saturation { .. } => Ok(Self::Saturation {
                left: Saturator::new(sr)?,
                right: Saturator::new(sr)?,
            }),
            _ => Ok(Self::Empty),
        }
    }
    fn reset(&mut self) {
        match self {
            Self::Lfo(lfo) => *lfo = Lfo::default(),
            Self::Reverb(reverb) => reverb.reset(),
            Self::StereoWidth(_) => {}
            Self::Saturation { left, right } => {
                left.reset();
                right.reset();
            }
            Self::Delay { left, right } | Self::Chorus { left, right, .. } => {
                left.reset();
                right.reset();
                if let Self::Chorus { phase, .. } = self {
                    *phase = 0.0;
                }
            }
            Self::Empty => {}
        }
    }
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
                } => Value::Control(match &mut self.states[i] {
                    State::Lfo(lfo) => {
                        lfo.tick(*rate_hz, self.graph.sample_rate, *waveform, *polarity)
                    }
                    _ => 0.0,
                }),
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
                StereoModuleKind::Delay {
                    left_seconds,
                    right_seconds,
                    max_seconds,
                    feedback,
                    wet,
                    cross_channel,
                    modulation_depth_seconds,
                } => {
                    let (l, r) = self.stereo(i, 0);
                    let control = if self.graph.inputs[i].len() > 1 {
                        self.control(i, 1).clamp(-1.0, 1.0)
                    } else {
                        0.0
                    };
                    let min = 1.0 / self.graph.sample_rate;
                    let dl = ((left_seconds + modulation_depth_seconds * control)
                        .clamp(min, *max_seconds)
                        * self.graph.sample_rate)
                        .max(1.0);
                    let dr = ((right_seconds + modulation_depth_seconds * control)
                        .clamp(min, *max_seconds)
                        * self.graph.sample_rate)
                        .max(1.0);
                    let (el, er) = match &mut self.states[i] {
                        State::Delay { left, right } => {
                            let el = left.read(dl);
                            let er = right.read(dr);
                            if *cross_channel {
                                left.write(l + er * feedback);
                                right.write(r + el * feedback);
                            } else {
                                left.write(l + el * feedback);
                                right.write(r + er * feedback);
                            }
                            (el, er)
                        }
                        _ => (0.0, 0.0),
                    };
                    Value::Stereo(l * (1.0 - wet) + el * wet, r * (1.0 - wet) + er * wet)
                }
                StereoModuleKind::Chorus {
                    base_ms,
                    depth_ms,
                    rate_hz,
                    phase_offset_cycles,
                    wet,
                } => {
                    let (l, r) = self.stereo(i, 0);
                    let (cl, cr) = match &mut self.states[i] {
                        State::Chorus { left, right, phase } => {
                            let ml = (2.0 * std::f64::consts::PI * *phase).sin() as f32;
                            let mr = (2.0
                                * std::f64::consts::PI
                                * (*phase + *phase_offset_cycles as f64))
                                .sin() as f32;
                            let dl = ((base_ms + depth_ms * ml) * 0.001 * self.graph.sample_rate)
                                .max(1.0);
                            let dr = ((base_ms + depth_ms * mr) * 0.001 * self.graph.sample_rate)
                                .max(1.0);
                            let cl = left.read(dl);
                            let cr = right.read(dr);
                            left.write(l);
                            right.write(r);
                            *phase =
                                (*phase + *rate_hz as f64 / self.graph.sample_rate as f64).fract();
                            (cl, cr)
                        }
                        _ => (0.0, 0.0),
                    };
                    Value::Stereo(l * (1.0 - wet) + cl * wet, r * (1.0 - wet) + cr * wet)
                }
                StereoModuleKind::Reverb { .. } => {
                    let input = self.stereo(i, 0);
                    let output = match &mut self.states[i] {
                        State::Reverb(reverb) => reverb.process_frame(input),
                        _ => input,
                    };
                    Value::Stereo(output.0, output.1)
                }
                StereoModuleKind::StereoWidth { .. } => {
                    let (left, right) = self.stereo(i, 0);
                    let control = (self.graph.inputs[i].len() > 1).then(|| self.control(i, 1));
                    let output = match &self.states[i] {
                        State::StereoWidth(width) => width.process(left, right, control),
                        _ => (left, right),
                    };
                    Value::Stereo(output.0, output.1)
                }
                StereoModuleKind::Saturation {
                    mode,
                    drive_db,
                    output_gain_db,
                    wet,
                } => {
                    let (left, right) = self.stereo(i, 0);
                    match &mut self.states[i] {
                        State::Saturation { left: l, right: r } => Value::Stereo(
                            l.process(
                                left,
                                *mode,
                                *drive_db,
                                *output_gain_db,
                                *wet,
                                self.graph.sample_rate,
                            ),
                            r.process(
                                right,
                                *mode,
                                *drive_db,
                                *output_gain_db,
                                *wet,
                                self.graph.sample_rate,
                            ),
                        ),
                        _ => Value::Stereo(left, right),
                    }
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
        for state in &mut self.states {
            state.reset();
        }
        self.nonfinite = 0
    }
    pub fn nonfinite_samples(&self) -> u64 {
        self.nonfinite
    }
    pub fn memory_bytes(&self) -> usize {
        self.graph.compiled_storage_bytes()
            + self.values.capacity() * std::mem::size_of::<Value>()
            + self.states.capacity() * std::mem::size_of::<State>()
            + self
                .states
                .iter()
                .map(|state| match state {
                    State::Delay { left, right } | State::Chorus { left, right, .. } => {
                        (left.capacity_frames() + right.capacity_frames())
                            * std::mem::size_of::<f32>()
                    }
                    State::Reverb(reverb) => reverb.delay_storage_bytes(),
                    _ => 0,
                })
                .sum::<usize>()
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
        for kind in [
            StereoModuleKind::Gain { gain: 1.0 },
            StereoModuleKind::Balance { position: 0.0 },
        ] {
            let optional_only = graph(
                vec![
                    node("in", StereoModuleKind::Input),
                    node(
                        "mod",
                        StereoModuleKind::Constant {
                            value: 0.0,
                            unit: ControlUnit::Bipolar,
                        },
                    ),
                    node("processor", kind),
                    node("out", StereoModuleKind::Output),
                ],
                vec![route("mod", "processor", 1), route("in", "out", 0)],
                "out",
            );
            assert!(optional_only.compile(48_000.0).is_err());
        }
    }

    #[test]
    fn delay_is_sample_exact_feedback_is_bounded_and_reset_clears_tail_logically() {
        let compiled = super::super::stereo_effect_graph("glass-tide-echo")
            .unwrap()
            .compile(8_000.0)
            .unwrap();
        let mut a = compiled.instantiate();
        let mut b = compiled.instantiate();
        let mut impulse = vec![];
        for n in 0..4_000 {
            impulse.push(a.process_frame(if n == 0 { (1.0, 0.5) } else { (0.0, 0.0) }));
        }
        assert_eq!(impulse[2_240], (0.30, 0.0));
        assert_eq!(impulse[3_360], (0.0, 0.15));
        assert!(
            impulse
                .iter()
                .all(|(l, r)| l.is_finite() && r.is_finite() && l.abs() <= 1.0 && r.abs() <= 0.5)
        );
        a.reset();
        for _ in 0..4_000 {
            assert_eq!(a.process_frame((0.0, 0.0)), b.process_frame((0.0, 0.0)));
        }
    }

    #[test]
    fn cross_channel_delay_alternates_a_left_impulse_between_outputs() {
        let definition = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node(
                    "delay",
                    StereoModuleKind::Delay {
                        left_seconds: 0.01,
                        right_seconds: 0.01,
                        max_seconds: 0.02,
                        feedback: 0.55,
                        wet: 1.0,
                        cross_channel: true,
                        modulation_depth_seconds: 0.0,
                    },
                ),
                node("out", StereoModuleKind::Output),
            ],
            vec![route("in", "delay", 0), route("delay", "out", 0)],
            "out",
        );
        let mut instance = definition.compile(48_000.0).unwrap().instantiate();
        let mut output = Vec::new();
        for n in 0..1_500 {
            output.push(instance.process_frame(if n == 0 { (1.0, 0.0) } else { (0.0, 0.0) }));
        }
        assert_eq!(output[480], (1.0, 0.0));
        assert_eq!(output[960], (0.0, 0.55));
    }

    #[test]
    fn minimum_delay_is_exactly_one_sample_across_supported_rates() {
        for sample_rate in [
            8_000.0, 8_014.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0, 384_000.0,
        ] {
            let one_sample_seconds = 1.0 / sample_rate;
            let definition = graph(
                vec![
                    node("in", StereoModuleKind::Input),
                    node(
                        "delay",
                        StereoModuleKind::Delay {
                            left_seconds: one_sample_seconds,
                            right_seconds: one_sample_seconds,
                            max_seconds: 0.01,
                            feedback: 0.0,
                            wet: 1.0,
                            cross_channel: false,
                            modulation_depth_seconds: 0.0,
                        },
                    ),
                    node("out", StereoModuleKind::Output),
                ],
                vec![route("in", "delay", 0), route("delay", "out", 0)],
                "out",
            );
            let mut effect = definition.compile(sample_rate).unwrap().instantiate();
            assert_eq!(
                effect.process_frame((1.0, -0.5)),
                (0.0, 0.0),
                "rate={sample_rate}"
            );
            assert_eq!(
                effect.process_frame((0.0, 0.0)),
                (1.0, -0.5),
                "rate={sample_rate}"
            );
        }
    }

    #[test]
    fn signal_drift_applies_its_eight_millisecond_depth_once() {
        let definition = super::super::stereo_effect_graph("signal-drift-echo").unwrap();
        let scale = definition
            .modules
            .iter()
            .find(|module| module.id == "depth")
            .unwrap();
        assert!(matches!(
            scale.kind,
            StereoModuleKind::ControlScale { scale: 1.0, .. }
        ));
        let delay = definition
            .modules
            .iter()
            .find(|module| module.id == "delay")
            .unwrap();
        assert!(matches!(
            delay.kind,
            StereoModuleKind::Delay {
                modulation_depth_seconds: 0.008,
                ..
            }
        ));
    }

    #[test]
    fn m28_reference_and_demo_effect_graphs_compile_and_account_for_storage() {
        let names = [
            "velvet-circuit-chamber",
            "glass-tide-cathedral",
            "signal-drift-horizon",
            "room-tour",
            "stereo-width-demo",
            "room-tour-small",
            "room-tour-medium",
            "room-tour-large",
            "stereo-width-narrow",
            "stereo-width-normal",
            "stereo-width-wide",
            "bench-reverb",
            "bench-width",
            "bench-chorus-reverb",
            "bench-delay-reverb",
        ];
        for name in names {
            let definition = super::super::stereo_effect_graph(name).unwrap();
            let compiled = definition.compile(48_000.0).unwrap();
            let expected_delay_bytes = compiled
                .modules()
                .iter()
                .map(|module| match module.kind {
                    StereoModuleKind::Reverb { config } => {
                        config.delay_storage_bytes(48_000.0).unwrap()
                    }
                    StereoModuleKind::Delay { max_seconds, .. } => {
                        ((max_seconds as f64 * 48_000.0_f64).ceil() as usize + 2) * 8
                    }
                    StereoModuleKind::Chorus { .. } => {
                        ((0.040_f64 * 48_000.0).ceil() as usize + 2) * 8
                    }
                    _ => 0,
                })
                .sum::<usize>();
            assert_eq!(compiled.delay_bytes, expected_delay_bytes, "{name}");
            let mut instance = compiled.instantiate();
            for frame in 0..8_000 {
                let input = if frame == 0 { (0.5, -0.5) } else { (0.0, 0.0) };
                let output = instance.process_frame(input);
                assert!(output.0.is_finite() && output.1.is_finite(), "{name}");
            }
        }
    }

    #[test]
    fn width_control_is_typed_unitless_and_optional() {
        let definition = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node(
                    "amount",
                    StereoModuleKind::Constant {
                        value: 0.5,
                        unit: ControlUnit::Unitless,
                    },
                ),
                node("width", StereoModuleKind::StereoWidth { width: 2.0 }),
                node("out", StereoModuleKind::Output),
            ],
            vec![
                route("in", "width", 0),
                route("amount", "width", 1),
                route("width", "out", 0),
            ],
            "out",
        );
        let mut instance = definition.compile(48_000.0).unwrap().instantiate();
        assert_eq!(instance.process_frame((0.8, 0.2)), (0.8, 0.2));

        let wrong_unit = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node(
                    "amount",
                    StereoModuleKind::Constant {
                        value: 0.5,
                        unit: ControlUnit::Bipolar,
                    },
                ),
                node("width", StereoModuleKind::StereoWidth { width: 1.0 }),
                node("out", StereoModuleKind::Output),
            ],
            vec![
                route("in", "width", 0),
                route("amount", "width", 1),
                route("width", "out", 0),
            ],
            "out",
        );
        assert!(wrong_unit.compile(48_000.0).is_err());
    }

    #[test]
    fn reverb_aggregate_storage_limit_covers_multiple_module_instances() {
        let config = crate::dsp::reverb::ReverbConfig {
            room_size: 2.0,
            rt60_seconds: 12.0,
            damping_cutoff_hz: 18_000.0,
            damping_enabled: true,
            diffusion: 1.0,
            predelay_ms: 150.0,
            early_late_balance: 0.5,
            wet: 1.0,
        };
        let mut modules = vec![node("in", StereoModuleKind::Input)];
        let mut edges = Vec::new();
        let mut previous = "in".to_string();
        for index in 0..14 {
            let id = format!("reverb-{index}");
            modules.push(node(&id, StereoModuleKind::Reverb { config }));
            edges.push(route(&previous, &id, 0));
            previous = id;
        }
        modules.push(node("out", StereoModuleKind::Output));
        edges.push(route(&previous, "out", 0));
        assert!(graph(modules, edges, "out").compile(384_000.0).is_err());
    }

    #[test]
    fn chorus_and_cross_channel_modulated_echo_are_independent_and_stable() {
        for name in ["velvet-circuit-chorus", "signal-drift-echo"] {
            let graph = super::super::stereo_effect_graph(name)
                .unwrap()
                .compile(48_000.0)
                .unwrap();
            let mut a = graph.instantiate();
            let mut b = graph.instantiate();
            let mut out = vec![];
            for n in 0..48_000 {
                out.push(a.process_frame(if n == 0 { (0.8, 0.0) } else { (0.0, 0.0) }));
            }
            assert!(
                out.iter()
                    .all(|(l, r)| l.is_finite() && r.is_finite() && l.abs() < 4.0 && r.abs() < 4.0)
            );
            assert!(out.iter().any(|(l, r)| *l != 0.0 || *r != 0.0));
            a.reset();
            for _ in 0..512 {
                assert_eq!(a.process_frame((0.0, 0.0)), b.process_frame((0.0, 0.0)));
            }
        }
    }

    #[test]
    fn effect_graph_rejects_rate_mismatch_and_enforces_delay_memory_limit() {
        let compiled = super::super::stereo_effect_graph("glass-tide-echo")
            .unwrap()
            .compile(48_000.0)
            .unwrap();
        let engine_graph = super::super::baseline_graph(&crate::Preset::default())
            .compile()
            .unwrap();
        let mut engine =
            super::super::GraphEngine::from_graph(44_100.0, engine_graph, 1.0).unwrap();
        assert!(
            engine
                .set_stereo_effects(compiled)
                .unwrap_err()
                .contains("sample rate")
        );
        let mut nodes = vec![
            node("in", StereoModuleKind::Input),
            node("out", StereoModuleKind::Output),
        ];
        let mut edges = vec![route("d2", "out", 0)];
        for i in 0..3 {
            let id = format!("d{i}");
            nodes.push(node(
                &id,
                StereoModuleKind::Delay {
                    left_seconds: 1.0,
                    right_seconds: 1.0,
                    max_seconds: 2.0,
                    feedback: 0.2,
                    wet: 1.0,
                    cross_channel: false,
                    modulation_depth_seconds: 0.0,
                },
            ));
            if i == 0 {
                edges.push(route("in", &id, 0));
            }
            if i < 2 {
                edges.push(route(&id, &format!("d{}", i + 1), 0));
            }
        }
        let huge = graph(nodes, edges, "out");
        assert!(
            huge.compile(384_000.0).unwrap_err().contains("16 MiB"),
            "{}",
            huge.compile(384_000.0).unwrap_err()
        );
    }

    #[test]
    fn effect_render_is_block_partition_independent_at_supported_rates() {
        for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
            for (name, voice_name) in [
                ("glass-tide-echo", "glass-tide"),
                ("velvet-circuit-chamber", "velvet-circuit"),
                ("glass-tide-cathedral", "glass-tide"),
                ("signal-drift-horizon", "signal-drift"),
            ] {
                let definition = super::super::reference_instruments(&crate::Preset::default())
                    .into_iter()
                    .find(|(candidate, _)| *candidate == voice_name)
                    .unwrap()
                    .1;
                let prepared = super::super::InstrumentDefinition {
                    id: name.into(),
                    voice_graph: definition,
                    effects_graph: super::super::stereo_effect_graph(name),
                }
                .prepare(sample_rate)
                .unwrap();
                let mut reference = prepared.instantiate(sample_rate, 0.7).unwrap();
                reference.note_on(60, None).unwrap();
                let frames = (sample_rate as usize * 3 / 5).min(60_000);
                let mut expected = vec![0.0; frames * 2];
                reference.render_pre_master(&mut expected).unwrap();
                for block in [1, 64, 128, 256, 512] {
                    let mut engine = prepared.instantiate(sample_rate, 0.7).unwrap();
                    engine.note_on(60, None).unwrap();
                    let mut actual = vec![0.0; frames * 2];
                    let mut offset = 0;
                    while offset < frames {
                        let count = block.min(frames - offset);
                        engine
                            .render_pre_master(&mut actual[offset * 2..(offset + count) * 2])
                            .unwrap();
                        offset += count;
                    }
                    assert_eq!(
                        actual, expected,
                        "rate={sample_rate} block={block} instrument={name}"
                    );
                }
            }
        }
    }

    #[test]
    fn effect_tail_survives_voice_idle_then_panic_invalidates_it() {
        let definition = super::super::reference_instruments(&crate::Preset::default())
            .into_iter()
            .find(|(name, _)| *name == "glass-tide")
            .unwrap()
            .1;
        let prepared = super::super::InstrumentDefinition {
            id: "glass-tide-echo".into(),
            voice_graph: definition,
            effects_graph: super::super::stereo_effect_graph("glass-tide-echo"),
        }
        .prepare(8_000.0)
        .unwrap();
        let mut engine = prepared.instantiate(8_000.0, 0.7).unwrap();
        let before = engine.stereo_effect_memory_bytes();
        engine.note_on(60, None).unwrap();
        let mut block = vec![0.0; 512];
        for _ in 0..(8_000 / 256) {
            engine.render_pre_master(&mut block).unwrap();
        }
        engine.note_off(60);
        for _ in 0..(8_000 * 3 / 256) {
            engine.render_pre_master(&mut block).unwrap();
        }
        assert_eq!(engine.active_voices(), 0);
        assert!(engine.stereo_effect_memory_bytes() == before);
        let mut tail = vec![0.0; 8_000];
        engine.render_pre_master(&mut tail).unwrap();
        assert!(tail.iter().any(|sample| sample.abs() > 0.0001));
        engine.panic_immediate();
        let mut silent = vec![0.0; 8_000];
        engine.render_pre_master(&mut silent).unwrap();
        assert!(silent.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn chorus_render_contains_expected_low_rate_spectral_sidebands() {
        use rustfft::{FftPlanner, num_complex::Complex};
        let definition = graph(
            vec![
                node("in", StereoModuleKind::Input),
                node(
                    "chorus",
                    StereoModuleKind::Chorus {
                        base_ms: 18.0,
                        depth_ms: 2.5,
                        rate_hz: 0.35,
                        phase_offset_cycles: 0.25,
                        wet: 0.35,
                    },
                ),
                node("out", StereoModuleKind::Output),
            ],
            vec![route("in", "chorus", 0), route("chorus", "out", 0)],
            "out",
        );
        let sr = 48_000.0;
        let mut chorus = definition.compile(sr).unwrap().instantiate();
        let mut samples = Vec::with_capacity(432_000);
        for n in 0..480_000 {
            let input = (std::f32::consts::TAU * 440.0 * n as f32 / sr).sin();
            let output = chorus.process_frame((input, input)).0;
            if n >= 48_000 {
                samples.push(output);
            }
        }
        let len = samples.len();
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(len);
        let mut bins: Vec<_> = samples
            .iter()
            .enumerate()
            .map(|(i, sample)| {
                let hann = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / len as f32).cos();
                Complex::new(sample * hann, 0.0)
            })
            .collect();
        fft.process(&mut bins);
        let carrier = (440.0 * len as f32 / sr).round() as usize;
        let carrier_magnitude = bins[carrier].norm();
        let sideband = (2..=4)
            .map(|offset| {
                bins[carrier - offset]
                    .norm()
                    .max(bins[carrier + offset].norm())
            })
            .fold(0.0_f32, f32::max);
        assert!(
            carrier_magnitude > 1.0,
            "carrier magnitude={carrier_magnitude}"
        );
        assert!(
            sideband / carrier_magnitude > 0.01,
            "unexpectedly weak chorus sidebands: {sideband}/{carrier_magnitude}"
        );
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
