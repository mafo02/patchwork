# Patchwork — design principles

**Compose notes. Compose sounds. Compose behaviours.**

This is a consolidation of the project's established direction and design discussions, prepared 2026-12-19. It describes intent, not the current implementation or a commitment to particular future features. The repository architecture and active milestone govern implementation.

## Product and musical direction

### Tracker first

Patchwork is a tracker-first musical engine, not a conventional synthesizer with a tracker added as an afterthought. Draw inspiration from classic tracker workflows, SID programming and modular synthesis while developing an original instrument. Vertical, keyboard-oriented composition should make musical ideas quick to express.

### Composition over complexity

An instrument is a reusable musical system rather than just an oscillator or patch. A simple instrument may have a small voice graph; a richer one may eventually combine named instruments, effects and musical behaviours.

Prefer clearly scoped instruments with precise effects graphs. At the top level, compose named instruments as independent layers. Repeated references to one definition must not imply shared mutable state. A composite can treat complete child stereo outputs as units without understanding their internal DSP.

### Progressive complexity

Simple sounds and explicit notes should be straightforward. Advanced modulation, parallel processing, internal sequencing and generative interactions should be available when needed, without being prerequisites for ordinary composition.

### A complete sound pipeline before editing

Develop and validate synthesis, modulation, stereo processing, time-domain effects, spatial processing and dynamics/tonal processing before introducing named composition and declarative definitions. Deliver user-facing patch editing through the later workspace rather than building a premature editor around incomplete engine capabilities.

### Musical validation

Every milestone that adds musical capability should deliver at least one reproducible, original, audible demonstration. Listening, offline signal measurements and technical stress tests answer different questions; none should be substituted for the others.

### Native immediacy and a restrained workspace

The intended interface is a modern, keyboard-driven terminal workspace that values the immediacy of classic trackers. Prefer minimal visual noise, readable information and fast navigation. This is a design direction, not a finalized UI specification; M4 will establish the workspace in detail.

## Engineering principles

### Core first, interface second

The engine must expose musical capabilities through a programmatic library API without depending on the terminal, audio device, filesystem or presentation state. The CLI, offline renderer, audition interface and future tracker share musical execution rather than duplicating it.

### Own the musical behaviour; borrow infrastructure

Implement synthesis, modulation, voice management, effects and sequencing in native Rust, with explainable DSP mathematics. Use established dependencies for audio device integration, terminal rendering, WAV export, serialization, queues and spectral analysis where appropriate.

### Separate definitions from execution

Validate and compile immutable musical definitions outside the real-time domain. Each playback instance owns independent mutable state. Preserve the separation between per-voice synthesis, instrument-level processing and engine-wide master output. Normal releases must allow effect tails; explicitly defined reset and panic operations clear state safely.

### Deterministic execution

Express musical timing in sample time. Identical initial state and event streams should render reproducibly on the same supported build and platform, independent of block partitioning. Cross-platform floating-point bit identity is not required.

### Predictable real-time operation

Prepare resources outside the rendering callback. Avoid allocation, deallocation, blocking, I/O and unbounded work on the audio thread. Validate parameters, keep final output finite and bounded, and measure throughput, memory cost and callback timing. Never infer physical-device reliability solely from offline benchmarks or simulations.

### Development velocity through small, coherent milestones

Prefer straightforward, idiomatic implementations to speculative abstractions. Introduce architecture only in response to concrete musical or engineering needs. Preserve existing behaviour, measure changes before optimizing and record trade-offs in the engineering notes.

## Boundaries for future discussion

- Named instrument composition is agreed direction, not yet implemented as of M2.6.
- Internal sequencers and cross-track generative behaviours are longer-term ambitions, not current requirements.
- Detailed effect algorithms, UI layouts, authoring formats, polyphony policy extensions and parallel execution require separate design decisions.
- Use original musical material in demonstrations; musical inspiration is not a requirement to duplicate existing recordings or proprietary assets.
