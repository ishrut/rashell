//! The polkit authentication agent, see `docs/design/polkit.md`.
//!
//! It registers for our session when no other agent holds it (and keeps
//! trying while one does), shows a password dialog when polkit asks, and
//! hands the password to polkit's own helper, which runs PAM and answers
//! polkit. rashell never decides anything: errors end in failure.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use raclettui::event::KeyCode;
use raclettui::{KeyboardInteractivity, Layer};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Widget;
use zbus::zvariant::{OwnedValue, Value};

use crate::core::bus::Bus;
use crate::core::config::Theme;
use crate::ui::{self, Input, Pointer};

const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AGENT_PATH: &str = "/dev/rashell/PolkitAgent";
const HELPER_SOCKET: &str = "/run/polkit/agent-helper.socket";
/// Where distributions put the setuid helper.
const HELPERS: [&str; 5] = [
    "/run/wrappers/bin/polkit-agent-helper-1",
    "/usr/lib/polkit-1/polkit-agent-helper-1",
    "/usr/libexec/polkit-agent-helper-1",
    "/usr/lib/policykit-1/polkit-agent-helper-1",
    "/usr/libexec/polkit-1/polkit-agent-helper-1",
];
/// Password attempts per request.
const TRIES: usize = 3;

/// Overwrites a secret before letting it go.
fn wipe(secret: &mut String) {
    // SAFETY: zero bytes are valid UTF-8
    unsafe { secret.as_mut_vec().fill(0) };
    secret.clear();
}

/// The name of user `uid`.
fn user_name(uid: u32) -> Option<String> {
    let mut buf = vec![0u8; 4096];
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: getpwuid_r with a buffer we own
    let rc = unsafe { libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr().cast(), buf.len(), &mut result) };
    if rc != 0 || result.is_null() {
        return None;
    }
    // SAFETY: pw_name points into buf, NUL terminated
    Some(unsafe { std::ffi::CStr::from_ptr(pwd.pw_name) }.to_string_lossy().into_owned())
}

/// The users an identity list allows, ours first.
fn users(identities: &[(String, HashMap<String, OwnedValue>)]) -> Vec<String> {
    let me = user_name(unsafe { libc::getuid() });
    let mut names: Vec<String> = identities
        .iter()
        .filter(|(kind, _)| kind == "unix-user")
        .filter_map(|(_, details)| u32::try_from(&**details.get("uid")?).ok())
        .filter_map(user_name)
        .collect();
    names.dedup();
    if let Some(me) = me
        && let Some(i) = names.iter().position(|n| *n == me)
    {
        let mine = names.remove(i);
        names.insert(0, mine);
    }
    names
}

// ---- the helper ----

/// A conversation with polkit's helper.
struct Helper {
    reader: BufReader<Box<dyn std::io::Read + Send>>,
    writer: Box<dyn Write + Send>,
    child: Option<Child>,
}

impl Helper {
    /// Starts authenticating `user` for `cookie`: the socket-activated
    /// helper, else the setuid one.
    fn start(user: &str, cookie: &str) -> Result<Self, String> {
        if let Ok(stream) = UnixStream::connect(HELPER_SOCKET) {
            let mut writer = stream.try_clone().map_err(|e| e.to_string())?;
            writer.write_all(format!("{user}\n{cookie}\n").as_bytes()).map_err(|e| e.to_string())?;
            return Ok(Self { reader: BufReader::new(Box::new(stream)), writer: Box::new(writer), child: None });
        }
        let path = HELPERS.iter().find(|p| std::path::Path::new(p).exists()).ok_or("polkit's agent helper isn't installed")?;
        let mut child = Command::new(path).arg(user).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let mut stdin = child.stdin.take().ok_or("no helper stdin")?;
        stdin.write_all(format!("{cookie}\n").as_bytes()).map_err(|e| e.to_string())?;
        let stdout = child.stdout.take().ok_or("no helper stdout")?;
        Ok(Self { reader: BufReader::new(Box::new(stdout)), writer: Box::new(stdin), child: Some(child) })
    }

