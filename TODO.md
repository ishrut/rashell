# rashell TODO

The feature inventory comes from research on Noctalia (v5), DankMaterialShell
(DMS, now "Dux"), and Mandara (0.35, Rust/GPUI), done in December 2026.

Tags show where a feature came from:

- `N`: Noctalia
- `D`: DMS
- `M`: Mandara
- `R`: rashell-only idea

Status:

- `[x]`: exists
- `[~]`: partial
- `[ ]`: todo

Design notes live in `docs/design/`. Write one there before starting a large
item.

---

## 0. Foundations (do these first, most features depend on them)

Done on the `foundations` branch, December 2026. See `docs/ARCHITECTURE.md`
and `docs/decisions/0001`–`0003`.

- [x] **Migrate to raclettui 0.5.5**:
  - [x] `event` API with `poll`/`read`/`event_reader`, now `ui::Pointer::wait`.
  - [x] Mouse positions in cells.
  - [x] `build()`. The CPU backend and the `renderer` option are gone.
  - [x] Font metrics via `WindowBuilder::cell_size`, the lock via `SessionLock`, previews via `Offscreen` (PNG).
- [x] raclettui: choose the output for a surface (`WindowBuilder::set_output`, `outputs()`).
- [x] raclettui: session-lock surface type (`lock::SessionLock`, one window per output, hotplug while locked).
- [x] raclettui: offscreen render of a ratatui `Buffer` to an image (`offscreen::Offscreen`).
- [~] Widget system: Rust scripts compiled rust-script style, one process per widget, `rashell-widget` SDK (see `docs/design/widgets.md`). Phases 1–4 done: bar slots, popups, desktop panels and launcher providers, the full state/action API, every bar module and the launcher's apps as bundled widgets, `rashell widget new|build|run|list`.
- [x] raclettui: native image widget (`widgets::image`, ratatui-image API), drawn texel for texel from an image atlas. See `docs/design/images.md`. Used by picture wallpapers.
- [ ] Release raclettui with the above and switch rashell back from the path dependency (until then `nix build` fails).
- [~] Multi-monitor: a bar and a wallpaper per output, following hotplug, with `[output.<name>]` overrides (`bar`, `wallpaper`) (N D M). Only tested with one monitor so far.
- [x] HiDPI / fractional scaling: done in raclettui 0.5.5, comes with the migration.
- [x] Frame-callback pacing: raclettui renders only changed cells on frame callbacks, and loops wait on events instead of sleeping. The wallpaper pauses while hidden (no frame callbacks: covered, output off).
- [x] IPC control socket: `rashell msg <command>` with JSON replies, plus `rashell msg help` (N D M).
- [x] A single long-lived daemon that owns all components. The launcher and popups are IPC requests, with standalone fallbacks.
- [x] A shared `Bus` between the daemon, its components and IPC (`Watch<T>` versioned values, lock-free checks per frame). Live wallpaper signals still to come.
- [x] Config hot reload, which keeps the old config when the new one is invalid; also `rashell msg reload` and systemd `ExecReload` (N).
- [~] Compositor abstraction layer (`compositor::Backend`), with a generic fallback. Backends:
  - [x] niri
  - [ ] Hyprland (untested here, wait until it can be tested)
  - [ ] Sway
  - [ ] ext-workspace-v1 (labwc, COSMIC, …)
  - [ ] MangoWC
  - [ ] River
- [x] Graceful degradation on unsupported compositors (generic backend: no workspaces or windows, logout via `loginctl`).
- [x] Crash supervisor: restarts with backoff, gives up after 5 failures within 60 s, visible in `rashell msg status` (M).
- [x] Logging (`RASHELL_LOG`, journal priorities when stderr is the journal) and a `rashell doctor` diagnostics command (D).
- [x] Remove the dependency on `wpctl`/`nmcli` shell-outs:
  - [x] NetworkManager over D-Bus.
  - [x] Audio: a native PipeWire client (the `pipewire` crate).

## 1. Bar

- [x] Top/bottom position, and left/center/right module lists.
- [x] Left/right (vertical) bars (N D M).
- [x] Multiple bars, and per-monitor bars (N D): `[[bars]]` with `outputs`.
- [x] Bar styles/presets: floating, pills/capsules, segmented, frame (N D M), and rounded screen corners (`screen_corners`).
- [x] Auto-hide / reveal on hover (D).
- [x] Multiple instances of one widget with different settings (N): `widget = "<name>"`.
- [x] "Peek" mode: show only the icon, and reveal the value on hover (N).
- [x] Configurable click/scroll/middle-click actions per widget (N): `on_click` etc. in `[widgets.<name>]`.
- [ ] Middle-click a widget to open its settings (N).
- [x] Scripts can push progress or text into the bar via IPC (M): `rashell msg widget send`.

