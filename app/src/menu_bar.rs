//! Metron in the menu bar: an icon with the CPU load, and the panel that a
//! click on it opens. With it, Metron goes on without a window.

use std::time::{Duration, Instant};

use gpui_kit::{
    AnyWindowHandle, App, AppContext, AsyncApp, Bounds, Context, DisplayId, Entity, Pixels, Point,
    Size, Subscription, TaskExt, WindowBounds, WindowId, WindowKind, WindowOptions, point, px,
    size,
};
use metron_view::events::MarkerKind;
use metron_view::format;

use crate::model::Model;
use crate::recorder::Recorder;
use crate::sampling::{Sampled, Sampling};
use crate::sys::{self, ClickWatch, StatusItem};
use crate::window::Panel;
use crate::{NAME, look};

/// Between the menu bar and the panel, and the least to the screen's edges.
const GAP: f32 = 5.;
/// The click that closes the panel is also one on the icon, if it was there.
const SAME_CLICK: Duration = Duration::from_millis(300);

/// What the icon says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Label {
    pub cpu: Option<String>,
    /// Orange after a spike, red after an alert.
    pub attention: Option<MarkerKind>,
}

impl Label {
    fn of(model: &Model) -> Self {
        let snapshot = model.snapshot.as_ref();
        Self {
            cpu: snapshot.map(|s| format::whole_percent(s.cpu_total_pct)),
            attention: model.activity.attention(model.now()),
        }
    }

    pub fn text(&self) -> String {
        self.cpu.clone().unwrap_or_else(|| "–".into())
    }

    pub fn spoken(&self) -> String {
        let cpu = self.cpu.as_deref().unwrap_or("unknown");
        format!("{NAME}, CPU {cpu}")
    }
}

/// Where the icon is, in points from its screen's upper left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub screen: u64,
    pub x: f32,
    pub bottom: f32,
    pub width: f32,
}

/// Below the icon, starting where it starts, or as far left as it must to
/// fit on the screen.
fn below(spot: Spot, panel: Size<Pixels>, screen: Size<Pixels>) -> Point<Pixels> {
    let most = f32::from(screen.width - panel.width) - GAP;
    point(px(spot.x.min(most).max(GAP).round()), px(spot.bottom + GAP))
}

pub struct MenuBar {
    model: Entity<Model>,
    sampling: Entity<Sampling>,
    recorder: Entity<Recorder>,
    is_on: bool,
    /// `None` in tests, which have no menu bar.
    icon: Option<StatusItem>,
    pub label: Label,
    panel: Option<(AnyWindowHandle, Entity<Panel>)>,
    is_opening: bool,
    closed_at: Option<Instant>,
    /// While the panel is open.
    elsewhere: Option<ClickWatch>,
    _watch: [Subscription; 2],
}

impl MenuBar {
    pub fn new(
        model: Entity<Model>,
        sampling: Entity<Sampling>,
        recorder: Entity<Recorder>,
        cx: &mut Context<Self>,
    ) -> Self {
        let watch = [
            cx.observe(&model, |this, _, cx| this.follow_settings(cx)),
            // The model only says so when a window can show it.
            cx.subscribe(&sampling, |this, _, _: &Sampled, cx| this.sampled(cx)),
        ];
        let mut bar = Self {
            model,
            sampling,
            recorder,
            is_on: false,
            icon: None,
            label: Label::default(),
            panel: None,
            is_opening: false,
            closed_at: None,
            elsewhere: None,
            _watch: watch,
        };
        bar.follow_settings(cx);
        bar
    }

    /// Metron stays when its last window closes.
    pub fn is_on(&self) -> bool {
        self.is_on
    }

    fn follow_settings(&mut self, cx: &mut Context<Self>) {
        let is_on = self.model.read(cx).settings().shows_menu_bar;
        if self.is_on == is_on {
            return;
        }
        self.is_on = is_on;
        self.sampling.update(cx, |s, cx| s.menu_bar(is_on, cx));
        if is_on {
            let (this, app) = (cx.weak_entity(), cx.to_async());
            self.icon = StatusItem::new(move || {
                // Not from in here: the app may be busy with something else.
                let this = this.clone();
                app.spawn(async move |cx| this.update(cx, Self::clicked))
                    .detach();
            });
            self.show_label(cx);
        } else {
            self.close(cx);
            self.icon = None;
        }
    }

    fn sampled(&mut self, cx: &mut Context<Self>) {
        if self.is_on && Label::of(self.model.read(cx)) != self.label {
            self.show_label(cx);
        }
        if let Some((_, panel)) = &self.panel {
            panel.update(cx, |_, cx| cx.notify());
        }
    }

    fn show_label(&mut self, cx: &mut Context<Self>) {
        self.label = Label::of(self.model.read(cx));
        if let Some(icon) = &self.icon {
            icon.show(&self.label);
        }
    }

