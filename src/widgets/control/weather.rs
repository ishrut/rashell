//! Weather: the forecast of the next days.

use super::*;

impl ControlCenter {
    pub(super) fn draw_weather(&self, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let icons = theme.icons();
        let area = buf.area;
        let rest = Rect::new(0, 2, area.width, area.height.saturating_sub(2));
        let report = match &self.weather {
            Some(Ok(report)) => report,
            Some(Err(e)) => return ui.empty(buf, rest, icons.offline, &format!("No weather: {e}")),
            None => return ui.empty(buf, rest, icons.refresh, "Fetching the weather…"),
        };
        let (glyph, text) = describe(report.code);
        ui.heading(buf, 0, 2, area.width, icons.sun, &report.place);
        if area.height > 3 {
            let now = Line::from(vec![
                Span::styled(format!(" {glyph}  "), Style::new().fg(theme.accent)),
                Span::styled(format!("{:.0}°", report.temperature), theme.text().add_modifier(Modifier::BOLD)),
                ui.dim(format!("  {text}  ·  wind {:.0} km/h", report.wind)),
            ]);
            buf.set_line(0, 3, &now, area.width);
        }
        for (i, day) in report.days.iter().enumerate() {
            let y = 5 + i as u16;
            if y >= area.height {
                break;
            }
            let name = NaiveDate::parse_from_str(&day.date, "%Y-%m-%d").map(|d| d.format("%a %d").to_string()).unwrap_or_else(|_| day.date.clone());
            let (glyph, text) = describe(day.code);
            let detail = Span::styled(format!("{:.0}° / {:.0}°", day.max, day.min), theme.text());
            ui.item(buf, Rect::new(0, y, area.width, 1), Span::styled(glyph, Style::new().fg(theme.accent)), ui.text(format!("{name:<7} {text}")), detail, u64::MAX, false);
        }
    }
}
