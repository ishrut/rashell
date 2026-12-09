# 0003: Compositor backend trait, niri only for now

- Status: accepted
- Date: 2026-12-09

## Context

The bar used niri's IPC structures directly. The other shells support many
compositors, but only niri is available for testing.

## Decision

- `compositor::Backend` provides follow, focus, cycle, spawn,
  power-off-monitors and quit, over a compositor-independent `State`.
- `niri` is the only backend.
- On any other compositor, `Generic` hides the workspace and window modules,
  refuses compositor actions, spawns directly, and logs out with
  `loginctl`.

## Consequences

- Hyprland, Sway and ext-workspace backends can be added as single files,
  once they can be tested.
- Workspaces and windows are filtered per output, which the per-output bars
  need.
