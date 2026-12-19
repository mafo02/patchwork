# M2.6 stereo instrument processing

## Architecture

`InstrumentDefinition` combines an existing mono voice `GraphDef` and optional `StereoGraphDef`. `prepare(sample_rate)` compiles both immutable topologies. Each prepared definition can instantiate independent `GraphEngine` state: 32 voices plus a fresh stereo graph instance. Existing `Engine::new`, `from_graph`, note events and render behavior remain available. Legacy definitions use direct stereo pass-through.

The frame path is voice graph → calibrated instrument gain and fades → polyphonic sum → explicit `(sum, sum)` stereo boundary → one stereo graph tick → pre-master stereo output → `MasterOutput`. The master processor is shared by offline/live single-engine `render` and audition's pre-master crossfade path. Audition renders at most 256 frames per chunk into fixed stack arrays, mixes the old/new instrument outputs, then processes output once through the master. No callback allocations or graph/name work are introduced.

The effects graph has exactly one designated input and output and supports at most 64 modules and 128 connections. It resolves IDs at preparation, topologically orders modules deterministically, validates port direction and audio/control units, rejects cycles and implicit fan-in, and allocates its value/state arrays before rendering. Serial edges and fan-out form parallel branches; `StereoMixer` is the explicit recombination point. Effects state is independent from voice state and advances once for every stereo frame, including zero-voice frames. The shared LFO begins at phase zero on prepare/reset and does not receive note events.

## Modules and units

- `Input` and `Output` carry ordered stereo samples.
- `Gain` applies a static amplitude in `0..=4`; an optional Unitless control is clamped to `0..=4` and multiplies the static gain.
- `Balance` accepts static position or a Bipolar control in `-1..=1`. The center-unity law is `L' = L(1 - max(p,0))`, `R' = R(1 + min(p,0))`. It preserves the centered legacy level and does not collapse stereo; hard endpoints mute the opposite side. Correlated mono loses apparent loudness toward the edges compared with equal-power panning.
- `Mixer` sums two through four stereo inputs with independent finite gains in `-4..=4`.
- `Constant`, sample-clock `Lfo` and affine `ControlScale` provide Unitless/Bipolar controls. LFO rate is `0.001..=20 Hz`; control scale and offset are bounded to absolute 8 and output is clamped to the declared unit range.

A control module evaluates once per frame in topological order, independent of voice count. Effect output is sanitized if non-finite. The master sanitizes after gain and clamps actual left/right channel samples to ±0.95. It counts clipped channel samples, and its RMS denominator includes both channels. The post-effects/pre-master peak is distinct from the final master-output peak.

## Instruments and demonstrations

- `velvet-circuit-stereo` reuses the Velvet Circuit voice graph and applies a 0.11 Hz, ±0.38 shared balance movement.
- `tremor-stereo` reuses Tremor voices and combines a 0.72 dry branch with a modulated processed branch. The branch includes 0.31 Hz gain movement and a 0.17 Hz, ±0.22 balance movement.
- `stereo-motion` and `parallel-effects` are deterministic note lists shared by live/offline CLI paths. The renders include note release. No effect or composite definition format is added.

Commands:

```sh
cargo run --release -- instruments inspect velvet-circuit-stereo
cargo run --release -- play --demo stereo-motion
cargo run --release -- render --demo stereo-motion --output stereo-motion.wav
cargo run --release -- render --demo parallel-effects --output parallel-effects.wav
```

The spectral analysis path explicitly selects the left channel; it does not FFT interleaved stereo as mono.

## Validation and measurements

### Legacy compatibility and render checks

On macOS ARM64, release WAVs from M2.5 (`git archive HEAD` before these edits) and M2.6 were compared byte-for-byte with `cmp`:

| Render | Result |
|---|---|
| Baseline `arpeggio` | Exact match, 480,000 channel samples |
| Velvet Circuit `pad-progression` | Exact match, 1,056,000 channel samples |
| Velvet Circuit II `evolving-pad` | Exact match, 1,824,000 channel samples |

`stereo-motion` rendered 672,000 frames with peak 0.21452, RMS 0.04560, zero clipping/nonfinite samples. `parallel-effects` rendered 672,000 frames with peak 0.40770, RMS 0.10190, zero clipping/nonfinite samples. At 16-bit WAV resolution, stereo-motion left/right RMS was 1433.8/1551.4 counts with channel-difference RMS 466.3; parallel-effects was 3357.6/3319.7 with channel-difference RMS 148.1. The left-channel spectral analysis command reported the expected A4 fundamental near 445.31 Hz at 23.44 Hz resolution.

### Release throughput and memory

Machine: macOS ARM64, Apple M1 (`T8103`), Rust 1.100.1, release profile. Workload: 48 kHz, 32 held notes, 480,000 frames, 256-frame calls, 10 seconds of audio; single-run results, so host/timer variation applies.

| Instrument | Before M2.6 (throughput) | After M2.6 (throughput) | Prepared state after |
|---|---:|---:|---:|
| Baseline | 11.77× (0.850 s) | 12.63× (0.792 s) | 26,624 B |
| Velvet Circuit | 8.99× (1.113 s) | 9.00× (1.111 s) | 88,964 B incl. filter lookup |
| Velvet Circuit II | 3.51× (2.845 s) | 3.52× (2.845 s) | 152,836 B incl. filter lookup |
| Velvet Circuit Stereo | — | 8.81× (1.135 s) | 89,064 B incl. 100 B stereo state and filter lookup |
| Tremor Stereo | — | 6.71× (1.491 s) | 88,780 B incl. 200 B stereo state and filter lookup |

