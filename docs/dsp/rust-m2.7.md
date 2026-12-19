# M2.7 — fractional delay, Delay and Chorus

## Decisions

M2.7 extends the existing typed instrument stereo graph. `FractionalDelayLine` preallocates contiguous `f32` storage outside rendering; Delay and Chorus are concrete graph-module states with two lines each. Read-before-write, linear interpolation, valid-history tracking and O(1) pointer/history reset keep the graph deterministic and callback reset bounded. Tail samples continue processing when all voices are idle. Delay feedback remains internal to the node, is capped at 0.95 and stores only finite samples. Master volume/protection stay downstream.

An effects graph is compiled for one sample rate; prepared instrument instantiation rejects a mismatched rate. Aggregate line storage is checked before allocation and capped at 16 MiB per graph. Memory output reports compiled graph storage and mutable runtime state separately, and runtime instance estimates include each graph clone and line allocation. Effect storage is instrument-level and does not scale with the voice count. Reset invalidates delay history logically; it does not fill or free buffers.

The graph compiler now checks required stereo port identity, fixing the prior case where an optional control input could masquerade as the required audio input on Gain or Balance. `response_bench` also now associates each bank engine with its own catalogue ID; the M2.6 code assigned Tremor Stereo’s graph to every engine, so earlier instrument-switch timing is not a valid per-instrument comparison.

Linear interpolation is deliberately used for low cost and continuous delay-time movement. It attenuates high frequencies and does not preserve pitch while delay time moves. Chorus uses one shared deterministic sine phase with a quarter-cycle stereo offset and no feedback. The Delay feedback law is `writeL = inputL + g·delayedL` / `writeR = inputR + g·delayedR` in independent mode, and swaps the delayed channels in cross-channel mode. For `g < 1` stored feedback decays geometrically; master output limiting does not normalize or compress internal feedback.

## Deterministic and audio checks

The test suite covers integer and fractional samples, wrap, bounds, invalidation, stereo offsets, channel-crossed echoes, stable finite feedback, independent instances, sample-rate and aggregate-memory validation, required-port identity, zero-voice tail continuation, panic invalidation and render partition equality at 44.1/48/96 kHz with 1/64/128/256/512-frame chunks. A 9-second steady 440 Hz chorus capture is FFT checked for modulation sidebands around the carrier; the largest bins 2–4 bins from the carrier exceed 1% of carrier magnitude. Existing preset and oscillator tests remain in the full suite.

`make test` also renders all five demonstrations. `delay-tour` rendered twice byte-identically. At unity CLI volume the new demo renders reported:

| Demonstration | Peak | RMS | Clipped | Nonfinite |
|---|---:|---:|---:|---:|
| delay-tour | 0.03423 (−29.31 dBFS) | 0.00777 (−42.19 dBFS) | 0 | 0 |
| ping-pong | 0.23498 (−12.58 dBFS) | 0.03837 (−28.32 dBFS) | 0 | 0 |
| chorus-pad | 0.40726 (−7.80 dBFS) | 0.08145 (−21.78 dBFS) | 0 | 0 |
| echo-tails (6 s) | 0.05090 (−25.87 dBFS) | 0.01306 (−37.68 dBFS) | 0 | 0 |
| modulated-delay | 0.29042 (−10.74 dBFS) | 0.07605 (−22.38 dBFS) | 0 | 0 |

`ping-pong` now uses four short notes, spaced two seconds apart, to make the cross-channel repeats distinct. `modulated-delay` uses six longer held notes, three seconds apart, to expose the 0.19 Hz delay drift. Their schedules, durations and rendered level statistics are regression-checked below.

For compatibility, the pre-change `HEAD` (`67c919d`, M2.6) was archived and built as a separate Release binary. Four representative WAVs (`arpeggio`, `modulation-tour`, `stereo-motion` and `parallel-effects`) matched the post-change M2.7 renders byte-for-byte with `cmp`.

