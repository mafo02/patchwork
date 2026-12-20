# Instrument audition

Start the live keyboard audition with:

```sh
cargo run --release -- audition
```

Use `--instrument acid-wire-ii`, `--preset soft-sine`, `--octave 1` or `--volume 0.7` to choose an instrument, compatible preset, starting octave or master level. Arrow-key selection includes Acid Wire II, Copper Ladder and Velvet Circuit Driven alongside earlier references. Their voice and instrument effects state remains independent per instance. The interactive named-control panel specified for M2.9 is not implemented in this slice; the CLI demonstrations below use scheduled parameter changes.

## Play notes

Both rows cover a complete octave, including the C at the end:

- Lower: `Z S X D C V G B H N J M ,`
- Upper: `Q 2 W 3 E R 5 T 6 Y 7 U I`

The lower row starts at C in the selected octave; the upper row starts at the same C one octave higher. The two rows therefore share that C. Letter case does not change note mapping. The default mode is Timed, which releases notes after the current gate duration.

## Controls

| Key | Action |
|---|---|
| Up / Down | Previous / next instrument |
| Left / Right | Lower / raise octave |
| Tab | Cycle available performance modes |
| Space | Toggle Timed and Latch |
| Esc | Panic: fade, release and clear voices/effect state |
| Ctrl-Q | Quit |
| F1 | Toggle control help |
| F5 / F6 | Shorter / longer gate |
| F7 / F8 | Lower / raise master volume |
| PageDown / PageUp | Alternate octave controls |
| Home / End | Alternate gate controls |

Performance modes are Timed, Latch and Hold. Latch toggles a note when its key is pressed again. Hold sends note-off when the physical key is released. Hold appears in the Tab cycle only after the terminal has actually sent a key-release event; many terminal configurations do not provide this. Terminal-marked autorepeat retriggers notes in Timed mode and is ignored in Latch and Hold. Terminals that report repeats only as ordinary presses cannot distinguish an autorepeat from a new press, which can limit repeated playing without key-up reporting.

The on-screen meter shows output peak and RMS, requested/active instrument, mode and voice counts, master volume, queue drops and callback frame sizes. Input-to-callback percentiles are shown over the latest 1,024 applied commands. They begin after the terminal delivers a key event and end at the next audio callback boundary; they do not include physical keyboard or speaker latency. Diagnostics distinguish empty measurements from histogram overflow; callbacks longer than 100 ms are counted as overflow and are not reported as a truncated percentile.

## Audio buffers and diagnostics

By default CPAL uses its default output buffer configuration. Try a fixed request with:

```sh
cargo run --release -- audition --buffer-frames 128 --diagnostics
```

Allowed sizes are 64, 128, 256 and 512 frames. If the device cannot accept the request, stream creation reports the error. The negotiated device sample rate prepares the instrument and scales live note/gate events. The interface shows the requested buffer and actual callback frame minimum, average and maximum. `--diagnostics` prints callback counts, device/render/input errors, histogram overflow and command latency percentiles after quitting.

Normal note release lets the instrument effects graph continue processing silent input. Switching instruments crossfades over the 128-frame duration referenced at 48 kHz, then clears the old instrument; duration scales with the prepared sample rate. While a fade is active, only the most recent requested destination is retained. Esc performs panic over the 64-frame duration referenced at 48 kHz, fading the combined audible output and then clearing voice and effect histories. Current instrument settings and master volume survive panic; full reset restores prepared defaults. A zero-millisecond triggered gate is rejected.

## Delay and chorus examples

```sh
cargo run --release -- play --demo delay-tour
cargo run --release -- play --demo ping-pong
cargo run --release -- play --demo chorus-pad
cargo run --release -- render --demo echo-tails --output echo-tails.wav
cargo run --release -- render --demo modulated-delay --output modulated-delay.wav
cargo run --release -- bench --instrument glass-tide-echo --voices 0 --populate-delay-history
cargo run --release -- bench-response --instrument glass-tide-echo --workload saturation --buffer-frames 128 --populate-delay-history
```

