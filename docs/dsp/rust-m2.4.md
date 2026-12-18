# M2.4 responsiveness instrumentation and results

## Review of M2.3

The audition adapter runs a Crossterm poll/read loop around a Ratatui redraw. `event::poll` is capped at 33 ms but returns early when input arrives, so the interval was not an intentional per-key delay. Each event caused a redraw before the next poll. Crossterm key event kinds are filtered so terminal-marked `Repeat` events do not retrigger a note. The keyboard mapping had 12 keys per row: it omitted the lower-row terminating C and upper-row I. Number keys 2 and 3 were also mode controls, so two semitones could not be played on the upper row. Instrument selection used brackets, octave used comma/period, and arrows changed volume.

The UI publishes a bounded command to the SPSC queue. The audio callback consumes up to 64 commands at its boundary, then renders the prepared graph into the device buffer. Engine creation and graph compilation precede stream creation. The callback has no terminal drawing or device I/O; callbacks render into caller-owned storage. Instrument activation uses the existing crossfade. M2.3 had no requested CPAL buffer size or interactive command-to-callback timing window. The existing controls and callback error counter did not provide actual callback frame-size statistics.

The 33 ms UI tick was a maximum wait, not a confirmed latency source. The initial benchmark below showed command-to-callback p99 under 8.1 ms with a simulated 256-frame callback at 48 kHz, so no change to callback scheduling, graph execution or audio buffering was justified. The event loop now batches up to 32 already queued terminal events before drawing; it publishes each musical command immediately while draining. This bounds redraw work during input bursts without adding a wait to command publication. Benchmark results are retained as same-host observations; the harness does not model terminal queue delivery or prove that batching improves physical performance.

## Controls and key ownership

Both rows span 13 positions so the first and final keys are the octave's C:

| Lower row | Semitone | Upper row | Semitone |
|---|---:|---|---:|
| Z | 0 | Q | 12 |
| S | 1 | 2 | 13 |
| X | 2 | W | 14 |
| D | 3 | 3 | 15 |
| C | 4 | E | 16 |
| V | 5 | R | 17 |
| G | 6 | 5 | 18 |
| B | 7 | T | 19 |
| H | 8 | 6 | 20 |
| N | 9 | Y | 21 |
| J | 10 | 7 | 22 |
| M | 11 | U | 23 |
| , | 12 | I | 24 |

The selected octave applies to the lower C; the upper row begins at the same C one octave higher. The upper row's I terminates at the next C. Octaves remain clamped to -3…3 and MIDI notes to 0…127.

Up/Down selects the previous/next instrument. Left/Right changes octave. Tab cycles Timed, Latch and Hold when the terminal has demonstrated key-release reporting; otherwise it cycles Timed and Latch. Space toggles Timed/Latch. Esc panics, Ctrl-Q exits, F1 opens help, F5/F6 changes gate duration, and F7/F8 changes master volume. PageUp/PageDown and Home/End are additional octave/gate bindings. This avoids punctuation requiring a Nordic layout's modifier. Hold mode is only enabled after a real release event is observed.

The UI tracks the note and performance mode captured when each physical key goes down. Releasing a key therefore releases the note originally assigned even after an octave or mode change. In Hold mode multiple physical keys mapped to the same MIDI pitch share one engine note-on and release it only after the final owning key is released. Mode, panic and instrument changes clear local ownership so stale releases cannot cut off a later note. Terminal-marked autorepeat retriggers notes in Timed mode and is ignored in Latch and Hold. Terminals that report repeat events only as ordinary presses cannot distinguish autorepeat from a new physical press; the per-key press guard prevents repeated toggling but may require a key-up event before that key can be pressed again.

## Measurement boundaries and safety

The UI starts the timing interval after Crossterm returns an event. `input_to_publish` ends after the SPSC publication call. `publish_to_callback` ends at the next callback start, immediately before bounded queue consumption. `input_to_callback` combines those intervals. It is not physical keyboard-to-speaker latency. The callback also records its frame count and processing duration for live diagnostics; actual buffer frames are collected from CPAL's output slice.

Interactive timing writes `CommandTiming` values into a preallocated 1,024-entry SPSC ring. A full ring drops the newest sample and increments a relaxed atomic counter. The UI drains it and retains only a 1,024-sample rolling window; quantile sorting is on the UI thread. The callback records a monotonic timestamp for command timing and wraps engine execution with another monotonic clock read for duration. Fixed-size atomic counters and a 1 µs callback-duration histogram through 1 ms (plus an overflow bucket) collect actual frame and duration statistics; the exact maximum is tracked separately. Quantile aggregation and display happen on the UI thread. Timing instrumentation is intentionally small but is not claimed to be free of overhead. It does not allocate, lock, log, wait or perform I/O in the audio callback.

## Buffer configuration and commands

Omitting `--buffer-frames` leaves CPAL's default callback configuration intact. Fixed sizes are 64, 128, 256 or 512 frames. Unsupported requests fail during stream creation rather than silently falling back. The UI displays the request and actual callback-frame min/average/max. The diagnostic summary on exit includes callback counts, errors and command-latency percentiles.

