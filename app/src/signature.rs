//! Who signed a program, as its file on disk says, in words. `sys` reads it.
//! Nothing here uses the network, so it says nothing about notarization, nor
//! whether Apple has withdrawn a certificate.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::SystemTime;

use crate::sys;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signer {
    /// Part of macOS.
    Apple,
    /// With the developer's team.
    AppStore(Option<String>),
    /// "Example Inc. (ABCDE12345)".
    Developer(String),
    /// Another certificate from Apple, such as one for development.
    Other(String),
    /// A certificate Apple didn't issue. Its name can be anything.
    Unverified(String),
    /// Signed without a certificate, as builds on a Mac are.
    Unknown,
    Unsigned,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub signer: Signer,
    pub identifier: Option<String>,
    /// `None` where it says nothing: macOS protects its own programs another
    /// way.
    pub is_hardened: Option<bool>,
    pub is_sandboxed: bool,
}

impl Signature {
    pub fn new(signer: Signer) -> Self {
        Self {
            signer,
            identifier: None,
            is_hardened: None,
            is_sandboxed: false,
        }
    }

    pub fn signed_by(&self) -> String {
        match &self.signer {
            Signer::Apple => "Apple, part of macOS".into(),
            Signer::AppStore(Some(team)) => format!("App Store (team {team})"),
            Signer::AppStore(None) => "App Store".into(),
            Signer::Developer(name) => format!("Developer ID: {name}"),
            Signer::Other(name) => name.clone(),
            Signer::Unverified(name) => format!("Not verified: “{name}”"),
            Signer::Unknown => "Developer unknown".into(),
            Signer::Unsigned => "Not signed".into(),
        }
    }

    /// Apple can, for the certificates it issues to others.
    pub fn can_be_withdrawn(&self) -> bool {
        matches!(
            self.signer,
            Signer::AppStore(_) | Signer::Developer(_) | Signer::Other(_)
        )
    }

    pub fn help(&self) -> &'static str {
        match self.signer {
            Signer::Apple => "It came with macOS.",
            Signer::AppStore(_) => "Apple signed it for the App Store.",
            Signer::Developer(_) => "Apple gave this developer the certificate it is signed with.",
            Signer::Other(_) => {
                "Apple issued this certificate, but not for the App Store or for a Developer ID."
            }
            Signer::Unverified(_) => {
                "Apple didn't issue this certificate, so anyone could have made one with this \
                 name."
            }
            Signer::Unknown => {
                "It is signed, but without a certificate that says by whom. That is normal for \
                 what was built on this Mac, and for Metron."
            }
            Signer::Unsigned => "Nothing says who made it.",
        }
    }
}

/// When a file changed, and what it said then.
type Known = HashMap<String, (Option<SystemTime>, Option<Signature>)>;
const MOST: usize = 500;

/// Reads the signature of a program or app, or takes the one it read before
/// if the file is still the same. `None` when there is no such file. Takes
/// some milliseconds, so not on the main thread.
pub fn signature(path: &str) -> Option<Signature> {
    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
    let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let changed = changed(Path::new(path));
    if let Some((then, signature)) = known().get(path)
        && *then == changed
    {
        return signature.clone();
    }
    let signature = sys::signature(path);
    let mut known = known();
    if known.len() >= MOST {
        known.clear();
    }
    known.insert(path.to_owned(), (changed, signature.clone()));
    signature
}

