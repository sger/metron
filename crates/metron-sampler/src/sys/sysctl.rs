//! `sysctlbyname` wrappers and `hw.perflevelN.*`.

use std::ffi::CString;
use std::ptr;

use super::errno;
use crate::raw::RawPerfLevel;
use crate::{Error, Result};

fn err(name: &str) -> Error {
    Error::Sysctl {
        name: name.to_owned(),
        errno: errno(),
    }
}

fn c_name(name: &str) -> Result<CString> {
    CString::new(name).map_err(|_| Error::Sysctl {
        name: name.to_owned(),
        errno: libc::EINVAL,
    })
}

/// Read an integer sysctl. Accepts 4- and 8-byte values.
pub(super) fn int(name: &str) -> Result<u64> {
    let c = c_name(name)?;
    let mut buf = [0u8; 8];
    let mut len = buf.len();
    // SAFETY: `buf` is 8 writable bytes and `len` holds its size; sysctl writes
    // at most `len` bytes and updates `len` with the count written.
    let rc = unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return Err(err(name));
    }
    match len {
        4 => Ok(u64::from(u32::from_ne_bytes([
            buf[0], buf[1], buf[2], buf[3],
        ]))),
        8 => Ok(u64::from_ne_bytes(buf)),
        _ => Err(Error::Sysctl {
            name: name.to_owned(),
            errno: libc::EINVAL,
        }),
    }
}

/// Read a string sysctl.
pub(super) fn string(name: &str) -> Result<String> {
    let c = c_name(name)?;
    let mut len = 0usize;
    // SAFETY: a null buffer asks sysctl only for the required length.
    let rc =
        unsafe { libc::sysctlbyname(c.as_ptr(), ptr::null_mut(), &mut len, ptr::null_mut(), 0) };
    if rc != 0 {
        return Err(err(name));
    }
    let mut buf = vec![0u8; len];
    // SAFETY: `buf` has `len` writable bytes.
    let rc = unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return Err(err(name));
    }
    buf.truncate(len);
    if let Some(nul) = buf.iter().position(|&b| b == 0) {
        buf.truncate(nul);
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// `kern.boottime` as Unix ms.
pub(super) fn boot_time_ms() -> Option<u64> {
    let c = c_name("kern.boottime").ok()?;
    // SAFETY: timeval is plain-old-data; zeroed is valid.
    let mut tv: libc::timeval = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::timeval>();
    // SAFETY: `tv` is `len` writable bytes.
    let rc = unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            (&mut tv as *mut libc::timeval).cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len != std::mem::size_of::<libc::timeval>() || tv.tv_sec <= 0 {
        return None;
    }
    Some(tv.tv_sec as u64 * 1000 + tv.tv_usec as u64 / 1000)
}

/// 1, 5 and 15 minute load averages.
pub(super) fn load_avg() -> Option<[f64; 3]> {
    let mut avg = [0f64; 3];
    // SAFETY: `avg` has room for the 3 values requested.
    let n = unsafe { libc::getloadavg(avg.as_mut_ptr(), 3) };
    (n == 3).then_some(avg)
}

/// `hw.nperflevels` and `hw.perflevelN.{name,physicalcpu,logicalcpu,l2cachesize,cpusperl2}`.
pub(super) fn read_perf_levels() -> Result<Vec<RawPerfLevel>> {
    let n = int("hw.nperflevels")?;
    (0..n)
        .map(|i| {
            let key = |k: &str| format!("hw.perflevel{i}.{k}");
            Ok(RawPerfLevel {
                name: string(&key("name"))?,
                physical_cpu: int(&key("physicalcpu"))? as u32,
                logical_cpu: int(&key("logicalcpu"))? as u32,
                l2_cache_bytes: int(&key("l2cachesize")).unwrap_or(0),
                cpus_per_l2: int(&key("cpusperl2")).unwrap_or(0) as u32,
            })
        })
        .collect()
}
