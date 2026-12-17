# Architecture

Status: M1 implementation. The keyboard lab, fixed voice engine, sample-time gates, observations and presets are present; sequencing and graph execution remain future work.

## Boundaries

A single native Zig application is the starting point. The terminal UI edits a mutable composition model. A transport/sequencer produces timestamped musical events. A graph compiler eventually validates and prepares executable patches. The rendering engine owns DSP state and produces blocks of samples independently of the UI and device. A thin miniaudio adapter delivers samples to the platform audio device. Offline rendering uses the same engine.

## Musical model

Songs arrange patterns; patterns contain tracks and timestamped notes, gates and parameter changes. Instruments define musical behaviour independently of tracks. Voice policy supports mono, legato and polyphony, with explicit retrigger and overlap semantics. A track can select instruments; shared definitions do not imply shared mutable voice state.

A future module graph has typed audio, control and event ports. Modules expose parameters; connections route signals. Compound modules encapsulate graphs behind explicit ports and macros and may nest without recursive execution cycles. Execution scopes distinguish per-voice, per-instrument and song-level state. Internal sequencers can have independent cycle lengths and explicit clock/reset policies. Cross-track routing may carry audio sends, modulation and musical events. Processing order is derived from dependencies, not display order; feedback requires explicit delay semantics. Define event ordering and voice addressing before implementing these features.

## Real-time model

Preallocate render buffers and state. No allocation, blocking locks, I/O or logging in callbacks. Publish validated parameter changes via bounded nonblocking communication. The audio thread owns mutable DSP state. Future graph replacement must transfer ownership safely and reclaim retired graphs outside the callback. Events use sample offsets within blocks. Reject invalid parameters and graph connections. Keep output finite and bounded.

## Technology

Zig 0.17.1 and miniaudio 0.11.26 (commit `877ea4a7c2601c7b0f2a44e83dfac42e6470fea6`) are pinned and checked by the Makefile. Zig owns synthesis, voice state, FFT and preset validation/serialization; miniaudio owns device integration. The M1 UI uses a small POSIX termios/poll layer. libvaxis was checked against the pinned Zig release and is compatible, but was not added: M1 needs only raw key input, screen control and ANSI drawing, so a dependency would add infrastructure without replacing meaningful application work. See the [upstream compatibility notes](https://github.com/rockorager/libvaxis). Primary development platform is macOS ARM64.

## Roadmap (provisional)

M0 audio feasibility; M1 synthesis laboratory; M2 modular graph and persistence; M3 compound instruments; M4 tracker; M5 arrangement and mixer; M6 internal sequencers and generative composition; M7 cross-track interactions. Later milestones require separate specifications.
