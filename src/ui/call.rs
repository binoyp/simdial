//! The screen shown while a call is being set up, ringing or connected.

use super::dialer::pretty_number;
use super::theme::*;
use super::widgets::{icon, meter, round_button};
use super::PhoneApp;
use crate::modem::{CallInfo, CallState, DeviceKind, Direction};
use gpui::{div, ease_in_out, prelude::*, px, Animation, AnimationExt as _, Context, FontWeight};
use std::time::Duration;

pub fn format_duration(seconds: u64) -> String {
    if seconds >= 3600 {
        format!("{}:{:02}:{:02}", seconds / 3600, (seconds / 60) % 60, seconds % 60)
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

/// A short description of where the call stands, such as "Ringing" or "02:15".
pub fn state_text(call: &CallInfo) -> String {
    match call.state {
        CallState::Dialing => "Calling".into(),
        CallState::Ringing => "Ringing".into(),
        CallState::Incoming => "Incoming call".into(),
        CallState::Held => "On hold".into(),
        CallState::Active => format_duration(call.connected_at.map(|t| t.elapsed().as_secs()).unwrap_or(0)),
    }
}

impl PhoneApp {
    pub(super) fn render_call(&self, kind: DeviceKind, cx: &mut Context<Self>) -> impl IntoElement {
        let device = self.device(kind);
        let Some(call) = device.call.clone() else { return div() };
        let incoming = call.state == CallState::Incoming;
        let active = call.state == CallState::Active;
        let waiting = matches!(call.state, CallState::Dialing | CallState::Ringing | CallState::Incoming);
        let tint = if incoming { GREEN } else { ACCENT };
        let number = if call.number.is_empty() { "Unknown number".to_string() } else { pretty_number(&call.number) };
        let (rx_level, tx_level) = device.handle.audio.levels();

        let avatar = div()
            .size(px(104.))
            .rounded_full()
            .bg(hexa(if incoming { GREEN_SOFT } else { ACCENT_SOFT }))
            .flex()
            .items_center()
            .justify_center()
            .child(icon("phone", 40., hex(tint)));

        // The tone keypad needs the room the avatar and meters would take.
        let compact = active && self.show_dtmf;

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(if compact { 14. } else { 22. }))
            .when(!compact, |el| {
                el.child(
                    // The ring pulses while waiting for the call to connect.
                    div()
                        .size(px(140.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .relative()
                        .when(waiting, |el| {
                            el.child(div().absolute().inset_0().rounded_full().border_2().border_color(hex(tint)).with_animation(
                                "pulse",
                                Animation::new(Duration::from_millis(1400)).repeat().with_easing(ease_in_out),
                                |el, t| el.opacity(0.55 * (1. - t)),
                            ))
                        })
                        .child(avatar),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .child(div().text_size(px(30.)).font_weight(FontWeight::MEDIUM).child(number))
                    .child(
                        div()
                            .text_size(px(if active { 20. } else { 16. }))
                            .text_color(hex(if active { GREEN } else { TEXT_MUTED }))
                            .font_weight(FontWeight::MEDIUM)
                            .child(state_text(&call)),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .px(px(12.))
                            .py(px(4.))
                            .rounded_full()
                            .bg(hex(PANEL))
                            .text_size(px(12.))
                            .text_color(hex(TEXT_MUTED))
                            .child(format!(
                                "{} · {}",
                                kind.name(),
                                if call.direction == Direction::Incoming { "incoming" } else { "outgoing" }
                            )),
                    ),
            )
            .when(active && !compact && kind == DeviceKind::Sim7600, |el| {
                el.child(
                    div()
                        .w(px(300.))
                        .p(px(14.))
                        .rounded(px(12.))
                        .bg(hex(PANEL))
                        .border_1()
                        .border_color(hex(BORDER))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(level_row("volume", "Them", rx_level, ACCENT))
                        .child(level_row(
                            if call.muted { "mic-off" } else { "mic" },
                            if call.muted { "Muted" } else { "You" },
                            tx_level,
                            if call.muted { TEXT_FAINT } else { GREEN },
                        )),
                )
            })
            .when(active && !compact && kind == DeviceKind::A6, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.))
                        .text_color(hex(TEXT_FAINT))
                        .child(icon("headphones", 14., hex(TEXT_FAINT)))
                        .child(kind.audio_path()),
                )
            })
            .when(active && self.show_dtmf, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .h(px(22.))
                                .text_size(px(17.))
                                .font_family(self.mono_font.clone())
                                .text_color(hex(TEXT_MUTED))
                                .child(
                                    self.dtmf.chars().rev().take(24).collect::<Vec<_>>().into_iter().rev().collect::<String>(),
                                ),
                        )
                        .child(self.render_keys("dtmf", 52., cx, move |this, c, cx| this.send_dtmf(kind, c, cx))),
                )
            })
            .child(if incoming {
                div()
                    .flex()
                    .gap(px(56.))
                    .child(labelled(
                        round_button("decline", "hangup", 68., hex(RED), hex(RED_HOVER), hex(0xffffff))
                            .on_click(cx.listener(move |this, _, _, cx| this.hang_up(kind, cx))),
                        "Decline",
                    ))
                    .child(labelled(
                        round_button("answer", "phone", 68., hex(GREEN), hex(GREEN_HOVER), hex(0xffffff))
                            .on_click(cx.listener(move |this, _, _, cx| this.answer(kind, cx))),
                        "Answer",
                    ))
            } else {
                div()
                    .flex()
                    .items_start()
                    .gap(px(34.))
                    .when(active, |el| {
                        el.child(labelled(
                            round_button(
                                "mute",
                                if call.muted { "mic-off" } else { "mic" },
                                56.,
                                hex(if call.muted { TEXT } else { PANEL_HOVER }),
                                hex(if call.muted { 0xffffff } else { PANEL_ACTIVE }),
                                hex(if call.muted { BG } else { TEXT }),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_mute(kind, cx))),
                            if call.muted { "Unmute" } else { "Mute" },
                        ))
                    })
                    .child(labelled(
                        round_button("hangup", "hangup", 68., hex(RED), hex(RED_HOVER), hex(0xffffff))
                            .on_click(cx.listener(move |this, _, _, cx| this.hang_up(kind, cx))),
                        if active { "End" } else { "Cancel" },
                    ))
                    .when(active, |el| {
                        el.child(labelled(
                            round_button(
                                "dtmf-toggle",
                                "keypad",
                                56.,
                                hex(if self.show_dtmf { TEXT } else { PANEL_HOVER }),
                                hex(if self.show_dtmf { 0xffffff } else { PANEL_ACTIVE }),
                                hex(if self.show_dtmf { BG } else { TEXT }),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_dtmf = !this.show_dtmf;
                                cx.notify();
                            })),
                            "Keypad",
                        ))
                    })
            })
            .child(div().h(px(16.)).text_size(px(12.)).text_color(hex(TEXT_FAINT)).child(if incoming {
                "Enter to answer  ·  Esc to decline"
            } else if active {
                "M to mute  ·  digits send tones  ·  Esc to end"
            } else {
                "Esc to cancel"
            }))
    }
}

fn labelled(button: impl IntoElement, label: &'static str) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .child(button)
        .child(div().text_size(px(12.)).text_color(hex(TEXT_MUTED)).child(label))
}

fn level_row(icon_name: &'static str, label: &'static str, level: f32, color: u32) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(icon(icon_name, 14., hex(TEXT_MUTED)))
        .child(div().w(px(44.)).text_size(px(12.)).text_color(hex(TEXT_MUTED)).child(label))
        .child(div().flex_1().child(meter(level, color)))
}

#[cfg(test)]
mod tests {
    use super::format_duration;

    #[test]
    fn durations() {
        assert_eq!(format_duration(5), "00:05");
        assert_eq!(format_duration(125), "02:05");
        assert_eq!(format_duration(3725), "1:02:05");
    }
}
