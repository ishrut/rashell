//! Checking the password: the setuid `unix_chkpwd` helper of PAM's
//! `pam_unix`, and [`Secret`], the typed password, kept in a buffer that
//! never moves and is wiped when changed or dropped.
//!
//! Security-critical: never log or show the password, never unlock on an
//! error.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Finds the setuid password helper.
pub(crate) fn helper() -> Option<PathBuf> {
    ["/run/wrappers/bin/unix_chkpwd", "/usr/bin/unix_chkpwd", "/usr/sbin/unix_chkpwd", "/sbin/unix_chkpwd", "/bin/unix_chkpwd"]
        .iter()
        .map(PathBuf::from)
        .find(|p| std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o4000 != 0))
}

pub(super) fn username() -> Option<String> {
    unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr((*pw).pw_name).to_str().ok().map(str::to_string)
    }
}


/// Checks `password` with `unix_chkpwd`. The password is wiped afterwards.
/// It must have room for one more byte (see [`Secret::take`]), so adding the
/// NUL doesn't move it and leave a copy behind.
pub(super) fn authenticate(helper: &PathBuf, user: &str, mut password: Vec<u8>) -> bool {
    let child = Command::new(helper)
        .args([user, "nonull"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let ok = match child {
        Ok(mut child) => {
            if let Some(mut stdin) = child.stdin.take() {
                debug_assert!(password.len() < password.capacity());
                password.push(0);
                let _ = stdin.write_all(&password);
            }
            child.wait().is_ok_and(|s| s.success())
        }
        Err(_) => false,
    };
    password.iter_mut().for_each(|b| *b = 0);
    if !ok {
        // slow down guessing
        std::thread::sleep(Duration::from_secs(1));
    }
    ok
}

/// The most bytes a password may have. Buffers are allocated with this
/// capacity and never grow, so no copy is left behind by a reallocation.
pub(super) const SECRET_CAPACITY: usize = 512;

/// A secret string, wiped from memory when changed or dropped.
pub(super) struct Secret(Vec<u8>);

impl Default for Secret {
    fn default() -> Self {
        Self(Vec::with_capacity(SECRET_CAPACITY))
    }
}

impl Secret {
    /// Adds a character; ignored once full (a byte stays free for the
    /// terminating NUL `authenticate` adds).
    pub(super) fn push(&mut self, c: char) {
        let mut buf = [0; 4];
        let bytes = c.encode_utf8(&mut buf).as_bytes();
        if self.0.len() + bytes.len() < SECRET_CAPACITY {
            self.0.extend_from_slice(bytes);
        }
        buf.fill(0);
    }
    pub(super) fn pop(&mut self) {
        // remove one utf-8 character
        while let Some(b) = self.0.pop() {
            if b & 0xC0 != 0x80 {
                break;
            }
        }
    }
    pub(super) fn clear(&mut self) {
        self.0.iter_mut().for_each(|b| *b = 0);
        self.0.clear();
    }
    /// The secret, with room for a NUL; this one is left empty.
    pub(super) fn take(&mut self) -> Vec<u8> {
        std::mem::replace(&mut self.0, Vec::with_capacity(SECRET_CAPACITY))
    }
    pub(super) fn chars(&self) -> usize {
        String::from_utf8_lossy(&self.0).chars().count()
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_pops_whole_characters() {
        let mut s = Secret::default();
        s.push('a');
        s.push('é');
        assert_eq!(s.chars(), 2);
        s.pop();
        assert_eq!(s.0, b"a");
    }

    #[test]
    fn secret_never_reallocates() {
        let mut s = Secret::default();
        let start = s.0.as_ptr();
        for _ in 0..SECRET_CAPACITY * 2 {
            s.push('é');
        }
        // full, with a byte left for the NUL, in the same allocation
        assert!(s.0.len() < SECRET_CAPACITY);
        assert_eq!(s.0.as_ptr(), start);
        let mut taken = s.take();
        let before = taken.as_ptr();
        taken.push(0);
        assert_eq!(taken.as_ptr(), before);
        assert_eq!(s.0.capacity(), SECRET_CAPACITY);
    }
}
