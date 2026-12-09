# 0002: One supervising daemon with a JSON line control socket

- Status: accepted
- Date: 2026-12-09

## Context

Before this change:

- Components were separate processes or unsupervised threads.
- The wallpaper was switched by polling a state file.
- The launcher toggled through a pid file.
- There was no way to reload the configuration, query state, or recover a
  crashed component.

## Decision

- **One daemon process** runs the bar, the wallpaper (per output) and
  notifyd under a supervisor. The supervisor restarts them with backoff and
  gives up after 5 failures within 60 s.
- **A configuration change restarts the components** with the new
  configuration: a version check per frame. The exception is notifyd, which
  reloads in place to keep its D-Bus name.
- **The control socket** is
  `$XDG_RUNTIME_DIR/rashell-$WAYLAND_DISPLAY.sock`, carrying one JSON line
  per request and per response. `rashell msg` is the client, and CLI
  commands forward to it with local fallbacks.
- **The lock stays a separate process.**

## Alternatives considered

- **D-Bus for control.** It is heavier and session-bus only. A socket is
  easy to use from scripts (`socat`).
- **Applying configuration changes in place in every component.** Every
  component would need its own diffing logic. A restart is cheap: windows
  come back within a frame or two.

## Consequences

- Popups and the launcher run in the daemon, so they share its services and
  start instantly.
- New components implement `fn(&Instance) -> Result<(), String>` and return
  when `instance.life.over()`.
- The state file still holds the wallpaper selection, so it survives
  restarts and works without a daemon.
