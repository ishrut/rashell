# Architecture

A snapshot of the codebase as of December 2026, after widgets became
modules of the shell (decision 0006). Update it when the structure changes.
For "where do I change X", see `docs/HACKING.md`.

## Process model

`rashell` is one program, one crate, with subcommands (`src/main.rs`).

- **The daemon** (`rashell`, `rashell start`; `src/core/daemon.rs`) runs
  the long-lived components, each on its own thread under a supervisor:
  - `bar@<output>`, `wallpaper@<output>`, `desktop@<output>`, `dock@<output>`: one per output.
  - `notifyd`: a single instance.

  `rashell bar`, `rashell notifyd` and `rashell wallpaper` run the same
  daemon with only that component.
- **Widgets** run on their own threads inside the daemon (`src/widgets/`).
  The widget host starts one thread per widget instance when a bar slot,
  popup or desktop panel needs it, and stops it 30 s after its last surface
  closed, so widgets survive bar restarts. A panicking widget restarts on
  its own; a hung one keeps its last frame on the bar.
- **Short-lived UI** (launcher, popups) runs as threads of the daemon,
  opened by `Command`s from the bar or the control socket.
  `rashell launcher` and `rashell popup <name>` forward to the daemon and
  fall back to running on their own when no daemon is running.
- **The lock** (`rashell lock`) is always its own process, even when the
  daemon asks for it (`msg lock` spawns it). A bug elsewhere can't take the
  lock screen down, and a failure after locking leaves the session locked.
- A crash no thread can contain (a segfault in a C library, an abort)
  ends the daemon; niri or systemd restart it.

## Daemon internals

```
              ┌────────────── Bus (core/bus.rs) ───────────────┐
              │ Watch<Config>  Watch<Vec<Output>>  wallpaper#  │
              │ stopping flag   Command sender ─────────┐      │
              └───────▲────────────▲──────────────────────────┼─┘
  config watcher ─────┘            │                          ▼
  (mtime, 1s)          outputs thread (outputs)    daemon main loop
                       own wl connection,             reconcile instances,
                       wl_output v4 names             launcher / popups / lock
  ipc server (ipc)   ── Daemon::handle ── bus.send ─────────┘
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

## Control socket (`src/core/ipc.rs`)

The socket is `$XDG_RUNTIME_DIR/rashell-$WAYLAND_DISPLAY.sock`. The protocol
is one JSON line per request and per response:

- Request: `{"args": [...]}`
- Response: `{"ok": true, "result": ...}` or `{"ok": false, "error": "..."}`

The peer's uid is checked with `SO_PEERCRED`. A stale socket file is
replaced, and a live one makes a second full daemon refuse to start. The
command table is `Daemon::handle` plus `COMMANDS` in `src/core/daemon.rs`.

## Widgets

```
 bar / popup / desktop thread          widget thread (one per instance)
 ───────────────────────────           ────────────────────────────────
 SurfaceHandle::frame()  ◀── frame ──  Runtime: update → render → Frame
 SurfaceHandle::input()  ─── input ──▶ HostMsg channel
                                       ctx.act(…) ──▶ widgets/state.rs::act ──▶ services
 host supervisor thread (one per instance)
   waits on Shared::wait_change ── pushes subscribed topics (state.rs::Topics)
   joins the thread: a panic restarts it (backoff), busy > 5 s: not responding
```

- `src/widgets/mod.rs` lists every widget in `WIDGETS`, with its `Meta`:
  name, surfaces, launcher prefix, params defaults (TOML, overridden by
  `[widgets.<name>]`).
- `src/widgets/kit/` is the toolkit widgets are written with: the
  `RashellWidget` trait, `Ctx`, `Ui` helpers, the state topics and actions
  (`api/`), the runtime and the test `Harness`.
- `src/widgets/host.rs` runs the threads and connects them to surfaces;
  `src/widgets/state.rs` builds the topics from the services and performs
  actions.
- The services' `Shared` status counts its writes and wakes waiters, so
  state is pushed to widgets when it changes, not polled.

## Modules

| Path | Role |
| --- | --- |
| `main.rs` | CLI dispatch, IPC forwarding with local fallbacks |
| `core/` | The plumbing: `daemon` (supervisor, per-output reconciliation, IPC commands), `bus` (`Bus`, `Watch<T>`, `Command`, `Lifetime`), `ipc`, `log`, `config` (`Config`, `[output.<name>]`, XDG helpers), `outputs`, `dbus` (the one system and session connection everything shares) |
| `bar.rs` | The bar of one output: widget slots laid out left/center/right, borders, auto-hide |
| `popup/` | The window of a widget's popup surface |
| `desktop.rs` | `[[desktop]]` panels: widget surfaces below the windows |
| `dock.rs` | The dock: a strip along the bottom edge that reveals the `dock` widget's window (`docs/design/dock.md`) |
| `widgets/` | The widgets (one file each, `control/` one file per tab), the toolkit (`kit/`), the host and the state they read |
| `launcher/` | The launcher window; `providers/` the widgets that only answer queries (apps, calc, files, …); `edit.rs` the readline line |
| `services/` | The system's state: PipeWire, NetworkManager, BlueZ, MPRIS, UPower, brightness, clipboard, calendar…, in a shared `Status` |
| `compositor/` | The `Backend` trait and the niri backend |
| `wallpaper/` | Scenes, ASCII art, pictures, widget wallpapers, transitions, slideshow, picker |
| `lock/` | The lock screen: `auth.rs` (password, `unix_chkpwd`), `view.rs` (drawing), `mod.rs` (locking and its loop) |
| `theme/` | Palettes, dark/light, the choice made in the shell, palettes from the wallpaper |
| `notifyd/` | The notification daemon and its cards |
| `osd.rs`, `dim.rs`, `sleep.rs`, `polkit.rs`, `location.rs`, `images.rs`, `ui.rs`, `doctor.rs` | On-screen displays, dimming, locking before sleep, the polkit agent, location, image loading, window helpers, `rashell doctor` |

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
- `services::Status` is one mutex shared by every service.
- The bar checks for new widget frames every 33 ms; MPRIS,
  Bluetooth and the OSD watcher still poll their sources.
- Multiple outputs at once are implemented but were only tested with a
  single monitor.
