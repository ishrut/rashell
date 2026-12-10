//! Wallpaper: the one in use, previous and next, the picker, and every wallpaper.

use super::*;

impl ControlCenter {
    /// The wallpaper in use, previous and next, the picker, and every
    /// wallpaper to choose from.
    pub(super) fn draw_wallpaper(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(shell) = ctx.state::<Shell>() else { return };
        let mut y = 2;
        if y < area.height {
            let buttons = ["◀ prev", "next ▶", "picker"];
            let width: u16 = buttons.iter().map(|b| b.chars().count() as u16 + 3).sum();
            buf.set_line(1, y, &Line::from(vec![ui.dim("now  "), Span::styled(shell.wallpaper.clone(), theme.text().add_modifier(Modifier::BOLD))]), area.width.saturating_sub(width + 2));
            let mut x = area.width.saturating_sub(width);
            for (i, label) in buttons.iter().enumerate() {
                x += ui.button(buf, x, y, label, id(WALLPAPER_NAV, i), false) + 1;
            }
        }
        y += 2;
        heading(buf, y, "wallpapers", &theme);
        y += 1;
        let rows = area.height.saturating_sub(y) as usize;
        let total = shell.wallpapers.len();
        let first = self.first_row(total, rows);
        let width = area.width.saturating_sub(u16::from(total > rows));
        crate::widgets::kit::ui::scrollbar(buf, Rect::new(width, y, 1, rows as u16), first, rows, total, theme.accent, theme.border);
        for (i, name) in shell.wallpapers.iter().enumerate().skip(first).take(rows) {
            let mark = if *name == shell.wallpaper { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            let line = Line::from(vec![mark, ui.text(ellipsize(name, (width as usize).saturating_sub(4)))]);
            ui.row(buf, Rect::new(0, y, width, 1), line, id(WALLPAPER, i), i == self.selected);
            y += 1;
        }
        if shell.wallpapers.is_empty() && y < area.height {
            buf.set_stringn(1, y, "no wallpapers", area.width as usize, theme.dimmed());
        }
    }
}
