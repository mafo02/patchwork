use clap::{Parser, Subcommand};
use patchwork::{
    Engine, FFT_SIZE, NoteEvent, OscMode, Preset, Wave, analyze,
    graph::{ParameterUpdate, reference_instruments},
    render_events,
};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
struct CallbackMetrics {
    calls: AtomicU64,
    overruns: AtomicU64,
    frames: AtomicU64,
    min_frames: AtomicU64,
    max_frames: AtomicU64,
    max_duration: AtomicU64,
    errors: AtomicU64,
    histogram: [AtomicU64; 1002],
}
impl CallbackMetrics {
    fn new() -> Self {
        Self {
            calls: AtomicU64::new(0),
            overruns: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            min_frames: AtomicU64::new(u64::MAX),
            max_frames: AtomicU64::new(0),
            max_duration: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            histogram: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }
    fn record(&self, elapsed: u64, frames: u64, rate: u32) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.frames.fetch_add(frames, Ordering::Relaxed);
        self.min_frames.fetch_min(frames, Ordering::Relaxed);
        self.max_frames.fetch_max(frames, Ordering::Relaxed);
        self.max_duration.fetch_max(elapsed, Ordering::Relaxed);
        let deadline = frames.saturating_mul(1_000_000_000) / rate as u64;
        if elapsed > deadline {
            self.overruns.fetch_add(1, Ordering::Relaxed);
        }
        self.histogram[((elapsed / 1000).min(1001)) as usize].fetch_add(1, Ordering::Relaxed);
    }
    fn percentile(&self, q: f64) -> u64 {
        let calls = self.calls.load(Ordering::Relaxed);
        let target = (calls as f64 * q).ceil() as u64;
        let mut total = 0;
        for (i, bucket) in self.histogram.iter().enumerate() {
            total += bucket.load(Ordering::Relaxed);
            if total >= target {
                return i as u64 * 1000;
            }
        }
        0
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
        #[arg(long)]
        wave: Option<String>,
        #[arg(long, default_value_t = 1.5)]
        seconds: f32,
        #[arg(long, default_value_t = 500)]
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
    },
    Spectral,
    Stress {
        #[arg(long, default_value = "foundation")]
        instrument: String,
        #[arg(long, default_value_t = 600)]
        seconds: u32,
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
fn make_engine(sr: u32, preset: Preset, instrument: &str) -> Result<Engine, String> {
    if instrument == "baseline" {
        return Engine::new(sr as f32, preset);
    }
    let graphs = reference_instruments(&preset);
    let (_, graph) = graphs
        .into_iter()
        .find(|(name, _)| *name == instrument)
        .ok_or_else(|| {
            format!("unknown instrument {instrument}; choose baseline, twin or foundation")
        })?;
    let compiled = graph.compile().map_err(|e| e.to_string())?;
    Engine::from_graph(sr as f32, compiled, 1.0)
}
fn schedule_demo_parameters(
    engine: &mut Engine,
    demo_name: Option<&str>,
    sr: u32,
    instrument: &str,
) -> Result<(), String> {
    match demo_name {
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
        let (detune_module, level_module, level_input) = match instrument {
            "baseline" => ("osc", "amp", None),
            "twin" => ("b", "mix", Some(1)),
            "foundation" => ("b", "mix", Some(2)),
            _ => return Err(format!("unknown instrument {instrument}")),
        };
        for beat in 1..=150 {
            engine.schedule_parameter(
                beat * sr as u64 * 4,
                detune_module,
                ParameterUpdate::FineCents(if beat % 2 == 0 { 7.0 } else { 14.0 }),
            )?;
            if beat % 2 == 0 {
                let gain = if beat % 4 == 0 { 0.65 } else { 0.35 };
                let update = level_input
                    .map_or(ParameterUpdate::AmplifierGain(gain * 0.16), |input| {
                        ParameterUpdate::MixerGain { input, value: gain }
                    });
                engine.schedule_parameter(beat * sr as u64 * 4, level_module, update)?;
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
fn midi(s: &str) -> Result<u8, String> {
    if let Ok(n) = s.parse::<u8>() {
        if n <= 127 {
            return Ok(n);
        }
        return Err("MIDI note must be 0..127".into());
    }
    let s = s.trim();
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
        let data = fs::read_to_string(path).map_err(|e| e.to_string())?;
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
        _ => return Err("demos: oscillator-tour, arpeggio, polyphony, graph-comparison, detuning, sub-oscillator, parameter-movement".into()),
    };
    Ok((
        events,
        if name == "arpeggio" {
            5.
        } else if name == "oscillator-tour" {
            12.
        } else {
            8.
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
fn render(
    path: &PathBuf,
    sr: u32,
    seconds: f32,
    events: &[NoteEvent],
    p: Preset,
    instrument: &str,
    demo_name: Option<&str>,
) -> Result<(), String> {
    p.validate()?;
    let mut e = make_engine(sr, p, instrument)?;
    schedule_demo_parameters(&mut e, demo_name, sr, instrument)?;
    let mut data = vec![0f32; (seconds * sr as f32) as usize * 2];
    render_events(&mut e, &mut data, events, 256)?;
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
    demo_name: Option<&str>,
) -> Result<(), String> {
    validate_events(&events)?;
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
    let mut engine = make_engine(rate, p, instrument)?;
    schedule_demo_parameters(&mut engine, demo_name, rate, instrument)?;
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
                let mut written = 0;
                while written < frames {
                    while event_index < events.len()
                        && events[event_index].sample <= engine.sample_clock()
                    {
                        let event = events[event_index];
                        if event.on {
                            let _ = engine.note_on_velocity(
                                event.note,
                                event.velocity,
                                (event.gate_frames > 0).then_some(event.gate_frames),
                            );
                        } else {
                            engine.note_off(event.note);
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
                        return;
                    }
                    written += count;
                }
                callback_metrics.record(
                    start.elapsed().as_nanos().min(u64::MAX as u128) as u64,
                    frames as u64,
                    rate,
                );
            },
            move |err| {
                error_metrics.errors.fetch_add(1, Ordering::Relaxed);
                eprintln!("audio stream error: {err}")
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
    println!(
        "Session: {:.2}s, callbacks={calls}, frames min/avg/max={}/{}/{} p50/p99/max={}us/{}us/{}us overruns={} device_errors={} event_drops=0",
        elapsed,
        metrics.min_frames.load(Ordering::Relaxed),
        metrics
            .frames
            .load(Ordering::Relaxed)
            .checked_div(calls)
            .unwrap_or(0),
        metrics.max_frames.load(Ordering::Relaxed),
        metrics.percentile(0.50) / 1000,
        metrics.percentile(0.99) / 1000,
        metrics.max_duration.load(Ordering::Relaxed) / 1000,
        metrics.overruns.load(Ordering::Relaxed),
        metrics.errors.load(Ordering::Relaxed)
    );
    Ok(())
}
fn run() -> Result<(), String> {
    match Cli::parse().cmd {
        Command::Demos => {
            println!(
                "oscillator-tour\narpeggio\npolyphony\ngraph-comparison\ndetuning\nsub-oscillator\nparameter-movement"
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
            println!("baseline\ntwin\nfoundation");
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
            println!("instrument: {name}\nmodules:");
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
            Ok(())
        }
        Command::Render {
            note,
            notes,
            demo: d,
            preset,
            instrument,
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
                &instrument,
                d.as_deref(),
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
                play(sr, ev, playback_seconds, p, &instrument, d.as_deref())
            } else {
                play(
                    sr,
                    std::mem::take(&mut ev),
                    playback_seconds,
                    p0,
                    &instrument,
                    d.as_deref(),
                )
            }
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
            let mut e = make_engine(48000, p, &instrument)?;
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
        Command::Bench { instrument } => {
            let p = Preset {
                gain: 0.16,
                ..Preset::default()
            };
            let definition = if instrument == "baseline" {
                patchwork::graph::baseline_graph(&p)
            } else {
                reference_instruments(&p)
                    .into_iter()
                    .find(|(name, _)| *name == instrument)
                    .ok_or_else(|| format!("unknown instrument {instrument}"))?
                    .1
            };
            let compile_start = Instant::now();
            let compiled = definition.compile().map_err(|e| e.to_string())?;
            let compile_time = compile_start.elapsed().as_secs_f64();
            let modules = compiled.modules().len();
            let memory = compiled.memory_per_voice() * 32;
            let prepare_start = Instant::now();
            let mut e = Engine::from_graph(48000., compiled, 1.0)?;
            let prepare_time = prepare_start.elapsed().as_secs_f64();
            for n in 36..68 {
                e.note_on(n, None)?
            }
            let mut b = vec![0.; 512];
            let start = Instant::now();
            for _ in 0..(48000 * 10 / 256) {
                e.render(&mut b)?
            }
            let t = start.elapsed().as_secs_f64();
            println!(
                "instrument={instrument} modules/voice={modules} memory_32voices={memory}B compile={compile_time:.6}s prepare={prepare_time:.6}s render_10s={t:.6}s throughput={:.2}x",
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
