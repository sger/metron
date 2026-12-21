//! Bytes per network interface, from the routing table's interface list. Its
//! counters are 64 bits wide, unlike `getifaddrs`'s.

use std::mem;
use std::ptr;

use crate::raw::RawInterface;

pub(super) fn read() -> Option<Vec<RawInterface>> {
    let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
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
    if rc != 0 {
        return None;
    }
    // Room for an interface that appears in between.
    size += 4096;
    let mut buf = vec![0u8; size];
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
    if rc != 0 {
        return None;
    }
    buf.truncate(size);

    let mut found = Vec::new();
    let mut rest = buf.as_slice();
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
    Some(found)
}

/// From the link address (`sockaddr_dl`) after the counters: 8 bytes, of
/// which the sixth is the name's length, then the name.
fn name(address: &[u8]) -> Option<String> {
    let length = usize::from(*address.get(5)?);
    let name = address.get(8..8 + length)?;
    Some(String::from_utf8_lossy(name).into_owned())
}
