//! Reads code signatures with macOS's Security framework.

use std::ptr::{NonNull, null, null_mut};

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL};
use objc2_security::{
    SecCSFlags, SecCertificate, SecCode, SecCodeSignatureFlags, SecCopyErrorMessageString,
    SecRequirement, SecStaticCode, errSecSuccess, kSecCSCheckAllArchitectures,
    kSecCSCheckNestedCode, kSecCSDoNotValidateExecutable, kSecCSDoNotValidateResources,
    kSecCSRequirementInformation, kSecCSSigningInformation, kSecCSStrictValidate,
    kSecCodeInfoCertificates, kSecCodeInfoEntitlementsDict, kSecCodeInfoFlags,
    kSecCodeInfoIdentifier, kSecCodeInfoTeamIdentifier,
};

use crate::signature::{Signature, Signer};

/// Text of one kind as the other: `CFString` and `NSString` are the same
/// objects ("toll-free bridged"), as are the URLs. Only for such pairs; the
/// reference must not outlive the one it is made from.
macro_rules! bridged {
    ($object:expr) => {
        &*(std::ptr::from_ref($object).cast())
    };
}

/// A program or app on disk.
struct Code(Retained<AnyObject>);

impl Code {
    fn new(path: &str) -> Option<Self> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let mut code: *const SecStaticCode = null();
        // SAFETY: `code` is a place for one pointer. It is only used if the
        // call succeeds, and is then ours to release, like any object of
        // Core Foundation.
        unsafe {
            let url = bridged!(&*url);
            let place = NonNull::from(&mut code);
            let status = SecStaticCode::create_with_path(url, SecCSFlags(0), place);
            if status != errSecSuccess {
                return None;
            }
            Retained::from_raw(code.cast_mut().cast()).map(Self)
        }
    }

    fn get(&self) -> &SecStaticCode {
        // SAFETY: `new` put nothing else there.
        unsafe { &*Retained::as_ptr(&self.0).cast() }
    }

    /// What the signature says about itself.
    fn info(&self) -> Option<Retained<NSDictionary<NSString, AnyObject>>> {
        let wanted = SecCSFlags(kSecCSSigningInformation | kSecCSRequirementInformation);
        let mut info = null();
        // SAFETY: as in `new`. Every key of this dictionary is text.
        unsafe {
            let place = NonNull::from(&mut info);
            let status = SecCode::copy_signing_information(self.get(), wanted, place);
            if status != errSecSuccess {
                return None;
            }
            Retained::from_raw(info.cast_mut().cast())
        }
    }

    /// Whether the certificates are what they say, up to Apple's own.
    fn meets(&self, requirement: &str) -> bool {
        let text = NSString::from_str(requirement);
        let mut requirement: *mut SecRequirement = null_mut();
        // Its files aren't read: that takes seconds for a big app.
        let quick = SecCSFlags(kSecCSDoNotValidateExecutable | kSecCSDoNotValidateResources);
        // SAFETY: as in `new`.
        unsafe {
            let text = bridged!(&*text);
            let place = NonNull::from(&mut requirement);
            let status = SecRequirement::create_with_string(text, SecCSFlags(0), place);
            if status != errSecSuccess {
                return false;
            }
            let owned: Option<Retained<AnyObject>> = Retained::from_raw(requirement.cast());
            let flags = quick | SecCSFlags::NoNetworkAccess;
            let status = self.get().check_validity(flags, requirement.as_ref());
            drop(owned);
            status == errSecSuccess
        }
    }

    fn signer(&self, info: &NSDictionary<NSString, AnyObject>) -> Signer {
        // SAFETY: constants of the framework, which are text.
        let (certificates, team) = unsafe {
            (
                bridged!(kSecCodeInfoCertificates),
                bridged!(kSecCodeInfoTeamIdentifier),
            )
        };
        let certificates = info.objectForKey(certificates);
        let certificates = certificates.and_then(|c| c.downcast::<NSArray>().ok());
        let Some(first) = certificates.and_then(|c| c.firstObject()) else {
            return Signer::Unknown;
        };
        // SAFETY: this list holds certificates and nothing else.
        let name = unsafe {
            let first: &SecCertificate = &*Retained::as_ptr(&first).cast();
            first.subject_summary()
        };
        let name = name.map_or("Unknown certificate".into(), |n| n.to_string());
        if self.meets("anchor apple") {
            return Signer::Apple;
        }
        // The marks Apple puts into the two kinds of certificate.
        let has = |mark: &str| {
            let rule = format!("anchor apple generic and certificate leaf[field.{mark}]");
            self.meets(&rule)
        };
        if has("1.2.840.113635.100.6.1.9") {
            return Signer::AppStore(text(info, team));
        }
        if has("1.2.840.113635.100.6.1.13") {
            let short = name.strip_prefix("Developer ID Application: ");
            return Signer::Developer(short.unwrap_or(&name).to_owned());
        }
        if self.meets("anchor apple generic") {
            Signer::Other(name)
        } else {
            Signer::Unverified(name)
        }
    }
}

