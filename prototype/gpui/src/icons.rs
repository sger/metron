//! The prototype's own small icons (SF Symbols may only be used on Apple's
//! systems) and, on the Mac, the icons of the apps in the list.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
    "page",
    "edge",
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

/// What stands before a process's name.
pub enum Look {
    App(Arc<Image>),
    /// An app without a picture.
    Page,
    Program,
}

/// Icons of app bundles, each read once.
#[derive(Default)]
pub struct AppIcons(HashMap<String, Option<Arc<Image>>>);

impl AppIcons {
    /// Helpers look like the app they are in, so the outermost bundle counts.
    pub fn look(&mut self, path: Option<&str>) -> Look {
        let Some(end) = path.and_then(|p| p.find(".app/")) else {
            return Look::Program;
        };
        let bundle = &path.unwrap_or_default()[..end + 4];
        if !self.0.contains_key(bundle) {
            self.0.insert(bundle.into(), picture(Path::new(bundle)));
        }
        match &self.0[bundle] {
            Some(image) => Look::App(image.clone()),
            None => Look::Page,
        }
    }
}

fn picture(bundle: &Path) -> Option<Arc<Image>> {
    let inside = bundle.join("Contents/Resources");
    let named = std::fs::read(bundle.join("Contents/Info.plist"))
        .ok()
        .and_then(|plist| icon_name(&String::from_utf8_lossy(&plist)));
    let app = bundle.file_stem()?.to_string_lossy();
    let mut files: Vec<String> = named.into_iter().collect();
    files.extend(["AppIcon", &app, "app", "Icon", "icon"].map(String::from));
    let mut files: Vec<PathBuf> = files
        .iter()
        .map(|name| inside.join(format!("{}.icns", name.trim_end_matches(".icns"))))
        .collect();
    let all = std::fs::read_dir(&inside).into_iter().flatten().flatten();
    let all = all.map(|file| file.path());
    let mut icons = all.filter(|f| f.extension().is_some_and(|e| e == "icns"));
    if let (Some(only), None) = (icons.next(), icons.next()) {
        files.push(only);
    }
    if bundle.exists() {
        files.push(GENERIC.into());
    }
    files.iter().find_map(|file| {
        let bytes = std::fs::read(file).ok()?;
        let png = png(&bytes)?.to_vec();
        Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
    })
}

/// macOS's own, for apps without an icon.
const GENERIC: &str =
    "/System/Library/CoreServices/CoreTypes.bundle/Contents/Resources/GenericApplicationIcon.icns";

/// From a property list written as XML; a binary one falls back to the usual
/// names.
fn icon_name(plist: &str) -> Option<String> {
    let rest = plist.split("<key>CFBundleIconFile</key>").nth(1)?;
    let name = rest.split_once("<string>")?.1.split_once("</string>")?.0;
    Some(name.trim().into())
}

/// The picture in an `.icns` file that suits 16 points on a Retina screen.
fn png(icns: &[u8]) -> Option<&[u8]> {
    let mut found: HashMap<&[u8], &[u8]> = HashMap::new();
    let mut rest = icns.get(8..)?;
    while let Some(size) = rest.get(4..8) {
        let size = u32::from_be_bytes(size.try_into().ok()?) as usize;
        let Some(data) = rest.get(8..size) else { break };
        if data.starts_with(b"\x89PNG") {
            found.insert(&rest[..4], data);
        }
        rest = &rest[size..];
    }
    // 32, 64, 128, 256 and 512 pixels.
    [b"ic11", b"ic12", b"ic07", b"ic13", b"ic08", b"ic09"]
        .iter()
        .find_map(|kind| found.get(kind.as_slice()).copied())
}

#[cfg(test)]
mod tests {
    use super::{AppIcons, Look, icon_name, png};

    #[test]
    fn the_small_picture_is_found() {
        let part = |kind: &[u8], data: &[u8]| {
            let size = (data.len() as u32 + 8).to_be_bytes();
            [kind, &size, data].concat()
        };
        let small = b"\x89PNG small".as_slice();
        let file = [
            part(b"icns", b""),
            part(b"ic09", b"\x89PNG large"),
            part(b"ic11", small),
        ]
        .concat();
        assert_eq!(png(&file), Some(small));
        assert_eq!(png(&file[..20]), None);
        let plist = "<key>CFBundleIconFile</key>\n<string>Code.icns</string>";
        assert_eq!(icon_name(plist).as_deref(), Some("Code.icns"));
        assert!(matches!(
            AppIcons::default().look(Some("/bin/sh")),
            Look::Program
        ));
    }
}
