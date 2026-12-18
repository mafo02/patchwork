use clap::{Parser, Subcommand};
use patchwork::{Engine, FFT_SIZE, NoteEvent, OscMode, Preset, Wave, analyze, render_events};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};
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
        #[arg(long, default_value = "A4")]
        note: String,
        #[arg(long, default_value = "saw")]
        wave: String,
    },
    Presets {
        #[command(subcommand)]
        cmd: PresetCommand,
    },
    Demos,
    Bench,
    Spectral,
    Stress {
        #[arg(long, default_value_t = 600)]
        seconds: u32,
    },
}
#[derive(Subcommand)]
enum PresetCommand {
    List,
    Validate { name: String },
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
        "arpeggio" => [60, 64, 67, 72, 67, 64, 60, 55]
            .iter()
            .enumerate()
            .map(|(i, &n)| NoteEvent {
                sample: i as u64 * beat,
                note: n,
                on: true,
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
                        gate_frames: beat * 3,
                    })
                }
            }
            v
        }
        "oscillator-tour" => {
            let mut v = vec![];
            for (i, w) in [Wave::Sine, Wave::Triangle, Wave::Saw, Wave::Pulse]
                .iter()
                .enumerate()
            {
                let _ = w;
                v.push(NoteEvent {
                    sample: i as u64 * beat * 2,
                    note: 69,
                    on: true,
                    gate_frames: beat * 3,
                })
            }
            v
        }
        _ => return Err("demos: oscillator-tour, arpeggio, polyphony".into()),
    };
    Ok((events, if name == "arpeggio" { 5. } else { 8. }))
}
fn stress_events(seconds: u32, sr: u32) -> Vec<NoteEvent> {
    let mut events = Vec::with_capacity(seconds as usize * 32);
    for beat in 0..seconds {
        for voice in 0..32u8 {
            events.push(NoteEvent {
                sample: beat as u64 * sr as u64 + voice as u64 * (sr as u64 / 256),
                note: 36 + ((voice as u32 * 7 + beat * 3) % 60) as u8,
                on: true,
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
) -> Result<(), String> {
    p.validate()?;
    let mut e = Engine::new(sr as f32, p)?;
    let mut data = vec![0f32; (seconds * sr as f32) as usize * 2];
    render_events(&mut e, &mut data, events, 256);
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
fn render_oscillator_tour(path: &PathBuf, sr: u32, mut preset: Preset) -> Result<(), String> {
    let segments = [
        (Wave::Sine, OscMode::Naive, 69),
        (Wave::Triangle, OscMode::Naive, 69),
        (Wave::Saw, OscMode::Naive, 69),
        (Wave::Pulse, OscMode::Naive, 69),
        (Wave::Saw, OscMode::Naive, 93),
        (Wave::Saw, OscMode::Polyblep, 93),
    ];
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: sr,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).map_err(|error| error.to_string())?;
    for (waveform, mode, note) in segments {
        preset.waveform = waveform;
        preset.oscillator_mode = mode;
        let mut engine = Engine::new(sr as f32, preset.clone())?;
        engine.note_on(note, None)?;
        let mut block = vec![0.0; 256 * 2];
        for _ in 0..(sr * 2 / 256) {
            engine.render(&mut block);
            for sample in &block {
                writer
                    .write_sample((sample.clamp(-1.0, 1.0) * 32767.0) as i16)
                    .map_err(|error| error.to_string())?;
            }
        }
    }
    writer.finalize().map_err(|error| error.to_string())
}
fn play(sr: u32, events: Vec<NoteEvent>, seconds: f32, p: Preset) -> Result<(), String> {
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
    let mut engine = Engine::new(rate as f32, p)?;
    let mut event_index = 0usize;
    let stream = device
        .build_output_stream(
            &config.into(),
            move |out: &mut [f32], _| {
                let frames = out.len() / 2;
                let mut written = 0;
                while written < frames {
                    while event_index < events.len()
                        && events[event_index].sample <= engine.sample_clock()
                    {
                        let event = events[event_index];
                        if event.on {
                            let _ = engine.note_on(
                                event.note,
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
                    engine.render(&mut out[written * 2..(written + count) * 2]);
                    written += count;
                }
            },
            |err| eprintln!("audio stream error: {err}"),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    println!("Live output: {rate} Hz, {channels} channels; requested {sr} Hz. Ctrl-C to stop.");
    std::thread::sleep(Duration::from_secs_f32(seconds.max(0.1)));
    drop(stream);
    Ok(())
}
fn run() -> Result<(), String> {
    match Cli::parse().cmd {
        Command::Demos => {
            println!("oscillator-tour\narpeggio\npolyphony");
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
        Command::Render {
            note,
            notes,
            demo: d,
            preset,
            wave: w,
            output,
            sample_rate,
            seconds,
        } => {
            if d.as_deref() == Some("oscillator-tour") {
                render_oscillator_tour(&output, sample_rate, load_preset(preset)?)?;
                println!("Wrote oscillator tour: {}", output.display());
                return Ok(());
            }
            let (ev, dur) = material(note, notes, d, sample_rate, 500)?;
            let mut p = load_preset(preset)?;
            if let Some(w) = w {
                p.waveform = wave(&w)?
            }
            render(&output, sample_rate, seconds.min(dur), &ev, p)?;
            println!("Wrote {}", output.display());
            Ok(())
        }
        Command::Play {
            note,
            notes,
            demo: d,
            preset,
            wave: w,
            seconds,
            gate_ms,
        } => {
            let sr = 48000;
            let (mut ev, _) = material(note, notes, d, sr, gate_ms)?;
            let p0 = load_preset(preset)?;
            if let Some(w) = w {
                let mut p = p0;
                p.waveform = wave(&w)?;
                play(sr, ev, seconds, p)
            } else {
                play(sr, std::mem::take(&mut ev), seconds, p0)
            }
        }
        Command::Analyze { note, wave: w } => {
            let p = Preset {
                waveform: wave(&w)?,
                ..Preset::default()
            };
            let ev = vec![NoteEvent {
                sample: 0,
                note: midi(&note)?,
                on: true,
                gate_frames: 0,
            }];
            let mut e = Engine::new(48000., p)?;
            let mut x = vec![0.; FFT_SIZE * 2];
            render_events(&mut e, &mut x, &ev, 256);
            let mono: Vec<f32> = x.as_chunks::<2>().0.iter().map(|frame| frame[0]).collect();
            let (pk, rms, hz) = analyze(&mono, 48000.);
            println!(
                "peak={pk:0.5} RMS={rms:0.5} dominant={hz:0.2} Hz resolution={:0.2} Hz",
                48000. / FFT_SIZE as f32
            );
            Ok(())
        }
        Command::Bench => {
            let p = Preset {
                gain: 0.16,
                ..Preset::default()
            };
            let mut e = Engine::new(48000., p)?;
            for n in 36..68 {
                e.note_on(n, None)?
            }
            let mut b = vec![0.; 512];
            let start = Instant::now();
            for _ in 0..(48000 * 10 / 256) {
                e.render(&mut b)
            }
            let t = start.elapsed().as_secs_f64();
            println!(
                "48 kHz, 256 frames, 32 held sine voices: {t:0.6}s, {:0.2}x realtime",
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
        Command::Stress { seconds } => play(
            48000,
            stress_events(seconds, 48000),
            seconds as f32,
            load_preset(None)?,
        ),
    }
}
fn main() {
    if let Err(e) = run() {
        eprintln!("patchwork: {e}");
        std::process::exit(2)
    }
}
