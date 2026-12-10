//! The monitors.

use serde::{Deserialize, Serialize};

/// A monitor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    /// Connector name, e.g. `DP-1`. `None` when the compositor doesn't send names.
    pub name: Option<String>,
    pub description: Option<String>,
    pub width: i32,
    pub height: i32,
    pub scale: i32,
}

/// Every connected monitor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outputs(pub Vec<Output>);
