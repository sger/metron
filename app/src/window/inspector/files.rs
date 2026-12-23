//! The files and folders the process has open, read only when the user asks.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::Input;
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_sampler::{OpenFile, OpenFileKind, OpenFiles};
use metron_view::files::{folder, matching, name, note, summary};

use super::{Asked, Inspector, parts};
use crate::draw::Ink;
use crate::icons::icon;
use crate::look;
use crate::window::menu::{CopyText, Reveal};
use crate::window::spoken::{Press, Spoken};
use crate::window::tip::Tip;

const ROW: f32 = 32.;
const MOST: f32 = 260.;

fn can_reveal(file: &OpenFile) -> bool {
    !file.deleted && file.kind != OpenFileKind::Device
}

fn row(ix: usize, file: &OpenFile, cx: &App) -> Stateful<Div> {
    let grey = cx.theme().muted_foreground;
    let sign = match file.kind {
        OpenFileKind::File => "file",
        OpenFileKind::Folder | OpenFileKind::WorkingFolder => "folder",
        OpenFileKind::Device => "device",
    };
    let ink = if file.deleted {
        Ink::Orange.of(cx)
    } else {
        grey
    };
    let note = note(file);
    let spoken = [Some(name(file)), note, Some(folder(file))];
    let spoken: Vec<&str> = spoken.into_iter().flatten().collect();
    let spoken = spoken.join(", ");
    let note = note.map(|note| div().flex_none().text_color(ink).child(note));
    let title = div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_middle()
        .child(name(file).to_owned());
    let place = div()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
        .text_color(grey)
        .child(folder(file).to_owned());
    let (path, menu_path, is_there) = (file.path.clone(), file.path.clone(), can_reveal(file));
    div()
        .id(("file", ix))
        .debug_selector(|| format!("file {ix}"))
        .w_full()
        .h(px(ROW))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(10.))
        .line_height(px(13.))
        .child(
            div()
                .w(px(14.))
                .flex_none()
                .flex()
                .justify_center()
                .child(icon(sign, 12., grey)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().flex().gap(px(5.)).child(title).children(note))
                .child(place)
                .says("path", spoken),
        )
        .children(is_there.then(|| parts::reveal(("reveal", ix), file.path.clone(), 11., cx)))
        .tip(move |_| Some(path.clone()))
        .on_mouse_down(
            MouseButton::Right,
            move |event: &MouseDownEvent, window, cx| {
                let reveal = Box::new(Reveal(menu_path.clone()));
                NativeMenu::new()
                    .menu_with_disabled("Reveal in Finder", !is_there, reveal)
                    .menu("Copy Path", Box::new(CopyText(menu_path.clone())))
                    .show(event.position, window, cx);
            },
        )
}

impl Inspector {
    fn found(&self, open: &OpenFiles, cx: &App) -> Vec<OpenFile> {
        let search = self.search.read(cx).value();
        matching(open, &search).into_iter().cloned().collect()
    }

    pub(super) fn files_section(&self, cx: &mut Context<Self>) -> Div {
        let button = |id| parts::button(id, true, cx);
        let head = parts::heading("Open files");
        let section = parts::section().gap(px(6.));
        let Asked::Shown(open) = &self.files else {
            let show = button("Show open files")
                .child("Show")
                .tip(|_| Some("Metron reads them only now and doesn't keep them".to_owned()))
                .on_press(cx.listener(|this, _, _, cx| this.show_files(cx)));
            let is_refused = matches!(self.files, Asked::Refused);
            return section
                .child(head.child(show))
                .children(is_refused.then(|| parts::caption("macOS doesn't show them.", cx)));
        };
        let refresh = button("Refresh")
            .child(icon("refresh", 12., cx.theme().foreground))
            .tip(|_| Some("Read them again".to_owned()))
            .on_press(cx.listener(|this, _, _, cx| this.show_files(cx)));
        let copied = Rc::clone(open);
        let copy = button("Copy open files")
            .child("Copy")
            .tip(|_| Some("Copy the paths listed below".to_owned()))
            .on_press(cx.listener(move |this, _, _, cx| {
                let paths = this.found(&copied, cx).into_iter().map(|f| f.path);
                let text = paths.collect::<Vec<_>>().join("\n");
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }));
        let hide = button("Hide open files")
            .child("Hide")
            .on_press(cx.listener(|this, _, window, cx| {
                this.hide_files(window, cx);
                cx.notify();
            }));
        let buttons = div().flex().gap_2().child(refresh).child(copy).child(hide);
        let [back, edge] = look::field(cx);
        let search = (open.files.len() > 5).then(|| {
            div()
                .h(px(22.))
                .rounded(px(5.))
                .bg(back)
                .border_1()
                .border_color(edge)
                .flex()
                .items_center()
                .child(
                    Input::new(&self.search)
                        .appearance(false)
                        .aria_label("Search paths")
                        .text_size(px(11.))
                        .px(px(6.)),
                )
        });
        let found = self.found(open, cx);
        let is_empty = found.is_empty();
        let height = (found.len() as f32 * ROW).min(MOST);
        let list = uniform_list("open files", found.len(), move |range, _, cx| {
            range.map(|ix| row(ix, &found[ix], cx)).collect::<Vec<_>>()
        });
        let help = "Sockets and pipes are only counted. Libraries it has loaded aren't listed.";
        section
            .child(head.child(buttons))
            .child(
                parts::caption(summary(open), cx)
                    .aria_description(help)
                    .tip(move |_| Some(help.to_owned())),
            )
            .children(search)
            .when(is_empty && !open.files.is_empty(), |d| {
                d.child(parts::caption("No path has this in it.", cx))
            })
            .when(!is_empty, |d| d.child(list.h(px(height))))
    }
}
