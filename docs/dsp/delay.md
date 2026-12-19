# Stereo Delay module

The Delay module is an ordinary typed stereo graph node with required stereo input port 0 and optional bipolar control port 1. Its parameters are left/right base time (1 sample through 2 seconds), declared maximum time (0.001–2 seconds), feedback (0–0.95), wet amount (0–1), routing (`independent` or `cross_channel`) and modulation depth. A bipolar input changes each base time by `depth × control`; effective time is clamped between one sample and the compiled maximum. With no control connection, modulation is zero. No extra smoothing is applied.

At each sample the module reads both delay lines before writing either one. Independent routing writes `L + g·DL` and `R + g·DR`; cross-channel routing writes `L + g·DR` and `R + g·DL`. The output is linear dry/wet interpolation `(1-w)·input + w·delayed`. Feedback is internal to the module, so arbitrary graph feedback and graph cycles are not introduced.

For `0≤g≤0.95`, a stored echo cannot grow from feedback alone. A finite input can still exceed full scale through repeated input, graph gain or mixing, so the final master protection remains necessary. The approximate repetitions needed for amplitude ratio `a` are `N=log(a)/log(g)` for `0<g<1`. At `g=0` there is no repeat. Tails continue after voice release because the instrument stereo graph receives zero input every frame.

Glass Tide Echo uses 280/420 ms, `g=0.45`, wet 0.30. Signal Drift Echo uses 330 ms cross-channel feedback, `g=0.55`, ±8 ms bipolar modulation and an explicit dry/wet path. Demonstrations: `delay-tour`, `ping-pong`, `echo-tails` and `modulated-delay`.

The master volume is downstream and does not change feedback or line state. Panic/switch reset invalidates both histories without clearing their allocation. Prepared effect graphs are sample-rate-specific and reject a differently configured engine.
