# Design: programmable wallpaper and lock screen scenes

Status: **accepted in part (December 2026)**. Chosen with the user:

| # | Decision |
|---|---|
| A1 | `Scene` v2: `draw(buf, area, &Ctx)` with time, delta, theme, cell size, output, signals, params, and whether it is on the lock; scenes declare `lock_safe` and `wants_audio` |
| B | Signals: time of day (sun from `[location]`), audio spectrum (captured only while a scene wants it), workspaces, pointer on the exposed desktop |
| C1 | Third-party scenes are wallpaper scripts through the widget pipeline (a `desktop` surface filling the output, own process), not a declarative format for now |
| D1 | Cell transitions between wallpapers: scramble, melt, dissolve, wipe, crt |
| E1 | The lock runs lock-safe scenes only: built-ins and pictures, never scripts or external sources |
| F | Slideshow, light/dark sets, a picker popup with live previews |
| Later | Declarative files (C2), exec/video/socket sources (C3–C5), layers and shaders (D2, D4), favourites, span mode |

The options below are kept for reference.

## Why this matters

Other shells (Noctalia, DMS, Mandara) treat the wallpaper as an image, with
optional transitions, colors taken from the image, and in DMS's case video.
rashell owns the background surface and draws it as a ratatui cell grid
through raclettui, so a wallpaper here is a **program that runs every
frame**. The lock screen draws the same kind of grid on an
`ext-session-lock-v1` surface, so it can run the same scenes.

What the shell has that a video wallpaper doesn't:

- **Live shell state**: audio spectrum, MPRIS track, workspaces, focused
  window, notifications, battery, weather, time of day, idle time.
- **Input**: the background layer gets pointer events where no window covers
  it, and the lock screen gets keyboard input.
- **The theme**: scenes already take `Theme`, so a theme change restyles the
  wallpaper without a new image.
- **Cell semantics**: transitions and effects can work on glyphs (scramble,
  decode, melt by column), which pixel shells cannot do.

## Current state (src/wallpaper)

```rust
pub trait Scene {
    fn animated(&self) -> bool { true }
    fn draw(&mut self, buf: &mut Buffer, area: Rect, t: f32, theme: &Theme);
}
```

- There are 14 built-in scenes and custom `.txt` files for static art.
- Switching writes the scene name to `$XDG_STATE_HOME/rashell/wallpaper`,
  through the daemon (`rashell msg wallpaper set`, which wakes the
  wallpapers right away) or directly. Running wallpapers also check the file
  every 500 ms.
- Animations are capped at `wallpaper.fps`. raclettui renders only changed
  cells on frame callbacks, and the scene pauses while the surface is hidden.
- `lock.rs` draws with raclettui's `SessionLock` but has its own `draw()`.
  It does not run `Scene`s yet.

## The options

These can be combined. Each later option can build on the earlier ones.

### 1. A richer Rust `Scene` trait (the base for everything else)

Keep scenes as compiled Rust, but pass them a context instead of `t` and `theme`:

```rust
pub trait Scene {
    /// Called once per frame before draw. Returns whether anything changed,
    /// so static scenes cost nothing.
    fn update(&mut self, cx: &Ctx) -> Redraw { Redraw::Yes }
    fn draw(&mut self, buf: &mut Buffer, cx: &Ctx);
    /// Discrete shell events (see "Signals").
    fn event(&mut self, ev: &ShellEvent, cx: &Ctx) {}
    /// Pointer and key input when the scene is interactive.
    fn input(&mut self, ev: &Input, cx: &Ctx) -> bool { false }
    fn meta(&self) -> SceneMeta; // name, fps hint, wants_input, safe_for_lock
}

pub struct Ctx<'a> {
    pub t: f32, pub dt: f32,
    pub area: Rect, pub cell_px: (u32, u32), pub output: &'a OutputInfo,
    pub theme: &'a Theme,
    pub signals: &'a Signals,        // continuous values, see below
    pub surface: Surface,            // Desktop | Lock(LockState)
    pub params: &'a Params,          // user parameters from config
}
```

- **Pros**: fast, type-safe, and current scenes port easily. It is the
  foundation the other options sit on.
- **Cons**: you have to recompile to add a scene.

### 2. Layers and compositing

A wallpaper becomes a stack of layers: `Stack(Vec<(Box<dyn Scene>, Blend)>)`.
Blend modes work per cell:

- `over`: a non-space cell replaces the cell below.
- `bg-only` / `fg-only`: take only the color.
- `add` / `multiply` / `screen`: mix colors.
- `mask`: a layer's glyph coverage cuts out the layer below.
- `max-luma`: the brighter cell wins.

