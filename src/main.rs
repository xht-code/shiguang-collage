mod app;
mod frames;
mod model;
mod native_print;
mod paint;
#[cfg(any(not(target_os = "macos"), test))]
mod pdf;
mod print;
mod ui;
mod zip;

use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

use app::CollageApp;
use ui::{ACCENT, ACCENT_DEEP, ACCENT_SOFT, INK, LINE, MUTED, PAPER};

/// 256px RGBA icon for window/taskbar (X11 uses `WindowOptions::icon`).
fn app_icon_rgba() -> std::sync::Arc<image::RgbaImage> {
    static PNG: &[u8] = include_bytes!("../assets/logo/png/icon-256.png");
    let img = image::load_from_memory(PNG)
        .expect("embedded app icon decodes")
        .to_rgba8();
    std::sync::Arc::new(img)
}

/// Bare `cargo run` binaries have no .app bundle, so macOS shows the generic executable icon
/// in the Dock. Set a runtime application icon from the embedded simplified 256px artwork,
/// which stays legible at Dock sizes.
#[cfg(target_os = "macos")]
fn set_dock_icon() {
    use objc2::{AnyThread as _, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    static PNG: &[u8] = include_bytes!("../assets/logo/png/icon-macos-256.png");
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(PNG);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    unsafe { app.setApplicationIconImage(Some(&image)) };
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx| {
            gpui_kit::init(cx);
            #[cfg(target_os = "macos")]
            set_dock_icon();
            Theme::change(ThemeMode::Light, None, cx);
            Theme::update(cx, |theme| {
                theme.primary = rgb(ACCENT).into();
                theme.primary_hover = rgb(0xb96551).into();
                theme.primary_active = rgb(ACCENT_DEEP).into();
                theme.primary_foreground = rgb(0xfff9f2).into();
                theme.ring = rgb(ACCENT).into();
                theme.background = rgb(PAPER).into();
                theme.foreground = rgb(INK).into();
                theme.border = rgb(LINE).into();
                theme.input = rgb(0xe7dccf).into();
                theme.muted = rgb(0xf3ece3).into();
                theme.muted_foreground = rgb(MUTED).into();
                theme.secondary = rgb(ACCENT_SOFT).into();
                theme.secondary_foreground = rgb(ACCENT_DEEP).into();
                theme.accent = rgb(0xf3eae0).into();
                theme.accent_foreground = rgb(INK).into();
                theme.button_primary = rgb(ACCENT).into();
                theme.button_primary_hover = rgb(0xb96551).into();
                theme.button_primary_active = rgb(ACCENT_DEEP).into();
                theme.button_primary_foreground = rgb(0xfff9f2).into();
                theme.radius = px(8.0);
                theme.radius_lg = px(12.0);
                theme.scrollbar = theme.transparent;
                theme.scrollbar_thumb = rgb(0xc9b3a2).into();
                theme.scrollbar_thumb_hover = rgb(ACCENT).into();
            });
            Theme::set_scrollbar_mode(ScrollbarMode::Scrolling, cx);
            let base = gpui_kit::base::Theme::global_mut(cx);
            let scrollbar = std::mem::take(&mut base.scrollbar);
            let styles = scrollbar
                .styles()
                .clone()
                .thumb(|s| s.width(px(6.)))
                .track_active(|s| s.border_color(hsla(0., 0., 0., 0.)));
            base.scrollbar = scrollbar.with_styles(styles);

            let bounds = Bounds::centered(None, size(px(1360.0), px(872.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1080.0), px(720.0))),
                icon: Some(app_icon_rgba()),
                titlebar: Some(TitlebarOptions {
                    title: Some("拾光拼贴 · Collage Studio".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(18.0), px(24.0))),
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let view = cx.new(|cx| CollageApp::new(window, cx));
                let handle = view.read(cx).focus_handle.clone();
                window.focus(&handle, cx);
                view
            })
            .detach_and_log_err(cx);
        });
}
