//! Icons compiled into the binary. They are Feather icons (MIT licence), plus a
//! keypad glyph drawn for this app.

use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

const ICONS: &[(&str, &[u8])] = &[
    ("icons/alert.svg", include_bytes!("../assets/icons/alert.svg")),
    ("icons/arrow-down-left.svg", include_bytes!("../assets/icons/arrow-down-left.svg")),
    ("icons/arrow-up-right.svg", include_bytes!("../assets/icons/arrow-up-right.svg")),
    ("icons/backspace.svg", include_bytes!("../assets/icons/backspace.svg")),
    ("icons/check.svg", include_bytes!("../assets/icons/check.svg")),
    ("icons/chevron-down.svg", include_bytes!("../assets/icons/chevron-down.svg")),
    ("icons/clock.svg", include_bytes!("../assets/icons/clock.svg")),
    ("icons/hangup.svg", include_bytes!("../assets/icons/hangup.svg")),
    ("icons/headphones.svg", include_bytes!("../assets/icons/headphones.svg")),
    ("icons/keypad.svg", include_bytes!("../assets/icons/keypad.svg")),
    ("icons/mic.svg", include_bytes!("../assets/icons/mic.svg")),
    ("icons/mic-off.svg", include_bytes!("../assets/icons/mic-off.svg")),
    ("icons/phone.svg", include_bytes!("../assets/icons/phone.svg")),
    ("icons/plus.svg", include_bytes!("../assets/icons/plus.svg")),
    ("icons/refresh.svg", include_bytes!("../assets/icons/refresh.svg")),
    ("icons/send.svg", include_bytes!("../assets/icons/send.svg")),
    ("icons/sliders.svg", include_bytes!("../assets/icons/sliders.svg")),
    ("icons/terminal.svg", include_bytes!("../assets/icons/terminal.svg")),
    ("icons/trash.svg", include_bytes!("../assets/icons/trash.svg")),
    ("icons/volume.svg", include_bytes!("../assets/icons/volume.svg")),
    ("icons/x.svg", include_bytes!("../assets/icons/x.svg")),
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS.iter().filter(|(name, _)| name.starts_with(path)).map(|(name, _)| SharedString::from(*name)).collect())
    }
}
