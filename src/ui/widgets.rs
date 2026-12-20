//! Small reusable pieces of the interface.

use super::theme::*;
use gpui::{div, prelude::*, px, svg, Div, FontWeight, Hsla, Stateful, Svg};

pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    svg().path(format!("icons/{name}.svg")).size(px(size)).flex_none().text_color(color)
}

/// Four bars of rising height; `bars` of them are lit.
pub fn signal_bars(bars: u8, height: f32) -> Div {
    div().flex().items_end().gap(px(2.)).h(px(height)).flex_none().children((0..4u8).map(move |i| {
        let lit = i < bars;
        div().w(px(4.)).h(px(height * (i as f32 + 1.) / 4.)).rounded(px(1.5)).bg(hex(if lit { GREEN } else { BORDER_STRONG }))
    }))
}

#[derive(Clone, Copy, PartialEq)]
pub enum ButtonKind {
    Primary,
    Neutral,
    Danger,
}

/// A text button with an optional icon. Attach `on_click` to the result.
pub fn button(id: impl Into<gpui::ElementId>, label: &str, icon_name: Option<&str>, kind: ButtonKind) -> Stateful<Div> {
    let (bg, bg_hover, fg) = match kind {
        ButtonKind::Primary => (hex(ACCENT), hex(0x7aa2ff), hex(0xffffff)),
        ButtonKind::Neutral => (hex(PANEL_HOVER), hex(PANEL_ACTIVE), hex(TEXT)),
        ButtonKind::Danger => (hexa(RED_SOFT), hexa(0xe5484d40), hex(RED_HOVER)),
    };
    div()
        .id(id)
        .h(px(32.))
        .px(px(12.))
        .rounded(px(8.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(7.))
        .cursor_pointer()
        .bg(bg)
        .text_color(fg)
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .hover(move |s| s.bg(bg_hover))
        .when_some(icon_name, |el, name| el.child(icon(name, 14., fg)))
        .child(label.to_string())
}

/// A round button that holds only an icon.
pub fn round_button(
    id: impl Into<gpui::ElementId>,
    icon_name: &str,
    size: f32,
    bg: Hsla,
    bg_hover: Hsla,
    fg: Hsla,
) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(size))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .bg(bg)
        .hover(move |s| s.bg(bg_hover))
        .child(icon(icon_name, size * 0.4, fg))
}

/// An on/off switch. Attach `on_click` to the result.
pub fn toggle(id: impl Into<gpui::ElementId>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(40.))
        .h(px(22.))
        .flex_none()
        .rounded_full()
        .p(px(2.))
        .flex()
        .cursor_pointer()
        .bg(hex(if on { GREEN } else { BORDER_STRONG }))
        .when(on, |el| el.justify_end())
        .child(div().size(px(18.)).rounded_full().bg(hex(0xffffff)))
}

/// A titled card that groups related settings.
pub fn card(title: &str, description: Option<&str>) -> Div {
    div().rounded(px(14.)).bg(hex(PANEL)).border_1().border_color(hex(BORDER)).flex().flex_col().child(
        div()
            .px(px(18.))
            .pt(px(16.))
            .pb(px(10.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
            .when_some(description, |el, text| {
                el.child(
                    div().pt(px(3.)).text_size(px(12.)).line_height(px(17.)).text_color(hex(TEXT_MUTED)).child(text.to_string()),
                )
            }),
    )
}

/// One setting: a label and explanation on the left, the control on the right.
pub fn setting_row(label: &str, help: &str, control: impl IntoElement) -> Div {
    div()
        .px(px(18.))
        .py(px(11.))
        .border_t_1()
        .border_color(hex(BORDER))
        .flex()
        .items_center()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(label.to_string()))
                .when(!help.is_empty(), |el| {
                    el.child(
                        div()
                            .pt(px(2.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(hex(TEXT_FAINT))
                            .child(help.to_string()),
                    )
                }),
        )
        .child(div().flex_none().child(control))
}

/// A read-only fact in a settings card.
pub fn info_row(label: &str, value: String) -> Div {
    div()
        .px(px(18.))
        .py(px(9.))
        .border_t_1()
        .border_color(hex(BORDER))
        .flex()
        .items_center()
        .gap(px(16.))
        .child(div().w(px(150.)).flex_none().text_size(px(13.)).text_color(hex(TEXT_MUTED)).child(label.to_string()))
        .child(div().flex_1().min_w(px(0.)).truncate().text_size(px(13.)).child(value))
}

/// A horizontal level meter, `level` from 0 to 1.
pub fn meter(level: f32, color: u32) -> Div {
    let level = level.clamp(0., 1.);
    div()
        .h(px(6.))
        .w_full()
        .rounded_full()
        .bg(hex(BORDER))
        .overflow_hidden()
        .child(div().h_full().w(gpui::relative(level.sqrt())).rounded_full().bg(hex(color)))
}
