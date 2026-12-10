# rashell

A terminal-themed Wayland shell for [niri], drawn entirely with [ratatui]
widgets through [raclettui].

- **bar**: workspaces, windows, clock with a calendar, media player,
  clipboard history, bluetooth, network, volume, notification center and
  power menu
- **notification daemon** with action buttons, markup, pictures, grouping,
  inline replies, sounds, per-app rules, quiet hours and a saved history
- **launcher** for desktop applications, with fuzzy search and usage ranking
- **wallpapers**: 14 built-in ASCII art scenes, most of them animated
- **lock screen** using `ext-session-lock-v1`, on every output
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

### NixOS / Home Manager module

Add the flake to your inputs:

```nix
inputs.rashell.url = "github:ishrut/rashell";
```

Then import the NixOS module (system wide config in `/etc/xdg/rashell`):

```nix
{ inputs, ... }: {
  imports = [ inputs.rashell.nixosModules.default ];

  programs.rashell = {
    enable = true;
    systemd.enable = true;       # or spawn-at-startup "rashell" in niri
    settings = {
      icons = "nerd";
      wallpaper.name = "nixos";
      widgets.apps.terminal = "foot";
    };
  };
}
```

or the Home Manager module (config in `~/.config/rashell`):

```nix
{ inputs, ... }: {
  imports = [ inputs.rashell.homeManagerModules.default ];

  programs.rashell = {
    enable = true;
    systemd.enable = true;
    settings = {
      wallpaper.name = "nixos";
      bar.position = "bottom";
      theme.accent = "#7ebae4";
    };
    # extra static wallpapers, ~/.config/rashell/wallpapers/<name>.txt
    wallpapers.hello = ''
      hello from home manager
    '';
  };
}
```

`settings` takes the same keys as `config.example.toml`. An overlay is
available as `overlays.default`, providing `pkgs.rashell`.

With `systemd.enable`, rashell runs as a user service bound to
`graphical-session.target`, which niri starts when launched through
`niri-session`. Leave it disabled when using `spawn-at-startup` instead,
otherwise rashell runs twice.

### Cargo

With cargo, you need `libwayland-client`, `libxkbcommon` and a Vulkan
driver (with `libvulkan` loadable):

```sh
cargo install --path .
```

During development rashell depends on raclettui as a path dependency
(`../raclettui`), so a checkout of raclettui must sit next to rashell, and
`nix build` only works again once rashell depends on a raclettui release.

## Usage

```
rashell                       the daemon: bars, wallpapers, notifications
rashell bar | notifyd         a daemon running a single component
rashell wallpaper [name]      a daemon running only the wallpapers
rashell wallpaper list        list the wallpapers
rashell wallpaper set <name>  switch the wallpaper
rashell wallpaper next|prev   cycle through them
rashell launcher              open the launcher, or close it when open
rashell dmenu [-p prompt]     pick a line of stdin, print it (a dmenu/fuzzel stand-in)
rashell popup <widget>        toggle a widget's popup (clock, player, clipboard,
                              bluetooth, network, volume, notifications, power)
rashell lock                  lock the session
rashell msg <command>         control the daemon, `rashell msg help`
rashell widget list|new|build|run   widgets, see below
rashell outputs               list the outputs (monitors)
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
rashell msg theme palette nord | mode auto | reset   a theme chosen in the shell, over `[theme]` until reset
rashell msg volume up|down [5%] | set 40% | mute   the default output, for media keys (`mic` for the input)
rashell msg brightness up|down [5%] | set 40%      every display: backlight or DDC/CI
rashell msg dim 30%                            dim below the lowest brightness (0 to undo)
rashell msg display apply docked               an output profile, kept only if confirmed
rashell msg widget list|restart|log <name>
rashell msg widget send <name> '<json>'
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
| command | `on_click` | | |
| player | player: seek, controls, players | play/pause | next/previous |
| clipboard | history, filter, remove | | |
| bluetooth | devices: connect, pair, trust, forget | power | |
| network | devices, wifi (with 802.1X), VPNs, hotspot | | |
| volume | mixer: output, mic, devices, applications | mute | volume |
| notifications | notification center, timed do not disturb | do not disturb | |
| power | lock, monitors off, suspend, log out, reboot, shut down | | |
| control | the control center: quick settings, sliders and tabs | | |
| lyrics | synced lyrics popup | | |
| tray | activate an item | its menu | scroll it |
| battery | batteries (peripherals too) and power profile | | |
| brightness | a slider per display | | brightness |
| keyboard | next layout | previous layout | layouts |
| power-profile | next profile | | next profile |
| weather | forecast | | |
| privacy | who uses the mic, camera or screen | | |
| caffeine | keep the session awake | | |
| night-light | toggle | | temperature |
| dark-mode | dark or light apps | | |
| screenshot | an area | the screen | (middle) a window |
| color-picker | pick and copy a color | forget it | |
| taskbar | focus a window, start a pinned app | | |
| pomodoro | start/pause | reset | minutes |
| vpn | VPN list | | |
| recorder | | | |
| visualizer | spectrum popup | | |
| window | | | |
| sysmon | a dashboard like `bottom`: CPU and cores, memory, GPU, temperatures, network, disks, processes | | |
| text, spacer | `on_click` | | |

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

Widgets are Rust scripts, in the spirit of
[rust-script](https://github.com/fornwall/rust-script): one `.rs` file
with its cargo dependencies in its doc comment. rashell compiles it, caches
the binary and runs it as its own process, so a crashing widget only blanks
its slot. The bundled widgets (`widgets/` in this repository) are prebuilt
with rashell. Your own go in `~/.config/rashell/widgets/<name>.rs` and need
`cargo`. They override a bundled widget of the same name.

```sh
rashell widget new weather              # ~/.config/rashell/widgets/weather.rs from a template
rashell widget run weather              # a window showing it, rebuilt when you save
rashell widget build weather            # compile it, showing the errors
rashell widget list                     # bundled, yours and configured ones
```

Then add its name to the bar. A script looks like this:

```rust
//! ```cargo
//! [dependencies]
//! chrono = "0.4"
//! ```
//!
//! ```rashell
//! name = "weather"
//! api = 1
//! [params]
//! city = "Paris"            # overridden by [widgets.weather] in config.toml
//! ```
use rashell_widget::prelude::*;

