# M2.8 engineering results — reverb and spatial processing

Snapshot: 2026-12-19, measured on local macOS ARM64 (`Darwin 27.2`, Apple M1, Rust 1.100.1), optimized Release build. Benchmark timings are offline or paced simulations, not CoreAudio guarantees.

## Architecture and DSP decisions

M2.8 adds a reusable two-stage all-pass diffuser, an eight-line feedback delay network (FDN), and mid/side width processing as ordinary instrument stereo-graph modules. Each instrument runtime owns its effect state; graph definitions remain immutable. The effects graph advances once per output frame after voice summation, including while voices are idle. Master processing remains after instrument effects.

The FDN uses a normalized eight-point Walsh-Hadamard transform for orthogonal feedback mixing. Eight distinct prepared line lengths range from 29.7 to 79.9 ms at 48 kHz and room size 1, scaling with sample rate and room size. The longest default line is 79.9 ms; maximum room size 2 reaches 159.8 ms before sample-rate conversion. Each line's feedback coefficient is derived from its actual integer delay length and requested RT60. A one-pole low-pass in each feedback path gives high frequencies a shorter decay. Four preallocated all-pass stages (two per channel) diffuse the input; six shared-history taps per channel form early reflections; optional per-channel delay lines add pre-delay. Wet/dry and early/late balances are independent controls. Stereo width computes mid and side and scales only side energy; width 1 is an exact bypass.

All delay storage reuses `FractionalDelayLine`; the shared stereo graph cap remains 16 MiB. Render and reset use prepared storage, fixed arrays and bounded loops. Panic/reset clears delay history in constant time by replacing cursors/active lengths and zeros filter state; it does not scan long histories. Instrument transitions therefore cannot replay stale tails. New modules preserve acyclic typed graph routing; FDN feedback is local module state, not graph feedback.

See [reverb implementation notes](reverb.md), [diffusion notes](diffusion.md) and [stereo width notes](stereo-width.md).

## Corrected M2.7 baseline

The baseline was recorded before implementation, from the corrected M2.7 source (`a0e8dc7`), using three Release measurements per cell, 48 kHz, 10 seconds, 256-frame render blocks, and 0/1/4/16/32 active voices. Values below are median elapsed seconds. The source and worktree were clean at baseline capture.

| Instrument | 0 | 1 | 4 | 16 | 32 |
|---|---:|---:|---:|---:|---:|
| Baseline | .017320 | .045004 | .115564 | .407108 | .811852 |
| Velvet Circuit | .017280 | .051746 | .157134 | .564659 | 1.110670 |
| Velvet Circuit II | .017286 | .109887 | .365258 | 1.419318 | 2.866304 |
| Velvet Circuit Stereo | .037516 | .072919 | .178553 | .589634 | 1.134904 |
| Velvet Circuit Chorus | .041092 | .080590 | .183636 | .594992 | 1.141585 |
| Glass Tide | .017319 | .080120 | .244467 | .913567 | 1.825274 |
| Glass Tide Echo | .029641 | .089966 | .254434 | .923119 | 1.836483 |
| Signal Drift Echo | .057732 | .094397 | .196303 | .593759 | 1.112398 |

The four M2.7 effects graphs and all existing voice graphs remain within 1.4% of baseline at every measured voice count (maximum absolute median change across this comparison). The largest existing-path change is Signal Drift Echo at zero voices; no comparable path exceeds the 10% investigation threshold. Differences are within observed run-to-run and machine load variation for most cells.

## Post-implementation offline throughput

Same machine/configuration and three measurements per cell; table values are median seconds per 10-second output. Effects memory is `compiled graph / runtime DSP / combined` bytes. All paths reported zero nonfinite samples. At 32 voices the table's clipped sample counts are from the existing output protection threshold at unity benchmark volume and are not nonfinite output.

| Instrument | 0 | 1 | 4 | 16 | 32 | Effects bytes |
|---|---:|---:|---:|---:|---:|---:|
| Baseline | .017319 | .045368 | .115389 | .405712 | .811986 | 0 / 0 / 0 |
| Velvet Circuit | .017290 | .051748 | .157209 | .565284 | 1.112240 | 0 / 0 / 0 |
| Velvet Circuit II | .017338 | .109662 | .365356 | 1.417797 | 2.868321 | 0 / 0 / 0 |
| Velvet Circuit Stereo | .037606 | .072946 | .180400 | .592612 | 1.135788 | 1,053 / 5,380 / 6,433 |
| Velvet Circuit Chorus | .041223 | .078802 | .184786 | .598753 | 1.150913 | 664 / 18,604 / 19,268 |
| Glass Tide | .017269 | .080231 | .246888 | .919854 | 1.829760 | 0 / 0 / 0 |
| Glass Tide Echo | .029913 | .089376 | .253965 | .929371 | 1.843598 | 661 / 195,244 / 195,905 |
| Signal Drift Echo | .058547 | .095478 | .197980 | .594309 | 1.125312 | 1,986 / 147,948 / 149,934 |
| Velvet Circuit Chamber | .089353 | .130252 | .238074 | .651491 | 1.205961 | 1,113 / 105,560 / 106,673 |
| Glass Tide Cathedral | .072905 | .133806 | .303446 | .981187 | 1.914718 | 1,176 / 192,832 / 194,008 |
| Signal Drift Horizon | .099419 | .137128 | .243471 | .639641 | 1.168895 | 1,712 / 286,636 / 288,348 |