The legacy median throughput change was within 10% (Baseline improved in this run; Velvet Circuit and Velvet Circuit II changed by less than 1%). In the final zero-voice runs, Baseline took 0.0212 s and Velvet Circuit Stereo 0.0415 s; Tremor took 0.0211 s dry versus 0.0543 s for Tremor Stereo. At four voices, Tremor/Tremor Stereo took 0.2071/0.2361 s; at 32 they took 1.4744/1.4924 s. The effects graph processes once per output frame; the measured increment stays nearly constant as voice count rises. These workloads include synth and master work, so the pairwise delta is the cost estimate, not a pure isolated module microbenchmark.

The 14-entry audition bank's prepared DSP state plus two fixed 256-frame stereo crossfade scratch buffers was estimated at 1,093,712 bytes (about 1.04 MiB). This sums 32-voice graph state, per-instrument filter lookup tables, effects state and 4 KiB scratch; it excludes allocator/vector metadata, compiled module descriptions, the Ratatui view and callback stack overhead.

The 32-voice offline unity-volume stress render reports clipping by design (Baseline 13,812, Velvet Circuit 19,476, Velvet Circuit II 315,252 channel samples). Velvet Circuit Stereo reported 11,886 and Tremor Stereo 188,392. New musical demos at recommended unity volume had no clipping. All had zero nonfinite replacements. Dense benchmark clipping is stress evidence, not a demo headroom target.

### Paced responsiveness matrix

`bench-response` ran the four existing deterministic workloads for 60 seconds plus its 2.5-second tail, against Tremor Stereo at 128 and 256 frames. This is a paced callback simulation, not CoreAudio. It collected 23,437/11,718 callbacks at 128/256 frames. p50/p95/p99/max below are callback duration in milliseconds; the M2.5 Velvet Circuit II comparison is the predecessor's recorded report.

| Workload | Frames | p50 / p95 / p99 / max (ms) | Simulated deadline exceedances | Commands published/applied | Command/timing/observation drops | Clipped / nonfinite samples |
|---|---:|---|---:|---:|---:|---:|
| Rapid run | 128 | 0.265 / 0.677 / 1.067 / 5.481 | 4 | 877 / 877 | 0 / 0 / 0 | 5 / 0 |
| Repeated note | 128 | 0.265 / 0.658 / 0.955 / 2.472 | 0 | 864 / 864 | 0 / 0 / 0 | 0 / 0 |
| Polyphonic | 128 | 0.805 / 1.582 / 1.630 / 3.896 | 9 | 3,980 / 3,980 | 0 / 0 / 0 | 23,225 / 0 |
| Instrument switch | 128 | 0.078 / 0.172 / 0.283 / 2.116 | 0 | 1,292 / 1,292 | 0 / 0 / 0 | 0 / 0 |
| Rapid run | 256 | 0.527 / 1.293 / 2.151 / 4.002 | 0 | 877 / 877 | 0 / 0 / 0 | 32 / 0 |
| Repeated note | 256 | 0.532 / 1.239 / 2.023 / 3.102 | 0 | 864 / 864 | 0 / 0 / 0 | 0 / 0 |
| Polyphonic | 256 | 1.593 / 3.144 / 3.237 / 4.611 | 0 | 3,980 / 3,980 | 0 / 0 / 0 | 17,647 / 0 |
| Instrument switch | 256 | 0.153 / 0.346 / 0.472 / 1.443 | 0 | 1,292 / 1,292 | 0 / 0 / 0 | 0 / 0 |

The predecessor's Velvet Circuit II matrix at these buffer sizes is recorded in [M2.5 notes](rust-m2.5.md). These paced results show small callback overhead for the stereo graph, including switching and rapid runs; simulated deadline comparisons do not predict device underruns. `bench-response` JSON schema remains version 1 with the additive `post_effects_pre_master_peak` field.

### Physical acceptance

Environment check: `Darwin nano.local 27.2.0 ... RELEASE_ARM64_T8103 arm64`; `system_profiler SPAudioDataType` returned an empty Devices list. Attempted release commands `cargo run --release --quiet -- play --demo stereo-motion` and `cargo run --release --quiet -- stress --instrument velvet-circuit-stereo --seconds 600`; CPAL failed before opening a stream with `An unknown error unknown to the coreaudio-rs API occurred`. No device configuration or callbacks were negotiated, and the 600-second test did not run. Therefore sustained listening, stereo-image subjective acceptance, 64/128/256-frame device measurements and the ten-minute hardware stress remain pending. Re-run on the maintainer's audio machine:

```sh
cargo run --release -- audition --instrument velvet-circuit-stereo --buffer-frames 128 --diagnostics
cargo run --release -- audition --instrument tremor-stereo --buffer-frames 128 --diagnostics
cargo run --release -- stress --instrument velvet-circuit-stereo --seconds 600
```

## Limits and acceptance

M2.6 adds no delay, chorus, reverb, EQ, compressor, shared voice modulation, compound instrument execution, declarative definitions, graph editing or new audition controls. Time-domain tails are not implemented. Note release keeps processing active, and hard panic/switch reset effects state after fade.

Physical acceptance requires 64/128/256-frame CoreAudio audition of both new instruments, genuine stereo listening, and the 600-second Velvet Circuit Stereo stress command. Record device negotiation, callbacks, errors, deadline exceedances, queue drops and output statistics. If no device can be opened, leave listening and physical stress acceptance pending and provide reproduction commands.
