# patchwork

**Compose notes. Compose sounds. Compose behaviours.**

Patchwork is a terminal-native music tracker and modular synthesis engine written in Zig. It is equally an exercise in DSP and a creative instrument, inspired by the immediacy of programming the C64 SID and the familiar vertical workflow of ProTracker and OctaMed, without attempting to emulate either.

## Vision

The tracker is the primary composition interface. Instruments may be simple oscillators or reusable musical systems containing synthesis, effects, sequencers and other instruments. Explicit notes, generative behaviours and interactions between tracks can coexist. Complexity is available, never mandatory.

The intended workflow is keyboard-first, local-first and restrained. Compose in patterns, perform through macros, and construct instruments in a patch editor. Eventually capture generated events into editable patterns.

## Engineering

Own the musical engine and DSP in Zig. Borrow audio device and terminal infrastructure. Prefer explainable mathematics, bounded execution, explicit memory management and small independently playable milestones. No external synthesis runtime, cloud services, plugin hosting or legacy format compatibility initially.

## Status

M1 implements a 32-voice keyboard synthesizer, a live DSP observation lab, and versioned JSON presets. Physical CoreAudio acceptance remains pending because this Mac environment exposes no audio device. See the [M1 DSP and validation record](docs/dsp/README.md).

Build prerequisites and commands are documented below. Zig 0.17.1 and miniaudio 0.11.26 are pinned for this milestone.

```sh
make build
make test
make offline
make bench
make run
```

Launch `make run` for the live lab. Start with low system volume. Use `make stress` for the ten-minute deterministic 32-voice workload when a physical CoreAudio device is available. `make spectral` prints the reproducible naive/PolyBLEP comparison.

- [Architecture](docs/architecture.md)
- [Agent guidelines](AGENTS.md)
- [M1 specification](docs/milestones/M1.md)
- [DSP notebook](docs/dsp/README.md)

License: to be decided by the maintainer. Public visibility does not itself grant reuse rights.
