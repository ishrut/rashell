//! The rashell daemon: runs the components, keeps them alive and serves the
//! control socket.
//!
//! - **Components** (bar, wallpaper, notification daemon) each run on their
//!   own thread under a supervisor. Bars and wallpapers run once per output
//!   and follow monitors being plugged in and out.
//! - **Supervision**: a component that fails or panics is restarted with a
//!   growing delay; after [`CRASH_LIMIT`] failures within [`CRASH_WINDOW`]
//!   it is given up (until the configuration changes).
//! - **Configuration** is reloaded when the file changes (or on
//!   `rashell msg reload`). Components restart with the new configuration,
//!   an invalid file is reported and the running configuration kept.
//! - **Commands** from the bar or the control socket ([`ipc`]) open the
//!   launcher and popups, lock the session or stop the daemon.

use std::collections::{BTreeMap, VecDeque};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};

use crate::core::bus::{Bus, Command, Lifetime, Output};
use crate::core::config::Config;
use crate::services::{self, Services};
use crate::widgets::kit::api::audio::{AudioAction, Target};
use crate::widgets::kit::api::{Action, BrightnessAction, ShellAction, ThemeChoice};
use crate::widgets::Host;
use crate::{bar, launcher, notifyd, ui, wallpaper};
use crate::core::{ipc, outputs};

/// Failures within [`CRASH_WINDOW`] after which a component is given up.
pub(crate) const CRASH_LIMIT: usize = 5;
pub(crate) const CRASH_WINDOW: Duration = Duration::from_secs(60);

/// What one running component instance gets.
pub struct Instance {
    /// The configuration it was started with.
    pub config: Arc<Config>,
    /// Tells when to return: on stop and on configuration changes.
    pub life: Lifetime,
    /// The output it is shown on, `None` to let the compositor choose.
    pub output: Option<String>,
}

impl Instance {
    /// A window builder with the configured font, on the instance's output.
    pub fn builder(&self, namespace: &str, font_size: f32) -> raclettui::WindowBuilder {
        let builder = ui::builder(&self.config, namespace, font_size);
        match &self.output {
            Some(output) => builder.set_output(output.clone()),
            None => builder,
        }
    }
}

/// The long running components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Component {
    Bar,
    Wallpaper,
    Notifyd,
    Desktop,
    Dock,
}

impl Component {
    pub const ALL: [Component; 5] = [Component::Bar, Component::Wallpaper, Component::Notifyd, Component::Desktop, Component::Dock];

    pub fn name(self) -> &'static str {
        match self {
            Component::Bar => "bar",
            Component::Wallpaper => "wallpaper",
            Component::Notifyd => "notifyd",
            Component::Desktop => "desktop",
            Component::Dock => "dock",
        }
    }

    /// Whether it runs once per output.
    fn per_output(self) -> bool {
        matches!(self, Component::Bar | Component::Wallpaper | Component::Desktop | Component::Dock)
    }

    /// The instances the configuration wants on `output`: the indices of
    /// its bars (see `Config::bars_on`), `[0]` for one, none when disabled.
    fn instances(self, config: &Config, output: Option<&str>) -> Vec<usize> {
        match self {
            Component::Bar => config.bars_on(output),
            _ if self.enabled(config, output) => vec![0],
            _ => Vec::new(),
        }
    }

    /// Whether the configuration wants it on `output`.
    fn enabled(self, config: &Config, output: Option<&str>) -> bool {
        match self {
            Component::Bar => !config.bars_on(output).is_empty(),
            Component::Wallpaper => wallpaper::for_output(config, output).is_some(),
            Component::Notifyd => true,
            Component::Desktop => !crate::desktop::entries(config, output).is_empty(),
            Component::Dock => config.dock.enabled,
        }
    }
}

/// State of a supervised instance, shown by `rashell msg status`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Health {
    Running { restarts: u32 },
    /// Given up after too many failures, with the last error.
    Failed(String),
}

/// The supervised instances by name (`bar@DP-1`, `notifyd`).
#[derive(Clone, Default)]
struct Registry(Arc<Mutex<BTreeMap<String, Health>>>);

impl Registry {
    fn set(&self, name: &str, health: Option<Health>) {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match health {
            Some(health) => map.insert(name.to_string(), health),
            None => map.remove(name),
        };
    }

