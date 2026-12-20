# DSP and validation notebook

> This notebook preserves the original Zig M1 engineering record. Current Rust reverb and spatial processing design, measurements, and acceptance status are in [M2.8 engineering results](rust-m2.8.md), with [reverb](reverb.md), [diffusion](diffusion.md) and [Stereo Width](stereo-width.md) implementation notes. M2.7 delay and chorus details remain in [M2.7 engineering results](rust-m2.7.md), [delay-line](delay-line.md), [Delay](delay.md) and [Chorus](chorus.md).

Current M2.9 ladder filter and saturation results are in [rust-m2.9.md](rust-m2.9.md).

## Build and commands

Prerequisites on macOS ARM64 are Zig **0.17.1** (`.zig-version`), Apple Command Line Tools with the CoreAudio, AudioToolbox, AudioUnit and CoreFoundation SDKs, `make`, and the vendored miniaudio **0.11.26** at commit `877ea4a7c2601c7b0f2a44e83dfac42e6470fea6`. The Makefile rejects a different Zig version. The host links the macOS frameworks and miniaudio; no other runtime dependency is used. Zig's standard JSON parser needs compiler-rt, so the build emits it with `-fcompiler-rt`.

```sh
make build
make test
make offline                 # five-second stereo PCM16 WAV
make bench                   # ten-second, 32-voice ReleaseFast offline benchmark
make spectral                # reproducible PolyBLEP energy comparison
make run                     # interactive keyboard lab
make stress                  # ten-minute deterministic 32-voice hardware workload
./build/patchwork --offline my-tone.wav 5
./build/patchwork --bench 10
```

The live app starts with gain 0.16 (maximum 0.16); begin at low system volume. Tabs switch Notes/Edit/Presets. The note layout is `Z S X D C V G B H N J M` and `Q 2 W 3 E R 5 T 6 Y 7 U`. `[` and `]` adjust the 250 ms default gate by 50 ms; `L` toggles latch mode and repeating a held note releases it. `Esc` sends panic through an out-of-band atomic. In Edit, arrows choose and change waveform, oscillator mode, pulse width, coarse/fine tuning, ADSR and gain. Presets load with Enter and save with `s`; replacing a name requires `y`. `?` displays help and Ctrl-Q exits. Terminal key-up events are not assumed: normal notes expire by audio sample time, and key repeat is debounced for 30 ms when it can be distinguished.

## Voice engine and event timing

`PWEngine` is a fixed 32-voice pool. MIDI note `n` uses equal temperament:

`f = 440 × 2^((n − 69) / 12)`

Coarse tuning adds semitones and fine tuning adds cents in the exponent. Each voice owns oscillator phase, target/current frequency, note identity, envelope, sample-clock gate deadline and a short transition state. Retuning active notes updates frequency through smoothing; ADSR edits affect active voices; waveform changes crossfade over 5 ms; pulse width and master gain are smoothed. The one-pole parameter smoother approaches its target exponentially. ADSR is linear in amplitude, with attack/decay/release durations in seconds and sustain in `[0,1]`.

Idle voices are chosen first, then releasing voices, then the oldest active voice; equal ages resolve to the lowest pool index. Repeated note-on for a currently held MIDI note retriggers that voice. A 64-sample linear transition blends the last pre-change sample toward the newly rendered oscillator/envelope on retrigger and steal. This trades a small transient in the new voice for bounded discontinuity; the test checks the first-sample jump in both cases. Expired fixed gates are scheduled against `sample_clock`, so rendering identical events in different block partitions expires on the same frame. Panic marks all voices for release safely from the callback.

Summation uses a constant `1/sqrt(32)` voice scale, independent of how many voices are active, then the smoothed master gain. The final output is clamped to ±0.95. This is conservative headroom, not loudness normalization; at low voice counts it will sound quieter. The renderer writes finite stereo samples and uses no allocation.

## Oscillator mathematics

Phase `p` is normalized to `[0,1)`, and `dt = f / sample_rate`. Sine is `sin(2πp)`. Triangle is `1 - 4|p - 0.5|`. Naive saw is `2p - 1`; naive pulse is +1 for `p < width`, −1 otherwise. Pulse width range is 0.05–0.95. Sine remains uncorrected; triangle is explicitly displayed as naive because it has slope discontinuities and this implementation only corrects value discontinuities. The oscillator bank is not alias-free.

PolyBLEP adds a compact polynomial correction around a discontinuity. For normalized distance `x` over one `dt` support at the start/end of a cycle:

```
blep(x, dt) = 2(x/dt) - (x/dt)^2 - 1                  0 ≤ x < dt
blep(x, dt) = (x/dt)^2 + 2(x/dt) + 1                  -dt < x < 0
blep(x, dt) = 0                                        otherwise
```

Saw subtracts the correction at its phase wrap. Pulse adds it at the wrap and subtracts it at the width edge; therefore both discontinuities receive correction even for non-50% width. Supported frequency is kept below Nyquist and `dt` is bounded below 0.5. The polynomial has finite support and reduces, but does not eliminate, folded energy. Phase remains continuous through waveform/mode edits; width edits are smoothed.

`make spectral` renders coherent 2048-frame notes at FFT bins 37, 137 and 341 (about 867, 3209 and 7992 Hz at 48 kHz), applies the same periodic Hann window and normalizes magnitudes by its coherent gain. It sums squared magnitudes outside ±2 bins around each integer harmonic below Nyquist. Pulse width is 0.23. Representative measured reductions are:

