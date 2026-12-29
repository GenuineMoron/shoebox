//! A neutral grey room, so the photos are the only colour in it. The one accent is the red grease
//! pencil picture editors use to mark up contact sheets: it marks what's selected and what to press.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, rgb};

pub const PENCIL: u32 = 0xff5a3c;

pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    let c = |hex: u32| -> Hsla { rgb(hex).into() };
    Theme::update(cx, |theme| {
        let colors = &mut theme.colors;
        colors.background = c(0x1e1e1e);
        colors.foreground = c(0xececec);
        colors.muted = c(0x2a2a2a);
        colors.muted_foreground = c(0xa3a3a3);
        colors.border = c(0x333333);
        colors.input = c(0x454545);
        colors.ring = c(PENCIL);
        colors.caret = c(PENCIL);
        colors.selection = c(0x7a2f22);
        colors.sidebar = c(0x171717);
        colors.sidebar_foreground = c(0xececec);
        colors.sidebar_border = c(0x2b2b2b);
        colors.sidebar_accent = c(0x2c2c2c);
        colors.sidebar_accent_foreground = c(0xffffff);
        colors.title_bar = c(0x171717);
        colors.title_bar_border = c(0x2b2b2b);
        colors.secondary = c(0x2e2e2e);
        colors.secondary_hover = c(0x383838);
        colors.secondary_active = c(0x424242);
        colors.secondary_foreground = c(0xececec);
        colors.accent = c(0x333333);
        colors.accent_foreground = c(0xffffff);
        colors.primary = c(0xd23b26);
        colors.primary_hover = c(0xe0472f);
        colors.primary_active = c(0xb93220);
        colors.primary_foreground = c(0xffffff);
        colors.button_primary = c(0xd23b26);
        colors.button_primary_hover = c(0xe0472f);
        colors.button_primary_active = c(0xb93220);
        colors.button_primary_foreground = c(0xffffff);
        colors.warning = c(0xf0b429);
        colors.success = c(0x6cc08b);
    });
}
