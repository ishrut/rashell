//! The clipboard history.

use serde::{Deserialize, Serialize};

/// Text copied recently, the newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clipboard {
    pub history: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipboardAction {
    /// Puts text on the clipboard.
    Copy(String),
    /// Removes an entry from the history.
    Remove(String),
    Clear,
}