Examples:

```sh
cargo run --release -- audition --buffer-frames 128 --diagnostics
cargo run --release -- bench-response --instrument baseline --workload rapid-run --buffer-frames 128 --seconds 60
cargo run --release -- bench-response --instrument velvet-circuit --workload ui-pressure --buffer-frames 128 --json-output /tmp/ui-pressure.json
```

Workloads are `rapid-run`, `repeated-note`, `polyphonic`, `instrument-switch`, `ui-pressure` and `saturation`. Reports use JSON schema version 1. They include environment, HEAD revision and worktree-dirty status, simulated configuration, event counts, input/publish/callback latency percentiles, callback execution percentiles and simulated deadline misses, queue drops, audio output statistics and limitations. The human report is printed alongside JSON; `--json-output` also writes the JSON document to a file. Device errors are `null` because the harness has no device. Panic recovery is reported only for the saturation workload.

Timed workloads run for 60 seconds by default after ten warm-up callbacks, repeating their deterministic event schedule to cover the measurement window. They render 2.5 seconds of additional audio frames after the final command is acknowledged so the longest reference-instrument release envelope (1.8 seconds) can finish before voice-state statistics are collected. `--seconds` sets a duration from 60 seconds through one hour. Saturation is an immediate queue-recovery check and does not use a paced measurement window. Each workload uses fixed event times and graph commands. Callback starts follow fixed simulated intervals; after an overrun, the ordinary host thread runs the next callback immediately to catch up. It is not a real-time scheduler. `ui-pressure` draws to Ratatui's `TestBackend` on the event stimulus thread. Reported callback overruns are simulated deadline comparisons, not device underruns. Values are useful for comparing builds on the same host, not as acoustic measurements.

## Initial baseline

The initial baseline was captured before keyboard/control changes and before bounded input batching, from revision `97a0473`, release build, macOS ARM64, Rust `1.100.1`, Baseline instrument, 48 kHz stereo f32, nominal 256-frame callback simulation. Callback period is 5.33 ms. The host's `sysctl machdep.cpu.brand_string` was unavailable through this process, so the report leaves CPU model null. The timing instrumentation itself was introduced immediately before this first run; it therefore measures the command path with that small instrumentation cost already present. A later harness review found that this early version waited a full period after processing instead of maintaining start-to-start cadence. Treat these numbers as a M2.3 review snapshot only; they are not directly comparable with the corrected 60-second matrix.

| Workload | Commands applied/published | Input→callback p50 / p95 / p99 / max (ms) | Simulated callback p99 / max (ms) | Deadline misses | Queue/timing drops |
|---|---:|---:|---:|---:|---:|
| Rapid run | 196/196 | 2.834 / 6.702 / 6.717 / 7.459 | 2.069 / 2.265 | 0 | 0/0 |
| Repeated note | 128/128 | 0.002 / 6.528 / 8.030 / 8.033 | 0.224 / 0.305 | 0 | 0/0 |
| Polyphonic | 112/112 | 2.184 / 8.003 / 8.031 / 8.035 | 2.467 / 2.598 | 0 | 0/0 |
| Instrument switch | 96/96 | 0.002 / 7.298 / 8.037 / 8.037 | 0.253 / 0.597 | 0 | 0/0 |
| UI pressure | 196/196 | 1.661 / 7.791 / 7.845 / 7.845 | 2.316 / 2.496 | 0 | 0/0 |
| Saturation | 1/257 accepted | 0.000 / 0.000 / 0.000 / 0.000* | 0.033 / 0.033 | 0 | 1/0 |

`*` Saturation has one successful timing sample after queue recovery; it is not a latency distribution. The full queue rejected one publication, the independent panic invalidated 256 queued commands, and audio state recovered. The device-error field was unavailable (`null`).

These are initial same-host observations, not before/after evidence for a timing optimization. Capture a fresh final set with the same commands and compare each report before claiming a change improved responsiveness. The event-batching change specifically requires physical terminal play-testing to evaluate.

## Preliminary paced comparisons

Before adding the 60-second run option, the same six release workloads were rerun after implementation at simulated 256 frames, followed by rapid-run at 64, 128 and 512 frames. These short runs are preliminary checks, not the milestone-duration measurements below. They use the initial simulator cadence that waited one period after callback processing; the baseline and final short-run comparisons are only within that earlier harness and must not be compared to the corrected matrix. Each musical workload retained its expected command count and all scheduled commands applied; no timing samples were lost. Saturation intentionally rejected one queue publication and recovered after panic. The benchmark has no device, so device errors remain unavailable (`null`).

| Workload, simulated 256 frames | Baseline input→callback p99 (ms) | Final p99 (ms) | Baseline/final simulated callback p99 (ms) | Final applied/published | Final queue/timing drops |
|---|---:|---:|---:|---:|---:|
| Rapid run | 6.717 | 6.744 | 2.069 / 2.066 | 196/196 | 0/0 |
| Repeated note | 8.030 | 8.037 | 0.224 / 0.235 | 128/128 | 0/0 |
| Polyphonic | 8.031 | 7.518 | 2.467 / 2.408 | 112/112 | 0/0 |
| Instrument switch | 8.037 | 8.015 | 0.253 / 0.234 | 96/96 | 0/0 |
| UI pressure | 7.845 | 7.855 | 2.316 / 2.075 | 196/196 | 0/0 |
| Saturation | one sample; not a distribution | one sample; not a distribution | 0.033 / 0.033 | 1/257 accepted | 1/0 |

