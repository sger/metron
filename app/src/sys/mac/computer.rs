//! Which Mac this is.

use objc2_foundation::NSProcessInfo;

use crate::reads::Computer;

pub fn computer() -> Computer {
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    let mut system = format!("macOS {}.{}", version.majorVersion, version.minorVersion);
    if version.patchVersion > 0 {
        system += &format!(".{}", version.patchVersion);
    }
    Computer {
        model: model().unwrap_or_else(|| "?".into()),
        system,
    }
}

/// Such as "Mac17,9". It says nothing about whose Mac it is.
fn model() -> Option<String> {
    let mut text = [0u8; 64];
    let mut size = text.len();
    // SAFETY: the name ends with a zero, `size` is how much room `text` has,
    // and nothing is written to the system.
    let result = unsafe {
        libc::sysctlbyname(
            c"hw.model".as_ptr(),
            text.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    let text = text.split(|b| *b == 0).next()?;
    (result == 0 && !text.is_empty()).then(|| String::from_utf8_lossy(text).into_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_mac_has_a_model_and_a_version() {
        let computer = super::computer();
        assert!(computer.model.contains(','), "{computer:?}");
        assert!(computer.system.starts_with("macOS "), "{computer:?}");
        assert!(!computer.system.starts_with("macOS 0"), "{computer:?}");
    }
}
