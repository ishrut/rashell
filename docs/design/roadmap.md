# Roadmap: widget phases 2–4, then bar, launcher, control center, notifications, theming

Status: accepted (December 2026). Decisions were made with the user. The
widget system itself is described in `widgets.md`.

## Decisions

| Topic | Decision |
|---|---|
| Order | Phases 2, 3, 4, then the TODO areas bar → launcher → control center → notifications → theming |
| Commits | One per finished step, on `foundations`, nothing pushed |
| Control center | A bundled widget (`control`), its popup is the panel |
| PipeWire | The `pipewire` crate (safe bindings over libpipewire). Replaces `wpctl` |
| App icons | Real icons: icon theme lookup, PNG through `image`, SVG through `resvg`, drawn with raclettui's image widget; widgets send pixels over memfd |
| Notification sounds | freedesktop sound theme, decoded (Ogg Vorbis through `lewton`, WAV) and played on the PipeWire connection |
| Wallpapers | Image wallpapers are added; palettes are generated from images and from scenes |
| Out of scope | Screen time |

## Phase 2: popups and the full API

- **SDK**:
  - A new surface kind `Popup { parent, output }`, opened with
    `ctx.open_popup(PopupSpec { size, title, autoclose })` and closed with
    `ctx.close_popup(id)`.
  - Key input: `Input::Key(Key)` with a serializable key code and modifiers.
  - `Event::Activate { output }` for keybindings: `rashell popup <widget>`
    and `rashell msg widget activate <name>` start the widget if needed and
    ask it to open its popup.
- **Host**: the popup windows are hosted with the existing machinery
  (placement under the slot, Esc, autoclose, keyboard on demand). Keys go to
  the widget.
- **API topics and actions** (`api/`):
  - `Audio`, through PipeWire: sinks, sources, per-app streams, volumes,
    defaults, and which streams use the mic or camera. Actions: set or
    change the volume, mute, set the default, move a stream.
  - `Network` and `NetworkScan` (scanning while subscribed): devices, wifi,
    access points, VPNs. Actions: wifi on/off, connect with a password,
    disconnect.
  - `Bluetooth` and `BluetoothScan`: adapters and devices. Actions: power,
    connect/disconnect, pair/trust, discovery.
  - `Media`: MPRIS players with metadata and art url. Actions: control,
    seek, cycle.
  - `Clipboard`: history. Actions: copy, clear.
  - `Notifications`: dnd and history. Actions: dismiss, clear, invoke,
    toast.
  - `Shell` additions: wallpaper, session (logout/suspend/reboot/poweroff).
- **Services**:
  - Audio moves to a PipeWire thread (`services/audio.rs`), and `wpctl`
    goes away.
  - Bluetooth and network scanning follow subscriptions, which replaces
    `popup_open`.
- **Ports** (bundled scripts with their popups): `volume`, `network`,
  `bluetooth`, `player`, `clipboard`, `notifications`, `power`, and the
  calendar as the clock's popup.
- **Removed**: the native `Module` enum, `popup/*` contents and
  `PopupKind`.
- **Nix**: add `pipewire` and `rustPlatform.bindgenHook` to the package and
  dev shell.

## Phase 3: desktop widgets

- `[[desktop]]` entries (widget, output, anchor, margin, size) become
  `desktop@<output>` layer surfaces on the bottom layer, with a `Desktop`
  surface kind.
- Bundled: `sysmon`.

## Phase 4: launcher providers

- Widgets that declare `provides = ["launcher"]` answer `query()` with items
  (title, subtitle, icon, actions) and handle `activate()`. The launcher
  queries every provider on each keystroke, routes prefixes, merges results
  and appends late answers.
- `apps` moves out of `launcher.rs` into a provider.

## Bar (TODO §1)

- **Layout**: vertical bars on the left or right, several bars
  (`[[bars]]`), per-output bar layouts. Bar surfaces get an orientation, so
  widgets lay out vertically.
- **Styles**: floating, pills/capsules, segmented and frame presets;
  auto-hide with reveal on hover; peek (icon only, value on hover).