At 32 voices, Chamber, Cathedral and Horizon had respectively 37, 12,064 and 22,814 clipped samples with peak protection active; all three had zero clips at one voice. This records the benchmark's loudest dense chord, not a hardware output test. New reverb references add about 39–76 ms per ten-second render at 32 voices, depending on graph routing. The near-constant absolute increment as voice count increases is consistent with the effects graph executing once per instrument frame. Their larger relative overhead at zero/one voice is expected because fixed per-frame effect work dominates there.

## Isolated module cost

The paired runs use the same Velvet Circuit voice graph and benchmark signal. Costs below are the added elapsed time per ten seconds; three runs per point, medians. `bench-delay` was captured after implementation with the same Delay settings as `bench-delay-reverb`.

| Pair | 0 voices | 1 | 4 | 16 | 32 |
|---|---:|---:|---:|---:|---:|
| One Reverb vs dry Velvet Circuit | 52.8 ms | 53.2 ms | 54.7 ms | 62.8 ms | 75.5 ms |
| One Stereo Width vs dry Velvet Circuit | 5.9 ms | 6.6 ms | 8.4 ms | 15.8 ms | 25.2 ms |
| Chorus + Reverb vs existing Chorus | 47.3 ms | 48.4 ms | 52.1 ms | 51.1 ms | 62.0 ms |
| Delay + Reverb vs matched Delay | 47.0 ms | 50.0 ms | 50.9 ms | 57.2 ms | 55.6 ms |

The initial paired Delay + Reverb captures used a different benchmark comparison set and were not equivalent enough to report as isolated cost. A dedicated delay-only graph was added using the same Delay parameters and Velvet Circuit voice graph; its three-run medians are paired above. Fixed reverb cost remains approximately stable as voice count increases.

## Zero-voice and reset costs

For `bench-reverb` at 48 kHz, the same ten-second/256-frame benchmark was measured three times with zero active voices. The empty case starts with cleared histories. The populated case renders a two-second note and three seconds after note-off before measurement. The fully decayed case then processes 20 more seconds of silence. Median render times were 68.701 ms (empty), 68.757 ms (populated), and 68.803 ms (fully decayed). The final ten-second zero-voice output window after the 20-second decay was exactly silent (peak and RMS 0, no clips or nonfinites). A separate measurement pass that explicitly scanned each output sample to characterize that window reported 70.341 ms median; the scan adds work, so it is not compared directly with the unscanned throughput cells. No slowdown appeared after the tail decayed.

The earlier reset figure was invalid: it populated one instance once, then timed 100,000 resets while all but the first had empty histories. It is superseded by this repeatable full-history procedure. For each size, 32 Reverb instances were created. Before each of 30 timed batches, all instances processed 12,000 alternating stereo input frames, filling every delay line, including the 150 ms pre-delay at maximum settings. Each batch then reset all 32 instances. Across 960 resets, the 47,148-byte small configuration took 5 μs total (5.5 ns/reset as a batch average); the 257,736-byte maximum configuration took 7 μs total (7.6 ns/reset). The timer granularity makes the per-reset digits approximate. Reset work remains independent of delay history length: the method invalidates fixed cursors and filter state without clearing buffers. Maximum-capacity panic and recovery in `bench-response` remained below 88 μs maximum callback execution in the paced workload at both buffer sizes.

## Reverb characterization

`patchwork reverb-analysis` renders a 48 kHz impulse through the late-only path with diffusion and damping disabled for four times requested RT60. T20 uses backward-integrated stereo energy, fit from -5 to -25 dB. The stereo bands use separate low/high filters. This is a deterministic implementation characterization, not an acoustic room model.

| Requested RT60 | Measured broad T20 | <1 kHz | >4 kHz | Integrated energy | L/R energy | Correlation | 20 / 100 / 500 ms echo density |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.5 s | 0.510 s | 0.505 s | 0.510 s | 0.330360 | 0.9986 | 0.0160 | 0.000 / 0.006 / 0.334 |
| 2 s | 2.000 s | 2.004 s | 2.000 s | 0.801243 | 1.0195 | 0.0791 | 0.000 / 0.006 / 0.389 |
| 6 s | 6.002 s | 6.005 s | 6.001 s | 2.119099 | 1.0251 | 0.1295 | 0.000 / 0.006 / 0.390 |
| 12 s | 11.997 s | 11.995 s | 11.998 s | 4.101898 | 1.0255 | 0.1483 | 0.000 / 0.006 / 0.390 |

