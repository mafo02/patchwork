# Architecture

Status: Core-first Rust engine with typed modular graph, subtractive synthesis, responsive audition and per-voice modulation, M2.5.

## 1. Architectural intent

Patchwork is a native musical engine with a future terminal-based creative workspace.

The long-term vision remains a tracker-first composition experience with modular instruments and generative musical behaviour.

The implementation strategy is core first.

Develop and validate musical capabilities independently of presentation and physical audio devices.

## 2. Logical boundaries

### Musical definitions

Describe musical intent using validated data.

Examples include:

- Presets.
- Instrument definitions.
- Musical events.
- Parameters.
- Future patches, patterns and songs.

Definitions are distinct from mutable execution state.

### Musical engine

Owns musical execution.

Responsibilities include:

- DSP primitives.
- Oscillator and envelope state.
- Voice management.
- Sample-time event processing.
- Typed graph compilation and execution.
- Future transport and sequencing.

The engine accepts validated definitions and events and renders audio into caller-provided buffers.

The engine has no dependency on terminal rendering, audio device APIs or filesystem access.

### Audio adapter

Connects the musical engine to physical audio devices through CPAL.

Owns device selection, negotiated configuration and callback integration.

### Offline adapter

Renders audio without a physical device.

Uses the same musical engine as live playback.

WAV encoding and file operations occur outside the engine.

### Analysis

Provides spectral measurements and signal statistics.

Analysis may allocate memory and use RustFFT.

Analysis must not execute inside the real-time rendering callback.

### CLI

Provides convenient access to musical capabilities.

Responsible for argument parsing, loading definitions, invoking the engine and presenting results.

The CLI contains no musical processing logic.

### Instrument audition application (M2.3)

Provides a focused Ratatui/Crossterm keyboard performance adapter around the existing engine. The app owns requested instrument selection, keyboard state, performance mode, octave, gate and volume controls. It displays the instrument and voice state acknowledged by the audio callback separately from the latest request. This is a limited audition view, not the M4 terminal workspace.

### Musical responsiveness (M2.4)

The audition adapter maps two complete chromatic keyboard rows to note actions and provides Nordic-friendly arrow-key instrument and octave selection. It publishes each command to the existing bounded queue without waiting for a terminal redraw. A bounded input batch limits redraw work during bursts. A timing ring correlates terminal event receipt, command publication and callback-boundary application; the UI retains a rolling window and reports percentiles. The callback also reports its actual frame sizes. These clocks exclude physical key actuation, terminal transport, device scheduling and acoustic output.

CPAL's default buffer remains the default unless one of 64, 128, 256 or 512 frames is explicitly requested. The adapter reports the request and actual callback frames; unsupported fixed sizes fail clearly. `bench-response` drives the same command path with deterministic event schedules and produces JSON and human reports. Its paced callbacks and in-memory UI-pressure render are simulations, not physical audio evidence. See [musical responsiveness](architecture/musical-responsiveness.md) and [M2.4 results](dsp/rust-m2.4.md).

### Future terminal workspace

Provides interactive editing, composition, visualization and performance.

Uses the same musical engine and definitions as the CLI.

Does not introduce a separate musical execution model.

## 3. Musical model

Songs arrange patterns.

Patterns contain tracks and timestamped notes, gates and parameter changes.

Instruments define musical behaviour independently of tracks.

An instrument is an encapsulated, reusable musical system, not necessarily a sound generator.

Voice policies may support monophonic, legato, polyphonic and overlapping one-shot execution.

Tracks may reference the same instrument definition without implicitly sharing mutable voice state.

Explicit notes, internal sequencing, generative behaviours and cross-track interactions can coexist.

## 4. Modular graph execution (M2.1–M2.2)

The modular engine is based on five conceptual abstractions:

| Abstraction | Responsibility |
|---|---|
| Module | Executable signal or event processing |
| Port | Typed input or output |
| Connection | Signal or event routing |
| Graph | Connected modules and execution dependencies |
| Parameter | Configurable musical or processing behaviour |

Ports distinguish audio, control and musical events.

The graph catalogue has seventeen module types: NoteInput, Oscillator, ADSR, Constant, Mixer, Amplifier, Output, Noise, Multimode Filter, Control Scale, Control Mixer, LFO, Random Control, Sample and Hold, Control Multiply, Control Curve and Pitch Ratio. The compiler validates module parameters, typed ports, connection direction, required inputs, voice lifecycle and resource limits. It resolves connections into an immutable execution plan with deterministic topological ordering and rejects cycles.

Each of the 32 voices owns an independent, preallocated instance of the same compiled graph, including separate oscillator, noise, filter, envelope, LFO, random and sample-and-hold state. Execution is sample-by-sample in topological order, with module values stored in per-instance arrays. Module parameters can be updated at sample timestamps without rebuilding the graph. Note events target each voice's lifecycle ADSR; additional envelopes receive note events through their connections. Baseline presets and all twelve reference instruments use this executor. LFO phase uses the engine sample clock with retrigger, per-voice continuous or deterministic randomized policies; no modulation state is shared between voices.

