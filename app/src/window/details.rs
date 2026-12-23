//! What a click on a tile opens below it: its figures in words, the last
//! five minutes and the five processes behind it.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_sampler::Snapshot;
use metron_view::busiest::top_processes;
use metron_view::{Tile, TileSummary};

use super::SelectProcess;
use super::spoken::{Press, Spoken};
use super::tip::Tip;
use super::trend::{peak, traces, trend};
use crate::draw::{Ink, even_digits};
use crate::icons::AppIcons;
use crate::look;
use crate::menus::CloseDetails;
use crate::model::Model;

/// Between the tile and the details, where the arrow is.
const ARROW: Pixels = px(9.);
const WIDTH: Pixels = px(250.);
/// The least they keep from the window's edges.
const MARGIN: Pixels = px(8.);

/// Where something was drawn last.
type Place = Rc<Cell<Bounds<Pixels>>>;

pub struct Details {
    model: Entity<Model>,
    icons: AppIcons,
    focus: FocusHandle,
    /// What had the keys before.
    before: Option<FocusHandle>,
    tile_at: Place,
    drawn_at: Place,
}

/// Remembers where its parent is.
fn note(place: &Place) -> impl IntoElement + use<> {
    let place = place.clone();
    let paint = |_: Bounds<Pixels>, (), _: &mut Window, _: &mut App| ();
    canvas(move |bounds, _, _| place.set(bounds), paint)
        .absolute()
        .inset_0()
}

impl Details {
    pub fn new(model: Entity<Model>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self {
            model,
            icons: AppIcons::new(16),
            focus: cx.focus_handle(),
            before: None,
            tile_at: Place::default(),
            drawn_at: Place::default(),
        }
    }

    /// Opens those of a tile, or closes them.
    pub fn toggle(&mut self, tile: Tile, window: &mut Window, cx: &mut Context<Self>) {
        match self.model.read(cx).open_tile {
            Some(open) if open == tile => return self.close(window, cx),
            Some(_) => {}
            None => {
                self.before = window.focused(cx);
                self.focus.focus(window, cx);
            }
        }
        self.model.update(cx, |model, cx| {
            model.toggle_tile(tile);
            cx.notify();
        });
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.before.take()
            && self.focus.contains_focused(window, cx)
        {
            before.focus(window, cx);
        }
        self.model.update(cx, |model, cx| {
            model.open_tile = None;
            cx.notify();
        });
    }

    /// Belongs into the open tile, which it is placed below. Where the
    /// window ends it moves up, over the tile.
    pub fn below(this: &Entity<Self>, cx: &App) -> impl IntoElement + use<> {
        let Self {
            tile_at, drawn_at, ..
        } = this.read(cx);
        let (tile, drawn) = (tile_at.clone(), drawn_at.clone());
        let [back, edge] = look::popover(cx);
        let arrow = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let tile = tile.get();
                if drawn.get().top() < tile.bottom() {
                    return;
                }
                let tip = point(tile.center().x, tile.bottom() + px(1.));
                // Over the edge of the details, which is a point wide.
                let foot = drawn.get().top() + px(1.);
                let sides = [
                    point(tip.x - px(11.), foot),
                    tip,
                    point(tip.x + px(11.), foot),
                ];
                for (mut path, color) in [
                    (PathBuilder::fill(), back),
                    (PathBuilder::stroke(px(1.)), edge),
                ] {
                    path.move_to(sides[0]);
                    path.line_to(sides[1]);
                    path.line_to(sides[2]);
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                }
            },
        );
        let anchor = div()
            .absolute()
            .bottom_0()
            .left(relative(0.5))
            .size_0()
            .child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopCenter)
                        .offset(point(px(0.), ARROW))
                        .snap_to_window_with_margin(MARGIN)
                        .child(this.clone()),
                )
                .with_priority(1),
            )
            .child(deferred(arrow.size_0()).with_priority(2));
        div()
            .absolute()
            .inset_0()
            .child(note(tile_at))
            .child(anchor)
    }

    fn graph(&self, tile: Tile, s: &Snapshot, cx: &App) -> Div {
        let model = self.model.read(cx);
        let traces = traces(tile, s);
        let names = traces.iter().filter_map(|trace| {
            let dot = div().size(px(6.)).rounded_full().bg(trace.ink.of(cx));
            let name = trace.name?;
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .child(dot)
                    .child(name),
            )
        });
        let peak = peak(model, &traces);
        let peak = peak.map(|v| format!("5 minutes · peak {}", tile.graph_text(v)));
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .w_full()
                    .h(px(64.))
                    .rounded(px(4.))
                    .bg(look::track(cx).opacity(0.4))
                    .child(trend(model, tile, &traces, cx).size_full()),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .text_size(px(10.))
                    .line_height(px(13.))
                    .text_color(cx.theme().muted_foreground)
                    .children(names)
                    .child(div().flex_1())
                    .children(peak.map(|p| div().child(p.clone()).says("peak", p))),
            )
    }

    fn processes(
        &mut self,
        tile: Tile,
        summary: &TileSummary,
        s: &Snapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let grey = cx.theme().muted_foreground;
        let top = top_processes(&s.processes, 5, |row| tile.share(row, s));
        let instead = match &summary.waiting {
            Some(why) => Some(why.clone()),
            None => top.is_empty().then(|| "None right now".to_owned()),
        };
        let rows: Vec<_> = top
            .into_iter()
            .map(|(row, share)| {
                let pid = row.pid;
                let picture = self.icons.picture(row.path.as_deref());
                div()
                    .id(("process", pid as u32 as u64))
                    .debug_selector(|| format!("behind {pid}"))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .children(picture.map(|p| img(p).flex_none().size(px(14.))))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .child(row.name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .ml_2()
                            .text_color(grey)
                            .child(tile.share_text(share)),
                    )
                    .role(Role::Button)
                    .aria_label(row.name.clone())
                    .aria_value(tile.share_text(share))
                    .tip(|_| Some("Select it in the list".to_owned()))
                    .on_press(move |_, window, cx| {
                        window.dispatch_action(Box::new(SelectProcess(pid)), cx);
                    })
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(summary.list_title.clone())
                    .heads(summary.list_title.clone()),
            )
            .children(instead.map(|text| {
                let line = div().text_color(grey).child(text.clone());
                line.says("instead", text)
            }))
            .children(rows)
    }
}

