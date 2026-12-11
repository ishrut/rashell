//! Volume of the default output. Scroll to change it, right click to mute,
//! click for the mixer: output and microphone, devices, and the volume of
//! each application.
//!
//! In the mixer, click a gauge to set a volume and scroll over a row to
//! change it, click a device to make it the default. Arrows or `jk` change
//! the output volume, `m` mutes.

use crate::widgets::kit::api::audio::{Audio, AudioAction, Direction, Target};
use crate::widgets::kit::prelude::*;
use crate::widgets::kit::ui::{ellipsize, gauge};

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "volume",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"
step = 5   # percent per scroll step
"#,
};

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    step: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { step: 5 }
    }
}

/// Hit ids: what a click in the mixer refers to.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Hit {
    /// A gauge of a volume target.
    Gauge(Target2),
    Mute(Target2),
    /// A device to make the default.
    Default(u32),
}

/// `Target` is not `Copy`, the mixer keeps node ids.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target2 {
    Sink,
    Source,
    Node(u32),
}

impl Target2 {
    fn target(self) -> Target {
        match self {
            Target2::Sink => Target::DefaultSink,
            Target2::Source => Target::DefaultSource,
            Target2::Node(id) => Target::Node(id),
        }
    }
}

pub struct Volume {
    step: f32,
    /// Clickable things of the last render, indexed by hit id.
    hits: Vec<(Hit, Rect)>,
}

impl Volume {
    fn audio(ctx: &Ctx<Self>) -> Option<&Audio> {
        ctx.state::<Audio>().filter(|a| a.available)
    }

    fn change(&self, ctx: &mut Ctx<Self>, target: Target, steps: i32) {
        ctx.act_or_log(AudioAction::ChangeVolume(target, -(steps.signum() as f32) * self.step));
    }

    fn label(ctx: &Ctx<Self>) -> Option<(String, Color)> {
        let audio = Self::audio(ctx)?;
        let sink = audio.default_sink()?;
        let icons = ctx.theme().icons();
        let percent = (sink.volume * 100.0).round() as u32;
        Some(if sink.muted {
            (format!(" {} {percent}% ", icons.muted), ctx.theme().dim)
        } else {
            (format!(" {} {percent}% ", icons.volume), ctx.theme().yellow)
        })
    }

    fn hit(&mut self, kind: Hit, rect: Rect, ui: &mut Ui) {
        ui.hit(rect, self.hits.len() as u64);
        self.hits.push((kind, rect));
    }

    /// One volume row: icon, label, gauge, percent and a mute button.
    #[allow(clippy::too_many_arguments)]
    fn slider(&mut self, buf: &mut Buffer, ui: &mut Ui, y: u16, icon: &str, label: &str, volume: f32, muted: bool, target: Target2) {
        let theme = *ui.theme();
        let area = buf.area;
        if y >= area.height {
            return;
        }
        let label_w = (area.width / 3).clamp(10, 22).min(area.width);
        buf.set_stringn(1, y, icon, area.width.saturating_sub(1) as usize, Style::new().fg(if muted { theme.dim } else { theme.accent }));
        let label = ellipsize(label, label_w.saturating_sub(5) as usize);
        buf.set_stringn(4, y, &label, label_w.saturating_sub(4) as usize, theme.text());
        let percent = format!("{:>4}%", (volume * 100.0).round() as u32);
        let gauge_w = area.width.saturating_sub(label_w + 6 + 7);
        let color = if muted { theme.dim } else { theme.yellow };
        let mut x = label_w;
        for span in gauge(gauge_w, volume, color, theme.border) {
            let (nx, _) = buf.set_span(x, y, &span, area.width.saturating_sub(x));
            x = nx;
        }
        self.hit(Hit::Gauge(target), Rect::new(label_w, y, gauge_w + 1, 1).intersection(area), ui);
        buf.set_stringn(x, y, &percent, area.width.saturating_sub(x) as usize, Style::new().fg(color));
        let icons = theme.icons();
        let mute = if muted { icons.muted } else { icons.volume };
        let bx = area.width.saturating_sub(6);
        let id = self.hits.len() as u64;
        let w = ui.button(buf, bx, y, &format!("{mute:^4}"), id, muted);
        self.hits.push((Hit::Mute(target), Rect::new(bx, y, w, 1)));
    }

