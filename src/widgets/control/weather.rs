//! Weather: the forecast of the next days.

use super::*;

impl ControlCenter {
    pub(super) fn draw_weather(&self, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let report = match &self.weather {
            Some(Ok(report)) => report,
            Some(Err(e)) => return heading(buf, 3, &format!("no weather: {e}"), &theme),
            None => return heading(buf, 3, "fetching the weather…", &theme),
        };
        let (glyph, text) = describe(report.code);
        heading(buf, 3, &format!("{}  {glyph} {:.0}°  {text}  ·  wind {:.0} km/h", report.place, report.temperature, report.wind), &theme);
        for (i, day) in report.days.iter().enumerate() {
            let y = 5 + i as u16;
            if y >= area.height {
                break;
            }
            let name = NaiveDate::parse_from_str(&day.date, "%Y-%m-%d").map(|d| d.format("%a %d").to_string()).unwrap_or_else(|_| day.date.clone());
            let (glyph, text) = describe(day.code);
            let line = Line::from(vec![ui.dim(format!(" {name:<8}")), ui.text(format!("{glyph} {text:<15}")), Span::styled(format!("{:>4.0}°", day.max), Style::new().fg(theme.red)), ui.dim(" / "), Span::styled(format!("{:.0}°", day.min), Style::new().fg(theme.blue))]);
            buf.set_line(0, y, &line, area.width);
        }
    }
}
