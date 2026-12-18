# Low-frequency oscillator

`ModuleKind::Lfo` emits one deterministic control value for each engine sample. Its phase is stored in the voice's module state and advances by

```text
phase[n + 1] = (phase[n] + frequency_hz / sample_rate_hz) mod 1
```

The current sample is emitted before phase advances. This keeps phase independent of audio block sizes and avoids wall-clock timing. The supported shapes are sine, triangle, saw and square. Bipolar output spans −1 through +1; unipolar output is the affine mapping `(bipolar + 1) / 2`, spanning 0 through 1. The output port's `Bipolar` or `Normalized` type follows that selection.

An optional Hertz input allows another graph signal to move the LFO rate. The runtime bounds the connected rate to 0.01–100 Hz. Static graph definitions are validated against the same range. A changing rate changes only the phase increment, not the current phase, so it does not introduce a phase jump.

## Phase policy

| Policy | On note-on | Initialization and independence |
|---|---|---|
| `Retrigger` | Phase returns to zero | Every voice has its own phase |
| `PerVoiceContinuous` | Phase is preserved | Starts at zero for a prepared/reset voice; it is not a shared free-running LFO |
| `Randomized` | Phase is preserved | Starts at a deterministic phase derived from seed, module ID and voice ID |

Voices are prepared independently before rendering. Voice stealing/reset initializes that voice again, so the same seed and voice ID reproduce the same starting phase. Note-on retrigger policy applies when an already-held voice receives a new note event; normal voice allocation resets the whole module state first.

The current implementation evaluates sine with the standard library per sample. It uses no wavetable approximation. The LFO tests cover all waveform bounds, bipolar/unipolar mapping, frequency accumulation, phase wrap, rate changes, deterministic randomized phases, and sample-clock repeatability. Graph tests cover independent voice state, reset, retrigger policy and block partition independence.

The module is a control signal source, not a UI timer or transport. Tempo synchronization and shared instrument-level modulation are outside M2.5.
