# rashell

A terminal-themed Wayland shell for [niri], drawn entirely with [ratatui]
widgets through [raclettui].

- **bar**: workspaces, windows, clock with a calendar, system monitor,
  media player, clipboard history, bluetooth, VPN status, network, volume,
  notification center, control center and power menu
- **notification daemon** with action buttons, markup, pictures, grouping,
  inline replies, sounds, per-app rules, quiet hours and a saved history
- **launcher** for desktop applications, with fuzzy search and usage ranking
- **wallpapers**: 14 built-in ASCII art scenes, most of them animated
- **lock screen** using `ext-session-lock-v1`, on every output
- **dock** of the workspace's windows at the bottom edge, and **notes** on
  the desktop
- **daemon** with a control socket (`rashell msg`), per-output bars and
  wallpapers that follow monitors being plugged in, configuration reloaded
  on change, and components restarted when they fail

Workspaces and windows need niri; on other compositors with layer shell
the rest works and those modules stay empty.

## Install

With Nix:

```sh
nix run github:ishrut/rashell             # or `nix build`, `nix develop`
```

### Home Manager

Add the flake to your inputs:

```nix
inputs.rashell.url = "github:ishrut/rashell";
```

and import its module (config in `~/.config/rashell`):

```nix
{ inputs, pkgs, ... }: {
  imports = [ inputs.rashell.homeModules.default ];

  programs.rashell = {
    enable = true;
    systemd.enable = true;       # or spawn-at-startup "rashell" in niri
    settings = {
      icons = "nerd";
      font = "${pkgs.nerd-fonts.jetbrains-mono}/share/fonts/truetype/NerdFonts/JetBrainsMono/JetBrainsMonoNerdFontMono-Regular.ttf";
      wallpaper.name = "nixos";
      bar.position = "bottom";
      theme.accent = "#7ebae4";
    };
    wallpapers = {
      hello = "hello from home manager";   # ASCII art, hello.txt
      beach = ./beach.jpg;                 # a picture, beach.jpg
    };
  };
}
```

- `settings` takes the keys of `config.example.toml`. After
  `home-manager switch` a running rashell reloads the new file by itself.
- rashell is built with your nixpkgs, so it uses the same Vulkan loader
  and glibc as your GPU drivers. It needs Rust 1.92 or newer; on an older
  nixpkgs, set `package = inputs.rashell.packages.${pkgs.stdenv.hostPlatform.system}.default;`
  to use the one built with rashell's own nixpkgs.
- `systemd.enable` runs rashell as a user service of
  `wayland.systemd.target` (`graphical-session.target`, which niri starts
  when launched through `niri-session`; `systemd.target` changes it), and
  a switch that upgrades rashell restarts it. Leave it off when niri starts
  rashell with `spawn-at-startup`, otherwise it runs twice.
- With [niri-flake], key bindings go in `programs.niri.settings.binds`,
  e.g. `"Mod+D".action.spawn = [ "rashell" "launcher" ];`.

### NixOS

