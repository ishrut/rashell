# Images

Status: implemented in raclettui (`widgets::image`, cargo feature `image`).
Not used by any rashell component yet.

## Goal

Show real pictures (album art, notification icons, clipboard previews,
avatars, wallpapers) cleanly and crisply, without giving up what the cell grid
gives us: ratatui diffing, damage tracking, and a single draw call.

## How it works

Terminals show images through escape sequence protocols (Sixel, iTerm2,
Kitty). We own the renderer, so raclettui takes the best idea from each
protocol and drops their costs:

1. **Placeholder cells**, as in kitty's Unicode placeholders. The widget
   writes ordinary ratatui cells. Each cell's symbol is `U+10EEEE` followed by
   four variation selectors that encode the tile's row and column. The
   symbol is one column wide and stored inline. The image id is the cell's
   24-bit RGB foreground. Clipping, overdraw by popups and diffing all keep
   working.
2. **Transmit once**, as with kitty's image ids. A `Protocol` registers its
   premultiplied pixels in a process-wide registry, which holds weak refs.
   Each renderer uploads a tile to its image atlas the first time a cell
   shows it. A row of tiles is uploaded with a single copy straight from the
   source. Dropping the last clone of the `Protocol` frees the image.
3. **Pixel-exact tiles.** The image is resized once on the CPU, in
   premultiplied alpha with Catmull-Rom by default, to its exact pixel size,
   then padded to whole cells. The shader reads each tile texel for texel
   (`textureLoad`) with no sampler. An image that already fits is shown
   pixel for pixel.

The API mirrors ratatui-image: `Picker` (from `WgpuWindow::picker()`),
`Protocol`, `Image`, `StatefulProtocol`, `StatefulImage`, `Resize`
(`Fit` / `Crop` / `Scale`), and `thread::ThreadProtocol` for resizing on a
worker. There is no `ProtocolType`, because there is only one native
protocol.

## Costs (Radeon 760M, 1920x1080, 14 px font)

| | |
|---|---|
| Resize 3840x2160 to 191x63 cells | ~95 ms CPU; do it on a worker (`ThreadProtocol`) |
| First frame showing it (12k tiles) | 6.3 ms, 8 MiB uploaded once |
| Frames where it doesn't change | nothing rendered |

## Limits and follow-ups

- When the output scale changes, a fixed `Protocol` is resampled bilinearly
  by the renderer. `StatefulProtocol::set_font_size` re-encodes it sharply.
- Tiles per axis are capped at 57 600, and ids wrap after 16 million images,
  skipping live ones.
- The image atlas is 4096x8192 at most. Tiles not on screen are evicted when
  it is full, and tiles that don't fit show the cell background.
- Possible uses in rashell: album art in the player popup, notification
  icons and images (TODO §4), clipboard image previews (§12), and an image
  wallpaper scene.