    /// A click on the icon opens the panel, and another closes it.
    pub fn clicked(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let just_closed = |at: Instant| now.saturating_duration_since(at) < SAME_CLICK;
        if self.panel.is_some() {
            self.close(cx);
        } else if !self.is_opening && !self.closed_at.take().is_some_and(just_closed) {
            self.open(cx);
        }
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        self.is_opening = true;
        self.saw_everything(cx);
        self.recorder.update(cx, |r, cx| r.refresh(cx));
        self.sampling.update(cx, |s, cx| s.panel(true, cx));
        look::choose(self.model.read(cx).settings().theme, cx);

        let size = size(Panel::WIDTH, Panel::height(self.model.read(cx)));
        let spot = self.icon.as_ref().and_then(StatusItem::spot);
        let screens = cx.displays();
        let its_screen = |s: Spot| screens.iter().find(|d| d.id() == DisplayId::new(s.screen));
        let screen = spot.and_then(its_screen).cloned();
        let screen = screen.or_else(|| cx.primary_display());
        let origin = screen.as_ref().map_or_else(Point::default, |screen| {
            let room = screen.visible_bounds();
            // Too many icons, or a full-screen app without a menu bar.
            let corner = Spot {
                screen: 0,
                x: f32::from(room.right()),
                bottom: f32::from(room.top()),
                width: 0.,
            };
            below(spot.unwrap_or(corner), size, screen.bounds().size)
        });
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, size))),
            display_id: screen.map(|s| s.id()),
            kind: WindowKind::PopUp,
            titlebar: None,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        };
        let (model, recorder) = (self.model.clone(), self.recorder.clone());
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| Panel::new(model, recorder, window, cx))
        });
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let opened = opened.await;
            this.update(cx, |this, cx| {
                this.is_opening = false;
                match opened {
                    Ok(opened) => this.opened(opened, cx),
                    Err(e) => {
                        this.closed(cx);
                        return Err(e);
                    }
                }
                Ok(())
            })?
        })
        .detach_and_log_err(cx);
    }

    fn opened(&mut self, panel: (AnyWindowHandle, Entity<Panel>), cx: &mut Context<Self>) {
        self.panel = Some(panel);
        if !self.is_on {
            return self.close(cx);
        }
        if let Some(icon) = &self.icon {
            icon.press(true);
            let (this, app) = (cx.weak_entity(), cx.to_async());
            self.elsewhere = sys::watch_clicks_elsewhere(move || {
                let this = this.clone();
                app.spawn(async move |cx| this.update(cx, Self::close))
                    .detach();
            });
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if let Some((window, _)) = &self.panel {
            let window = *window;
            // `window_closed` does the rest. It may be the panel itself that
            // asks, and then it is busy.
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    /// Some window has closed; the panel also does so by itself.
    pub fn window_closed(&mut self, id: WindowId, cx: &mut Context<Self>) {
        if self
            .panel
            .as_ref()
            .is_some_and(|(w, _)| w.window_id() == id)
        {
            self.closed(cx);
        }
    }

    fn closed(&mut self, cx: &mut Context<Self>) {
        (self.panel, self.elsewhere) = (None, None);
        self.closed_at = Some(cx.background_executor().now());
        if let Some(icon) = &self.icon {
            icon.press(false);
        }
        self.saw_everything(cx);
        self.sampling.update(cx, |s, cx| s.panel(false, cx));
    }

    /// The colour has done its work.
    fn saw_everything(&mut self, cx: &mut Context<Self>) {
        self.model.update(cx, |m, _| m.activity.mark_seen());
        self.show_label(cx);
    }

    #[cfg(test)]
    pub fn panel(&self) -> Option<AnyWindowHandle> {
        self.panel.as_ref().map(|(window, _)| *window)
    }
}

/// Closes the panel's window, then goes on without it.
pub fn leave(window: &mut gpui_kit::Window, cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    window.remove_window();
    cx.defer(then);
}

#[cfg(test)]
mod tests {
    use super::{Label, Spot, below};
    use crate::demo::filled;
    use gpui_kit::{point, px, size};
    use metron_model::{Event, EventKind};
    use metron_view::events::MarkerKind;

    #[test]
    fn the_panel_stays_on_the_screen() {
        let (panel, screen) = (size(px(290.), px(367.)), size(px(1512.), px(982.)));
        let at = |x: f32| {
            let spot = Spot {
                screen: 1,
                x,
                bottom: 33.,
                width: 60.,
            };
            below(spot, panel, screen)
        };
        assert_eq!(at(900.), point(px(900.), px(38.)));
        assert_eq!(at(1400.), point(px(1217.), px(38.)));
        assert_eq!(at(-20.), point(px(5.), px(38.)));
    }

    #[test]
    fn the_icon_says_the_load_and_what_happened() {
        let mut model = crate::model::Model::default();
        assert_eq!(Label::of(&model).text(), "–");
        assert_eq!(Label::of(&model).spoken(), "Metron Next, CPU unknown");
        model = filled();
        model.activity.mark_seen();
        let label = Label::of(&model);
        assert!(label.text().ends_with('%') && label.attention.is_none());
        let event = |kind, ago| Event {
            time_ms: model.now() - ago,
            kind,
            pid: None,
            name: "compiler".into(),
            detail: String::new(),
        };
        let (spike, alert) = (
            event(EventKind::Spike, 1_000),
            event(EventKind::Alert, 280_000),
        );
        model.activity.note(&[spike]);
        assert_eq!(Label::of(&model).attention, Some(MarkerKind::Spike));
        model.activity.note(&[alert]);
        assert_eq!(Label::of(&model).attention, Some(MarkerKind::Alert));
    }
}
