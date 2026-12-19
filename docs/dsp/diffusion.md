# All-pass diffusion

`dsp::diffusion::AllPassDiffuser` is a reusable delay-based all-pass stage backed by M2.7's `FractionalDelayLine`. For delay `D`, coefficient `g` and input `x[n]`, it computes:

```text
d[n] = x[n-D] + g*y[n-D]
y[n] = d[n] - g*x[n]
```

The line stores `x[n] + g*y[n]` after reading. The transfer magnitude is unity for finite frequency when `|g| < 1`; the coefficient affects phase and spreads impulse energy across time. The implementation rejects a zero delay and nonfinite or unit-magnitude coefficients. History reset invalidates the delay line in constant work.

The Reverb node cascades two stages independently in each channel. Nominal left/right delays are 4.7/5.3 ms and 9.1/11.7 ms, scaled by room size and rounded to the nearest sample during preparation. The user diffusion amount `d ∈ [0,1]` maps to `g = 0.75d`. At `d=0`, the graph omits those four lines and bypasses diffusion exactly. The asymmetric delay lengths and independent state decorrelate channels before FDN injection.

Tests verify the first impulse samples, reset reproducibility, finite long execution, invalid coefficients and 997 Hz magnitude within 0.2% of unity. This is a lightweight temporal diffuser rather than a room model.