impl Render for Details {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx);
        let (Some(tile), Some(s)) = (model.open_tile, model.snapshot.clone()) else {
            return div().into_any_element();
        };
        let summary = TileSummary::new(tile, &s);
        let grey = cx.theme().muted_foreground;
        let [back, edge] = look::popover(cx);
        let head = div()
            .flex()
            .justify_between()
            .text_size(px(13.))
            .line_height(px(16.))
            .font_weight(FontWeight::BOLD)
            .child(div().child(tile.title(&s)).heads(tile.title(&s)))
            .child({
                let value = div().child(summary.value.clone());
                value.says("value", summary.value.clone())
            });
        let red = Ink::Red.of(cx);
        let sentences = summary.sentences.iter().map(|sentence| {
            div()
                .when(sentence.is_warning, |d| d.text_color(red))
                .child(sentence.text.clone())
                .says_itself(sentence.text.clone())
        });
        let column = || div().flex().flex_col().gap(px(3.)).whitespace_nowrap();
        let figures = (!summary.figures.is_empty()).then(|| {
            let names = summary.figures.iter().map(|(name, _)| name.clone());
            let values = summary.figures.iter().map(|(name, value)| {
                let text = div().child(value.clone());
                text.says(name.clone(), format!("{name}, {value}"))
            });
            div()
                .flex()
                .gap_3()
                .child(column().text_color(grey).children(names))
                .child(column().children(values))
        });
        let rule = div().h(px(1.)).w_full().bg(cx.theme().border);
        let note_text = summary.note.clone().map(|text| {
            div()
                .text_size(px(10.))
                .line_height(px(13.))
                .text_color(grey)
                .child(text.clone())
                .says("note", text)
        });
        let (tile_at, room) = (self.tile_at.clone(), window.viewport_size().height);
        let graph = self.graph(tile, &s, cx);
        let processes = self.processes(tile, &summary, &s, cx);
        let content = div()
            .id("details")
            .role(Role::Group)
            .aria_label(format!("{}, details", tile.title(&s)))
            .flex()
            .flex_col()
            .gap_2()
            .max_h(room - MARGIN * 2. - px(2.))
            .overflow_y_scroll()
            .p(px(14.))
            .child(head)
            .children(sentences)
            .child(graph)
            .children(figures)
            .child(rule)
            .child(processes)
            .children(note_text);
        div()
            .relative()
            .key_context("Details")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CloseDetails, window, cx| this.close(window, cx)))
            // A click on the tile closes them by itself.
            .on_mouse_down_out(
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if !tile_at.get().contains(&event.position) {
                        this.close(window, cx);
                    }
                }),
            )
            .debug_selector(|| "details".into())
            .occlude()
            .w(WIDTH + px(30.))
            .rounded(px(12.))
            .bg(back)
            .border_1()
            .border_color(edge)
            .shadow_lg()
            .text_size(px(12.))
            .line_height(px(15.))
            .text_color(cx.theme().foreground)
            .font_weight(FontWeight::NORMAL)
            .font_features(even_digits())
            .child(note(&self.drawn_at))
            .child(content)
            .into_any_element()
    }
}