### Widgets

- [x] launcher
- [x] workspaces
- [x] windows
- [x] clock + calendar
- [x] player
- [x] clipboard
- [x] bluetooth
- [x] network
- [x] volume
- [x] notifications (+ DND)
- [x] power
- [x] active window title + icon (N): `window`.
- [x] taskbar: running and pinned apps, grouped by workspace (N D)
- [x] system tray (StatusNotifierItem) (N D): `tray`, with dbusmenu menus.
- [x] battery (UPower), plus peripheral batteries (N D)
- [x] brightness: backlight, DDC/I2C (N D)
- [x] keyboard layout (N M)
- [x] lock keys: caps/num/scroll (N): in `keyboard`.
- [x] power profile (power-profiles-daemon) (N D)
- [x] privacy indicator: mic, camera, or screen capture in use (N)
- [x] system monitor: CPU, RAM, GPU, temperature, network speed (N D): `sysmon`.
- [x] weather (N D M): open-meteo via curl
- [x] audio visualizer (PipeWire spectrum) (N D M)
- [x] caffeine / idle inhibitor (N D)
- [x] night light toggle (N D): wlr gamma control, with a schedule
- [x] dark/light theme toggle (N D): GNOME `color-scheme` for apps
- [x] screenshot button (N)
- [x] color picker (N D)
- [x] custom button / custom script module (polling and streaming output) (N): the `command` widget.
- [x] text and spacer (N)
- [x] VPN (D)
- [x] screen recorder indicator (M): `recorder`
- [x] pomodoro / timer (D)

## 2. Launcher

- [x] Desktop apps, fuzzy search, usage ranking.
- [x] Desktop actions, plus a per-app context menu (N): Tab or right click.
- [x] Pinned / favorite apps (N).
- [x] Grid or list layout, and compact/spotlight variants (N M).
- [x] Prefix providers:
  - [x] calculator `=` (N D M)
  - [x] emoji `:` (N D M)
  - [x] windows `@` (N D M)
  - [x] clipboard `#` (M)
  - [x] files `/` (D)
  - [x] web search `?` (D)
  - [x] commands / run `>`
  - [x] wallpapers `wp ` (N)
  - [x] session actions (N): the `power` widget
  - [x] ssh hosts `ssh ` (N)
- [x] `rashell dmenu`: a stdin/stdout picker, a drop-in for dmenu/fuzzel (N D).
- [x] User-defined providers in config (N): the `list` widget, and `prefix`/`global` overrides.
- [x] Package-origin badges (flatpak/nix/appimage) (N).
- [x] Readline shortcuts (N).

## 3. Control center / dashboard / sidebar

- [x] Quick-settings panel (N D M), the `control` widget. Toggles:
  - [x] wifi
  - [x] bluetooth
  - [x] DND
  - [x] night light
  - [x] caffeine
  - [x] dark mode
  - [x] power profile
- [x] Sliders: volume, mic, brightness.
- [x] Tabs (N D):
  - [x] Home: user, date, weather, shortcuts
  - [x] Media
  - [x] Audio: per-app streams, device selection
  - [x] System info + graphs
  - [x] Network: wifi list, 802.1X, VPN, hotspot
  - [x] Bluetooth: pairing and trust
  - [x] Weather forecast
  - [x] Calendar with events
  - [x] Notifications
  - [x] Power and battery health
- [ ] Screen time / digital wellbeing: per-app usage and limits (N D). (Out of scope for now.)
- [x] Sidebar variant (M): `sidebar = "right"`.

## 4. Notifications

- [x] Daemon, action buttons, urgency, DND, history.
- [x] Grouping by app (D M).
- [x] Rich text / markup and images (D).
- [x] Keyboard navigation in the center (D).
- [x] Timed DND: for 1 hour, until morning, scheduled (D): `quiet_hours`.
- [x] Invoke the default action of the last notification via IPC (D): `notifications invoke-last`.
- [x] Notification sounds / sound theme (D M).
- [x] Per-app rules: mute, urgency override (R).
- [x] Inline reply (`inline-reply` capability).
- [x] Persistence across restarts.

## 5. OSDs

- [x] Volume and mic OSD (N D M).
- [x] Brightness OSD.
- [x] Caps lock / keyboard layout OSD.
- [~] Power profile OSD and touchpad OSD (D). Power profile done; niri exposes no touchpad state to follow.
- [x] Toast API for scripts (`rashell msg toast …`) (D).