    fn contains(&self, name: &str) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).contains_key(name)
    }

    fn forget_failed(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, h| !matches!(h, Health::Failed(_)));
    }

    fn to_json(&self) -> Value {
        let map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        map.iter()
            .map(|(name, health)| {
                let value = match health {
                    Health::Running { restarts } => json!({ "state": "running", "restarts": restarts }),
                    Health::Failed(error) => json!({ "state": "failed", "error": error }),
                };
                (name.clone(), value)
            })
            .collect::<serde_json::Map<_, _>>()
            .into()
    }
}

/// Remembers recent failures to detect crash loops.
/// Shared with the widget host, which supervises widget processes alike.
#[derive(Default)]
pub(crate) struct Crashes(VecDeque<Instant>);

impl Crashes {
    /// Forgets the failures, after giving up.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// Records a failure, returns the delay before restarting, or `None`
    /// when the component crashes in a loop and should be given up.
    pub(crate) fn record(&mut self, now: Instant) -> Option<Duration> {
        self.0.push_back(now);
        while self.0.front().is_some_and(|t| now.duration_since(*t) > CRASH_WINDOW) {
            self.0.pop_front();
        }
        let n = self.0.len();
        (n < CRASH_LIMIT).then(|| Duration::from_secs(1 << (n - 1).min(3)))
    }
}