The small T20 excess at 0.5 seconds is consistent with the short fit window and discrete FDN line lengths; longer configured decays match within 5 ms. With damping enabled at RT60 3 seconds and 4.2 kHz cutoff, measured decay was 2.738 seconds below 1 kHz and 1.036 seconds above 4 kHz. The nominal coefficient sets the per-line broadband decay; damping intentionally makes the measured spectrum frequency dependent. The 48 kHz maximum-space configuration occupies 94,188 delay bytes.

## Demonstrations

Five offline renders completed with zero clipped and nonfinite samples. `room-tour` and `stereo-width` now render consecutive sections from separate, single-setting graphs rather than parallel branches. Every section repeats the same musical events, preset and voice graph; only the selected prepared effect graph differs. Each effects graph starts from its own fresh state.

| Demo | Duration | Peak | RMS |
|---|---:|---:|---:|
| `room-tour` | 30 s (3 × 10 s) | 0.16831 (-15.48 dBFS) | 0.02770 (-31.15 dBFS) |
| `cathedral-pad` | 22 s | 0.60433 (-4.37 dBFS) | 0.12774 (-17.87 dBFS) |
| `reverb-tails` | 30 s | 0.03261 (-29.73 dBFS) | 0.00388 (-48.22 dBFS) |
| `spatial-echoes` | 18 s | 0.27845 (-11.11 dBFS) | 0.04508 (-26.92 dBFS) |
| `stereo-width` | 36 s (3 × 12 s) | 0.50902 (-5.87 dBFS) | 0.08709 (-21.20 dBFS) |

The room tour repeats the same six-note phrase for each space. Width comparison repeats the same sustained chord through widths 0, 1 and 1.75, with identical chorus parameters. Cathedral Pad now uses four distinct four-note chords at 0, 4, 8 and 12 seconds, each gated for four seconds. The deterministic demo test verifies section graph settings and chord changes; `make test` renders both sequential comparisons twice and compares their WAV outputs byte-for-byte.

## M2.7 render compatibility

Five representative WAV files rendered with the optimized M2.7 binary built from commit `a0e8dc7` were byte-identical to M2.8 renders using the same sample rate and defaults. Lengths and SHA-256 digests match:

| M2.7 demonstration | WAV bytes | SHA-256 |
|---|---:|---|
| `arpeggio` | 960,044 | `9ae63c9fd4e1a5a522a565a0b690f7c2bf8d3b27075e3b43ddeec5e4d0b65ef1` |
| `delay-tour` | 1,536,044 | `6c73925be7748988cdc11aa178d9f9f2b37542433c5ff57bbd922938d10f9b25` |
| `chorus-pad` | 2,304,044 | `978503e7e23346050abc9ba904efec1bf859870c33b75448a559995d380d6990` |
| `ping-pong` | 1,728,044 | `ea9a50a0348b2d1be6ed8b10cf86031cd130e3f3e03b0bc44c6bc8c5e03e19d7` |
| `modulated-delay` | 3,456,044 | `88ba94fd8e3173a0bb66bf8354ff4bc9245f6ea42a02aa87433628f267244cb6` |

## Callback responsiveness simulations

`bench-response` paced simulation results below use 48 kHz and 60-second timed workloads (about 62.5 seconds wall time including startup). Callback budget is 2,666.67 μs at 128 frames and 5,333.33 μs at 256. The percentile columns are callback execution duration; deadline misses count simulated callback executions exceeding that budget. These are measurements from this machine's process scheduler, not CoreAudio callbacks.

