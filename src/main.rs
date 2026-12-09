//! rashell: a terminal-themed Wayland shell for niri, built with raclettui.

mod bar;
mod bus;
mod compositor;
mod config;
mod daemon;
mod doctor;
mod icons;
mod ipc;
mod launcher;
mod lock;
mod log;
mod notifyd;
mod outputs;
mod popup;
mod services;
mod ui;
mod wallpaper;

use config::Config;
use daemon::Component;

const HELP: &str = "\
rashell: a terminal-themed shell for niri

usage: rashell [command]

commands:
  start                  the daemon: bars, wallpapers and notifications (default)
  bar | notifyd          a daemon running only that component
  wallpaper              a daemon running only the wallpapers
  wallpaper <name>       select a wallpaper, then as above
  wallpaper list         list the wallpapers
  wallpaper set <name>   select the wallpaper
  wallpaper next|prev    cycle through the wallpapers
  launcher               open the launcher, or close it if it is open
  popup <name>           toggle a popup: calendar, player, clipboard,
                         bluetooth, network, volume, notifications or power
  lock                   lock the session
  msg <command> [--json] send a command to the daemon, `rashell msg help`
  outputs                list the outputs (monitors)
  doctor                 check what rashell needs
  help                   show this help
  version                show the version

configuration: ~/.config/rashell/config.toml, reloaded when it changes
logging: RASHELL_LOG=error|warn|info|debug
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("start");
    let result = match command {
        "start" => daemon::run(Component::ALL.to_vec()),
        "bar" => daemon::run(vec![Component::Bar]),
        "notifyd" => daemon::run(vec![Component::Notifyd]),
        "wallpaper" => wallpaper_command(&args[1..]),
        "launcher" => match ipc::forward(&["launcher", "toggle"]) {
            Some(result) => result.map(drop),
            None => launcher::standalone(&Config::load()),
        },
        "popup" => match args.get(1) {
            Some(name) => match ipc::forward(&["popup", name]) {
                Some(result) => result.map(drop),
                None => popup::standalone(Config::load(), name),
            },
            None => Err(format!("usage: rashell popup <{}>", popup::PopupKind::NAMES.join("|"))),
        },
        "lock" => lock::run(&Config::load()),
        "msg" => msg(&args[1..]),
        "outputs" => outputs::current().map(|list| {
            for o in list {
                println!("{:<12} {}x{} scale {}  {}", o.name.as_deref().unwrap_or("?"), o.width, o.height, o.scale, o.description.unwrap_or_default());
            }
        }),
        "doctor" => doctor::run(),
        "help" | "-h" | "--help" => {
            print!("{HELP}");
            Ok(())
        }
        "version" | "-V" | "--version" => {
            println!("rashell {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(format!("unknown command `{other}`, see `rashell help`")),
    };
    if let Err(e) = result {
        log::error!("{e}");
        std::process::exit(1);
    }
}

/// `rashell wallpaper ...`: selection goes through the daemon when it runs.
fn wallpaper_command(args: &[String]) -> Result<(), String> {
    let config = Config::load();
    match args.first().map(String::as_str) {
        None => daemon::run(vec![Component::Wallpaper]),
        Some("list") => wallpaper::command(&config, args),
        Some(action @ ("set" | "next" | "prev")) => {
            let mut forwarded = vec!["wallpaper", action];
            forwarded.extend(args.get(1).map(String::as_str));
            match ipc::forward(&forwarded) {
                Some(result) => result.map(|name| ipc::print(&name, false)),
                None => wallpaper::command(&config, args),
            }
        }
        Some(name) if wallpaper::all_names().iter().any(|n| n == name) => match ipc::forward(&["wallpaper", "set", name]) {
            Some(result) => result.map(drop),
            None => {
                wallpaper::select(&config, "set", Some(name))?;
                daemon::run(vec![Component::Wallpaper])
            }
        },
        Some(other) => Err(format!("unknown wallpaper `{other}`, see `rashell wallpaper list`")),
    }
}

/// `rashell msg <command...> [--json]`.
fn msg(args: &[String]) -> Result<(), String> {
    let json = args.iter().any(|a| a == "--json");
    let args: Vec<String> = args.iter().filter(|a| *a != "--json").cloned().collect();
    if args.is_empty() {
        return Err("usage: rashell msg <command> [--json], see `rashell msg help`".into());
    }
    let value = ipc::request(&args).map_err(|e| e.to_string())?;
    ipc::print(&value, json);
    Ok(())
}
