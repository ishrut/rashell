# One crate, widgets as modules

Status: **accepted** (decision 0006), implemented on the
`single-crate` branch. Supersedes decision 0005 (widget scripts).

## Why

The widget system made rashell extensible without recompiling: each widget
is a Rust script, compiled by the shell, run as its own process, talking to
the shell over a socket. That flexibility costs a lot of code and a lot of
indirection:

| Part | Lines | Exists only because widgets are processes |
| --- | --- | --- |
| `crates/rashell-widget` (SDK) | ~3,900 | wire protocol (`proto.rs`), cell diffs (`cells.rs`), process runtime (`runtime.rs`), API versioning |
| `crates/rashell-bundled` + `widgets/*.rs` | ~10,400 (46 scripts) | a `[[bin]]` per widget, cargo/rashell headers in doc comments |
| `src/widgets/` | ~2,000 | the process host (1,150), script compiler (430), topic/action translation (490), preview |
| image ids between processes (`resolve_images` in the host) | ~150 | images can't cross the socket |

To change the clock today you edit `widgets/clock.rs`, which talks to the
shell through `ctx.state::<Calendar>()` and `ctx.act(...)`. Those go over
the wire to `src/widgets/state.rs`, which translates them into
`services::Status`, filled by `src/services/calendar.rs`. Four hops through
two crates.

The new rule: **rashell is one program.** To change what it does, you change
its source and rebuild. Widgets are ordinary modules with direct access to
the services.

## What stays the same

- Every feature: the bar and its widgets, popups, the control center, the
  launcher and its providers, desktop panels, widget wallpapers
  (`widget:big-clock`), notifications, OSD, lock, theming, IPC.
- `config.toml`: layout, widget params (`[widgets.clock] date = …`), theme
  and so on. Recompiling is for new behaviour, not for settings (see Q1).
- **Crash isolation**: one widget failing never takes the bar down (below).
- The lock screen stays its own process: it must survive anything else.
- raclettui stays a separate repository and dependency.

## Crash isolation without processes

Each widget instance runs on **its own thread**, as each runs in its own
process today:

```
bar thread                         widget thread (one per instance)
──────────                         ────────────────────────────────
draws the last frame of each  ◀──  frame: Arc<Mutex<Buffer>>
slot, never calls widget code      loop { wait for input/timer/state change
sends input ──────────────────────▶       catch_unwind(update, render) }
```

- **A panic** in `update` or `render` is caught with `catch_unwind`. The
  slot shows `⚠ clock`, and the widget restarts with the backoff the daemon
  uses (1, 2, 4, 8 s, giving up after 5 failures a minute, until the
  configuration changes). `rashell msg widget list` shows it.
- **A hang** (an endless loop, a blocking call) freezes only that thread.
  The bar keeps drawing the widget's last frame. A watchdog marks a widget
  that hasn't answered for 5 s as `⚠`. A thread can't be killed, so it
  leaks until the shell restarts, which is rare and visible.
- **Services** (PipeWire, NetworkManager, BlueZ, …) already run on their
  own threads. They get the same supervisor: a panicking service restarts,
  and its widgets show "unavailable" meanwhile.
- **What threads can't contain**: a segfault in a C library (PipeWire, the
  Vulkan driver) or an abort. That is true of the daemon today too. The
  answer is a tiny parent process: `rashell` starts the daemon as a child and
  restarts it if it dies abnormally, or niri or systemd do (Q3: they do).
  The lock is separate already.

## Proposed layout

```
src/
  main.rs                 the CLI: subcommands, IPC forwarding
  core/                   the plumbing, rarely touched
    daemon.rs             components per output, supervisor, IPC commands
    bus.rs  ipc.rs  log.rs  config.rs  outputs.rs
  ui/                     drawing helpers shared by everything
    window.rs             raclettui windows, input (today's ui.rs)
    kit.rs                segment, button, row, gauge, ellipsize (today's SDK Ui)
    theme.rs  icons.rs  images.rs
  services/               the state of the system, one file each
    audio.rs network.rs bluetooth.rs media.rs power.rs brightness.rs
    calendar.rs weather.rs location.rs tray.rs clipboard.rs …
  widgets/                ← where most changes happen
    mod.rs                the Widget trait, Ctx, Event, and THE LIST:
                          `"clock" => Box::new(clock::Clock::new(ctx))`
    runtime.rs            threads, catch_unwind, restarts, timers, frames
    testing.rs            the Harness for `draws_at_any_size` tests
    clock.rs  sysmon.rs  player.rs  volume.rs  workspaces.rs  …
    control/              the control center, a file per tab
      mod.rs home.rs audio.rs fetch.rs theme.rs wallpaper.rs network.rs …
  launcher/
    mod.rs                the window
    providers/            apps.rs calc.rs emoji.rs files.rs run.rs ssh.rs web.rs …
  bar.rs  popup.rs  desktop.rs  osd.rs  dim.rs  idle.rs  polkit.rs  profiles.rs
  notifications/          the daemon and its cards (today's notifyd/)
  wallpaper/              scenes, pictures, transitions, slideshow, picker
  lock/                   auth.rs (password, unix_chkpwd)  view.rs (drawing)
  theme/                  palettes, schedule, templates, looks
  compositor/             niri
```

`docs/HACKING.md` becomes the map: "to change the bar, open `src/bar.rs`;
to add a widget: one file in `src/widgets/`, one line in the list, a
`draws_at_any_size` test".

### How a widget looks

Almost the same as now, minus the headers and the wire:

```rust
// src/widgets/clock.rs
pub struct Clock { params: Params, date: String, time: String }

impl Widget for Clock {
    const SURFACES: &[Surface] = &[Surface::Bar, Surface::Popup];
    fn new(ctx: &mut Ctx) -> Self { … ctx.every(1s); … }
    fn update(&mut self, ctx: &mut Ctx, event: Event) -> Redraw { … }
    fn render(&mut self, ctx: &Ctx, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) { … }
}
```

Reading and changing the system go **straight to the services**:
`ctx.services.audio.default_sink()` and `ctx.services.audio.set_volume(…)`
replace `ctx.state::<Audio>()` and `ctx.act(AudioAction::SetVolume(…))`.
That removes the `Action`/`Reply` enums and the translation layer in
`state.rs`. A service keeps its state in a `Watch` on the bus, and a widget
that reads it wakes up when it changes. That replaces today's 50 ms polling
of every topic, which was the biggest idle cost in the benchmark.

Launcher providers become a small `Provider` trait (`query`, `activate`),
each running on its own thread with the same panic handling.

## What goes away

- `crates/` entirely (the workspace becomes one package).
- The wire protocol, cell diffs, API versions, `HostMsg`/`WidgetMsg`.
- Compiling scripts: `script.rs`, `~/.cache/rashell`, `~/.config/rashell/widgets`,
  `[widgets.x] script = "…"`, `RASHELL_SDK`, `RASHELL_WIDGETS_DIR`.
- CLI: `rashell widget new|build|run`. `rashell widget list` and
  `msg widget list|restart|log` stay, about threads now.
- Image ids handed between processes (widgets draw raclettui's
  placeholder images directly; decision 0004 itself stays, it is how
  raclettui draws images).
- Nix: the libexec widgets and the shipped SDK; `doctor`'s cargo, SDK
  and widget cache checks.
- Docs: `docs/design/widgets.md` (archived), the README's widget-writing
  section, CLAUDE.md's "a new bundled widget needs a `[[bin]]`".

`[widgets.<name>] widget = "command"` instances (several `command` widgets
with different params) stay, since they are configuration, not plugins.

## Plan

On a branch (`single-crate`), each step building, tested and running:

1. **Decision and docs**: ADR 0006 "Widgets are modules", superseding 0005.
2. **Fold the SDK into `src/`**: its kit (`Ui`, theme, icons, launcher
   items, desktop files, weather, sun, testing) becomes `src/ui/` and
   `src/widgets/`. The API types become the services' own types.
3. **In-process runtime**: `src/widgets/runtime.rs` runs widget threads
   with `catch_unwind`, restarts and a watchdog. It keeps today's `Ctx` API
   (`state`, `act`, `every`, popups, images) so widgets move over unchanged.
4. **Move the 46 widgets** from `widgets/*.rs` to `src/widgets/`, grouped
   (bar widgets, `control/` split per tab, `launcher/providers/`). Their
   `draws_at_any_size` tests come along.
5. **Delete** the process host, scripts, protocol, `crates/`, CLI and Nix
   parts listed above. Run the shell, compare with today.
6. **Simplify**: services publish `Watch`es, widgets call services directly
   (no `Action`/`state.rs`), no polling. This can be done widget by widget.
7. **Docs**: ARCHITECTURE.md, HACKING.md, README, CLAUDE.md, TODO.md
   (section 16 "Extensibility" changes meaning: see Q5).

Steps 2–5 are the bulk: mostly moving code, with the runtime as the only
new part (~400 lines replacing ~2,000). Step 6 touches every widget but is
mechanical and can wait.

## Trade-offs

- **For**: one place to read; jump-to-definition works from a widget to the
  service it uses; less code; less memory (12 widget processes → threads;
  today ~13 MB); no build step at run time; no polling.
- **Against**: adding a widget means rebuilding (≈35 s release, a few
  seconds incremental); a segfault or abort anywhere takes everything down
  (mitigated by the parent process); no third-party widgets without a fork.

## Answers

1. **Config file**: kept. `config.toml` stays for layout, params and theme.
2. **External commands**: kept: the `command` widget, the `list` provider
   and `rashell msg widget send`.
3. **Restarting after a crash**: niri or systemd restart the shell; no
   parent process.
4. **Preview**: kept, as a window showing one widget.
5. **TODO.md**: the plugin items of section 16 are removed.
6. **Step 6** (direct service calls, no polling): on the same branch,
   merged into `main` once everything works.

## The questions as asked

1. **Config file**: keep `config.toml` for layout, params and theme
   (recommended: rebuilding to move a bar widget would be painful), or put
   all of it in Rust (a `defaults.rs` to edit)?
2. **External-command escape hatches**: keep the `command` widget (a shell
   command's output in the bar), the `list` launcher provider (a command's
   lines), and `rashell msg widget send` (scripts pushing text into the
   bar)? They run programs, not plugins. Recommended: keep.
3. **The parent process** that restarts the daemon after a segfault or
   abort: add it (recommended, ~60 lines), or rely on niri/systemd?
4. **Previewing one widget** (`rashell widget run clock` today, a window
   showing one widget for development): keep as `rashell preview <widget>`,
   or drop?
5. **TODO.md section 16** (plugin system, plugin registry): remove those
   items, or rewrite them as "modules" items? It's your list, so I'll only
   change it as you say.
6. **Step 6** (direct service calls, no polling): do it in the same branch,
   or as follow-up work once the move has settled?

## As implemented

- Steps 1–5 and 7 as planned. The toolkit is `src/widgets/kit/` (not
  `src/ui/`), and `src/ui.rs` stays the window helpers.
- Step 6, in part: state is pushed when it changes (`Shared::wait_change`),
  with no polling between the shell and its widgets. Widgets still change
  things through `ctx.act(…)`, one `match` in `src/widgets/state.rs` away
  from the services: replacing its 128 call sites would mean fake services
  in every widget test, for one less hop. Open for the user to decide.
