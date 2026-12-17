# Agent guidelines

- Read README.md, docs/architecture.md and the active milestone before editing.
- Implement only the active milestone. Do not introduce speculative abstractions or future features.
- Use native Zig for DSP; use miniaudio for device integration and consider libvaxis for terminal infrastructure. Pin exact compiler and dependency versions after checking compatibility. Document build prerequisites.
- Prefer concrete structs, simple interfaces, explicit ownership and small modules. Explain nontrivial DSP mathematics and tradeoffs in docs/dsp.
- Audio callbacks must not allocate, lock, perform I/O, log or wait. Prepare buffers and state outside the callback. Use bounded nonblocking communication; document ownership and overflow policy.
- Add deterministic tests for DSP and offline rendering. Measure performance before optimizing. Never claim real-time guarantees from offline benchmarks alone.
- Keep application state separate from render state. Validate parameters before publishing them. Avoid unnecessary dependencies.

## Git workflow

During the early prototype phase, develop directly on the local main branch.

- Work incrementally and keep changes focused.
- Preserve existing uncommitted user changes.
- Run relevant tests before committing coherent changes.
- Do not create branches or worktrees unless explicitly requested.
- Do not push to the remote repository unless explicitly requested.
- Avoid destructive Git operations and rewriting shared history.
- Report tests, measurements and outstanding acceptance criteria.

Prefer a simple workflow over procedural overhead. Introduce isolation when justified by actual development needs.

## Execution environment

Use local macOS ARM64 execution for audio development and physical-device acceptance tests. Verify the execution environment and pinned Zig toolchain before implementation. Remote environments may be used for compilation, deterministic offline tests and CI, but must not substitute for physical audio validation. Report unavailable hardware measurements explicitly.
