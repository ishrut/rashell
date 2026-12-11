# Hacking on rashell

rashell is one program: to change what it does, change its source and
rebuild (`nix develop -c cargo build --release`). This page says where
things are. `docs/ARCHITECTURE.md` explains how they fit together.

## Where to change…

| I want to change… | Open |
| --- | --- |
| a bar widget (clock, volume, sysmon, …) | `src/widgets/<name>.rs` |
| the control center | `src/widgets/control/`: `mod.rs` (tabs, clicks, keys), one file per tab (`home.rs`, `theme.rs`, …) |
| the look of popups (rows, headings, hints) | `docs/design/ui-style.md`, `src/widgets/kit/ui.rs` |
| a launcher provider (apps, calc, files, …) | `src/launcher/providers/<name>.rs` |
| the launcher window (search line, list, grid) | `src/launcher/mod.rs` |
| how the bar lays out its widgets, borders, auto-hide | `src/bar.rs` |
| the dock: when it shows and hides | `src/dock.rs`; its icons: `src/widgets/dock.rs` |
| a popup's window (border, placement, autoclose) | `src/popup/mod.rs` |
| a wallpaper scene | `src/wallpaper/scenes.rs` (animated), `art.rs` (ASCII art) |
| the lock screen's look | `src/lock/view.rs` |
| password checking | `src/lock/auth.rs` (security-critical: never log the password, never unlock on error) |
| notification cards | `src/notifyd/mod.rs` |
| on-screen displays (volume, brightness) | `src/osd.rs` |
| palettes, dark/light | `src/theme/` |
| what the system reports (audio, network, …) | `src/services/<name>.rs` |
| what a widget can read, and the actions it can take | `src/widgets/kit/api/` (types), `src/widgets/state.rs` (`Topics::get`, `act`) |
| compositor actions (workspaces, windows) | `src/compositor/` |
| a `rashell msg` command | `Daemon::handle` and `COMMANDS` in `src/core/daemon.rs` |
| a config key | `src/core/config.rs`, and `config.example.toml` |

## How a widget reaches the system

A widget reads state with `ctx.state::<Audio>()` after
`ctx.subscribe::<Audio>()` in `new`. The shell pushes a new value whenever
the service behind it changes: `Topics::get` in `src/widgets/state.rs`
builds it from `src/services/`.

A widget changes things with `ctx.act(AudioAction::SetVolume(…))`. That
runs on the widget's own thread, in `act` in `src/widgets/state.rs`, one
arm per action, calling the service (`services::audio`, `compositor`, …).
A slow action delays only that widget.

## Adding a widget

1. Write `src/widgets/<name>.rs`, starting from a small one such as
   `text.rs`:
   - `pub const META: Meta` with its name, surfaces (`"bar"`, `"popup"`,
     `"desktop"`), `launcher: None` (or a prefix for a launcher provider)
     and its params defaults as TOML;
   - a `pub struct` implementing `RashellWidget`: `new` (read params,
     subscribe, start timers), `update` (events), `size` and `render`.
2. List it in `src/widgets/mod.rs`: `pub mod <name>;` and an `Entry` in
   `WIDGETS`.
3. Test that it draws at any size:
   ```rust
   #[test]
   fn draws_at_any_size() {
       crate::widgets::kit::testing::Harness::<MyWidget>::new("{}").assert_any_size();
   }
   ```
4. Put its name in the bar (`right = [..., "<name>"]` in `config.toml`),
   rebuild, and see it alone with `rashell widget run <name>`.

Draw with the theme's colors (`ui.theme()`), never fixed ones, and handle
any size, including 0×0.

## Running what you changed

```sh
nix develop -c cargo build --release
rashell msg quit && rashell &            # the Home Manager wrapper runs target/release
rashell widget run clock                 # one widget in a window
rashell msg widget list                  # the widget threads and their state
rashell msg widget log clock             # a widget's log and last error
```