fn text(info: &NSDictionary<NSString, AnyObject>, key: &NSString) -> Option<String> {
    let value = info.objectForKey(key)?.downcast::<NSString>().ok()?;
    Some(value.to_string())
}

/// Who signed the program or app at `path`. `None` when it can't be read.
pub fn signature(path: &str) -> Option<Signature> {
    autoreleasepool(|_| {
        let code = Code::new(path)?;
        let info = code.info()?;
        // SAFETY: constants of the framework, which are text.
        let (identifier, flags, entitlements) = unsafe {
            (
                bridged!(kSecCodeInfoIdentifier),
                bridged!(kSecCodeInfoFlags),
                bridged!(kSecCodeInfoEntitlementsDict),
            )
        };
        let Some(identifier) = text(&info, identifier) else {
            return Some(Signature::new(Signer::Unsigned));
        };
        let flags = info.objectForKey(flags);
        let flags = flags.and_then(|f| f.downcast::<NSNumber>().ok());
        let flags = flags.map_or(0, |f| f.unsignedIntValue());
        let is_sandboxed = || {
            let all = info.objectForKey(entitlements)?;
            let all = all.downcast::<NSDictionary>().ok()?;
            let key = NSString::from_str("com.apple.security.app-sandbox");
            let value = all.objectForKey(&key)?.downcast::<NSNumber>().ok()?;
            Some(value.boolValue())
        };
        let signer = code.signer(&info);
        let is_hardened = flags & SecCodeSignatureFlags::Runtime.0 != 0;
        Some(Signature {
            is_hardened: (signer != Signer::Apple).then_some(is_hardened),
            signer,
            identifier: Some(identifier),
            is_sandboxed: is_sandboxed().unwrap_or(false),
        })
    })
}

/// Compares every file of the program with its signature, as strictly as
/// macOS does before it opens a download. `None` when all match, else why
/// not. Takes a second for most apps and minutes for the biggest.
pub fn signature_problem(path: &str) -> Option<String> {
    autoreleasepool(|_| {
        let Some(code) = Code::new(path) else {
            return Some("It can't be read.".to_owned());
        };
        let all = kSecCSCheckAllArchitectures | kSecCSCheckNestedCode | kSecCSStrictValidate;
        let flags = SecCSFlags(all) | SecCSFlags::NoNetworkAccess;
        // SAFETY: the code is valid, and no requirement is given.
        let status = unsafe { code.get().check_validity(flags, None) };
        if status == errSecSuccess {
            return None;
        }
        // SAFETY: the second parameter is reserved and must be null.
        let text = unsafe { SecCopyErrorMessageString(status, null_mut()) };
        Some(text.map_or(format!("Error {status}"), |t| t.to_string()))
    })
}