    /// The next line, `None` when the helper went away.
    fn line(&mut self) -> Option<String> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim_end_matches(['\n', '\r']).to_string()),
        }
    }

    /// Sends an answer; the secret is wiped.
    fn answer(&mut self, secret: &mut String) -> bool {
        let mut line = std::mem::take(secret);
        line.push('\n');
        let ok = self.writer.write_all(line.as_bytes()).and_then(|()| self.writer.flush()).is_ok();
        wipe(&mut line);
        ok
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// What a helper line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// A prompt, and whether the answer shows while typed.
    Prompt(String, bool),
    Error(String),
    Info(String),
    Success,
    Failure,
}

fn step(line: &str) -> Option<Step> {
    let text = |prefix: &str| line.strip_prefix(prefix).map(|t| t.trim().to_string());
    if let Some(t) = text("PAM_PROMPT_ECHO_OFF") {
        Some(Step::Prompt(t, false))
    } else if let Some(t) = text("PAM_PROMPT_ECHO_ON") {
        Some(Step::Prompt(t, true))
    } else if let Some(t) = text("PAM_ERROR_MSG") {
        Some(Step::Error(t))
    } else if let Some(t) = text("PAM_TEXT_INFO") {
        Some(Step::Info(t))
    } else if line == "SUCCESS" {
        Some(Step::Success)
    } else if line == "FAILURE" {
        Some(Step::Failure)
    } else {
        None
    }
}

// ---- the dialog ----

/// What the dialog shows.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub message: String,
    pub action: String,
    pub users: Vec<String>,
    pub user: usize,
    pub prompt: String,
    /// Typed so far: its length only, unless `echo`.
    pub typed: usize,
    pub echo_text: Option<String>,
    pub status: String,
    pub busy: bool,
}

/// The first line of `text` fitting `width`, broken at a space, and the rest.
fn split_line(text: &str, width: usize) -> (String, String) {
    if text.chars().count() <= width {
        return (text.to_string(), String::new());
    }
    let head: String = text.chars().take(width).collect();
    let cut = head.rfind(' ').filter(|i| *i > 0).unwrap_or(head.len());
    (text[..cut].trim_end().to_string(), text[cut..].trim_start().to_string())
}

/// Draws the dialog.
pub fn draw(view: &View, theme: &Theme, buf: &mut Buffer, area: Rect) {
    if area.is_empty() {
        return;
    }
    buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
    theme.block().border_style(Style::new().fg(theme.accent)).title(" authentication ").render(area, buf);
    let inner = Rect::new(area.x + 2, area.y + 1, area.width.saturating_sub(4), area.height.saturating_sub(2));
    if inner.is_empty() {
        return;
    }
    let w = inner.width as usize;
    let mut y = inner.y;
    let mut line = |buf: &mut Buffer, text: &str, style: Style| {
        if y < inner.bottom() {
            buf.set_stringn(inner.x, y, ui::ellipsize(text, w), w, style);
        }
        y += 1;
    };
    // the message on up to two lines
    let bold = Style::new().fg(theme.fg).add_modifier(Modifier::BOLD);
    let (first, rest) = split_line(&view.message, w);
    line(buf, &first, bold);
    if !rest.is_empty() {
        line(buf, &rest, bold);
    }
    line(buf, &view.action, Style::new().fg(theme.dim));
    if rest.is_empty() {
        line(buf, "", Style::new());
    }
    let user = view.users.get(view.user).cloned().unwrap_or_default();
    let switch = if view.users.len() > 1 { "  (tab: another user)" } else { "" };
    line(buf, &format!("as {user}{switch}"), Style::new().fg(theme.fg));
    let field = match &view.echo_text {
        Some(text) => text.clone(),
        None => "•".repeat(view.typed),
    };
    let prompt = if view.prompt.is_empty() { "Password:".to_string() } else { view.prompt.clone() };
    line(buf, &format!("{prompt} {field}{}", if view.busy { "" } else { "▏" }), Style::new().fg(theme.accent));
    line(buf, "", Style::new());
    let status = if view.busy { "checking…" } else { view.status.as_str() };
    line(buf, status, Style::new().fg(if view.status.is_empty() || view.busy { theme.dim } else { theme.red }));
    if inner.height > 1 {
        let hint = "enter: authenticate · esc: cancel";
        buf.set_stringn(inner.x, inner.bottom() - 1, ui::ellipsize(hint, w), w, Style::new().fg(theme.dim));
    }
}