This allows "peaks + snow + clock overlay + matrix rain behind the logo"
without writing a new scene. Everything below builds on it.

### 3. Declarative scene files (recommended first user-facing step)

Scene files in `~/.config/rashell/scenes/*.toml` (TOML to match the config)
put layers together and set their parameters, and can bind parameters to
signals. They hot-reload.

```toml
name = "night-desk"
fps = 30

[[layer]]
scene = "gradient"                     # built-in primitive
from = "theme.bg"
to = "#1a1030"
angle = "90 + sin(t * 0.05) * 10"      # expression

[[layer]]
scene = "starfield"
speed = "0.5 + audio.level * 4"        # reacts to music
blend = "over"

[[layer]]
scene = "ascii-image"                  # picture rendered as half-blocks/braille
path = "~/Pictures/peaks.png"
mode = "halfblock"                     # ascii | halfblock | quadrant | sextant | braille
dither = "bayer"
parallax = "workspace.index * 6"       # shifts when you change workspace
blend = "over"

[[layer]]
scene = "clock"
font = "big"
position = "center"
show_on = ["lock"]                     # only on the lock screen
```

You need a small expression evaluator over `t`, `dt`, signals and theme
colors (for example `evalexpr` or a custom one with roughly 200 lines of
Pratt parser).

- **Pros**: no code, easy to share, safe to run on the lock screen.
- **Cons**: limited to the primitives we ship.

### 4. Cell shaders ("Shadertoy for cells")

A per-cell function `(x, y, t, signals) -> (glyph, fg, bg)`:

```toml
[[layer]]
shader = '''
let v = sin(x * 0.1 + t) + sin(y * 0.13 - t * 1.3);
glyph = ramp(" .:-=+*#%@", v * 0.5 + 0.5);
fg = mix(theme.blue, theme.magenta, v);
'''
```

- **CPU path**: an interpreted expression per cell. That is fine for about
  200x60 cells at 30 fps.
- **GPU path** (unique, worth exploring later): compile the same language to
  WGSL and run it in raclettui's wgpu renderer. The shader writes glyph
  indices and colors straight into the instanced grid buffer, which allows
  full-screen effects at 144 Hz for almost no CPU time. raclettui would need
  a hook to "bind a compute pass that fills the cell instance buffer".

### 5. Scripted scenes (stateful, third-party)

Full scenes written by users, with state, particles and logic. There are
three candidate runtimes:

| Runtime | Pros | Cons |
| --- | --- | --- |
| **Rhai** | Pure Rust, easy to embed, sandboxed by default | Slow for per-cell loops, so it suits "update the entities, then draw" style scenes |
| **Lua (mlua/Luau)** | Fast, familiar (Noctalia plugins use Luau) | Needs a C dependency |
| **WASM (wasmtime)** | Any language, sandboxed with a fuel limit, the same model as Mandara's plugins | Heavy dependency, needs ABI design work |

The API they get is the same `Ctx` plus a buffer handle:
`buf.put(x, y, ch, fg, bg)`, `buf.text(...)`, `buf.fill(...)`, `rng()`, `noise(x, y, t)`.

### 6. External frame sources ("any TUI as wallpaper")

A layer whose content comes from outside the shell:

- **`exec`**: run a program in a PTY and put a VT parser in front of it
  (`vt100` or `alacritty_terminal`). Then `cbonsai -l`, `asciiquarium`,
  `cava`, `btop` or `cmatrix` can be wallpapers with no extra work. The PTY
  size comes from the layer area. Input is not forwarded.
- **`socket`**: a small binary or JSON protocol on
  `$XDG_RUNTIME_DIR/rashell/wallpaper.sock`. A client sends cell diffs, so a
  scene can be written in Python, Go or a shell script.
- **`video`**: `ffmpeg` decodes to raw frames, which are converted to
  half-blocks or braille with dithering. This makes a video into an ASCII
  video wallpaper.

These are **desktop only** and must never run on the lock screen (see below).

## Signals (shell state scenes can read)

These are continuous values, sampled once per frame, which declarative
expressions and scripts can bind to:

| Signal | Source |
| --- | --- |
| `audio.level`, `audio.spectrum[n]`, `audio.beat` | PipeWire monitor stream (also needed for a bar visualizer) |
| `media.playing`, `media.progress`, `media.art_palette` | MPRIS |
| `time.hour`, `time.day_fraction`, `sun.elevation` | clock plus location |
| `weather.kind`, `weather.temp`, `weather.wind` | weather service |
| `workspace.index`, `workspace.count`, `workspace.scroll` | niri IPC. niri's scrolling columns could drive horizontal parallax |
| `battery.level`, `battery.charging` | UPower |
| `idle.seconds` | ext-idle-notify |
| `cpu.load`, `mem.used` | /proc |
| `pointer.x/y`, `pointer.over_desktop` | background surface input |

