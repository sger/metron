//! The list with what surrounds its rows. A view of its own, so that a
//! moving pointer over the graph doesn't draw it again.

use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{FocusableExt, Sizable, Size as Scale};
use gpui_kit::*;

use super::list::{self, List};
use crate::model::Model;

pub struct Rows {
    model: Entity<Model>,
    table: Entity<TableState<List>>,
    /// How often they were drawn.
    #[cfg(test)]
    pub drawn: usize,
}

impl Rows {
    pub fn new(
        model: Entity<Model>,
        table: Entity<TableState<List>>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&table, |_, _, cx| cx.notify()).detach();
        Self {
            model,
            table,
            #[cfg(test)]
            drawn: 0,
        }
    }
}

impl Render for Rows {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        let table = DataTable::new(&self.table)
            .with_size(Scale::Size(px(24.)))
            .header_row_height(px(list::HEADER))
            .bordered(false)
            .focus_ring(false)
            .accessibility_label("Processes");
        div()
            .id("list")
            .size_full()
            // Rows and headers keep their clicks, so this one was below them.
            .on_click(cx.listener(|this, _, _, cx| {
                this.table.update(cx, |t, cx| t.clear_selection(cx));
            }))
            // The frame around a row is only for its menu. While that is
            // open, the pointer isn't heard here.
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                if this.table.read(cx).right_clicked_row().is_some() {
                    this.table
                        .update(cx, |t, cx| t.set_right_clicked_row(None, cx));
                }
            }))
            // Space holds the order, as long as nothing is being typed.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let key = &event.keystroke;
                if key.key == "space" && !key.modifiers.modified() && !event.is_held {
                    this.model.update(cx, |model, cx| {
                        model.hold_order(!model.holds_order());
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            }))
            .child(table)
    }
}
