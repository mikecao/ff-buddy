#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod media;

use std::borrow::Cow;

use app::FfBuddy;
use gpui::{
    AppContext as _, Application, Bounds, Pixels, TitlebarOptions, WindowBounds, WindowOptions, px,
    size,
};
use gpui_component::{Root, Theme, ThemeMode};

const APP_NAME: &str = env!("CARGO_PKG_NAME");
const FONT_SIZE: Pixels = px(12.0);
const JETBRAINS_MONO: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/jetbrains-mono/JetBrainsMono-SemiBold.ttf"),
    include_bytes!("../assets/fonts/jetbrains-mono/JetBrainsMono-Bold.ttf"),
];

fn main() {
    Application::new().run(|cx| {
        gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let theme = Theme::global_mut(cx);
        theme.font_size = FONT_SIZE;
        theme.mono_font_size = FONT_SIZE;
        match cx
            .text_system()
            .add_fonts(JETBRAINS_MONO.into_iter().map(Cow::Borrowed).collect())
        {
            Ok(()) => {
                let theme = Theme::global_mut(cx);
                theme.font_family = "JetBrains Mono".into();
                theme.mono_font_family = theme.font_family.clone();
            }
            Err(error) => eprintln!("Could not load JetBrains Mono: {error:#}"),
        }
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1060.0), px(720.0)), cx);
        let result = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(820.0), px(580.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some(APP_NAME.into()),
                    ..Default::default()
                }),
                app_id: Some(APP_NAME.to_owned()),
                ..Default::default()
            },
            |window, cx| {
                #[cfg(windows)]
                set_dark_titlebar(window);
                let view = cx.new(|cx| FfBuddy::new(window, cx));
                let weak = view.downgrade();
                window.on_window_should_close(cx, move |_, cx| {
                    weak.update(cx, FfBuddy::can_close).unwrap_or(true)
                });
                cx.new(|cx| Root::new(view, window, cx))
            },
        );
        if let Err(error) = result {
            eprintln!("Could not open {APP_NAME}: {error:#}");
            cx.quit();
        }
        cx.activate(true);
    });
}

#[cfg(windows)]
fn set_dark_titlebar(window: &gpui::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Dwm::{
            DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
            DwmSetWindowAttribute,
        },
    };

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(handle.hwnd.get() as *mut _);
    // DWM expects the color bytes in COLORREF order (0x00BBGGRR).
    let attributes = [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, 1u32),
        (DWMWA_CAPTION_COLOR, app::BACKGROUND.swap_bytes() >> 8),
        (DWMWA_TEXT_COLOR, app::TEXT.swap_bytes() >> 8),
    ];
    for (attribute, value) in attributes {
        // The HWND belongs to the live GPUI window, and each attribute takes a 32-bit value.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                (&raw const value).cast(),
                size_of::<u32>() as u32,
            )
        };
    }
}
