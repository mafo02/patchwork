# Eight-line FDN reverb

The typed stereo graph's `Reverb` node owns its complete state. It combines independent stereo pre-delay, six early-reflection taps per channel, two input all-pass stages per channel, an eight-line feedback delay network (FDN), frequency-dependent damping and linear early/late and wet/dry mixing. All coefficients and line lengths are fixed during graph preparation; rendering has fixed-size arrays, no allocation and no transcendental functions.

## FDN

At 48 kHz and room size 1, line durations are 29.7, 37.1, 41.1, 43.7, 53.1, 59.3, 67.7 and 79.9 ms. Each is rounded to an integer sample count. For its actual prepared length `D_i`, sample rate `Fs` and requested RT60 `T`, the feedback coefficient is:

```text
g_i = 10^(-3 D_i / (Fs T))
```

This gives a nominal 60 dB amplitude decay over `T` for each delay path before damping and multi-line interference. Values are calculated once and remain strictly below one.

Each frame reads all eight lines before writing any. The delayed vector `d` is passed through eight independent damping one-poles, multiplied by the per-line `g_i`, and transformed by `H8/sqrt(8)`. `H8` is applied in place as three fixed butterfly passes of widths 1, 2 and 4, then normalized once. The transform is orthogonal: it preserves vector energy before the per-line decay and damping. Left input enters all lines with sign `+`; right input uses alternating signs; both vectors have norm one. The output projections are `[+,+,-,-,+,+,-,-]/sqrt(8)` and `[+,+,+,+,-,-,-,-]/sqrt(8)`. These distinct vectors preserve stereo excitation, including anti-phase input.

The damping one-pole is:

```text
a = exp(-2 pi cutoff / Fs)
state = (1-a) * delayed + a * state
```

`a` is prepared once. Each feedback line owns one scalar state. Disabling damping bypasses the state in the feedback path for RT60 characterization. Damping cutoff is 500–18,000 Hz and must remain below Nyquist.

## Diffusion, pre-delay and early reflections

Two serial all-pass stages on each channel use the M2.7 fractional-delay primitive; see [diffusion](diffusion.md). Diffusion depth zero allocates no diffuser histories and bypasses them exactly.

Pre-delay is independent per channel, 0–150 ms. Zero bypasses both lines exactly. At positive values, the wet network receives input delayed by the prepared integer number of frames. The dry path is unaffected.

Six early taps use one prepared line per input channel, with nominal delays 7.3, 12.1, 17.9, 23.7, 31.3 and 39.1 ms and gains 0.30, 0.23, 0.17, 0.12, 0.08 and 0.05. Delays scale with room size. Left output takes left input on even taps and right input on odd taps; right output uses the reciprocal assignment. The total tap gain is 0.95. `early_late_balance=0` selects reflections and 1 selects the FDN; intermediate values are a linear mix without hidden normalization.

Finally, the complete reverberant signal is mixed with the original stereo input using `(1-wet)*input + wet*reverb`. The FDN and taps continue advancing at wet zero so later static configurations are not needed to preserve tail state. Master gain and output protection remain downstream.

## State and limits

Each instance owns eight FDN lines and filter states, four optional diffuser lines, two early-reflection lines, and two optional pre-delay lines. The graph compiler sums the exact sample capacities, including interpolation margins, for Delay, Chorus and every Reverb module under one 16 MiB per-stereo-graph limit. Runtime memory accounting reports those samples plus inline module state. Reset invalidates each history and zeros filter/intermediate state without clearing or freeing buffers; its cost is proportional to the fixed line count. There is no tail suspension and no reset when voices become idle.

Invalid/nonfinite input is replaced by zero. The delay primitive rejects nonfinite writes; nonfinite damping state or FDN feedback writes are also replaced with zero before they circulate. No global floating-point mode or subnormal threshold is changed. Release characterization showed no falling throughput in the tested 0.5–12 s RT60 sweeps; subnormal cleanup was therefore not introduced speculatively.

Parameters and final reference settings, measured decay, spatial statistics, memory and performance are recorded in [M2.8 engineering results](rust-m2.8.md). Offline diagnostics do not establish physical callback guarantees.