## 6. Wallpaper (see docs/design/wallpaper-api.md)

- [x] 14 built-in ASCII scenes, custom `.txt` art, set/next/prev/list.
- [x] Picture wallpapers (png/jpg/svg), cropped to fill the output, drawn with raclettui's image widget (N D M).
- [x] Widgets as the wallpaper: `widget:<name>`, e.g. the bundled `big-clock` (R).
- [x] `Scene` v2 trait with `Ctx` (signals, events, input, params) (R).
- [ ] Layer stack and blend modes (R).
- [ ] Images rendered as half-block/quadrant/sextant/braille with dithering (R).
- [ ] Declarative scene files with expressions, hot reloaded (R).
- [ ] Reactive signals (R):
  - [x] audio spectrum (the `bars` scene)
  - [x] workspace parallax
  - [x] time of day
  - [ ] weather
  - [x] notifications (waiting count)
  - [ ] idle
- [x] Interactive scenes that use pointer input on the exposed desktop (R): life, aquarium.
- [x] Cell-space transitions: scramble, melt, dissolve, wipe, crt (N D, done the rashell way).
- [ ] Cell shaders, on CPU first, then GPU via the raclettui wgpu path (R).
- [ ] `exec` source: any TUI program as a wallpaper via a PTY (cbonsai, asciiquarium, cava) (R).
- [ ] Socket source for external scene clients (R).
- [ ] Video → ASCII via ffmpeg (D has video wallpapers) (R).
- [x] Rotation / slideshow on an interval, random or ordered, paused on fullscreen and lock (N D).
- [~] Per-monitor wallpaper and span mode (N D). Per-monitor through `[output.<name>] wallpaper`; no span mode yet.
- [x] Separate light/dark wallpaper sets (N): `[wallpaper] dark`, `light`.
- [x] Wallpaper picker popup with live previews (N D M): `rashell wallpaper pick`.
- [ ] Favorites (N).
- [ ] Backdrop layer for the niri overview: blurred or tinted (N).

## 7. Lock screen

