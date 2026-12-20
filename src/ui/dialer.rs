//! The keypad screen.

use super::theme::*;
use super::widgets::{icon, round_button};
use super::PhoneApp;
use gpui::{div, prelude::*, px, Context, FontWeight};

pub const KEYS: [(char, &str); 12] = [
    ('1', ""),
    ('2', "ABC"),
    ('3', "DEF"),
    ('4', "GHI"),
    ('5', "JKL"),
    ('6', "MNO"),
    ('7', "PQRS"),
    ('8', "TUV"),
    ('9', "WXYZ"),
    ('*', ""),
    ('0', "+"),
    ('#', ""),
];

/// Groups digits loosely so long numbers are easier to read; it never changes what is dialled.
pub fn pretty_number(number: &str) -> String {
    let (prefix, rest) = match number.strip_prefix('+') {
        Some(rest) => ("+", rest),
        None => ("", number),
    };
    if rest.len() < 7 || !rest.chars().all(|c| c.is_ascii_digit()) {
        return number.to_string();
    }
    // Split off a trailing 5+5 block, which reads well for most mobile numbers.
    let (head, tail) = rest.split_at(rest.len().saturating_sub(10));
    let mut out = String::from(prefix);
    out.push_str(head);
    if !head.is_empty() {
        out.push(' ');
    }
    let (a, b) = tail.split_at(tail.len() / 2);
    out.push_str(a);
    out.push(' ');
    out.push_str(b);
    out
}

impl PhoneApp {
    /// A 3x4 grid of round keys. `on_key` receives the pressed character.
    pub(super) fn render_keys(
        &self,
        id_prefix: &'static str,
        key_size: f32,
        cx: &mut Context<Self>,
        on_key: impl Fn(&mut Self, char, &mut Context<Self>) + Clone + 'static,
    ) -> impl IntoElement {
        div().flex().flex_col().gap(px(key_size * 0.2)).children(KEYS.chunks(3).enumerate().map(|(row, keys)| {
            div().flex().gap(px(key_size * 0.3)).children(keys.iter().enumerate().map(|(col, &(digit, letters))| {
                let on_key = on_key.clone();
                div()
                    .id((id_prefix, row * 3 + col))
                    .size(px(key_size))
                    .rounded_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(hex(PANEL))
                    .border_1()
                    .border_color(hex(BORDER))
                    .hover(|s| s.bg(hex(PANEL_HOVER)).border_color(hex(BORDER_STRONG)))
                    .active(|s| s.bg(hex(PANEL_ACTIVE)))
                    .on_click(cx.listener(move |this, _, _, cx| on_key(this, digit, cx)))
                    .child(
                        div()
                            .text_size(px(key_size * 0.36))
                            .line_height(px(key_size * 0.42))
                            .font_weight(FontWeight::MEDIUM)
                            .child(digit.to_string()),
                    )
                    .when(!letters.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(key_size * 0.14))
                                .line_height(px(key_size * 0.18))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(hex(TEXT_FAINT))
                                .child(letters),
                        )
                    })
            }))
        }))
    }

    pub(super) fn render_dialer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let device = self.current();
        let blocked = self.cannot_call_reason();
        let has_number = !self.dial.is_empty();
        let shown = pretty_number(&self.dial);
        let number_size = match shown.len() {
            0..=14 => 40.,
            15..=19 => 32.,
            20..=26 => 25.,
            _ => 20.,
        };
        let can_call = blocked.is_none();
        let last_number = self.history.entries.first().map(|e| e.number.clone());

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(26.))
            .child(
                div()
                    .w(px(360.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .h(px(54.))
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(if has_number { number_size } else { 22. }))
                            .font_weight(if has_number { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                            .text_color(hex(if has_number { TEXT } else { TEXT_FAINT }))
                            .child(if has_number { shown } else { "Enter a number".to_string() }),
                    )
                    .child(match &blocked {
                        Some(reason) => div()
                            .px(px(12.))
                            .py(px(5.))
                            .rounded_full()
                            .bg(hexa(AMBER_SOFT))
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .text_size(px(12.))
                            .text_color(hex(AMBER))
                            .child(icon("alert", 13., hex(AMBER)))
                            .child(format!("{}: {}", device.kind.name(), reason)),
                        None => div()
                            .px(px(12.))
                            .py(px(5.))
                            .rounded_full()
                            .bg(hex(PANEL))
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .text_size(px(12.))
                            .text_color(hex(TEXT_MUTED))
                            .child(div().size(px(7.)).rounded_full().bg(hex(GREEN)))
                            .child(format!("Calling with {} · {}", device.kind.name(), device.status.summary())),
                    }),
            )
            .child(self.render_keys("key", 76., cx, |this, c, cx| this.push_digit(c, cx)))
            .child(
                div()
                    .w(px(76. * 3. + 76. * 0.3 * 2.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        // "+" for international numbers, which the keyboard can also type.
                        div()
                            .id("plus")
                            .size(px(56.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(hex(TEXT_MUTED))
                            .hover(|s| s.bg(hex(PANEL_HOVER)).text_color(hex(TEXT)))
                            .when(has_number, |el| el.opacity(0.35))
                            .on_click(cx.listener(|this, _, _, cx| this.push_digit('+', cx)))
                            .child(icon("plus", 20., hex(TEXT_MUTED))),
                    )
                    .child(
                        round_button(
                            "call",
                            "phone",
                            72.,
                            hex(if can_call { GREEN } else { BORDER_STRONG }),
                            hex(if can_call { GREEN_HOVER } else { BORDER_STRONG }),
                            hex(0xffffff),
                        )
                        .when(can_call, |el| el.shadow_lg())
                        .on_click(cx.listener(|this, _, _, cx| this.place_call(cx))),
                    )
                    .child(div().id("backspace").size(px(56.)).rounded_full().flex().items_center().justify_center().when(
                        has_number,
                        |el| {
                            el.cursor_pointer()
                                .hover(|s| s.bg(hex(PANEL_HOVER)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dial.pop();
                                    cx.notify();
                                }))
                                .child(icon("backspace", 22., hex(TEXT_MUTED)))
                        },
                    )),
            )
            .child(div().h(px(18.)).text_size(px(12.)).text_color(hex(TEXT_FAINT)).child(match (has_number, last_number) {
                (true, _) => "Enter to call  ·  Esc to clear".to_string(),
                (false, Some(last)) => format!("Type a number, or press the call button to redial {}", pretty_number(&last)),
                (false, None) => "Type on the keyboard or paste a number with Ctrl V".to_string(),
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::pretty_number;

    #[test]
    fn groups_long_numbers() {
        assert_eq!(pretty_number("+15550100123"), "+1 55501 00123");
        assert_eq!(pretty_number("5550100123"), "55501 00123");
    }

    #[test]
    fn leaves_short_and_special_numbers_alone() {
        assert_eq!(pretty_number("199"), "199");
        assert_eq!(pretty_number("*123#"), "*123#");
    }
}
