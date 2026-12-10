# Widgets

> **Superseded** by decision 0006 and `single-crate.md`: widgets are now
> modules of the shell, each on its own thread. Kept for its history.

Status: accepted. Decision record:
`docs/decisions/0005-widget-scripts.md`.

## Goal

Make the shell extensible: anyone can write a widget for the bar, a popup, the
desktop, or a launcher result source, without forking rashell. Widgets are
**Rust scripts**, in the style of
[rust-script](https://github.com/fornwall/rust-script). Each is one `.rs` file
with its cargo manifest embedded in its doc comment, compiled and cached by
rashell. rashell implements this pipeline itself and does not depend on
rust-script.

Widgets talk to the shell through a stable, versioned API: they read shell
state, perform actions, and draw ratatui cells into the surfaces the shell
gives them.

## Principles

- **Each widget runs in its own process.** It is compiled to its own binary,
  spawned and supervised by the daemon, and talks to it over a socketpair. A
  crash or hang only kills that widget. There is no Rust ABI coupling: any
  rustc and any ratatui version works. Hot reload is a restart.
- **The built-in modules are bundled scripts** using the same API. They are
  prebuilt with the shell, so no toolchain is needed at runtime. If the
  network popup can be written as a script, the API is complete.
- **One API, four surfaces**: bar slots, popups, desktop widgets and launcher
  providers. They are built in phases.
- **The shell stays native.** The bar, popup windows, desktop surfaces and
  launcher UI belong to rashell, and widgets only fill cells in them. The
  lock screen and notification toasts never run widget code.

## 1. How it is organised

### Project tree (after all phases; `+` new, `~` changed, `-` removed)

```
rashell/
├─ ~ Cargo.toml                      workspace: members = [".", "crates/*"]
├─ ~ Cargo.lock                      one lock for the shell, the SDK and the bundled widgets
├─ ~ config.example.toml             [widgets.<name>] params, [[desktop]]
├─ ~ README.md                       writing widgets, CLI
├─ ~ TODO.md                         §16 plugin system, §5 custom module
├─ flake.nix / flake.lock
├─ nix/
│  ├─ ~ package.nix                  also builds rashell-bundled, installs SDK + scripts to share/rashell
│  ├─ home-manager.nix
│  └─ nixos.nix
├─ docs/
│  ├─ ~ ARCHITECTURE.md              widget host, process model
│  ├─ design/
│  │  ├─ + widgets.md                this file
│  │  ├─ images.md
│  │  └─ wallpaper-api.md
│  └─ decisions/
│     ├─ 0000…0004
│     └─ + 0005-widget-scripts.md
├─ crates/
│  ├─ + rashell-widget/              the SDK, the only crate scripts depend on
│  │  ├─ Cargo.toml                  ratatui, serde, postcard
│  │  └─ src/
│  │     ├─ lib.rs                   prelude, run::<W>(), re-exports ratatui + serde
│  │     ├─ widget.rs                RashellWidget trait, Event, Input, Redraw
│  │     ├─ surface.rs               Surface, SurfaceId, SurfaceInfo, PopupSpec
│  │     ├─ ctx.rs                   Ctx: state, actions, timers, popups, sender, params, log
│  │     ├─ runtime.rs               poll loop (socket fd, wake pipe, timers), render + diff
│  │     ├─ ui.rs                    Ui: hitboxes, button/row/text helpers
│  │     ├─ theme.rs                 Theme
│  │     ├─ launcher.rs              Query, Item (launcher providers)
│  │     ├─ proto.rs                 wire messages, length-prefixed framing
│  │     ├─ cells.rs                 Buffer diff encode / apply
│  │     ├─ testing.rs               render_test harness (any Rect, incl. 0x0 / 1x1)
│  │     └─ api/
│  │        ├─ mod.rs                Topic trait, Action, Reply, ApiError, API_VERSION
│  │        ├─ compositor.rs
│  │        ├─ audio.rs
│  │        ├─ network.rs
│  │        ├─ bluetooth.rs
│  │        ├─ media.rs
│  │        ├─ clipboard.rs
│  │        ├─ notifications.rs
│  │        ├─ outputs.rs
│  │        └─ shell.rs
│  └─ + rashell-bundled/             builds every widgets/*.rs as a prebuilt binary
│     └─ Cargo.toml                  [[bin]] name = "rashell-widget-clock", path = "../../widgets/clock.rs", …
├─ + widgets/                        the bundled scripts (plain rust-script–style files)
│  ├─ template.rs                    what `rashell widget new` copies
│  ├─ launcher.rs                    bar button
│  ├─ workspaces.rs
│  ├─ windows.rs
│  ├─ clock.rs                       + calendar popup
│  ├─ player.rs                      + popup
│  ├─ clipboard.rs                   + popup
│  ├─ bluetooth.rs                   + popup
│  ├─ network.rs                     + popup
│  ├─ volume.rs                      + popup
│  ├─ notifications.rs               + popup
│  ├─ power.rs                       + popup
│  ├─ command.rs                     poll / stream a shell command
│  ├─ sysmon.rs                      desktop widget
│  ├─ weather.rs
│  ├─ apps.rs                        launcher provider (moved out of launcher.rs)
│  └─ calc.rs                        launcher provider
└─ src/
   ├─ ~ main.rs                      + `rashell widget new|build|run|list`
   ├─ ~ daemon.rs                    widget host component, IPC `widget …`, COMMANDS
   ├─ bus.rs
   ├─ ipc.rs
   ├─ outputs.rs
   ├─ log.rs
   ├─ ~ doctor.rs                    cargo / SDK / cache checks
   ├─ ~ config.rs                    [widgets.*], script = "…", [[desktop]]
   ├─ icons.rs
   ├─ ui.rs                          (Hitboxes moves to the SDK, re-used from there)
   ├─ ~ bar.rs                       slots instead of the Module enum
   ├─ ~ launcher.rs                  native UI, results from providers
   ├─ + desktop.rs                   desktop@<output>: Layer::Bottom surfaces hosting widgets
   ├─ notifyd.rs                     native (toasts never run widget code)
   ├─ lock.rs                        native, never runs widget code
   ├─ compositor/
   ├─ services/                      unchanged: the data behind the api topics
   ├─ wallpaper/
   ├─ ~ popup/
   │  ├─ mod.rs                      window machinery (Place, autoclose, Esc) + generic widget Content
   │  └─ - bluetooth.rs calendar.rs clipboard.rs network.rs notifications.rs player.rs power.rs volume.rs
   └─ + widgets/                     the host
      ├─ mod.rs                      Registry: discovery, name resolution, params
      ├─ script.rs                   manifest parse, project generation, hash, cargo build, cache
      ├─ host.rs                     spawn on fd 3, protocol I/O, restart backoff, log ring buffer
      ├─ state.rs                    services::Status → api topics; api actions → services/compositor
      └─ surface.rs                  bar slots, widget popups, desktop surfaces, launcher queries
```

### On disk at runtime

```
~/.config/rashell/                   ($XDG_CONFIG_HOME/rashell)
├─ config.toml
└─ widgets/
   ├─ weather.rs                     user widgets; a file named like a bundled one overrides it
   └─ clock.rs

~/.cache/rashell/                    ($XDG_CACHE_HOME/rashell)
├─ widgets/
│  └─ <name>-<hash>/
│     ├─ Cargo.toml                  generated: [package] + script deps + injected rashell-widget
│     ├─ src/main.rs                 the script, shebang stripped
│     └─ build.log                   last cargo output
├─ bin/
│  └─ <name>-<hash>                  built binary; a matching hash skips cargo
└─ target/                           shared CARGO_TARGET_DIR: deps compile once for all widgets

<prefix>/libexec/rashell/widgets/rashell-widget-<name>   prebuilt bundled widgets (+ hash stamp)
<prefix>/share/rashell/{sdk,widgets}/                    SDK source and bundled scripts
```

- **One process per widget instance**, keyed by name plus params. It can own several **surfaces** at once: the same `clock` gets one bar surface per output, and its calendar popup is another surface of the same process. This means one process, shared state, and fewer processes.
- **Discovery order**: an explicit `script = "…"` path in `[widgets.<name>]` first. Then `$XDG_CONFIG_HOME/rashell/widgets/<name>.rs` (by default `~/.config/rashell/widgets/<name>.rs`), which overrides a bundled widget of the same name. Last, the bundled `widgets/<name>.rs` with its prebuilt binary.
- The bar, the popup windows, the desktop layer surfaces and the launcher UI stay native, because they are the shell. Widgets only fill cells in them. The lock screen and notification toasts stay native and **never run widget code** (CLAUDE.md lock rule).

## 2. Script format (rust-script inspired)

```rust
#!/usr/bin/env -S rashell widget run
//! Shows the weather from open-meteo.
//!
//! ```cargo
//! [dependencies]
//! ureq = { version = "3", features = ["json"] }
//! serde = { version = "1", features = ["derive"] }
//! ```
//!
//! ```rashell
//! name = "weather"
//! api = 1
//! surfaces = ["bar", "popup", "desktop"]   # what it can draw
//! provides = []                            # or ["launcher"]
//! [params]                                 # defaults, overridden by [widgets.weather] in config
//! city = "Paris"
//! interval = 600
//! ```
use rashell_widget::prelude::*;

#[derive(Deserialize)] struct Params { city: String, interval: u64 }
struct Weather { params: Params, temp: Option<f32> }
enum Msg { Fetched(f32) }

impl RashellWidget for Weather {
    type Message = Msg;
    fn new(ctx: &mut Ctx<Self>) -> Self { /* ctx.params(), ctx.every(..), spawn fetch thread with ctx.sender() */ }
    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<Msg>) -> Redraw { /* … */ }
    fn size(&self, surface: &SurfaceInfo) -> Size { /* bar: width in cells */ }
    fn render(&mut self, surface: &SurfaceInfo, frame: &mut Frame, ui: &mut Ui) { /* ratatui */ }
}

