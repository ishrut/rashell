//! Image wallpapers: a picture filling the output, cropped to its shape,
//! drawn with raclettui's image widget at the window's pixel size.

use std::path::{Path, PathBuf};

use image::DynamicImage;
use raclettui::widgets::image::{FontSize, Image, Picker, Protocol, Resize};
use ratatui::buffer::Buffer;
use ratatui::layout::{Rect, Size};
use ratatui::widgets::Widget;

use super::{Ctx, Scene};

/// Extensions of the pictures that can be wallpapers.
pub const EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "svg"];

pub fn is_image(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The file of an image wallpaper: a path (`~/` allowed), or a picture in
/// the wallpaper directory.
pub fn path_of(name: &str, dir: &Path) -> Option<PathBuf> {
    let path = match name.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
        None if name.starts_with('/') => PathBuf::from(name),
        None => dir.join(name),
    };
    (is_image(&path) && path.is_file()).then_some(path)
}

/// `image`'s part of `area` (in cells of `cell` pixels) that covers it
/// without stretching: the centre, cropped to the area's shape.
fn cover(image: &DynamicImage, area: Rect, cell: (u32, u32)) -> DynamicImage {
    let (w, h) = (u64::from(area.width) * u64::from(cell.0), u64::from(area.height) * u64::from(cell.1));
    let (iw, ih) = (u64::from(image.width()), u64::from(image.height()));
    if w == 0 || h == 0 || iw == 0 || ih == 0 {
        return image.clone();
    }
    // crop the side that is too long
    let (cw, ch) = if iw * h > ih * w { (ih * w / h, ih) } else { (iw, iw * h / w) };
    image.crop_imm(((iw - cw) / 2) as u32, ((ih - ch) / 2) as u32, cw.max(1) as u32, ch.max(1) as u32)
}

pub struct ImageScene {
    /// The picture's file, read again if the area ever changes.
    path: Option<PathBuf>,
    /// The picture as decoded, only until it is scaled: then the scaled
    /// copy is all that's kept.
    image: Option<DynamicImage>,
    cell: (u32, u32),
    /// The picture scaled for an area and cell size.
    scaled: Option<(Rect, (u32, u32), Protocol)>,
}

fn decode(path: &Path) -> Result<DynamicImage, String> {
    crate::images::load(&crate::widgets::kit::image::ImageSource::File(path.to_string_lossy().into_owned()), "hicolor")
}

impl ImageScene {
    pub fn load(path: &Path) -> Result<Self, String> {
        Ok(Self { image: Some(decode(path)?), path: Some(path.to_path_buf()), cell: (8, 16), scaled: None })
    }
}

impl Scene for ImageScene {
    fn animated(&self) -> bool {
        false
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        if area.is_empty() {
            return;
        }
        self.cell = cx.cell;
        // lost: a new window needed the pixels after they were released
        let fresh = self.scaled.as_ref().is_none_or(|(a, c, p)| *a != area || *c != self.cell || p.is_lost());
        if fresh {
            let image = match (self.image.take(), &self.path) {
                (Some(image), _) => image,
                (None, Some(path)) => match decode(path) {
                    Ok(image) => image,
                    Err(e) => {
                        crate::core::log::warn!("the wallpaper picture: {e}");
                        return;
                    }
                },
                (None, None) => return,
            };
            let picture = cover(&image, area, self.cell);
            drop(image);
            let mut picker = Picker::from_fontsize(FontSize::from(self.cell));
            picker.set_release_after_upload(true);
            match picker.new_protocol(picture, Size::new(area.width, area.height), Resize::Scale(None)) {
                Ok(protocol) => self.scaled = Some((area, self.cell, protocol)),
                Err(e) => {
                    crate::core::log::warn!("the wallpaper picture: {e}");
                    return;
                }
            }
        }
        if let Some((_, _, protocol)) = &self.scaled {
            Image::new(protocol).allow_clipping(true).render(area, buf);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_to_cover() {
        let wide = DynamicImage::new_rgba8(400, 100);
        // a 10x10 area of 8x16 cells is 80x160 pixels: a tall shape
        let cropped = cover(&wide, Rect::new(0, 0, 10, 10), (8, 16));
        assert_eq!((cropped.width(), cropped.height()), (50, 100));
        let tall = DynamicImage::new_rgba8(100, 400);
        let cropped = cover(&tall, Rect::new(0, 0, 20, 5), (8, 16));
        assert_eq!((cropped.width(), cropped.height()), (100, 50));
        assert!(is_image(Path::new("a/b.JPG")) && !is_image(Path::new("a.txt")));
    }

    #[test]
    fn draws_at_any_size() {
        let path = std::env::temp_dir().join(format!("rashell-wall-{}.png", std::process::id()));
        DynamicImage::new_rgba8(64, 32).save(&path).unwrap();
        let mut scene = ImageScene::load(&path).unwrap();
        let (theme, signals, params) = (crate::core::config::Theme::default(), crate::wallpaper::Signals::default(), toml::Table::new());
        for (w, h) in [(0, 0), (1, 1), (3, 2), (80, 24)] {
            let area = Rect::new(0, 0, w, h);
            let mut buf = Buffer::empty(area);
            scene.draw(&mut buf, area, &Ctx::simple(0.0, &theme, &signals, &params));
            // once scaled, only the scaled copy is kept
            assert!(area.is_empty() || (scene.image.is_none() && scene.scaled.is_some()));
        }
        let _ = std::fs::remove_file(&path);
    }
}