The CLI also supports `patchwork bench --instrument glass-tide-echo --voices 0 --populate-delay-history` to time an idle engine with a populated echo tail. Effects remain outside the polyphonic voice pool and master volume remains after the effects graph.

## Reverb and spatial examples

```sh
cargo run --release -- play --demo room-tour
cargo run --release -- play --demo cathedral-pad
cargo run --release -- render --demo reverb-tails --output reverb-tails.wav
cargo run --release -- play --demo spatial-echoes
cargo run --release -- play --demo stereo-width
cargo run --release -- reverb-analysis
```

`room-tour` replays the same short phrase in three consecutive sections, each with a separately prepared small, medium or large reverb graph. `stereo-width` replays the same sustained chord through width 0, 1 and 1.75 in consecutive sections with identical chorus settings. `cathedral-pad` changes chords every four seconds under the long room decay. `reverb-tails` gates a note briefly and then renders silence so the graph's independent tail lifecycle is audible. Reverb parameters are prepared statically; audition does not expose effect editing.

## M2.9 filters and saturation

```sh
cargo run --release -- render --demo filter-tour --output filter-tour.wav
cargo run --release -- play --demo resonance-sweep
cargo run --release -- play --demo acid-sequence
cargo run --release -- play --demo saturation-tour
cargo run --release -- play --demo ladder-pad
cargo run --release -- audition --instrument acid-wire-ii --buffer-frames 128 --diagnostics
```

`filter-tour` uses the same saw phrase and compares SVF, transistor-inspired and diode-inspired low-pass sections sequentially. `acid-sequence` automates ladder cutoff/resonance, `saturation-tour` automates voice drive and wet amount, and `ladder-pad` demonstrates Copper Ladder. The current audition supports instrument choice and the established performance controls; named cutoff/resonance/drive controls are still outstanding.

## Stereo examples

```sh
cargo run --release -- play --demo stereo-motion
cargo run --release -- render --demo stereo-motion --output stereo-motion.wav
cargo run --release -- render --demo parallel-effects --output parallel-effects.wav
cargo run --release -- audition --instrument velvet-circuit-stereo --buffer-frames 128 --diagnostics
cargo run --release -- audition --instrument tremor-stereo --buffer-frames 128 --diagnostics
```

The first example exposes slow shared balance movement; the second uses a dry/processed parallel mix. Use headphones or stereo monitors to hear the movement. Master volume and final output protection are applied after an instrument switch crossfade.

The CLI also provides reproducible paced callback workloads:

```sh
cargo run --release -- bench-response --workload rapid-run --buffer-frames 128
cargo run --release -- bench-response --workload repeated-note --buffer-frames 128 --seconds 60 --json-output /tmp/repeated-note.json
```

For listening and rendering, the M2.5 examples are `modulation-tour`, `delayed-vibrato`, `pulse-width-sweep`, `evolving-pad`, `random-steps` and `rhythmic-modulation`. For example:

```sh
cargo run --release -- play --demo evolving-pad
cargo run --release -- render --demo random-steps --output random-steps.wav
```

With no `--instrument` override, each modulation demonstration selects its matching reference instrument. `random-steps` uses fixed per-module seeds and repeats exactly after engine reset. The evolving-pad demo sustains a four-note chord for 16 seconds so the slow phase and filter movement can emerge.

Other workloads are `polyphonic`, `instrument-switch`, `ui-pressure` and `saturation`. Paced workloads run for 60 seconds by default and repeat their fixed event schedule; `--seconds` accepts 60 through 3,600. Saturation is an immediate bounded-queue recovery check. Reports print a human summary and JSON; `--json-output` saves the JSON report. These workloads simulate callback cadence and do not replace physical audio validation. See [the M2.4 measurement notes](../dsp/rust-m2.4.md) for boundaries, baseline results and acceptance steps.

For M2.5 Velvet Circuit II measurements and the physical validation commands still required, see [the modulation results](../dsp/rust-m2.5.md).
