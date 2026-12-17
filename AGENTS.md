# Agent guidelines

- Read README.md, docs/architecture.md and the active milestone before editing.
- Implement only the active milestone. Do not introduce speculative abstractions or future features.
- Use native Zig for DSP; use miniaudio for device integration and consider libvaxis for terminal infrastructure. Pin exact compiler and dependency versions after checking compatibility. Document build prerequisites.
- Prefer concrete structs, simple interfaces, explicit ownership and small modules. Explain nontrivial DSP mathematics and tradeoffs in docs/dsp.
- Audio callbacks must not allocate, lock, perform I/O, log or wait. Prepare buffers and state outside the callback. Use bounded nonblocking communication; document ownership and overflow policy.
- Add deterministic tests for DSP and offline rendering. Measure performance before optimizing. Never claim real-time guarantees from offline benchmarks alone.
- Keep application state separate from render state. Validate parameters before publishing them. Avoid unnecessary dependencies.

## Git workflow

Start from current main with a clean working tree. Create a dedicated branch and worktree for each milestone, e.g. `git worktree add -b milestone/m0 ../patchwork-m0 main`. Work only there. Do not edit another active worktree, force push, or rewrite shared history. Commit coherent changes and report tests, measurements and limitations. Merge only after maintainer review or explicit instruction; resolve conflicts deliberately. Do not automatically delete worktrees containing uncommitted changes.