- [x] ext-session-lock-v1, unix_chkpwd auth, all outputs, SIGUSR1 escape hatch.
- [x] Run wallpaper scenes on the lock (shared `Scene` path, lock-safe only) (R).
- [x] Lock-reactive effects: keystrokes, wrong password, caps lock (R).
- [x] Lock/unlock transitions (R D): fades in and out (the scene behind is the desktop's).
- [x] Multiple lock layouts/designs (M has 6): center, corner, split, minimal.
- [~] Widgets on the lock: media controls, battery, notifications count, weather (N D M). Battery, playing track, notification count and layout show; no weather (no network on the lock) and no media controls yet.
- [ ] Proper PAM support: a service file, fingerprint (fprintd), U2F keys (D).
- [x] `loginctl lock-session` integration, plus lock before suspend (D). With `[idle] enabled`.
- [x] lockAndOutputsOff, and a grace period with fade-to-lock (D): `rashell lock --off`, `screens_off_after`, `grace_seconds` for idle locks.
- [x] Keyboard layout indicator on the lock (M).
- [x] Share the renderer with raclettui instead of the duplicated wl_shm path in `lock.rs` (it uses raclettui's `SessionLock`).

## 8. Idle and power

- [x] ext-idle-notify: dim → lock → screen off → suspend, with separate AC and battery timeouts (D). Opt-in, `[idle]`.
- [x] Idle inhibitor (caffeine), optionally timed, and persistent (N D).
- [x] Auto-inhibit while media is playing or an app is fullscreen.
- [x] Power menu: lock, suspend, logout, reboot, shutdown.
- [x] Hibernate, and a confirmation countdown.
- [x] Battery alerts and low-battery actions (D).
- [x] Power profile switching (N D): the `power-profile` widget and the control center.

## 9. Display and color

- [x] Night light / gamma (wlr-gamma-control): schedule, location, sunrise/sunset (N D M).
- [x] Software dimming below the hardware minimum (M): `rashell msg dim`, the brightness widget.
- [x] Brightness via backlight and DDC/CI (N D).
- [x] Output profiles, with a keep-or-revert countdown (D M): `[[display.profiles]]`, at runtime through niri.

## 10. Theming

- [x] A theme color table in config (gruvbox default).
- [x] Built-in palettes (N): catppuccin, nord, tokyo-night, rosé pine, dracula, kanagawa, everforest, …
- [x] Dark/light/auto mode, scheduled by sun or by time (N D M).
- [x] Palette generated from a wallpaper image (matugen-style) (N D M).
- [x] Palette generated from a *scene* (sample its output) (R).
- [x] App theming via templates (N D M):
  - [x] terminals
  - [x] GTK/Qt
  - [x] editors
  - [x] btop
  - [x] cava
  - [x] tmux
- [x] Sync the GNOME `color-scheme` setting (N).
- [~] "Looks": one-click presets of layout, theme, fonts and motion, exportable (M). Presets and `rashell look export` work through `look = …` in the config; a one-click picker is still to do.
- [x] Glyph/border style sets: rounded, double, ascii, heavy (R).

## 11. Media

- [x] MPRIS player popup.
- [x] Album art rendered as half-blocks (R): `Ui::image_blocks`, the player popup.
- [x] Audio visualizer (N D M): `visualizer` widget, bar, desktop and popup.
- [x] Synced lyrics (D M): the `lyrics` widget, `.lrc` files, lrclib.net opt-in.
- [x] Per-player selection.

## 12. System tools

- [x] Clipboard history (in memory).
- [ ] Persistent clipboard history, image previews, search, pinning (D M).
- [~] Screenshots: region, window, or output, with annotation (N D M). The `screenshot` widget takes all three through the compositor; no annotation yet.
- [ ] Screen recording (M).
- [ ] OCR on a capture (M).
- [x] Color picker / eyedropper (N D): the `color-picker` widget.
- [x] Polkit authentication agent (M): see section 17.
- [ ] Process list / system monitor popup with kill (D).
- [ ] Window switcher (alt-tab) (N).
- [ ] Hot corners (N).
- [ ] Keybind cheatsheet popup, read from the niri config (D).
- [x] Emoji picker (N D M): the launcher's `:` provider.
- [ ] QR code generator (from wifi or text) (D).
- [ ] Notes / scratchpad (D).
- [ ] Browser picker for URLs (D).
- [ ] Session switching (D).

## 13. Dock

- [ ] Pinned and running apps, auto-hide, any edge, multiple docks (N D M).

## 14. Desktop widgets

- [~] Widgets on the desktop (`[[desktop]]`, any widget, placed by anchor and margin). No edit mode to move them yet (N D M):
  - [x] clocks
  - [ ] calendar / agenda
  - [x] weather
  - [ ] media
  - [x] sysmon
  - [ ] notes / todo
  - [ ] countdown
- [ ] Shared with the lock screen (passive widgets only) (M).
- [ ] Rendered as wallpaper layers, so they composite with scenes (R).

## 15. Settings and UX

- [ ] Settings app/popup with live preview (N D M). Rashell-style: a TUI settings window.
- [ ] First-run setup wizard (N).
- [ ] Keybind editor for niri, with conflict checks (M).
- [ ] Localization / i18n, including RTL (D M).
- [ ] Motion settings: animation speed, reduced motion (M).

## 16. Extensibility

- [~] Plugin system: Rust widget scripts, each in its own process (decision 0005, `docs/design/widgets.md`). Plugins could provide:
  - [x] bar widgets
  - [x] launcher providers
  - [ ] control center tiles
  - [ ] daemons
  - [x] wallpaper scenes: `widget:<name>` wallpapers
- [ ] Hooks: run commands on events such as theme change, wallpaper change, lock, notification (N D).
- [ ] Plugin registry / browser with permission prompts (D M).

## 17. Services to implement or replace

- [x] Weather (open-meteo, no API key): the `weather` widget.
- [x] Location (manual, or geoclue): manual `[location]`, shared by weather, the sun schedule and night light. No geoclue, by choice.
- [x] Calendar events (ics / CalDAV / khal): `[calendar]`, the `Calendar` topic; CalDAV through vdirsyncer, by choice.
- [x] UPower, power profiles and NetworkManager follow their D-Bus signals instead of polling.
- [x] Brightness: backlight through logind (followed through uevents), DDC/CI through `ddcutil` (cached, on its own thread) or `ddcutil-service`.
- [x] Idle: ext-idle-notify (`[idle]`).
- [x] PipeWire native.
- [x] NetworkManager over D-Bus.
- [x] Polkit: an authentication agent, used while no other agent is registered (`docs/design/polkit.md`).

## 18. Packaging and docs

- [x] Nix flake, NixOS module, Home Manager module.
- [ ] AUR, Fedora COPR, crates.io.
- [ ] Docs site / man page.
- [ ] Screenshots / preview generation from the `write_ppm` test helper.
- [ ] Greeter (greetd) using the lock renderer (N D M).

## Out of scope (for now)

- File manager, calendar app, compositor. Other shells ship these as separate projects.
- Boot-screen theming, backups, package updaters (M).
- AI agents (M).
