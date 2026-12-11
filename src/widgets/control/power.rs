//! Power: batteries, the power profile, and the session (lock, suspend, log out, …).

use super::*;

impl ControlCenter {
    pub(super) fn draw_power(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let icons = theme.icons();
        let area = buf.area;
        let mut y = 2;
        if let Some(power) = ctx.state::<Power>() {
            ui.heading(buf, 0, y, area.width, icons.battery, "Batteries");
            y += 1;
            for battery in &power.batteries {
                if y >= area.height {
                    break;
                }
                let charging = battery.state == "charging";
                let color = if battery.percent < 15.0 { theme.red } else if charging { theme.green } else { theme.accent };
                let icon = Span::styled(if charging { icons.charging } else { icons.battery }, Style::new().fg(color));
                let name = if battery.system { "Battery".to_string() } else { battery.name.clone() };
                let time = battery.time_to_empty.filter(|_| battery.state == "discharging").or(battery.time_to_full).map(|t| format!("{} left · ", duration(t))).unwrap_or_default();
                let health = battery.capacity.map(|c| format!(" · health {c:.0}%")).unwrap_or_default();
                let label = ui.text(format!("{name}  {:.0}%", battery.percent));
                ui.item(buf, Rect::new(0, y, area.width, 1), icon, label, ui.dim(format!("{time}{}{health}", battery.state)), u64::MAX, false);
                y += 1;
            }
            if power.batteries.is_empty() && y < area.height {
                ui.item(buf, Rect::new(0, y, area.width, 1), Span::styled(icons.plug, Style::new().fg(theme.green)), ui.text("On mains power"), Span::raw(""), u64::MAX, false);
                y += 1;
            }
            y += 1;
            if !power.profiles.is_empty() && y < area.height {
                ui.heading(buf, 0, y, area.width, icons.balanced, "Power profile");
                y += 1;
                let mut x = 1;
                for (i, profile) in power.profiles.iter().enumerate() {
                    let icon = match profile.as_str() {
                        "power-saver" => icons.power_saver,
                        "performance" => icons.performance,
                        _ => icons.balanced,
                    };
                    x += ui.button(buf, x, y, &format!("{icon} {}", profile.replace('-', " ")), id(PROFILE, i), power.profile.as_ref() == Some(profile)) + 1;
                }
                y += 2;
            }
        }
        if y < area.height {
            ui.heading(buf, 0, y, area.width, icons.power, "Session");
            y += 1;
            let mut x = 1;
            for (i, (label, session)) in SESSIONS.iter().enumerate() {
                let icon = match session {
                    Session::Lock => icons.lock,
                    Session::Suspend => icons.sleep,
                    Session::Hibernate => icons.hibernate,
                    Session::Logout => icons.logout,
                    Session::Reboot => icons.reboot,
                    Session::Poweroff => icons.power,
                };
                let label = if self.armed == Some(i) { format!("{icon} {label}?") } else { format!("{icon} {label}") };
                let w = label.chars().count() as u16 + 2;
                if x + w > area.width {
                    x = 1;
                    y += 2;
                }
                x += ui.button(buf, x, y, &label, id(SESSION, i), self.armed == Some(i)) + 1;
            }
        }
    }
}