fn main() { rashell_widget::run::<Weather>() }
```

**Pipeline** (`src/widgets/script.rs`):
1. Strip the shebang.
2. Parse the leading `//!` block's ```` ```cargo ```` fence (same as rust-script) and its ```` ```rashell ```` fence (metadata plus param defaults).
3. Generate `~/.cache/rashell/widgets/<name>-<hash>/{Cargo.toml, src/main.rs}` (`$XDG_CACHE_HOME/rashell` when set). Inject `rashell-widget = { path = <sdk> }`; the SDK location is overridable by `RASHELL_SDK`. A user-declared `rashell-widget` is rejected.
4. Build with `cargo build --release` and a **shared `CARGO_TARGET_DIR`** (`~/.cache/rashell/target`), so ratatui and other deps compile once for all widgets.
5. The cache key is FNV-1a 128 over the script bytes, the SDK version and the rashell version. If the key matches, the cached binary in `~/.cache/rashell/bin/` runs without invoking cargo.
6. Builds run on a background thread. While a widget builds, its bar slot shows `⟳ name`. A failed build shows `⚠ name` and logs the compiler output, which `rashell widget build <name>` reprints.
7. File mtimes are watched (1 s, like the config watcher). On a change the widget is rebuilt and restarted.

Bundled scripts are also `[[bin]]` targets of `crates/rashell-bundled`, so `cargo build` and `nix build` produce them with one lock file and no runtime cargo. The host uses the prebuilt binary when its hash stamp matches the script. A user copy in `~/.config/rashell/widgets/` goes through the script pipeline instead. A test checks that every bundled script's ```` ```cargo ```` dependencies are a subset of `rashell-bundled`'s.

