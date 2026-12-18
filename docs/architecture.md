# Architecture

Status: Core-first Rust migration, M1.R.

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
- Future graph execution.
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

## 4. Future modular synthesis

The modular engine is based on five conceptual abstractions:

| Abstraction | Responsibility |
|---|---|
| Module | Executable signal or event processing |
| Port | Typed input or output |
| Connection | Signal or event routing |
| Graph | Connected modules and execution dependencies |
| Parameter | Configurable musical or processing behaviour |

Ports distinguish audio, control and musical events.

Compound modules encapsulate graphs behind explicit ports and exposed parameters or macros.

Compound modules may contain other compound modules.

Execution scopes distinguish per-voice, shared instrument and song-level state.

Internal sequencers may have independent cycle lengths and explicit clock, reset and triggering policies.

Cross-track routing may carry audio, modulation and musical events.

Processing order is derived from dependencies rather than track display order.

Feedback requires explicit delay semantics.

Graph execution will be specified in M2.

Do not implement speculative graph abstractions during M1.R.

## 5. Runtime ownership

### Non-real-time domain

Owns:

- Editable musical definitions.
- Parameter validation.
- Persistence.
- Analysis.
- CLI or future UI state.
- Device lifecycle.
- Future graph preparation.

This domain may allocate memory and perform I/O.

### Real-time domain

Owns:

- Active voices.
- Oscillator and envelope state.
- Sample clock.
- Event execution.
- Rendering buffers.
- Future executable DSP graphs.

This domain performs bounded work and must not allocate, deallocate, block, log or perform I/O during rendering.

### Communication

Use bounded nonblocking queues for live commands and telemetry where required.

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
| Future terminal rendering | Ratatui |
| Future terminal events | Crossterm |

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

The terminal workspace must reuse the musical definitions and engine established by earlier milestones.

Do not introduce terminal infrastructure before M4.

## 10. Roadmap

- M0: Native audio feasibility, Zig.
- M1: Interactive synthesis laboratory, Zig.
- M1.R: Rust engine foundation.
- M2: Modular synthesis and musical character.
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