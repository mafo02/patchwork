# patchwork

**Compose notes. Compose sounds. Compose behaviours.**

Patchwork is a terminal-native music tracker and modular synthesis engine written in Zig. It is equally an exercise in DSP and a creative instrument, inspired by the immediacy of programming the C64 SID and the familiar vertical workflow of ProTracker and OctaMed, without attempting to emulate either.

## Vision

The tracker is the primary composition interface. Instruments may be simple oscillators or reusable musical systems containing synthesis, effects, sequencers and other instruments. Explicit notes, generative behaviours and interactions between tracks can coexist. Complexity is available, never mandatory.

The intended workflow is keyboard-first, local-first and restrained. Compose in patterns, perform through macros, and construct instruments in a patch editor. Eventually capture generated events into editable patterns.

## Engineering

Own the musical engine and DSP in Zig. Borrow audio device and terminal infrastructure. Prefer explainable mathematics, bounded execution, explicit memory management and small independently playable milestones. No external synthesis runtime, cloud services, plugin hosting or legacy format compatibility initially.

## Status

M0 implementation: the Zig DSP, offline tools and explicit CoreAudio path are implemented on `milestone/m0`. This environment has no CoreAudio backend or audio devices exposed, so the required physical-device stress run remains unverified. See the [M0 validation record](docs/dsp/README.md).

Build prerequisites and commands are documented below. Zig 0.17.1 and miniaudio 0.11.26 are pinned for this milestone.

```sh
make build
make test
make offline
make bench
make run
```

The live lab starts at a conservative gain target of 0.045 (maximum 0.15). Start with low system volume. Use `make stress` for a 10-minute 32-voice live session and edit parameters while it runs.

- [Architecture](docs/architecture.md)
- [Agent guidelines](AGENTS.md)
- [M0 specification](docs/milestones/M0.md)
- [DSP notebook](docs/dsp/README.md)

License: to be decided by the maintainer. Public visibility does not itself grant reuse rights.
