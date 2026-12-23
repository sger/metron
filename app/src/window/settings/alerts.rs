//! The alert rules: whose CPU, how much, for how long. A name counts as it
//! is typed, a number once the field is left.

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_model::AlertRule;

use super::form;
use crate::icons::icon;
use crate::look;
use crate::model::Model;
use crate::notices;
use crate::sampling::now_ms;
use crate::window::spoken::{Press, Spoken};
use crate::window::tip::Tip;

const ROW: f32 = 24.;
/// Between the heading and the first row.
const ABOVE: f32 = 5.;
/// What the list has left below text and heading, above the buttons.
const LIST: f32 = 215.;
/// From the left edge of a row.
const NAME: f32 = 51.;
const CPU: f32 = 355.;
const HOLD: f32 = 432.;
const NOTIFY: f32 = 509.;

/// The parts in SF Mono are what the user types.
const HELP: [(&str, bool); 5] = [
    (
        "Alert when processes with a matching name use at least this much CPU, summed, for the \
         hold time. ",
        false,
    ),
    ("*", true),
    (" matches anything, so ", false),
    ("cargo*", true),
    (
        " covers cargo-clippy too. CPU is % of one core: 200% is two busy cores. Alerts only \
         watch: they never act on a process.",
        false,
    ),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Figure {
    Cpu,
    Hold,
}

impl Figure {
    fn of(self, rule: &mut AlertRule) -> &mut f64 {
        match self {
            Self::Cpu => &mut rule.threshold_pct,
            Self::Hold => &mut rule.hold_seconds,
        }
    }

    /// `None` keeps the old one.
    fn read(self, text: &str) -> Option<f64> {
        let number: f64 = text.trim().trim_end_matches('%').trim_end().parse().ok()?;
        // At 0 % an alert would fire for everything that exists.
        let least = if self == Self::Cpu { 1. } else { 0. };
        let is_fine = number.is_finite() && (0.0..=1e6).contains(&number);
        is_fine.then(|| number.round().max(least))
    }
}

/// The fields of a rule.
struct Fields {
    id: String,
    name: Entity<InputState>,
    cpu: Entity<InputState>,
    hold: Entity<InputState>,
    _watch: [Subscription; 3],
}

pub struct Alerts {
    model: Entity<Model>,
    fields: Vec<Fields>,
    selected: Option<String>,
    _watch: Subscription,
}

impl Alerts {
    pub fn new(model: Entity<Model>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rules = model.read(cx).settings().alert_rules.clone();
        let fields = rules.iter().map(|r| Self::fields(r, window, cx)).collect();
        // The window closes while a number is being typed.
        let watch = cx.on_release(|this, cx| {
            for fields in &this.fields {
                for (figure, field) in [(Figure::Cpu, &fields.cpu), (Figure::Hold, &fields.hold)] {
                    if let Some(number) = figure.read(&field.read(cx).value()) {
                        change(&this.model, &fields.id, cx, |r| *figure.of(r) = number);
                    }
                }
            }
        });
        Self {
            model,
            fields,
            selected: None,
            _watch: watch,
        }
    }

    fn fields(rule: &AlertRule, window: &mut Window, cx: &mut Context<Self>) -> Fields {
        let mut field = |text: String| {
            cx.new(|cx| {
                let field = InputState::new(window, cx).placeholder("cargo*");
                field.default_value(text)
            })
        };
        let name = field(rule.name_match.clone());
        let cpu = field(format!("{:.0}", rule.threshold_pct));
        let hold = field(format!("{:.0}", rule.hold_seconds));
        let id = rule.id.clone();
        let of = id.clone();
        let typed = cx.subscribe(&name, move |this, field, event, cx| {
            if matches!(event, InputEvent::Change) {
                let name = field.read(cx).value().trim().to_owned();
                change(&this.model, &of, cx, |r| r.name_match = name);
            }
        });
        let mut left = |field: &Entity<InputState>, figure: Figure| {
            let id = id.clone();
            cx.subscribe_in(field, window, move |this, field, event, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.take(&id, figure, field, window, cx);
                }
            })
        };
        let watch = [typed, left(&cpu, Figure::Cpu), left(&hold, Figure::Hold)];
        Fields {
            id,
            name,
            cpu,
            hold,
            _watch: watch,
        }
    }

    /// A number was typed: it counts if it is one, and the field shows what
    /// counts.
    fn take(
        &mut self,
        id: &str,
        figure: Figure,
        field: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = field.read(cx).value();
        if let Some(number) = figure.read(&typed) {
            change(&self.model, id, cx, |r| *figure.of(r) = number);
        }
        let rules = &self.model.read(cx).settings().alert_rules;
        if let Some(mut rule) = rules.iter().find(|r| r.id == id).cloned() {
            let now = format!("{:.0}", *figure.of(&mut rule));
            if now != typed.as_ref() {
                field.update(cx, |f, cx| f.set_value(now, window, cx));
            }
        }
    }

    fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.selected.as_deref() != Some(id) {
            self.selected = Some(id.to_owned());
            cx.notify();
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rules = &self.model.read(cx).settings().alert_rules;
        // Two within a millisecond still differ.
        let id = (now_ms()..).map(|n| format!("rule-{n}"));
        let mut id = id.filter(|id| rules.iter().all(|r| r.id != *id));
        let rule = AlertRule {
            id: id.next().unwrap_or_default(),
            enabled: true,
            name_match: String::new(),
            threshold_pct: 100.,
            hold_seconds: 10.,
            notify: false,
        };
        let fields = Self::fields(&rule, window, cx);
        self.selected = Some(rule.id.clone());
        fields.name.update(cx, |f, cx| f.focus(window, cx));
        self.fields.push(fields);
        self.model.update(cx, |model, cx| {
            model.change(|s| s.alert_rules.push(rule));
            cx.notify();
        });
        cx.notify();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected.take() else {
            return;
        };
        self.fields.retain(|f| f.id != id);
        self.model.update(cx, |model, cx| {
            model.change(|s| s.alert_rules.retain(|r| r.id != id));
            cx.notify();
        });
        cx.notify();
    }

    fn help(cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        let run = |(text, is_typed): &(&str, bool)| TextRun {
            len: text.len(),
            font: font(if *is_typed {
                theme.mono_font_family.clone()
            } else {
                theme.font_family.clone()
            }),
            color: theme.muted_foreground,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let text: String = HELP.iter().map(|part| part.0).collect();
        div()
            .text_size(px(12.))
            .line_height(px(15.))
            .child(StyledText::new(text.clone()).with_runs(HELP.iter().map(run).collect()))
            .says_itself(text)
    }

    fn heading(cx: &App) -> Div {
        let rule = cx.theme().border;
        let name = |left: f32, name: &'static str| {
            div()
                .absolute()
                .left(px(left))
                .child(name)
                .says_itself(name)
        };
        let line = |left: f32| {
            let line = div().absolute().left(px(left)).top(px(4.));
            line.w(px(1.)).h(px(16.)).bg(rule)
        };
        div()
            .relative()
            .flex_none()
            .h(px(25.))
            .border_b_1()
            .border_color(rule)
            .text_size(px(11.))
            .line_height(px(22.))
            .children([
                name(18., "On"),
                name(63., "Process name"),
                name(376., "CPU %"),
                name(453., "Hold (s)"),
                name(530., "Notify"),
            ])
            .children([52., 365., 442., 519.].map(line))
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let row = div()
            .relative()
            .mx(px(10.))
            .h(px(ROW))
            .flex_none()
            .rounded(px(6.))
            .when(i % 2 == 1, |d| d.bg(look::stripe(cx)));
        let Some(fields) = self.fields.get(i) else {
            return row;
        };
        let rules = &self.model.read(cx).settings().alert_rules;
        let Some(rule) = rules.iter().find(|r| r.id == fields.id) else {
            return row;
        };
        let (enabled, notify) = (rule.enabled, rule.notify);
        let whose = if rule.name_match.is_empty() {
            "new alert".to_owned()
        } else {
            rule.name_match.clone()
        };
        let place = |left: f32| {
            div()
                .absolute()
                .left(px(left))
                .top_0()
                .h_full()
                .flex()
                .items_center()
        };
        let check = |what: &str, is_on: bool| {
            let name = format!("{what}, {whose}");
            form::checkbox(format!("{what} {i}"), name, is_on, cx)
        };
        let on = check("On", enabled).on_press({
            let id = fields.id.clone();
            cx.listener(move |this, _, _, cx| {
                change(&this.model, &id, cx, |r| r.enabled = !enabled);
                cx.notify();
            })
        });
        let tells = check("Notify", notify)
            .tip(|_| Some("Also post a macOS notification".into()))
            .on_press({
                let id = fields.id.clone();
                cx.listener(move |this, _, _, cx| {
                    change(&this.model, &id, cx, |r| r.notify = !notify);
                    cx.notify();
                })
            });
        let field = |state: &Entity<InputState>, what: &str| {
            let selector = format!("{what} {i}");
            let input = Input::new(state)
                .appearance(false)
                .aria_label(format!("{what}, {whose}"))
                .text_size(px(13.))
                .line_height(px(16.))
                .p_0();
            (
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .debug_selector(move || selector),
                input,
            )
        };
        let number = |state, what, left: f32| {
            let (around, input) = field(state, what);
            place(left).child(around.w(px(70.)).child(input.text_right()))
        };
        let (around, input) = field(&fields.name, "Process name");
        let id = fields.id.clone();
        row.when(self.selected.as_ref() == Some(&fields.id), |d| {
            d.bg(look::chosen_quietly(cx))
        })
        .capture_any_mouse_down(cx.listener(move |this, _, _, cx| this.select(&id, cx)))
        .child(place(6.).child(on))
        .child(place(NAME).child(around.w(px(CPU - NAME - 10.)).child(input)))
        .child(number(&fields.cpu, "CPU %", CPU - 1.))
        .child(number(&fields.hold, "Hold (s)", HOLD - 1.))
        .child(place(NOTIFY + 9.).child(tells))
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        let [usual, pressed, disabled] = look::button(cx);
        let ink = cx.theme().foreground;
        let button = |name: &'static str, picture: &str, is_enabled: bool| {
            let ink = if is_enabled { ink } else { ink.opacity(0.3) };
            let back = if is_enabled { usual } else { disabled };
            div()
                .id(name)
                .debug_selector(|| name.into())
                .w(px(44.))
                .h(px(24.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .bg(back)
                .when(is_enabled, |d| d.active(|d| d.bg(pressed)))
                .child(icon(picture, 13., ink))
                .role(Role::Button)
                .aria_label(name)
                .tip(move |_| Some(name.into()))
        };
        let can_remove = self.selected.is_some();
        let add = button("Add an alert", "plus", true)
            .on_press(cx.listener(|this, _, window, cx| this.add(window, cx)));
        let remove = button("Remove the selected alert", "minus", can_remove)
            .when(can_remove, |d| {
                d.on_press(cx.listener(|this, _, _, cx| this.remove(cx)))
            });
        div().flex_none().mt(px(8.)).flex().child(add).child(remove)
    }
}

