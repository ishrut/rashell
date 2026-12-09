//! Media players through MPRIS.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    /// D-Bus name, identifies the player in actions.
    pub id: String,
    /// The application, e.g. `Spotify`.
    pub identity: String,
    /// `Playing`, `Paused` or `Stopped`.
    pub status: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Cover art, usually `file://` or `https://`.
    pub art_url: Option<String>,
    /// The track's location, e.g. `file:///music/song.flac`.
    pub url: Option<String>,
    /// Position and length in milliseconds.
    pub position: Option<u64>,
    pub length: Option<u64>,
}

impl Player {
    pub fn playing(&self) -> bool {
        self.status == "Playing"
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Media {
    pub players: Vec<Player>,
    /// The player the shell shows: chosen with `Cycle`, else one playing.
    pub current: Option<String>,
}

impl Media {
    pub fn current(&self) -> Option<&Player> {
        self.current.as_ref().and_then(|id| self.players.iter().find(|p| &p.id == id))
    }
}

/// A player command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Control {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaAction {
    /// A command for a player, the current one when `None`.
    Control(Option<String>, Control),
    /// Seeks by milliseconds (negative goes back).
    Seek(Option<String>, i64),
    /// Makes the next player current.
    Cycle,
    /// Makes a player current, by id.
    Select(String),
}
