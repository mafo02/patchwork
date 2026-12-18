use std::{
    collections::{HashMap, HashSet},
    io::{self, Stdout},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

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
    Engine, Preset,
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

pub fn run_audition(
    preset: Preset,
    preset_label: Option<String>,
    instrument: Option<String>,
    octave: i8,
    volume: f32,
) -> Result<(), String> {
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
        let compiled = graph.compile().map_err(|error| error.to_string())?;
        engines.push(
            Engine::from_graph(sample_rate as f32, compiled, volume)
                .map_err(|error| error.to_string())?,
        );
        names.push(label);
    }
    let (mut client, audio) = realtime_channel(engines, selected, volume)?;
    let stream_errors = Arc::new(AtomicU64::new(0));
    let error_counter = stream_errors.clone();
    let mut realtime = Some(audio);
    let stream = device
        .build_output_stream(
            &device_config.into(),
            move |output: &mut [f32], _| {
                if let Some(audio) = realtime.as_mut() {
                    audio.process(output);
                } else {
                    output.fill(0.0);
                }
            },
            move |error| {
                error_counter.fetch_add(1, Ordering::Relaxed);
                eprintln!("audio stream error: {error}");
            },
            None,
        )
        .map_err(|error| error.to_string())?;
    stream.play().map_err(|error| error.to_string())?;

    let mut app = AuditionState::new(names, selected, volume);
    app.octave = octave;
    run_terminal(&mut app, &mut client, sample_rate, &stream_errors)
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
    stream_errors: &AtomicU64,
) -> Result<(), String> {
    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend).map_err(|error| error.to_string())?;
    let loop_result = event_loop(&mut terminal, app, client, sample_rate, stream_errors);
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
    loop_result
}

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut AuditionState,
    client: &mut patchwork::audition::AuditionClient,
    sample_rate: u32,
    stream_errors: &AtomicU64,
) -> Result<(), String> {
    let mut pressed_keys = HashSet::with_capacity(32);
    let mut held_notes = HashMap::with_capacity(32);
    let mut quit = false;
    while !quit {
        if let Some(observation) = client.latest_observation() {
            app.update_observation(observation);
        }
        terminal
            .draw(|frame| draw(frame, app, client, stream_errors.load(Ordering::Relaxed)))
            .map_err(|error| error.to_string())?;
        if !event::poll(UI_TICK).map_err(|error| error.to_string())? {
            continue;
        }
        match event::read().map_err(|error| error.to_string())? {
            Event::Key(key) => {
                if key.code == KeyCode::Esc {
                    app.apply(AuditionAction::Panic, client, sample_rate);
                    pressed_keys.clear();
                    held_notes.clear();
                    continue;
                }
                if key.kind == KeyEventKind::Release {
                    if let Some(note) = held_notes.remove(&key.code)
                        && app.mode == PerformanceMode::Hold
                    {
                        app.apply(AuditionAction::NoteUp(note), client, sample_rate);
                    }
                    pressed_keys.remove(&key.code);
                    continue;
                }
                if key.kind != KeyEventKind::Press || !pressed_keys.insert(key.code) {
                    continue;
                }
                quit = handle_key(
                    key.code,
                    key.modifiers,
                    app,
                    client,
                    sample_rate,
                    &mut held_notes,
                );
                if key.code == KeyCode::Char(' ') {
                    pressed_keys.clear();
                    held_notes.clear();
                }
            }
            Event::Resize(_, _) => {}
            _ => {}
        }
    }
    Ok(())
}