struct Weather { /* ... */ }

impl RashellWidget for Weather {
    type Message = ();
    fn new(ctx: &mut Ctx<Self>) -> Self { /* read params, subscribe, start timers */ }
    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw { /* state, clicks, timers */ }
    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) { /* width in the bar */ }
    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) { /* ratatui */ }
}

fn main() { rashell_widget::run::<Weather>() }
```

Widgets read the shell's state (workspaces, windows, outputs, the shell)
and ask it to act (focus, spawn, open the launcher or a popup) through the
`rashell-widget` SDK in `crates/rashell-widget`. Its docs (`cargo doc -p
rashell-widget --open`) and `widgets/template.rs` are the reference, and
`docs/design/widgets.md` describes the system. The bar's widgets above are
all scripts in `widgets/`; copy one to `~/.config/rashell/widgets/` to
change it. `command` shows the output of a shell command and can be used
several times:

```toml
[widgets.uptime]
widget = "command"
command = "uptime -p"
interval = 60          # seconds, 0 for commands that keep printing
on_click = "foot -e htop"
```

Changed params reach a running widget without restarting it. A changed
script is rebuilt and restarted. Widgets run as you, with no sandbox: only
use scripts you trust.

### Notifications

`rashell notifyd` (part of `rashell start`) shows notifications as cards
in the top right corner, one per application while `group` is on. Bodies
keep their bold, italic, underline and links; pictures sent with them, or
the application's icon, show beside the text. A click runs the default
action, a right click dismisses (a whole group), a middle click dismisses
everything, and applications that offer it get a reply field.

`sounds = true` plays the freedesktop sound theme (`sound_theme`).
`quiet_hours = ["22:00", "07:00"]` silences the night.
`[[notifications.rules]]` mute an application, or change its urgency,
timeout or sound. The history survives restarts (`persist`).

The `notifications` widget's popup is the notification center: grouped by
application, with keys for everything (see `rashell widget list`).

### Idle and power

With `[idle] enabled = true`, rashell manages idling itself: it dims the
screens, locks, turns them off and suspends after the timeouts you set,
with shorter ones on battery. Applications' idle inhibitors, caffeine,
playing media and fullscreen windows keep it awake. It also locks before
the machine sleeps and on `loginctl lock-session`. Leave it off if
swayidle or hypridle does this already.

Caffeine (the `caffeine` widget, `ShellAction::CaffeineFor`) can last 30
minutes, 1 or 2 hours (right click), and stays on across restarts.
`rashell msg dim 30%` dims below the screen's lowest brightness. Battery
notifications come at `[battery] warn` and `critical`, and `action` can
suspend or hibernate when it runs out. The power popup offers hibernation
when the system supports it, and counts down before logging out,
rebooting or shutting down.

### Media

The `player` popup shows the album art (the picture itself by default,
`art = "blocks"` for half-blocks), and lets you pick between players with
1–9. The `lyrics` widget follows the playing track with synced lyrics from
`.lrc` files next to the music or in `~/.lyrics`; `online = true` fetches
missing ones from lrclib.net, which sends it the track's title, artist and
album.

### Displays

`[[display.profiles]]` describe monitor setups (mode, scale, position,
rotation, variable refresh, or off) for a set of connected outputs. The
matching profile applies when monitors come and go.
`rashell msg display apply <profile>` applies one by hand and asks to keep
it, reverting after `revert_seconds` otherwise, and
`rashell msg display show <name>` prints the current setup as a profile.
Profiles change niri at runtime; its config file is left alone.

The `night-light` widget follows `from`/`to` times, or the sun with
`schedule = "sun"` and your coordinates.

### On-screen displays

Volume, microphone, brightness, caps lock, keyboard layout and power
profile changes show briefly at the right edge (`[osd] position`), however
they were made, media keys included. Scripts show their own with
`rashell msg toast <text>`, and widgets with `ShellAction::Toast`.

### Control center

The `control` widget is a button that opens the control center: quick
toggles (wifi, bluetooth, silence, night light, keep awake, dark mode,
power profile), volume, microphone and brightness sliders, what plays and
the next events, and tabs for audio devices and per-app streams, a
neofetch-style summary of the system (`fetch`), the theme (dark, light
or by the schedule, and every palette with its colors), the wallpaper
(previous, next, the picker, every wallpaper), networks (with 802.1X
passwords, VPNs and a hotspot), bluetooth pairing, the weather forecast,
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
| emoji | `:` | emoji by name or shortcode, Enter copies |
| files | `/` | files under your home |
| web | `?` | a web search; `?w rust` uses the `w` engine |
| wallpapers | `wp ` | switch the wallpaper |
| ssh | `ssh ` | hosts from `~/.ssh`, in a terminal |
| run | `>` | a shell command, with the history of commands run |

The input line takes readline keys (Ctrl+A/E/B/F/W/U/K/Y/T, Alt+B/F/D).
Tab, or a right click, shows what else an item can do. `layout` is
`list`, `grid` (large icons) or `spotlight` (a small search box).
`[widgets.<name>] prefix = "…"` changes a provider's prefix.

Your own lists need no script: an instance of the `list` widget runs a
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

Providers are widgets too: a script with a `[launcher]` table in its
`rashell` block that implements `query` and `activate` (see
`rashell_widget::launcher`).

`rashell dmenu` shows the same window over lines from stdin and prints
the chosen one (or what was typed), exiting with 1 when dismissed:
`printf 'a\nb' | rashell dmenu -p pick`.

### Desktop widgets

Any widget can also sit on the desktop, below the windows:

```toml
[[desktop]]
widget = "sysmon"          # the same dashboard: CPU, memory, GPU, temperatures, network, disks, processes
anchor = "bottom-right"
size = [44, 12]            # cells
```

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
`rashell wallpaper set widget:big-clock` (a large clock, bundled). Write
your own like any widget (`rashell widget new`), draw the whole surface,
and it gets the desktop's clicks and pointer. Scripts run in their own
process and never on the lock screen.

`rashell wallpaper pick` (or `wp ` in the launcher) opens a picker where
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

`[location]` says where you are, once, for the weather widget, the
control center's forecast, the theme's sun schedule and night light (each
can still be given its own place). A `city` is looked up once with
open-meteo's geocoding and remembered; `latitude` and `longitude` need no
lookup. There is no automatic location.

### Theme

`[theme] palette` picks one of the built-in palettes (`rashell theme list`:
gruvbox, catppuccin, nord, tokyo night, rosé pine, dracula, kanagawa,
everforest, solarized, one), or `wallpaper` for colors taken from the
wallpaper, picture or scene (`rashell theme generate` shows what it
would give). Any color can be replaced on its own.

`mode = "auto"` switches between the dark and light members of the
palette's family by the clock (`day`, `night`) or by the sun (`schedule =
"sun"` with your `latitude` and `longitude`), and sets GNOME's
`color-scheme` so applications follow. `rashell theme dark|light|toggle`,
or the `dark-mode` widget, overrides it until the next switch. `borders`
draws boxes `rounded`, `plain`, `double`, `thick` or in `ascii`.

`[[theme.templates]]` write the colors into other applications' configs
whenever they change: alacritty, kitty, foot, ghostty, GTK, Qt (qt6ct),
helix, neovim, btop, cava and tmux are bundled (`rashell theme
templates`), with a reload command each; your own templates use `{{bg}}`,
`{{bg.hex}}` and `{{bg.rgb}}`. Files not written by rashell are never
replaced.

A look is a preset of the bar's layout, the theme, fonts and the
wallpaper: `look = "pills"` (or `retro`, `zen`, `neon`, `paper`, or a
file) at the top of the configuration, with your own settings over it.
`rashell look export` prints the look of your configuration to share.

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
built-in scene or a picture; scripts never run there). It fades in and out.
Each key press makes the box glow, a wrong password shakes it, and caps
lock is pointed out. `layout` arranges it (`center`, `corner`, `split`,
`minimal`), and a line shows the battery, whether something plays
(never the title: apps choose it), waiting notifications and the keyboard
layout, all read locally. `rashell lock
--off` also turns the screens off; `screens_off_after` does it after a
pause, and `grace_seconds` lets a key dismiss locks made by the idle
manager during their first seconds.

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
| battery, power-profile | UPower, power-profiles-daemon over D-Bus |
| brightness | backlight through logind, `ddcutil` for external monitors |
| weather | `curl` and open-meteo.com |

Missing services simply hide their widget.

## Limitations

- Workspaces and windows are only implemented for niri.
- Another notification daemon (mako, dunst, a shell's built-in one) must be
  stopped for rashell's notifications to work: rashell does not take the
  name from it, and gives up after a few attempts (`rashell doctor` tells
  who owns it).

## License

Licensed under either of [Apache License, Version 2.0](./LICENSE-APACHE) or
[MIT license](./LICENSE-MIT) at your option.

[niri]: https://github.com/YaLTeR/niri
[ratatui]: https://ratatui.rs
[raclettui]: https://github.com/ishrut/raclettui
