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
- **Widgets** are separate processes: Rust scripts compiled by rashell
  (`src/widgets/`, `docs/design/widgets.md`). The daemon's widget host
  starts one per widget instance when a bar slot needs it, and stops it
  30 s after its last slot closed, so widgets survive bar restarts.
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
| `bar.rs` | The bar of one output: widget slots laid out left/center/right |
| `desktop.rs` | `desktop@<output>`: the `[[desktop]]` panels of an output, layer surfaces hosting widget `Desktop` surfaces |
| `popup/` | The popup window of a widget's popup surface: placement under its slot (or centered for key bindings), border and title, Esc, autoclose, key and pointer input |
| `widgets/` | The widget host: `mod.rs` finds widgets by name (config `script`, `~/.config/rashell/widgets`, bundled), `script.rs` compiles scripts rust-script style into `~/.cache/rashell`, `host.rs` runs and supervises the processes (socket pair on fd 3, writer/reader threads, restart backoff, hot reload, live params), `state.rs` maps the API's topics and actions onto the services, `preview.rs` is `rashell widget run` |
| `crates/rashell-widget` | The widget SDK: `RashellWidget`, `Ctx`, `Ui`, the API types (`api/`), the wire protocol (`proto.rs`, postcard frames) and cell diffs (`cells.rs`). The only crate scripts depend on |
| `crates/rashell-bundled`, `widgets/` | The bundled widget scripts, built as binaries next to `rashell` so they need no compiler |
| `launcher/` | The launcher window over a `Backend`: the provider widgets of `[launcher] providers` (routed by prefix, merged by score), or stdin lines for `rashell dmenu`. List, grid and spotlight layouts, item action menus, icons decoded on a thread. `edit.rs` is the readline input line. Closes on a flag (daemon) or a pid file (standalone) |
| `idle.rs` | Opt-in idle stages over ext-idle-notify (dim, lock, screens off, suspend), inhibition for media and fullscreen, lock before sleep through logind, battery alerts |
| `profiles.rs` | Output profiles: applied through `compositor::Backend::configure_output` when the outputs change, or by hand with a keep-or-revert question |
| `polkit.rs` | The polkit authentication agent: registers when no other agent holds the session, a native password dialog, the password handed to polkit's helper (socket-activated or setuid) |
| `location.rs` | `[location]`, a city looked up once (open-meteo geocoding) or coordinates, shared through the Shell topic |
| `dim.rs` | The dimming overlay, shared by idle dimming and `rashell msg dim` |
| `osd.rs` | On-screen displays: a watcher of the services' state and a click-through overlay window; toasts from IPC and widgets |
| `wallpaper/` | Scenes drawn with a `Ctx` (time, theme, `signals.rs`, params): built-ins (`scenes.rs`, `art.rs`), pictures (`image.rs`), widget scripts (`script.rs`); `transition.rs` between them, `slideshow.rs` changing them. The lock runs the lock-safe ones |
| `theme/` | Resolves `[theme]` into the colors in use: built-in `palettes`, dark/light by time or `sun`, palettes `generate`d from the wallpaper, `templates` for other apps, `looks` presets merged under the config. A daemon thread re-resolves it as time passes and publishes changes as a new configuration |
| `notifyd/` | `org.freedesktop.Notifications` server, rules, the saved history and the stack of cards (grouped, with pictures and inline replies). `markup.rs` parses and wraps bodies, `sound.rs` plays the sound theme over PipeWire |
| `lock.rs` | Lock screen on raclettui's `SessionLock`, and `unix_chkpwd` authentication |
| `services/` | The state behind the widget API (`Status` behind a mutex, `Kick` to refresh early). Audio is a PipeWire main loop (`pipewire` crate: nodes, device routes, links, default metadata), network NetworkManager and bluetooth BlueZ over D-Bus (scanning while a widget subscribes to the scan topics), player MPRIS, compositor through `compositor::get().follow` |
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

- Only niri has a compositor backend.
- `services::Status` is one mutex shared by every service and the bar. The
  wallpaper's live signals (see `docs/design/wallpaper-api.md`) should go
  through `bus::Watch`-style values instead.
- Multiple outputs at once are implemented but were only tested with a
  single monitor.
