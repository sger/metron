//! Who signed the program, and whether its files still match that.

use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{Inspector, parts};
use crate::draw::Ink;
use crate::icons::icon;
use crate::signature::Signer;
use crate::window::spoken::{Press, Spoken};
use crate::window::tip::Tip;

/// Every file against the signature, when the user asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Running,
    Fine,
    Problem(String),
}

fn result(check: &Check, cx: &App) -> Div {
    let line = |gap, sign: AnyElement, ink: Hsla, text: String| {
        div()
            .flex()
            .gap(px(gap))
            .text_size(px(10.))
            .line_height(px(13.))
            .text_color(ink)
            .child(div().flex_none().pt(px(1.)).child(sign))
            .child(div().min_w_0().child(text.clone()).says("result", text))
    };
    let sign = |name, ink| icon(name, 11., ink).ml(px(1.)).into_any_element();
    match check {
        Check::Running => {
            let grey = cx.theme().muted_foreground;
            let wheel = Spinner::new().with_size(px(10.)).color(grey);
            line(6., wheel.into_any_element(), grey, "Checking…".into())
        }
        Check::Fine => {
            let ink = Ink::Green.of(cx);
            let text = "Every file matches the signature.".into();
            line(8., sign("matches", ink), ink, text)
        }
        Check::Problem(why) => {
            let ink = Ink::Red.of(cx);
            let text = format!("Its files don't match the signature: {why}");
            line(8., sign("warning", ink), ink, text)
        }
    }
}

impl Inspector {
    pub(super) fn signature_section(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let signature = self.signature.as_ref()?;
        let is_running = self.check == Some(Check::Running);
        let check = (signature.signer != Signer::Unsigned).then(|| {
            parts::button("Check All Files", !is_running, cx)
                .child("Check All Files")
                .tip(|_| {
                    let help = "Compares every file of the program with its signature. Takes a \
                                second for most apps and minutes for the biggest.";
                    Some(help.to_owned())
                })
                .when(!is_running, |d| {
                    d.on_press(cx.listener(|this, _, _, cx| {
                        this.check(cx);
                        cx.notify();
                    }))
                })
        });
        let heading = parts::heading("Signature").id("signature").tip(|_| {
            let help = "Of the program's file on disk, which may have been replaced since this \
                        process started";
            Some(help.to_owned())
        });

        let yes = |is: bool| if is { "Yes" } else { "No" }.to_owned();
        let mut items = vec![("Signed by", signature.signed_by(), Some(signature.help()))];
        if let Some(identifier) = &signature.identifier {
            items.push(("Identifier", identifier.clone(), None));
        }
        if let Some(is_hardened) = signature.is_hardened {
            let help = "The hardened runtime: other programs can't put their code into it";
            items.push(("Hardened", yes(is_hardened), Some(help)));
        }
        if signature.identifier.is_some() {
            let help = "In a sandbox it only gets at what it was given access to";
            items.push(("Sandbox", yes(signature.is_sandboxed), Some(help)));
        }
        let width = parts::widest(items.iter().map(|(name, ..)| *name), window, cx);
        let items = items.into_iter().map(|(name, value, help)| {
            let value = parts::text(name, value, cx).flex_1().min_w_0();
            parts::row(name, width, cx)
                .child(value)
                .id(SharedString::from(format!("signature {name}")))
                .when_some(help, |d, help| d.tip(move |_| Some(help.to_owned())))
        });
        let note = "Metron asks nobody on the network, so it can't tell whether Apple has \
                    withdrawn this signature.";
        let note = signature
            .can_be_withdrawn()
            .then(|| parts::footnote(note, cx));
        Some(
            parts::section()
                .child(heading.children(check))
                .child(div().flex().flex_col().gap(px(3.)).children(items))
                .children(self.check.as_ref().map(|check| result(check, cx)))
                .children(note),
        )
    }
}
