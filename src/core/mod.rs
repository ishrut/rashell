//! The plumbing: the daemon and its supervisor, the bus between its
//! components, the control socket, logging, the configuration and the
//! outputs. Rarely the place to change what the shell shows.

pub mod bus;
pub mod config;
pub mod dbus;
pub mod daemon;
pub mod ipc;
pub mod log;
pub mod outputs;
