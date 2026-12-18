# M2.5 modulation and evolving instruments

Status: implemented and locally validated on macOS ARM64. Physical CoreAudio and subjective musical acceptance remain outstanding because no audio devices are exposed on this host.

## DSP and graph additions

The graph catalogue adds LFO, RandomControl, SampleHold, ControlMultiply, ControlCurve and PitchRatio, raising the catalogue from eleven to seventeen module types. Connections remain typed and graph compilation still uses stable topological order, required-input checks and cycle rejection. LFO, random-generator and sample-and-hold state is held independently by each preallocated voice. LFO and hold phases advance from the engine sample clock; seeded randomness and randomized LFO phase repeat after reset.

See [LFO notes](lfo.md) for phase policy and waveform details and [typed modulation notes](modulation.md) for units, curve math, pitch conversion and destination behavior.

## Reference instruments

All five are returned by `instruments list`, shown in `instruments inspect NAME`, selectable in the existing audition UI and available to `play`, `render`, `bench` and `bench-response`:

| Instrument | Graph character and modulation |
|---|---|
| Velvet Circuit II | Detuned saw/pulse pad; independent randomized vibrato and drift, per-voice PWM, slow envelope/LFO cutoff movement, long independent amplitude/filter envelopes |
| SID Ghost | Pulse lead; triangle PWM and 5.2 Hz vibrato whose 14-cent depth follows a delayed envelope |
| Glass Tide | Triangle/pulse atmosphere; exponential 300–7,600 Hz movement and slow amplitude modulation |
| Signal Drift | Saw lead; seeded independent random sources sampled into 3.7 Hz cutoff and 1.3 Hz pitch steps |
| Tremor | Pulse voice; retriggered 4.8 Hz amplitude modulation and 2.4 Hz filter movement |

New demos use the same event lists for live `play` and offline `render`. With no explicit instrument override, each demo chooses its matching graph:

```sh
cargo run --release -- play --demo modulation-tour
cargo run --release -- play --demo delayed-vibrato
cargo run --release -- play --demo pulse-width-sweep
cargo run --release -- play --demo evolving-pad
cargo run --release -- play --demo random-steps
cargo run --release -- play --demo rhythmic-modulation

cargo run --release -- render --demo evolving-pad --output evolving-pad.wav
cargo run --release -- render --demo random-steps --output random-steps.wav
```

The modulation-tour selects a steady-envelope Velvet Circuit II variant and moves through clean reference, vibrato, pulse-width, filter, drift and combined sections at 0, 3, 6, 9, 12 and 15 seconds. It schedules only bounded ControlScale updates through the existing sample-timed parameter path. The evolving-pad event list holds a four-note chord for 16 seconds and allows the long release tail in its 19-second render. Random steps use fixed graph seeds. Local offline renders of all six demos completed with finite samples and zero limiter-clipped samples. Their measured peaks/RMS were: modulation-tour 0.278/0.090; delayed-vibrato 0.366/0.192; pulse-width-sweep 0.366/0.180; evolving-pad 0.621/0.176; random-steps 0.354/0.094; rhythmic-modulation 0.383/0.135. This verifies rendering and output levels, not subjective listening acceptance.

## Filter coefficient measurement and change

The corrected M2.4 callback simulator showed Velvet Circuit II's continuously moving cutoff was in the hottest new graph. The original exact TPT filter called `tan` whenever a connected cutoff changed. A sample-rate-specific 8,193-point tangent lookup is now built by `GraphEngine::from_graph` only when a graph has a connected dynamic filter cutoff. The audio path interpolates between adjacent coefficients; fixed-cutoff filters and graphs without a dynamic filter retain the exact path. Table generation/allocation occurs before audio playback.

The table occupies 32,772 bytes per prepared engine and contributes no per-voice allocation. At 48 kHz, a deterministic 100,000-frequency sweep across 20–20,000 Hz measured maximum relative tangent coefficient error 9.3e-7. A 48,000-sample low-pass sine/cutoff sweep measured maximum absolute output error 3.6e-7 against exact `tan` evaluation. Release render time for the same 32-voice Velvet Circuit II workload changed from 3.014 seconds (3.32× real time) before the lookup to 2.845 seconds (3.52×) after it, a 5.9% throughput increase in these single runs. Timing noise limits that comparison; the error bounds and actual callback workloads motivated retaining the bounded approximation.

## Release rendering costs

Measured on Darwin 27.2 ARM64 (Apple T8103), Rust 1.100.1, release profile, 48 kHz stereo f32, 256-frame render blocks, 32 simultaneously held notes and ten rendered seconds. Compile/prepare values are single-run coarse timer samples. Runtime estimates are graph state for 32 voices plus a shared lookup where used; they exclude compiled definitions, engine/allocator overhead and code pages.

| Instrument | Modules/voice | Compile (ms) | Prepare 32 voices (ms) | Graph state (bytes) | Cutoff lookup (bytes) | Render 10 s (s) | Throughput |
|---|---:|---:|---:|---:|---:|---:|---:|
| Baseline | 5 | 0.118 | 0.009 | 26,624 | 0 | 0.807 | 12.39× |
| Velvet Circuit | 11 | 0.125 | 0.050 | 56,192 | 32,772 | 1.116 | 8.96× |
| Velvet Circuit II | 24 | 0.142 | 0.062 | 120,064 | 32,772 | 2.845 | 3.52× |
| Glass Tide | 13 | 0.127 | 0.049 | 65,792 | 32,772 | 1.780 | 5.62× |
| Signal Drift | 14 | 0.136 | 0.058 | 70,400 | 32,772 | 1.067 | 9.37× |
| SID Ghost | 14 | 0.126 | 0.017 | 70,400 | 0 | 1.490 | 6.71× |
| Tremor | 11 | 0.134 | 0.055 | 55,808 | 32,772 | 1.478 | 6.77× |