    fn mixer(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let icons = theme.icons();
        let Some(audio) = Self::audio(ctx).cloned() else {
            ui.empty(buf, area, icons.muted, "PipeWire is unavailable");
            return;
        };
        let mut y = 0;
        if let Some(sink) = audio.default_sink() {
            self.slider(buf, ui, y, icons.speaker, "Output", sink.volume, sink.muted, Target2::Sink);
            y += 1;
        }
        if let Some(source) = audio.default_source() {
            self.slider(buf, ui, y, icons.mic, "Input", source.volume, source.muted, Target2::Source);
            y += 1;
        }
        let section = |this: &mut Self, buf: &mut Buffer, ui: &mut Ui, y: &mut u16, icon: &str, title: &str, devices: &[crate::widgets::kit::api::audio::Device]| {
            if devices.len() < 2 || *y + 2 >= area.height {
                return;
            }
            *y += 1;
            ui.heading(buf, 0, *y, area.width, icon, title);
            for device in devices {
                *y += 1;
                if *y >= area.height {
                    return;
                }
                let rect = Rect::new(0, *y, area.width, 1);
                let id = this.hits.len() as u64;
                let (color, detail) = if device.is_default { (theme.green, Span::styled("default", Style::new().fg(theme.green))) } else { (theme.dim, Span::raw("")) };
                ui.item(buf, rect, Span::styled(icon.to_string(), Style::new().fg(color)), ui.text(device.description.clone()), detail, id, false);
                this.hits.push((Hit::Default(device.id), rect));
            }
        };
        section(self, buf, ui, &mut y, icons.speaker, "Outputs", &audio.sinks);
        section(self, buf, ui, &mut y, icons.mic, "Inputs", &audio.sources);

        let streams: Vec<_> = audio.streams.iter().filter(|s| s.direction == Direction::Playback).collect();
        if !streams.is_empty() && y + 2 < area.height {
            y += 2;
            ui.heading(buf, 0, y, area.width, icons.music, "Applications");
            for stream in streams {
                y += 1;
                let label = if stream.title.is_empty() { stream.app.clone() } else { format!("{}: {}", stream.app, stream.title) };
                self.slider(buf, ui, y, icons.music, &label, stream.volume, stream.muted, Target2::Node(stream.id));
            }
        }
    }

    /// Rows the mixer needs.
    fn mixer_height(audio: Option<&Audio>) -> u16 {
        let Some(audio) = audio else { return 2 };
        let devices = |n: usize| if n >= 2 { n + 2 } else { 0 };
        let streams = audio.streams.iter().filter(|s| s.direction == Direction::Playback).count();
        let rows = 2 + devices(audio.sinks.len()) + devices(audio.sources.len()) + if streams > 0 { streams + 2 } else { 0 };
        rows.clamp(2, 30) as u16
    }
}

