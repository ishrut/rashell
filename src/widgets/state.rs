//! The shell's side of the widget API: topics built from the services and
//! the bus, and actions mapped onto the shell's functions.

use std::sync::Mutex;

use crate::widgets::kit::api::{
    self, Action, BluetoothAction, ClipboardAction, CompositorAction, MediaAction, NetworkAction, NotificationAction, Reply,
    Session, ShellAction, StateUpdate, TopicKind, TrayAction, BrightnessAction, PowerAction,
};

use crate::core::bus::{Bus, Command};
use crate::compositor;
use crate::services::{Services, Status, Want, bluetooth, brightness, mpris, network, notifications, power, tray};

/// Builds the current value of topics.
pub struct Topics {
    bus: Bus,
    services: Services,
    /// The shell topic, by (config version, wallpaper version): it reads files.
    shell: Mutex<Option<((u64, u64), api::Shell)>>,
}

impl Topics {
    pub fn new(bus: Bus, services: Services) -> Self {
        Self { bus, services, shell: Mutex::new(None) }
    }

    pub fn services(&self) -> &Services {
        &self.services
    }

    /// The current value of a topic. Asking for a scan topic keeps the
    /// scan going.
    pub fn get(&self, kind: TopicKind) -> StateUpdate {
        match kind {
            TopicKind::Compositor => StateUpdate::Compositor(compositor_state(&self.services.shared.lock().compositor)),
            TopicKind::Outputs => StateUpdate::Outputs(api::Outputs(
                self.bus
                    .outputs()
                    .get()
                    .iter()
                    .map(|o| api::Output { name: o.name.clone(), description: o.description.clone(), width: o.width, height: o.height, scale: o.scale })
                    .collect(),
            )),
            TopicKind::Shell => StateUpdate::Shell(self.shell()),
            TopicKind::Audio => StateUpdate::Audio(self.services.shared.lock().audio.clone()),
            TopicKind::Network | TopicKind::NetworkScan => {
                let shared = &self.services.shared;
                if kind == TopicKind::NetworkScan {
                    shared.ask(Want::NetworkScan);
                }
                StateUpdate::Network(network_state(&shared.lock(), shared.wanted(Want::NetworkScan)))
            }
            TopicKind::Bluetooth | TopicKind::BluetoothScan => {
                let shared = &self.services.shared;
                if kind == TopicKind::BluetoothScan {
                    shared.ask(Want::BluetoothScan);
                }
                StateUpdate::Bluetooth(bluetooth_state(&shared.lock(), shared.wanted(Want::BluetoothScan)))
            }
            TopicKind::Media => StateUpdate::Media(media_state(&self.services.shared.lock().player)),
            TopicKind::Clipboard => StateUpdate::Clipboard(api::Clipboard { history: self.services.shared.lock().clipboard.clone() }),
            TopicKind::Notifications => StateUpdate::Notifications(notifications_state(&self.services.shared.lock().notifications)),
            TopicKind::Tray => StateUpdate::Tray(self.services.shared.lock().tray.clone()),
            TopicKind::Calendar => StateUpdate::Calendar(self.services.shared.lock().calendar.clone()),
            TopicKind::Spectrum => {
                self.services.shared.ask(Want::Spectrum);
                StateUpdate::Spectrum(api::Spectrum { bars: self.services.shared.lock().spectrum.clone() })
            }
            TopicKind::Power => StateUpdate::Power(self.services.shared.lock().power.clone()),
            TopicKind::Brightness => {
                let mut brightness = self.services.shared.lock().brightness.clone();
                brightness.dim = (crate::dim::user_level() * 100.0).round() as u8;
                StateUpdate::Brightness(brightness)
            }
            TopicKind::Keyboard => {
                let status = self.services.shared.lock();
                let led = |name: &str| lock_led(name);
                StateUpdate::Keyboard(api::Keyboard {
                    layouts: status.compositor.keyboard_layouts.clone(),
                    current: status.compositor.current_layout,
                    caps_lock: led("capslock"),
                    num_lock: led("numlock"),
                    scroll_lock: led("scrolllock"),
                })
            }
        }
    }

