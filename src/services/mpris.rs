//! Media players implementing MPRIS, over the session D-Bus.

use std::collections::HashMap;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedValue;

use super::{Kick, Shared};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Debug, Clone, Default)]
pub struct Players {
    pub list: Vec<Player>,
    /// Bus name of the player the user picked in the popup.
    pub selected: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Player {
    pub bus: String,
    pub identity: String,
    pub status: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art_url: Option<String>,
    /// The track's location (`xesam:url`), e.g. a `file://` path.
    pub url: Option<String>,
    pub position: Option<Duration>,
    pub length: Option<Duration>,
}

impl Player {
    pub fn playing(&self) -> bool {
        self.status == "Playing"
    }
}

impl Players {
    /// The selected player, otherwise the first one playing, otherwise the first.
    pub fn current(&self) -> Option<&Player> {
        self.selected
            .as_ref()
            .and_then(|bus| self.list.iter().find(|p| &p.bus == bus))
            .or_else(|| self.list.iter().find(|p| p.playing()))
            .or_else(|| self.list.first())
    }

    /// Selects the next player, cycling through the list.
    pub fn cycle(&mut self) {
        let index = self.current().and_then(|c| self.list.iter().position(|p| p.bus == c.bus));
        if let Some(next) = index.map(|i| (i + 1) % self.list.len().max(1)).and_then(|i| self.list.get(i)) {
            self.selected = Some(next.bus.clone());
        }
    }
}

pub fn run(shared: Shared, kick: Kick) {
    let Ok(conn) = crate::core::dbus::session() else {
        crate::core::log::warn!("no session bus, the player widget is disabled");
        return;
    };
    loop {
        let list = read(&conn);
        {
            let mut status = shared.lock();
            let players = &mut status.player;
            if players.selected.as_ref().is_some_and(|s| !list.iter().any(|p| &p.bus == s)) {
                players.selected = None;
            }
            players.list = list;
        }
        kick.wait(Duration::from_secs(1));
    }
}

fn get<T: TryFrom<OwnedValue>>(props: &HashMap<String, OwnedValue>, key: &str) -> Option<T> {
    props.get(key).and_then(|v| v.try_clone().ok()).and_then(|v| T::try_from(v).ok())
}

/// Every player on the session bus, once.
pub fn read_all(conn: &Connection) -> Vec<Player> {
    read(conn)
}

fn read(conn: &Connection) -> Vec<Player> {
    let Ok(dbus) = Proxy::new(conn, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus") else {
        return Vec::new();
    };
    let names: Vec<String> = dbus.call("ListNames", &()).unwrap_or_default();
    let mut list: Vec<Player> = names.iter().filter(|n| n.starts_with(PREFIX)).filter_map(|n| player(conn, n)).collect();
    list.sort_by(|a, b| a.bus.cmp(&b.bus));
    list
}

fn player(conn: &Connection, bus: &str) -> Option<Player> {
    let props = Proxy::new(conn, bus, PATH, "org.freedesktop.DBus.Properties").ok()?;
    let player: HashMap<String, OwnedValue> = props.call("GetAll", &(PLAYER,)).ok()?;
    let root: HashMap<String, OwnedValue> = props.call("GetAll", &("org.mpris.MediaPlayer2",)).unwrap_or_default();
    let metadata: HashMap<String, OwnedValue> = get(&player, "Metadata").unwrap_or_default();

    let micros = |v: Option<i64>| v.filter(|v| *v > 0).map(|v| Duration::from_micros(v as u64));
    let length = micros(get::<i64>(&metadata, "mpris:length").or_else(|| get::<u64>(&metadata, "mpris:length").map(|v| v as i64)));
    let artist = get::<Vec<String>>(&metadata, "xesam:artist")
        .map(|a| a.join(", "))
        .or_else(|| get::<String>(&metadata, "xesam:artist"))
        .unwrap_or_default();

    Some(Player {
        bus: bus.to_string(),
        identity: get(&root, "Identity").unwrap_or_else(|| bus.trim_start_matches(PREFIX).to_string()),
        status: get(&player, "PlaybackStatus").unwrap_or_else(|| "Stopped".into()),
        title: get(&metadata, "xesam:title").unwrap_or_default(),
        artist,
        album: get(&metadata, "xesam:album").unwrap_or_default(),
        art_url: get(&metadata, "mpris:artUrl"),
        url: get(&metadata, "xesam:url"),
        position: micros(get(&player, "Position")),
        length,
    })
}

/// Calls `PlayPause`, `Next`, `Previous` or `Stop` on a player.
pub fn control(bus: &str, method: &str) {
    let result = crate::core::dbus::session().and_then(|conn| {
        Proxy::new(&conn, bus, PATH, PLAYER)?.call_method(method, &())?;
        Ok(())
    });
    if let Err(e) = result {
        crate::core::log::warn!("player {method} failed: {e}");
    }
}

/// Seeks by `millis` milliseconds.
pub fn seek_millis(bus: &str, millis: i64) {
    let result = crate::core::dbus::session().and_then(|conn| {
        Proxy::new(&conn, bus, PATH, PLAYER)?.call_method("Seek", &(millis * 1000,))?;
        Ok(())
    });
    if let Err(e) = result {
        crate::core::log::warn!("player seek failed: {e}");
    }
}

