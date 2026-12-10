//! Audio: output and input devices, and the applications playing or recording.

use super::*;

impl ControlCenter {
    pub(super) fn draw_audio(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(audio) = ctx.state::<Audio>() else { return };
        if !audio.available {
            heading(buf, 3, "PipeWire isn't running", &theme);
            return;
        }
        let mut y = 2;
        let mut row = 0;
        for (title, list, kind) in [("outputs", &audio.sinks, SINK), ("inputs", &audio.sources, SOURCE)] {
            heading(buf, y, title, &theme);
            y += 1;
            for (i, device) in list.iter().enumerate() {
                if y >= area.height {
                    return;
                }
                let mark = if device.is_default { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
                let volume = if device.muted { "muted".to_string() } else { format!("{:.0}%", device.volume * 100.0) };
                let name = ellipsize(&device.description, (area.width as usize).saturating_sub(12));
                ui.row(buf, Rect::new(0, y, area.width, 1), Line::from(vec![mark, ui.text(name), ui.dim(format!("  {volume}"))]), id(kind, i), row == self.selected);
                y += 1;
                row += 1;
            }
            y += 1;
        }
        heading(buf, y, "applications", &theme);
        y += 1;
        for (i, stream) in audio.streams.iter().enumerate() {
            if y >= area.height {
                return;
            }
            let dir = if stream.direction == Direction::Record { theme.icons().mic } else { theme.icons().volume };
            let label = format!(" {dir} {}", ellipsize(&format!("{}: {}", stream.app, stream.title), (area.width as usize).saturating_sub(10)));
            let volume = if stream.muted { "muted".to_string() } else { format!("{:.0}%", stream.volume * 100.0) };
            ui.row(buf, Rect::new(0, y, area.width, 1), Line::from(vec![ui.text(label), ui.dim(format!("  {volume}"))]), id(STREAM, i), false);
            y += 1;
        }
        if audio.streams.is_empty() && y < area.height {
            buf.set_stringn(1, y, "no application plays or records", area.width as usize, theme.dimmed());
        }
    }
}