impl RashellWidget for Volume {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Audio>();
        let params: Params = ctx.params().unwrap_or_default();
        Volume { step: params.step as f32 / 100.0, hits: Vec::new() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Params => {
                self.step = ctx.params::<Params>().unwrap_or_default().step as f32 / 100.0;
                Redraw::No
            }
            Event::Click { surface, pos, hit, .. } if popup(ctx, surface) => {
                let Some((kind, rect)) = hit.and_then(|h| self.hits.get(h as usize)).copied() else { return Redraw::No };
                match kind {
                    Hit::Gauge(target) => {
                        let fraction = f32::from(pos.x.saturating_sub(rect.x)) / f32::from(rect.width.saturating_sub(1).max(1));
                        ctx.act_or_log(AudioAction::SetVolume(target.target(), fraction.clamp(0.0, 1.0)));
                    }
                    Hit::Mute(target) => ctx.act_or_log(AudioAction::ToggleMute(target.target())),
                    Hit::Default(id) => ctx.act_or_log(AudioAction::SetDefault(id)),
                }
                Redraw::No
            }
            Event::Scroll { surface, steps, hit, .. } if popup(ctx, surface) => {
                let target = match hit.and_then(|h| self.hits.get(h as usize)).map(|(k, _)| *k) {
                    Some(Hit::Gauge(t) | Hit::Mute(t)) => t.target(),
                    _ => Target::DefaultSink,
                };
                self.change(ctx, target, steps);
                Redraw::No
            }
            Event::Key { key, .. } => {
                match key.code {
                    KeyCode::Up | KeyCode::Right | KeyCode::Char('k') | KeyCode::Char('l') => self.change(ctx, Target::DefaultSink, -1),
                    KeyCode::Down | KeyCode::Left | KeyCode::Char('j') | KeyCode::Char('h') => self.change(ctx, Target::DefaultSink, 1),
                    KeyCode::Char('m') => ctx.act_or_log(AudioAction::ToggleMute(Target::DefaultSink)),
                    _ => {}
                }
                Redraw::No
            }
            Event::Click { button: Button::Right, .. } => {
                ctx.act_or_log(AudioAction::ToggleMute(Target::DefaultSink));
                Redraw::No
            }
            Event::Click { .. } | Event::Activate { .. } => {
                let height = Self::mixer_height(Self::audio(ctx));
                ctx.toggle_popup(PopupSpec::new(format!("{} Volume", ctx.theme().icons().volume), (54, height)));
                Redraw::No
            }
            Event::Scroll { steps, .. } => {
                self.change(ctx, Target::DefaultSink, steps);
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() {
            return surface.max;
        }
        match Self::label(ctx) {
            Some((label, _)) => surface.extent(&[Span::raw(label)]),
            None => (0, 0),
        }
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_popup() {
            self.hits.clear();
            self.mixer(ctx, buf, ui);
            return;
        }
        if let Some((label, color)) = Self::label(ctx) {
            ui.segment(buf, 0, 0, &[Span::styled(label, Style::new().fg(color))], Some(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::audio::{Device, Stream};
    use crate::widgets::kit::api::StateUpdate;
    use crate::widgets::kit::testing::{Harness, text};

    fn audio() -> StateUpdate {
        let device = |id, name: &str, default| Device { id, name: name.into(), description: name.into(), volume: 0.5, muted: false, is_default: default };
        StateUpdate::Audio(Audio {
            available: true,
            sinks: vec![device(1, "speakers", true), device(2, "headphones", false)],
            sources: vec![device(3, "mic", true)],
            streams: vec![Stream { id: 9, direction: Direction::Playback, app: "Firefox".into(), title: "music".into(), volume: 0.8, muted: false, active: true }],
        })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<Volume>::new("{}").assert_any_size().assert_popup_any_size();
        Harness::<Volume>::new("{}").state(audio()).assert_any_size().assert_popup_any_size();
    }

    #[test]
    fn bar_and_mixer() {
        let mut h = Harness::<Volume>::new("{}");
        h.state(audio());
        assert!(text(&h.render_bar((40, 1)))[0].contains("50%"));
        let bar = h.open(SurfaceKind::bar(None), (40, 1));
        h.render(bar);
        h.input(bar, crate::widgets::kit::messages::Input::Click { x: 1, y: 0, button: Button::Left });
        let popups = h.open_requested_popups();
        let mixer = text(&h.render(popups[0])).join("\n");
        assert!(mixer.contains("Output") && mixer.contains("headphones") && mixer.contains("Firefox: mus"), "{mixer}");
        h.nerd();
        let title = format!("{} Volume", h.ctx().theme().icons().volume);
        h.preview(popups[0], &title, "volume");
        assert_eq!(Volume::mixer_height(Some(match &audio() { StateUpdate::Audio(a) => a, _ => unreachable!() })), 2 + 4 + 3);
    }
}
