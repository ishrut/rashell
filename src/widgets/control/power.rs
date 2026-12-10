//! Power: batteries, the power profile, and the session (lock, suspend, log out, …).

use super::*;

impl ControlCenter {
    pub(super) fn draw_power(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let mut y = 2;
        if let Some(power) = ctx.state::<Power>() {
            for battery in &power.batteries {
                if y >= area.height {
                    break;
                }
                let time = battery.time_to_empty.filter(|_| battery.state == "discharging").or(battery.time_to_full).map(|t| format!("  {} left", duration(t))).unwrap_or_default();
                let label = format!(" {} {:.0}%  {}{time}", if battery.state == "charging" { theme.icons().charging } else { theme.icons().battery }, battery.percent, battery.state);
                let health = battery.capacity.map(|c| format!("  health {c:.0}%")).unwrap_or_default();
                let name = if battery.system { health } else { format!("  {}{health}", battery.name) };
                let color = if battery.percent < 15.0 { theme.red } else { theme.fg };
                buf.set_line(0, y, &Line::from(vec![Span::styled(label, Style::new().fg(color)), ui.dim(name)]), area.width);
                y += 1;
            }
            if power.batteries.is_empty() && y < area.height {
                buf.set_stringn(1, y, "no battery: on mains power", area.width as usize, theme.dimmed());
                y += 1;
            }
            y += 1;
            if !power.profiles.is_empty() && y < area.height {
                heading(buf, y, "power profile", &theme);
                y += 1;
                let mut x = 1;
                for (i, profile) in power.profiles.iter().enumerate() {
                    x += ui.button(buf, x, y, profile, id(PROFILE, i), power.profile.as_ref() == Some(profile)) + 1;
                }
                y += 2;
            }
        }
        if y < area.height {
            heading(buf, y, "session", &theme);
            y += 1;
            let mut x = 1;
            for (i, (label, _)) in SESSIONS.iter().enumerate() {
                let label = if self.armed == Some(i) { format!("{label}?") } else { label.to_string() };
                let w = label.chars().count() as u16 + 2;
                if x + w > area.width {
                    x = 1;
                    y += 1;
                }
                x += ui.button(buf, x, y, &label, id(SESSION, i), self.armed == Some(i)) + 1;
            }
        }
    }
}
