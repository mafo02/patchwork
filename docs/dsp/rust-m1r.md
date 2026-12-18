# Rust M1.R engine and validation

Historical M1.R snapshot. The outstanding findings and callback instrumentation described below were addressed for the modular runtime; see [M2.1 modular graph runtime](modular-graph.md) for current behavior and validation.

## Toolchain and dependencies

The project pins Rust 1.100.1 in `rust-toolchain.toml`; Cargo.lock resolves compatible versions CPAL 0.16.0, Clap 4.6.10, RustFFT 6.4.1, Hound 3.5.1, Serde 1.0.230 and serde_json 1.0.157. The primary target is macOS ARM64. CPAL selects the default host/device. No terminal UI or M2 graph code is included. `rtrb` is not used: live notes and settings are initialized before stream start, and this milestone has no interactive producer requiring a queue. Panic is exposed directly by Engine; there is no control queue to saturate.

## Library interface and runtime ownership

`src/lib.rs` exposes `Engine`, `Preset`, `Wave`, `OscMode`, `NoteEvent`, `render_events`, `analyze` and spectral measurement. The engine is usable without CPAL and writes stereo samples into caller-owned slices. It has no filesystem or CLI dependencies. `src/main.rs` performs argument parsing, preset I/O, CPAL lifecycle, and WAV handling.

`Engine` owns 32 fixed voices, sample clock, validated preset, smoothing state and peak. Each voice holds phase, frequency target, MIDI identity, held state, age, gate deadline, ADSR state and retrigger transition. Idle voices are preferred, then oldest releasing voice, then oldest active voice; index resolves ties. Retriggering a held note reuses its voice. Fixed gates expire against the sample clock. `panic()` releases all held voices.

The CPAL callback owns the engine and renders directly into its provided f32 stereo output. The callback allocates no buffers, takes no locks and does no logging or I/O. It reports callback errors through CPAL's separate error callback. Current implementation accepts default f32 stereo configurations and rejects other formats; it prints negotiated sample rate and channel count. CPAL callback frame counts and timing percentiles are not yet instrumented.

## DSP decisions

MIDI pitch is `440 × 2^((n − 69 + semitones + cents/100) / 12)`. Oscillator phase is continuous and normalized modulo one. Sine uses `sin(2πp)`, triangle uses `1 − 4|p − 0.5|`, saw uses `2p − 1`, and pulse switches between +1 and −1 at the smoothed pulse width (0.05–0.95). PolyBLEP applies a compact quadratic correction over one `dt = f/sample_rate` support around the saw wrap and both pulse edges. It reduces discontinuity energy but is not alias-free. Triangle remains naive.

ADSR is linear in amplitude, with attack/decay/release in seconds. Zero-duration stages transition immediately. Frequency, pulse width and master gain use one-pole smoothing. The fixed pool scales its sum by `1/sqrt(32)`, independent of active count, then applies master gain and clamps to ±0.95. This preserves conservative M1 headroom but makes low voice counts relatively quiet. A 64-sample blend from the last sample is used when retriggering or stealing a voice.

This first Rust pass preserves the main DSP model and v1 preset fields. It does not yet reproduce all Zig behavior: live waveform crossfade and active-note retuning behavior require further validation; its parameter smoothing is an initial approximation. The RustFFT spectral comparisons may differ numerically from Zig because FFT implementation and f32 arithmetic differ.

## Presets

Serde reads version-1 JSON with unknown fields denied. Validation checks version, name, finite JSON numbers and the existing ranges before engine initialization. Repository examples are under `presets/`. Lookup searches those examples first, then `PATCHWORK_PRESET_DIR`, then `~/Library/Application Support/patchwork/presets`. Saving presets is out of scope.

## CLI and musical material

- `patchwork play --note A4 --wave saw --seconds 2`
- `patchwork play --notes C4,E4,G4 --preset soft-sine`
- `patchwork play --demo arpeggio`
- `patchwork render --demo polyphony --output polyphony.wav`
- `patchwork analyze --note A4 --wave saw`
- `patchwork presets list` / `patchwork presets validate soft-sine`
- `patchwork demos`, `patchwork bench`, `patchwork spectral`, `patchwork stress --seconds 600`

The arpeggio and polyphony demonstrations are fixed note events rendered by the same Engine as live play. `oscillator-tour` renders six two-second segments: sine, triangle, saw and pulse at A4, then naive and PolyBLEP saw at C#7. The tour is renderable offline; live `play --demo oscillator-tour` still uses the shared note sequence without switching waveform segments. Offline WAV is stereo PCM16, 48 kHz by default, rendered in 256-frame blocks with clamped deterministic conversion. Analysis uses a periodic Hann window and 2048-point RustFFT; resolution is sample rate / 2048. The analyzer reports peak, RMS and dominant-bin frequency.

## Verification and measurements

Execution platform: Darwin 27.2.0 ARM64, Rust 1.100.1, CPAL 0.16.0. `cargo check`, `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (8 unit tests), and `cargo build --release` passed. `make test` passed, including byte-identical repeated arpeggio WAV output and offline WAVs for all three demonstrations. `make offline`, `make spectral`, and validation of all three presets passed. The CLI analyzer reported peak 0.02267, RMS 0.00964 and a dominant bin at 445.31 Hz for A4 after correcting for interleaved stereo; resolution is 23.4375 Hz.

The ten-second Release benchmark used 32 simultaneously held sine voices at 48 kHz and 256-frame blocks. It completed in 0.135786 seconds (73.65× real time). The historical Zig M1 run measured 0.183614 seconds (54.46×), but this Rust benchmark is not an exact match for the M1 stress workload. These are offline measurements, not callback timing evidence.

## Limitations and physical acceptance

My local CPAL attempts returned an opaque CoreAudio backend error, and `system_profiler SPAudioDataType` listed no devices. The maintainer reports audible output from `patchwork stress --seconds 10` and completion of the full ten-minute stress run with no error messages from Patchwork. The negotiated format, callback frame sizes and timing percentiles, deadline exceedances, command drops and audible artifacts were not reported; the command does not currently emit callback timing or drop metrics. The implementation's stress stream has deterministic periodic 32-note events but no periodic parameter changes. Device format support is currently limited to default f32 stereo. The full live four-wave oscillator tour also remains outstanding. Record the missing workload observations when available; no hardware underrun count should be inferred from callback duration.