    fn shell(&self) -> api::Shell {
        let key = (self.bus.config().version(), self.bus.wallpaper_version());
        let mut cache = self.shell.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cached, value)) = cache.as_ref()
            && *cached == key
        {
            let status = self.services.shared.lock();
            return api::Shell { caffeine: status.caffeine, caffeine_until: status.caffeine_until, night_light: status.night_light, dark: status.dark, location: crate::location::current(), ..value.clone() };
        }
        let (palette, theme_mode) = crate::theme::current(&self.bus.config().get().theme_settings);
        let value = api::Shell {
            version: env!("CARGO_PKG_VERSION").into(),
            wallpaper: crate::wallpaper::selected(&self.bus.config().get()),
            wallpapers: crate::wallpaper::all_names(),
            wallpaper_folder: crate::wallpaper::folder().unwrap_or_default(),
            pictures: crate::wallpaper::folder_pictures(),
            user: std::env::var("USER").unwrap_or_default(),
            host: std::fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim().to_string()).unwrap_or_default(),
            palettes: crate::theme::palette_list(),
            palette,
            theme_mode,
            theme_chosen: crate::theme::choice() != crate::theme::Choice::default(),
            ..Default::default()
        };
        *cache = Some((key, value.clone()));
        let status = self.services.shared.lock();
        api::Shell { caffeine: status.caffeine, caffeine_until: status.caffeine_until, night_light: status.night_light, dark: status.dark, location: crate::location::current(), ..value }
    }
}

/// Whether a lock key's LED is on (`/sys/class/leds/*::capslock`).
pub fn lock_led(name: &str) -> bool {
    let Ok(entries) = std::fs::read_dir("/sys/class/leds") else { return false };
    entries.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(&format!("::{name}"))).any(|e| {
        std::fs::read_to_string(e.path().join("brightness")).is_ok_and(|v| v.trim() != "0")
    })
}

fn compositor_state(state: &compositor::State) -> api::Compositor {
    api::Compositor {
        name: compositor::get().name().into(),
        workspaces: state
            .workspaces
            .iter()
            .map(|w| api::Workspace {
                id: w.id,
                idx: w.idx,
                name: w.name.clone(),
                output: w.output.clone(),
                is_active: w.is_active,
                is_focused: w.is_focused,
                is_urgent: w.is_urgent,
            })
            .collect(),
        windows: state
            .windows
            .iter()
            .map(|w| api::Window {
                id: w.id,
                title: w.title.clone(),
                app_id: w.app_id.clone(),
                workspace_id: w.workspace_id,
                is_focused: w.is_focused,
                is_urgent: w.is_urgent,
                order: w.order,
            })
            .collect(),
    }
}

/// The network for widgets; access points nearby only while scanning.
fn network_state(status: &Status, scanning: bool) -> api::Network {
    let n = &status.network;
    api::Network {
        available: n.available,
        wifi_enabled: n.wifi_enabled,
        devices: n
            .devices
            .iter()
            .map(|d| api::network::Device { name: d.name.clone(), kind: d.kind.clone(), state: d.state.clone(), connection: d.connection.clone() })
            .collect(),
        // the list is only kept fresh while scanning
        access_points: if scanning || n.access_points.iter().any(|a| a.in_use) {
            n.access_points
                .iter()
                .filter(|a| scanning || a.in_use)
                .map(|a| api::network::AccessPoint { ssid: a.ssid.clone(), signal: a.signal, secure: a.secure, in_use: a.in_use, saved: a.saved, enterprise: a.enterprise })
                .collect()
        } else {
            Vec::new()
        },
        vpns: n.vpns.iter().map(|(name, kind, active)| api::network::Connection { name: name.clone(), kind: kind.clone(), active: *active }).collect(),
        hotspot: n.hotspot,
        message: n.message.clone(),
    }
}

/// Bluetooth for widgets; devices nearby only while discovering.
fn bluetooth_state(status: &Status, scanning: bool) -> api::Bluetooth {
    let b = &status.bluetooth;
    api::Bluetooth {
        available: b.available && b.adapter.is_some(),
        powered: b.powered,
        discovering: b.discovering,
        devices: b
            .devices
            .iter()
            // devices nearby only while scanning, known ones always
            .filter(|d| d.paired || d.connected || scanning)
            .map(|d| api::bluetooth::Device {
                path: d.path.clone(),
                name: d.name.clone(),
                icon: d.icon.clone(),
                connected: d.connected,
                paired: d.paired,
                trusted: d.trusted,
                battery: d.battery,
            })
            .collect(),
    }
}