`nixosModules.default` takes the same `package`, `settings` (written to
`/etc/xdg/rashell/config.toml`, below each user's own file) and
`systemd` options. An overlay is available as `overlays.default`,
providing `pkgs.rashell`.

### Cargo

With cargo, you need `libwayland-client`, `libxkbcommon` and a Vulkan
driver (with `libvulkan` loadable):

```sh
cargo install --path .
```

## Usage

```
rashell                       the daemon: bars, wallpapers, notifications
rashell bar | notifyd         a daemon running a single component
rashell wallpaper [name]      a daemon running only the wallpapers
rashell wallpaper list        list the wallpapers
rashell wallpaper set <name>  switch the wallpaper
rashell wallpaper next|prev   cycle through them
rashell launcher              open the launcher, or close it when open
rashell popup <widget>        toggle a widget's popup (clock, player, clipboard,
                              bluetooth, network, volume, notifications, power)
rashell lock                  lock the session
rashell msg <command>         control the daemon, `rashell msg help`
rashell widget list|run <name>     widgets, see below
rashell doctor                check what rashell needs
```

`launcher`, `popup` and `wallpaper set` go through the running daemon, and
work on their own when there is none.

### Daemon and `rashell msg`

The daemon listens on `$XDG_RUNTIME_DIR/rashell-$WAYLAND_DISPLAY.sock`.
`rashell msg` sends it a command and prints the answer (`--json` for raw
JSON):

```
rashell msg status                     components, restarts and failures
rashell msg outputs
rashell msg reload                     reload the configuration now
rashell msg wallpaper set fire
rashell msg launcher toggle|open|close
rashell msg popup volume
rashell msg notifications dnd toggle
rashell msg notifications dnd until 07:00      (or: dnd for 30)
rashell msg notifications invoke-last          run the latest one's default action
rashell msg notifications dismiss-last
rashell msg toast "build finished"             an on-screen message (`volume 40%` shows "volume" and a level)
rashell msg theme palette nord | mode dark | reset   a theme chosen in the shell, over `[theme]` until reset
rashell msg volume up|down [5%] | set 40% | mute   the default output, for media keys (`mic` for the input)
rashell msg brightness up|down [5%] | set 40%      every display: backlight or DDC/CI
rashell msg dim 30%                            dim below the lowest brightness (0 to undo)
rashell msg widget list|restart|log <name>
rashell msg lock
rashell msg quit
```

The protocol is one JSON line each way, `{"args": ["wallpaper", "next"]}`
answered by `{"ok": true, "result": "fire"}`, so scripts can talk to the
socket directly.

Bars and wallpapers run once per output. The configuration file is
watched: on a change every component restarts with the new settings, and an
invalid file is reported and ignored. A component that fails is restarted,
and given up after 5 failures within a minute (see `rashell msg status`).
Set `RASHELL_LOG=debug` for more logging.

Example niri configuration:

```kdl
spawn-at-startup "rashell"

binds {
    Mod+D { spawn "rashell" "launcher"; }
    Mod+V { spawn "rashell" "popup" "clipboard"; }
    Mod+Escape { spawn "rashell" "popup" "power"; }
    Mod+Alt+L { spawn "rashell" "lock"; }
    Mod+Shift+W { spawn "rashell" "wallpaper" "next"; }
}
```

### Bar

The names in `left`, `center` and `right` are widgets (see
[Widgets](#widgets)). The bundled ones:

| Widget | Left click | Right click | Scroll |
|---|---|---|---|
| launcher | open the launcher | | |
| workspaces | focus | | switch workspace |
| windows | focus | | |
| clock | calendar | | |
| player | player: seek, controls, players | play/pause | next/previous |
| clipboard | history, filter, remove | | |
| bluetooth | devices: connect, scan for nearby ones (pair and connect), trust, forget | power | |
| network | devices, wifi (with 802.1X), VPNs, hotspot | | |
| volume | mixer: output, mic, devices, applications | mute | volume |
| notifications | notification center, timed do not disturb | do not disturb | |
| power | lock, monitors off, suspend, log out, reboot, shut down | | |
| control | the control center: quick settings, sliders and tabs | | |
| notes | an editor for the notes it shows (desktop) | | |
| vpn | (status only: a closed padlock through a VPN, open otherwise) | | |
| sysmon | a dashboard like `bottom`: CPU and cores, memory, GPU, temperatures, network, disks, processes | | |

Bars can sit on any edge (`position = "left"` makes a vertical bar), and
`[[bars]]` adds more of them, each limited to some `outputs`. `style`
sets them off as `flat`, `segmented`, `pills` or `frame`, and `border`
draws lines on some sides (`border = ["bottom", "left", "right"]`);
`bg_alpha` sets how see-through they are. When a bar is full, the center
(the clock) keeps its place and the left side shortens. `floating`,
`auto_hide` and `peek` (widgets showing only their icon until hovered)
are switches. `screen_corners = 16` rounds the corners of the screen
below the bars, in the bar's color. Any widget's clicks and scrolls can be replaced in
`[widgets.<name>]` with `on_click = "foot -e htop"` and the like.

Popups close with Esc, another click on their widget, or when the pointer
leaves them for `popup_autoclose_ms`. `rashell popup <widget>` opens a
widget's popup from a key binding.

### Widgets

Widgets are part of rashell's source: each is a module in `src/widgets/`
(launcher providers in `src/launcher/providers/`), and each runs on its own
thread, so a widget that crashes only blanks its slot for a moment and
restarts. To change one or add your own, edit the source and rebuild:
[Development](#development) says where everything is and how to add a widget.

```sh
rashell widget list                     # every widget, and your instances of them
rashell widget run sysmon               # a window showing one widget
rashell msg widget log sysmon           # its log and last error
```

`[widgets.<name>]` in `config.toml` sets a widget's params; changed params
reach a running widget without restarting it. `widget = "<other>"` makes
an instance of another widget, e.g. a second notes panel:

```toml
[widgets.todo]
widget = "notes"
title = "todo"
```

### Notifications

`rashell notifyd` (part of `rashell start`) shows notifications as cards
in the top right corner, one per application while `group` is on. Bodies
keep their italic, underline and links, and bold text shows brighter; pictures sent with them, or
the application's icon, show beside the text. A click runs the default
action, a right click dismisses (a whole group), a middle click dismisses
everything, and applications that offer it get a reply field.

`sounds = true` plays the freedesktop sound theme (`sound_theme`).
`quiet_hours = ["22:00", "07:00"]` silences the night.
`[[notifications.rules]]` mute an application, or change its urgency,
timeout or sound. The history survives restarts (`persist`).

The `notifications` widget's popup is the notification center: grouped by
application, with keys for everything (see `rashell widget list`).

### Power

Keep awake (the control center's toggle) holds off idling until turned
off, and stays on across restarts.
`rashell msg dim 30%` dims below the screen's lowest brightness. The
power popup offers hibernation when the system supports it, and counts
down before logging out, rebooting or shutting down.

### Media

The `player` popup shows the album art (the picture itself by default,
`art = "blocks"` for half-blocks), and lets you pick between players with
1–9.

### On-screen displays

Volume, microphone, brightness, caps lock, keyboard layout and power
profile changes show briefly at the right edge (`[osd] position`), however
they were made, media keys included. Scripts show their own with
`rashell msg toast <text>`.

### Control center

The `control` widget is a button that opens the control center: quick
toggles (wifi, bluetooth, silence, night light, keep awake, dark mode,
power profile), volume, microphone and brightness sliders, what plays and
the next events, and tabs for audio devices and per-app streams, a
neofetch-style summary of the system (`fetch`), the theme (dark or
light, and every palette with its colors), the wallpaper
(previous, next, the picker; a folder of pictures you type in, shown as
previews to choose from; the scenes), bluetooth pairing, the
weather forecast,
and batteries with their health. `tabs` picks and orders them. `sidebar = "right"`
makes it a full-height side panel; `rashell popup control` opens it
from a key binding.

### Launcher

The launcher searches what its providers return, in the order of
`[launcher] providers`:

| Provider | Prefix | What |
|---|---|---|
| apps | | applications, ranked by use; Tab for desktop actions and pinning |
| calc | `=` (or just type arithmetic) | a calculator, Enter copies the result |
| power | | session actions: type `reboot`, `lock`, … |
| windows | `@` | open windows, Enter focuses one |
| clipboard | `#` | the clipboard history |
| files | `/` | files under your home |
| web | `?` | a web search; `?w rust` uses the `w` engine |
| run | `>` | a shell command, with the history of commands run |

The input line takes readline keys (Ctrl+A/E/B/F/W/U/K/Y/T, Alt+B/F/D).
Tab, or a right click, shows what else an item can do. `layout` is
`list`, `grid` (large icons) or `spotlight` (a small search box).
`[widgets.<name>] prefix = "…"` changes a provider's prefix.

Your own lists need no code: an instance of the `list` widget runs a
command and offers its lines.

```toml
[widgets.projects]
widget = "list"
prefix = "p "
command = "ls ~/code"
exec = "foot -D ~/code/{}"     # {} is the chosen line

[launcher]
providers = ["apps", "projects", "calc"]
```

Providers are widgets too, in `src/launcher/providers/`: a `launcher`
prefix in their `META` and `query` and `activate` methods.

### Dock

With `[dock] enabled = true`, touching the bottom edge of a monitor brings
up a dock with the windows of its workspace as large icons, a line under
the focused one. A click focuses a window; the dock folds away once the
pointer leaves it (`autoclose_ms`). `trigger` is the height of the strip
along the edge that brings it up, in pixels.

### Desktop widgets

Any widget can also sit on the desktop, below the windows:

```toml
[[desktop]]
widget = "sysmon"          # the same dashboard: CPU, memory, GPU, temperatures, network, disks, processes
anchor = "bottom-right"
size = [44, 12]            # cells
```

`notes` shows notes you write: click the panel to open an editor (the
desktop gets no keyboard, the editor does), Esc to close. They're saved
as you type to `~/.local/state/rashell/widgets/notes/notes.txt` (or
`file = "…"`), so they survive reboots, and edits made to that file
elsewhere show up.

See `config.example.toml` for every key. `rashell desktop` runs only the
desktop widgets.

### Wallpapers

Animations pause while the compositor hides the wallpaper (covered by
fullscreen windows, outputs off).

`matrix`, `starfield`, `fire`, `plasma`, `life`, `pipes`, `aquarium`,
`city`, `peaks`, `waves`, `bars` and `raclette` are animated, `ferris`, `logo` and
`nixos` are static. Text files in `~/.config/rashell/wallpapers/*.txt` show up as
extra static wallpapers, and so do pictures there (PNG, JPEG, SVG).
`rashell wallpaper set ~/Pictures/beach.jpg` shows any picture, cropped to
fill the screen.

Scenes follow the shell: `city`, `peaks` and `waves` follow daylight (by
the sun at your `[location]`); `peaks`, `city` and `starfield` slide with
the workspace you switch to; `bars` shows what plays; a click on the
desktop drops a glider in `life` and blows bubbles in `aquarium`, whose
fish swim away from the pointer. `[wallpaper.params.<scene>]` tunes them
(`speed`, `gain`).

`[wallpaper] slideshow` rotates through wallpapers (names, pictures,
folders of pictures) every `interval` seconds, in order or shuffled, and
waits while the screen is locked or a window is fullscreen. `dark` and
`light` pick the wallpaper whenever the theme switches modes.

Switching wallpapers plays a transition made of cells (`transition`):
`dissolve`, `wipe` with a bright edge, `melt` dripping down column by
column, `scramble` through random glyphs, `crt` collapsing into a line,
or a `random` one each time.

Any widget with a `desktop` surface can be the wallpaper:
`rashell wallpaper set widget:clock`. A widget with a `desktop` surface draws the whole screen and gets the desktop's
clicks and pointer. Widgets never run on the lock screen.

`rashell wallpaper pick` (or the control center's picker) opens a picker where
every wallpaper plays live in its tile; Enter or a click applies it.

### Administrator prompts (polkit)

When a program needs administrator rights through polkit (`pkexec`,
disk tools, system settings), rashell asks for the password, but only
while no other polkit agent is registered for the session; it retries
while one is. The password goes straight to polkit's own helper, which
checks it with PAM and answers polkit: rashell never decides, logs or
keeps it. `[polkit] enabled = false` turns it off.

### Calendar

`[calendar] calendars` lists `.ics` files or folders of them, such as
what vdirsyncer keeps in sync with Nextcloud, Fastmail or Google, and
`khal = true` adds khal's events. Repeating events (`BYDAY` rules like
"the second Tuesday", minus cancelled occurrences) are expanded. The
clock's calendar marks days with events and lists the next ones; the
control center's home tab shows the next three; widgets read the
`Calendar` topic.
rashell only reads calendars; sync and editing stay with vdirsyncer and
khal.

### Location

`[location]` says where you are, once, for the control center's
forecast and the daylight of the wallpaper scenes. A `city` is looked up once with
open-meteo's geocoding and remembered; `latitude` and `longitude` need no
lookup. There is no automatic location.

### Theme

`[theme] palette` picks one of the built-in palettes (gruvbox,
catppuccin, nord, tokyo night, rosé pine, dracula, kanagawa, everforest,
solarized, one), or `wallpaper` for colors taken from the wallpaper,
picture or scene. Any color can be replaced on its own. `mode` is `dark`
or `light`; the control center's dark toggle overrides it until the next
start, and `gnome = true` sets GNOME's `color-scheme` to follow. `borders`
draws boxes `rounded`, `plain`, `double`, `thick` or in `ascii`. The
control center's theme tab chooses a palette and mode over `[theme]`.

### Lock screen

The lock screen uses the session lock protocol, so if rashell crashes the
session stays locked rather than unlocked. It covers every output, also
the ones plugged in while locked. Passwords are checked with the
setuid `unix_chkpwd` helper of `pam_unix`. It works on NixOS and most
distributions without configuring a PAM service, but bypasses the rest of
the PAM stack (fingerprint, LDAP, `faillock`). `rashell lock` refuses to
lock when the helper is missing.

The lock has a starry background of its own. `[lock] scene` can put a
built-in scene there instead, or your wallpaper (`"wallpaper"`, when it is a
built-in scene or a picture; widget wallpapers never run there). It fades in and out.
Each key press makes the box glow, a wrong password shakes it, and caps
lock is pointed out. `layout` arranges it (`center`, `corner`, `split`,
`minimal`), and a line shows the battery, whether something plays
(never the title: apps choose it), waiting notifications and the keyboard
layout, all read locally. `rashell lock
--off` also turns the screens off; `screens_off_after` does it after a
pause. It also locks before the machine sleeps and on `loginctl
lock-session` (`before_sleep = false` turns that off).

If you ever cannot unlock, switch to a TTY and run
`pkill -USR1 -f 'rashell lock'`.

## Configuration

`~/.config/rashell/config.toml`, falling back to
`$XDG_CONFIG_DIRS/rashell/config.toml` (`/etc/xdg`), see [config.example.toml](config.example.toml)
for every option, including the theme. Changes apply while running.

Outputs can be configured on their own, by connector name:

```toml
[output.HDMI-A-1]
bar = false          # no bar on this output
wallpaper = "fire"   # this wallpaper instead of the selected one, "none" for none
```

## Runtime dependencies

| Feature | Uses |
|---|---|
| workspaces, windows, launching | niri IPC |
| volume | PipeWire (libpipewire) |
| network | NetworkManager over D-Bus |
| bluetooth | BlueZ over D-Bus |
| player | MPRIS over D-Bus |
| clipboard | `wlr-data-control` (built in, history kept in memory) |
| power | `systemctl` |
| batteries, power profile (control center) | UPower, power-profiles-daemon over D-Bus |
| brightness (control center, brightness keys) | backlight through logind, `ddcutil` for external monitors |
| weather (control center) | `curl` and open-meteo.com |

Missing services simply hide their widget.

## Limitations

- Workspaces and windows are only implemented for niri.
- Another notification daemon (mako, dunst, a shell's built-in one) must be
  stopped for rashell's notifications to work: rashell does not take the
  name from it, and gives up after a few attempts (`rashell doctor` tells
  who owns it).

## Development

rashell is one program in one crate: to change what it does, change its
source and rebuild.

```sh
nix develop -c cargo build --release
nix develop -c cargo test
nix develop -c cargo clippy --all-targets
RASHELL_PREVIEW_DIR=/tmp/out nix develop -c cargo test scenes_render_at_any_size   # PPM previews of the wallpapers

rashell msg quit && rashell &            # the Home Manager wrapper runs target/release
rashell widget run clock                 # one widget in a window
rashell msg widget list                  # the widget threads and their state
rashell msg widget log clock             # a widget's log and last error
```

To work on raclettui at the same time, point rashell at a local checkout
without committing it, e.g. in `.cargo/config.toml` (ignored by git):

```toml
[patch.crates-io]
raclettui = { path = "../raclettui" }
```

To try it without touching your setup, point `XDG_CONFIG_HOME` and
`XDG_STATE_HOME` at a scratch directory. Outside the dev shell the bare
binary can't load Vulkan, so run it as `nix develop -c ./target/release/rashell …`.

### Where to change…

| I want to change… | Open |
| --- | --- |
| a bar widget (clock, volume, sysmon, …) | `src/widgets/<name>.rs` |
| the control center | `src/widgets/control/`: `mod.rs` (tabs, clicks, keys), one file per tab (`home.rs`, `theme.rs`, …) |
| the look of popups (rows, headings, hints) | `src/widgets/kit/ui.rs`, see [UI style](#ui-style) |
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

### Adding a widget

1. Write `src/widgets/<name>.rs`, starting from a small one such as
   `text.rs`:
   - `pub const META: Meta` with its name, surfaces (`"bar"`, `"popup"`,
     `"desktop"`), `launcher: None` (or a prefix for a launcher provider)
     and its params defaults as TOML;
   - a `pub struct` implementing `RashellWidget`: `new` (read params,
     subscribe, start timers), `update` (events), `size` and `render`.
2. List it in `src/widgets/mod.rs`: `pub mod <name>;` and an `Entry` in
   `WIDGETS`.
3. Test that it draws at any size, including 0×0:
   ```rust
   #[test]
   fn draws_at_any_size() {
       crate::widgets::kit::testing::Harness::<MyWidget>::new("{}").assert_any_size();
   }
   ```
4. Put its name in the bar (`right = [..., "<name>"]`), rebuild, and see it
   alone with `rashell widget run <name>`.

A widget reads state with `ctx.state::<Audio>()` after
`ctx.subscribe::<Audio>()` in `new`; the shell pushes a new value whenever
the service behind it changes (`Topics::get` in `src/widgets/state.rs`
builds it from `src/services/`). It changes things with
`ctx.act(AudioAction::SetVolume(…))`, which runs on the widget's own
thread in `act` in `src/widgets/state.rs`, so a slow action delays only
that widget.

### UI style

One look for every popup, panel and the control center. The helpers in
`src/widgets/kit/ui.rs` draw each piece, so widgets don't style them by hand.

- **Popup titles**: the widget's icon and a capitalized name in the
  border, in the accent color: `╭─ 󰐥 Power ───╮`.
- **Section headings** (`Ui::heading`): an accent icon, the name, and a
  rule in the border color to the edge: ` 󰂯 Devices ─────────`.
- **List rows** (`Ui::item`): an icon column colored by meaning, the label,
  and a dim detail right-aligned. One highlight across the row: the
  pointer's while it is on the surface, the keyboard selection otherwise.
  The icon gets two cells, as Nerd Font glyphs draw wider than one.
- **Buttons** (`Ui::button`): chips with rounded ends in the Nerd set, an
  icon before the label where one fits, filled with the accent when on.
- **Key hints** (`Ui::hints`): keys drawn as small chips, their actions dim
  beside them: ` ⏎ connect  s scan`.
- **Empty states** (`Ui::empty`): a dim icon and a short sentence, centered.
- **No bold text** anywhere: it smears Nerd Font glyphs. Emphasis comes
  from color only.
- **Colors** come from the theme, never hardcoded (except in art and scenes
  colorful on purpose). Icons are accent by default; green means on or
  connected, yellow busy, red errors and actions that can't be undone.
  Secondary text is `theme.dim`.
- **Icons** come from `Icons` (`src/widgets/kit/icons.rs`) in all three
  sets, so `icons = "ascii"` and `"unicode"` keep working.

Every drawing function must handle any `Rect`, including 0×0 and 1×1.

### Architecture

**Processes.** `rashell` is one program with subcommands (`src/main.rs`).

- **The daemon** (`rashell`, `rashell start`; `src/core/daemon.rs`) runs
  the long-lived components, each on its own thread under a supervisor:
  `bar@<output>`, `wallpaper@<output>`, `desktop@<output>` and
  `dock@<output>` once per output, and a single `notifyd`. `rashell bar`,
  `rashell notifyd` and `rashell wallpaper` run the same daemon with only
  that component.
- **Widgets** run on their own threads inside the daemon. The widget host
  (`src/widgets/host.rs`) starts one thread per widget instance when a bar
  slot, popup or desktop panel needs it, and stops it 30 s after its last
  surface closed. A panicking widget restarts with a backoff; a hung one
  keeps its last frame and is marked not responding after 5 s.
- **Short-lived UI** (launcher, popups) runs as threads of the daemon,
  opened by `Command`s from the bar or the control socket.
  `rashell launcher` and `rashell popup <name>` forward to the daemon and
  run on their own when there is none.
- **The lock** (`rashell lock`) is always its own process, even when the
  daemon asks for it, so a bug elsewhere can't take it down and a failure
  after locking leaves the session locked.
- A crash no thread can contain (a segfault in a C library) ends the
  daemon; niri or systemd restart it.

**Daemon internals.** Everything meets on the `Bus` (`src/core/bus.rs`):
the configuration and the outputs as `Watch<T>` values (a value plus a
version counter, checked with one atomic load per frame), the stopping
flag, and a `Command` sender to the daemon's main loop.

- A config watcher checks the file's mtime every second; an outputs thread
  keeps its own Wayland connection and follows `wl_output` names.
- `Lifetime::over()` is true when the daemon stops or the configuration
  changed. Components return `Ok(())` then, and the supervisor
  (`daemon::supervise`) restarts them with the new configuration if they
  are still wanted. It also catches errors and panics, restarts with a
  delay of 1, 2, 4, then 8 s, and gives up after 5 failures in 60 s.
- `Daemon::reconcile` starts the missing instances whenever the outputs or
  the configuration change.
- notifyd is the exception: it keeps its D-Bus name and notifications and
  re-reads the configuration in place.
- The control socket checks the peer's uid with `SO_PEERCRED`; a stale
  socket file is replaced, and a live one makes a second daemon refuse to
  start.

**Modules.**

| Path | Role |
| --- | --- |
| `main.rs` | CLI dispatch, IPC forwarding with local fallbacks |
| `core/` | `daemon` (supervisor, per-output reconciliation, IPC commands), `bus`, `ipc`, `log`, `config` (`Config`, `[output.<name>]`, XDG helpers), `outputs`, `dbus` (the one system and session connection everything shares) |
| `bar.rs` | The bar of one output: widget slots laid out left/center/right, borders, auto-hide |
| `popup/` | The window of a widget's popup surface |
| `desktop.rs` | `[[desktop]]` panels: widget surfaces below the windows |
| `dock.rs` | The strip along the bottom edge that reveals the `dock` widget's window |
| `widgets/` | The widgets (one file each, `control/` one file per tab), the toolkit (`kit/`), the host and the state they read (`state.rs`) |
| `launcher/` | The launcher window; `providers/` the widgets that only answer queries; `edit.rs` the readline line |
| `services/` | The system's state: PipeWire, NetworkManager, BlueZ, MPRIS, UPower, brightness, clipboard, calendar…, in a shared `Status` that wakes waiters on change |
| `compositor/` | The `Backend` trait and the niri backend |
| `wallpaper/` | Scenes, ASCII art, pictures, widget wallpapers, transitions, slideshow, picker |
| `lock/` | `auth.rs` (password, `unix_chkpwd`), `view.rs` (drawing), `mod.rs` (locking and its loop) |
| `theme/` | Palettes, dark/light, the choice made in the shell, palettes from the wallpaper |
| `notifyd/` | The notification daemon and its cards |
| `osd.rs`, `dim.rs`, `sleep.rs`, `polkit.rs`, `location.rs`, `images.rs`, `ui.rs`, `doctor.rs` | On-screen displays, dimming, locking before sleep, the polkit agent, location, image loading, window helpers, `rashell doctor` |

**Rendering.** Every surface is a ratatui cell grid drawn by
[raclettui] on Vulkan, which only renders the cells that changed, paced by
the compositor's frame callbacks. A component's loop is: draw, then
`Pointer::wait(events, timeout)`, which returns on input or when the
timeout passes. rashell uses raclettui's `set_output` to pick a monitor,
`cell_size()`, `EventReader::pointer_cell()`, `is_hidden()` to pause
animations, `lock::SessionLock`, `offscreen::Offscreen` (previews, tests,
`doctor`) and its native image widget, which draws pictures texel for
texel through placeholder cells. Backend features belong in raclettui
rather than workarounds here.

### Decisions

- **One crate, widgets are modules.** Widgets were briefly Rust scripts run
  as separate processes; that cost about 6,000 lines of SDK, compiler and
  protocol. Being easy to change by editing the source matters more than
  loading widgets at run time.
- **One supervising daemon with a JSON line control socket**, with the
  lock as its own process.
- **A compositor backend trait, niri only for now.** `Generic` hides the
  workspace and window modules elsewhere; other backends are a single file
  each once they can be tested.
- **raclettui from crates.io.** Features rashell needs go into raclettui
  and ship as a raclettui release.
- **Components degrade gracefully**: a missing service hides its module and
  never crashes the shell.
- **Lean dependencies**: D-Bus (zbus, blocking) or Wayland protocols over
  shelling out; the remaining `gsettings` and `ddcutil` calls are debt.

### Not done yet

- Compositor backends other than niri; several monitors are supported but
  only tested with one.
- Proper PAM for the lock (a service file, fingerprint, U2F keys).
- Wallpapers: span mode across monitors, layers and blend modes, cell
  shaders, any TUI program or video as a wallpaper.
- Dock: pinned apps, other edges, several docks. Desktop widgets: an edit
  mode to move them.
- Clipboard history that survives restarts, with image previews and pins.
- Screenshot annotation, killing processes from `sysmon`, hot corners, a
  keybind cheatsheet, hooks on events (theme, wallpaper, lock).
- A settings window, a first-run wizard, motion settings, localization.
- Packages beyond Nix, a man page, a greetd greeter.

## License

Licensed under either of [Apache License, Version 2.0](./LICENSE-APACHE) or
[MIT license](./LICENSE-MIT) at your option.

[niri]: https://github.com/YaLTeR/niri
[ratatui]: https://ratatui.rs
[raclettui]: https://github.com/ishrut/raclettui
[niri-flake]: https://github.com/sodiboo/niri-flake