Peak/RMS include the full offline render. `echo-tails` gates the note for 0.8 s, then leaves 5.2 s for voice release and repeats. The new references are `velvet-circuit-chorus` (18 ms, 2.5 ms, 0.35 Hz, 0.25-cycle offset, 0.35 wet), `glass-tide-echo` (280/420 ms, feedback .45, wet .30) and `signal-drift-echo` (330 ms cross-channel feedback, feedback .55, ±8 ms modulation, dry/wet parallel routing). Existing dry instruments are unchanged.

## M2.6 baseline before implementation

Captured before source edits on this macOS ARM64 host, Release build, 48 kHz, 10 seconds, 256-frame blocks, one run per cell. These are elapsed seconds (not callback timing); the one-run baseline is more timing-sensitive than the post-change medians.

| Instrument | 0 voices | 1 | 4 | 16 | 32 |
|---|---:|---:|---:|---:|---:|
| Baseline | 0.043860 | 0.049912 | 0.120748 | 0.394749 | 0.811022 |
| Velvet Circuit | 0.021421 | 0.056842 | 0.161579 | 0.568050 | 1.113932 |
| Velvet Circuit II | 0.022454 | 0.114823 | 0.369712 | 1.414743 | 2.866520 |
| Velvet Circuit Stereo | 0.041715 | 0.076498 | 0.183749 | 0.603536 | 1.136598 |

The before-edit matrix covered these four existing paths. To measure the other two reused voice graphs, an additional three-run M2.6 code baseline was run from an archive of `HEAD` after implementation; these extra timing runs are not claimed to have been captured before edits.

| Archived M2.6 dry instrument | 0 voices | 1 | 4 | 16 | 32 |
|---|---:|---:|---:|---:|---:|
| Glass Tide | 0.018009 | 0.080506 | 0.247903 | 0.933502 | 1.841241 |
| Signal Drift | 0.017688 | 0.052518 | 0.155718 | 0.645430 | 1.095505 |

## Release throughput after M2.7

Three measured runs per cell, same host, build mode, sample rate, duration and block size; table reports median seconds to render ten seconds and its derived throughput. The extra 0-voice Glass Tide Echo tail workload is separate because warmup contributes to cumulative level statistics.

| Instrument | Voices | Median seconds | Real-time × |
|---|---:|---:|---:|
| Baseline | 0 | 0.021188 | 471.97 |
| Baseline | 1 | 0.049547 | 201.83 |
| Baseline | 4 | 0.120788 | 82.79 |
| Baseline | 16 | 0.421647 | 23.72 |
| Baseline | 32 | 0.828027 | 12.08 |
| Velvet Circuit | 0 | 0.023444 | 426.55 |
| Velvet Circuit | 1 | 0.056208 | 177.91 |
| Velvet Circuit | 4 | 0.164067 | 60.95 |
| Velvet Circuit | 16 | 0.576899 | 17.33 |
| Velvet Circuit | 32 | 1.142513 | 8.75 |
| Velvet Circuit II | 0 | 0.021783 | 459.07 |
| Velvet Circuit II | 1 | 0.115373 | 86.68 |
| Velvet Circuit II | 4 | 0.379136 | 26.38 |
| Velvet Circuit II | 16 | 1.435658 | 6.97 |
| Velvet Circuit II | 32 | 2.911984 | 3.43 |
| Velvet Circuit Stereo | 0 | 0.040487 | 246.99 |
| Velvet Circuit Stereo | 1 | 0.077307 | 129.35 |
| Velvet Circuit Stereo | 4 | 0.186777 | 53.54 |
| Velvet Circuit Stereo | 16 | 0.602270 | 16.60 |
| Velvet Circuit Stereo | 32 | 1.170358 | 8.54 |
| Velvet Circuit Chorus | 0 | 0.046660 | 214.32 |
| Velvet Circuit Chorus | 1 | 0.085092 | 117.52 |
| Velvet Circuit Chorus | 4 | 0.193234 | 51.75 |
| Velvet Circuit Chorus | 16 | 0.609885 | 16.40 |
| Velvet Circuit Chorus | 32 | 1.161849 | 8.61 |
| Glass Tide Echo (empty) | 0 | 0.035861 | 278.86 |
| Glass Tide Echo | 1 | 0.095073 | 105.18 |
| Glass Tide Echo | 4 | 0.261507 | 38.24 |
| Glass Tide Echo | 16 | 0.941095 | 10.63 |
| Glass Tide Echo | 32 | 1.864505 | 5.36 |
| Signal Drift Echo | 0 | 0.063481 | 157.53 |
| Signal Drift Echo | 1 | 0.099522 | 100.48 |
| Signal Drift Echo | 4 | 0.201208 | 49.70 |
| Signal Drift Echo | 16 | 0.602127 | 16.61 |
| Signal Drift Echo | 32 | 1.131837 | 8.84 |
| Glass Tide Echo (populated tail) | 0 | 0.030270 | 330.36 |

