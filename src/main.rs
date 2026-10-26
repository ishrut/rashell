//! rashell: a terminal-themed Wayland shell for niri, built with raclettui.

mod bar;
mod config;
mod icons;
mod launcher;
mod lock;
mod niri;
mod notifyd;
mod popup;
mod services;
mod ui;
mod wallpaper;

use config::Config;

const HELP: &str = "\
rashell: a terminal-themed shell for niri

usage: rashell [command]

commands:
  start                  bar, notification daemon and wallpaper (default)
  bar                    only the bar
  notifyd                only the notification daemon
  wallpaper [name]       only the wallpaper
  wallpaper list         list the wallpapers
  wallpaper set <name>   switch the running wallpaper
  wallpaper next|prev    cycle through the wallpapers
  launcher               open the launcher, or close it if it is open
  lock                   lock the session
  popup <name>           open a bar popup on its own: calendar, player,
                         clipboard, bluetooth, network, volume,
                         notifications or power
  help                   show this help
  version                show the version

configuration: ~/.config/rashell/config.toml
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = Config::load();
    let command = args.first().map(String::as_str).unwrap_or("start");
    let result = match command {
        "start" => start(config),
        "bar" => bar::run(&config, services::Services::start(config.notifications.history_size)),
        "notifyd" => notifyd::run(&config),
        "wallpaper" => wallpaper::command(&config, &args[1..]),
        "launcher" => launcher::run(&config),
        "lock" => lock::run(&config),
        "popup" => match args.get(1) {
            Some(name) => popup::standalone(config, name),
            None => Err(format!("usage: rashell popup <{}>", popup::PopupKind::NAMES.join("|"))),
        },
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
        eprintln!("rashell: {e}");
        std::process::exit(1);
    }
}

/// Runs the long lived components together. The notification daemon and
/// the wallpaper run on their own threads, a failure there is reported but
/// does not stop the bar.
fn start(config: Config) -> Result<(), String> {
    let notify_config = config.clone();
    services::spawn("notifyd", move || {
        if let Err(e) = notifyd::run(&notify_config) {
            eprintln!("rashell: notifications: {e}");
        }
    });
    let wallpaper_config = config.clone();
    services::spawn("wallpaper", move || {
        if let Err(e) = wallpaper::run(&wallpaper_config, None) {
            eprintln!("rashell: wallpaper: {e}");
        }
    });
    let services = services::Services::start(config.notifications.history_size);
    bar::run(&config, services)
}
