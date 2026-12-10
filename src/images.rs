//! Loading pictures for widgets: icon theme lookup and decoding.
//!
//! Icons follow the freedesktop icon theme layout: the theme from the
//! configuration (or GTK's), its parents, then `hicolor` and `pixmaps`.
//! Scalable icons are preferred, then the largest PNG. SVG is rasterized
//! with resvg, PNG and JPEG are decoded with `image`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use image::{DynamicImage, RgbaImage};
use crate::widgets::kit::image::ImageSource;

use crate::core::config;

/// SVG icons are rasterized at this size; the shell scales them down crisply.
const SVG_SIZE: u32 = 256;

/// Loads an image source.
pub fn load(source: &ImageSource, theme: &str) -> Result<DynamicImage, String> {
    match source {
        ImageSource::Icon(name) if name.starts_with('/') => decode_file(Path::new(name)),
        ImageSource::Icon(name) => {
            let path = find_icon(name, theme).ok_or_else(|| format!("no icon named {name}"))?;
            decode_file(&path)
        }
        ImageSource::File(path) => decode_file(Path::new(path.strip_prefix("file://").unwrap_or(path))),
        ImageSource::Rgba { width, height, data } => RgbaImage::from_raw(*width, *height, data.clone())
            .map(DynamicImage::ImageRgba8)
            .ok_or_else(|| "pixels don't match the size".to_string()),
    }
}

fn decode_file(path: &Path) -> Result<DynamicImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let svg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg") || e.eq_ignore_ascii_case("svgz"))
        || bytes.starts_with(b"<?xml")
        || bytes.starts_with(b"<svg");
    if svg {
        return render_svg(&bytes).map_err(|e| format!("{}: {e}", path.display()));
    }
    image::load_from_memory(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Rasterizes an SVG so its larger side is [`SVG_SIZE`] pixels.
fn render_svg(bytes: &[u8]) -> Result<DynamicImage, String> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default(), &usvg::Resolvers::default()).map_err(|e| e.to_string())?;
    let size = tree.size();
    let scale = SVG_SIZE as f32 / size.width().max(size.height()).max(1.0);
    let (w, h) = ((size.width() * scale).ceil().max(1.0) as u32, (size.height() * scale).ceil().max(1.0) as u32);
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("empty SVG")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    // tiny-skia is premultiplied, `image` is straight alpha
    let mut data = pixmap.take();
    for px in data.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    RgbaImage::from_raw(w, h, data).map(DynamicImage::ImageRgba8).ok_or_else(|| "bad pixmap".into())
}

/// The icon theme to use: the configured one, else GTK's, else hicolor.
pub fn theme_name(config: &config::Config) -> String {
    if let Some(theme) = &config.icon_theme {
        return theme.clone();
    }
    for file in ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"] {
        let path = config::config_dir().parent().map(|d| d.join(file));
        if let Some(text) = path.and_then(|p| std::fs::read_to_string(p).ok())
            && let Some(theme) = text.lines().find_map(|l| l.trim().strip_prefix("gtk-icon-theme-name").map(|v| v.trim_start_matches([' ', '=']).trim().to_string()))
        {
            return theme;
        }
    }
    "hicolor".into()
}

/// Directories holding icon themes, most important first.
fn icon_dirs() -> Vec<PathBuf> {
    let home = config::home();
    let data_home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"));
    let data_dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let mut dirs = vec![home.join(".icons"), data_home.join("icons")];
    dirs.extend(data_dirs.split(':').filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("icons")));
    dirs
}

/// The parents of a theme from its `index.theme`.
fn inherits(theme: &str, dirs: &[PathBuf]) -> Vec<String> {
    dirs.iter()
        .filter_map(|d| std::fs::read_to_string(d.join(theme).join("index.theme")).ok())
        .find_map(|text| text.lines().find_map(|l| l.strip_prefix("Inherits=").map(|v| v.split(',').map(|s| s.trim().to_string()).collect())))
        .unwrap_or_default()
}

/// How good a candidate file is: scalable first, then by size.
fn rank(path: &Path) -> u32 {
    if path.extension().is_some_and(|e| e == "svg") {
        return 10_000;
    }
    // directories like 48x48 or 48x48@2
    path.components()
        .filter_map(|c| c.as_os_str().to_str())
        .filter_map(|c| c.split(['x', '@']).next()?.parse::<u32>().ok())
        .max()
        .unwrap_or(1)
}

/// Finds an icon by name in a theme, its parents, hicolor and pixmaps.
pub fn find_icon(name: &str, theme: &str) -> Option<PathBuf> {
    type Cache = HashMap<(String, String), Option<PathBuf>>;
    static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
    let key = (name.to_string(), theme.to_string());
    if let Some(found) = CACHE.lock().ok()?.get_or_insert_with(HashMap::new).get(&key) {
        return found.clone();
    }
    let found = search(name, theme);
    CACHE.lock().ok()?.get_or_insert_with(HashMap::new).insert(key, found.clone());
    found
}

