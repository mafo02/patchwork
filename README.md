# patchwork

**Compose notes. Compose sounds. Compose behaviours.**

Patchwork is a native musical engine and future terminal-based tracker written in Rust.

It is equally an exercise in DSP and a creative instrument, inspired by the immediacy of programming the C64 SID, the vertical composition workflow of ProTracker and OctaMed, and the expressive possibilities of modular synthesis.

## Vision

The tracker will be the primary composition interface.

Instruments may be simple oscillators or reusable musical systems containing synthesis, effects, sequencers and other instruments.

Explicit notes, generative behaviours and interactions between tracks can coexist.

Complexity is available, never mandatory.

## Development philosophy

**Core first. Interface second.**

Develop the musical engine independently of its eventual user interface.

Every musical capability must be accessible programmatically without requiring a terminal or physical audio device.

Use a lightweight CLI for experimentation, auditioning, offline rendering and validation.

Build what makes Patchwork unique. Borrow established infrastructure.

- Own synthesis, modulation, sequencing and musical behaviour.
- Reuse established libraries for device integration, serialization and spectral analysis.
- Prioritize development velocity, musical quality and predictable execution.
- Prefer readable implementations and explainable DSP mathematics.
- Avoid speculative abstractions.
- Deliver small, audible milestones.

## Technology

| Responsibility | Technology |
|---|---|
| Language | Rust, stable |
| Build and dependencies | Cargo |
| Command-line interface | Clap |
| Audio device integration | CPAL |
| Musical engine and DSP | Native Rust |
| Spectral analysis | RustFFT |
| WAV export | Hound |
| Serialization | Serde |
| Nonblocking queues | rtrb |
| Future terminal UI | Ratatui and Crossterm |

The primary development platform is macOS ARM64.

## Development loop

1. Define a sound or musical behaviour.
2. Audition it through the CLI.
3. Render it offline.
4. Inspect and measure the result.
5. Refine it.

Each musical milestone should include reproducible demonstrations alongside automated tests and performance measurements.

## Status

The original Zig implementation completed M0 and M1 and is preserved under the Git tag `zig-m1`.

M1.R established the Rust musical engine foundation. The active milestone is M2.1, adding typed modular instrument graphs.

The original specifications and DSP notebook remain historical engineering records.

Build prerequisites are Rust 1.100.1 (pinned in `rust-toolchain.toml`), Cargo, `make`, and macOS command line tools required by CPAL. Cargo.lock pins resolved dependency versions.

```sh
make build
make test
make run
make offline
make bench
make spectral
make stress
```

The lightweight CLI supports `patchwork play --note A4 --wave saw`, chords with `--notes C4,E4,G4`, graph selection and demonstrations. `patchwork instruments list` and `patchwork instruments inspect foundation` show the Baseline, Twin and Foundation graphs. Render WAV without a device using `patchwork render --demo graph-comparison --instrument twin --output twin.wav`; other demonstrations cover oscillator behaviour, detuning, sub-oscillation and scheduled parameter movement. Other commands include `analyze`, `presets`, `demos`, `bench`, `spectral` and `stress`. See `patchwork --help`, [M2.1 modular graph notes](docs/dsp/modular-graph.md) and [M1.R DSP notes](docs/dsp/rust-m1r.md).

The library exposes typed graph definitions, deterministic compilation, preallocated polyphonic execution, validated presets, timed note events and block rendering without audio device or filesystem dependencies. Live output uses CPAL; start at low system volume. The ten-minute `make stress` workload requires a physical CoreAudio device. The current environment reports no CoreAudio devices, so physical audio acceptance remains outstanding.

## Roadmap

| Milestone | Objective |
|---|---|
| M0 | Native audio feasibility, Zig |
| M1 | Interactive synthesis laboratory, Zig |
| M1.R | Rust engine foundation |
| M2 | Modular synthesis and musical character |
| M3 | Compound instruments and musical systems |
| M4 | Terminal workspace |
| M5 | Tracker and pattern sequencing |
| M6 | Song arrangement, mixer and routing |
| M7 | Generative composition and cross-track interactions |

The roadmap is provisional. Each milestone receives a separate implementation specification.

## Documentation

- [Architecture](docs/architecture.md)
- [Agent guidelines](AGENTS.md)
- [Active milestone](docs/milestones/M2.1.md)
- [M2.1 modular graph notes](docs/dsp/modular-graph.md)
- [Rust M1.R DSP and validation](docs/dsp/rust-m1r.md)
- [Original M1 specification](docs/milestones/M1.md)
- [Historical DSP notebook](docs/dsp/README.md)

License: to be decided by the maintainer. Public visibility does not itself grant reuse rights.