## 3. The SDK API (what widget authors see)

```rust
/// Named RashellWidget so it can't be confused with ratatui's `Widget`.
pub trait RashellWidget: Sized + 'static {
    type Message: Send + 'static;                       // from the widget's own threads or `rashell msg widget send`
    fn new(ctx: &mut Ctx<Self>) -> Self;
    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<Self::Message>) -> Redraw;
    fn size(&self, surface: &SurfaceInfo) -> Size { surface.max }
    fn render(&mut self, surface: &SurfaceInfo, frame: &mut Frame, ui: &mut Ui);
    // launcher providers only:
    fn query(&mut self, _ctx: &mut Ctx<Self>, _q: &Query) -> Vec<Item> { vec![] }
    fn activate(&mut self, _ctx: &mut Ctx<Self>, _item: &str) {}
}

pub enum Event<M> {
    State(Topic),                                       // a subscribed topic changed; read it with ctx.state::<T>()
    Input { surface: SurfaceId, input: Input },         // Click{pos,button,hit}, Scroll{pos,steps,hit}, Hover(pos), Key(KeyEvent)
    Surface(SurfaceId, SurfaceChange),                  // Opened, Resized, Closed (popup closed by Esc/autoclose)
    Timer(TimerId), Message(M), Params, Theme,
}
pub enum Surface { Bar { output, edge }, Popup { parent: SurfaceId }, Desktop { output, name } }
```