struct Dialog {
    term: ui::Term,
    events: raclettui::event::EventReader,
    pointer: Pointer,
}

/// What the user did.
enum Answer {
    Text(String),
    NextUser,
    Cancel,
}

impl Dialog {
    fn open(bus: &Bus) -> Result<Self, String> {
        let config = bus.config().get();
        let builder = ui::builder(&config, "rashell-polkit", config.font_size).set_layer(Layer::Overlay).set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        let (cw, ch) = ui::cell_metrics(&builder);
        let builder = builder.set_width(58 * cw).set_height(11 * ch);
        let (term, events) = ui::open(builder).map_err(|e| e.to_string())?;
        Ok(Self { term, events, pointer: Pointer::default() })
    }

    fn show(&mut self, view: &View, theme: &Theme) {
        let _ = self.term.draw(|f| {
            let area = f.area();
            draw(view, theme, f.buffer_mut(), area);
        });
    }

    /// Waits for an answer to the view's prompt.
    fn ask(&mut self, view: &mut View, theme: &Theme, cancel: &AtomicBool) -> Answer {
        let mut text = String::new();
        loop {
            view.typed = text.chars().count();
            if view.echo_text.is_some() {
                view.echo_text = Some(text.clone());
            }
            self.show(view, theme);
            if cancel.load(Ordering::Relaxed) {
                wipe(&mut text);
                return Answer::Cancel;
            }
            let Ok(inputs) = self.pointer.wait(&self.events, Duration::from_millis(200)) else {
                wipe(&mut text);
                return Answer::Cancel;
            };
            for input in inputs {
                match input {
                    Input::Key(key) if key.is_press() => match key.code {
                        KeyCode::Esc => {
                            wipe(&mut text);
                            return Answer::Cancel;
                        }
                        KeyCode::Enter => return Answer::Text(text),
                        KeyCode::Tab if view.users.len() > 1 => {
                            wipe(&mut text);
                            return Answer::NextUser;
                        }
                        KeyCode::Backspace => {
                            text.pop();
                        }
                        KeyCode::Char('u') if ui::ctrl(&key) => wipe(&mut text),
                        KeyCode::Char(c) if !ui::ctrl(&key) => text.push(c),
                        _ => {}
                    },
                    Input::Closed => {
                        wipe(&mut text);
                        return Answer::Cancel;
                    }
                    _ => {}
                }
            }
        }
    }
}

/// One request: true when polkit's helper reported success.
fn authenticate(bus: &Bus, message: &str, action: &str, users: Vec<String>, cookie: &str, cancel: &AtomicBool) -> Result<bool, String> {
    if users.is_empty() {
        return Err("no user to authenticate as".into());
    }
    let theme = bus.config().get().theme;
    crate::core::log::debug!("opening the dialog");
    let mut dialog = Dialog::open(bus)?;
    crate::core::log::debug!("dialog open");
    let mut view = View { message: message.to_string(), action: action.to_string(), users, ..View::default() };
    let mut tries = 0;
    while tries < TRIES {
        let user = view.users[view.user].clone();
        let mut helper = Helper::start(&user, cookie)?;
        crate::core::log::debug!("helper started for {user}");
        view.busy = true;
        dialog.show(&view, &theme);
        crate::core::log::debug!("shown");
        // the conversation: prompts answered from the dialog
        let outcome = loop {
            let Some(line) = helper.line() else { break Step::Failure };
            let kind = match step(&line) {
                Some(Step::Prompt(..)) => "a prompt",
                Some(Step::Error(_)) => "an error",
                Some(Step::Info(_)) => "a message",
                Some(Step::Success) => "SUCCESS",
                Some(Step::Failure) => "FAILURE",
                None => "something else",
            };
            crate::core::log::debug!("helper says {kind}");
            match step(&line) {
                Some(Step::Prompt(prompt, echo)) => {
                    (view.prompt, view.busy) = (prompt, false);
                    view.echo_text = echo.then(String::new);
                    let answer = dialog.ask(&mut view, &theme, cancel);
                    crate::core::log::debug!("the user answered: {}", match answer { Answer::Text(_) => "text", Answer::NextUser => "another user", Answer::Cancel => "cancel" });
                    match answer {
                        Answer::Text(mut secret) => {
                            view.busy = true;
                            view.status.clear();
                            dialog.show(&view, &theme);
                            if !helper.answer(&mut secret) {
                                break Step::Failure;
                            }
                        }
                        Answer::NextUser => {
                            view.user = (view.user + 1) % view.users.len();
                            break Step::Info(String::new());
                        }
                        Answer::Cancel => return Ok(false),
                    }
                }
                Some(Step::Error(text)) | Some(Step::Info(text)) => view.status = text,
                Some(Step::Success) => return Ok(true),
                Some(Step::Failure) | None => break Step::Failure,
            }
        };
        if outcome == Step::Failure {
            tries += 1;
            view.status = "that didn't work, try again".into();
        }
        drop(helper);
    }
    Ok(false)
}

