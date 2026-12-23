//! Bytes per network interface, from the routing table's interface list. Its
//! counters are 64 bits wide, unlike `getifaddrs`'s.

use std::mem;
use std::ptr;

use crate::raw::RawInterface;

/// The buffer for the list. Asking how long the list is takes macOS as long
/// as making it, so that happens only when the list no longer fits.
#[derive(Default)]
pub(super) struct Interfaces {
    buf: Vec<u8>,
}

impl Interfaces {
    pub(super) fn read(&mut self) -> Option<Vec<RawInterface>> {
        let length = match list(&mut self.buf) {
            Some(length) => length,
            None => {
                // Room for a few interfaces that appear later.
                self.buf = vec![0; needed()? + 4096];
                list(&mut self.buf)?
            }
        };
        Some(parse(&self.buf[..length]))
    }
}

const LIST: [libc::c_int; 6] = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];

/// How many bytes the list takes.
fn needed() -> Option<usize> {
    let mut mib = LIST;
    let mut size = 0;
    // SAFETY: a null buffer asks only for the size.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            6,
            ptr::null_mut(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    (rc == 0).then_some(size)
}

/// Fills `buf` with the list and returns its length. `None` when it doesn't
/// fit.
fn list(buf: &mut [u8]) -> Option<usize> {
    if buf.is_empty() {
        return None;
    }
    let mut mib = LIST;
    let mut size = buf.len();
    // SAFETY: `buf` has `size` writable bytes.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            6,
            buf.as_mut_ptr().cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    (rc == 0).then_some(size)
}

fn parse(mut rest: &[u8]) -> Vec<RawInterface> {
    let mut found = Vec::new();
    // Every message starts with its length (2 bytes), version and type.
    while let [a, b, _, kind, ..] = *rest {
        let length = usize::from(u16::from_ne_bytes([a, b]));
        if length < 4 || length > rest.len() {
            break;
        }
        if i32::from(kind) == libc::RTM_IFINFO2 && length >= mem::size_of::<libc::if_msghdr2>() {
            // SAFETY: the message is at least this long, and the struct is
            // plain data; the read allows for any alignment.
            let message: libc::if_msghdr2 = unsafe { ptr::read_unaligned(rest.as_ptr().cast()) };
            if let Some(name) = name(&rest[mem::size_of::<libc::if_msghdr2>()..length]) {
                found.push(RawInterface {
                    name,
                    received: message.ifm_data.ifi_ibytes,
                    sent: message.ifm_data.ifi_obytes,
                });
            }
        }
        rest = &rest[length..];
    }
    found
}

/// From the link address (`sockaddr_dl`) after the counters: 8 bytes, of
/// which the sixth is the name's length, then the name.
fn name(address: &[u8]) -> Option<String> {
    let length = usize::from(*address.get(5)?);
    let name = address.get(8..8 + length)?;
    Some(String::from_utf8_lossy(name).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_that_no_longer_fits_is_read_again() {
        let names = |i: &mut Interfaces| -> Vec<String> {
            let list = i.read().expect("macOS lists the interfaces");
            list.into_iter().map(|i| i.name).collect()
        };
        let mut interfaces = Interfaces::default();
        let all = names(&mut interfaces);
        assert!(all.contains(&"lo0".to_owned()));

        for room in [1, 100, 1000] {
            interfaces.buf = vec![0; room];
            assert_eq!(names(&mut interfaces), all);
            assert!(interfaces.buf.len() > 1000);
        }
        let room = interfaces.buf.len();
        assert_eq!(names(&mut interfaces), all);
        assert_eq!(interfaces.buf.len(), room, "it fits now");
    }
}
