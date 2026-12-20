# Patchwork — project state

Snapshot: 2026-12-19, M2.8.1 implemented and validated offline on local `main`.

This document is a lightweight coordination snapshot, not an implementation specification. Check the current repository before using it for milestone decisions.

## Current position

- Repository: [mafo02/patchwork](https://github.com/mafo02/patchwork).
- M2.8: accepted; validation and measurements are recorded in [M2.8 engineering results](dsp/rust-m2.8.md). Formal CoreAudio hardware stress validation remains pending.
- M2.8.1: corrective implementation and automated/offline validation complete; local commit on `main`, not pushed. Results and open acceptance are in [engineering results](engineering/rust-m2.8.1.md) and the [findings register](reviews/m2.8.1-findings.md).
- Next planned milestone: M2.9 — dynamics and tonal processing.
- Primary development and listening platform: macOS ARM64, Apple M1.
- Technology: native Rust, Cargo, CPAL, Clap; Ratatui/Crossterm only for limited audition until M4. Consult the current pinned toolchain in the repository.
- Deferred structural debt remains: decomposing `graph/mod.rs`, `main.rs` and `response_bench.rs`, catalogue extraction, general parameter/error architecture, and broad CLI or presentation redesign. M2.8.1 fixes stayed local and focused.

## Established musical capabilities

| Milestone | Outcome |
|---|---|
| M0–M1 | Native audio feasibility and synthesis laboratory in Zig; preserved under tag `zig-m1`. |
| M1.R | Rust musical engine foundation. |
| M2.1–M2.2 | Typed modular voice graphs, polyphony and subtractive synthesis. |
| M2.3–M2.4 | Keyboard audition, live command handling and responsiveness measurements. |
| M2.5 | Per-voice modulation, typed control composition and evolving reference instruments. |
| M2.6 | Atomic instrument definitions, independent stereo effect graphs, shared free-running modulation, serial/parallel routing and a pre-master output boundary. |
| M2.7 | Preallocated fractional delay, stereo Delay/Chorus, independent effect tails and three reference instruments. |
| M2.8 | Eight-line FDN reverb, diffusion, damping, predelay, early reflections, mid/side width, three reference instruments and offline demonstrations. |
| M2.8.1 | Corrective runtime hardening for callback safety, reusable parameter scheduling, parameter persistence, panic and transition semantics, gain ownership, sample rates, validation, diagnostics and benchmark correctness; no new musical capabilities. |

## Current architecture

An atomic instrument combines a mono voice graph and optional stereo effects graph. The prepared definition is immutable; each runtime instance owns its independent 32-voice pool and effects state.

Signal flow: voice execution → calibrated polyphonic sum → stereo conversion → instrument effects graph → pre-master stereo output → engine-wide master output.

The stereo graph ticks once per output frame even when no voices are active. It supports explicit mixers for parallel routing and rejects graph-level cycles. Ordinary note release continues instrument processing; hard panic and audition switching reset effect history after fade in O(1). Delay storage is preallocated, bounded to 16 MiB per graph, and accounted outside the polyphonic voice pool. M2.8 adds per-instance FDN reverberation and stateless mid/side width processing. Master gain and the final output ceiling are applied once, after any audition crossfade.

## M2.6 baseline and M2.7 validation

M2.6 baseline figures are in [M2.6 engineering notes](dsp/rust-m2.6.md). M2.7 before/after figures, actual checks and deviations are in [M2.7 engineering notes](dsp/rust-m2.7.md).

Key M2.6 finding addressed during M2.7: the response benchmark accidentally assigned `tremor-stereo` effects to every instrument-bank entry. M2.7 fixes the per-entry ID mapping; historical response bank-switch numbers need that context.

- Three legacy WAV demonstrations match M2.5 byte for byte.
- `cargo fmt --all -- --check`, `cargo test` and `make test` passed (65 library tests and 12 binary tests); `cargo clippy --all-targets -- -D warnings` and `cargo build --release` passed.
- Five M2.7 demonstrations rendered; all had zero clips and nonfinite samples. `delay-tour` rendered byte-identically twice. The six-second `echo-tails` render peaked at −25.87 dBFS.
- Review follow-up corrected Signal Drift Echo's double-scaled delay modulation and enforced exact one-frame minimum Delay behavior from 8–384 kHz; regression tests cover both.
- `ping-pong` and `modulated-delay` now use distinct sparse-short and sustained-long note schedules. Their 9 s / 18 s Release renders had peak/RMS 0.23498/0.03837 and 0.29042/0.07605, with zero clips/nonfinites.
- Release `rapid-run` comparisons for Glass Tide and Glass Tide Echo at 128/256 frames each applied all 877 commands. Callback p50/p99 were 1,973/2,622 μs vs 2,047/2,647 μs at 128; 3,921/5,043 μs vs 4,035/5,047 μs at 256. Full percentiles, maxima and simulated deadline counts are recorded in [M2.7 engineering notes](dsp/rust-m2.7.md).
- Three-run release benchmarks cover seven instruments at 0/1/4/16/32 voices. Existing comparable M2.6 paths remained within the 10% investigation threshold; see the full table and caveats in [M2.7 engineering notes](dsp/rust-m2.7.md).
- Four representative M2.6 WAVs (dry arpeggio/modulation plus existing stereo motion/parallel) match M2.7 byte-for-byte.
- Populated-history panic recovery simulation at 128/256 frames had zero deadline misses and max callbacks 53.75/57.04 μs. Glass Tide Echo `rapid-run` had 308 misses at 128 frames and 43 at 256 frames; its 256-frame p99 was 5.106 ms against a 5.333 ms simulated deadline. This is a paced simulation and indicates the Glass Tide voice graph is CPU-heavy under that event load.

The maintainer has completed subjective musical acceptance. `system_profiler SPAudioDataType` returned an empty Devices list; live audition failed before stream startup with the CoreAudio backend message `An unknown error unknown to the coreaudio-rs API occurred`. Formal hardware stress validation remains pending. On a device host, validate stereo separation, feedback decay, effect tails, switching/panic, 64/128/256-frame audition and ten-minute stress.

## M2.8 validation and acceptance

- `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`, `make test` and `git diff --check` were run for M2.8; detailed counts and characterization are in [M2.8 engineering results](dsp/rust-m2.8.md).
- The corrected M2.7 48 kHz/256-frame release baseline was measured before implementation. The post-implementation three-run matrix includes 0/1/4/16/32 voices, memory, output levels, clipping and nonfinite counts. Existing effects paths remained within the 10% investigation threshold; reverb and width costs are measured separately.
- Five new demonstrations rendered deterministically with no clipped or nonfinite samples. `reverb-analysis` characterized nominal RT60 from 0.5–12 seconds and frequency-dependent damping.
- Review follow-up changed `room-tour` and `stereo-width` to consecutive single-setting sections that reuse identical event material, added four chord changes to `cathedral-pad`, and corrected the populated-history reset measurement. Engine-level tests now verify audible idle tails and clearing through panic and instrument switching.
- Five representative M2.7 demonstrations (`arpeggio`, `delay-tour`, `chorus-pad`, `ping-pong`, `modulated-delay`) rendered byte-for-byte identically using M2.8.
- Maintainer subjective musical acceptance of M2.8 is complete. Formal hardware stress acceptance is still pending because `system_profiler SPAudioDataType` reports no audio devices on this host.
- Paced response simulations cover 128- and 256-frame workloads. They establish callback timing and recovery behavior only; they do not prove physical callback deadlines or hardware underrun behavior.
- Physical output acceptance is unavailable on this host. Live CoreAudio audition and the ten-minute stress run remain outstanding.

## M2.8.1 validation and acceptance

- Baseline checks and 105 offline release benchmarks were captured at `19f5361` before implementation; the same seven-instrument, five-voice-count, three-run matrix and Glass Tide Cathedral 128/256-frame response scenario were repeated afterward. Comparison and limitations are in the M2.8.1 engineering report.
- `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (93 library, 20 binary and one callback allocation integration test), `cargo build --release`, `make test` and `git diff --check` passed.
- Selected callback allocation/deallocation tests measured zero allocations and frees across rendering, parameter, invalid-input, effects, activation, panic and reset paths. This is path coverage, not an absolute proof for every callback-reachable operation.
- Seven representative M2.8 renders match byte-for-byte before and after the correction. M2.7 compatibility is preserved through the unchanged M2.8 golden renders.
- Paced rapid-run callback p50 increased about 1–2.3% after; deadline exceedance counts also increased. The simulation is host-sensitive and cannot be treated as hardware latency. Full before/after details are documented.
- Maintainer subjective acceptance of M2.8 remains complete. Focused listening for M2.8.1 transition/panic behavior is pending. `system_profiler SPAudioDataType` reports no devices, so live CoreAudio and formal hardware stress acceptance remain unavailable.

Suggested starting commands on the maintainer's Mac:

```sh
cargo run --release -- audition --instrument velvet-circuit-chorus --buffer-frames 128 --diagnostics
cargo run --release -- audition --instrument glass-tide-echo --buffer-frames 128 --diagnostics
cargo run --release -- audition --instrument signal-drift-echo --buffer-frames 128 --diagnostics
cargo run --release -- stress --instrument glass-tide-echo --seconds 600
```

## Direction and next decisions

Agreed: complete the instrument effects pipeline before exposing interactive patch editing. Prefer precise, reusable instruments and then compose complete named instruments rather than flattening every DSP module into a huge graph.

Keep the instrument graph and engine master as distinct lifecycle stages. Effect modules own their buffers and state; graph feedback stays local to Delay so the graph remains acyclic.

Future named composition should permit a parent such as "Full Mental Overdrive" to contain three independent instances of "Velvet Circuit". Repeated references share immutable definitions, not mutable voices, modulation or effects state. The parent mixes child pre-master stereo outputs and may apply its own effects. Recursive composition, layer controls, resource limits and definition format remain future design/implementation work.

## Roadmap

| Milestone | Objective |
|---|---|
| M2.7 | Time-domain effects (delay, chorus) |
| M2.8 | Reverb and spatial processing |
| M2.8.1 | Corrective runtime hardening |
| M2.9 | Ladder filters and saturation |
| Before M3 | Runtime correctness, performance and verification consolidation |
| M3.0 | Named instrument composition |
| M3.1 | Declarative instrument definitions |
| Later M3.x (if needed) | Internal sequencers and further compound systems |
| M4 | Terminal workspace |
| M5 | Tracker and pattern sequencing |
| M6 | Song arrangement, mixer and routing |
| M7 | Generative composition and cross-track interactions |

The roadmap is provisional. No future milestone is considered specified or implemented merely because it appears here.

## Repository snapshots in this starter pack

Retrieved from `main` on 2026-12-19; Git blob identifiers identify the exact source contents.

| Project attachment | Repository path | Blob SHA |
|---|---|---|
| README.md | README.md | 129dc187329628bb6028ca9a6d0d54e88cb3fe8d |
| AGENTS.md | AGENTS.md | 545bb514f8892ca528db8ae77eea3f1cc042cde6 |
| architecture.md | docs/architecture.md | 5d7a1a26b98281d30faea238608f1f650b077aa8 |

The current repository takes precedence over these snapshots. Update this state summary after milestone completion or acceptance changes.

## M2.9 implementation snapshot

- Added four-stage transistor-inspired and three-stage diode-inspired ladder nodes plus reusable mono and stereo Soft/Polynomial/Asymmetric saturation.
- Added Acid Wire II, Copper Ladder and Velvet Circuit Driven, and filter-tour, resonance-sweep, acid-sequence, saturation-tour and ladder-pad demonstrations.
- Deterministic reference compilation and render tests pass. Selected callback allocator instrumentation observed zero allocations and frees during active ladder and saturation parameter automation.
- Release offline bench matrix: three runs at 0, 1, 4, 16 and 32 voices for six unchanged and three new references. Matched unchanged reference medians moved between -2.8% and +5.5%; new 32-voice render times were Acid Wire II 2.047 s, Copper Ladder 1.673 s and Velvet Circuit Driven 1.708 s for 10 seconds of audio. These are offline-throughput measurements.
- A representative arpeggio WAV remained byte-identical across the change. Full unchanged-render matrix, detailed filter/harmonic/alias/intermod analysis and 128/256-frame response matrix remain unmeasured.
- Named performance-control metadata, interactive controls, applied-value observations and queue-coalesced control transport are not delivered. The new demos use the existing scheduled graph-parameter API. This is an outstanding M2.9 acceptance gap.
- Formal live audio acceptance is pending. No physical output device was reported by the local host during the initial environment inspection; no M2.9 hardware audition or stress result is claimed.
