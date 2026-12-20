//! uid -> user name, cached.

use std::collections::HashMap;
use std::ffi::CStr;
use std::{mem, ptr};

#[derive(Default)]
pub(super) struct UserCache {
    names: HashMap<u32, Option<String>>,
}

impl UserCache {
    pub(super) fn name(&mut self, uid: u32) -> Option<String> {
        self.names.entry(uid).or_insert_with(|| lookup(uid)).clone()
    }
}

fn lookup(uid: u32) -> Option<String> {
    let mut buf = vec![0 as libc::c_char; 4096];
    // SAFETY: zeroed `passwd` is a valid value for an out-parameter.
    let mut pwd: libc::passwd = unsafe { mem::zeroed() };
    let mut result: *mut libc::passwd = ptr::null_mut();
    // SAFETY: all pointers are valid; `buf` outlives every use of `pwd`.
    let rc = unsafe { libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut result) };
    if rc != 0 || result.is_null() || pwd.pw_name.is_null() {
        return None;
    }
    // SAFETY: on success `pw_name` points to a NUL-terminated string in `buf`.
    let name = unsafe { CStr::from_ptr(pwd.pw_name) };
    Some(name.to_string_lossy().into_owned())
}
