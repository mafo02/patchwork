# Patchwork — project state

Snapshot: 2026-12-19, following the M2.6 push to `main`.

This document is a lightweight coordination snapshot, not an implementation specification. Check the current repository before using it for milestone decisions.

## Current position

- Repository: [mafo02/patchwork](https://github.com/mafo02/patchwork).
- M2.6: implemented and pushed (maintainer confirmation; repository documentation reviewed).
- Acceptance: offline validation and paced responsiveness measurements reported; physical audio acceptance remains pending.
- Next planned milestone: M2.7 — time-domain effects (delay and chorus).
- Primary development and listening platform: macOS ARM64, Apple M1.
- Technology: native Rust, Cargo, CPAL, Clap; Ratatui/Crossterm only for limited audition until M4. Consult the current pinned toolchain in the repository.

## Established musical capabilities

| Milestone | Outcome |
|---|---|
| M0–M1 | Native audio feasibility and synthesis laboratory in Zig; preserved under tag `zig-m1`. |
| M1.R | Rust musical engine foundation. |
| M2.1–M2.2 | Typed modular voice graphs, polyphony and subtractive synthesis. |
| M2.3–M2.4 | Keyboard audition, live command handling and responsiveness measurements. |
| M2.5 | Per-voice modulation, typed control composition and evolving reference instruments. |
| M2.6 | Atomic instrument definitions, independent stereo effect graphs, shared free-running modulation, serial/parallel routing and a pre-master output boundary. |

## Current architecture

An atomic instrument combines a mono voice graph and optional stereo effects graph. The prepared definition is immutable; each runtime instance owns its independent 32-voice pool and effects state.

Signal flow: voice execution → calibrated polyphonic sum → stereo conversion → instrument effects graph → pre-master stereo output → engine-wide master output.

The stereo graph ticks once per output frame even when no voices are active. It supports explicit mixers for parallel routing and rejects graph-level cycles. Ordinary note release continues instrument processing; hard panic and audition switching can reset effect state after fade. Master gain and the final output ceiling are applied once, after any audition crossfade.

M2.6 adds stereo gain, balance, mixer and shared control modules; it does not yet add delay, chorus or reverb.

## M2.6 validation summary

Reported in [M2.6 engineering notes](https://github.com/mafo02/patchwork/blob/main/docs/dsp/rust-m2.6.md):

- Three legacy WAV demonstrations match M2.5 byte for byte.
- Two new stereo demonstrations report zero clipping and zero nonfinite samples at their documented settings.
- Reported single-run legacy throughput (32 voices, 48 kHz, Apple M1): Baseline 11.77× → 12.63× real time; Velvet Circuit 8.99× → 9.00×; Velvet Circuit II 3.51× → 3.52×.
- New stereo variants: Velvet Circuit Stereo 8.81× and Tremor Stereo 6.71× real time. These are offline measurements, not real-time guarantees.
- Paced simulation at 256 frames recorded no deadline exceedances in the four reported workloads; at 128 frames, rapid-run and polyphonic workloads recorded 4 and 9 respectively. No command, timing or observation drops were reported.
- Dense stress renders can clip at unity gain; musical demos and stress workloads have distinct acceptance purposes.

Physical validation was blocked by the absence of an audio device in the implementation environment. Pending: stereo listening, 64/128/256-frame CoreAudio audition of both stereo instruments, and ten-minute hardware stress.

Suggested starting commands on the maintainer's Mac:

```sh
cargo run --release -- audition --instrument velvet-circuit-stereo --buffer-frames 128 --diagnostics
cargo run --release -- audition --instrument tremor-stereo --buffer-frames 128 --diagnostics
cargo run --release -- stress --instrument velvet-circuit-stereo --seconds 600
```

The above is a documentation review, not an independent rerun of the tests or a complete source-code audit.

## Direction and next decisions

Agreed: complete the instrument effects pipeline before exposing interactive patch editing. Prefer precise, reusable instruments and then compose complete named instruments rather than flattening every DSP module into a huge graph.

M2.7 planning proposal (not yet a specification): introduce preallocated fractional delay lines, stereo and ping-pong delay, modulated delay and chorus; keep feedback internal to modules so the graph remains acyclic; demonstrate naturally decaying effect tails after voice release. Define reset semantics, bounded memory, interpolation, modulation limits, tests and performance targets in the milestone specification.

Future named composition should permit a parent such as "Full Mental Overdrive" to contain three independent instances of "Velvet Circuit". Repeated references share immutable definitions, not mutable voices, modulation or effects state. The parent mixes child pre-master stereo outputs and may apply its own effects. Recursive composition, layer controls, resource limits and definition format remain future design/implementation work.

## Roadmap

| Milestone | Objective |
|---|---|
| M2.7 | Time-domain effects (delay, chorus) |
| M2.8 | Reverb and spatial processing |
| M2.9 | Dynamics and tonal processing |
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