`Ctx` holds everything a widget can ask of the shell:
- **State**: `subscribe::<T: Topic>()`, `state::<T>() -> Option<&T>` (the latest value, cached in the SDK), `unsubscribe`.
- **Actions**: `ctx.act(Action)` returns `Result<Reply, ApiError>`. It's a synchronous round trip; the host runs blocking service calls on its own pool.
- **Timers**: `every(Duration)`, `after(Duration)`, `cancel`. They are aligned (a clock tick lands on the second).
- **Popups**: `open_popup(PopupSpec { size, title, anchor: Slot(SurfaceId) | Pointer })`, `close_popup`.
- **Misc**: `sender() -> Sender<Message>` (wakes the loop), `params::<P: Deserialize>()`, `theme()`, `log!`.
- **`Ui`**: the hitbox and draw helpers currently in `popup::Draw` (`button`, `row`, `text`, `dim`, `hovered`). Clicks report which hit id was under the pointer.

The SDK runs a single-threaded loop: `poll` on the socket fd, a wake pipe and the timer deadline. After an `update` that returned `Redraw::Yes`, it renders each affected surface into a ratatui `Buffer`, diffs it against the last sent buffer, and sends only the changed cells.

## 4. The shell API: state topics and actions (`rashell-widget::api`)

These are serde types, versioned as `api = 1`. Topics are pushed only while subscribed, and only when they change.

| Topic | Contents | Actions |
|---|---|---|
| `Compositor` | outputs, workspaces (id, idx, name, output, active, focused, urgent), windows (id, title, app_id, workspace, focused) | `FocusWorkspace`, `FocusWindow`, `CycleWorkspace`, `Spawn(cmd)`, `PowerOffMonitors` |
| `Audio` | sinks and sources (id, name, volume, muted, default) | `SetVolume`, `ChangeVolume`, `ToggleMute`, `ToggleMicMute`, `SetDefaultSink` |
| `Network` / `NetworkScan` | devices, wifi on/off, active connection; access points (subscribing to `NetworkScan` turns scanning on, replacing `popup_open`) | `SetWifi`, `Connect{ssid,password}`, `Disconnect` |
| `Bluetooth` / `BluetoothScan` | adapters, powered, devices; discovery while subscribed | `SetPowered`, `ToggleConnection`, `SetDiscovering` |
| `Media` | players, current player, metadata, status, position, art url | `Control(player, PlayPause/Next/Prev/…)`, `Seek`, `CyclePlayer` |
| `Clipboard` | history | `Copy(entry)`, `Clear` |
| `Notifications` | dnd, history, unread | `SetDnd`, `Dismiss`, `Clear`, `Invoke(id, action)`, `Toast{…}` |
| `Outputs` | from `bus::Watch<Vec<Output>>` | none |
| `Shell` | wallpaper name, launcher/popup open, rashell version | `Launcher(open)`, `Lock`, `Wallpaper(set/next/prev)`, `Reload`, `Logout/Suspend/Reboot/Poweroff` |