fn media_state(players: &mpris::Players) -> api::Media {
    api::Media {
        players: players
            .list
            .iter()
            .map(|p| api::media::Player {
                id: p.bus.clone(),
                identity: p.identity.clone(),
                status: p.status.clone(),
                title: p.title.clone(),
                artist: p.artist.clone(),
                album: p.album.clone(),
                art_url: p.art_url.clone(),
                url: p.url.clone(),
                position: p.position.map(|d| d.as_millis() as u64),
                length: p.length.map(|d| d.as_millis() as u64),
            })
            .collect(),
        current: players.current().map(|p| p.bus.clone()),
    }
}

fn notifications_state(center: &notifications::Center) -> api::Notifications {
    api::Notifications {
        available: center.available,
        dnd: center.dnd,
        dnd_until: center.dnd_until,
        history: center
            .history
            .iter()
            .map(|n| api::notifications::Notification {
                id: n.id,
                app: n.app.clone(),
                summary: n.summary.clone(),
                body: n.body.clone(),
                time: n.time,
                urgency: n.urgency,
                actions: n.actions.clone(),
                icon: n.icon.clone(),
            })
            .collect(),
    }
}

/// What actions need from the shell.
pub struct ActCtx<'a> {
    pub bus: &'a Bus,
    pub services: &'a Services,
    /// Opens another widget's popup.
    pub activate: &'a dyn Fn(&str) -> Result<(), String>,
}

