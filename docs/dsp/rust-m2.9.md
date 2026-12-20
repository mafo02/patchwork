# M2.9 filters, saturation and measurements

## Modules

`TransistorLadder` uses four trapezoidal one-pole stages. Normalized resonance `r` maps to loop gain `r × (1.4 + 2.45r)`; feedback is softly clipped before it enters the first stage. `DiodeLadder` is a distinct three-stage structure: a diode-pair nonlinearity participates in the outer return path and in two inter-stage current-coupling terms. Both clamp internal stage state to ±8, clamp cutoff to 20 Hz..min(20 kHz, 0.45 × sample rate), and use the prepared tangent lookup when an engine is prepared. The direct graph-instance path computes the same tangent expression without allocating.

These are topology-inspired musical filters. The transistor path is a TPT stage cascade with nonlinear feedback, not a component-level circuit model; the diode path is a compact three-stage approximation. Neither promises calibrated self-oscillation. They retain the existing TPT state-variable filter.

`Saturator` offers `Soft` (tanh), `Polynomial` (bounded odd cubic) and `Asymmetric` (different positive/negative rational curves). Drive, output gain and wet transition with a 5 ms one-pole ramp. Zero wet returns the dry input exactly. Asymmetric mode has independent 10 Hz DC blockers for each voice or stereo channel. No resonance or drive compensation is applied automatically.

## Integration

Both ladders use the existing typed cutoff and resonance control ports, so connected envelope and modulation graphs update at sample rate. Static ladder targets are smoothed over 5 ms. Mono saturation is reusable in a voice graph; stereo saturation is reusable after polyphonic summing in the instrument effects graph. Their state is voice-local or instrument-local respectively and is reset with that owner. The three references are `acid-wire-ii`, `copper-ladder`, and `velvet-circuit-driven`.

Demonstrations: `filter-tour` compares the SVF, transistor and diode paths in three sequential sections; `resonance-sweep` steps normalized ladder resonance; `acid-sequence` automates ladder cutoff/resonance; `saturation-tour` changes voice drive/wet; and `ladder-pad` demonstrates the Copper Ladder graph.

## Characterization and limits

The deterministic ladder unit tests check passband retention, stop-band suppression, resonant peak growth and 500,000 extreme-input samples at 48 kHz. Saturation tests check transfer symmetry/asymmetry, bounded output, exact dry at wet zero, steady-state DC rejection and reset. Reference tests compile and render the full catalogue. The callback allocator test exercises active ladder/saturation voices while scheduling updates and observed zero allocations and frees.

This slice does not yet include the M2.9 specification's complete instrument-level named-control metadata and audition widgets, a machine-readable filter/harmonic/alias/intermodulation characterization report, or the full six-workload before/after 128/256-frame response matrix. The CLI demos automate parameters through the existing scheduled graph-parameter API; they do not satisfy the named interactive controls acceptance criterion. These are implementation gaps, not accepted criteria. Formal physical audio acceptance remains pending because this host has no reported output device.

## Release-mode offline cost

On the local Apple Silicon host, three-run 10-second offline `bench` timings (median, 48 kHz, 256-frame render blocks) were:

| Instrument | 1 voice | 4 voices | 16 voices | 32 voices |
|---|---:|---:|---:|---:|
| Acid Wire II | 0.0853 s | 0.2714 s | 1.0401 s | 2.0467 s |
| Copper Ladder | 0.0825 s | 0.2373 s | 0.8436 s | 1.6728 s |
| Velvet Circuit Driven | 0.1009 s | 0.2531 s | 0.8681 s | 1.7085 s |

For unchanged references, baseline-to-after median changes were within +5.5% for the matched voice counts shown in `/private/tmp/m2.9-after-offline.txt` versus the captured M2.8.1 baseline `/private/tmp/m2.9-baseline-offline.txt`; the largest observed change was Glass Tide at 32 voices (+5.5%). Baseline instrument state sizes differ from the post-change compiler layout, so the timings are directional host measurements. They are offline throughput measurements, not callback deadline evidence.

Eight representative existing renders (arpeggio, modulation-tour, chorus-pad, delay-tour, room-tour, cathedral-pad, stereo-width and parallel-effects) matched their captured M2.8.1 SHA-256 values byte-for-byte. The arpeggio digest is `9ae63c9fd4e1a5a522a565a0b690f7c2bf8d3b27075e3b43ddeec5e4d0b65ef1`.