The host publisher (`src/widgets/state.rs`) samples `services::Status` on each service `Kick` and every 100 ms. It serializes each topic and pushes a topic only if its bytes changed. Moving services onto `bus::Watch` (ARCHITECTURE.md debt) later makes this event-driven without changing the API. Actions map onto the existing functions (`compositor::*`, `services::audio::*`, `network::connect`, `mpris::control`, …) and onto `bus.send(Command::…)`.

`rashell msg widget send <name> <json>` delivers `Event::Message` to a widget whose `Message: Deserialize`. That also covers TODO §3 "scripts push text into the bar via IPC".

## 5. Wire protocol (`rashell-widget::proto`)

- The transport is a `UnixStream::pair()`. The child gets it on fd 3 (`RASHELL_WIDGET_FD=3`). stdout and stderr are captured into a per-widget ring buffer (`rashell widget log <name>`), so a stray `println!` can't corrupt the protocol.
- Each frame is a `u32` length followed by a **postcard**-encoded enum. postcard is a new small serde dependency of both sides. Cell diffs use a compact encoding: run-length spans of `(x, y, symbol, fg, bg, modifier)`.
- Host → widget: `Hello{api, name, params, theme}`, `SurfaceOpened/Resized/Closed`, `State{topic, bytes}`, `Input`, `Reply{req, result}`, `Theme`, `Params`, `Message(json)`, `Query{id, text}`, `Shutdown`.
- Widget → host: `Ready{subscriptions}`, `Subscribe/Unsubscribe`, `SizeHint{surface, size}`, `Frame{surface, size, cells}`, `Request{id, action}`, `OpenPopup/ClosePopup`, `Results{query, items}`, `Log`.
- Version check happens on `Hello`. A different major `api` puts `⚠ name: api mismatch` in the slot. Unknown topics and messages are ignored, so minor versions can add to the API.
- Supervision reuses the daemon's backoff (1, 2, 4, 8 s, giving up after 5 failures in 60 s, from `daemon::supervise`). A widget that sends nothing within 5 s of `Hello` is killed. A crashed widget's slot shows `⚠ name`, and the rest of the bar keeps working.

## 6. Surfaces in the shell

- **Bar** (`src/bar.rs`): the `Module` enum is replaced by slots. Each slot name resolves through the `Registry`. The bar lays out the slots using each widget's `SizeHint` for this output's bar surface, blits the widget's latest `Buffer` into its rect, and forwards Click, Scroll and Hover in slot-local coordinates. Frames arrive asynchronously and the bar redraws on any new frame (raclettui only renders changed cells).
- **Popups**: `OpenPopup` opens the existing popup window machinery (`popup::Place`, autoclose, Esc) with a generic `Content` that shows the widget's popup surface and forwards keys. The current per-popup `Content` impls are removed once they are ported to scripts.
- **Desktop**: `[[desktop]]` config entries (widget, output, anchor, margin, size in cells) become supervised `desktop@<output>` components. Each is a `Layer::Bottom` surface hosting a widget surface.
- **Launcher**: widgets that `provide = ["launcher"]` get a `Query` on every keystroke. Results are merged into the launcher list, with prefixes such as `=` for the calculator. A provider that is slower than 150 ms has its results appended when they arrive. App search moves out of `launcher.rs` into the bundled `apps` provider.

## 7. Config, CLI, IPC

```toml
[bar]
left = ["launcher", "workspaces", "windows"]
right = ["weather", "volume", "network", "clock"]   # every name is a widget

[widgets.clock]
format = "%H:%M"            # params, replacing bar.clock_format / bar.title_width

[widgets.weather]
city = "Paris"

[widgets.cpu]
script = "~/code/cpu.rs"    # explicit path

[[desktop]]
widget = "sysmon"
output = "DP-1"
anchor = "top-right"
size = [30, 8]
```