The small changes are within paced host scheduling variation; no callback or engine timing optimization was made. Input batching is not exercised by this harness, so its physical terminal effect remains unmeasured. No workload had a simulated callback deadline exceedance.

Rapid-run buffer cadence comparison, all at 48 kHz stereo f32:

| Simulated frames | Callback interval (ms) | Input→callback p50 / p99 (ms) | Callback execution p99 (ms) | Deadline misses |
|---:|---:|---:|---:|---:|
| 64 | 1.33 | 0.051 / 2.040 | 0.612 | 0 |
| 128 | 2.67 | 0.488 / 4.044 | 1.229 | 0 |
| 256 | 5.33 | 2.268 / 6.744 | 2.066 | 0 |
| 512 | 10.67 | 0.007 / 16.027 | 3.884 | 0 |

Smaller simulated buffers reduce the callback wait component in this paced workload. The 512-frame run's command p99 is around one and a half simulated callback periods. These results do not account for device constraints or the cost of physical audio stability. Keep CPAL's default configuration unless the maintainer's device testing supports a fixed-size recommendation; do not infer that 64 frames is safe from this simulation.

## Required 60-second configuration matrix

After ten warm-up callbacks, Rapid Run repeats its fixed schedule over 60 seconds for Baseline and Velvet Circuit at each supported frame size. The harness then renders 2.5 seconds worth of actual audio frames after all scheduled commands are acknowledged, so simulator deadline misses cannot shorten the release tail. An earlier wall-clock-based tail left Velvet Circuit voices active and was discarded. The final matrix below comes from the corrected sample-counted tail.

| Instrument | Frames | Input→publish p99 (ms) | Input→callback p99 (ms) | Callback execution p99 / max (ms) | Simulated deadline exceedances |
|---|---:|---:|---:|---:|---:|
| Baseline | 64 | 0.003 | 1.257 | 0.354 / 2.163 | 1 |
| Baseline | 128 | 0.003 | 2.969 | 0.707 / 2.415 | 0 |
| Baseline | 256 | 0.003 | 5.317 | 1.405 / 1.976 | 0 |
| Baseline | 512 | 0.008 | 13.297 | 2.804 / 4.360 | 0 |
| Velvet Circuit | 64 | 0.019 | 0.873 | 1.336 / 11.787 | 484 |
| Velvet Circuit | 128 | 0.003 | 1.835 | 2.685 / 18.381 | 402 |
| Velvet Circuit | 256 | 0.007 | 4.177 | 5.360 / 19.384 | 136 |
| Velvet Circuit | 512 | 0.003 | 8.543 | 7.839 / 15.511 | 3 |

Every row represents a 60-second event window plus 2.5 seconds of rendered tail (62.5 seconds wall time in this run). All 877 scheduled commands were published and applied in each row. There were no queue publication failures, dropped timing samples, nonfinite output samples, active voices or held voices at the final report snapshot.

The paced callback runs share one ordinary-priority host thread with event scheduling and `sleep`. They cannot distinguish delayed scheduling from time spent in the callback, so Velvet Circuit's simulated deadline counts are a follow-up signal rather than device underrun measurements. The p99 callback execution was close to one buffer interval for Velvet Circuit at 64–256 frames, while the 512-frame run had three simulated misses and a lower p99 execution ratio. Every musical event still applied. The isolated existing full-polyphony render benchmark provides a separate throughput cross-check: Baseline rendered ten seconds of 32-note material in 0.832 seconds (12.02x real time). Two Velvet Circuit runs took 1.128–1.140 seconds (8.77–8.87x real time), with finite samples. This supports retaining the current engine rather than making an unmeasured graph-executor change; it does not prove callback tail latency.

The 64-frame Baseline run had one simulated deadline exceedance, while 128, 256 and 512 had none. Velvet Circuit had simulated misses at all four sizes, most at 64 and least at 512. Since no physical device is available and the paced callback shares an ordinary-priority thread, this milestone leaves the recommended hardware buffer unset and retains the device default. The maintainer should select a buffer from the physical 60-second playback matrix and ordinary playing, then repeat the ten-minute stability test at that configuration.

## Physical acceptance

`system_profiler SPAudioDataType` returned an empty Devices list. A live audition start with `--buffer-frames 256` returned the CPAL CoreAudio error `An unknown error unknown to the coreaudio-rs API occurred`. No stream was created. Fixed-buffer negotiation, actual CPAL callback-size observations, latency while playing, perceived articulation, audible glitches and ten-minute stability therefore remain outstanding. Run the exact instrument/buffer commands listed in [musical responsiveness architecture notes](../architecture/musical-responsiveness.md). Do not interpret simulator results as physical acceptance.
