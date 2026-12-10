//! Control socket of the daemon.
//!
//! The daemon listens on `$XDG_RUNTIME_DIR/rashell-$WAYLAND_DISPLAY.sock`.
//! A client sends one JSON line, `{"args": ["wallpaper", "set", "fire"]}`,
//! and gets one JSON line back: `{"ok": true, "result": ...}` or
//! `{"ok": false, "error": "..."}`. `rashell msg <args>` is such a client,
//! and so are the CLI commands that act on a running daemon. Only processes
//! of the same user may connect.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::core::config;

/// How long a client waits for the daemon. Requests are handled quickly,
/// they only queue work for the daemon's threads.
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Serialize, Deserialize)]
struct Request {
    args: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Response {
    ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl Response {
    fn from(result: Result<Value, String>) -> Self {
        match result {
            Ok(value) => Self { ok: true, result: Some(value), error: None },
            Err(error) => Self { ok: false, result: None, error: Some(error) },
        }
    }

    fn into_result(self) -> Result<Value, String> {
        if self.ok {
            Ok(self.result.unwrap_or(Value::Null))
        } else {
            Err(self.error.unwrap_or_else(|| "unknown error".into()))
        }
    }
}

/// The socket of the daemon of this Wayland display.
pub fn socket_path() -> PathBuf {
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    // WAYLAND_DISPLAY may be an absolute path
    let display: String = display
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
        .collect();
    config::runtime_dir().join(format!("rashell-{display}.sock"))
}

/// Why the socket could not be bound.
#[derive(Debug)]
pub enum BindError {
    /// Another daemon answers on the socket.
    AlreadyRunning,
    Io(std::io::Error),
}

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindError::AlreadyRunning => write!(f, "another rashell daemon is running"),
            BindError::Io(e) => write!(f, "{e}"),
        }
    }
}

/// The listening socket, removed when dropped.
pub struct Server {
    listener: UnixListener,
    path: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Server {
    /// Binds the socket. A socket left behind by a daemon that died is
    /// replaced, one that still answers is not.
    pub fn bind() -> Result<Self, BindError> {
        Self::bind_at(socket_path())
    }

    fn bind_at(path: PathBuf) -> Result<Self, BindError> {
        if path.exists() {
            if UnixStream::connect(&path).is_ok() {
                return Err(BindError::AlreadyRunning);
            }
            std::fs::remove_file(&path).map_err(BindError::Io)?;
        }
        let listener = UnixListener::bind(&path).map_err(BindError::Io)?;
        Ok(Self { listener, path })
    }

    /// Path of the socket, removed when the server is dropped.
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Serves requests forever, each connection on its own short lived thread.
    pub fn serve(self, handler: impl Fn(&[String]) -> Result<Value, String> + Send + Sync + 'static) {
        let handler = Arc::new(handler);
        for stream in self.listener.incoming() {
            let Ok(stream) = stream else { continue };
            if !same_user(&stream) {
                crate::core::log::warn!("refused a connection from another user");
                continue;
            }
            let handler = handler.clone();
            let _ = std::thread::Builder::new().name("ipc".into()).spawn(move || {
                if let Err(e) = handle(stream, &*handler) {
                    crate::core::log::debug!("client: {e}");
                }
            });
        }
    }
}

fn handle(stream: UnixStream, handler: &dyn Fn(&[String]) -> Result<Value, String>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line)?;
    // a client checking whether a daemon runs connects and hangs up
    if line.trim().is_empty() {
        return Ok(());
    }
    let response = match serde_json::from_str::<Request>(&line) {
        Ok(request) => {
            crate::core::log::debug!("{}", request.args.join(" "));
            Response::from(handler(&request.args))
        }
        Err(e) => Response::from(Err(format!("invalid request: {e}"))),
    };
    let mut writer = &stream;
    writeln!(writer, "{}", serde_json::to_string(&response).unwrap_or_default())
}

