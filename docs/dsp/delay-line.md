# Fractional delay line

`dsp::delay::FractionalDelayLine` owns a contiguous `Vec<f32>` allocated during effect-graph instantiation. Capacity is `ceil(max_delay_seconds × sample_rate) + 2` frames, after checked dimension arithmetic. The two-frame margin permits wrap-safe interpolation at the configured maximum. It is not resized while rendering.

The next write position denotes the newest not-yet-written frame. A read at `D = k + μ` frames (with `k=floor(D)`, `0≤μ<1`) selects the newest stored sample `k` frames back (`x[n-k]`) and its predecessor (`x[n-k-1]`), then computes:

```text
y[n] = (1 - μ) x[n-k] + μ x[n-k-1]
```

Delay values below one frame, non-finite reads and out-of-capacity reads return zero. Integer delays select an exact sample. The graph reads before writing the current input, so a one-frame delay returns an impulse on the following sample. Missing prehistory is treated as silence.

`write` sanitizes non-finite data. `reset` sets the write pointer and valid-history count to zero; it does not clear the sample array. Since reads are bounded by valid history, stale samples cannot be heard after reset. Reset is O(1), with no allocation or deallocation.

Each runtime module owns its own lines. Stereo Delay uses two lines, and Chorus uses two lines; no storage scales with voice count. Compilation estimates aggregate sample storage with the exact maximum time and sample rate and rejects a graph above 16 MiB. Runtime estimates include allocated line capacity. Linear interpolation is inexpensive and continuous in delay time, but has a frequency-dependent high-frequency loss and is not suitable for preserving bright feedback indefinitely. Higher-order interpolation is out of M2.7 scope.

The primitive is independently tested for integer/fractional reads, wraparound, invalid bounds and logical reset. The graph adds impulse, deterministic reset, finite-feedback and independent-instance coverage.
