# Dock

Status: **accepted**, decided with the user on 2026-12-10.

## What

Touching the bottom edge of a monitor reveals a dock: the icons of the
windows on that monitor's workspace, the focused one marked. A click on an
icon focuses its window. When the pointer leaves the dock it collapses
again. Opt-in: `[dock] enabled = true`.

## How

raclettui can't resize a layer surface once it exists, so the dock is two
surfaces per output (`src/dock.rs`, a component like the bar):

- **a trigger strip**: a few pixels along the bottom edge (`trigger`),
  invisible, no exclusive zone, only watching for the pointer;
- **the dock window**: created when the pointer touches the strip,
  anchored to the bottom and centered, as large as its content plus a
  border, dropped `autoclose_ms` after the pointer left it.

What the dock shows is the `dock` widget (`src/widgets/dock.rs`), on its
own thread like every widget: icon tiles of 4×2 cells (the app's icon, its
initial while the icon loads), an accent line under the focused window, a
red one under an urgent window. The component keeps the widget's surface
open while it runs, so the dock appears with its icons already drawn.

## Decisions

- Large tiles (4×2 cells), as asked.
- A click focuses the window, as the bar's window list does.
- The workspace shown is the one on the dock's monitor.
- Nothing pinned: only open windows (pinned apps can come later).
