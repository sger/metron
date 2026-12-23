//! What screen readers get. GPUI draws a text without telling them about it;
//! only an element with an id and a role is there for them.

use std::rc::Rc;

use gpui_kit::*;

pub trait Spoken {
    /// This is a text, read out as `text`.
    fn says(self, id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div>;
    /// The same where nothing else around says the same.
    fn says_itself(self, text: impl Into<SharedString>) -> Stateful<Div>;
    /// This is the title of what follows.
    fn heads(self, text: impl Into<SharedString>) -> Stateful<Div>;
}

impl Spoken for Div {
    fn says(self, id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
        self.id(id).role(Role::Label).aria_value(text)
    }

    fn says_itself(self, text: impl Into<SharedString>) -> Stateful<Div> {
        let text = text.into();
        self.says(text.clone(), text)
    }

    fn heads(self, text: impl Into<SharedString>) -> Stateful<Div> {
        let text = text.into();
        let heading = self.id(text.clone()).role(Role::Heading);
        heading.aria_label(text)
    }
}

pub trait Press: StatefulInteractiveElement {
    /// After a click, or when a screen reader presses it. GPUI would click
    /// into its middle then, and hit whatever covers it: a tile can be
    /// scrolled out below the inspector.
    fn on_press(self, press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        let click = Rc::new(press);
        let press = Rc::clone(&click);
        self.on_click(move |event, window, cx| click(event, window, cx))
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                press(&ClickEvent::default(), window, cx);
            })
    }
}

impl<E: StatefulInteractiveElement> Press for E {}

/// A view that is only drawn again when it changes. GPUI forgets what such a
/// view says as soon as something beside it is drawn, so for a screen reader
/// every view is drawn each time.
pub fn cached<V: Render>(view: &Entity<V>, style: StyleRefinement, window: &Window) -> AnyElement {
    if window.is_a11y_active() {
        let mut around = div();
        around.style().refine(&style);
        around.child(view.clone()).into_any_element()
    } else {
        view.clone().cached(style).into_any_element()
    }
}
