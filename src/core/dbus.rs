//! One connection to each D-Bus bus for the whole process. Services,
//! widgets' actions, the notification daemon and the polkit agent share
//! them instead of opening their own: each connection is a socket, a
//! thread and buffers. A connection is opened on first use; clones share it.

use std::sync::Mutex;

use zbus::blocking::Connection;

static SYSTEM: Mutex<Option<Connection>> = Mutex::new(None);
static SESSION: Mutex<Option<Connection>> = Mutex::new(None);

fn shared(slot: &Mutex<Option<Connection>>, open: fn() -> zbus::Result<Connection>) -> zbus::Result<Connection> {
    let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(conn) = &*slot {
        return Ok(conn.clone());
    }
    let conn = open()?;
    *slot = Some(conn.clone());
    Ok(conn)
}

/// The system bus (NetworkManager, BlueZ, UPower, logind, polkit).
pub fn system() -> zbus::Result<Connection> {
    shared(&SYSTEM, Connection::system)
}

/// The session bus (notifications, MPRIS, portals).
pub fn session() -> zbus::Result<Connection> {
    shared(&SESSION, Connection::session)
}
