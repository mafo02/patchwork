# M2.1 modular graph runtime

Status: implemented and locally validated; physical CoreAudio acceptance remains outstanding.

## Runtime model

`src/graph` defines module kinds, typed ports, connections, definitions, compilation, per-voice instances and the polyphonic graph engine. `src/dsp` contains the shared oscillator and envelope implementations. Baseline presets compile into NoteInput → Oscillator → Amplifier → Output with an ADSR control connection; the former fixed topology is no longer an active engine.

The seven module types are NoteInput, Oscillator, ADSR, Constant, Mixer, Amplifier and Output. Audio ports connect only to audio ports; control ports must agree on units; events connect only to event inputs. Compilation rejects duplicate module IDs, unknown endpoints or ports, wrong directions or types, multiple connections to one input, missing required connections, malformed output selection, invalid module parameters, invalid ADSR voice-lifecycle designation, and cycles. Limits are 64 modules and 128 connections per graph. Mixer input arity is fixed at compilation. The graph must designate exactly one Output module.

Compilation performs stable Kahn topological sorting, using module identifiers to break ties. It resolves every input to a module slot and port index. The compiled plan is immutable and shared by reference. `GraphEngine::from_graph` prepares 32 independent module state/value arrays and a fixed-capacity 256-entry parameter event vector before rendering. Per-sample execution walks the plan and resolves no names or connections. Voice selection is idle, then releasing, then oldest active, with index tie-breaks. M2.1 used `1/sqrt(32)` normalization; M2.2 removes that fixed attenuation, applies calibrated instrument gain to each voice, applies smoothed master gain after summation, and reports output levels and limiter counts. The final output remains bounded to ±0.95. Voice retriggers/steals fade over 64 samples. Static note events are validated/sorted before playback, and parameter names are resolved before scheduling.

Parameter updates have compact enum payloads and sample timestamps. At most 256 can be scheduled in an engine instance. Updates affect all prepared voice instances at that timestamp. Active oscillator frequency moves retain smoothing; waveform changes fade for 5 ms. Graph topology and module parameter definitions remain fixed while rendering. Reset clears module, smoothing, transition and scheduling state and restores original graph parameters.

## Reference graphs and demonstrations

| Instrument | Modules | Signal path | Estimated 32-voice graph state |
|---|---:|---|---:|
| Baseline | 5 | one preset oscillator → ADSR amplifier | 16,384 B |
| Twin | 7 | saw + detuned pulse → 2-input mixer → ADSR amplifier | 22,272 B |
| Foundation | 8 | two detuned saws + octave-down sine → 3-input mixer → ADSR amplifier | 25,216 B |

Memory estimates include the three prepared per-voice vectors and their element storage; they exclude shared compiled graph metadata, allocator bookkeeping and executable/code memory. The definition and compiled plan are shared across voices. The estimates are useful for comparing reference graphs, not exact resident-set measurements.

The CLI demonstrations are `oscillator-tour`, `arpeggio`, `polyphony`, `graph-comparison`, `detuning`, `sub-oscillator` and `parameter-movement`. Live playback and WAV rendering use the same event list and parameter scheduling code for each demonstration. Parameter movement maps to modules present in the selected graph: oscillator and amplifier in Baseline, oscillator and mixer in Twin/Foundation. `instruments inspect NAME` prints modules, edges, execution order and memory estimates.

## M1.R findings addressed

- An allocated voice initializes oscillator frequency directly to its requested MIDI note before rendering.
- Sample rate, graph, master gain and prepared voice state are private engine fields; constructors and parameter scheduling validate input.
- Oscillator and envelope DSP are shared in `src/dsp`, rather than duplicated between baseline and modular instruments.
- Oscillator-tour uses the same event and parameter timeline for offline and CPAL playback.
- Reset clears smoothing and transition values; event ordering, input values, stereo buffer lengths, gates and sample-clock overflow are checked.
- Callback metrics use preallocated atomics and a fixed 1 μs histogram. The callback records frames and elapsed render time; percentile aggregation occurs after playback. Output reports negotiated format, callback size range and average, p50/p99/max render duration, deadline exceedances and stream error count. There is no live command producer in M2.1: demo events are prepared before stream creation, so the drop count is zero.

## Local measurements

