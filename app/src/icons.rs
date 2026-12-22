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
#[derive(Default)]
pub struct AppIcons {
    bundles: HashMap<String, Option<Arc<Image>>>,
    program: Option<Option<Arc<Image>>>,
}

impl AppIcons {
    /// What stands before a process's name. Helpers look like the app they
    /// are in, so the outermost bundle counts. Without one it looks like any
    /// other program.
    pub fn picture(&mut self, path: Option<&str>) -> Option<Arc<Image>> {
        let Some(bundle) = path.and_then(bundle) else {
            // One that every Mac has.
            let program = || read(Path::new("/bin/sh"));
            return self.program.get_or_insert_with(program).clone();
        };
        if !self.bundles.contains_key(bundle) {
            let picture = read(Path::new(bundle));
            self.bundles.insert(bundle.to_owned(), picture);
        }
        self.bundles[bundle].clone()
    }
}

fn read(path: &Path) -> Option<Arc<Image>> {
    let png = crate::sys::app_icon(path)?;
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