Control ports carry explicit units (`Hertz`, `Normalized`, `Bipolar`, `Unitless`, `Semitones`, `Cents` or `Quality`). Compiler validation checks multiplication dimensions, and pitch conversion turns cents/semitones into a unitless ratio before multiplication by note frequency. Nonlinear curves map normalized controls to declared ranges. Connected oscillator frequency/pulse-width and filter cutoff inputs are applied directly per sample so continuous modulation is not softened by static-parameter smoothing. Dynamic TPT filter cutoffs use a sample-rate-specific 8,193-point tangent lookup prepared before playback; unmodulated graph nodes do not allocate one. The table path is covered by numerical comparison against exact tangent evaluation.

The compiled graph and engine are prepared before playback. The render path follows resolved module indices and preallocated storage; it does not parse names, allocate buffers, or walk the original connection list. Summed voices use calibrated instrument output gain without active-voice normalization; master gain follows the polyphonic sum. A final ceiling limiter reports clipping, while cumulative output statistics measure RMS, peak, internal and polyphonic levels. Filter parameters use a native TPT state-variable filter. Limits, gain calibration, DSP mathematics and resource costs are documented in [M2.1 graph notes](dsp/modular-graph.md) and [M2.2 DSP notes](dsp/m2.2.md).

Compound modules, shared instrument execution, internal sequencers, cross-track routing, feedback and dynamic graph replacement remain future work. Graph serialization and editing are explicitly outside M2.1.

## 5. Runtime ownership

### Non-real-time domain

Owns:

- Editable musical definitions.
- Parameter validation.
- Persistence.
- Analysis.
- CLI or future UI state.
- Device lifecycle.
- Graph compilation and runtime preparation.

This domain may allocate memory and perform I/O.

### Real-time domain

Owns:

- Active voices.
- Oscillator and envelope state.
- Sample clock.
- Event execution.
- Rendering buffers.
- Prepared graph instances and sample-time event execution.

This domain performs bounded work and must not allocate, deallocate, block, log or perform I/O during rendering.

### Communication

Use bounded nonblocking queues for live commands and telemetry where required. M2.3 uses separate 256-command and 32-observation SPSC rings; the UI is command producer/observation consumer, and the audio callback is command consumer/observation producer. The callback drains at most 64 commands at each callback boundary. A panic generation counter sits outside the queue so a saturated queue cannot prevent panic and stale queued commands cannot restart voices. Failed note releases request panic; observation overflow drops the newest report and increments an atomic counter. Instrument graphs and their 32-voice engines are compiled and prepared before stream creation; callback activation switches indices and uses a bounded 128-frame crossfade.

Prepare and validate command payloads outside the callback.

Safety-critical actions, including panic, must not depend exclusively on a potentially full command queue.

Observation data may be dropped when consumers cannot keep up.

Future graph replacement must transfer ownership safely and reclaim retired graphs outside the callback.

## 6. Deterministic execution

Live and offline rendering use the same DSP and musical execution code.

Musical timing is expressed in sample time.

Identical initial state and event streams should produce reproducible results on the same supported platform and build.

Rendering behaviour should be independent of block partitioning.

Cross-platform floating-point bit equality is not required.

Document numerical differences where relevant.

## 7. Source organization

Start with one Cargo package containing a library and executable.

Suggested structure:

    src/
      lib.rs
      main.rs
      dsp/
      engine/
      audio/
      analysis/
      preset/
      cli/
    tests/
    presets/
    demos/
    docs/

The library exposes the musical engine.

The executable provides the CLI.

The structure is illustrative, not mandatory.

Prefer cohesive modules over empty architectural layers.

Split into separate crates only when justified by actual dependency or ownership boundaries.

## 8. Technology

| Component | Technology |
|---|---|
| Application and DSP | Rust |
| Build and dependencies | Cargo |
| CLI argument parsing | Clap |
| Audio device integration | CPAL |
| Spectral analysis | RustFFT |
| WAV output | Hound |
| Serialization | Serde |
| Nonblocking transport | rtrb |
| Limited M2.3–M2.4 instrument audition | Ratatui and Crossterm |
| Future M4 terminal workspace | Ratatui and Crossterm |

Use compatible stable versions.

Pin the toolchain and commit Cargo.lock.

Primary platform: macOS ARM64.

## 9. Future terminal workspace

The intended views include:

- Instrument.
- Scope.
- Presets.
- Patch.
- Tracker.
- Song.
- Mixer.

The existing visual mockups are design references, not implementation requirements.

The terminal workspace must reuse the musical definitions and engine established by earlier milestones. The limited M2.3–M2.4 instrument audition is the only pre-M4 terminal interface; do not expand it into the full workspace before M4.

## 10. Roadmap

- M0: Native audio feasibility, Zig.
- M1: Interactive synthesis laboratory, Zig.
- M1.R: Rust engine foundation.
- M2.1: Typed modular instrument graphs.
- M2.2: Subtractive synthesis and musical character.
- M2.3: Interactive instrument audition.
- M2.4: Performance responsiveness and playability.
- M2.5: Modulation and evolving sounds.
- M2.6: Declarative instrument definitions.
- M2.7: Musical reference instrument collection.
- M3: Compound instruments and musical systems.
- M4: Terminal workspace.
- M5: Tracker and pattern sequencing.
- M6: Song arrangement, mixer and routing.
- M7: Generative composition and cross-track interactions.

Later milestones require separate specifications.

## 11. Historical implementation

The original Zig implementation is preserved under the Git tag zig-m1.

Its specifications, mathematical documentation and measurements remain historical records.

The Rust implementation must establish its own validation evidence.
