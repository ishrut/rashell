# Architecture

This is a snapshot of the codebase as of December 2026, after the
foundations work. Update it when the structure changes.

## Process model

`rashell` is one binary with subcommands (`src/main.rs`).

- **The daemon** (`rashell`, `rashell start`; `src/daemon.rs`) runs the
  long-lived components, each on its own thread under a supervisor:
  - `bar@<output>` and `wallpaper@<output>`: one per output.
  - `notifyd`: a single instance.

  `rashell bar`, `rashell notifyd` and `rashell wallpaper` run the same
  daemon with only that component.
- **Short-lived UI** (launcher, popups) runs as threads of the daemon,
  opened by `Command`s from the bar or the control socket.
  `rashell launcher` and `rashell popup <name>` forward to the daemon and
  fall back to running on their own when no daemon is running.
- **The lock** (`rashell lock`) is always its own process, even when the
  daemon asks for it (`msg lock` spawns it). A bug elsewhere can't take the
  lock screen down, and a failure after locking leaves the session locked.

## Daemon internals

```
              ┌────────────── Bus (src/bus.rs) ───────────────┐
              │ Watch<Config>  Watch<Vec<Output>>  wallpaper#  │
              │ stopping flag   Command sender ─────────┐      │
              └───────▲────────────▲──────────────────────────┼─┘
  config watcher ─────┘            │                          ▼
  (mtime, 1s)          outputs thread (outputs.rs)    daemon main loop
                       own wl connection,             reconcile instances,
                       wl_output v4 names             launcher / popups / lock
  ipc server (ipc.rs) ── Daemon::handle ── bus.send ─────────┘
  supervised instances: bar@X, wallpaper@X, notifyd ── Lifetime::over()
```

- `Watch<T>` holds a value plus a version counter. Readers check the
  version with one atomic load per frame and only lock when it changed.
- `Lifetime::over()` is true when the daemon stops or the configuration
  version changed. Components return `Ok(())` then, and the supervisor
  restarts them with the new configuration (if they are still wanted).
- The supervisor (`daemon::supervise`) catches errors and panics, restarts
  with a delay of 1, 2, 4, then 8 s, and gives up after 5 failures in 60 s.
  An instance whose output is gone, or that the configuration disabled, is
  not restarted.
- `Daemon::reconcile` starts the missing instances whenever the outputs or
  the configuration change.
- notifyd is the exception to restart-on-reload: it keeps its D-Bus name and
  notifications, and re-reads the configuration in place.

## Control socket (`src/ipc.rs`)

The socket is `$XDG_RUNTIME_DIR/rashell-$WAYLAND_DISPLAY.sock`. The protocol
is one JSON line per request and per response:

- Request: `{"args": [...]}`
- Response: `{"ok": true, "result": ...}` or `{"ok": false, "error": "..."}`

The peer's uid is checked with `SO_PEERCRED`. A stale socket file is
replaced, and a live one makes a second full daemon refuse to start. The
command table is `Daemon::handle` plus `COMMANDS` in `src/daemon.rs`.

## Modules

| Path | Role |
| --- | --- |
| `main.rs` | CLI dispatch, IPC forwarding with local fallbacks |
| `daemon.rs` | Supervisor, per-output reconciliation, commands, config reload, IPC handlers. `Instance` is what a component gets: config snapshot, `Lifetime`, output |
| `bus.rs` | `Bus`, `Watch<T>`, `Command`, `Output`, `Lifetime` |
| `ipc.rs` | Control socket server and client |
| `outputs.rs` | Output (monitor) tracking over a dedicated Wayland connection |
| `log.rs` | `log::{error,warn,info,debug}!` macros, `RASHELL_LOG`, journal priorities |
| `doctor.rs` | `rashell doctor` checks |
| `config.rs` | `Config` (serde/TOML) with `[output.<name>]` overrides, `Theme`, XDG helpers. `locate`/`from_path` let a reload reject a bad file |
| `compositor/mod.rs` | The `Backend` trait, compositor-independent `State`/`Workspace`/`Window`, `detect()`/`get()`, and the `Generic` fallback |
| `compositor/niri.rs` | The niri backend (IPC socket, event stream) |
| `ui.rs` | Window helpers: `open` (raclettui `WgpuWindow` + ratatui `Terminal`), `builder`, cached `cell_metrics`, `Pointer::wait`, which turns crossterm-style events into `Input`s and is the frame pacing, `Hitboxes`, text helpers |
| `bar.rs` | The bar of one output: modules laid out left/center/right, workspaces/windows of its own output |
| `popup/` | Popup framework (`Content` trait, `Draw` helpers, `Place`) and one file per popup |
| `launcher.rs` | App launcher. Closes on a flag (daemon) or a pid file (standalone) |
| `notifyd.rs` | `org.freedesktop.Notifications` server and the toast stack |
| `lock.rs` | Lock screen on raclettui's `SessionLock`, and `unix_chkpwd` authentication |
| `services/` | Background state for the bar and popups (`Status` behind a mutex, `Kick` to refresh early). Network is NetworkManager over D-Bus, bluetooth BlueZ, player MPRIS, compositor through `compositor::get().follow`. Audio still uses `wpctl` |
| `wallpaper/` | `Scene` trait, scenes, per-output runner with fps cap and pause-while-hidden. `tests::write_png` renders previews with raclettui's offscreen renderer |

## Rendering (raclettui)

rashell depends on raclettui as a **path dependency** (`../raclettui`)
until the raclettui changes made for it are released. Features rashell uses:

- `WindowBuilder::build()`: the GPU (Vulkan) window, the only backend.
  `set_output(name)` picks the monitor, and `cell_size()` gives the font's
  cell size without a GPU.
- `raclettui::event`: crossterm-style events with mouse positions in cells.
  `EventReader::pointer_cell()` replaces the missing "pointer left" event.
- `WgpuWindow::is_hidden()` (no frame callbacks) to pause animations, and
  `is_closed()`.
- `lock::SessionLock`: lock surfaces on every output, sharing one connection
  and GPU device.
- `offscreen::Offscreen`: renders a `Buffer` to an `Image` (previews, tests,
  `doctor`).
- `outputs()`: one-shot list of outputs.

A draw only renders the cells that changed, after waiting for the
compositor's frame callback. Component loops are: draw, then
`Pointer::wait(events, timeout)`, which returns as soon as input arrives or
the timeout passes.

## Known structural debt

- Audio shells out to `wpctl`. A native PipeWire client needs `libpipewire`
  (C bindings), which is still to be decided.
- Only niri has a compositor backend.
- `services::Status` is one mutex shared by every service and the bar. The
  wallpaper's live signals (see `docs/design/wallpaper-api.md`) should go
  through `bus::Watch`-style values instead.
- Multiple outputs at once are implemented but were only tested with a
  single monitor.
