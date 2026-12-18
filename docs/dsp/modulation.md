# Typed modulation controls

Modulation is composed from ordinary graph nodes. Each connection keeps its declared unit, and the graph compiler checks every edge and the output dimensions of control multiplication. Supported control units are Hertz, Normalized, Bipolar, Unitless, Semitones, Cents and Quality.

## Modules

| Module | Behavior |
|---|---|
| LFO | Sample-clocked sine, triangle, saw or square source; bipolar or unipolar; optional dynamic Hertz input and explicit per-voice phase policy |
| RandomControl | Per-voice xorshift random control stream derived from a fixed seed and stable module/voice identity |
| SampleHold | Captures its connected control at the first sample, then periodically at `rate_hz / sample_rate` phase wraps |
| ControlMultiply | Multiplies two explicitly typed signals when the declared units make a supported product |
| ControlCurve | Maps normalized input to a linear range, a power curve, or an exponential positive range |
| PitchRatio | Converts cents/semitones into a unitless frequency ratio |

RandomControl's Bipolar output is in [−1, 1); Normalized output is in [0, 1). Random sequences are reproducible after graph-engine reset and differ by voice and module. SampleHold does not generate randomness by itself; connect it to RandomControl for stepped random modulation. Its phase, held value and first-sample state are kept in that graph module's voice-local runtime slot.

## Units and composition

ControlScale performs the existing affine map `y = scale * x + offset` between declared units. A ControlCurve accepts Normalized input, clamps it to [0, 1], then maps it to the declared output range:

```text
linear:       y = min + (max - min) * x
power:        y = min + (max - min) * x^exponent
exponential:  y = min * (max / min)^x
```

Power exponents must be finite and within 0.05–20. Exponential endpoints must be positive, finite and increasing. This explicit curve node maps an LFO/envelope to a musically useful cutoff range without an expression language.

PitchRatio uses:

```text
ratio = 2^(cents / 1200)
ratio = 2^(semitones / 12)
frequency_hz = note_frequency_hz * ratio
```

The graph type checker permits multiplication by Unitless without changing the other operand's unit. Two Normalized inputs produce Normalized output; bipolar modulation multiplied by Normalized envelope depth stays Bipolar; supported Hertz/Cents/Semitones times a normalized or bipolar control preserves the first unit. Other products must be converted explicitly rather than silently coercing units.

## Destinations and smoothing

Frequency control connects to oscillator `frequency` (Hertz), pulse width connects to `pulse_width` (Normalized), and modulation can feed Filter `cutoff` (Hertz), `resonance` (Quality) or Amplifier `gain` (Normalized). Continuous connected signals are consumed at sample rate. The oscillator does not apply its static note-frequency glide to a connected modulation source, and the filter bypasses its smoothing for connected cutoff/resonance controls. Unconnected discrete/static parameters keep their existing smoothing behavior.

Pitch modulation is expressed in cents/semitones then converted to a ratio before multiplying note frequency. Negative depth is preserved; for example ±4 cents becomes a pitch ratio on either side of unity. Filter inputs are clamped by the TPT filter to 20 Hz through `min(20 kHz, 0.45 * sample_rate)` and Q 0.5–10. Pulse width is clamped to 0.05–0.95 and master output remains bounded by the existing limiter.

See [LFO notes](lfo.md), [graph construction and runtime](modular-graph.md) and [M2.5 results](rust-m2.5.md) for phase policies, graph layouts, numerical tests, memory and performance observations.
