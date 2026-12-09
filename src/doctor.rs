//! `rashell doctor`: checks what rashell needs and reports what is missing.

use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, QueueHandle};

use crate::config::Config;

/// Result of one check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Ok,
    /// Something optional is missing, a feature is disabled.
    Warn,
    /// rashell can't work.
    Fail,
}

struct Report {
    failed: usize,
    warned: usize,
}

impl Report {
    fn line(&mut self, level: Level, what: &str, detail: impl AsRef<str>) {
        let mark = match level {
            Level::Ok => "ok  ",
            Level::Warn => {
                self.warned += 1;
                "warn"
            }
            Level::Fail => {
                self.failed += 1;
                "FAIL"
            }
        };
        println!("[{mark}] {what:<22} {}", detail.as_ref());
    }

    fn check(&mut self, what: &str, result: Result<String, String>, missing: Level) {
        match result {
            Ok(detail) => self.line(Level::Ok, what, detail),
            Err(detail) => self.line(missing, what, detail),
        }
    }
}

#[derive(Default)]
struct Globals(Vec<String>);

impl Dispatch<wl_registry::WlRegistry, ()> for Globals {
    fn event(state: &mut Self, _: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { interface, .. } = event {
            state.0.push(interface);
        }
    }
}

fn globals() -> Result<Vec<String>, String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    conn.display().get_registry(&queue.handle(), ());
    let mut globals = Globals::default();
    queue.roundtrip(&mut globals).map_err(|e| e.to_string())?;
    Ok(globals.0)
}

fn on_path(program: &str) -> Result<String, String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|p| p.is_file())
        .map(|p| p.display().to_string())
        .ok_or_else(|| format!("{program} not found in PATH"))
}

/// Whether a D-Bus name has an owner on the session or system bus.
fn bus_name(system: bool, name: &str) -> Result<String, String> {
    let conn = if system { zbus::blocking::Connection::system() } else { zbus::blocking::Connection::session() }
        .map_err(|e| format!("no {} bus: {e}", if system { "system" } else { "session" }))?;
    let proxy = zbus::blocking::fdo::DBusProxy::new(&conn).map_err(|e| e.to_string())?;
    let bus_name = zbus::names::BusName::try_from(name).map_err(|e| e.to_string())?;
    match proxy.name_has_owner(bus_name) {
        Ok(true) => Ok(name.to_string()),
        Ok(false) => Err(format!("{name} is not running")),
        Err(e) => Err(e.to_string()),
    }
}

/// Who serves notifications: rashell's notifyd can't start while another
/// daemon owns the name.
fn notification_server() -> Result<String, String> {
    use crate::services::notifications::{BUS, PATH};
    bus_name(false, BUS).map_err(|_| "no notification daemon, `rashell` starts one".to_string())?;
    let conn = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    let proxy = zbus::blocking::Proxy::new(&conn, BUS, PATH, BUS).map_err(|e| e.to_string())?;
    let (name, _, version, _): (String, String, String, String) =
        proxy.call("GetServerInformation", &()).map_err(|e| e.to_string())?;
    if name == "rashell" {
        Ok(format!("rashell {version}"))
    } else {
        Err(format!("served by {name} {version}, rashell's notification daemon can't start next to it"))
    }
}