/// Performs an action of a widget.
pub fn act(ctx: &ActCtx, action: Action) -> Result<Reply, String> {
    let done = |result: Result<(), String>| result.map(|()| Reply::Done);
    let send = |command| if ctx.bus.send(command) { Ok(Reply::Done) } else { Err("the shell is stopping".to_string()) };
    let s = ctx.services;
    match action {
        Action::Compositor(action) => {
            let backend = compositor::get();
            done(match action {
                CompositorAction::FocusWorkspace(id) => backend.focus_workspace(id),
                CompositorAction::CycleWorkspace { down } => backend.cycle_workspace(down),
                CompositorAction::FocusWindow(id) => backend.focus_window(id),
                CompositorAction::Spawn(command) if command.is_empty() => Err("nothing to spawn".into()),
                CompositorAction::Spawn(command) => backend.spawn(&command),
                CompositorAction::SpawnShell(line) => {
                    compositor::spawn_sh(&line);
                    Ok(())
                }
                CompositorAction::SwitchLayout { next } => backend.switch_layout(next),
            })
        }
        Action::Shell(action) => match action {
            ShellAction::Launcher(open) => send(Command::Launcher(open)),
            ShellAction::Activate(name) => done((ctx.activate)(&name)),
            ShellAction::Session(session) => done(session_action(session)),
            ShellAction::Reload => done(crate::core::daemon::reload(ctx.bus)),
            ShellAction::WallpaperPicker => {
                crate::wallpaper::picker::toggle(ctx.bus);
                Ok(Reply::Done)
            }
            ShellAction::Wallpaper(arg) => {
                // the name may have spaces (a picture's file)
                let (verb, name) = arg.trim().split_once(' ').map_or((arg.trim(), None), |(v, n)| (v, Some(n.trim())));
                let verb = if verb.is_empty() { "next" } else { verb };
                let name = crate::wallpaper::select(&ctx.bus.config().get(), verb, name)?;
                ctx.bus.wallpaper_changed();
                Ok(Reply::Message(name))
            }
            ShellAction::PowerOffMonitors => done(compositor::get().power_off_monitors()),
            ShellAction::Caffeine(on) => done(s.set_caffeine(on.then_some(None))),
            ShellAction::CaffeineFor(minutes) => done(s.set_caffeine(Some(Some(chrono::Local::now().timestamp() + i64::from(minutes) * 60)))),
            ShellAction::NightLight(kelvin) => done(s.display.send(crate::services::display::Request::NightLight(kelvin))),
            ShellAction::WallpaperFolder(path) => {
                crate::wallpaper::set_folder(&path)?;
                // the shell topic lists the folder's pictures again
                ctx.bus.wallpaper_changed();
                Ok(Reply::Done)
            }
            ShellAction::Theme(change) => {
                let config = ctx.bus.config().get();
                crate::theme::choose(&change, &config.theme_settings)?;
                // at once rather than at the theme thread's next look
                let mut next = (*config).clone();
                next.theme = crate::theme::resolve(&next.theme_settings);
                ctx.bus.config().set(next);
                Ok(Reply::Done)
            }
            ShellAction::ColorScheme { dark } => {
                // the shell follows, until its schedule changes
                crate::theme::set_dark(dark);
                let result = crate::services::set_color_scheme(dark);
                if result.is_ok() {
                    s.shared.lock().dark = dark;
                }
                done(result)
            }
            ShellAction::Screenshot(kind) => done(compositor::get().screenshot(&kind)),
            ShellAction::Dim(percent) => {
                if crate::dim::set(crate::dim::Source::User, f32::from(percent.min(95)) / 100.0) { Ok(Reply::Done) } else { Err("the dimmer isn't running".into()) }
            }
            ShellAction::Toast(text) => {
                if crate::osd::show(crate::osd::toast(&text)) { Ok(Reply::Done) } else { Err("the on-screen display isn't running".into()) }
            }
            ShellAction::PickColor => match compositor::get().pick_color()? {
                Some([r, g, b]) => {
                    let byte = |c: f64| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
                    let hex = format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b));
                    s.clipboard.copy(hex.clone());
                    Ok(Reply::Message(hex))
                }
                None => Err("cancelled".into()),
            },
        },
        Action::Audio(action) => done(s.audio.act(action)),
        Action::Network(action) => {
            let result = match action {
                NetworkAction::SetWifi(on) => {
                    network::set_wifi(on);
                    Ok(Reply::Done)
                }
                NetworkAction::Connect { ssid, password } => {
                    let ap = s.shared.lock().network.access_points.iter().find(|a| a.ssid == ssid).cloned();
                    let ap = ap.ok_or_else(|| format!("{ssid} is not in range"))?;
                    let message = network::connect(&ap, password.as_deref());
                    s.shared.lock().network.message = Some(message.clone());
                    Ok(Reply::Message(message))
                }
                NetworkAction::ConnectEnterprise { ssid, credentials: c } => {
                    network::connect_enterprise(&ssid, &c.method, &c.identity, &c.password, c.phase2.as_deref()).map(|()| Reply::Done)
                }
                NetworkAction::Disconnect(interface) => {
                    network::disconnect(&interface);
                    Ok(Reply::Done)
                }
                NetworkAction::SetConnection { name, active } => network::set_connection(&name, active).map(|()| Reply::Done),
                NetworkAction::Hotspot(config) => network::hotspot(config.as_ref().map(|c| (c.ssid.as_str(), c.password.as_str()))).map(|()| Reply::Done),
            };
            s.network.kick();
            result
        }
        Action::Bluetooth(action) => {
            let adapter = s.shared.lock().bluetooth.adapter.clone().ok_or("no bluetooth adapter")?;
            let result = match action {
                BluetoothAction::SetPowered(on) => {
                    bluetooth::set_powered(&adapter, on);
                    Ok(())
                }
                BluetoothAction::Connect(path) => bluetooth::connect(&path),
                BluetoothAction::Disconnect(path) => bluetooth::disconnect(&path),
                BluetoothAction::Pair(path) => bluetooth::pair(&path),
                BluetoothAction::SetTrusted(path, trusted) => bluetooth::set_trusted(&path, trusted),
                BluetoothAction::Remove(path) => bluetooth::remove(&adapter, &path),
            };
            s.bluetooth.kick();
            done(result)
        }
        Action::Media(action) => {
            let player = |id: Option<String>| -> Result<String, String> {
                id.or_else(|| s.shared.lock().player.current().map(|p| p.bus.clone())).ok_or_else(|| "no player".to_string())
            };
            match action {
                MediaAction::Control(id, control) => {
                    use api::media::Control;
                    let method = match control {
                        Control::PlayPause => "PlayPause",
                        Control::Play => "Play",
                        Control::Pause => "Pause",
                        Control::Next => "Next",
                        Control::Previous => "Previous",
                        Control::Stop => "Stop",
                    };
                    mpris::control(&player(id)?, method);
                }
                MediaAction::Seek(id, millis) => mpris::seek_millis(&player(id)?, millis),
                MediaAction::Cycle => s.shared.lock().player.cycle(),
                MediaAction::Select(id) => s.shared.lock().player.selected = Some(id),
            }
            s.player.kick();
            Ok(Reply::Done)
        }
        Action::Clipboard(action) => {
            match action {
                ClipboardAction::Copy(text) => s.clipboard.copy(text),
                ClipboardAction::Remove(text) => s.shared.lock().clipboard.retain(|t| *t != text),
                ClipboardAction::Clear => s.shared.lock().clipboard.clear(),
            }
            Ok(Reply::Done)
        }
        Action::Tray(action) => {
            let result = match action {
                TrayAction::Activate(id) => tray::activate(&id, "Activate").map(|()| Reply::Done),
                TrayAction::SecondaryActivate(id) => tray::activate(&id, "SecondaryActivate").map(|()| Reply::Done),
                TrayAction::Scroll(id, delta) => tray::scroll(&id, delta).map(|()| Reply::Done),
                TrayAction::Menu(id) => tray::menu(&id).map(Reply::Menu),
                TrayAction::MenuClick(id, entry) => tray::menu_click(&id, entry).map(|()| Reply::Done),
            };
            s.tray.kick();
            result
        }
        Action::Power(PowerAction::SetProfile(profile)) => {
            let result = power::set_profile(&profile);
            s.power.kick();
            done(result)
        }
        Action::Brightness(action) => {
            let displays = s.shared.lock().brightness.displays.clone();
            let targets = |id: Option<String>| -> Vec<(String, u8)> {
                displays.iter().filter(|d| id.as_ref().is_none_or(|i| *i == d.id)).map(|d| (d.id.clone(), d.percent)).collect()
            };
            let mut result = Ok(());
            let set = |id: &str, value: i32, result: &mut Result<(), String>| {
                if let Err(e) = brightness::set(id, value.clamp(1, 100) as u8) {
                    *result = Err(e);
                }
            };
            match action {
                BrightnessAction::Set(id, percent) => targets(id).iter().for_each(|(d, _)| set(d, i32::from(percent), &mut result)),
                BrightnessAction::Change(id, delta) => targets(id).iter().for_each(|(d, now)| set(d, i32::from(*now) + i32::from(delta), &mut result)),
            }
            s.brightness.kick();
            done(result)
        }
        Action::Notifications(action) => {
            match action {
                NotificationAction::SetDnd(on) => notifications::set_dnd(on),
                NotificationAction::DndFor(minutes) => notifications::dnd_for(minutes),
                NotificationAction::DndUntil { hour, minute } => notifications::dnd_until(u32::from(hour), u32::from(minute)),
                NotificationAction::Dismiss(id) => notifications::dismiss(id),
                NotificationAction::Clear => notifications::clear(),
                NotificationAction::Invoke(id, key) => notifications::invoke(id, &key),
                NotificationAction::Toast { summary, body } => toast(&summary, &body),
            }
            s.notifications.kick();
            Ok(Reply::Done)
        }
    }
}

