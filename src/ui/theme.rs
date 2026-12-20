//! Colours and a few shared measurements.

use gpui::{rgb, rgba, Hsla};

pub fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

pub fn hexa(value: u32) -> Hsla {
    rgba(value).into()
}

pub const BG: u32 = 0x0e1016;
pub const SIDEBAR: u32 = 0x13161e;
pub const PANEL: u32 = 0x191d27;
pub const PANEL_HOVER: u32 = 0x212634;
pub const PANEL_ACTIVE: u32 = 0x2a3042;
pub const BORDER: u32 = 0x262b3a;
pub const BORDER_STRONG: u32 = 0x394056;

pub const TEXT: u32 = 0xe8ebf2;
pub const TEXT_MUTED: u32 = 0x9aa2b6;
pub const TEXT_FAINT: u32 = 0x626a80;

pub const ACCENT: u32 = 0x5b8cff;
pub const ACCENT_SOFT: u32 = 0x5b8cff26;
pub const GREEN: u32 = 0x2fbf71;
pub const GREEN_HOVER: u32 = 0x3ad482;
pub const GREEN_SOFT: u32 = 0x2fbf7126;
pub const RED: u32 = 0xe5484d;
pub const RED_HOVER: u32 = 0xf2686c;
pub const RED_SOFT: u32 = 0xe5484d26;
pub const AMBER: u32 = 0xf2a93b;
pub const AMBER_SOFT: u32 = 0xf2a93b1f;
