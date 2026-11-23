//! Application entry point: the window, global keys and theme.

mod completion;
mod math;
mod model;
mod preview;
mod runtime;
mod view;
mod vim;

use std::sync::Arc;

use gpui_kit::component::input::ShowCompletions;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use reqwest_client::ReqwestClient;

use crate::runtime::AppView;

actions!(carmenta, [ToggleVimMode, VimVisualBlock]);

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        // GPUI's default client refuses every request. Remote images need a
        // real one, and the fixture uses them.
        .with_http_client(Arc::new(ReqwestClient::new()))
        .run(|cx| {
            gpui_kit::init(cx);
            // The editor has no default key for this action.
            cx.bind_keys([
                KeyBinding::new("ctrl-space", ShowCompletions, Some("Input")),
                KeyBinding::new("ctrl-alt-v", ToggleVimMode, None),
                // The editor binds ctrl-v to paste. This later binding wins; the
                // handler falls back to a paste outside normal and visual modes.
                KeyBinding::new("ctrl-v", VimVisualBlock, Some("Input")),
            ]);
            install_theme(cx);
            install_scrollbars(cx);

            // The minimum keeps both panes usable; each pane also has its own
            // minimum width inside the split.
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(80.), px(80.)),
                    size(px(1100.), px(720.)),
                ))),
                window_min_size: Some(size(px(640.), px(420.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Carmenta".into()),
                    ..Default::default()
                }),
                app_id: Some("carmenta".into()),
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| AppView::new(window, cx))
            })
            .expect("failed to open window");
        });
}

/// A scrollbar with no track and a round thumb, for both panes.
///
/// The component theme projects its own square radius into the Base layer, so
/// this runs after the theme and replaces the projected scrollbar styles.
fn install_scrollbars(cx: &mut App) {
    use gpui_kit::base::{ScrollbarStyles, Theme as BaseTheme};

    // Read the colours from the component theme before mutating the Base
    // theme; they are two separate globals.
    let colours = Theme::global(cx);
    let thumb = colours.colors.scrollbar_thumb;
    let thumb_hover = colours.colors.scrollbar_thumb_hover;

    let base = BaseTheme::global_mut(cx);
    base.scrollbar = base.scrollbar.clone().with_styles(
        ScrollbarStyles::default()
            // Transparent in every state removes the track completely.
            .track(|style| style.bg(transparent_black()))
            .track_hover(|style| style.bg(transparent_black()))
            .track_active(|style| style.bg(transparent_black()))
            // A huge radius is clamped to half the thumb, giving a pill.
            .thumb(|style| style.bg(thumb).radius(px(9999.)))
            .thumb_hover(|style| style.bg(thumb_hover).radius(px(9999.)))
            .thumb_active(|style| style.bg(thumb_hover).radius(px(9999.))),
    );
}

/// A flat, dark palette with square corners, close to Zed's editor chrome.
///
/// The app is a single fixed theme. Components read these tokens and the Base
/// layer's projection, so changing a colour here reaches the whole window.
fn install_theme(cx: &mut App) {
    // Set the mode first; switching mode can reload a registered theme.
    Theme::update(cx, |theme| {
        theme.mode = ThemeMode::Dark;
    });

    Theme::update(cx, |theme| {
        // Square corners are part of the look. Radius-full elements opt in
        // explicitly where a pill is wanted (scrollbar, resize handle).
        theme.radius = px(0.);
        theme.radius_lg = px(0.);
        theme.window_radius = px(0.);
        theme.shadow = false;
        theme.focus_ring = false;
        theme.font_size = px(14.);
        theme.mono_font_size = px(13.);

        theme.colors.background = rgb(0x1e1e1e).into();
        theme.colors.foreground = rgb(0xd4d4d4).into();
        theme.colors.border = rgb(0x2b2b2b).into();
        theme.colors.muted = rgb(0x262626).into();
        theme.colors.muted_foreground = rgb(0x8a8a8a).into();
        theme.colors.accent = rgb(0x2a2d2e).into();
        theme.colors.accent_foreground = rgb(0xffffff).into();
        theme.colors.caret = rgb(0xd4d4d4).into();
        theme.colors.selection = rgb(0x264f78).into();
        theme.colors.input = rgb(0x1e1e1e).into();
        theme.colors.title_bar = rgb(0x181818).into();
        theme.colors.title_bar_border = rgb(0x2b2b2b).into();
        theme.colors.sidebar = rgb(0x181818).into();
        theme.colors.sidebar_border = rgb(0x2b2b2b).into();
        theme.colors.scrollbar = rgb(0x181818).into();
        theme.colors.scrollbar_thumb = rgb(0x3b3b3b).into();
        theme.colors.scrollbar_thumb_hover = rgb(0x4b4b4b).into();
    });
}