Discrete events go through `Scene::event`. Examples are
`Notification{urgency}`, `WorkspaceChanged`, `TrackChanged`, `VolumeChanged`,
`ThemeChanged`, `Locking`, `AuthFailed`, `AuthOk` and `KeyTyped`. A scene can
react to them, for example with a ripple when a notification arrives or a
glitch on a wrong password.

The signal bus should be a single `Signals` struct, updated by the existing
`services` threads and read without blocking by the renderer (for example
`arc-swap` or a seqlock). It should not use `Mutex<Status>` on the hot path.

## Transitions

These are cell-space transitions between two scenes. Each one is a function
`(from: &Buffer, to: &Buffer, progress, rng) -> Buffer`:

- dissolve
- glyph-scramble / decode (matrix style)
- wipe, radial, or diagonal
- melt (doom style, per column)
- crt-off/on
- typewriter
- pixel-sort by luma

They are used for wallpaper switching, lock and unlock (the lock surface can
start as a snapshot of the wallpaper scene and transition into the lock
layout), and the theme mode switch.

## Lock screen specifics

The lock reuses `Scene` and renders its UI (clock, password field, user) as
the top layer. Constraints:

1. **Only trusted sources** may run on the lock: built-ins, declarative files
   and cell shaders. No `exec`, sockets, network or user scripts unless they
   are explicitly opted in. Use a `SceneMeta::safe_for_lock` flag.
2. **A scene failure must not affect locking.** Wrap scene draw/update in
   `catch_unwind`. If it panics or a frame takes too long, fall back to a
   plain background. The session lock protocol already keeps the session
   locked if rashell crashes.
3. **Rendering must not block input.** Run the scene on its own thread and
   hand frames to the lock event loop, or use a frame budget.
4. **The scene must not leak secrets.** Lock signals expose
   `password_len`, `caps_lock`, `auth_failed` and `typing`, but never the
   characters.
5. Lock-only events (`KeyTyped`, `AuthFailed`) make scenes like "each
   keystroke drops a star" or "the fire flares on a wrong password" possible.

## Prerequisites in raclettui / rashell

raclettui 0.5.5 already provides:

- HiDPI and fractional scale.
- Frame-callback pacing in mailbox mode.
- Redraws only when cells change, so static scenes are free.
- Procedurally drawn block elements and braille, so half-block, quadrant
  and braille images render crisply with no font gaps.
- Wide chars and emoji.

Done in the foundations work (December 2026):

- The migration to raclettui 0.5.5. Scenes are unchanged, since they only
  touch a ratatui `Buffer`.
- A wallpaper instance per output, with `[output.<name>] wallpaper`
  overrides. A single scene spanning outputs (`span`, like Noctalia) is
  not done yet.
- The lock renders through raclettui's `SessionLock` on the GPU path, so it
  can run `Scene`s directly.
- Offscreen rendering (`raclettui::offscreen`) for previews, thumbnails and
  tests.
- Animations pause while the surface is hidden (`WgpuWindow::is_hidden`).

Still needed:

- Sub-cell helpers on the rashell side (rasterize an image or shape into
  half-block, quadrant, sextant or braille cells).
- The `Signals` values, as `bus::Watch`-style versioned values.
- Optional: a GPU cell-compute hook (option 4). raclettui's 12-byte
  per-cell instance buffer makes this natural: a compute shader writes
  instances directly and the existing instanced draw renders them.

## Suggested order

1. `Scene` v2 trait plus `Ctx`, and port the existing scenes. Share it with the lock.
2. The `Signals` bus, starting with time, workspace, audio level and notifications.
3. Layer stack plus blend modes, and the sub-cell / image primitive.
4. Declarative scene files with expressions, and hot reload.
5. Transitions, including lock and unlock.
6. `exec` / `socket` / `video` sources (desktop only).
7. Scripting runtime (decide Rhai vs WASM then), and the GPU cell shaders.

## Open questions

- Expression language: write our own (small, no dependency) or use `evalexpr`?
- Per-output scenes, or one scene with a virtual canvas across outputs?
- IPC: keep the state-file polling, or move to a real control socket
  (`rashell msg wallpaper set ...`) that is shared with other components?
- Should wallpaper colors feed the theme (the matugen-style step other
  shells do), or should the theme only feed the wallpaper?
