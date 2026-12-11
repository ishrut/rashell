//! Theme: dark or light, and every palette with its colors.

use super::*;

impl ControlCenter {
    /// Dark or light, and the palettes with their colors.
    pub(super) fn draw_theme(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(shell) = ctx.state::<Shell>() else { return };
        let icons = theme.icons();
        let mut y = 2;
        if y < area.height {
            let mut x = 1;
            for (i, mode) in MODES.iter().enumerate() {
                let icon = if *mode == "dark" { icons.moon } else { icons.sun };
                x += ui.button(buf, x, y, &format!("{icon} {mode}"), id(THEME_MODE, i), shell.theme_mode == *mode) + 1;
            }
            if shell.theme_chosen {
                let label = format!("{} back to config", icons.refresh);
                ui.button(buf, area.width.saturating_sub(label.chars().count() as u16 + 3), y, &label, id(THEME_RESET, 0), false);
            }
        }
        y += 2;
        ui.heading(buf, 0, y, area.width, icons.palette, "Palettes");
        y += 1;
        let rows = area.height.saturating_sub(y) as usize;
        let total = shell.palettes.len();
        let first = self.first_row(total, rows);
        // a column for the scrollbar when they don't all fit
        let width = area.width.saturating_sub(u16::from(total > rows));
        crate::widgets::kit::ui::scrollbar(buf, Rect::new(width, y, 1, rows as u16), first, rows, total, theme.accent, theme.border);
        let swatches = 9 * 2;
        for (i, palette) in shell.palettes.iter().enumerate().skip(first).take(rows) {
            let in_use = palette.name == shell.palette || palette.family == shell.palette;
            let mark = if in_use { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            let kind = if palette.name == "wallpaper" { "from the wallpaper" } else if palette.dark { "" } else { "light" };
            let name_w = (width as usize).saturating_sub(swatches + 6);
            let line = Line::from(vec![mark, ui.text(format!("{:<w$}", ellipsize(&palette.name, name_w.saturating_sub(kind.len() + 1)), w = name_w.saturating_sub(kind.len()))), ui.dim(kind.to_string())]);
            let rect = Rect::new(0, y, width, 1);
            ui.row(buf, rect, line, id(PALETTE, i), i == self.selected);
            // the colors, as blocks
            let x0 = width.saturating_sub(swatches as u16 + 1);
            for (k, color) in palette.colors.iter().enumerate() {
                let x = x0 + k as u16 * 2;
                if x + 2 <= width {
                    let c = Color::Rgb((color >> 16) as u8, (color >> 8) as u8, *color as u8);
                    buf.set_string(x, y, "██", Style::new().fg(c));
                }
            }
            y += 1;
        }
    }
}
