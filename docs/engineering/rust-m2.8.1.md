# M2.8.1 engineering results

Date: 2026-12-19. Platform: macOS ARM64 (Apple M1), Rust/Cargo 1.100.1. Baseline revision: `19f5361` (`M2.8.1 Spec`). Work was performed on local `main` and is committed separately; it has not been pushed.

## Baseline captured before implementation

Before edits, the required baseline commands passed: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (81 library and 15 binary tests), `cargo build --release`, `make test`, and `git diff --check`. The then-current callback allocation paths did not have a dedicated allocator probe.

The 48 kHz, stereo, 10-second offline `bench` matrix used three runs for each of seven instruments and voice counts 0, 1, 4, 16 and 32 (105 observations). The same release command and matrix were repeated after implementation. Per-cell medians changed from −0.08% to −2.90% elapsed time (all faster in this run); because there was no DSP optimization and the differences are small, treat them as normal host/run variation, not a performance improvement. Full raw baseline and post-change output was retained under `/private/tmp/m2.8.1-{baseline,after}-offline.txt` during execution.

The same release `rapid-run` response scenario (Glass Tide Cathedral, 48 kHz, 877 commands, 60 requested seconds) was measured at both 128 and 256 simulated callback frames. All commands were applied; no publication failure or timing sample drop occurred.

| Frames | Phase | Callback p50 / p95 / p99 | Maximum | Simulated deadline exceedances |
|---:|---|---:|---:|---:|
| 128 | Before | 2,076 / 2,524 / 2,682 µs | 18,933 µs | 316 |
| 128 | After | 2,105 / 2,555 / 2,710 µs | 4,529 µs | 604 |
| 256 | Before | 4,120 / 4,990 / 5,300 µs | 24,478 µs | 78 |
| 256 | After | 4,213 / 5,058 / 5,403 µs | 20,561 µs | 207 |

These paced-simulation percentiles increased about 1–2.3%; the deadline exceedance counts also increased. The maxima moved in opposite directions and are outlier-sensitive. This is a performance regression signal to retain for follow-up, not a basis for speculative tuning: the change set addresses callback failure handling, diagnostics, parameter queue reclamation and lifecycle correctness, and does not change the synthesis graph. This harness is not a physical audio callback and the exceedances do not indicate actual CoreAudio underruns. JSON reports were written to `/private/tmp/m2.8.1-{baseline,after}-cathedral-rapid-{128,256}.json`.

The remaining deterministic response workloads were also run at both frame sizes. Each cell below is one paced 60-second measurement except saturation, which is an immediate queue-fill/panic/recovery check. Baseline rapid-run values come from the dedicated pre-change baseline; repeated-note, polyphonic, switching and saturation values come from the earlier M2.8 release reports at the same unchanged source baseline; UI-pressure was repeated using the pre-change release binary.

| Workload | Frames | Baseline p50 / p99 µs | After p50 / p99 µs | Deadline exceeds before → after |
|---|---:|---:|---:|---:|
| Repeated note | 128 | 2,109 / 2,734 | 2,106 / 2,717 | 447 → 662 |
| Repeated note | 256 | 3,889 / 5,174 | 4,211 / 5,394 | 54 → 183 |
| Polyphonic | 128 | 2,131 / 2,714 | 2,116 / 2,719 | 379 → 914 |
| Polyphonic | 256 | 3,944 / 4,742 | 4,231 / 5,415 | 20 → 296 |
| Instrument switch | 128 | 35 / 322 | 35 / 316 | 1 → 0 |
| Instrument switch | 256 | 70 / 602 | 70 / 604 | 0 → 0 |
| UI pressure | 128 | 2,047 / 2,641 | 2,110 / 2,709 | 171 → 547 |
| UI pressure | 256 | 4,096 / 5,270 | 4,197 / 5,384 | 63 → 162 |
| Panic/saturation | 128 | 15 / 72 | 15 / 46 | 0 → 0 |
| Panic/saturation | 256 | 31 / 87 | 31 / 67 | 0 → 0 |

The largest median change is +8.3% (repeated-note at 256 frames), below the 10% median investigation threshold. Polyphonic 256-frame p99 rose 14.2% and its simulation recorded more deadline exceedances; this tail result is retained as a limitation alongside the increase in exceedance counts for repeated-note and UI-pressure. All ordinary scenarios applied every published command. Saturation published 257 commands, invalidated 256 at panic, applied one recovery command, reported one publication failure, zero timing drops and `recovered_after_panic=true` at both buffer sizes. These single-run responsiveness measurements are sensitive to host scheduling and are not physical deadline evidence. Raw JSON and text output were retained under `/private/tmp/m2.8.1-{baseline,after}-cathedral-*`.

