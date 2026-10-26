use raclettui::events::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::{Content, Ctx, Draw, Flow, gauge};
use crate::services::audio;
use crate::ui::{self, Click};

pub struct Volume;

#[derive(Clone)]
pub enum Action {
    Set(f32),
    Mute,
    MicMute,
    Sink(u32),
}

impl Volume {
    fn act(ctx: &Ctx, action: Action) {
        let s = &ctx.services;
        match action {
            Action::Set(v) => s.act(&s.audio, move || {
                ui::output("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{v:.2}")]);
            }),
            Action::Mute => s.act(&s.audio, audio::toggle_mute),
            Action::MicMute => s.act(&s.audio, audio::toggle_mic_mute),
            Action::Sink(id) => s.act(&s.audio, move || audio::set_default_sink(id)),
        }
    }
}

impl Content for Volume {
    type Action = Action;

    fn title(&self) -> String {
        "volume".into()
    }

    fn size(&self) -> (u16, u16) {
        (48, 13)
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, d: &mut Draw<Action>) {
        let theme = *d.theme;
        let audio = &d.status.audio;
        if !audio.available {
            f.render_widget(Paragraph::new("wpctl is unavailable").style(ratatui::style::Style::new().fg(theme.dim)), area);
            return;
        }
        let icons = d.icons;
        let mut slider = |d: &mut Draw<Action>, y: u16, label: &str, volume: f32, muted: bool, mute: Action| {
            let percent = format!("{:>4}%", (volume * 100.0).round() as u32);
            let label = format!("{label:<4}");
            let label_w = label.chars().count() as u16;
            let bar_w = area.width.saturating_sub(label_w + percent.len() as u16 + 9);
            let color = if muted { theme.dim } else { theme.yellow };
            let mut spans = vec![d.text(label.clone())];
            // the gauge maps 0..=100%, louder volumes stay full
            spans.extend(gauge(bar_w, volume, color, theme.border));
            spans.push(d.colored(percent, color));
            f.render_widget(Paragraph::new(Line::from(spans)), Rect::new(area.x, y, area.width, 1));
            let bar_x = area.x + label_w;
            for i in 0..=bar_w {
                d.hits.push(Rect::new(bar_x + i, y, 1, 1), Action::Set(i as f32 / bar_w.max(1) as f32));
            }
            let mute_label = if muted { icons.muted } else { icons.volume };
            d.button(f, area.right().saturating_sub(7), y, &format!("{mute_label:^4}"), mute, muted);
        };
        slider(d, area.y, "out", audio.volume, audio.muted, Action::Mute);
        if let Some((mic, mic_muted)) = audio.mic {
            slider(d, area.y + 2, icons.mic, mic, mic_muted, Action::MicMute);
        }

        let y = area.y + 4;
        f.render_widget(Paragraph::new(d.dim("outputs")), Rect::new(area.x, y, area.width, 1));
        for (i, sink) in audio.sinks.iter().take(area.height.saturating_sub(5) as usize).enumerate() {
            let rect = Rect::new(area.x, y + 1 + i as u16, area.width, 1);
            let marker = if sink.default { d.colored(format!(" {} ", icons.dot), theme.accent) } else { d.text("   ") };
            let name = d.text(ui::ellipsize(&sink.name, area.width as usize - 3));
            d.row(f, rect, vec![marker, name], Action::Sink(sink.id), false);
        }
    }

    fn key(&mut self, key: &KeyEvent, ctx: &Ctx) -> Flow {
        let s = &ctx.services;
        match key.code {
            KeyCode::Up | KeyCode::Right | KeyCode::Char('k') | KeyCode::Char('l') => {
                s.act(&s.audio, || audio::change_volume(5))
            }
            KeyCode::Down | KeyCode::Left | KeyCode::Char('j') | KeyCode::Char('h') => {
                s.act(&s.audio, || audio::change_volume(-5))
            }
            KeyCode::Char('m') => Self::act(ctx, Action::Mute),
            _ => {}
        }
        Flow::Continue
    }

    fn click(&mut self, action: Action, _: Click, ctx: &Ctx) -> Flow {
        Self::act(ctx, action);
        Flow::Continue
    }

    fn scroll(&mut self, _: Option<Action>, steps: i32, ctx: &Ctx) {
        let s = &ctx.services;
        s.act(&s.audio, move || audio::change_volume(-steps.signum() * 5));
    }
}
