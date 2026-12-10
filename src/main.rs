//! rashell: a terminal-themed Wayland shell for niri, built with raclettui.

mod bar;
mod bus;
mod compositor;
mod config;
mod daemon;
mod dim;
mod idle;
mod images;
mod desktop;
mod doctor;
mod ipc;
mod launcher;
mod lock;
mod location;
mod log;
mod notifyd;
mod osd;
mod outputs;
mod polkit;
mod popup;
mod profiles;
mod services;
mod theme;
mod ui;
mod wallpaper;
mod widgets;

use config::Config;
use daemon::Component;

const HELP: &str = "\
rashell: a terminal-themed shell for niri

usage: rashell [command]

commands:
  start                  the daemon: bars, wallpapers and notifications (default)
  bar | notifyd | desktop  a daemon running only that component
  wallpaper              a daemon running only the wallpapers
  wallpaper <name>       select a wallpaper, then as above
  wallpaper list         list the wallpapers
  wallpaper set <name>   select the wallpaper
  wallpaper next|prev    cycle through the wallpapers
  wallpaper pick         a picker with live previews
  launcher               open the launcher, or close it if it is open
  dmenu [-p prompt]      pick one of the lines of stdin, print it
  theme [list]           the built-in palettes
  theme show             the colors in use, as [theme] lines
  theme generate [w]     palettes from a wallpaper or a picture
  theme templates        the bundled app templates
  theme dark|light|toggle  switch the running shell
  look [list]            the built-in looks (layout, theme, fonts, motion)
  look export            the look of your configuration, to keep or share
  popup <widget>         toggle a widget's popup: clock, player, clipboard,
                         bluetooth, network, volume, notifications, power, …
  lock [--off]           lock the session (and turn the screens off)
  widget list            the widgets: bundled, yours and configured ones
  widget new <name>      start a widget in ~/.config/rashell/widgets/<name>.rs
  widget build <w>       compile a widget (a name or a .rs file), showing errors
  widget run <w>         show a widget in a window, rebuilt when it is saved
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
        "desktop" => daemon::run(vec![Component::Desktop]),
        "wallpaper" => wallpaper_command(&args[1..]),
        "launcher" => match ipc::forward(&["launcher", "toggle"]) {
            Some(result) => result.map(drop),
            None => launcher::standalone(&Config::load()),
        },
        "dmenu" => match launcher::dmenu(&Config::load(), &args[1..]) {
            Ok(code) => std::process::exit(code),
            Err(e) => Err(e),
        },
        "look" => theme::looks::command(&args[1..]),
        "theme" => match args.get(1).map(String::as_str) {
            Some(mode @ ("dark" | "light" | "toggle")) => match ipc::forward(&["theme", mode]) {
                Some(result) => result.map(drop),
                None => Err("rashell is not running: dark and light switch the running shell".into()),
            },
            _ => theme::command(&args[1..]),
        },
        "popup" => match args.get(1) {
            Some(name) => match ipc::forward(&["popup", name]) {
                Some(result) => result.map(drop),
                None => widgets::preview::popup(name),
            },
            None => Err("usage: rashell popup <widget>".into()),
        },
        "lock" => lock::run(&Config::load(), &args[1..]),
        "msg" => msg(&args[1..]),
        "widget" | "widgets" => widget_command(&args[1..]),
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
        Some("pick") => match ipc::forward(&["wallpaper", "pick"]) {
            Some(result) => result.map(drop),
            None => Err("the picker needs the running shell".into()),
        },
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

/// `rashell widget ...`.
fn widget_command(args: &[String]) -> Result<(), String> {
    let arg = |i: usize, usage: &str| args.get(i).map(String::as_str).ok_or_else(|| format!("usage: rashell widget {usage}"));
    match args.first().map(String::as_str) {
        None | Some("list") => {
            let config = Config::load();
            let running = ipc::forward(&["widget", "list"]).and_then(Result::ok).unwrap_or_default();
            let status = |name: &str| {
                running.as_array().and_then(|list| list.iter().find(|w| w["name"] == name)).map(|w| w["status"].as_str().unwrap_or("").to_string())
            };
            for source in widgets::all(&config) {
                let state = status(&source.name).unwrap_or_default();
                println!("{:<16} {:<8} {:<9} {}", source.name, source.origin.name(), state, source.script.display());
            }
            Ok(())
        }
        Some("new") => {
            let path = widgets::new_widget(arg(1, "new <name>")?)?;
            println!("{}", path.display());
            Ok(())
        }
        Some("build") => {
            let config = Config::load();
            let source = widgets::resolve_arg(arg(1, "build <name|file.rs>")?, &config)?;
            let script = widgets::script::Script::load(&source.script)?;
            let sdk = widgets::sdk_dir().ok_or("the widget SDK is not installed (set RASHELL_SDK)")?;
            let binary = widgets::script::build(&script, &sdk, &widgets::script::cache_dir(), widgets::script::Output::Inherit)?;
            println!("{}", binary.display());
            Ok(())
        }
        Some("run") => widgets::preview::run(arg(1, "run <name|file.rs>")?),
        Some(other) => Err(format!("unknown widget command `{other}`, see `rashell help`")),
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