// ---- the agent ----

struct Agent {
    bus: Bus,
    /// Requests in progress, by cookie: set to cancel them.
    cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Agent {
    async fn begin_authentication(
        &self,
        action_id: String,
        message: String,
        _icon_name: String,
        _details: HashMap<String, String>,
        cookie: String,
        identities: Vec<(String, HashMap<String, OwnedValue>)>,
    ) -> zbus::fdo::Result<()> {
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancels.lock().unwrap_or_else(|e| e.into_inner()).insert(cookie.clone(), cancel.clone());
        let (tx, rx) = async_channel::bounded(1);
        let (bus, users, request_cookie) = (self.bus.clone(), users(&identities), cookie.clone());
        crate::core::log::info!("polkit asks to authenticate for {action_id}");
        let spawned = std::thread::Builder::new().name("polkit-dialog".into()).spawn(move || {
            let result = authenticate(&bus, &message, &action_id, users, &request_cookie, &cancel);
            let _ = tx.send_blocking(result);
        });
        let result = match spawned {
            Ok(_) => rx.recv().await.unwrap_or_else(|_| Err("the dialog went away".into())),
            Err(e) => Err(e.to_string()),
        };
        self.cancels.lock().unwrap_or_else(|e| e.into_inner()).remove(&cookie);
        match result {
            Ok(true) => Ok(()),
            Ok(false) => Err(zbus::fdo::Error::Failed("cancelled".into())),
            Err(e) => {
                crate::core::log::warn!("polkit authentication: {e}");
                Err(zbus::fdo::Error::Failed(e))
            }
        }
    }

    fn cancel_authentication(&self, cookie: String) {
        if let Some(cancel) = self.cancels.lock().unwrap_or_else(|e| e.into_inner()).get(&cookie) {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// The subject to register for: our session (or, for testing, a process
/// given by `RASHELL_POLKIT_PID`).
fn subject(conn: &zbus::blocking::Connection) -> Option<(&'static str, HashMap<&'static str, Value<'static>>)> {
    if let Some(pid) = std::env::var("RASHELL_POLKIT_PID").ok().and_then(|p| p.parse::<u32>().ok()) {
        return Some(("unix-process", HashMap::from([("pid", Value::U32(pid)), ("start-time", Value::U64(0))])));
    }
    let id = match std::env::var("XDG_SESSION_ID") {
        Ok(id) if !id.is_empty() => id,
        _ => {
            let manager = zbus::blocking::Proxy::new(conn, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager").ok()?;
            let path: zbus::zvariant::OwnedObjectPath = manager.call("GetSessionByPID", &(std::process::id(),)).ok()?;
            let session = zbus::blocking::Proxy::new(conn, "org.freedesktop.login1", path, "org.freedesktop.login1.Session").ok()?;
            session.get_property::<String>("Id").ok()?
        }
    };
    Some(("unix-session", HashMap::from([("session-id", Value::from(id))])))
}

/// Serves as the session's agent whenever no other one does.
pub fn run(bus: &Bus) {
    let agent = Agent { bus: bus.clone(), cancels: Arc::default() };
    // on the shared system connection
    let serve = |conn: zbus::blocking::Connection| {
        let served = conn.object_server().at(AGENT_PATH, agent);
        served.map(|_| conn)
    };
    let conn = match crate::core::dbus::system().and_then(serve) {
        Ok(conn) => conn,
        Err(e) => {
            crate::core::log::debug!("no polkit agent: {e}");
            return;
        }
    };
    let Some(subject) = subject(&conn) else {
        crate::core::log::debug!("no polkit agent: no session to serve");
        return;
    };
    let locale = std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into());
    let mut registered = false;
    let mut said = false;
    while !bus.stopping() {
        let enabled = bus.config().get().polkit.enabled;
        let authority = zbus::blocking::Proxy::new(&conn, AUTHORITY, AUTHORITY_PATH, "org.freedesktop.PolicyKit1.Authority");
        match (enabled, registered, &authority) {
            (true, false, Ok(authority)) => match authority.call_method("RegisterAuthenticationAgent", &(&subject, locale.as_str(), AGENT_PATH)) {
                Ok(_) => {
                    crate::core::log::info!("serving as the polkit agent");
                    registered = true;
                }
                // another agent has the session: wait for it to go
                Err(e) => {
                    if !said {
                        crate::core::log::info!("another polkit agent is registered, waiting ({e})");
                        said = true;
                    }
                }
            },
            (false, true, Ok(authority)) => {
                let _ = authority.call_method("UnregisterAuthenticationAgent", &(&subject, AGENT_PATH));
                registered = false;
            }
            _ => {}
        }
        // polkit drops agents whose connection closes, so a registered
        // agent only has to stay alive
        for _ in 0..30 {
            if bus.stopping() {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    if registered && let Ok(authority) = zbus::blocking::Proxy::new(&conn, AUTHORITY, AUTHORITY_PATH, "org.freedesktop.PolicyKit1.Authority") {
        let _ = authority.call_method("UnregisterAuthenticationAgent", &(&subject, AGENT_PATH));
    }
    // the connection outlives the agent
    let _ = conn.object_server().remove::<Agent, _>(AGENT_PATH);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_lines() {
        assert_eq!(step("PAM_PROMPT_ECHO_OFF Password: "), Some(Step::Prompt("Password:".into(), false)));
        assert_eq!(step("PAM_PROMPT_ECHO_ON Username:"), Some(Step::Prompt("Username:".into(), true)));
        assert_eq!(step("PAM_ERROR_MSG Authentication failure"), Some(Step::Error("Authentication failure".into())));
        assert_eq!(step("PAM_TEXT_INFO Swipe your finger"), Some(Step::Info("Swipe your finger".into())));
        assert_eq!(step("SUCCESS"), Some(Step::Success));
        assert_eq!(step("FAILURE"), Some(Step::Failure));
        assert_eq!(step("garbage"), None);
    }

    #[test]
    fn secrets_are_wiped() {
        let mut secret = String::from("hunter2");
        wipe(&mut secret);
        assert!(secret.is_empty());
        assert!(user_name(unsafe { libc::getuid() }).is_some());
        let me = unsafe { libc::getuid() };
        let identities = vec![("unix-user".to_string(), HashMap::from([("uid".to_string(), OwnedValue::from(0u32))])), ("unix-user".to_string(), HashMap::from([("uid".to_string(), OwnedValue::from(me))]))];
        let names = users(&identities);
        assert_eq!(names.first(), user_name(me).as_ref());
    }

    #[test]
    fn long_messages_wrap() {
        let (a, b) = split_line("Authentication is required to run a program as another user", 30);
        assert_eq!(a, "Authentication is required to");
        assert_eq!(b, "run a program as another user");
        assert_eq!(split_line("short", 30), ("short".into(), String::new()));
    }

    #[test]
    fn the_dialog_draws_at_any_size() {
        let view = View { message: "Authentication is needed to run `/bin/true` as root".into(), action: "org.freedesktop.policykit.exec".into(), users: vec!["me".into(), "root".into()], typed: 4, ..View::default() };
        for (w, h) in [(0, 0), (1, 1), (4, 3), (58, 11), (120, 40)] {
            let area = Rect::new(0, 0, w, h);
            draw(&view, &Theme::default(), &mut Buffer::empty(area), area);
        }
    }
}
