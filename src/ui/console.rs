//! A raw AT console for the selected device: everything sent and received,
//! plus a line to type commands on.

use super::theme::*;
use super::widgets::{button, icon, ButtonKind};
use super::PhoneApp;
use crate::modem::{Command, LogKind};
use gpui::{div, ease_in_out, prelude::*, px, Animation, AnimationExt as _, Context, FontWeight};
use std::time::Duration;

const SHORTCUTS: [(&str, &str); 5] =
    [("AT+CSQ", "Signal"), ("AT+COPS?", "Operator"), ("AT+CREG?", "Registration"), ("AT+CPIN?", "SIM"), ("AT+CLCC", "Calls")];

impl PhoneApp {
    pub(super) fn submit_console(&mut self, cx: &mut Context<Self>) {
        let text = self.console_input.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.console_last = text.clone();
        self.console_input.clear();
        self.send(self.selected, Command::Raw(text));
        self.console_scroll.scroll_to_bottom();
        cx.notify();
    }

    pub(super) fn render_console(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let device = self.current();
        let empty = device.log.is_empty();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(28.))
                    .pt(px(24.))
                    .pb(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div().flex_1().child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child("Console")).child(
                            div().pt(px(2.)).text_size(px(12.)).text_color(hex(TEXT_MUTED)).child(format!(
                                "AT commands exchanged with {}. Routine status polling is left out.",
                                device.kind.name()
                            )),
                        ),
                    )
                    .child(button("clear-log", "Clear", Some("trash"), ButtonKind::Neutral).on_click(cx.listener(
                        |this, _, _, cx| {
                            let kind = this.selected;
                            this.device_mut(kind).log.clear();
                            cx.notify();
                        },
                    ))),
            )
            .child(
                div()
                    .id("console-log")
                    .flex_1()
                    .min_h(px(0.))
                    .mx(px(28.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .bg(hex(0x0a0c11))
                    .border_1()
                    .border_color(hex(BORDER))
                    .overflow_y_scroll()
                    .track_scroll(&self.console_scroll)
                    .font_family(self.mono_font.clone())
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .when(empty, |el| el.child(div().text_color(hex(TEXT_FAINT)).child("Nothing yet.")))
                    .children(device.log.iter().map(|entry| {
                        let (marker, color) = match entry.kind {
                            LogKind::Sent => ("→ ", ACCENT),
                            LogKind::Received => ("  ", TEXT),
                            LogKind::Info => ("· ", TEXT_FAINT),
                        };
                        div()
                            .flex()
                            .text_color(hex(color))
                            .child(div().flex_none().child(marker))
                            .child(div().flex_1().min_w(px(0.)).child(entry.text.clone()))
                    })),
            )
            .child(div().px(px(28.)).pt(px(10.)).flex().flex_wrap().gap(px(6.)).children(SHORTCUTS.iter().enumerate().map(
                |(i, &(command, label))| {
                    div()
                        .id(("shortcut", i))
                        .px(px(10.))
                        .h(px(26.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .cursor_pointer()
                        .bg(hex(PANEL))
                        .border_1()
                        .border_color(hex(BORDER))
                        .text_size(px(12.))
                        .hover(|s| s.bg(hex(PANEL_HOVER)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.console_input = command.to_string();
                            this.submit_console(cx);
                        }))
                        .child(div().text_color(hex(TEXT_MUTED)).child(label))
                        .child(div().font_family(self.mono_font.clone()).text_color(hex(TEXT_FAINT)).child(command))
                },
            )))
            .child(
                div()
                    .mx(px(28.))
                    .mt(px(10.))
                    .mb(px(20.))
                    .h(px(42.))
                    .pl(px(14.))
                    .pr(px(6.))
                    .rounded(px(10.))
                    .bg(hex(PANEL))
                    .border_1()
                    .border_color(hex(BORDER_STRONG))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .font_family(self.mono_font.clone())
                    .text_size(px(13.))
                    .child(icon("terminal", 15., hex(TEXT_FAINT)))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .items_center()
                            .overflow_hidden()
                            .when(!self.console_input.is_empty(), |el| el.child(self.console_input.clone()))
                            .child(
                                // A blinking caret, so it is clear the line accepts typing.
                                div().w(px(2.)).h(px(17.)).mx(px(1.)).flex_none().bg(hex(ACCENT)).with_animation(
                                    "caret",
                                    Animation::new(Duration::from_millis(1100)).repeat().with_easing(ease_in_out),
                                    |el, t| el.opacity(if t < 0.5 { 1. } else { 0.15 }),
                                ),
                            )
                            .when(self.console_input.is_empty(), |el| {
                                el.child(div().pl(px(4.)).text_color(hex(TEXT_FAINT)).child("Type an AT command and press Enter"))
                            }),
                    )
                    .child(
                        button("console-send", "Send", Some("send"), ButtonKind::Primary)
                            .on_click(cx.listener(|this, _, _, cx| this.submit_console(cx))),
                    ),
            )
    }
}
