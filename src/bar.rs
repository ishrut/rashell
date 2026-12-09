//! The status bar: a one row layer surface spanning the screen edge.

use std::time::Duration;

use raclettui::{Anchor, Layer};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use crate::bus::Command;
use crate::config::{Config, Position};
use crate::daemon::Instance;
use crate::icons::{self, Icons};
use crate::popup::{self, PopupKind};
use crate::services::{Services, Status, audio, mpris};
use crate::ui::{self, Click, Hitboxes, Input, Pointer};
use crate::compositor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Module {
    Launcher,
    Workspaces,
    Windows,
    Clock,
    Player,
    Clipboard,
    Bluetooth,
    Network,
    Volume,
    Notifications,
    Power,
}

impl Module {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "launcher" => Self::Launcher,
            "workspaces" => Self::Workspaces,
            "windows" => Self::Windows,
            "clock" => Self::Clock,
            "player" => Self::Player,
            "clipboard" => Self::Clipboard,
            "bluetooth" => Self::Bluetooth,
            "network" => Self::Network,
            "volume" => Self::Volume,
            "notifications" => Self::Notifications,
            "power" => Self::Power,
            _ => {
                crate::log::warn!("unknown bar module `{name}`");
                return None;
            }
        })
    }

    fn popup(self) -> Option<PopupKind> {
        Some(match self {
            Self::Clock => PopupKind::Calendar,
            Self::Player => PopupKind::Player,
            Self::Clipboard => PopupKind::Clipboard,
            Self::Bluetooth => PopupKind::Bluetooth,
            Self::Network => PopupKind::Network,
            Self::Volume => PopupKind::Volume,
            Self::Notifications => PopupKind::Notifications,
            Self::Power => PopupKind::Power,
            _ => return None,
        })
    }
}

/// What a hitbox of the bar refers to.
#[derive(Debug, Clone, Copy)]
struct Target {
    module: Module,
    id: u64,
}

/// A clickable piece of the bar.
struct Segment {
    spans: Vec<Span<'static>>,
    target: Target,
}

impl Segment {
    fn width(&self) -> u16 {
        self.spans.iter().map(|s| s.width() as u16).sum()
    }
}

struct Bar<'a> {
    config: &'a Config,
    instance: &'a Instance,
    icons: &'static Icons,
    services: Services,
    left: Vec<Module>,
    center: Vec<Module>,
    right: Vec<Module>,
}

/// Shows the bar on the instance's output until its lifetime is over.
pub fn run(instance: &Instance, services: Services) -> Result<(), String> {
    let config = &*instance.config;
    let modules = |names: &[String]| names.iter().filter_map(|n| Module::parse(n)).collect();
    let bar = Bar {
        config,
        instance,
        icons: icons::get(config.icons),
        services,
        left: modules(&config.bar.left),
        center: modules(&config.bar.center),
        right: modules(&config.bar.right),
    };
    bar.run()
}