/// Changes the rule everywhere at once, and asks for permission if it is the
/// first to notify.
fn change(model: &Entity<Model>, id: &str, cx: &mut App, change: impl FnOnce(&mut AlertRule)) {
    model.update(cx, |model, cx| {
        model.change(|s| {
            if let Some(rule) = s.alert_rules.iter_mut().find(|r| r.id == id) {
                change(rule);
            }
        });
        cx.notify();
    });
    notices::ask_for(&model.read(cx).settings().alert_rules, cx);
}

impl Render for Alerts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Stripes as far as the list reaches, as in macOS's lists.
        let seen = ((LIST - ABOVE) / ROW).ceil() as usize;
        let rows: Vec<Div> = (0..self.fields.len().max(seen))
            .map(|i| self.row(i, cx))
            .collect();
        let scrolls = self.fields.len() as f32 * ROW + ABOVE > LIST;
        let list = div()
            .id("alert rules")
            .flex_1()
            .min_h_0()
            .pt(px(ABOVE))
            .flex()
            .flex_col()
            .map(|d| {
                if scrolls {
                    d.overflow_y_scroll()
                } else {
                    d.overflow_hidden()
                }
            });
        div()
            .size_full()
            .p(px(16.))
            .flex()
            .flex_col()
            .child(Self::help(cx))
            .child(div().h(px(11.)).flex_none())
            .child(Self::heading(cx))
            .child(list.children(rows))
            .child(self.buttons(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::Figure;

    #[test]
    fn only_numbers_count() {
        assert_eq!(Figure::Cpu.read(" 250 % "), Some(250.));
        assert_eq!(Figure::Cpu.read("99.6"), Some(100.));
        assert_eq!(Figure::Cpu.read("0"), Some(1.));
        assert_eq!(Figure::Hold.read("0"), Some(0.));
        for text in ["", "a lot", "-5", "inf", "NaN", "1e9"] {
            assert_eq!(Figure::Hold.read(text), None, "{text}");
        }
    }
}
