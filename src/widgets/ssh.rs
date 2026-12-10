//! Launcher provider: hosts from `~/.ssh/config` and `~/.ssh/known_hosts`,
//! after `ssh `. Choosing one opens a terminal running `ssh host`.

use std::path::Path;

use crate::widgets::sdk::launcher::{Item, Query, fuzzy, shell_quote, terminal};
use crate::widgets::sdk::prelude::*;

use crate::widgets::{LauncherMeta, Meta};

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "ssh",
    surfaces: &[],
    launcher: Some(LauncherMeta { prefix: Some("ssh "), global: None }),
    params: r#"
terminal = ""   # $TERMINAL, then alacritty
"#,
};

#[derive(Deserialize, Default)]
#[serde(default)]
struct Params {
    terminal: String,
}

/// `Host` names of an ssh config, without patterns.
fn config_hosts(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let (key, rest) = line.split_once(char::is_whitespace)?;
            key.eq_ignore_ascii_case("host").then_some(rest)
        })
        .flat_map(|rest| rest.split_whitespace().map(String::from).collect::<Vec<_>>())
        .filter(|h| !h.contains(['*', '?', '!']))
        .collect()
}

/// Host names of a known_hosts file, skipping hashed ones.
fn known_hosts(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.starts_with('|') && !l.starts_with('@'))
        .filter_map(|l| l.split_whitespace().next())
        .flat_map(|names| names.split(','))
        .map(|name| {
            // [host]:port
            match name.strip_prefix('[').and_then(|n| n.split_once("]:")) {
                Some((host, port)) => format!("{host} -p {port}"),
                None => name.to_string(),
            }
        })
        .filter(|h| !h.is_empty())
        .collect()
}

fn hosts(dir: &Path) -> Vec<String> {
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
    let mut hosts = config_hosts(&read("config"));
    for host in known_hosts(&read("known_hosts")) {
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
}

pub struct Ssh {
    params: Params,
}

impl RashellWidget for Ssh {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        Ssh { params: ctx.params().unwrap_or_default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        if let Event::Params = event {
            self.params = ctx.params().unwrap_or_default();
        }
        Redraw::No
    }

    fn size(&self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo) -> (u16, u16) {
        (0, 0)
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, _buf: &mut Buffer, _ui: &mut Ui) {}

    fn query(&mut self, _ctx: &mut Ctx<Self>, query: &Query) -> Vec<Item> {
        let dir = Path::new(&std::env::var("HOME").unwrap_or_default()).join(".ssh");
        let list = hosts(&dir);
        let count = list.len() as i32;
        list.into_iter()
            .enumerate()
            .filter_map(|(i, host)| {
                let score = fuzzy(&query.text, &host)? * 2 + count - i as i32;
                Some(Item::new(host.clone(), host).subtitle("ssh").icon("⇄").score(score))
            })
            .collect()
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, _action: &str) {
        // `host -p port` stays two arguments
        let args: Vec<String> = item.split_whitespace().map(shell_quote).collect();
        ctx.act_or_log(CompositorAction::SpawnShell(format!("{} -e ssh {}", terminal(&self.params.terminal), args.join(" "))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hosts() {
        assert_eq!(config_hosts("Host box nas\n  HostName 10.0.0.2\nHost *\nhost  pi\n"), ["box", "nas", "pi"]);
        assert_eq!(known_hosts("github.com,140.82.1.1 ssh-ed25519 AAA\n|1|hash= ssh-rsa B\n[git.lan]:2222 ssh-ed25519 C\n"), ["github.com", "140.82.1.1", "git.lan -p 2222"]);
    }
}