fn changed(path: &Path) -> Option<SystemTime> {
    // An app's folder keeps its date when only its program is replaced.
    let seal = path.join("Contents/_CodeSignature/CodeResources");
    let of = |path: &Path| path.metadata().and_then(|m| m.modified()).ok();
    of(&seal).or_else(|| of(path))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{Signature, Signer, signature};
    use crate::sys;
    use crate::testing::Folder;
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    fn codesign(options: &[&str], path: &Path) {
        let mut command = Command::new("/usr/bin/codesign");
        command.args(["--force", "--sign", "-"]).args(options);
        let output = command.arg(path).output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    /// An app with one file in it, signed the way a build on a Mac is. It is
    /// never started.
    fn made_up_app(folder: &Folder, options: &[&str]) -> String {
        let app = folder.path().join("Quill.app");
        let contents = app.join("Contents");
        for name in ["MacOS", "Resources"] {
            fs::create_dir_all(contents.join(name)).unwrap();
        }
        fs::copy("/usr/bin/true", contents.join("MacOS/Quill")).unwrap();
        let info = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict>\
                    <key>CFBundleExecutable</key><string>Quill</string>\
                    <key>CFBundleIdentifier</key><string>com.example.quill</string>\
                    <key>CFBundlePackageType</key><string>APPL</string></dict></plist>";
        fs::write(contents.join("Info.plist"), info).unwrap();
        fs::write(contents.join("Resources/words.txt"), "text").unwrap();
        codesign(options, &app);
        app.to_str().unwrap().to_owned()
    }

    #[test]
    fn who_signed_it() {
        let folder = Folder::new("signed");
        let ls = Signature {
            identifier: Some("com.apple.ls".into()),
            ..Signature::new(Signer::Apple)
        };
        assert_eq!(sys::signature("/bin/ls"), Some(ls));
        assert_eq!(sys::signature("/nowhere/at/all"), None);
        let script = folder.path().join("script.sh");
        fs::write(&script, "#!/bin/sh\n").unwrap();
        let unsigned = sys::signature(script.to_str().unwrap());
        assert_eq!(unsigned, Some(Signature::new(Signer::Unsigned)));

        let app = made_up_app(&folder, &["--options", "runtime"]);
        let expected = Signature {
            identifier: Some("com.example.quill".into()),
            is_hardened: Some(true),
            ..Signature::new(Signer::Unknown)
        };
        // The app and the program in it are the same thing.
        assert_eq!(sys::signature(&app), Some(expected.clone()));
        let program = format!("{app}/Contents/MacOS/Quill");
        assert_eq!(sys::signature(&program), Some(expected));
    }

    #[test]
    fn checking_all_files_finds_a_change() {
        let folder = Folder::new("checked");
        let app = made_up_app(&folder, &[]);
        assert_eq!(sys::signature_problem(&app), None);
        let words = Path::new(&app).join("Contents/Resources/words.txt");
        fs::write(words, "other text").unwrap();
        // Only reading all of it shows that.
        let signer = sys::signature(&app).map(|s| s.signer);
        assert_eq!(signer, Some(Signer::Unknown));
        assert!(sys::signature_problem(&app).is_some_and(|p| !p.is_empty()));
        assert!(sys::signature_problem("/nowhere/at/all").is_some());
        assert_eq!(sys::signature_problem("/bin/ls"), None);
    }

    #[test]
    fn a_replaced_file_is_read_again() {
        let folder = Folder::new("replaced");
        let file = folder.path().join("tool");
        let path = file.to_str().unwrap();
        let signer = || signature(path).map(|s| s.signer);
        fs::copy("/usr/bin/true", &file).unwrap();
        assert_eq!(signer(), Some(Signer::Apple));
        codesign(&[], &file);
        assert_eq!(signer(), Some(Signer::Unknown));
        fs::remove_file(&file).unwrap();
        assert_eq!(signer(), None);
    }

    #[test]
    fn a_name_that_anyone_could_use_is_not_taken_for_true() {
        let fake = Signature::new(Signer::Unverified("Apple Inc.".into()));
        assert_eq!(fake.signed_by(), "Not verified: “Apple Inc.”");
        assert!(!fake.can_be_withdrawn());
        let store = Signature::new(Signer::AppStore(Some("AB12CD34EF".into())));
        assert_eq!(store.signed_by(), "App Store (team AB12CD34EF)");
        assert!(store.can_be_withdrawn());
    }
}