/// Runs `body` until it returns on its own, the daemon stops or the
/// instance is no longer wanted, restarting it when it fails or the
/// configuration changes.
fn supervise(
    name: String,
    bus: Bus,
    registry: Registry,
    wanted: impl Fn(&Config, &[Output]) -> bool + Send + 'static,
    output: Option<String>,
    body: impl Fn(&Instance) -> Result<(), String> + Send + 'static,
) {
    registry.set(&name, Some(Health::Running { restarts: 0 }));
    services::spawn(&name.clone(), move || {
        let mut crashes = Crashes(VecDeque::new());
        let mut restarts = 0;
        let mut failure = None;
        loop {
            let (config, version) = bus.config().get_versioned();
            if bus.stopping() || !wanted(&config, &bus.outputs().get()) {
                break;
            }
            let instance = Instance { config, life: Lifetime::new(&bus, version), output: output.clone() };
            registry.set(&name, Some(Health::Running { restarts }));
            let error = match std::panic::catch_unwind(AssertUnwindSafe(|| body(&instance))) {
                // a new configuration: restart with it
                Ok(Ok(())) if instance.life.over() => {
                    if !bus.stopping() {
                        crate::core::log::debug!("restarting with the new configuration");
                    }
                    continue;
                }
                Ok(Ok(())) => break,
                Ok(Err(e)) => e,
                Err(panic) => {
                    let message = panic
                        .downcast_ref::<&str>()
                        .map(|s| s.to_string())
                        .or_else(|| panic.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "unknown panic".into());
                    format!("panicked: {message}")
                }
            };
            // an instance whose output is gone fails, that is expected
            if bus.stopping() || !wanted(&bus.config().get(), &bus.outputs().get()) {
                break;
            }
            crate::core::log::error!("{error}");
            restarts += 1;
            match crashes.record(Instant::now()) {
                Some(delay) => {
                    let until = Instant::now() + delay;
                    while Instant::now() < until && !bus.stopping() {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                None => {
                    crate::core::log::error!("failed {CRASH_LIMIT} times within {}s, giving up", CRASH_WINDOW.as_secs());
                    failure = Some(error);
                    break;
                }
            }
        }
        registry.set(&name, failure.map(Health::Failed));
    });
}

/// Which outputs per-output components go on: the named ones, or a single
/// unnamed instance when the compositor doesn't name outputs.
fn targets(outputs: &[Output]) -> Vec<Option<String>> {
    if outputs.is_empty() || outputs.iter().any(|o| o.name.is_none()) {
        vec![None]
    } else {
        outputs.iter().map(|o| o.name.clone()).collect()
    }
}

/// `bar@DP-1`, `bar@DP-1#2` for its second extra bar, `notifyd`.
fn instance_name(component: Component, output: Option<&str>, index: usize) -> String {
    let mut name = match output {
        Some(output) if component.per_output() => format!("{}@{output}", component.name()),
        _ => component.name().to_string(),
    };
    if index > 0 {
        name.push_str(&format!("#{index}"));
    }
    name
}

/// The daemon's state shared with the command handlers.
struct Daemon {
    bus: Bus,
    components: Vec<Component>,
    registry: Registry,
    services: Mutex<Option<Services>>,
    /// Runs the widgets, shared by every bar.
    host: Mutex<Option<Host>>,
    launcher: Mutex<Option<(Arc<AtomicBool>, Arc<AtomicBool>)>>,
}

/// Runs the daemon with `components` until it is asked to quit.
pub fn run(components: Vec<Component>) -> Result<(), String> {
    let config = Config::load();
    let (bus, commands) = Bus::new(config);

    let server = match ipc::Server::bind() {
        Ok(server) => Some(server),
        // a second full shell would fight over the bus names and surfaces
        Err(ipc::BindError::AlreadyRunning) if components == Component::ALL => {
            return Err("rashell is already running, see `rashell msg status`".into());
        }
        Err(e) => {
            crate::core::log::warn!("no control socket ({e}), `rashell msg` won't reach this process");
            None
        }
    };

    match outputs::current() {
        Ok(list) => bus.outputs().set(list),
        Err(e) => crate::core::log::warn!("cannot list the outputs: {e}"),
    }
    let follow_bus = bus.clone();
    services::spawn("outputs", move || {
        while !follow_bus.stopping() {
            if let Err(e) = outputs::follow(&follow_bus) {
                crate::core::log::warn!("{e}");
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    let watch_bus = bus.clone();
    services::spawn("config", move || watch_config(&watch_bus));
    let theme_bus = bus.clone();
    services::spawn("theme", move || crate::theme::run(&theme_bus));

    let services = components.contains(&Component::Bar).then(|| Services::start(&bus));
    crate::dim::start(&bus);
    let polkit_bus = bus.clone();
    services::spawn("polkit", move || crate::polkit::run(&polkit_bus));
    if components.contains(&Component::Wallpaper) {
        let slideshow_bus = bus.clone();
        services::spawn("slideshow", move || crate::wallpaper::slideshow::run(&slideshow_bus));
    }
    let location_bus = bus.clone();
    services::spawn("location", move || crate::location::run(&location_bus));
    let profiles_bus = bus.clone();
    services::spawn("profiles", move || crate::profiles::watch(&profiles_bus));
    // shell-wide behaviours run once, with the bar: a second daemon running
    // only the wallpaper or the desktop (which may start the services for
    // its widgets) must not show OSDs or manage idleness a second time
    if let Some(services) = &services {
        crate::osd::start(&bus, services.shared.clone());
        let (idle_bus, shared) = (bus.clone(), services.shared.clone());
        services::spawn("idle", move || crate::idle::run(&idle_bus, shared));
        let sleep_bus = bus.clone();
        services::spawn("sleep", move || crate::idle::watch_sleep(&sleep_bus));
        let (battery_bus, shared) = (bus.clone(), services.shared.clone());
        services::spawn("battery", move || crate::idle::watch_battery(&battery_bus, shared));
    }
    let daemon = Arc::new(Daemon {
        bus: bus.clone(),
        components,
        registry: Registry::default(),
        services: Mutex::new(services),
        host: Mutex::new(None),
        launcher: Mutex::new(None),
    });

    // the serving thread never returns, so the socket is removed here
    let socket = server.as_ref().map(|s| s.path().to_path_buf());
    if let Some(server) = server {
        let handler = daemon.clone();
        services::spawn("ipc", move || server.serve(move |args| handler.handle(args)));
    }

    crate::core::log::info!(
        "started {} on {}",
        daemon.components.iter().map(|c| c.name()).collect::<Vec<_>>().join(", "),
        crate::compositor::get().name()
    );
    let mut seen = (0, 0);
    loop {
        // start what is missing: new outputs, re-enabled components
        let now = (bus.outputs().version(), bus.config().version());
        if now != seen {
            if now.1 != seen.1 {
                daemon.registry.forget_failed();
            }
            seen = now;
            daemon.reconcile();
            daemon.apply_corners();
        }
        match commands.recv_timeout(Duration::from_millis(500)) {
            Ok(Command::Quit) => break,
            Ok(command) => daemon.command(command),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    crate::core::log::info!("stopping");
    bus.stop();
    daemon.close_launcher();
    if let Some(host) = daemon.host.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        host.close_popup();
    }
    if let Some(socket) = socket {
        let _ = std::fs::remove_file(socket);
    }
    // give the components a moment to drop their surfaces
    std::thread::sleep(Duration::from_millis(300));
    Ok(())
}

impl Daemon {
    /// Rounds the screen corners as configured, in the color of the bar.
    fn apply_corners(&self) {
        let config = self.bus.config().get();
        let style = (config.screen_corners > 0).then(|| {
            let [r, g, b] = match config.theme.bg {
                ratatui::style::Color::Rgb(r, g, b) => [r, g, b],
                _ => [0, 0, 0],
            };
            (config.screen_corners, [r, g, b, (config.bar.bg_alpha.clamp(0.0, 1.0) * 255.0).round() as u8])
        });
        if let Some(services) = self.services.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = services.display.send(crate::services::display::Request::Corners(style));
        }
    }

    /// Starts the component instances that should run and don't.
    fn reconcile(&self) {
        let config = self.bus.config().get();
        let outputs = self.bus.outputs().get();
        for &component in &self.components {
            let targets = if component.per_output() { targets(&outputs) } else { vec![None] };
            for output in targets {
                for index in component.instances(&config, output.as_deref()) {
                    let name = instance_name(component, output.as_deref(), index);
                    if !self.registry.contains(&name) {
                        self.start(component, name, output.clone(), index);
                    }
                }
            }
        }
    }

    /// Starts instance `index` (see [`Component::instances`]) of
    /// `component` on `output`.
    fn start(&self, component: Component, name: String, output: Option<String>, index: usize) {
        let target = output.clone();
        let wanted = move |config: &Config, outputs: &[Output]| {
            let present = !component.per_output() || targets(outputs).contains(&target);
            present && component.instances(config, target.as_deref()).contains(&index)
        };
        let (bus, registry) = (self.bus.clone(), self.registry.clone());
        match component {
            Component::Bar => {
                let host = self.host();
                supervise(name, bus, registry, wanted, output, move |instance| bar::run(instance, host.clone(), index));
            }
            Component::Wallpaper => {
                // for wallpaper scripts
                let host = self.host();
                supervise(name, bus, registry, wanted, output, move |instance| wallpaper::run(instance, Some(host.clone())));
            }
            Component::Desktop => {
                let host = self.host();
                supervise(name, bus, registry, wanted, output, move |instance| crate::desktop::run(instance, host.clone()));
            }
            Component::Dock => {
                let host = self.host();
                supervise(name, bus, registry, wanted, output, move |instance| crate::dock::run(instance, host.clone()));
            }
            Component::Notifyd => {
                let notify_bus = bus.clone();
                supervise(name, bus, registry, wanted, output, move |_| notifyd::run(&notify_bus));
            }
        }
    }

    /// The services, started on first use.
    fn services(&self) -> Services {
        let mut services = self.services.lock().unwrap_or_else(|e| e.into_inner());
        services
            .get_or_insert_with(|| Services::start(&self.bus))
            .clone()
    }

    /// The widget host, started on first use.
    fn host(&self) -> Host {
        let mut host = self.host.lock().unwrap_or_else(|e| e.into_inner());
        host.get_or_insert_with(|| Host::new(self.bus.clone(), self.services())).clone()
    }

    fn command(&self, command: Command) {
        match command {
            Command::Launcher(open) => self.launcher(open),
            Command::Lock => crate::lock::spawn(&[]),
            Command::IdleLock => crate::lock::spawn(&["--grace"]),
            Command::Quit => {}
        }
    }

    fn launcher_open(&self) -> bool {
        let launcher = self.launcher.lock().unwrap_or_else(|e| e.into_inner());
        launcher.as_ref().is_some_and(|(_, done)| !done.load(Ordering::Relaxed))
    }

    fn close_launcher(&self) {
        if let Some((close, _)) = self.launcher.lock().unwrap_or_else(|e| e.into_inner()).take() {
            close.store(true, Ordering::Relaxed);
        }
    }

    /// Toggles (`None`), opens or closes the launcher.
    fn launcher(&self, open: Option<bool>) {
        let is_open = self.launcher_open();
        if open.unwrap_or(!is_open) == is_open {
            return;
        }
        if is_open {
            self.close_launcher();
            return;
        }
        let (close, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        *self.launcher.lock().unwrap_or_else(|e| e.into_inner()) = Some((close.clone(), done.clone()));
        let config = self.bus.config().get();
        let host = self.host();
        services::spawn("launcher", move || {
            if let Err(e) = launcher::run(&config, &close, &host) {
                crate::core::log::error!("{e}");
            }
            done.store(true, Ordering::Relaxed);
        });
    }

    /// Performs a widget API action for the control socket: the same code
    /// path as the widgets', so the OSD and the bar follow.
    fn act(&self, action: Action) -> Result<Value, String> {
        let services = self.services();
        let activate = |name: &str| self.host().activate(name, None);
        let ctx = crate::widgets::state::ActCtx { bus: &self.bus, services: &services, activate: &activate };
        crate::widgets::state::act(&ctx, action).map(|_| Value::Null)
    }

    /// Runs a command of the control socket.
    fn handle(&self, args: &[String]) -> Result<Value, String> {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let send = |command| {
            if self.bus.send(command) { Ok(Value::Null) } else { Err("the daemon is stopping".to_string()) }
        };
        match args.as_slice() {
            ["ping"] => Ok("pong".into()),
            ["version"] => Ok(env!("CARGO_PKG_VERSION").into()),
            ["help"] | ["commands"] => Ok(COMMANDS.iter().map(|c| Value::String(c.to_string())).collect()),
            ["status"] => Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "pid": std::process::id(),
                "compositor": crate::compositor::get().name(),
                "config": Config::locate().map(|p| p.display().to_string()),
                "components": self.registry.to_json(),
            })),
            ["outputs"] => Ok(self
                .bus
                .outputs()
                .get()
                .iter()
                .map(|o| json!({ "name": o.name, "description": o.description, "width": o.width, "height": o.height, "scale": o.scale }))
                .collect()),
            ["reload"] => reload(&self.bus).map(|_| Value::Null),
            ["quit"] => send(Command::Quit),
            ["lock"] => crate::lock::preflight().and_then(|()| send(Command::Lock)),
            ["launcher"] | ["launcher", "toggle"] => send(Command::Launcher(None)),
            ["launcher", "open"] => send(Command::Launcher(Some(true))),
            ["launcher", "close"] => send(Command::Launcher(Some(false))),
            ["popup", name] | ["widget", "activate", name] => {
                let output = self.services().shared.lock().compositor.workspaces.iter().find(|w| w.is_focused).and_then(|w| w.output.clone());
                self.host().activate(name, output).map(|()| Value::Null)
            }
            ["wallpaper"] | ["wallpaper", "get"] => Ok(wallpaper::selected(&self.bus.config().get()).into()),
            ["wallpaper", "pick"] => {
                crate::wallpaper::picker::toggle(&self.bus);
                Ok(Value::Null)
            }
            ["wallpaper", "list"] => Ok(wallpaper::all_names().into_iter().map(Value::String).collect()),
            ["wallpaper", action @ ("set" | "next" | "prev"), rest @ ..] => {
                let name = wallpaper::select(&self.bus.config().get(), action, rest.first().copied())?;
                self.bus.wallpaper_changed();
                Ok(name.into())
            }
            ["widget", "list"] | ["widgets"] => Ok(self.host().status_json()),
            ["widget", "restart", name] => self.host().restart(name).map(|()| Value::Null),
            ["widget", "log", name] => self.host().log(name).map(|lines| lines.into_iter().map(Value::String).collect()),
            ["widget", "send", name, json] => self.host().send_external(name, json).map(|()| Value::Null),
            ["notifications", "dnd"] => Ok(crate::services::notifications::dnd().ok_or("the notification daemon is not running")?.into()),
            ["notifications", "dnd", state @ ("on" | "off" | "toggle")] => {
                let current = crate::services::notifications::dnd().ok_or("the notification daemon is not running")?;
                let dnd = match *state {
                    "on" => true,
                    "off" => false,
                    _ => !current,
                };
                crate::services::notifications::set_dnd(dnd);
                Ok(dnd.into())
            }
            ["notifications", "clear"] => {
                crate::services::notifications::clear();
                Ok(Value::Null)
            }
            ["notifications", "dnd", "for", minutes] => {
                let minutes: u32 = minutes.parse().map_err(|_| format!("`{minutes}` isn't a number of minutes"))?;
                crate::services::notifications::dnd_for(minutes);
                Ok(true.into())
            }
            ["notifications", "dnd", "until", time] => {
                let (h, m) = time.split_once(':').and_then(|(h, m)| Some((h.parse::<u32>().ok()?, m.parse::<u32>().ok()?))).filter(|(h, m)| *h < 24 && *m < 60).ok_or("the time is HH:MM")?;
                crate::services::notifications::dnd_until(h, m);
                Ok(true.into())
            }
            ["notifications", "invoke-last", rest @ ..] => {
                let id = crate::services::notifications::invoke_last(rest.first().copied().unwrap_or(""))?;
                if id == 0 { Err("no notification".into()) } else { Ok(id.into()) }
            }
            ["display"] => Ok(crate::compositor::get()
                .output_states()
                .into_iter()
                .map(|(name, settings)| serde_json::json!({ "name": name, "settings": serde_json::to_value(settings).unwrap_or_default() }))
                .collect()),
            ["display", "profiles"] => Ok(self.bus.config().get().display.profiles.iter().map(|p| Value::String(p.name.clone())).collect()),
            ["display", "apply", name] => crate::profiles::apply(&self.bus, name, true).map(|()| Value::Null),
            ["display", "show"] => Ok(crate::profiles::current_toml("mine").into()),
            ["display", "show", name] => Ok(crate::profiles::current_toml(name).into()),
            ["dim"] => Ok(crate::dim::user_level().into()),
            ["dim", level] => {
                let level: f32 = level.trim_end_matches('%').parse().map_err(|_| format!("`{level}` isn't a level (0 to 1, or a percentage)"))?;
                let level = if level > 1.0 { level / 100.0 } else { level };
                if crate::dim::set(crate::dim::Source::User, level) { Ok(Value::Null) } else { Err("the dimmer isn't running".into()) }
            }
            ["toast", text @ ..] if !text.is_empty() => {
                if crate::osd::show(crate::osd::toast(&text.join(" "))) { Ok(Value::Null) } else { Err("the on-screen display isn't running (it comes with the bar)".into()) }
            }
            ["theme", mode @ ("dark" | "light" | "toggle")] => {
                let dark = match *mode {
                    "dark" => true,
                    "light" => false,
                    _ => !self.bus.config().get().theme.dark,
                };
                crate::theme::set_dark(dark);
                Ok(dark.into())
            }
            ["theme", "palette", name] => self.act(Action::Shell(ShellAction::Theme(ThemeChoice::Palette(name.to_string())))),
            ["theme", "mode", mode] => self.act(Action::Shell(ShellAction::Theme(ThemeChoice::Mode(mode.to_string())))),
            ["theme", "reset"] => self.act(Action::Shell(ShellAction::Theme(ThemeChoice::Reset))),
            ["volume"] => {
                let audio = self.services().shared.lock().audio.clone();
                let sink = audio.default_sink().ok_or("no audio output")?;
                Ok(json!({ "percent": (sink.volume * 100.0).round(), "muted": sink.muted, "device": sink.description }))
            }
            ["volume" | "mic", "up" | "down", ..] | ["volume" | "mic", "mute" | "set", ..] => {
                let target = if args[0] == "mic" { Target::DefaultSource } else { Target::DefaultSink };
                let action = match args[1..] {
                    ["mute"] => AudioAction::ToggleMute(target),
                    ["set", value] => AudioAction::SetVolume(target, percent(value)? / 100.0),
                    [dir @ ("up" | "down"), ref step @ ..] => {
                        let step = step.first().map(|s| percent(s)).transpose()?.unwrap_or(5.0) / 100.0;
                        AudioAction::ChangeVolume(target, if dir == "up" { step } else { -step })
                    }
                    _ => return Err(format!("usage: {} up|down [NN%] | set NN% | mute", args[0])),
                };
                self.act(Action::Audio(action))
            }
            ["brightness"] => Ok(self.services().shared.lock().brightness.displays.iter().map(|d| json!({ "id": d.id, "name": d.name, "percent": d.percent })).collect()),
            ["brightness", rest @ ..] => {
                if self.services().shared.lock().brightness.displays.is_empty() {
                    return Err("no display with adjustable brightness (backlight or DDC/CI)".into());
                }
                let action = match rest {
                    ["set", value] => BrightnessAction::Set(None, percent(value)?.round().clamp(0.0, 100.0) as u8),
                    [dir @ ("up" | "down"), step @ ..] => {
                        let step = step.first().map(|s| percent(s)).transpose()?.unwrap_or(5.0).round().clamp(0.0, 100.0) as i8;
                        BrightnessAction::Change(None, if *dir == "up" { step } else { -step })
                    }
                    _ => return Err("usage: brightness [up|down [NN%] | set NN%]".into()),
                };
                self.act(Action::Brightness(action))
            }
            ["notifications", "dismiss-last"] => {
                let id = crate::services::notifications::dismiss_last()?;
                if id == 0 { Err("no notification".into()) } else { Ok(id.into()) }
            }
            _ => Err(format!("unknown command `{}`, see `rashell msg help`", args.join(" "))),
        }
    }
}

/// Commands of the control socket, for `rashell msg help`.
const COMMANDS: &[&str] = &[
    "ping",
    "version",
    "status                          components, restarts and failures",
    "outputs                         the monitors",
    "reload                          reload the configuration file",
    "quit                            stop the daemon",
    "lock                            lock the session",
    "launcher [toggle|open|close]",
    "popup <name>                    toggle a widget's popup on the focused output",
    "wallpaper [get|list]",
    "wallpaper set <name>|next|prev",
    "wallpaper pick",
    "theme dark|light|toggle         until the schedule changes",
    "theme palette <name> | theme mode dark|light|auto | theme reset   kept until reset",
    "display | display profiles | display apply <profile> | display show [name]",
    "dim [level]                     software dimming, 0 to 1 (or NN%)",
    "toast <text> [NN%]              a message, or a level when it ends in NN%",
    "volume [up|down [NN%] | set NN% | mute]   the default output (5% steps)",
    "mic up|down [NN%] | set NN% | mute        the default input",
    "brightness [up|down [NN%] | set NN%]      every display (backlight, DDC/CI)",
    "notifications dnd [on|off|toggle]",
    "notifications dnd for <minutes> | dnd until <HH:MM>",
    "notifications clear",
    "notifications invoke-last [action] | dismiss-last",
    "widget list                     running widgets",
    "widget activate <name>          the same as popup <name>",
    "widget restart <name>",
    "widget log <name>               a widget's output and build errors",
    "widget send <name> <json>       a message for the widget",
];

/// `40`, `40%` or `0.4` as a percentage.
fn percent(text: &str) -> Result<f32, String> {
    let value: f32 = text.trim_end_matches('%').parse().map_err(|_| format!("`{text}` isn't a percentage"))?;
    Ok(if !text.ends_with('%') && value > 0.0 && value <= 1.0 && text.contains('.') { value * 100.0 } else { value })
}

/// Reloads the configuration file. An invalid file is reported and the
/// running configuration kept.
pub(crate) fn reload(bus: &Bus) -> Result<(), String> {
    let config = match Config::locate() {
        Some(path) => Config::from_path(&path).map_err(|e| format!("configuration not reloaded: {e}"))?,
        None => Config::default(),
    };
    bus.config().set(config);
    crate::core::log::info!("configuration reloaded");
    Ok(())
}

/// The configuration file and its modification time, `None` without file.
fn config_stamp() -> Option<(PathBuf, SystemTime)> {
    let path = Config::locate()?;
    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
    Some((path, modified))
}

/// Reloads the configuration whenever the file changes. Polling the
/// modification time also catches editors that replace the file.
fn watch_config(bus: &Bus) {
    let mut stamp = config_stamp();
    // the file went missing at the last look: editors that save by moving
    // the old file away first leave it missing for a moment
    let mut missing = false;
    while !bus.stopping() {
        std::thread::sleep(Duration::from_secs(1));
        let now = config_stamp();
        if now != stamp {
            if now.is_none() && stamp.is_some() && !missing {
                missing = true;
                continue;
            }
            missing = false;
            stamp = now;
            // the editor may still be writing
            std::thread::sleep(Duration::from_millis(100));
            if let Err(e) = reload(bus) {
                crate::core::log::error!("{e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(name: Option<&str>) -> Output {
        Output { name: name.map(str::to_string), description: None, width: 1920, height: 1080, scale: 1 }
    }

    #[test]
    fn crash_loops_are_detected() {
        let mut crashes = Crashes(VecDeque::new());
        let t = Instant::now();
        assert_eq!(crashes.record(t), Some(Duration::from_secs(1)));
        assert_eq!(crashes.record(t), Some(Duration::from_secs(2)));
        assert_eq!(crashes.record(t), Some(Duration::from_secs(4)));
        assert_eq!(crashes.record(t), Some(Duration::from_secs(8)));
        assert_eq!(crashes.record(t), None);
        // old failures are forgotten
        let mut crashes = Crashes(VecDeque::new());
        for i in 0..10 {
            assert!(crashes.record(t + CRASH_WINDOW * i + Duration::from_secs(i as u64)).is_some());
        }
    }

    #[test]
    fn per_output_targets() {
        assert_eq!(targets(&[]), vec![None]);
        assert_eq!(targets(&[output(Some("A")), output(Some("B"))]), vec![Some("A".into()), Some("B".into())]);
        assert_eq!(targets(&[output(Some("A")), output(None)]), vec![None]);
        assert_eq!(instance_name(Component::Bar, Some("A"), 0), "bar@A");
        assert_eq!(instance_name(Component::Bar, Some("A"), 2), "bar@A#2");
        assert_eq!(instance_name(Component::Notifyd, Some("A"), 0), "notifyd");
    }

    #[test]
    fn components_follow_output_overrides() {
        let config = Config::parse("[output.A]\nbar = false\nwallpaper = \"none\"\n[output.B]\nwallpaper = \"fire\"\n").unwrap();
        assert!(!Component::Bar.enabled(&config, Some("A")));
        assert!(!Component::Wallpaper.enabled(&config, Some("A")));
        assert!(Component::Bar.enabled(&config, Some("B")));
        assert!(Component::Wallpaper.enabled(&config, Some("B")));
        assert!(Component::Notifyd.enabled(&config, Some("A")));
    }

    #[test]
    fn supervisor_restarts_failures_and_gives_up() {
        let (bus, _rx) = Bus::new(Config::default());
        let registry = Registry::default();
        let runs = Arc::new(Mutex::new(0));
        let counter = runs.clone();
        // CRASH_LIMIT failures with 1+2+4+8s delays would be slow: succeed
        // on the third run instead, which ends the supervisor
        supervise("test".into(), bus, registry.clone(), |_, _| true, None, move |_| {
            let run = {
                let mut runs = counter.lock().unwrap();
                *runs += 1;
                *runs
            };
            match run {
                1 => Err("first failure".into()),
                2 => panic!("second failure"),
                _ => Ok(()),
            }
        });
        let start = Instant::now();
        while registry.contains("test") && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(*runs.lock().unwrap(), 3);
        assert!(!registry.contains("test"));
    }

    #[test]
    fn unknown_commands_are_reported() {
        let (bus, _rx) = Bus::new(Config::default());
        let daemon = Daemon {
            bus,
            components: Vec::new(),
            registry: Registry::default(),
            services: Mutex::new(None),
            host: Mutex::new(None),
            launcher: Mutex::new(None),
            };
        let call = |args: &[&str]| daemon.handle(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        assert_eq!(call(&["ping"]), Ok(Value::String("pong".into())));
        assert!(call(&["popup", "nope"]).unwrap_err().contains("no widget named"));
        assert!(call(&["frobnicate"]).unwrap_err().contains("unknown command"));
        assert!(call(&["wallpaper", "set", "no-such-wallpaper"]).is_err());
        assert!(call(&["status"]).unwrap()["components"].is_object());
        assert!(call(&["widget", "restart", "nothing"]).unwrap_err().contains("not running"));
        assert!(call(&["volume", "sideways"]).is_err());
        assert!(call(&["brightness", "set", "lots"]).is_err());
        assert_eq!((percent("40"), percent("40%"), percent("0.4")), (Ok(40.0), Ok(40.0), Ok(40.0)));
    }
}