All instruments rendered above real time offline. The fixed 32-note workload intentionally drives maximum polyphony and feeds the existing ±0.95 master limiter. It reported zero nonfinite samples. Some dense, sustained all-voice cases exceed the limiter ceiling: clipped output samples were 13,812 for Baseline, 19,476 for Velvet Circuit, 315,252 for Velvet Circuit II, 51,142 for Glass Tide, 84,370 for Signal Drift, 639,794 for SID Ghost and 200,798 for Tremor, out of 960,000 channel samples. Typical demo arrangements rendered without clipping. Those stress counts are reported, not evidence that real playing will clip or sound acceptable; gain and dense-chord behavior should be auditioned by the maintainer.

The M2.4 pre-change same-command snapshots were Baseline 0.858 s (11.65×) and Velvet Circuit 1.180 s (8.48×). Final local reruns measured 0.807 s (12.39×) and 1.116 s (8.96×). These one-run shifts are within expected host/timer variability; no regression or improvement is claimed for unchanged legacy synth math. The final implementation's graph-state estimates for these legacy graphs match their M2.4 values; the shared lookup is allocated only when a graph has dynamic cutoff modulation.

A deterministic spectral fixture renders four seconds of a 440 Hz sine with 5 Hz, ±5-cent pitch modulation. Its 192,000-point FFT (0.25 Hz bin spacing, Hann window) measured sidebands at 435 Hz and 445 Hz at 12.8% of the carrier magnitude on each side. This demonstrates the expected first-order symmetric modulation sidebands for the selected depth/rate; it is not a listening-quality score.

## M2.4 responsiveness regression

`bench-response` reused the M2.4 schema, command path and four specified workloads with Velvet Circuit II. Each run used 60 seconds of deterministic events plus the 2.5-second rendered tail. Callback work ran on an ordinary host thread, not a real-time scheduler. Input→publication is in microseconds; callback durations are in milliseconds. “Misses” are simulated deadline comparisons and are not device underruns.

| Workload | Frames | Input→publish p99 (µs) | Input→callback p99 (ms) | Callback p50 / p95 / p99 (ms) | Max (ms) | Simulated deadline exceedances | Applied / published |
|---|---:|---:|---:|---:|---:|---:|---:|
| Rapid run | 128 | 17.125 | 1.452 | 2.110 / 2.500 / 2.753 | 28.356 | 382 | 877 / 877 |
| Repeated note | 128 | 19.500 | 1.327 | 2.025 / 2.400 / 2.663 | 18.882 | 228 | 864 / 864 |
| Polyphonic | 128 | 0.125 | 0.873 | 2.313 / 2.356 / 2.393 | 36.369 | 11 | 3,980 / 3,980 |
| Instrument switch | 128 | 4.292 | 2.860 | 0.033 / 0.135 / 0.207 | 1.498 | 0 | 1,292 / 1,292 |
| Rapid run | 256 | 2.666 | 3.362 | 3.779 / 4.613 / 5.055 | 6.456 | 28 | 877 / 877 |
| Repeated note | 256 | 19.042 | 3.703 | 3.752 / 4.604 / 4.963 | 7.600 | 25 | 864 / 864 |
| Polyphonic | 256 | 0.209 | 3.575 | 3.848 / 4.626 / 4.702 | 6.263 | 2 | 3,980 / 3,980 |
| Instrument switch | 256 | 9.916 | 5.818 | 0.066 / 0.250 / 0.391 | 2.050 | 0 | 1,292 / 1,292 |

Every row had zero command publication failures, observation drops, timing-sample drops, clipping samples and nonfinite samples. Callback frames matched the requested 128/256 simulation sizes. Timing maxima contain ordinary-host scheduler outliers. The matrix shows response and processing cost of this graph under repeatable simulation, not physical key-to-speaker latency. No graph executor redesign was made. CPU model was unavailable through the report process.

## Physical and musical acceptance

`system_profiler SPAudioDataType` returned an empty Devices list. Starting `cargo run --release -- audition --instrument velvet-circuit-ii --buffer-frames 128 --diagnostics` failed before a stream was created with CPAL's CoreAudio message: `An unknown error unknown to the coreaudio-rs API occurred`. No negotiated device configuration, callback measurements from CoreAudio, subjective listening or ten-minute hardware test was obtained. Use a CoreAudio machine and test the five new instruments at 128 frames first, then 64/256 if supported:

```sh
cargo run --release -- audition --instrument velvet-circuit-ii --buffer-frames 128 --diagnostics
cargo run --release -- audition --instrument sid-ghost --buffer-frames 128 --diagnostics
cargo run --release -- audition --instrument glass-tide --buffer-frames 128 --diagnostics
cargo run --release -- audition --instrument signal-drift --buffer-frames 128 --diagnostics
cargo run --release -- audition --instrument tremor --buffer-frames 128 --diagnostics
cargo run --release -- stress --instrument velvet-circuit-ii --seconds 600
```

Also audition sustained chords, fast runs, repeated notes, instrument changes, long tails, panic/recovery and output level. Record negotiated frame sizes, p50/p95/p99/max callback times, actual deadline counts, audio errors, queue/observation drops, clipping, nonfinite output and ten-minute duration. Human evaluation of movement, vibrato, pulse-width changes, stepped randomness and polyphonic independence is outstanding. Do not treat paced simulation or offline throughput as proof of physical real-time behavior.
