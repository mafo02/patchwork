# patchwork

**Compose notes. Compose sounds. Compose behaviours.**

Patchwork is a terminal-native music tracker and modular synthesis engine written in Zig. It is equally an exercise in DSP and a creative instrument, inspired by the immediacy of programming the C64 SID and the familiar vertical workflow of ProTracker and OctaMed, without attempting to emulate either.

## Vision

The tracker is the primary composition interface. Instruments may be simple oscillators or reusable musical systems containing synthesis, effects, sequencers and other instruments. Explicit notes, generative behaviours and interactions between tracks can coexist. Complexity is available, never mandatory.

The intended workflow is keyboard-first, local-first and restrained. Compose in patterns, perform through macros, and construct instruments in a patch editor. Eventually capture generated events into editable patterns.

## Engineering

Own the musical engine and DSP in Zig. Borrow audio device and terminal infrastructure. Prefer explainable mathematics, bounded execution, explicit memory management and small independently playable milestones. No external synthesis runtime, cloud services, plugin hosting or legacy format compatibility initially.

## Status

Design baseline. M0: Make the machine sing.

- [Architecture](docs/architecture.md)
- [Agent guidelines](AGENTS.md)
- [M0 specification](docs/milestones/M0.md)
- [DSP notebook](docs/dsp/README.md)

License: to be decided by the maintainer. Public visibility does not itself grant reuse rights.
