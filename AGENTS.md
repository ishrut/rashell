# rashell: guide for agents

rashell is a terminal-themed Wayland desktop shell for niri. Every surface
(bar, popups, launcher, notifications, wallpaper, lock) is a ratatui cell grid
rendered by **raclettui**, our own ratatui backend for wlr-layer-shell
(CPU or wgpu renderer). The goal is a full desktop shell comparable to
Noctalia, DankMaterialShell and Mandara.

## Where things are

- `TODO.md`: the feature roadmap. The user curates it, so ask before
  reordering it or removing items. Tick boxes when you finish something.
- `docs/ARCHITECTURE.md`: how the code is structured: daemon, bus, IPC,
  supervisor, compositor backends. **Read this before changing structure.**
- `docs/design/`: design docs for large features. Write or update one
  *before* implementing anything non-trivial, and get the user's go-ahead on
  the open questions.
- `docs/decisions/`: short ADRs for decisions that have been made.
- `docs/HACKING.md`: where to change what, and how to add a widget.
- rashell is **one crate** (decision 0006). `src/widgets/`: one module per
  widget, listed in `WIDGETS` (`src/widgets/mod.rs`); `src/widgets/kit/`:
  the toolkit they're written with; `src/widgets/host.rs`: runs each
  widget on its own thread. Launcher-only providers are in
  `src/launcher/providers/`. A new widget needs an entry in `WIDGETS` and a
  `draws_at_any_size` test using `crate::widgets::kit::testing::Harness`.
- `src/core/`: daemon, bus, IPC, log, config, outputs.
- `config.example.toml`: every config key. Keep it in sync with `src/core/config.rs`.
- `README.md`: user-facing docs. Update it when commands or config change.

## Build and test

`cargo` is **not on PATH** outside the dev shell. Use:

```sh
nix develop -c cargo build
nix develop -c cargo test
nix develop -c cargo clippy --all-targets
RASHELL_PREVIEW_DIR=/tmp/out nix develop -c cargo test scenes_render_at_any_size   # writes PPM previews of wallpapers
```

`nix build` builds the package.

Running the shell needs a live niri session:

```sh
rashell bar
rashell wallpaper <name>
rashell popup <name>
```

**Never test `rashell lock`** unless the user asks. If you lock, the session
stays locked. When asked to test it, background it and unlock with
`kill -USR1 <pid>` after a few seconds. If the locker dies while locked,
start a new `rashell lock` and signal that one.

## raclettui

- Source is at `../raclettui` (a sibling repo, also ours), and online at
  https://github.com/ishrut/raclettui. **Read `../raclettui/CHANGELOG.md`
  and `README.md` before touching UI code.**
- rashell uses a **path dependency** on `../raclettui`. Its `main` branch
  (merged from `rashell-foundations` in December 2026, not released yet) adds `set_output`/`outputs()`, `lock::SessionLock`,
  `offscreen::Offscreen`, `EventReader::pointer_cell`,
  `WindowBuilder::cell_size`, `WindowBuilder::set_click_through`,
  `WgpuWindow::is_hidden`/`is_closed` and the
  image widget `widgets::image` (feature `image`, see `docs/design/images.md`). See
  `docs/decisions/0001-raclettui-path-dependency.md`. `nix build` fails
  until rashell depends on a raclettui release again.
- The API of 0.5:
  - Crossterm-style events (`raclettui::event`), with mouse positions and
    `Resize` in **cells**.
  - `WindowBuilder::build()` with only the Vulkan backend, rendering only
    changed cells, paced by frame callbacks.
- When a feature needs backend support (another surface type, GPU cell
  compute), the fix belongs in raclettui. Propose it there instead of
  working around it in rashell.

## Running and testing live

- Outside the dev shell, the bare binary can't load Vulkan: run it as
  `nix develop -c ./target/release/rashell ...`.
- To test without touching the user's setup, point `XDG_CONFIG_HOME` and
  `XDG_STATE_HOME` at a scratch directory.
- `niri msg layers` shows which rashell surfaces exist
  (`rashell-bar`, `rashell-wallpaper`, `rashell-popup`, ...).
- Check whether another shell is running first (`pgrep -a`, and
  `busctl --user status org.freedesktop.Notifications`). Starting the
  daemon puts a bar and a wallpaper on the user's screen.
- `rashell doctor` checks the environment.

## Conventions

- Rust 2024 edition, rustfmt defaults, and wide lines are OK (match the
  existing style).
- Errors are returned as `Result<_, String>` at component boundaries. Log
  with `crate::log::{error,warn,info,debug}!`, not `eprintln!`. The thread
  name tags the line.
- Components are `fn(&daemon::Instance, ...) -> Result<(), String>`. Return
  `Ok(())` when `instance.life.over()`, and build windows with
  `instance.builder(...)` so they land on the right output.
- Compositor actions go through `crate::compositor`, never a specific
  backend.
- New control commands go in `Daemon::handle` and `COMMANDS`
  (`src/core/daemon.rs`).
- **Components degrade gracefully.** A missing service (no BlueZ, no
  NetworkManager) hides its module and never crashes the shell.
- Every drawing function must handle any `Rect`, including 0x0 and 1x1.
  There are tests for this (`scenes_render_at_any_size`,
  `lock_screen_draws_at_any_size`), so follow that pattern for new widgets.
- Keep dependencies lean. Prefer D-Bus (zbus, blocking API) or Wayland
  protocols over shelling out. Existing shell-outs (`gsettings`, `ddcutil`) are tech debt.
- Theme colors come from `config::Theme`. Never hardcode colors except in
  art and scenes that are colorful on purpose.
- The lock screen is security-critical. Never let a code path unlock on
  error, never log or expose password contents, and keep untrusted content
  (external programs, scripts, network) off the lock.

## Workflow for a feature

1. Find it in `TODO.md`. If it is large, write `docs/design/<feature>.md`
   with options and open questions, and check with the user.
2. Record any decision that was made in `docs/decisions/NNNN-title.md`.
3. Implement it, add a size-robustness test for any new drawing code, and
   update `config.example.toml`, `README.md` and the Nix modules if config
   keys changed.
4. Tick the item in `TODO.md`.
