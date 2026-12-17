# Architecture

Status: initial direction, not a commitment to implement all components now.

## Boundaries

A single native Zig application is the starting point. The terminal UI edits a mutable composition model. A transport/sequencer produces timestamped musical events. A graph compiler eventually validates and prepares executable patches. The rendering engine owns DSP state and produces blocks of samples independently of the UI and device. A thin miniaudio adapter delivers samples to the platform audio device. Offline rendering uses the same engine.

## Musical model

Songs arrange patterns; patterns contain tracks and timestamped notes, gates and parameter changes. Instruments define musical behaviour independently of tracks. Voice policy supports mono, legato and polyphony, with explicit retrigger and overlap semantics. A track can select instruments; shared definitions do not imply shared mutable voice state.

A future module graph has typed audio, control and event ports. Modules expose parameters; connections route signals. Compound modules encapsulate graphs behind explicit ports and macros and may nest without recursive execution cycles. Execution scopes distinguish per-voice, per-instrument and song-level state. Internal sequencers can have independent cycle lengths and explicit clock/reset policies. Cross-track routing may carry audio sends, modulation and musical events. Processing order is derived from dependencies, not display order; feedback requires explicit delay semantics. Define event ordering and voice addressing before implementing these features.

## Real-time model

Preallocate render buffers and state. No allocation, blocking locks, I/O or logging in callbacks. Publish validated parameter changes via bounded nonblocking communication. The audio thread owns mutable DSP state. Future graph replacement must transfer ownership safely and reclaim retired graphs outside the callback. Events use sample offsets within blocks. Reject invalid parameters and graph connections. Keep output finite and bounded.

## Technology

M0 pins Zig 0.17.1 and miniaudio 0.11.26 (commit `877ea4a7c2601c7b0f2a44e83dfac42e6470fea6`). The M0 keyboard lab uses a small POSIX terminal loop; a full terminal library is not needed for this milestone. Primary development platform macOS arm64; portability is desirable but not an M0 acceptance gate. Prefer standard library persistence, initially human-readable JSON when needed.

## Roadmap (provisional)

M0 audio feasibility and basic interactive synthesis; M1 synthesis laboratory; M2 modular graph and persistence; M3 polyphony and compound instruments; M4 tracker; M5 arrangement and mixer; M6 internal sequencers and generative composition; M7 cross-track interactions. Later milestones require separate specifications.
