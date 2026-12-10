# 0001: Backend features go into raclettui, used through a path dependency

- Status: accepted
- Date: 2026-12-09

## Context

The foundations needed backend features raclettui 0.5.5 lacked:

- choosing the output of a surface
- session-lock surfaces, after the CPU backend that `lock.rs` used was
  removed
- offscreen rendering
- a "pointer left" signal
- the cell size without a GPU
- knowing when a surface is hidden

Both crates are ours.

## Decision

These features are implemented in raclettui on the branch
`rashell-foundations` (`../raclettui`), without breaking its API. rashell
depends on it with `raclettui = { path = "../raclettui" }` until a release
contains them. The branch was merged into raclettui's `main` in December
2026; the path dependency stays until that is released.

## Alternatives considered

- **Workarounds in rashell**, such as keeping a private wl_shm lock
  renderer. These duplicate the renderer and don't help other raclettui
  users.
- **A git dependency.** This keeps `nix build` working, but needs a pushed
  branch.

## Consequences

- `nix build` and `cargo install` from a lone checkout fail until rashell
  depends on a raclettui release again.
- Before release, switch `Cargo.toml` back to a version and drop the README
  note.