pub fn run() -> Result<(), String> {
    let mut report = Report { failed: 0, warned: 0 };
    println!("rashell {}", env!("CARGO_PKG_VERSION"));

    // configuration
    let config = match Config::locate() {
        Some(path) => match Config::from_path(&path) {
            Ok(config) => {
                report.line(Level::Ok, "configuration", path.display().to_string());
                config
            }
            Err(e) => {
                report.line(Level::Fail, "configuration", e);
                Config::default()
            }
        },
        None => {
            report.line(Level::Ok, "configuration", "no file, using the defaults");
            Config::default()
        }
    };

    // wayland
    match globals() {
        Ok(globals) => {
            let has = |name: &str| globals.iter().any(|g| g == name);
            report.line(Level::Ok, "wayland", std::env::var("WAYLAND_DISPLAY").unwrap_or_default());
            for (global, level, feature) in [
                ("zwlr_layer_shell_v1", Level::Fail, "bar, popups, wallpaper"),
                ("ext_session_lock_manager_v1", Level::Warn, "lock screen"),
                ("zwlr_data_control_manager_v1", Level::Warn, "clipboard history"),
                ("wp_fractional_scale_manager_v1", Level::Warn, "fractional scaling (integer scaling still works)"),
            ] {
                let result = if has(global) { Ok(feature.to_string()) } else { Err(format!("missing, no {feature}")) };
                report.check(global, result, level);
            }
        }
        Err(e) => report.line(Level::Fail, "wayland", format!("cannot connect: {e}")),
    }
    match crate::outputs::current() {
        Ok(outputs) if !outputs.is_empty() => {
            let names: Vec<String> = outputs
                .iter()
                .map(|o| format!("{} ({}x{}@{})", o.name.as_deref().unwrap_or("?"), o.width, o.height, o.scale))
                .collect();
            report.line(Level::Ok, "outputs", names.join(", "));
        }
        Ok(_) => report.line(Level::Warn, "outputs", "none"),
        Err(_) => {}
    }

    // compositor
    let backend = crate::compositor::get();
    match backend.name() {
        "niri" => report.check(
            "compositor",
            crate::compositor::niri::request(serde_json::json!("Version"))
                .map(|v| format!("niri {}", v["Version"].as_str().unwrap_or("?")))
                .map_err(|e| format!("niri does not answer: {e}")),
            Level::Warn,
        ),
        name => report.line(Level::Warn, "compositor", format!("{name}: no workspaces or windows in the bar")),
    }

    // rendering
    let builder = crate::ui::builder(&config, "rashell-doctor", config.font_size);
    report.check(
        "font",
        builder.cell_size().map(|(w, h)| format!("{} at {}px, cells {w}x{h}", config.font.as_ref().map_or("monospace".into(), |p| p.display().to_string()), config.font_size)).map_err(|e| e.to_string()),
        Level::Fail,
    );
    report.check(
        "gpu (vulkan)",
        raclettui::offscreen::Offscreen::new(&builder)
            .map(|_| "usable".to_string())
            .map_err(|e| format!("{e} (is libvulkan on LD_LIBRARY_PATH? the nix package and dev shell set it)")),
        Level::Fail,
    );

    // daemon
    report.check(
        "daemon",
        crate::ipc::request(&["status".into()])
            .map(|s| format!("running, pid {}", s["pid"]))
            .map_err(|e| e.to_string()),
        Level::Warn,
    );

    // lock screen
    report.check(
        "password helper",
        crate::lock::helper().map(|p| p.display().to_string()).ok_or_else(|| "no setuid unix_chkpwd, `rashell lock` refuses to lock".into()),
        Level::Warn,
    );

    // services
    report.check("notifications", notification_server(), Level::Warn);
    report.check("networkmanager", bus_name(true, "org.freedesktop.NetworkManager"), Level::Warn);
    report.check("bluez", bus_name(true, "org.bluez"), Level::Warn);
    let pipewire = crate::config::runtime_dir().join("pipewire-0");
    report.check(
        "pipewire (volume)",
        if pipewire.exists() { Ok(pipewire.display().to_string()) } else { Err("no PipeWire socket, the volume widget is hidden".into()) },
        Level::Warn,
    );
    report.check("systemctl (power)", on_path("systemctl"), Level::Warn);
    report.check(
        "widget sdk",
        crate::widgets::sdk_dir().filter(|d| d.join("Cargo.toml").is_file()).map(|d| d.display().to_string()).ok_or_else(|| "not found, set RASHELL_SDK (needed to build your own widgets)".to_string()),
        Level::Warn,
    );
    report.check("cargo (widgets)", on_path("cargo").map_err(|e| format!("{e}: your own widgets can't be built")), Level::Warn);
    let cache = crate::widgets::script::cache_dir();
    report.check(
        "widget cache",
        std::fs::create_dir_all(&cache).map(|()| cache.display().to_string()).map_err(|e| format!("{}: {e}", cache.display())),
        Level::Warn,
    );
    let broken: Vec<String> = crate::widgets::all(&config)
        .into_iter()
        .filter_map(|source| crate::widgets::script::Script::load(&source.script).err())
        .collect();
    report.check("widget scripts", if broken.is_empty() { Ok("all parse".into()) } else { Err(broken.join("; ")) }, Level::Warn);

    println!();
    match (report.failed, report.warned) {
        (0, 0) => {
            println!("everything is fine");
            Ok(())
        }
        (0, warned) => {
            println!("{warned} warning(s): the matching features are disabled");
            Ok(())
        }
        (failed, _) => Err(format!("{failed} check(s) failed")),
    }
}
