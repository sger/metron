//! Colours and the small drawings that several parts share.

#[cfg(feature = "official")]
use std::sync::Arc;
use std::sync::LazyLock;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

/// macOS's system colours, light and dark.
#[derive(Clone, Copy)]
pub enum Ink {
    Red,
    Green,
    Blue,
    Purple,
    Cyan,
    Teal,
    Pink,
    Indigo,
    Brown,
    Orange,
    /// What macOS marks its own controls with.
    Accent,
}

impl Ink {
    pub fn of(self, cx: &App) -> Hsla {
        let (light, dark) = match self {
            Self::Red => (0xff383c, 0xff4245),
            Self::Green => (0x34c759, 0x30d158),
            Self::Blue => (0x0088ff, 0x0091ff),
            Self::Purple => (0xcb30e0, 0xdb34f2),
            Self::Cyan => (0x00c0e8, 0x3cd3fe),
            Self::Teal => (0x00c3d0, 0x00d2e0),
            Self::Pink => (0xff2d55, 0xff375f),
            Self::Indigo => (0x6155f5, 0x6d7cff),
            Self::Brown => (0xac7f5e, 0xb78a66),
            Self::Accent => (0x007aff, 0x007aff),
            Self::Orange => (0xff8d28, 0xff9230),
        };
        rgb(if cx.theme().is_dark() { dark } else { light }).into()
    }

    pub fn tier(index: usize) -> Self {
        [Self::Red, Self::Blue, Self::Green, Self::Teal][index % 4]
    }
}

/// The upper end of a bar, as SwiftUI's `Color.gradient` makes it.
pub fn lighter(color: Hsla) -> Hsla {
    let c = Rgba::from(color);
    let up = |v: f32| ((v + (1.0 - v) * 0.18) * 1.08).min(1.0);
    Rgba {
        r: up(c.r),
        g: up(c.g),
        b: up(c.b),
        a: c.a,
    }
    .into()
}

pub fn shade(step: usize, cx: &App) -> Hsla {
    let (color, alpha) = if cx.theme().is_dark() {
        (0xd69e47, [0.0, 0.1, 0.18, 0.27, 0.38, 0.5])
    } else {
        (0xffab29, [0.0, 0.14, 0.24, 0.35, 0.47, 0.6])
    };
    Hsla::from(rgb(color)).opacity(alpha[step])
}

/// GPUI takes macOS's medium for 530; asked for 500, it gives the regular one.
pub const MEDIUM: FontWeight = FontWeight(520.);

/// Digits of one width, so that figures don't jump.
pub fn even_digits() -> FontFeatures {
    static EVEN: LazyLock<FontFeatures> = LazyLock::new(|| {
        #[cfg(feature = "official")]
        return FontFeatures(Arc::new(vec![("tnum".into(), 1)]));
        #[cfg(feature = "fast")]
        return FontFeatures::new("tnum".parse().ok().map(|tag| (tag, 1)));
    });
    EVEN.clone()
}

/// Points from the left edge (0) to the right (1), and from the bottom (0) to
/// the top (1).
pub type Points = Vec<(f32, f32)>;

/// `values` over the last `window_ms`, with `top` at the upper edge.
pub fn points(
    values: impl Iterator<Item = (u64, f64)>,
    now: u64,
    window_ms: u64,
    top: f64,
) -> Points {
    values
        .filter(|(at, _)| now >= *at && now - at <= window_ms)
        .map(|(at, v)| {
            (
                1.0 - (now - at) as f32 / window_ms as f32,
                (v / top).clamp(0.0, 1.0) as f32,
            )
        })
        .collect()
}

/// A little above the peak, but at least `least`, so that next to nothing
/// doesn't fill the graph.
pub fn top(values: impl Iterator<Item = f64>, least: f64) -> f64 {
    values.fold(0.0, f64::max).mul_add(1.05, 0.0).max(least)
}

#[derive(Clone)]
pub struct Line {
    pub points: Points,
    pub color: Hsla,
    pub width: f32,
    /// Lengths of dash and gap; empty for a solid line.
    pub dash: &'static [Pixels],
    pub fill: Option<Hsla>,
}

impl Line {
    pub fn new(points: Points, color: Hsla) -> Self {
        Self {
            points,
            color,
            width: 1.5,
            dash: &[],
            fill: None,
        }
    }
}

pub fn paint_line(line: &Line, bounds: Bounds<Pixels>, window: &mut Window) {
    if line.points.len() < 2 {
        return;
    }
    let place = |(x, y): (f32, f32)| {
        point(
            bounds.left() + bounds.size.width * x,
            bounds.top() + bounds.size.height * (1.0 - y),
        )
    };
    let trace = |path: &mut PathBuilder| {
        path.move_to(place(line.points[0]));
        line.points[1..]
            .iter()
            .for_each(|p| path.line_to(place(*p)));
    };
    if let Some(color) = line.fill {
        let mut path = PathBuilder::fill();
        trace(&mut path);
        path.line_to(place((line.points[line.points.len() - 1].0, 0.0)));
        path.line_to(place((line.points[0].0, 0.0)));
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
    let mut path = PathBuilder::stroke(px(line.width));
    if !line.dash.is_empty() {
        path = path.dash_array(line.dash);
    }
    trace(&mut path);
    if let Ok(path) = path.build() {
        window.paint_path(path, line.color);
    }
}

/// Lines in one box.
pub fn lines(lines: Vec<Line>) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| lines.iter().for_each(|l| paint_line(l, bounds, window)),
    )
}

#[cfg(test)]
mod tests {
    use super::{points, top};

    #[test]
    fn a_line_ends_at_the_right_and_leaves_out_what_is_too_old() {
        let values = [(0, 9.0), (1_000, 0.0), (6_000, 5.0), (11_000, 20.0)];
        let shown = points(values.into_iter(), 11_000, 10_000, 10.0);
        assert_eq!(shown, [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)]);
        assert_eq!(top([1.0, 2.0].into_iter(), 10.0), 10.0);
    }
}