/// Whether the peer of `stream` runs as the same user as this process.
fn same_user(stream: &UnixStream) -> bool {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` are valid for writes of the sizes given
    let ok = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut len,
        )
    } == 0;
    // SAFETY: getuid cannot fail
    ok && cred.uid == unsafe { libc::getuid() }
}

/// Error of [`request`].
#[derive(Debug)]
pub enum RequestError {
    /// No daemon is running.
    NoDaemon,
    /// The daemon could not be reached or answered garbage.
    Transport(String),
    /// The daemon ran the command and it failed.
    Command(String),
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RequestError::NoDaemon => write!(f, "rashell is not running"),
            RequestError::Transport(e) => write!(f, "cannot talk to rashell: {e}"),
            RequestError::Command(e) => write!(f, "{e}"),
        }
    }
}

/// Sends a command to the running daemon.
pub fn request(args: &[String]) -> Result<Value, RequestError> {
    request_at(&socket_path(), args)
}

fn request_at(path: &std::path::Path, args: &[String]) -> Result<Value, RequestError> {
    let stream = UnixStream::connect(path).map_err(|_| RequestError::NoDaemon)?;
    let transport = |e: std::io::Error| RequestError::Transport(e.to_string());
    stream.set_read_timeout(Some(TIMEOUT)).map_err(transport)?;
    let request = serde_json::to_string(&Request { args: args.to_vec() }).map_err(|e| RequestError::Transport(e.to_string()))?;
    let mut writer = &stream;
    writeln!(writer, "{request}").map_err(transport)?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).map_err(transport)?;
    let response: Response = serde_json::from_str(&line).map_err(|e| RequestError::Transport(e.to_string()))?;
    response.into_result().map_err(RequestError::Command)
}

/// Sends a command when a daemon runs: `None` when none runs, so the caller
/// can do the work itself.
pub fn forward(args: &[&str]) -> Option<Result<Value, String>> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    match request(&args) {
        Err(RequestError::NoDaemon) => None,
        Err(e) => Some(Err(e.to_string())),
        Ok(value) => Some(Ok(value)),
    }
}

/// Prints a result for a human: strings as they are, the rest as JSON.
pub fn print(value: &Value, json: bool) {
    match value {
        _ if json => println!("{value}"),
        Value::Null => {}
        Value::String(s) => println!("{s}"),
        Value::Array(items) if items.iter().all(Value::is_string) => {
            for item in items {
                println!("{}", item.as_str().unwrap_or_default());
            }
        }
        other => println!("{}", serde_json::to_string_pretty(other).unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip_and_stale_sockets_are_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sock");
        // a stale socket file from a dead daemon
        drop(UnixListener::bind(&path).unwrap());
        // a process forked by another test may hold the listener for a moment
        let server = (0..50)
            .find_map(|_| match Server::bind_at(path.clone()) {
                Err(BindError::AlreadyRunning) => {
                    std::thread::sleep(Duration::from_millis(20));
                    None
                }
                other => Some(other.unwrap()),
            })
            .expect("the stale socket stayed alive");
        assert!(matches!(Server::bind_at(path.clone()), Err(BindError::AlreadyRunning)));
        std::thread::spawn(move || {
            server.serve(|args| match args {
                [cmd] if cmd == "ping" => Ok(Value::String("pong".into())),
                _ => Err(format!("unknown command `{}`", args.join(" "))),
            })
        });
        assert_eq!(request_at(&path, &["ping".into()]).unwrap(), Value::String("pong".into()));
        match request_at(&path, &["nope".into()]) {
            Err(RequestError::Command(e)) => assert_eq!(e, "unknown command `nope`"),
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(request_at(&dir.path().join("missing.sock"), &[]), Err(RequestError::NoDaemon)));
    }

    #[test]
    fn socket_names_are_sanitized() {
        // SAFETY: tests in this module don't read the variable concurrently
        unsafe { std::env::set_var("WAYLAND_DISPLAY", "/run/user/1000/wayland 1") };
        let name = socket_path().file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name, "rashell-_run_user_1000_wayland_1.sock");
    }
}
