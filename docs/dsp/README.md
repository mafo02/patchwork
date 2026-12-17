# M0 DSP and validation

## DSP model

The oscillator stores phase as a `f64` value in `[0, 1)`. For each frame it advances by `frequency / sample_rate`, then removes the integer part. Frequency is expressed in Hz. The core accepts finite frequencies from 20 Hz up to (but not including) Nyquist; the 32-voice stress spread is clamped below Nyquist per voice.

Waveform equations use normalized phase `p`:

- Sine: `sin(2πp)`.
- Triangle: `1 - 4|p - 0.5|`.
- Saw: `2p - 1`.
- Pulse: `+1` while `p < pulse_width`, otherwise `-1`; pulse width is restricted to `[0.05, 0.95]`.

Triangle, saw and pulse edges are discontinuous or have slope discontinuities. Their high harmonics fold above Nyquist and alias into the audible band. M0 accepts that tradeoff; the oscillators are not band-limited. Frequency and pulse-width changes ease toward the target, waveform selection crossfades over 5 ms, and master gain uses a per-sample one-pole transition. The master gain is capped at 0.15. Summed voice output is averaged by voice count before gain.

The linear ADSR advances by one sample at a time. Attack adds `1 / (sample_rate × attack_seconds)` until 1. Decay subtracts `(1 - sustain) / (sample_rate × decay_seconds)` until sustain. Release captures the current level at gate-off and subtracts `release_start / (sample_rate × release_seconds)` until zero. A zero-duration stage transitions immediately. Gate-on retriggers the envelope from zero; oscillator phase continues. Gate-off during attack or decay releases from the current level, so there is no instantaneous level jump.

`PWEngine` is fixed-size and holds 32 oscillator/envelope states. Initialization and parameter validation happen before audio starts, except commands received from the UI are applied by the callback after dequeuing a validated command. Rendering uses caller-provided output storage and does not allocate.

## Audio thread and ownership

The UI thread owns mutable display state and the write end of a 64-entry single-producer/single-consumer command queue. The audio callback owns `PWEngine`, drains the queue, and writes interleaved stereo float samples. Queue indices use acquire/release atomics. If the queue is full, the newest command is dropped and counted; the callback never waits for space. The callback performs no allocation, lock acquisition, terminal I/O, logging or sleep. Timing instrumentation uses `mach_absolute_time()` and fixed atomic counters/histogram buckets; results are read and printed after stopping the device.

The live adapter explicitly selects miniaudio's CoreAudio backend. It requests float32 stereo at 48 kHz and 256 frames, then uses the device's negotiated sample rate and callback frame count. A non-float32-stereo callback is rejected instead of misinterpreting the buffer. Startup reports both the callback format and miniaudio's internal hardware format/rate/period. Device period is a request; callback frame count is authoritative.

## Build and use

Prerequisites on macOS ARM64:

- Zig **0.17.1** (`.zig-version`); the Makefile rejects another Zig version.
- Apple Command Line Tools with `clang`, macOS CoreAudio, AudioToolbox, AudioUnit and CoreFoundation SDKs.
- `make` and standard macOS command-line utilities.
- miniaudio **0.11.26**, vendored at `vendor/miniaudio/`, upstream commit `877ea4a7c2601c7b0f2a44e83dfac42e6470fea6`. Its license offers Unlicense or MIT No Attribution; see `vendor/miniaudio/LICENSE` and the header notice.

Commands:

```sh
make build                 # ReleaseFast Zig DSP + native CoreAudio executable
make test                  # Zig tests and byte-for-byte deterministic WAV export check
make offline               # Write patchwork-tone.wav
make bench                 # 10-second, 32-voice offline render benchmark
make run                   # Start the keyboard lab
make stress                # 10-minute 32-voice live session; use keys while it runs
./build/patchwork --offline my-tone.wav 5
./build/patchwork --bench 10
```

Live controls: `space` gates the envelope; `w` cycles sine, triangle, saw and pulse; `+`/`-` changes frequency by a semitone; `[`/`]` changes pulse width by 0.05; `a/A`, `d/D`, `s/S`, and `r/R` decrease/increase attack, decay, sustain and release; `v` toggles one/32 voices; `q` stops and exits. Controls are read on the UI thread. The lab starts at 0.045 gain; start with low system volume.

## Deterministic verification

The four Zig tests cover phase wrapping and frequency progression, waveform bounds and pulse-width validation, ADSR stages/zero durations/retrigger/release continuity, and equality of a 1024-frame render against 256/256/512-frame partitions. `make test` also exports the same two-second WAV twice and compares the files byte for byte.

On this Mac, `make test` passed. The generated file is RIFF PCM16 stereo, 48 kHz, five seconds for the manual export. The 10-second offline ReleaseFast benchmark rendered 32 voices at 48 kHz in 0.088747 seconds (112.68× real time). This is an offline throughput measurement, not a real-time guarantee.

## Hardware validation record (2026-12-17)

The CoreAudio source compiled and linked against the installed macOS 27.2 SDK. I attempted to initialize the explicitly selected CoreAudio backend; miniaudio returned `MA_NO_BACKEND` (`-203`). `system_profiler SPAudioDataType` reports no audio devices in this environment. A brief run before forcing the backend used miniaudio's null playback device, so its callback timings are not treated as hardware evidence.

The requested 10-minute physical-device run, audible waveform/gate checks, negotiated hardware format report, and hardware glitch/underrun observation could not be completed because no CoreAudio device is exposed to this process. Hardware acceptance remains pending. The app now fails with the CoreAudio initialization error rather than silently falling back to the null backend. Once a device is available, run `make stress`, edit all controls and toggle 32 voices during the full ten minutes; the shutdown report prints callback p50/p99/max and deadline-overrun counts. Miniaudio does not expose a CoreAudio hardware-underrun counter through this adapter. Timing instrumentation has 1 μs histogram buckets and atomic counters, so it adds some callback overhead.