/// Ends or pauses the session.
fn session_action(session: Session) -> Result<(), String> {
    match session {
        Session::Lock => {
            crate::lock::preflight()?;
            crate::lock::spawn(&[]);
        }
        Session::Logout => return compositor::get().quit(),
        Session::Suspend => crate::ui::spawn_detached("systemctl", &["suspend"]),
        Session::Hibernate => crate::ui::spawn_detached("systemctl", &["hibernate"]),
        Session::Reboot => crate::ui::spawn_detached("systemctl", &["reboot"]),
        Session::Poweroff => crate::ui::spawn_detached("systemctl", &["poweroff"]),
    }
    Ok(())
}

/// Shows a notification through the session's notification daemon.
fn toast(summary: &str, body: &str) {
    let result = zbus::blocking::Connection::session().and_then(|conn| {
        let proxy = zbus::blocking::Proxy::new(&conn, notifications::BUS, notifications::PATH, notifications::BUS)?;
        let hints: std::collections::HashMap<&str, zbus::zvariant::Value> = std::collections::HashMap::new();
        proxy.call_method("Notify", &("rashell", 0u32, "", summary, body, Vec::<&str>::new(), hints, -1i32))?;
        Ok(())
    });
    if let Err(e) = result {
        crate::core::log::warn!("toast: {e}");
    }
}
