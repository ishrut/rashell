# rashell

A terminal-themed Wayland shell for [niri], drawn entirely with [ratatui]
widgets through [raclettui].

- **bar**: workspaces, windows, clock with a calendar, media player,
  clipboard history, bluetooth, network, volume, notification center and
  power menu
- **notification daemon** with action buttons, urgency and do not disturb
- **launcher** for desktop applications, with fuzzy search and usage ranking
- **wallpapers**: 14 built-in ASCII art scenes, most of them animated
- **lock screen** using `ext-session-lock-v1`

Only niri is supported for now.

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
      launcher.terminal = "foot";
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

With cargo, you need `libwayland-client`, `libxkbcommon` and, for the wgpu
renderer, a Vulkan driver:

```sh
cargo install --path .
```

## Usage

```
rashell                       bar, notification daemon and wallpaper
rashell bar | notifyd         a single component
rashell wallpaper [name]      the wallpaper on its own
rashell wallpaper list        list the wallpapers
rashell wallpaper set <name>  switch the running wallpaper
rashell wallpaper next|prev   cycle through them
rashell launcher              open the launcher, or close it when open
rashell lock                  lock the session
rashell popup <name>          open a bar popup on its own (calendar, player,
                              clipboard, bluetooth, network, volume,
                              notifications, power)
```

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

| Module | Left click | Right click | Scroll |
|---|---|---|---|
| launcher | open the launcher | | |
| workspaces | focus | | switch workspace |
| windows | focus | | |
| clock | calendar | | |
| player | player popup | play/pause | next/previous |
| clipboard | history | | |
| bluetooth | devices | | |
| network | connections and wifi | | |
| volume | volume popup | mute | volume |
| notifications | notification center | do not disturb | |
| power | lock, suspend, log out, reboot, shut down | | |

Popups close with Esc, another click on their module, or when the pointer
leaves them for `popup_autoclose_ms`.

### Wallpapers

`matrix`, `starfield`, `fire`, `plasma`, `life`, `pipes`, `aquarium`,
`city`, `peaks`, `waves` and `raclette` are animated, `ferris`, `logo` and
`nixos` are static. Text files in `~/.config/rashell/wallpapers/*.txt` show up as
extra static wallpapers.

### Lock screen

The lock screen uses the session lock protocol, so if rashell crashes the
session stays locked rather than unlocked. Passwords are checked with the
setuid `unix_chkpwd` helper of `pam_unix`. It works on NixOS and most
distributions without configuring a PAM service, but bypasses the rest of
the PAM stack (fingerprint, LDAP, `faillock`). `rashell lock` refuses to
lock when the helper is missing.

If you ever cannot unlock, switch to a TTY and run
`pkill -USR1 -f 'rashell lock'`.

## Configuration

`~/.config/rashell/config.toml`, falling back to
`$XDG_CONFIG_DIRS/rashell/config.toml` (`/etc/xdg`), see [config.example.toml](config.example.toml)
for every option, including the theme colors.

## Runtime dependencies

| Feature | Uses |
|---|---|
| workspaces, windows, launching | niri IPC |
| volume | `wpctl` (PipeWire / WirePlumber) |
| network | `nmcli` (NetworkManager) |
| bluetooth | BlueZ over D-Bus |
| player | MPRIS over D-Bus |
| clipboard | `wlr-data-control` (built in, history kept in memory) |
| power | `systemctl` |

Missing services simply hide their module.

## Limitations

- Surfaces open on the focused output only, as raclettui does not choose
  outputs yet. The lock screen covers every output.
- Another notification daemon (mako, dunst, a shell's built-in one) must be
  stopped for `rashell notifyd` to start.
- No HiDPI scaling yet, inherited from raclettui.

## License

Licensed under either of [Apache License, Version 2.0](./LICENSE-APACHE) or
[MIT license](./LICENSE-MIT) at your option.

[niri]: https://github.com/YaLTeR/niri
[ratatui]: https://ratatui.rs
[raclettui]: https://github.com/ishrut/raclettui
