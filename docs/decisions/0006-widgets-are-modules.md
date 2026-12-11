# 0006: Widgets are modules of one program

- Status: accepted
- Date: 2026-12-10
- Supersedes: 0005

## Context

Decision 0005 made widgets Rust scripts, compiled by the shell and run as
their own processes, talking to it through a versioned socket protocol.
That allowed third-party widgets without recompiling, at the cost of a
separate SDK crate, a crate of bundled binaries, a script compiler, a wire
protocol, cell diffs and a translation layer between the widgets' API and
the services: about 6,000 lines that exist only for the separation, and
four hops between a widget and the service it reads.

rashell is meant to be changed by editing its source. Code that is easy to
follow matters more than loading widgets at run time.

## Decision

- rashell is **one crate**. Widgets, launcher providers, the bar, the
  wallpaper, the lock and the services are modules under `src/`.
- A widget is a type implementing the `Widget` trait in `src/widgets/`,
  listed once in the registry there. Adding one means rebuilding.
- Each widget instance (and each launcher provider) runs on **its own
  thread**: panics are caught and the widget restarts with a backoff; a hung
  widget leaves its last frame on the bar and is marked by a watchdog. The
  bar never calls widget code.
- Widgets read and change the system through the services directly.
- `config.toml` keeps the layout, widget params and theme. External
  programs stay usable through the `command` widget, the `list` provider
  and `rashell msg widget send`.
- A crash the threads can't contain (a segfault, an abort) is restarted by
  niri or systemd. The lock stays its own process.

Details: `docs/design/single-crate.md`.

## Alternatives considered

- **Keep processes, one binary**: the shell re-executes itself per widget.
  True isolation, but it keeps the protocol and cell diffs this decision
  removes.
- **Widgets on the bar's thread** with `catch_unwind`: simplest, but one
  slow call (D-Bus, a file) would freeze the bar.

## Consequences

- No third-party widgets without a fork; a new widget needs a rebuild.
- Jump-to-definition works from a widget to the service it uses.
- Fewer processes and less memory; state can be pushed to widgets instead
  of polled.
- `rashell widget new|build`, user widget scripts and the SDK go away;
  `rashell widget run` becomes a preview of a built-in widget.

## Update (2026-12-11)

Slimming rashell down to what is in use removed the `command` widget and
`rashell msg widget send`. External programs remain usable through the
`list` launcher provider and `rashell msg`.
