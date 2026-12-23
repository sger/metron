//! Where the window opens.

use gpui_kit::*;

use crate::settings::Frame;

/// Of the main window: wide enough for the graph and every tile.
pub const USUAL: Size<Pixels> = size(px(1280.), px(800.));

/// For a window that draws its title bar itself.
pub fn options(title: &'static str) -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(19.), px(19.))),
        }),
        app_owns_titlebar_drag: true,
        ..Default::default()
    }
}

/// Where it was, or in the middle if that screen is gone.
pub fn place(
    last: Option<&Frame>,
    usual: Size<Pixels>,
    cx: &App,
) -> (Option<DisplayId>, Bounds<Pixels>) {
    let size = last.map_or(usual, |f| size(px(f.width), px(f.height)));
    let place = last.and_then(|frame| {
        let screen = cx.displays().into_iter().find(|d| {
            let name = d.uuid().ok().map(|id| id.to_string());
            name.is_some() && name == frame.screen
        })?;
        let bounds = Bounds::new(point(px(frame.x), px(frame.y)), size);
        // Its title bar has to be within reach.
        let bar = point(bounds.center().x, bounds.top() + px(10.));
        let room = Bounds::new(point(px(0.), px(0.)), screen.bounds().size);
        room.contains(&bar).then(|| (Some(screen.id()), bounds))
    });
    place.unwrap_or_else(|| (None, Bounds::centered(None, size, cx)))
}

/// Where it is now, to come back there. `None` in full screen, which isn't
/// kept.
pub fn frame(window: &Window, cx: &App) -> Option<Frame> {
    let WindowBounds::Windowed(bounds) = window.window_bounds() else {
        return None;
    };
    let screen = window.display(cx).and_then(|d| d.uuid().ok());
    Some(Frame {
        screen: screen.map(|id| id.to_string()),
        x: bounds.origin.x.into(),
        y: bounds.origin.y.into(),
        width: bounds.size.width.into(),
        height: bounds.size.height.into(),
    })
}
