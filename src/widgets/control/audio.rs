//! Audio: output and input devices, and the applications playing or recording.

use super::*;

impl ControlCenter {
    pub(super) fn draw_audio(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let icons = theme.icons();
        let area = buf.area;
        let Some(audio) = ctx.state::<Audio>() else { return };
        if !audio.available {
            ui.empty(buf, Rect::new(0, 2, area.width, area.height.saturating_sub(2)), icons.muted, "PipeWire isn't running");
            return;
        }
        let level = |volume: f32, muted: bool| if muted { "muted".to_string() } else { format!("{:.0}%", volume * 100.0) };
        let mut y = 2;
        let mut row = 0;
        for (icon, title, list, kind) in [(icons.speaker, "Outputs", &audio.sinks, SINK), (icons.mic, "Inputs", &audio.sources, SOURCE)] {
            ui.heading(buf, 0, y, area.width, icon, title);
            y += 1;
            for (i, device) in list.iter().enumerate() {
                if y >= area.height {
                    return;
                }
                // the default device is green
                let color = if device.is_default { theme.green } else { theme.dim };
                let detail = ui.dim(level(device.volume, device.muted));
                ui.item(buf, Rect::new(0, y, area.width, 1), Span::styled(icon, Style::new().fg(color)), ui.text(device.description.clone()), detail, id(kind, i), row == self.selected);
                y += 1;
                row += 1;
            }
            y += 1;
        }
        ui.heading(buf, 0, y, area.width, icons.music, "Applications");
        y += 1;
        for (i, stream) in audio.streams.iter().enumerate() {
            if y >= area.height {
                return;
            }
            let icon = if stream.direction == Direction::Record { icons.mic } else { icons.music };
            let label = if stream.title.is_empty() { stream.app.clone() } else { format!("{}: {}", stream.app, stream.title) };
            ui.item(buf, Rect::new(0, y, area.width, 1), Span::styled(icon, Style::new().fg(theme.accent)), ui.text(label), ui.dim(level(stream.volume, stream.muted)), id(STREAM, i), false);
            y += 1;
        }
        if audio.streams.is_empty() {
            ui.empty(buf, Rect::new(0, y, area.width, area.height.saturating_sub(y)), icons.music, "Nothing plays or records");
        }
    }
}
