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
| Limited instrument audition (M2.3–M2.4) | Ratatui and Crossterm |
| Future terminal workspace (M4) | Ratatui and Crossterm |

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

M1.R established the Rust musical engine foundation. M2.1 established typed modular instrument graphs, and M2.2 added subtractive synthesis and musical character. M2.3 introduced focused instrument audition; M2.4 completed both playable keyboard rows, accessible performance controls, live timing diagnostics and repeatable responsiveness reports. M2.5 added per-voice modulation sources, typed control composition and five evolving reference instruments.

The original specifications and DSP notebook remain historical engineering records. M2.6 added programmatic atomic instrument definitions and a stereo graph after voice summation. M2.7 added the preallocated fractional delay, Delay and Chorus. M2.8 adds an eight-line FDN reverb, diffusion, predelay, early reflections and mid/side Stereo Width in that same graph. M2.8.1 hardens callback safety, parameter scheduling and persistence, panic and transitions, master gain ownership, negotiated sample-rate behavior, input validation and runtime diagnostics without adding musical features. The three M2.8 references are Velvet Circuit Chamber, Glass Tide Cathedral and Signal Drift Horizon; existing dry instruments and preset behavior are preserved.

The callback ownership, panic/reset, transition, parameter, output and timing contracts are documented in [runtime contracts](docs/architecture/runtime-contracts.md); M2.8.1 corrective evidence and unresolved findings are tracked in the [findings register](docs/reviews/m2.8.1-findings.md).

Build prerequisites are Rust 1.100.1 (pinned in `rust-toolchain.toml`), Cargo, `make`, and macOS command line tools required by CPAL. Cargo.lock pins resolved dependency versions.

```sh
make build
make test
make run
make audition
make offline
make bench
make spectral
make stress
```

The CLI supports `patchwork play --note A4 --wave saw --volume 0.8`, chords, graph selection and demonstrations. Run `patchwork audition` for keyboard performance and use the arrow keys to select any reference instrument, including Velvet Circuit Chamber, Glass Tide Cathedral and Signal Drift Horizon. Try `patchwork play --demo room-tour`, `patchwork play --demo cathedral-pad`, `patchwork play --demo spatial-echoes`, or render the long `reverb-tails` demonstration with `patchwork render --demo reverb-tails --output reverb-tails.wav`. `room-tour` plays one repeated phrase sequentially through small, medium and large rooms; `stereo-width` uses the same chorus phrase in consecutive narrow, unchanged and widened sections. `cathedral-pad` changes harmony four times beneath the long decay. `cargo run --release -- reverb-analysis` prints reproducible RT60, damping, stereo, density, energy, memory and throughput characterization. Existing time-domain examples include `delay-tour`, `ping-pong`, `chorus-pad`, `echo-tails` and `modulated-delay`; other examples include `evolving-pad`, fixed-seed `random-steps`, `stereo-motion`, `parallel-effects`, `modulation-tour`, `delayed-vibrato`, `pulse-width-sweep` and `rhythmic-modulation`. Use `patchwork bench --instrument glass-tide-cathedral --voices 0` to measure silent instrument-level reverb processing. A version-1 preset is selected with `--preset soft-sine`; the starting octave and volume use `--octave 1 --volume 0.7`. The two chromatic rows are `Z S X D C V G B H N J M ,` and `Q 2 W 3 E R 5 T 6 Y 7 U I`. Arrows select instruments and octaves; Tab cycles available modes; Space toggles Timed/Latch; F5–F8 adjust gate and volume; Esc panics and Ctrl-Q quits. `--buffer-frames 64|128|256|512` requests a fixed callback size, and `--diagnostics` prints live timing at exit. `patchwork bench-response` provides paced workloads with human and JSON reports; timed workloads run for 60 seconds by default (`--seconds` sets 60–3,600 seconds). These simulations are not physical latency measurements. See [the audition guide](docs/user/audition.md), [M2.8 reverb and spatial notes](docs/dsp/rust-m2.8.md), [diffusion](docs/dsp/diffusion.md), [reverb](docs/dsp/reverb.md), [Stereo Width](docs/dsp/stereo-width.md), [M2.7 delay and chorus notes](docs/dsp/rust-m2.7.md), [M2.6 stereo graph notes](docs/dsp/rust-m2.6.md), [M2.5 modulation and measurements](docs/dsp/rust-m2.5.md), [M2.4 responsiveness results](docs/dsp/rust-m2.4.md), [M2.3 audition design and acceptance notes](docs/milestones/M2.3.md), [M2.2 DSP and calibration notes](docs/dsp/m2.2.md), [M2.1 graph notes](docs/dsp/modular-graph.md) and [M1.R DSP notes](docs/dsp/rust-m1r.md).