| Wave | Bin 37 | Bin 137 | Bin 341 |
| --- | ---: | ---: | ---: |
| Saw non-harmonic energy | 97.4% | 97.7% | 99.8% |
| Pulse non-harmonic energy, width 0.23 | 11.6% | 33.1% | 38.0% |

The raw, deterministic measurements are printed by `make spectral`; small platform/compiler differences may affect the final digits. These tests quantify non-harmonic leakage for the chosen coherent pitches and exclusion rule, not total aliasing for all pitches or perceptual quality.

## Visualization and callback ownership

The callback renders interleaved float32 stereo into miniaudio's output buffer. It consumes validated commands from a 64-entry SPSC ring. The UI owns its producer index and command payload; the callback owns the consumer index and `PWEngine`. On full queue, the newest command is dropped and counted. Panic is a separate atomic request so it cannot be stranded behind a full queue.

The callback also downsamples no data: it collects mono-left postmix samples into a fixed 2048-sample staging array, then publishes completed snapshots into a four-slot SPSC ring. The callback owns the staging buffer and producer index; the UI owns the consumer index. If the ring is full, the newest completed snapshot is dropped and counted. The callback never waits for visualization. The UI copies a published snapshot before plotting or running FFT.

The oscilloscope uses actual postmix samples, fixed ±1 full scale, a 2048-sample time window, and the first rising zero crossing (or sample zero when none exists). The spectrum uses a radix-2 2048-point FFT and periodic Hann window `w[n] = 0.5 − 0.5 cos(2πn/N)`. Its single-sided amplitude is `2|X[k]| / sum(w)` except DC and Nyquist, which are not doubled. Display resolution is `sample_rate / 2048` (23.4375 Hz at 48 kHz), log frequency spans 20 Hz to Nyquist, and the dBFS display floor is −72 dB. The UI refreshes at most 30 Hz. FFT, plotting, filesystem work and terminal output all stay on the UI thread.

Callback timing uses `mach_absolute_time`, atomics and a fixed 1 μs histogram. Deadline is callback frames divided by negotiated sample rate. Reports include p50/p99/max, deadline exceedances, frame range, active voice peak, and queue drop counters. Instrumentation has callback overhead and cannot expose CoreAudio hardware underruns.

## Presets

Schema version 1 JSON stores name, waveform, oscillator mode, pulse width, coarse/fine tuning, ADSR and gain. Transient voice state, UI focus and device settings are excluded. Names are 1–40 ASCII letters, digits, dash or underscore. The Zig parser rejects unknown/missing fields, unsupported schema, non-finite or out-of-range values before publishing any settings. The UI writes a temporary file, fsyncs it, renames atomically, and syncs the containing directory where supported. The default directory is `~/Library/Application Support/patchwork/presets`; `PATCHWORK_PRESET_DIR` overrides it. Three examples live in `presets/`.

## Tests and measurements

`make test` runs ten deterministic Zig tests for MIDI tuning, voice priority/ties, repeated note behavior, retrigger/steal transitions, sample-time gates across block partitions, oscillator finiteness at high frequency/extreme pulse width, sine FFT bin and amplitude calibration, silence, PolyBLEP spectral reduction, preset validation/round-trip and gain/clamp safety. It also compares two offline WAV files byte-for-byte and validates all three example presets.

On this Mac, Zig 0.17.1 targets `aarch64-macos`; `uname -a` reports Darwin 27.2.0 ARM64 and the installed SDK is 27.2. The ten-second ReleaseFast benchmark rendered 32 simultaneously held sine notes at 48 kHz and 256-frame internal blocks in 0.183614 seconds (54.46× real time). The M0 benchmark was 0.088747 seconds (112.68×), about 2.07× faster. M0 had a simpler single-pitch/stress oscillator workload; M1's 32-note workload traverses per-voice identity, envelope, gate, tuning and transition state. This points to additional per-voice work as a likely contributor, but is not a profile and has not been optimized. Both values are offline throughput measurements only; they prove no callback deadline or real-time guarantee.

The M1 implementation compiled and passed deterministic and offline checks locally. A short PTY-assisted live startup reached CoreAudio initialization, which returned miniaudio `MA_NO_BACKEND` (`-203`); `system_profiler SPAudioDataType` reports no devices. The app restored the terminal and printed the initialization error. Therefore live playing, parameter editing against hardware, visual observation of real output, preset UI workflow, and the ten-minute M1 workload have not been physically validated here.

The maintainer's reported M0 physical run (recorded in the M1 specification) was audible and ran 11,111 callbacks at 256 frames: p50 51 μs, p99 121 μs, maximum 199 μs, zero reported callback deadline overruns and command drops. It lasted about one minute; the original ten-minute criterion was not met. Those are historical M0 results and do not validate M1's more complex callback or the new visualization transport. No hardware underrun count was available. M1 hardware acceptance remains outstanding: connect a physical CoreAudio output, run `make stress` for ten minutes with visualizations active, play overlapping notes, compare naive and PolyBLEP at high notes, edit all parameters, observe both plots, save/reload presets, resize and exit, then record negotiated format, callback p50/p99/max, overruns, command/visual drops, duration and audible artifacts. Do not infer hardware underrun count from callback timings.
