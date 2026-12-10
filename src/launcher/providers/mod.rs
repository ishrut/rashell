//! The launcher's providers: widgets that only answer queries (no bar
//! surface). Each is listed in `crate::widgets::WIDGETS` like any widget,
//! and named in `[launcher] providers`. Widgets that also have a bar slot
//! (windows, clipboard, power) live in `crate::widgets`.
//!
//! - [`apps`] — applications, ranked by use
//! - [`calc`] — arithmetic (`=`)
//! - [`files`] — files under your folders (`/`)
//! - [`list`] — a list of your own: a command's lines (instances of it)
//! - [`run`] — commands to run (`>`)
//! - [`web`] — web searches (`?`)

pub mod apps;
pub mod calc;
pub mod files;
pub mod list;
pub mod run;
pub mod web;
