# 0004: Native images through placeholder cells

- Status: accepted
- Date: 2026-12-09

## Context

rashell needs pictures. Everything is a ratatui cell grid drawn by
raclettui. Ratatui widgets can only write cells into a `Buffer`, so pixel data
can't flow through it.

## Decision

raclettui draws images natively as placeholder cells, an idea taken from
kitty's Unicode placeholders. Each cell names an image id and a tile. The
pixels go through a process-wide registry, and each renderer uploads the
tiles it shows into an image atlas. The shader draws them texel for texel in
the grid's single draw call. The widget API copies ratatui-image.

The `image` crate is an optional raclettui feature with no decoders enabled.
rashell turns the feature on. Resizing on a worker thread
(`thread::ThreadProtocol`) is included.

See `docs/design/images.md`.

## Alternatives considered

- **Half-blocks, sextants or braille.** These need no backend work, but they
  are blurry and low resolution. They remain an option as a stylistic scene
  for the wallpaper.
- **A separate image layer or quad per image, drawn after the grid.** This
  breaks ratatui's overdraw and clipping: a popup over an image would be
  covered by it. It also needs its own damage tracking and more draw calls.
- **Sixel, iTerm2 or Kitty escape sequences parsed by the backend.** These
  add an encoding and decoding step for no gain, since we control both ends.

## Consequences

- Images cost nothing on frames where they don't change, and they compose
  with every other widget.
- The `Picker` comes from the window (`WgpuWindow::picker()`). After a scale
  change, call `StatefulProtocol::set_font_size`, or let the renderer
  resample.
- rashell gains the `image` crate as a dependency through raclettui.
  Components that decode files also need `image` with the decoders they use.
