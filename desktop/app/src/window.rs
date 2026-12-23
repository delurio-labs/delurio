//! The editor's window. It is empty for now: the docks, the tabs and the views come into it.

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Task, TitlebarOptions, Window, WindowBounds, WindowOptions,
    base::TestSupportExt as _, div, px, size,
};

/// The app's name: the window's title, and what a screen reader calls the window's content.
pub const NAME: &str = "delurio";

/// The app's id, which a Linux desktop matches the window to its desktop entry by.
const APP_ID: &str = "io.delur.desktop";

/// The window's content.
#[derive(Debug)]
pub struct MainView;

impl Render for MainView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        div().id("main").role(Role::Main).aria_label(NAME).test_support().size_full()
    }
}

/// Opens the editor's window, centred on the main display.
///
/// # Errors
///
/// The task ends with GPUI's error when the platform gives no window: no display, or no usable graphics device.
pub fn open(cx: &mut App) -> Task<anyhow::Result<AnyWindowHandle>> {
    // with no display named, GPUI on Linux starts without one and gives a window nobody can see or close
    if cx.compositor_name() == "headless" {
        return Task::ready(Err(anyhow::anyhow!("there is no display: neither WAYLAND_DISPLAY nor DISPLAY names one")));
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(800.)), cx))),
        titlebar: Some(TitlebarOptions { title: Some(NAME.into()), ..Default::default() }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| MainView));
    cx.spawn(async move |_| opened.await.map(|(window, _)| window))
}