- **Actions**: per-widget `on_click` / `on_right_click` / `on_middle_click`
  / `on_scroll_up` / `on_scroll_down` in config (a command, a popup, or the
  widget's default). Text and spacer widgets.
- **System tray**: a StatusNotifierWatcher and host, item icons (pixmaps
  or theme icons), and dbusmenu context menus as popups.
- **Widgets**:
  - battery (UPower and peripherals), brightness (backlight and ddcutil),
    keyboard layout, lock keys, power profile;
  - system monitor, weather, privacy indicator, network speed;
  - caffeine (idle inhibit), night light (wlr-gamma-control), dark/light
    toggle, screenshot, color picker;
  - pomodoro, VPN, screen recorder indicator, active window with icon,
    taskbar, audio visualizer (PipeWire capture plus FFT).
- **Icons**: `rashell-widget` gains image support. A widget sends RGBA
  pixels or an icon name over memfd, and the host decodes them, looks icon
  names up in the theme, rasterizes SVG with resvg and registers them with
  raclettui.

## Launcher (TODO §2)

- **Apps**: desktop actions and a context menu, pinned apps, grid, list and
  spotlight layouts, package-origin badges.
- **Providers**: calculator `=`, emoji `:`, windows `@`, clipboard `#`, run
  `>`, session actions, wallpapers, ssh hosts, web search, files.
- `rashell dmenu` and readline shortcuts.
- Providers defined in config: a list command and a run command.

## Control center (TODO §3)

- The `control` widget's popup:
  - quick-settings toggles: wifi, bluetooth, DND, night light, caffeine,
    dark mode, power profile;
  - sliders: volume, mic, brightness;
  - tabs: home, media, audio (per-app streams, devices), system and graphs,
    network (with 802.1X, VPN and hotspot), bluetooth (pairing, trust),
    weather forecast, calendar with events (.ics and khal), notifications,
    power and battery health.
- A sidebar variant: a full-height side panel.

## Notifications (TODO §4)

- Grouping by app, rich text and images (raclettui image widget), keyboard
  navigation in the center.
- Timed and scheduled DND, invoking the last notification's action over
  IPC.
- Sounds, per-app rules (mute, urgency override), inline reply,
  persistence across restarts.

## Theming (TODO §10)

- Built-in palettes. Dark/light/auto mode by time or by sun (with a
  location setting). Sync GNOME `color-scheme`.
- Generated palettes from image wallpapers (k-means/median cut,
  matugen-style roles) and from scenes (sampling a rendered frame).
  Image wallpapers are added.
- App templates for terminals, GTK/Qt, editors, btop, cava and tmux, each
  with an optional reload command.
- Border/glyph style sets (rounded, double, ascii, heavy) and exportable
  "looks" presets.

## Dependencies added

`pipewire` (libpipewire, bindgen), `resvg` (SVG icons), `lewton` (Ogg
Vorbis sounds). `image` is used directly, beyond raclettui's feature.

## OSDs, idle and power, display and color, media (TODO §5, §8, §9, §11)

Decisions (December 2026):

| Topic | Decision |
|---|---|
| Idle manager | Opt-in: `[idle] enabled = true`. Off by default so it never fights swayidle, hypridle or another shell |
| Lyrics | Local `.lrc` files always; lrclib.net only with `online = true` in the lyrics widget's params, since it sends the track's title, artist and album |
| OSD placement | A vertical OSD at the right edge, `[osd] position` changes it |
| Output profiles | Applied at runtime through niri's IPC; niri's config is never edited |

- **OSDs**: a native `osd` component watching the services (so hardware
  keys show it too): volume, mic, brightness, caps lock, keyboard layout,
  power profile; `rashell msg toast <text>` for scripts. niri exposes no
  touchpad state, so there is no touchpad OSD.
- **Idle**: ext-idle-notify timeouts dim → lock → screen off → suspend, per
  AC and battery; a logind sleep inhibitor locks before suspend;
  inhibition while media plays or a window is fullscreen; caffeine can be
  timed and survives restarts; battery alerts and low-battery actions;
  hibernate, and a countdown before shutting down.
- **Display**: night light by sunrise and sunset; software dimming as an
  overlay; output profiles matched by connected outputs, with a
  keep-or-revert countdown.
- **Media**: album art as half-blocks, a player picker, synced lyrics.

## Services (TODO §17)

Decisions (December 2026):

| Topic | Decision |
|---|---|
| Polkit | rashell's agent registers by itself when no other agent holds the session, and retries while one does |
| Location | Manual only: `[location]` (a city or coordinates), shared by weather, the control center, the sun schedule and night light. No geoclue |
| Calendar | Read-only from `.ics` folders (vdirsyncer) and khal; no direct CalDAV for now |
| DDC/CI | Keep `ddcutil`: detection cached, `--noverify` writes, off the main path; `ddcutil-service` over D-Bus when it runs |

Also: UPower, power profiles and NetworkManager follow D-Bus signals, and
backlights are watched with inotify, instead of polling.

