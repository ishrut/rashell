//! Wakes services when something changes instead of waiting for their next
//! poll: D-Bus signals of a service (UPower, NetworkManager, power
//! profiles), and kernel uevents of a subsystem (backlights).
//!
//! The services keep their read loops; a watcher only kicks them, so a
//! burst of signals costs one read. Their polls stay as a slow fallback.

use std::time::Duration;

use zbus::blocking::{Connection, MessageIterator};
use zbus::{MatchRule, message::Type};

use super::Kick;

/// Kicks `kick` on any signal of `sender` on the system bus. Reconnects
/// when the bus goes away.
pub fn system_signals(name: &'static str, sender: &'static str, kick: Kick) {
    super::spawn(name, move || {
        loop {
            if let Err(e) = follow(sender, &kick) {
                crate::core::log::debug!("signals of {sender}: {e}");
            }
            std::thread::sleep(Duration::from_secs(30));
        }
    });
}

fn follow(sender: &str, kick: &Kick) -> zbus::Result<()> {
    let conn = Connection::system()?;
    let rule = MatchRule::builder().msg_type(Type::Signal).sender(sender)?.build();
    for message in MessageIterator::for_match_rule(rule, &conn, Some(64))? {
        if message.is_ok() {
            kick.kick();
        }
    }
    Ok(())
}

/// The subsystem of a kernel uevent: `change@/devices/…\0ACTION=change\0SUBSYSTEM=backlight\0…`.
fn subsystem(message: &[u8]) -> Option<&str> {
    message.split(|b| *b == 0).filter_map(|field| std::str::from_utf8(field).ok()).find_map(|field| field.strip_prefix("SUBSYSTEM="))
}

/// Kicks `kick` on kernel uevents of `wanted` (e.g. `backlight`).
pub fn uevents(name: &'static str, wanted: &'static str, kick: Kick) {
    super::spawn(name, move || {
        // SAFETY: plain socket calls on a socket this thread owns
        unsafe {
            let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, libc::NETLINK_KOBJECT_UEVENT);
            if fd < 0 {
                crate::core::log::debug!("no uevents: {}", std::io::Error::last_os_error());
                return;
            }
            let mut addr: libc::sockaddr_nl = std::mem::zeroed();
            addr.nl_family = libc::AF_NETLINK as u16;
            // group 1: the kernel's own events
            addr.nl_groups = 1;
            if libc::bind(fd, (&raw const addr).cast(), std::mem::size_of::<libc::sockaddr_nl>() as u32) < 0 {
                crate::core::log::debug!("no uevents: {}", std::io::Error::last_os_error());
                libc::close(fd);
                return;
            }
            let mut buf = vec![0u8; 8192];
            loop {
                let n = libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0);
                if n < 0 {
                    if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    break;
                }
                if subsystem(&buf[..n as usize]) == Some(wanted) {
                    kick.kick();
                }
            }
            libc::close(fd);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uevent_subsystems() {
        let event = b"change@/devices/pci0000:00/0000:00:02.0/drm/card0/card0-eDP-1/intel_backlight\0ACTION=change\0DEVPATH=/x\0SUBSYSTEM=backlight\0SOURCE=sysfs\0";
        assert_eq!(subsystem(event), Some("backlight"));
        assert_eq!(subsystem(b"add@/x\0ACTION=add\0"), None);
    }
}