For the four directly comparable M2.6 paths, post medians are within 10% of the pre-change single-run values at 1/4/16/32 voices. Baseline 16 voices is +6.8%; the other largest comparable change is below 3%. The 0-voice Baseline timing shifted materially between the one-run baseline and repeated post runs, illustrating timing noise; no conclusion is drawn from that cell. Velvet Circuit’s 32-voice render is +2.6%, Velvet Circuit II +1.6%, and Velvet Circuit Stereo +3.0% against the pre-change run. New effect work is once per instrument frame, not once per voice; a directly comparable Velvet voice graph takes 1.1425 s dry and 1.1618 s with Chorus at 32 voices (+1.7%).

Against the archived M2.6 dry Glass Tide baseline, the Delay render adds about 8–23 ms per ten seconds of audio at 0–32 voices. Signal Drift Echo adds about 36–47 ms at 0/1/4/32 voices; its 16-voice run was 43 ms faster than dry, which is measurement variation rather than an effect speedup. These small, roughly fixed per-instrument costs are consistent with effects processing once per frame. The M2.6 baseline project did not contain these effect-bearing references.

Prepared effect memory (compiled topology / mutable runtime state / combined) is: Velvet Circuit Stereo 1,053 / 500 / 1,553 B; Velvet Circuit Chorus 664 / 15,676 / 16,340 B; Glass Tide Echo 661 / 192,316 / 192,977 B; Signal Drift Echo 1,986 / 139,164 / 141,150 B. Each figure is independent of voice count. The current 17-entry audition bank, its DSP state and fixed crossfade scratch sum to 1,739,982 B (about 1.66 MiB); this estimate includes compiled stereo graph storage, unlike the narrower historical M2.6 estimate.

32-voice unity-volume stress benchmarks clip by design: Baseline 13,812 channel samples; Velvet Circuit 19,476; Velvet Circuit II 315,252; Velvet Circuit Stereo 11,886; Velvet Circuit Chorus 1,444; Glass Tide Echo 13,969; Signal Drift Echo 36,412. All seven had zero nonfinite replacements. New musical demos above had no clips at default volume.

## Review follow-up: modulation depth, minimum delay and rapid-run comparison

Review found that Signal Drift Echo applied its bipolar LFO depth twice: once in `ControlScale` and again in the Delay node. The control scaling is now unity; the Delay node alone maps the bipolar control to ±8 ms. A regression checks both graph parameters. The Delay path also clamps its frame count to at least 1.0 after converting seconds to frames, preventing float rounding from turning a configured one-sample delay into silence. An impulse regression verifies the exact one-frame output at 8, 44.1, 48, 96, 192 and 384 kHz.

Release-mode `rapid-run` response comparisons were repeated for 60 seconds per cell after these fixes, at 48 kHz, with no delay-history prepopulation. The run lasted about 62.5 s including setup and drain. Same macOS ARM64 host, Rust 1.100.1, `--workload rapid-run --seconds 60`; values are callback execution and simulated input-to-callback latency in microseconds.

| Instrument | Frames | Callbacks | Deadline exceedances | Callback p50 / p95 / p99 / max | Input-to-apply p50 / p95 / p99 / max | Commands published/applied | Output clips / nonfinite |
|---|---:|---:|---:|---:|---:|---:|---:|
| Glass Tide | 128 | 23,437 | 186 | 1,973 / 2,501 / 2,622 / 42,046 | 595 / 991 / 1,557 / 3,343 | 877 / 877 | 0 / 0 |
| Glass Tide Echo | 128 | 23,437 | 162 | 2,047 / 2,490 / 2,647 / 22,676 | 572 / 939 / 1,433 / 4,883 | 877 / 877 | 0 / 0 |
| Glass Tide | 256 | 11,718 | 36 | 3,921 / 4,876 / 5,043 / 6,585 | 1,173 / 2,066 / 2,834 / 8,020 | 877 / 877 | 0 / 0 |
| Glass Tide Echo | 256 | 11,718 | 27 | 4,035 / 4,868 / 5,047 / 12,406 | 1,217 / 2,071 / 2,700 / 6,686 | 877 / 877 | 0 / 0 |

