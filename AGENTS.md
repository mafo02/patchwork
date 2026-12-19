# Agent guidelines

## Project intent

Patchwork is a creative musical engine and educational DSP project.

Development velocity, musical expressiveness, explainable DSP and predictable real-time execution are important quality attributes.

Build the musical engine. Reuse established infrastructure.

## Working method

- Read README.md, docs/architecture.md and the active milestone before editing.
- Implement only the active milestone.
- Prefer the simplest implementation satisfying the requirements.
- Avoid speculative abstractions, unnecessary refactoring and future features.
- Resolve ordinary implementation decisions independently.
- Escalate genuine blockers, conflicting requirements and material architectural decisions.
- Keep milestone reports concise and evidence-based.

## Core-first development

The musical engine must be independent of:

- Terminal rendering.
- User input mechanisms.
- Physical audio devices.
- Filesystem access.
- Application-specific presentation state.

Musical capabilities must be accessible through a programmatic library interface.

Use the CLI as a thin adapter for experimentation and validation.

M2.3 permits Ratatui and Crossterm for the limited instrument audition application only. Do not expand that application into the full terminal workspace before M4, and do not add custom terminal infrastructure.

Do not implement an interactive shell, scripting language or plugin framework unless explicitly specified.

## Rust engineering

- Use stable Rust and Cargo.
- Pin a compatible toolchain using rust-toolchain.toml.
- Commit Cargo.lock.
- Prefer readable, idiomatic Rust.
- Prefer concrete structs, enums and straightforward functions.
- Introduce traits when they express meaningful boundaries.
- Avoid unnecessary lifetimes, macros and complex generic abstractions.
- Prefer safe Rust.
- Document and justify unavoidable unsafe code.
- Use Result for recoverable failures.
- Avoid unwrap and expect in runtime paths where failure is reasonably possible.
- Keep modules focused and independently testable.

Start with a single Cargo package containing a library and executable.

Do not introduce a multi-crate workspace without a concrete need.

Use established dependencies for non-musical infrastructure.

## DSP engineering

- Implement synthesis, modulation, voice management and sequencing in native Rust.
- Explain nontrivial DSP mathematics in docs/dsp.
- Keep DSP independent of audio devices and presentation.
- Preserve deterministic offline rendering.
- Validate parameters before publishing them.
- Keep output finite and bounded.
- Measure performance before optimizing.
- Document numerical approximations and their limitations.

## Real-time audio

The audio thread owns mutable rendering state.

Audio callbacks must not:

- Allocate or deallocate heap memory.
- Acquire blocking locks.
- Perform filesystem or terminal I/O.
- Log or format messages.
- Wait for another thread.
- Perform unbounded work.

Real-time safety applies to every callback-reachable path, including failure handling, panic, reset, parameter updates, statistics and instrument transitions. Add regression evidence for callback-reachable allocation and deallocation where runtime code changes.

Polyphonic voice state and the optional instrument-level stereo graph have independent lifecycles. The effects graph processes one frame after voice summation, including silent frames, and owns its modulation state. Instrument output stays pre-master; apply smoothed master gain and the final output ceiling once after any audition crossfade. Ordinary note release preserves instrument processing; hard panic may clear effects state after its bounded fade.

Prepare buffers, queues and rendering state outside the callback.

Use bounded nonblocking communication.

Document ownership, queue capacity and overflow policies.

Keep analysis, persistence and device management outside the rendering engine.

Never claim real-time guarantees from offline benchmarks alone.

## Musical demonstrations

Each milestone introducing musical functionality must provide at least one reproducible audible demonstration.

Demonstrations should:

- Exercise the implemented musical capabilities.
- Be deterministic where applicable.
- Be playable through the CLI.
- Be renderable offline.
- Have documented commands.
- Use original musical material.

Technical stress workloads and musical demonstrations serve different purposes.

Do not treat successful stress testing as evidence of musical quality.

Do not commit generated audio files unless explicitly requested.

## Validation

Run relevant checks before committing:

    cargo fmt --all -- --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    cargo build --release

Add deterministic tests for new DSP behaviour.

Use release builds for performance measurements and physical audio acceptance.

Report actual results and outstanding criteria.

Do not invent measurements or claim tests that were not performed.

## Git workflow

During the early prototype phase, develop directly on the local main branch.

- Work incrementally.
- Preserve existing uncommitted user changes.
- Run relevant tests before committing coherent changes.
- Do not create branches or worktrees unless explicitly requested.
- Do not push unless explicitly requested.
- Avoid destructive Git operations and rewriting shared history.
- Do not modify or remove historical milestone tags.

Prefer a simple workflow over procedural overhead.

## Project state maintenance

Maintain `docs/project-state.md` as the concise, current
summary of Patchwork's development state.

As part of completing each milestone:

- Update the current milestone and implementation status.
- Summarize newly established musical and architectural capabilities.
- Record validation results and outstanding acceptance criteria.
- Record known limitations and unresolved architectural decisions.
- Identify the next planned milestone.
- Update the snapshot date.

Distinguish implemented functionality from planned functionality,
and implementation completion from physical audio acceptance.

Reference detailed specifications and engineering reports rather
than duplicating their contents.

Include the project state update in the milestone commit.

## Execution environment

Use local macOS ARM64 execution for audio development and physical-device acceptance.

Verify the execution environment and Rust toolchain before implementation.

Remote environments may be used for compilation, deterministic offline tests and CI.

Remote execution must not substitute for physical audio validation.

Report unavailable hardware measurements explicitly.
