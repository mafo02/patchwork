# Stereo Chorus module

Chorus is a stereo graph node with one independent fractional delay line per channel and one shared deterministic LFO phase per instrument instance. The left delay is `base + depth·sin(phase)`; the right uses the same oscillator at `phase + phase_offset_cycles`. Phase advances once per sample at `rate/sample_rate` and wraps into `[0,1)`. A quarter-cycle offset gives the stereo channels distinct modulation while keeping the processor simple and reproducible.

The graph validates base time 5–30 ms, depth 0–10 ms, rate 0.05–5 Hz, phase offset 0–1 cycles, wet 0–1, and a minimum modulated delay of one sample. The configured line capacity is 40 ms per side. Input is read from the delayed lines before each channel's current input is written. Output is `(1-wet)·input + wet·delayed`.

This is a variable-delay chorus, not pitch-preserving time stretching. Fractional linear interpolation smooths delay movement but attenuates high frequencies and changes pitch slightly as delay changes. Wet/dry linear mixing can change correlated signal level. Velvet Circuit Chorus starts at 18 ms, 2.5 ms depth, 0.35 Hz, 0.25-cycle offset and 0.35 wet.

Each instrument owns its phase and delay histories; reset returns phase to zero and logically invalidates both lines. The graph keeps processing during silence and remains downstream of the voice sum but upstream of master gain.