fn handle_key(
    key: KeyCode,
    modifiers: KeyModifiers,
    app: &mut AuditionState,
    client: &mut patchwork::audition::AuditionClient,
    sample_rate: u32,
    held_notes: &mut HashMap<KeyCode, u8>,
) -> bool {
    if key == KeyCode::Char('q') && modifiers.contains(KeyModifiers::CONTROL) {
        return true;
    }
    match key {
        KeyCode::Char('[') => select_instrument(app, client, -1, sample_rate),
        KeyCode::Char(']') => select_instrument(app, client, 1, sample_rate),
        KeyCode::Char(',') => app.apply(AuditionAction::ChangeOctave(-1), client, sample_rate),
        KeyCode::Char('.') => app.apply(AuditionAction::ChangeOctave(1), client, sample_rate),
        KeyCode::Char('-') => app.apply(AuditionAction::ChangeGate(-50), client, sample_rate),
        KeyCode::Char('=') | KeyCode::Char('+') => {
            app.apply(AuditionAction::ChangeGate(50), client, sample_rate)
        }
        KeyCode::Up => app.apply(AuditionAction::ChangeVolume(0.05), client, sample_rate),
        KeyCode::Down => app.apply(AuditionAction::ChangeVolume(-0.05), client, sample_rate),
        KeyCode::Char('1') => app.apply(
            AuditionAction::SetMode(PerformanceMode::Timed),
            client,
            sample_rate,
        ),
        KeyCode::Char('2') => app.apply(
            AuditionAction::SetMode(PerformanceMode::Latch),
            client,
            sample_rate,
        ),
        KeyCode::Char('3') => app.apply(
            AuditionAction::SetMode(PerformanceMode::Hold),
            client,
            sample_rate,
        ),
        _ => {
            if let Some(note) = key_note(key, app.octave) {
                held_notes.insert(key, note);
                app.apply(AuditionAction::NoteDown(note), client, sample_rate);
            }
        }
    }
    false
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
        _ => return None,
    };
    let note = 60_i16 + octave as i16 * 12 + semitone;
    (0..=127).contains(&note).then_some(note as u8)
}

fn draw(
    frame: &mut ratatui::Frame<'_>,
    app: &AuditionState,
    client: &patchwork::audition::AuditionClient,
    stream_errors: u64,
) {
    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(5),
            Constraint::Length(4),
            Constraint::Min(6),
            Constraint::Length(3),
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
            stream_errors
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
            Span::raw("Q 2 W 3 E R 5 T 6 Y 7 U  (upper octave)"),
        ]),
        Line::from(vec![
            Span::styled("Lower row  ", Style::default().fg(Color::Cyan)),
            Span::raw("Z S X D C V G B H N J M  (chromatic)"),
        ]),
        Line::from(
            "Press a row like a piano; in Hold mode physical key-release events stop notes.",
        ),
    ])
    .block(
        Block::default()
            .title("Keyboard performance")
            .borders(Borders::ALL),
    );
    frame.render_widget(notes, areas[3]);

    let controls = Paragraph::new(
        "1 timed  2 latch  3 hold  [ ] instrument  , . octave  - = gate  ↑ ↓ volume  Space/Esc panic  Ctrl-Q quit",
    )
    .block(Block::default().borders(Borders::ALL));
    frame.render_widget(controls, areas[4]);
}

fn dbfs(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * amplitude.log10()
    }
}

fn note_name(note: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[note as usize % 12], note / 12 - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_rows_are_chromatic_and_follow_octave() {
        let lower: Vec<_> = "zsxdcvgbhnjm"
            .chars()
            .map(|key| key_note(KeyCode::Char(key), 0).unwrap())
            .collect();
        assert_eq!(lower, (60..72).collect::<Vec<_>>());
        let upper: Vec<_> = ['q', '2', 'w', '3', 'e', 'r', '5', 't', '6', 'y', '7', 'u']
            .into_iter()
            .map(|key| key_note(KeyCode::Char(key), 0).unwrap())
            .collect();
        assert_eq!(upper, (72..84).collect::<Vec<_>>());
        assert_eq!(key_note(KeyCode::Char('z'), 1), Some(72));
        assert_eq!(key_note(KeyCode::Char('z'), 6), None);
    }
}