- CLI: `rashell widget new <name>` (writes a template to the config dir), `rashell widget build <name|file>` (prints compiler output), `rashell widget run <file>` (a preview window hosting all of the widget's surfaces, rebuilt on save; this is the authoring loop), and `rashell widget list`.
- IPC: `widget list|status|restart|log|send`, added to `Daemon::handle` and `COMMANDS`.
- `rashell doctor` checks for `cargo` and that the SDK path and cache dir are writable.
- Security, stated plainly in the docs: widgets are native code running as the user. Process isolation protects against crashes, not malice, and there is no sandbox (a permissions registry stays in TODO §16). Widgets never run on the lock screen.

## 8. Bundled scripts (`widgets/`)

- **Ports of today's modules**: `launcher` (button), `workspaces`, `windows`, `clock` (with the calendar popup), `player`, `clipboard`, `bluetooth`, `network`, `volume`, `notifications`, `power`, each with its popup. The `apps` launcher provider is ported too.
- **New**: `command` (polls or streams a shell command, the waybar `custom` equivalent from TODO §5), `sysmon` (CPU and memory sparkline from `/proc`, as a desktop widget), `weather` (open-meteo, from TODO §17), `calc` (a launcher provider), and `template.rs` (what `widget new` copies).

---

## Phases

0. **Design doc and ADR.** Write `docs/design/widgets.md` (this file, with the open questions below) and `docs/decisions/0005-widget-scripts.md`. Tick nothing yet. Then review with the user.
1. **Core pipeline, end to end on the bar.**
   - Turn the repo into a workspace and build the SDK: `RashellWidget`, `Ctx`, `Ui`, proto, and the `Compositor`, `Shell` and `Outputs` topics.
   - Write `script.rs`, `host.rs` and the bar slot surface.
   - Add `rashell widget new|build|run`.
   - Port `clock`, `workspaces`, `windows` and `launcher`. Add `command`.
2. **Popups and the full state/action API.** Port volume, network, bluetooth, player, clipboard, notifications and power together with their popups. Delete `popup/*` content and the `Module` enum.
3. **Desktop widgets.** Add `[[desktop]]`, `desktop@<output>` and `sysmon`.
4. **Launcher providers.** Add the `apps` and `calc` providers.
5. **Packaging and extras.**
   - Nix builds `rashell-bundled` and installs the SDK source and scripts to `share/rashell`.
   - Images over memfd: the widget sends pixels and the host registers them with raclettui's `widgets::image`.
   - Mark `weather` done in the TODO.

### Phase 1 files
- New:
  - `Cargo.toml` becomes a workspace.
  - `crates/rashell-widget/**`, `crates/rashell-bundled/Cargo.toml`.
  - `widgets/{clock,workspaces,windows,launcher,command,template}.rs`.
  - `src/widgets/{mod,script,host,state,surface}.rs`.
- Changed:
  - `src/bar.rs`: slots instead of `Module`.
  - `src/daemon.rs`: widget host component, IPC commands and `COMMANDS`.
  - `src/main.rs`: the `widget` subcommand.
  - `src/config.rs`: `[widgets.*]` and `script`.
  - `src/doctor.rs`.
  - `config.example.toml`, `README.md`, `docs/ARCHITECTURE.md`, `TODO.md` (§16, §5), the Nix modules if config keys change.
- Reuse:
  - `daemon::supervise` backoff.
  - `ui::Hitboxes`, moved into the SDK, and `popup::Draw` helpers.
  - `compositor::*` actions, `bus::Watch`/`Command`.
  - The config watcher pattern for script mtimes.
  - `log::*` macros.

## Decided

- **Bar slot width**: the widget asks through `size()`, and an optional
  `max_width` under `[widgets.<name>]` caps it. Neither can exceed the room
  left in the bar.
- **Config reload**: changed params are sent live as `Event::Params`, so the
  widget keeps its process and state. It only restarts when its script path
  changes.
- **`Ui` helpers**: `button`, `row`, `text`, `dim` and the hover styles are
  part of the stable API. They follow the shell theme and keep their
  signatures within an API major version.
