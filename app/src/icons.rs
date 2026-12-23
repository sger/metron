//! Metron's own small icons (SF Symbols may only be used on Apple's systems)
//! and those of the apps in the list.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::*;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        fn own(path: &str) -> Option<&'static [u8]> {
            match path {
                $(concat!("metron/", $name) => {
                    Some(include_bytes!(concat!("../icons/", $name, ".svg")))
                })*
                _ => None,
            }
        }
    };
}

icons!(
    "tree",
    "apps",
    "flat",
    "unlocked",
    "locked",
    "record",
    "timeline",
    "earlier",
    "later",
    "insights",
    "events",
    "graph",
    "inspector",
    "search",
    "down",
    "up",
    "right",
    "pin",
    "warning",
    "alert",
    "spike",
    "no-power",
    "recording",
    "stop",
    "reveal",
    "matches",
    "more",
    "pin-outline",
    "unpin",
    "parent",
    "refresh",
    "file",
    "folder",
    "device",
    "started",
    "exited",
    "thermal",
    "front",
    "quit",
    "action",
    "paused",
    "gear",
    "bell",
    "plus",
    "minus",
    "check",
    "close",
    "asleep",
    "cpu",
    "power",
    "not-recording",
    "works",
    "partly",
    "fails",
    "absent",
    "waiting",
    "reset",
);

/// The own icons, then GPUI Kit's.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match own(path) {
            Some(bytes) => Ok(Some(Cow::Borrowed(bytes))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

pub fn icon(name: &str, side: f32, color: Hsla) -> Svg {
    svg()
        .path(format!("metron/{name}"))
        .size(px(side))
        .flex_none()
        .text_color(color)
}

/// Pictures of apps and programs, each read once.
pub struct AppIcons {
    /// How wide they are, in points.
    side: i16,
    bundles: HashMap<String, Option<Arc<Image>>>,
    program: Option<Option<Arc<Image>>>,
}

impl AppIcons {
    pub fn new(side: i16) -> Self {
        Self {
            side,
            bundles: HashMap::new(),
            program: None,
        }
    }

    /// What stands before a process's name. Helpers look like the app they
    /// are in, so the outermost bundle counts. Without one it looks like any
    /// other program.
    pub fn picture(&mut self, path: Option<&str>) -> Option<Arc<Image>> {
        let Some(bundle) = path.and_then(bundle) else {
            // One that every Mac has.
            let program = || read(Path::new("/bin/sh"), self.side);
            return self.program.get_or_insert_with(program).clone();
        };
        if !self.bundles.contains_key(bundle) {
            let picture = read(Path::new(bundle), self.side);
            self.bundles.insert(bundle.to_owned(), picture);
        }
        self.bundles[bundle].clone()
    }
}

fn read(path: &Path, side: i16) -> Option<Arc<Image>> {
    let png = crate::sys::app_icon(path, side)?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
}

fn bundle(path: &str) -> Option<&str> {
    match path.find(".app/") {
        Some(end) => Some(&path[..end + 4]),
        None => path.ends_with(".app").then_some(path),
    }
}

#[cfg(test)]
mod tests {
    use super::bundle;

    #[test]
    fn a_helper_belongs_to_the_outermost_app() {
        let helper = "/Applications/Orbit.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper";
        assert_eq!(bundle(helper), Some("/Applications/Orbit.app"));
        assert_eq!(
            bundle("/Applications/Orbit.app"),
            Some("/Applications/Orbit.app")
        );
        assert_eq!(bundle("/bin/sh"), None);
    }
}
