# Musical responsiveness

Status: M2.4 implementation notes.

The audition path has observable software boundaries:

1. Crossterm returns a terminal event. Timing starts here; Patchwork cannot observe physical key actuation or terminal transport delay.
2. The UI interprets the event and publishes a command to a bounded SPSC queue.
3. The CPAL callback starts and consumes up to 64 commands at its next boundary. Command timing records this callback boundary and the first affected engine sample clock.
4. The prepared engine applies the note or instrument action and renders into the device-provided output buffer.
5. CoreAudio schedules device output. Application timestamps do not measure DAC, speaker or acoustic latency.

The callback does not allocate, lock, log, perform I/O or wait. Timing samples use a preallocated bounded ring; on overflow, the callback drops the newest sample and increments an atomic counter. The UI keeps a rolling window of 1,024 applied command timings. Timing collection adds a monotonic timestamp at command publication, callback-boundary timestamping and a duration clock around `RealtimeAudio::process`, plus bounded atomic/ring writes. UI aggregation and quantile calculation stay outside the callback.

The event loop redraws at most once before waiting, then processes up to 32 immediately available terminal events per refresh. Its wait is capped at 33 ms and wakes immediately on input. Musical commands publish while draining events; they do not wait for a screen refresh. Terminal-marked repeats retrigger notes in Timed mode and are ignored in Latch and Hold. Hold mode is only offered after the terminal has actually delivered a key-release event. Terminals that cannot distinguish a genuine press from a repeat have a documented key-repeat limitation.

The default CPAL buffer request is unchanged when `--buffer-frames` is omitted. Fixed requests accept 64, 128, 256 or 512 frames. CPAL may reject a fixed request; Patchwork reports the stream creation error and does not silently substitute another size. The UI reports the request and actual callback frame minimum/average/maximum, execution percentiles and deadline misses. These observations do not guarantee output latency or glitch-free playback. In this environment `system_profiler SPAudioDataType` showed no devices and live stream creation returned a CoreAudio backend error, so actual CPAL callback measurements remain unavailable.

`bench-response` workloads use the same `AuditionClient` and `RealtimeAudio` command path with deterministic event schedules at 48 kHz. Timed runs last at least 60 seconds after warm-up by default and repeat the fixed schedule, then render 2.5 seconds of tail samples after the final command is applied. Callback starts follow a fixed interval; after a simulated overrun, the harness runs the next callback immediately to catch up. It is an ordinary host thread, not a real-time scheduler. `ui-pressure` uses Ratatui's in-memory `TestBackend`. Timing distributions include host scheduling jitter and are useful for same-host regression comparisons; they are not CoreAudio measurements. A run with zero simulated deadline misses does not establish that physical playback is glitch-free.

For physical macOS validation, warm up, then spend at least 60 seconds playing each instrument/configuration pair and capture the exit diagnostics:

```sh
cargo run --release -- audition --instrument baseline --buffer-frames 64 --diagnostics
cargo run --release -- audition --instrument baseline --buffer-frames 128 --diagnostics
cargo run --release -- audition --instrument baseline --buffer-frames 256 --diagnostics
cargo run --release -- audition --instrument baseline --buffer-frames 512 --diagnostics
cargo run --release -- audition --instrument velvet-circuit --buffer-frames 64 --diagnostics
cargo run --release -- audition --instrument velvet-circuit --buffer-frames 128 --diagnostics
cargo run --release -- audition --instrument velvet-circuit --buffer-frames 256 --diagnostics
cargo run --release -- audition --instrument velvet-circuit --buffer-frames 512 --diagnostics
```

Play both rows, repeated pitches, chords and instrument changes in each available mode. Choose a recommended configuration from device measurements and ordinary playing, then run that audition for ten minutes. Record subjective key-to-sound feel separately from callback and command statistics. Use `patchwork bench-response --workload rapid-run --buffer-frames 128 --seconds 60 --json-output response.json` for a repeatable paced simulation.
