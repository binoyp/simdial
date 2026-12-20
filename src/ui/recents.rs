//! The call log.

use super::call::format_duration;
use super::dialer::pretty_number;
use super::theme::*;
use super::widgets::{button, icon, ButtonKind};
use super::{PhoneApp, View};
use crate::history::CallRecord;
use crate::modem::Direction;
use chrono::Local;
use gpui::{div, prelude::*, px, Context, FontWeight};

fn when(record: &CallRecord) -> String {
    let today = Local::now().date_naive();
    let date = record.started.date_naive();
    if date == today {
        record.started.format("%H:%M").to_string()
    } else if (today - date).num_days() == 1 {
        format!("Yesterday {}", record.started.format("%H:%M"))
    } else {
        record.started.format("%b %-d, %H:%M").to_string()
    }
}

fn describe(record: &CallRecord) -> (&'static str, u32, String) {
    match (record.direction, record.answered) {
        (Direction::Outgoing, true) => {
            ("arrow-up-right", ACCENT, format!("Outgoing · {}", format_duration(record.duration_secs)))
        }
        (Direction::Outgoing, false) => ("arrow-up-right", TEXT_FAINT, "Outgoing · no answer".into()),
        (Direction::Incoming, true) => {
            ("arrow-down-left", GREEN, format!("Incoming · {}", format_duration(record.duration_secs)))
        }
        (Direction::Incoming, false) => ("arrow-down-left", RED, "Missed".into()),
    }
}

impl PhoneApp {
    pub(super) fn render_recents(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.history.entries.is_empty();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(28.))
                    .pt(px(24.))
                    .pb(px(14.))
                    .flex()
                    .items_center()
                    .child(div().flex_1().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child("Recents"))
                    .when(!empty, |el| {
                        el.child(button("clear-history", "Clear", Some("trash"), ButtonKind::Neutral).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.history.clear();
                                cx.notify();
                            },
                        )))
                    }),
            )
            .when(empty, |el| {
                el.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(10.))
                        .child(icon("clock", 34., hex(BORDER_STRONG)))
                        .child(div().text_size(px(15.)).text_color(hex(TEXT_MUTED)).child("No calls yet"))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(hex(TEXT_FAINT))
                                .child("Calls you place and receive will be listed here."),
                        ),
                )
            })
            .when(!empty, |el| {
                el.child(div().id("recents-list").flex_1().min_h(px(0.)).overflow_y_scroll().px(px(16.)).pb(px(16.)).children(
                    self.history.entries.iter().enumerate().map(|(i, record)| {
                        let (icon_name, color, detail) = describe(record);
                        let number = record.number.clone();
                        let missed = record.direction == Direction::Incoming && !record.answered;
                        div()
                            .id(("recent", i))
                            .group("recent")
                            .h(px(58.))
                            .px(px(12.))
                            .rounded(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(14.))
                            .cursor_pointer()
                            .hover(|s| s.bg(hex(PANEL)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.dial = number.clone();
                                this.set_view(View::Keypad, cx);
                            }))
                            .child(
                                div()
                                    .size(px(34.))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(hex(PANEL_HOVER))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(icon_name, 16., hex(color))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hex(if missed { RED_HOVER } else { TEXT }))
                                            .child(if record.number.is_empty() {
                                                "Unknown number".to_string()
                                            } else {
                                                pretty_number(&record.number)
                                            }),
                                    )
                                    .child(div().text_size(px(12.)).text_color(hex(TEXT_FAINT)).child(format!(
                                        "{} · {}",
                                        detail,
                                        record.device.name()
                                    ))),
                            )
                            .child(div().text_size(px(12.)).text_color(hex(TEXT_FAINT)).child(when(record)))
                            .child(
                                div()
                                    .size(px(30.))
                                    .flex_none()
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .invisible()
                                    .group_hover("recent", |s| s.visible().bg(hexa(GREEN_SOFT)))
                                    .child(icon("phone", 14., hex(GREEN))),
                            )
                    }),
                ))
            })
    }
}