Median callback cost for Glass Tide Echo was about 74 μs (3.8%) higher at 128 frames and 114 μs (2.9%) higher at 256 frames. The p99 difference was 26 μs at 128 and 4 μs at 256. The lower echo deadline-exceedance counts are not interpreted as an improvement; host scheduling noise is visible in the maxima. All 877 commands were applied without queue or timing drops. These are paced simulation results, not physical input, audio-device or underrun measurements.

The two revised demos rendered successfully in Release: ping-pong (9 s) peak/RMS 0.23498/0.03837; modulated-delay (18 s) 0.29042/0.07605. Both had zero clipped and nonfinite samples.

## Callback responsiveness and limitations

The response harness is a paced simulation on the same host, not CoreAudio. For the saturation/panic reset measurements, `--populate-delay-history` compiles the selected delay instrument with the full supported 2.0-second capacity (768,016 bytes of stereo samples), leaves its audible delay times unchanged, fills the history, releases the voice and then measures panic reset in the callback. At 128/256 frames, the immediate saturation/panic workload reported zero deadline exceedances and maximum callbacks of 74.42/59.04 μs. Panic recovered with zero active/held voices; command/timing/observation drops were 1/0/0 (one expected queue publication failure, 256 queued commands invalidated by panic). The JSON report records `delay_history_prepopulated=true` and `maximum_delay_capacity_seconds=2.0`.

Earlier in the implementation run, `rapid-run` at 128 frames with the configured 0.5-second Glass Tide line took 62.5 s, produced 23,437 callbacks, 308 simulated deadline exceedances, p50/p95/p99/max 2.008/2.505/2.729/44.019 ms, with 877/877 commands applied and no queue drops. At 256 frames it produced 11,718 callbacks and 43 deadline exceedances, p50/p95/p99/max 3.935/4.819/5.106/24.911 ms, with all 877 commands applied and no queue drops. The high p50/p99 reflects the CPU-heavy Glass Tide voice graph; 128-frame p99 exceeds its 2.667 ms simulated deadline, and 256-frame p99 is close to its 5.333 ms deadline. The maximums include host scheduling spikes.

With populated 0.5-second history, `instrument-switch` at 128 frames produced 23,437 callbacks, 4 deadline exceedances, p50/p95/p99/max 37.08/154.58/222.67/9,504 μs, 1,292/1,292 commands applied and zero command/timing/observation drops. At 256 frames it produced 11,718 callbacks, zero deadline exceedances and p50/p95/p99/max 84.46/297.25/387.25/3,356 μs, again applying all 1,292 commands without drops. Output peak/RMS were 0.4492/0.0403 and 0.4492/0.0404, both with zero clips/nonfinites. These workloads use the corrected per-instrument response bank; historical M2.6 instrument-switch results attached Tremor Stereo effects to every engine and are not directly comparable.

Maintainer subjective musical acceptance of the effects and demonstrations is complete. `system_profiler SPAudioDataType` returned an empty Devices list. The attempted live audition command:

```sh
cargo run --release --quiet -- audition --instrument glass-tide-echo --buffer-frames 128 --diagnostics
```

failed before stream startup with `A backend-specific error has occurred: An unknown error unknown to the coreaudio-rs API occurred`. Formal hardware stress validation remains pending; device buffer negotiation, CoreAudio underruns and the ten-minute hardware stress result have not been measured. On a device host, audition all three effects at 64/128/256 frames, play notes through release, test instrument switch and panic with active echoes, and run `cargo run --release -- stress --instrument glass-tide-echo --seconds 600`. Record device negotiation, callback timing and output statistics separately from the simulator.