`reverb-analysis` after the correction measured 0.510/2.000/6.002/11.997 s for requested 0.5/2/6/12 s RT60, with 94,188 bytes reported for the selected 48 kHz graph. Damping reported broadband 2.317 s, below 1 kHz 2.738 s and above 4 kHz 1.036 s. The corrected reset characterization separately measured empty and populated histories. Each populated batch warmed 12,000 frames outside the timed interval and verified nonzero output (small: 0.137851 peak; maximum: 0.058367 peak); 960 batch resets took 5.3 ns/reset and 6.8 ns/reset respectively. These sub-microsecond batch-derived figures are timer-resolution-sensitive and confirm constant-work reset behavior, not a real-time guarantee.

## Implementation and regression evidence

- 93 library tests, 20 binary tests and one isolated callback allocator integration test pass. The allocator probe observed zero allocations and zero deallocations in its measured paths: dense rendering and repeated parameters, invalid note input, populated Cathedral effects, instrument activation/crossfade, panic and full reset. It is selected-path evidence, not proof covering every callback path.
- Parameter scheduling passed a 100,000-update capacity-reuse test. Equal-frame order, full capacity, invalidation on panic, persistence of current settings through panic and defaults after full reset are covered.
- Panic fade partition, crossfade coalescing, panic during transition, malformed input, negotiated-rate conversion, sample-rate fade/smoothing, statistics and histogram boundaries have targeted regressions.
- `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`, `make test` and `git diff --check` all passed. `make test` re-rendered its deterministic demos; its two `stereo-width` renders compared equal.
- Seven representative renders (`arpeggio`, `modulation-tour`, `chorus-pad`, `modulated-delay`, `room-tour`, `stereo-width`, `cathedral-pad`) matched byte-for-byte before and after the correction. SHA-256 values respectively: `9ae63c9fd4e1a5a522a565a0b690f7c2bf8d3b27075e3b43ddeec5e4d0b65ef1`, `aae2282153c47c844998704fbc7cdd27de35a1a0c9dab85b799767100a4fb0ba`, `978503e7e23346050abc9ba904efec1bf859870c33b75448a559995d380d6990`, `88ba94fd8e3173a0bb66bf8354ff4bc9245f6ea42a02aa87433628f267244cb6`, `5c448cfef2dd87daef7f35d0a6dd77f4f4501b1713e09a59094d4153c0705bd8`, `9a7356dc312028afb0c349a25101ecd2aabce76722116af98d437504c0c6a2f6`, `1121ea464eeb2914239f067309ed7f15bbb18b45c4dd20909e8347f460ca862c`.
- The first exploratory offline matrix used one invalid, stale instrument name and was stopped when rejected. The actual `instruments list` was then used to run the full corrected matrix; its 105 observations match the baseline dimensions.

## Architecture and decisions

Parameter event storage is a bounded preallocated pending queue; consumed entries are compacted in place. Panic clears pending events and histories while retaining applied instrument parameters. Full reset restores defaults. Activation reuses prepared engines without restoring voices or effect tails, coalesces a single pending request during transitions, and applies one master stage after pre-master crossfade. Application-requested master gain remains the single authoritative coalesced target.

Live event schedules are converted to CPAL's negotiated sample rate. Supported prepared rates are 8–384 kHz; time-based smoothing and fades derive their sample-rate values during preparation while preserving 48 kHz reference behavior. Callback telemetry reports optional percentiles and explicit histogram overflow. Callback error paths count and recover without terminal output.

The M2.8 report's FDN delay span was corrected against `src/dsp/reverb.rs`: 29.7–79.9 ms at 48 kHz and room size 1, scaled by room size. No new DSP behavior, M2.9 work or general source-tree refactoring was introduced.

## Acceptance and outstanding work

Automated validation, offline compatibility and maintainer acceptance of M2.8 remain complete. This M2.8.1 correction still needs focused maintainer listening to the transition/panic behavior. `system_profiler SPAudioDataType` returned an empty Devices list, so no live CoreAudio stream, speaker check or physical stress test ran. Formal physical acceptance remains outstanding. Do not interpret paced response metrics as hardware latency evidence.

See [the findings register](../reviews/m2.8.1-findings.md) for individual status and evidence, and [runtime contracts](../architecture/runtime-contracts.md) for the updated execution semantics.