impl Bar<'_> {
    fn run(&self) -> Result<(), String> {
        let edge = match self.config.bar.position {
            Position::Top => Anchor::Top,
            Position::Bottom => Anchor::Bottom,
        };
        let builder = self
            .instance
            .builder("rashell-bar", self.config.bar_font_size())
            .set_layer(Layer::Top)
            .set_anchor(edge)
            .set_anchor(Anchor::Left)
            .set_anchor(Anchor::Right)
            .set_bg_alpha(self.config.bar.bg_alpha);
        let (cell_w, cell_h) = ui::cell_metrics(&builder);
        let builder = builder.set_height(cell_h).set_exclusive_zone(cell_h as i32);
        let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;

        let mut pointer = Pointer::default();
        let mut hitboxes: Hitboxes<Target> = Hitboxes::new();
        let mut popup: Option<popup::Handle> = None;

        while !self.instance.life.over() {
            if popup.as_ref().is_some_and(|p| p.finished()) {
                popup = None;
            }
            self.services.shared.lock().popup_open = popup.is_some();

            hitboxes.clear();
            let hovered = pointer.pos;
            term.draw(|f| {
                let status = self.services.shared.lock();
                let area = f.area();
                let buf = f.buffer_mut();
                buf.set_style(area, Style::new().bg(self.config.theme.bg).fg(self.config.theme.fg));
                self.render(buf, area, &status, hovered, &mut hitboxes);
            })
            .map_err(|e| e.to_string())?;

            // raclettui renders only what changed, so redrawing often is cheap
            for input in pointer.wait(&events, Duration::from_millis(250))? {
                match input {
                    Input::Click(click, pos) => {
                        let Some((rect, target)) = hitboxes.at(pos) else { continue };
                        self.click(target, click, rect, cell_w, term.backend().width(), &mut popup);
                    }
                    Input::Scroll(steps, pos) => {
                        if let Some((_, target)) = hitboxes.at(pos) {
                            self.scroll(target, steps);
                        }
                    }
                    Input::Closed => return Err("the compositor closed the bar".into()),
                    _ => {}
                }
            }
        }
        if let Some(popup) = popup {
            popup.close();
        }
        Ok(())
    }

    fn click(&self, target: Target, click: Click, rect: Rect, cell_w: u32, bar_width: u32, popup: &mut Option<popup::Handle>) {
        let s = &self.services;
        match (target.module, click) {
            (Module::Launcher, _) => {
                if !self.instance.life.bus.send(Command::Launcher(None)) {
                    spawn_self(&["launcher"]);
                }
            }
            (Module::Workspaces, _) => compositor::focus_workspace(target.id),
            (Module::Windows, _) => compositor::focus_window(target.id),
            (Module::Volume, Click::Right) => s.act(&s.audio, audio::toggle_mute),
            (Module::Player, Click::Middle | Click::Right) => {
                if let Some(bus) = s.shared.lock().player.current().map(|p| p.bus.clone()) {
                    s.act(&s.player, move || mpris::control(&bus, "PlayPause"));
                }
            }
            (Module::Notifications, Click::Right) => {
                let dnd = s.shared.lock().notifications.dnd;
                s.act(&s.notifications, move || crate::services::notifications::set_dnd(!dnd));
            }
            (module, _) => {
                let Some(kind) = module.popup() else { return };
                let same = popup.as_ref().is_some_and(|p| p.kind == kind);
                if let Some(old) = popup.take() {
                    old.close();
                }
                if !same {
                    let x = rect.x as u32 * cell_w;
                    let place = popup::Place { x, bar_width, output: self.instance.output.clone() };
                    *popup = Some(popup::open(kind, Some(place), self.config.clone(), self.services.clone()));
                }
            }
        }
    }

    fn scroll(&self, target: Target, steps: i32) {
        let s = &self.services;
        match target.module {
            Module::Volume => s.act(&s.audio, move || audio::change_volume(-steps.signum() * 5)),
            Module::Workspaces => compositor::cycle_workspace(steps > 0),
            Module::Player => {
                let Some(bus) = s.shared.lock().player.current().map(|p| p.bus.clone()) else { return };
                let method = if steps > 0 { "Next" } else { "Previous" };
                s.act(&s.player, move || mpris::control(&bus, method));
            }
            _ => {}
        }
    }

    fn render(&self, buf: &mut Buffer, area: Rect, status: &Status, hovered: Option<ratatui::layout::Position>, hitboxes: &mut Hitboxes<Target>) {
        let theme = &self.config.theme;
        let sep = || Span::styled("│", Style::new().fg(theme.border));
        let group = |modules: &[Module]| -> Vec<Vec<Segment>> {
            modules.iter().map(|m| self.module(*m, status)).filter(|s| !s.is_empty()).collect()
        };
        let (left, center, right) = (group(&self.left), group(&self.center), group(&self.right));
        let width = |groups: &[Vec<Segment>]| -> u16 {
            let segs: u16 = groups.iter().flatten().map(Segment::width).sum();
            segs + groups.len().saturating_sub(1) as u16
        };

        let mut draw = |x: u16, groups: &[Vec<Segment>], limit: u16| {
            let mut x = x;
            for (i, segments) in groups.iter().enumerate() {
                if i > 0 && x < limit {
                    buf.set_span(x, area.y, &sep(), 1);
                    x += 1;
                }
                for seg in segments {
                    let w = seg.width().min(limit.saturating_sub(x));
                    if w == 0 {
                        return;
                    }
                    let rect = Rect::new(x, area.y, w, 1);
                    let mut cx = x;
                    for span in &seg.spans {
                        let (nx, _) = buf.set_span(cx, area.y, span, limit.saturating_sub(cx));
                        cx = nx;
                    }
                    if hovered.is_some_and(|p| rect.contains(p)) {
                        buf.set_style(rect, Style::new().bg(theme.surface));
                    }
                    hitboxes.push(rect, seg.target);
                    x += w;
                }
            }
        };

        let right_w = width(&right);
        let right_x = area.width.saturating_sub(right_w);
        draw(0, &left, right_x);
        let left_w = width(&left);
        let center_w = width(&center);
        let center_x = area.width.saturating_sub(center_w) / 2;
        if center_x > left_w && center_x + center_w < right_x {
            draw(center_x, &center, right_x);
        }
        draw(right_x, &right, area.width);
    }

    fn module(&self, module: Module, status: &Status) -> Vec<Segment> {
        let theme = &self.config.theme;
        let icons = self.icons;
        let target = Target { module, id: 0 };
        let seg = |spans: Vec<Span<'static>>| vec![Segment { spans, target }];
        let styled = |text: String, color: Color| Span::styled(text, Style::new().fg(color));

        match module {
            Module::Launcher => seg(vec![styled(format!(" {} ", icons.launcher), theme.accent)]),
            Module::Workspaces => status
                .compositor
                .output_workspaces(self.instance.output.as_deref())
                .iter()
                .map(|ws| {
                    let occupied = status.compositor.windows.iter().any(|w| w.workspace_id == Some(ws.id));
                    let label = ws.name.clone().unwrap_or_else(|| ws.idx.to_string());
                    let style = if ws.is_focused || ws.is_active {
                        Style::new().fg(theme.bg).bg(theme.accent).add_modifier(Modifier::BOLD)
                    } else if ws.is_urgent {
                        Style::new().fg(theme.bg).bg(theme.red)
                    } else if occupied {
                        Style::new().fg(theme.fg)
                    } else {
                        Style::new().fg(theme.dim)
                    };
                    Segment { spans: vec![Span::styled(format!(" {label} "), style)], target: Target { module, id: ws.id } }
                })
                .collect(),
            Module::Windows => {
                let width = self.config.bar.title_width as usize;
                status
                    .compositor
                    .workspace_windows(self.instance.output.as_deref())
                    .iter()
                    .map(|w| {
                        let app = w.app_id.clone().unwrap_or_default();
                        let app = app.rsplit('.').next().unwrap_or(&app).to_lowercase();
                        let spans = if w.is_focused {
                            let title = w.title.clone().unwrap_or_default();
                            vec![
                                Span::styled(format!(" {app}"), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)),
                                Span::styled(format!(" {} ", ui::ellipsize(&title, width)), Style::new().fg(theme.fg)),
                            ]
                        } else {
                            let color = if w.is_urgent { theme.red } else { theme.dim };
                            vec![Span::styled(format!(" {} ", ui::ellipsize(&app, 14)), Style::new().fg(color))]
                        };
                        Segment { spans, target: Target { module, id: w.id } }
                    })
                    .collect()
            }
            Module::Clock => {
                let now = chrono::Local::now().format(&self.config.bar.clock_format).to_string();
                seg(vec![styled(format!(" {now} "), theme.fg)])
            }
            Module::Player => {
                let Some(player) = status.player.current() else { return Vec::new() };
                let state = if player.playing() { icons.play } else { icons.pause };
                let mut text = player.title.clone();
                if !player.artist.is_empty() {
                    text = format!("{text} - {}", player.artist);
                }
                if text.is_empty() {
                    text = player.identity.clone();
                }
                seg(vec![
                    styled(format!(" {} {state} ", icons.music), theme.magenta),
                    styled(format!("{} ", ui::ellipsize(&text, 32)), theme.fg),
                ])
            }
            Module::Clipboard => seg(vec![styled(format!(" {} ", icons.clipboard), theme.blue)]),
            Module::Bluetooth => {
                let bt = &status.bluetooth;
                if !bt.available || bt.adapter.is_none() {
                    return Vec::new();
                }
                let text = match bt.connected().count() {
                    _ if !bt.powered => "off".to_string(),
                    0 => "on".to_string(),
                    1 => ui::ellipsize(&bt.connected().next().map(|d| d.name.clone()).unwrap_or_default(), 14),
                    n => n.to_string(),
                };
                let color = if bt.powered { theme.blue } else { theme.dim };
                seg(vec![styled(format!(" {} {text} ", icons.bluetooth), color)])
            }
            Module::Network => {
                let net = &status.network;
                if !net.available {
                    return Vec::new();
                }
                let spans = match net.primary() {
                    Some(d) if d.kind == "wifi" => {
                        let signal = net.wifi_signal().unwrap_or(0);
                        vec![
                            styled(format!(" {} ", icons::signal_bars(self.config.icons, signal)), theme.green),
                            styled(format!("{} ", ui::ellipsize(&d.connection, 16)), theme.fg),
                        ]
                    }
                    Some(_) => vec![styled(format!(" {} eth ", icons.ethernet), theme.green)],
                    None => vec![styled(format!(" {} offline ", icons.offline), theme.red)],
                };
                seg(spans)
            }
            Module::Volume => {
                let audio = &status.audio;
                if !audio.available {
                    return Vec::new();
                }
                let percent = (audio.volume * 100.0).round() as u32;
                if audio.muted {
                    seg(vec![styled(format!(" {} {percent}% ", icons.muted), theme.dim)])
                } else {
                    seg(vec![styled(format!(" {} {percent}% ", icons.volume), theme.yellow)])
                }
            }
            Module::Notifications => {
                let center = &status.notifications;
                if !center.available {
                    return seg(vec![styled(format!(" {} ", icons.bell), theme.border)]);
                }
                let count = center.history.len();
                let (icon, color) = if center.dnd { (icons.dnd, theme.dim) } else { (icons.bell, theme.cyan) };
                let text = if count > 0 { format!(" {icon} {count} ") } else { format!(" {icon} ") };
                seg(vec![styled(text, color)])
            }
            Module::Power => seg(vec![styled(format!(" {} ", icons.power), theme.red)]),
        }
    }
}

/// Runs another rashell command in a new process.
pub fn spawn_self(args: &[&str]) {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "rashell".into());
    ui::spawn_detached(&exe, args);
}
