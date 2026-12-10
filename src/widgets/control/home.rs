//! Home: who and when, quick toggles, sliders, what plays, the weather and the next events.

use super::*;

impl ControlCenter {
    pub(super) fn draw_home(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let mut y = 2;
        // who and when
        let shell = ctx.state::<Shell>();
        let who = shell.map(|s| format!(" {}@{}", s.user, s.host)).unwrap_or_default();
        let now = Local::now().format("%a %d %b  %H:%M").to_string();
        if y < area.height {
            buf.set_stringn(0, y, &who, area.width as usize, Style::new().fg(theme.fg).add_modifier(Modifier::BOLD));
            let x = area.width.saturating_sub(now.chars().count() as u16 + 1);
            buf.set_stringn(x, y, &now, area.width.saturating_sub(x) as usize, theme.dimmed());
        }
        y += 2;
        // quick toggles, four per row
        let per_row = 4u16;
        let cell = (area.width.saturating_sub(1) / per_row).max(1);
        for (i, toggle) in TOGGLES.iter().enumerate() {
            let (row, col) = (i as u16 / per_row, i as u16 % per_row);
            let rect = Rect::new(1 + col * cell, y + row * 2, cell.saturating_sub(1), 1).intersection(area);
            if rect.is_empty() {
                continue;
            }
            let (on, label) = self.toggle_on(ctx, *toggle);
            let style = match (on, ui.hovered(rect)) {
                (true, _) => Style::new().fg(theme.bg).bg(theme.accent).add_modifier(Modifier::BOLD),
                (false, true) => theme.hover(),
                (false, false) => Style::new().fg(theme.fg).bg(theme.surface),
            };
            buf.set_style(rect, style);
            let text = ellipsize(&label, rect.width.saturating_sub(2) as usize);
            let x = rect.x + rect.width.saturating_sub(text.chars().count() as u16) / 2;
            buf.set_stringn(x, rect.y, text, rect.right().saturating_sub(x) as usize, style);
            ui.hit(rect, id(TOGGLE, i));
        }
        y += 4;
        // sliders
        self.bars.clear();
        for (i, slider) in SLIDERS.iter().enumerate() {
            let Some((value, muted, icon)) = self.slider(ctx, *slider) else { continue };
            if y >= area.height {
                break;
            }
            let bar = draw_slider(buf, ui, Rect::new(0, y, area.width, 1), icon, value, muted, id(SLIDER, i));
            if i < 2 {
                ui.hit(Rect::new(0, y, 3, 1).intersection(area), id(MUTE, i));
            }
            self.bars.push((id(SLIDER, i), bar));
            y += 1;
        }
        y += 1;
        // what plays
        if let Some(player) = ctx.state::<Media>().and_then(|m| m.players.iter().find(|p| Some(&p.id) == m.current.as_ref()).or(m.players.first())) {
            if y < area.height {
                let icons = theme.icons();
                let title = format!(" {} {} — {}", icons.music, player.title, player.artist);
                buf.set_stringn(0, y, ellipsize(&title, area.width.saturating_sub(12) as usize), area.width as usize, theme.text());
                let mut x = area.width.saturating_sub(11);
                for (i, glyph) in [icons.prev, if player.status == "Playing" { icons.pause } else { icons.play }, icons.next].iter().enumerate() {
                    x += ui.button(buf, x, y, glyph, id(MEDIA, i), false);
                }
            }
            y += 2;
        }
        // the weather and what comes
        if let Some(Ok(report)) = &self.weather
            && y < area.height
        {
            let (glyph, text) = describe(report.code);
            let line = format!(" {glyph} {:.0}°  {text} in {}", report.temperature, report.place);
            buf.set_stringn(0, y, ellipsize(&line, area.width as usize), area.width as usize, theme.text());
            y += 1;
        }
        for event in self.upcoming().take(3) {
            if y >= area.height {
                break;
            }
            let when = if event.all_day { event.start.format("%a %d").to_string() } else { event.start.format("%a %d %H:%M").to_string() };
            let line = Line::from(vec![Span::styled(format!(" {} ", theme.icons().calendar), Style::new().fg(theme.accent)), ui.dim(format!("{when}  ")), ui.text(event.summary.clone())]);
            buf.set_line(0, y, &line, area.width);
            y += 1;
        }
    }
}