The library exposes typed voice/stereo graph definitions, deterministic compilation, independent prepared instrument instances, preallocated polyphonic and effect execution, a pre-master stereo render boundary, validated presets, timed note events and block rendering without audio device or filesystem dependencies. The engine-wide `MasterOutput` applies volume once; volume is normalized from 0 to 1, with 1.0 as unity. Live output uses CPAL; start at a comfortable system level. The ten-minute `make stress` workload requires a physical CoreAudio device. Physical audio acceptance remains subject to device availability.

## Roadmap

| Milestone | Objective |
|---|---|
| M0 | Native audio feasibility, Zig |
| M1 | Interactive synthesis laboratory, Zig |
| M1.R | Rust engine foundation |
| M2.1 | Typed modular instrument graphs |
| M2.2 | Subtractive synthesis and musical character |
| M2.3 | Interactive instrument audition |
| M2.4 | Performance responsiveness and playability |
| M2.5 | Modulation and evolving sounds |
| M2.6 | Instrument-level stereo effects architecture |
| M2.7 | Time-domain effects (delay, chorus) |
| M2.8 | Reverb and spatial processing |
| M2.8.1 | Corrective runtime hardening |
| M2.9 | Ladder filters and saturation |
| Pre-M3 consolidation | Runtime correctness, performance and verification review |
| M3.0 | Named instrument composition |
| M3.1 | Declarative instrument definitions |
| M4 | Terminal workspace |
| M5 | Tracker and pattern sequencing |
| M6 | Song arrangement, mixer and routing |
| M7 | Generative composition and cross-track interactions |

Reference instruments are delivered incrementally with musical milestones; the former standalone collection milestone is replaced. Later M3.x work may add internal sequencers and further compound systems. The roadmap is provisional. Each milestone receives a separate implementation specification.

## Documentation

- [Architecture](docs/architecture.md)
- [Agent guidelines](AGENTS.md)
- [M2.4 milestone specification](docs/milestones/M2.4.md)
- [Audition user guide](docs/user/audition.md)
- [M2.4 responsiveness and DSP notes](docs/dsp/rust-m2.4.md)
- [M2.5 modulation and performance notes](docs/dsp/rust-m2.5.md)
- [M2.6 stereo graph DSP and performance notes](docs/dsp/rust-m2.6.md)
- [M2.7 delay-line, delay, chorus and performance notes](docs/dsp/rust-m2.7.md)
- [M2.8 reverb, diffusion, Stereo Width and performance notes](docs/dsp/rust-m2.8.md)
- [M2.8.1 runtime correctness and performance results](docs/engineering/rust-m2.8.1.md)
- [M2.9 ladder filters and saturation results](docs/dsp/rust-m2.9.md)
- [All-pass diffusion](docs/dsp/diffusion.md)
- [FDN reverb](docs/dsp/reverb.md)
- [Stereo Width](docs/dsp/stereo-width.md)
- [Fractional delay-line primitive](docs/dsp/delay-line.md)
- [Stereo Delay module](docs/dsp/delay.md)
- [Stereo Chorus module](docs/dsp/chorus.md)
- [LFO implementation notes](docs/dsp/lfo.md)
- [Modulation modules and units](docs/dsp/modulation.md)
- [Musical responsiveness architecture](docs/architecture/musical-responsiveness.md)
- [M2.2 DSP and calibration notes](docs/dsp/m2.2.md)
- [M2.1 modular graph notes](docs/dsp/modular-graph.md)
- [Rust M1.R DSP and validation](docs/dsp/rust-m1r.md)
- [Original M1 specification](docs/milestones/M1.md)
- [Historical DSP notebook](docs/dsp/README.md)

License: to be decided by the maintainer. Public visibility does not itself grant reuse rights.
