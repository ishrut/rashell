//! Wallpaper: the one in use, previous and next, the picker; a folder of
//! pictures to choose from, shown as previews; and the built-in scenes.

use super::*;

/// A picture's tile: its preview, its name under it, a gap.
pub(super) const TILE: (u16, u16) = (12, 6);
const PREVIEW: (u16, u16) = (10, 4);

/// The file name of a path.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The file name without its extension, for a tile.
fn stem(path: &str) -> &str {
    let name = file_name(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

impl ControlCenter {
    /// The wallpaper in use, previous and next, the picker; the folder of
    /// pictures; then its pictures as previews, or the scenes.
    pub(super) fn draw_wallpaper(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(shell) = ctx.state::<Shell>() else { return };
        let mut y = 2;
        if y < area.height {
            let icons = theme.icons();
            let buttons = [format!("{} prev", icons.back), format!("next {}", icons.forward), format!("{} picker", icons.picker)];
            let width: u16 = buttons.iter().map(|b| b.chars().count() as u16 + 3).sum();
            let now = if shell.wallpaper.contains('/') { file_name(&shell.wallpaper).to_string() } else { shell.wallpaper.clone() };
            buf.set_line(1, y, &Line::from(vec![Span::styled(format!("{}  ", icons.image), Style::new().fg(theme.accent)), Span::styled(now, theme.text().add_modifier(Modifier::BOLD))]), area.width.saturating_sub(width + 2));
            let mut x = area.width.saturating_sub(width);
            for (i, label) in buttons.iter().enumerate() {
                x += ui.button(buf, x, y, label, id(WALLPAPER_NAV, i), false) + 1;
            }
        }
        y += 2;
        // the folder of pictures: click to type a path, Enter to apply
        if y < area.height {
            buf.set_stringn(1, y, theme.icons().folder, 6, Style::new().fg(theme.accent));
            let field = Rect::new(8, y, area.width.saturating_sub(9), 1).intersection(area);
            let (text, style) = match &self.folder_edit {
                Some(text) => (format!(" {text}▏"), Style::new().fg(theme.fg).bg(theme.surface)),
                None if shell.wallpaper_folder.is_empty() => (" click to choose a folder of pictures".to_string(), Style::new().fg(theme.dim).bg(theme.surface)),
                None => (format!(" {}", shell.wallpaper_folder), Style::new().fg(theme.fg).bg(theme.surface)),
            };
            buf.set_style(field, style);
            let shown = if self.folder_edit.is_some() {
                // the end of what is typed stays in view
                let room = field.width as usize;
                text.chars().skip(text.chars().count().saturating_sub(room)).collect::<String>()
            } else {
                ellipsize(&text, field.width as usize)
            };
            buf.set_stringn(field.x, y, shown, field.width as usize, style);
            ui.hit(field, id(FOLDER, 0));
        }
        y += 1;
        if let Some(error) = &self.folder_error
            && y < area.height
        {
            buf.set_stringn(8, y, error, area.width.saturating_sub(8) as usize, Style::new().fg(theme.red));
        }
        y += 1;
        // what the list shows
        if y < area.height {
            let icons = theme.icons();
            let x = 1 + ui.button(buf, 1, y, &format!("{} pictures", icons.image), id(WALL_LIST, 0), !self.show_scenes) + 1;
            ui.button(buf, x, y, &format!("{} scenes", icons.palette), id(WALL_LIST, 1), self.show_scenes);
        }
        y += 2;
        let room = Rect::new(0, y, area.width, area.height.saturating_sub(y));
        if self.show_scenes {
            self.draw_scenes(shell, room, buf, ui);
        } else {
            self.draw_pictures(ctx, shell, room, buf, ui);
        }
    }

    /// The folder's pictures as previews, in tiles.
    fn draw_pictures(&self, ctx: &Ctx<Self>, shell: &Shell, area: Rect, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        if area.is_empty() {
            return;
        }
        let hint = if shell.wallpaper_folder.is_empty() {
            Some("Choose a folder above: its pictures show here")
        } else if shell.pictures.is_empty() {
            Some("No pictures in this folder (png, jpg, svg)")
        } else {
            None
        };
        if let Some(hint) = hint {
            ui.empty(buf, area, theme.icons().image, hint);
            return;
        }
        let total = shell.pictures.len();
        let cols = (area.width.saturating_sub(1) / TILE.0).max(1) as usize;
        let rows = (area.height / TILE.1).max(1) as usize;
        let total_rows = total.div_ceil(cols);
        let first = self.first_row(total_rows, rows);
        self.grid.set((cols, rows));
        crate::widgets::kit::ui::scrollbar(buf, Rect::new(area.right().saturating_sub(1), area.y, 1, area.height), first, rows, total_rows, theme.accent, theme.border);
        for (i, path) in shell.pictures.iter().enumerate().skip(first * cols).take(rows * cols) {
            let (col, row) = ((i % cols) as u16, (i / cols - first) as u16);
            let tile = Rect::new(area.x + col * TILE.0, area.y + row * TILE.1, TILE.0, TILE.1 - 1).intersection(area);
            if tile.is_empty() {
                continue;
            }
            let current = *path == shell.wallpaper;
            if ui.hovered(tile) {
                buf.set_style(tile, theme.hover());
            }
            let preview = Rect::new(tile.x + 1, tile.y, PREVIEW.0, PREVIEW.1).intersection(area);
            match ctx.images_for_source(&ImageSource::File(path.clone())).filter(|id| ctx.image_ready(*id) == Some(true)) {
                Some(id) if !preview.is_empty() => ui.image(buf, preview, id),
                _ => {
                    if preview.height > 1 {
                        buf.set_stringn(preview.x + PREVIEW.0 / 2 - 1, preview.y + PREVIEW.1 / 2 - 1, "…", 1, theme.dimmed());
                    }
                }
            }
            if tile.height > PREVIEW.1 {
                let name = ellipsize(stem(path), (TILE.0 - 2) as usize);
                let style = if current { Style::new().fg(theme.accent).add_modifier(Modifier::BOLD) } else { theme.dimmed() };
                buf.set_stringn(tile.x + 1, tile.y + PREVIEW.1, if current { format!("● {}", ellipsize(stem(path), (TILE.0 - 4) as usize)) } else { name }, (TILE.0 - 1) as usize, style);
            }
            ui.hit(tile, id(PICTURE, i));
        }
    }

    /// The built-in scenes and the custom wallpapers, as a list.
    fn draw_scenes(&self, shell: &Shell, area: Rect, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let rows = area.height as usize;
        let total = shell.wallpapers.len();
        let first = self.first_row(total, rows);
        let width = area.width.saturating_sub(u16::from(total > rows));
        crate::widgets::kit::ui::scrollbar(buf, Rect::new(width, area.y, 1, rows as u16), first, rows, total, theme.accent, theme.border);
        for (row, (i, name)) in shell.wallpapers.iter().enumerate().skip(first).take(rows).enumerate() {
            let mark = if *name == shell.wallpaper { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            let line = Line::from(vec![mark, ui.text(ellipsize(name, (width as usize).saturating_sub(4)))]);
            ui.row(buf, Rect::new(0, area.y + row as u16, width, 1), line, id(WALLPAPER, i), i == self.selected);
        }
    }

    /// Loads the previews of the pictures in view (and a row ahead).
    pub(super) fn load_previews(&self, ctx: &mut Ctx<Self>) {
        let Some(pictures) = ctx.state::<Shell>().map(|s| s.pictures.clone()) else { return };
        let (cols, rows) = self.grid.get();
        let start = self.scroll * cols;
        for path in pictures.iter().skip(start).take((rows + 1) * cols) {
            ctx.load_image(ImageSource::File(path.clone()));
        }
    }

    /// Keys while the folder field is being typed into.
    pub(super) fn edit_folder(&mut self, ctx: &mut Ctx<Self>, key: &Key) {
        let Some(text) = &mut self.folder_edit else { return };
        match key.code {
            KeyCode::Esc => self.folder_edit = None,
            KeyCode::Backspace => {
                text.pop();
            }
            KeyCode::Enter => {
                let path = self.folder_edit.take().unwrap_or_default();
                match ctx.act(ShellAction::WallpaperFolder(path)) {
                    Ok(_) => {
                        self.folder_error = None;
                        self.show_scenes = false;
                        self.scroll = 0;
                    }
                    Err(e) => self.folder_error = Some(e),
                }
            }
            KeyCode::Char(c) if key.modifiers & (Key::CTRL | Key::ALT) == 0 => text.push(c),
            _ => {}
        }
    }
}