Measured on Darwin 27.2 ARM64 (Apple T8103), Rust 1.100.1, release profile, 48 kHz, 256-frame stereo blocks, 32 simultaneously held notes, ten seconds of rendering. These are one-run offline measurements, not hard real-time guarantees. Compilation and preparation time are small and should be treated as coarse timer readings.

| Graph | Compile | Prepare 32 voices | Render 10 s | Throughput | State estimate |
|---|---:|---:|---:|---:|---:|
| Baseline | 0.000117 s | 0.000006 s | 0.490117 s | 20.40× | 16,384 B |
| Twin | 0.000104 s | 0.000010 s | 0.644107 s | 15.53× | 22,272 B |
| Foundation | 0.000107 s | 0.000010 s | 0.838451 s | 11.93× | 25,216 B |

Historical M1.R's fixed-topology 32-note workload rendered ten seconds in 0.135786 s (73.65×). The current Baseline graph is about 3.61× slower by wall time; throughput is 20.40× versus 73.65×, about 72.3% lower. This comparison is approximate: the previous number came from an earlier build and the graph runner now evaluates typed modules per sample. It quantifies observed execution overhead for investigation; it is not a Zig-versus-Rust comparison. All references remain above real-time throughput offline, but offline speed does not establish callback safety.

Automated checks passed: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (16 tests), `cargo build --release`, `make bench`, repeated arpeggio WAV byte comparison, graph comparison renders for all three graphs, detuning, sub-oscillator, parameter movement, and Foundation spectral analysis. The Foundation A4 analysis reported peak 0.32276, RMS 0.17685, dominant bin 445.31 Hz at 23.44 Hz resolution.

## Acceptance still outstanding

This machine currently reports no devices from `system_profiler SPAudioDataType`. A local Foundation `play` attempt failed at CPAL/CoreAudio stream setup with “An unknown error unknown to the coreaudio-rs API occurred”. Consequently, this run has no negotiated device format, callback timing, measured device errors after stream start, audible verification or 10-minute hardware stress results. The CLI's instrumentation is restored, but the specified ten-minute Foundation stress must still be run on a working physical CoreAudio output using `make stress` (equivalent to `cargo run --release -- stress --instrument foundation --seconds 600`) and its report recorded. The user previously reported successful audible M1.R playback and a clean ten-minute M1.R stress; that does not validate the new M2.1 callback or Foundation graph.

This is the historical M2.1 acceptance record. M2.2 adds filters, noise and control processing as specified in its milestone; no LFOs, effects, compound instruments, graph serialization, dynamic graph replacement or TUI were added.

## M2.5 graph modulation

The current catalogue also includes LFO, RandomControl, SampleHold, ControlMultiply, ControlCurve and PitchRatio. All control connections carry an explicit unit and are checked at graph compilation. `ControlMultiply` accepts only supported unit products; `PitchRatio` explicitly converts cents or semitones to a unitless frequency ratio. Control curves accept normalized input and map it to a linear, power-law or positive exponential output range.

The modulation modules hold state in each voice's prepared module slot. LFO and sample-and-hold phase advance by exactly `rate_hz / sample_rate` per rendered sample. Retrigger phase starts at zero on note-on; PerVoiceContinuous keeps that voice's phase across note events; Randomized derives a stable phase from the graph seed, module ID and voice ID. RandomControl uses an independent xorshift stream for every voice. SampleHold captures on its first rendered sample and at each subsequent phase wrap. Reset restores the same sequence.

An LFO can take a dynamic Hertz input. Oscillator frequency and pulse-width modulation and connected filter controls are consumed sample-by-sample; ordinary discrete parameter smoothing remains in place for unconnected controls. Continuous filter cutoff uses a 32,772-byte per-engine table for 8,193 tangent coefficients, prepared before playback. The lookup is generated for the engine's sample rate, spans the filter's supported cutoff range, and linearly interpolates coefficients. At 48 kHz the test's 100,000-point sweep measured maximum relative tangent error 9.3e-7 and a 48,000-sample low-pass sweep maximum absolute audio error 3.6e-7. The exact coefficient path remains available to direct DSP callers and is used by the numerical comparison test.

M2.5 reference graphs and 32-voice performance results are recorded in [the modulation milestone notes](rust-m2.5.md). This supplements the historical M2.1 execution, memory and CoreAudio acceptance record above.