| Instrument / workload | Frames | Commands applied | Callback p50 / p95 / p99 / max (μs) | Deadline misses | Command / observation drops |
|---|---:|---:|---:|---:|---:|
| Glass Tide rapid run | 128 | 877 | 1,961.75 / 2,495.46 / 2,535.04 / 5,603.21 | 94 | 0 / 0 |
| Glass Tide rapid run | 256 | 877 | 3,918.79 / 4,706.00 / 5,019.25 / 6,386.12 | 17 | 0 / 0 |
| Glass Tide Echo rapid run | 128 | 877 | 2,035.08 / 2,455.96 / 2,628.71 / 15,189.58 | 104 | 0 / 0 |
| Glass Tide Echo rapid run | 256 | 877 | 4,011.42 / 4,832.29 / 5,057.62 / 6,205.71 | 22 | 0 / 0 |
| Glass Tide Cathedral rapid run | 128 | 877 | 2,076.50 / 2,494.08 / 2,718.04 / 6,109.25 | 389 | 0 / 0 |
| Glass Tide Cathedral rapid run | 256 | 877 | 3,877.50 / 4,800.38 / 5,224.75 / 17,115.04 | 75 | 0 / 0 |
| Cathedral repeated notes | 128 | 864 | 2,108.67 / 2,513.75 / 2,733.96 / 19,849.17 | 447 | 0 / 0 |
| Cathedral repeated notes | 256 | 864 | 3,888.46 / 4,752.67 / 5,173.75 / 24,218.25 | 54 | 0 / 0 |
| Cathedral dense polyphony | 128 | 3,980 | 2,130.58 / 2,480.33 / 2,713.54 / 4,586.04 | 379 | 0 / 0 |
| Cathedral dense polyphony | 256 | 3,980 | 3,943.67 / 4,468.38 / 4,742.50 / 19,544.79 | 20 | 0 / 0 |
| Cathedral instrument switching | 128 | 1,292 | 35.46 / 213.00 / 321.83 / 3,202.38 | 1 | 0 / 0 |
| Cathedral instrument switching | 256 | 1,292 | 70.21 / 418.38 / 601.92 / 2,029.08 | 0 | 0 / 0 |

Rapid-run callback p50/p99 for existing Glass Tide and Glass Tide Echo are close to their M2.7 reports (1,973/2,622 μs and 2,047/2,647 μs at 128; 3,921/5,043 μs and 4,035/5,047 μs at 256). Cathedral adds fixed reverb processing and has higher p99 and simulated deadline misses than the dry Glass Tide baseline, especially at 128 frames. The simulation also shows the pre-existing voice workload has little headroom at the smaller buffer. The isolated offline measurements separately show the effect graph runs once per frame.

Saturation workload prepopulated maximum-capacity Reverb state, then exercised bounded queue overflow, panic and recovery:

| Frames | Callback p50 / p95 / p99 / max (μs) | Budget | Misses | Recovery | Publication failures / observation drops | Output clips / nonfinite |
|---:|---:|---:|---:|---|---:|---:|
| 128 | 14.50 / 83.92 / 83.92 / 83.92 | 2,666.67 μs | 0 | yes | 1 / 0 | 0 / 0 |
| 256 | 30.79 / 87.25 / 87.25 / 87.25 | 5,333.33 μs | 0 | yes | 1 / 0 | 0 / 0 |

One command publication failure is expected in the queue-saturation stimulus; the out-of-band panic request still recovered, and no observation was dropped. These results exercise maximum prepared delay capacity in the response harness; they do not represent physical switching latency.

## Validation and acceptance

`cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (81 library and 15 binary tests), `cargo build --release`, `make test`, and `git diff --check` are the required validation set. The implementation adds tests for the normalized orthogonal feedback transform, RT60 line coefficients, deterministic decaying and independent tails, damping, predelay, reset after maximum allocation, stereo decorrelation, width behavior, graph storage bounds, frame-partition determinism at supported sample rates, sequential comparison graphs and engine-level reverb lifecycle through voice idle, panic and instrument switching.

Maintainer subjective musical acceptance of the M2.8 instruments and demonstrations is complete. Formal CoreAudio acceptance remains outstanding: `system_profiler SPAudioDataType` reports an empty Devices list on this host. Therefore no negotiated audio configuration, live reverberation audition, instrument-switch listening or hardware stress result is claimed. Offline throughput and paced `bench-response` callback simulations are not a physical real-time guarantee. Simulated rapid-run, repeated-note, polyphonic, switching and populated-reverb panic/recovery values are listed above; the ten-minute hardware stress remains pending.

## Deviations and follow-up

- The internal FDN uses the specified normalized Hadamard mixing and fixed 8-line topology. No external impulse responses or future M2.9 dynamics/EQ modules were added.
- A matched Delay + Reverb pair was measured after adding a delay-only isolation graph; results are reported above.
- No code optimization was attempted beyond correctness or allocation bounds; the measurements are retained as a baseline for future tuning.

## M2.8.1 corrections

The FDN line range above is corrected against the source constants: at 48 kHz and room size 1 the eight nominal lines span 29.7–79.9 ms, not 29.7–44.1 ms. The reset characterization was rerun with empty and populated cases separated. Each populated measurement excites the graph for 12,000 frames before timing and checks nonzero output history; neither preparation nor excitation is included in reset timing. The 2026-12-19 run measured 5.3 ns/reset (small populated graph) and 6.8 ns/reset (maximum populated graph), derived from 960 timed resets per case; these tiny values are timer-resolution sensitive. Full M2.8.1 checks, performance comparisons and caveats are in [M2.8.1 engineering results](../engineering/rust-m2.8.1.md).