fn search(name: &str, theme: &str) -> Option<PathBuf> {
    let dirs = icon_dirs();
    let mut themes = vec![theme.to_string()];
    let mut i = 0;
    // breadth first through the parents
    while i < themes.len() && i < 8 {
        for parent in inherits(&themes[i], &dirs) {
            if !themes.contains(&parent) {
                themes.push(parent);
            }
        }
        i += 1;
    }
    if !themes.iter().any(|t| t == "hicolor") {
        themes.push("hicolor".into());
    }
    let files = [format!("{name}.svg"), format!("{name}.png")];
    for theme in &themes {
        let mut best: Option<PathBuf> = None;
        for dir in dirs.iter().map(|d| d.join(theme)).filter(|d| d.is_dir()) {
            walk(&dir, 3, &mut |path| {
                if path.file_name().and_then(|f| f.to_str()).is_some_and(|f| files.iter().any(|n| n == f))
                    && best.as_ref().is_none_or(|b| rank(path) > rank(b))
                {
                    best = Some(path.to_path_buf());
                }
            });
        }
        if best.is_some() {
            return best;
        }
    }
    let pixmaps = PathBuf::from("/usr/share/pixmaps");
    files.iter().map(|f| pixmaps.join(f)).find(|p| p.is_file())
}

fn walk(dir: &Path, depth: u32, found: &mut dyn FnMut(&Path)) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                walk(&path, depth - 1, found);
            }
        } else {
            found(&path);
        }
    }
}

/// The (upper, lower) pixel colors of half-block cells, row by row;
/// `None` is transparent.
pub type HalfBlocks = Vec<(Option<[u8; 3]>, Option<[u8; 3]>)>;

/// A picture as `width` x `height` half-block cells: the colors of the
/// upper and lower pixel of each, row by row, cropped to fill. `None` for
/// a transparent pixel.
pub fn half_blocks(image: &DynamicImage, width: u16, height: u16) -> HalfBlocks {
    let (w, h) = (u32::from(width), u32::from(height) * 2);
    if w == 0 || h == 0 || image.width() == 0 || image.height() == 0 {
        return Vec::new();
    }
    // crop the source to the cells' shape (cells are twice as tall as wide,
    // two pixels each: square pixels)
    let (iw, ih) = (u64::from(image.width()), u64::from(image.height()));
    let (cw, ch) = if iw * u64::from(h) > ih * u64::from(w) { (ih * u64::from(w) / u64::from(h), ih) } else { (iw, iw * u64::from(h) / u64::from(w)) };
    let cropped = image.crop_imm(((iw - cw) / 2) as u32, ((ih - ch) / 2) as u32, cw.max(1) as u32, ch.max(1) as u32);
    let small = cropped.resize_exact(w, h, image::imageops::FilterType::Triangle).to_rgba8();
    let pixel = |x: u32, y: u32| {
        let p = small.get_pixel(x, y).0;
        (p[3] >= 128).then_some([p[0], p[1], p[2]])
    };
    let mut cells = Vec::with_capacity((w * u32::from(height)) as usize);
    for row in 0..u32::from(height) {
        for x in 0..w {
            cells.push((pixel(x, row * 2), pixel(x, row * 2 + 1)));
        }
    }
    cells
}

#[cfg(test)]
mod tests {
    #[test]
    fn half_blocks_crop_and_split() {
        // a 4x2 picture: left half red, right half blue; top row opaque, bottom transparent
        let mut img = RgbaImage::new(4, 2);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let color = if x < 2 { [255, 0, 0] } else { [0, 0, 255] };
            *p = image::Rgba([color[0], color[1], color[2], if y == 0 { 255 } else { 0 }]);
        }
        let cells = half_blocks(&DynamicImage::ImageRgba8(img), 4, 1);
        assert_eq!(cells.len(), 4);
        assert_eq!(cells[0], (Some([255, 0, 0]), None));
        assert_eq!(cells[3].0, Some([0, 0, 255]));
        assert!(half_blocks(&DynamicImage::new_rgba8(4, 4), 0, 3).is_empty());
        assert_eq!(half_blocks(&DynamicImage::new_rgba8(9, 3), 2, 2).len(), 4);
    }

    use super::*;

    #[test]
    fn ranks_scalable_and_large_icons_first() {
        assert!(rank(Path::new("/i/hicolor/scalable/apps/x.svg")) > rank(Path::new("/i/hicolor/512x512/apps/x.png")));
        assert!(rank(Path::new("/i/hicolor/64x64/apps/x.png")) > rank(Path::new("/i/hicolor/16x16/apps/x.png")));
        assert_eq!(rank(Path::new("/i/hicolor/48x48@2/apps/x.png")), 48);
    }

    #[test]
    fn decodes_pixels_and_svg() {
        let rgba = ImageSource::Rgba { width: 2, height: 1, data: vec![255; 8] };
        assert_eq!(load(&rgba, "hicolor").unwrap().width(), 2);
        assert!(load(&ImageSource::Rgba { width: 3, height: 3, data: vec![0; 4] }, "hicolor").is_err());
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20"><rect width="10" height="20" fill="red"/></svg>"#;
        let image = render_svg(svg).unwrap();
        assert_eq!((image.width(), image.height()), (128, 256));
        assert_eq!(image.to_rgba8().get_pixel(64, 128).0, [255, 0, 0, 255]);
        assert!(load(&ImageSource::Icon("surely-no-such-icon-xyz".into()), "hicolor").is_err());
    }
}
