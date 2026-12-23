//! The desktop editor's binary: it opens the window and runs until the window closes.

use std::process::ExitCode;
use std::sync::OnceLock;

fn main() -> ExitCode {
    // GPUI's `run` returns nothing, so why the window did not open is kept here until it ends
    static FAILED: OnceLock<anyhow::Error> = OnceLock::new();

    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| {
        delurio_desktop::init(cx);
        let opened = delurio_desktop::window::open(cx);
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                FAILED.get_or_init(|| error.context("the window did not open"));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });

    match FAILED.get() {
        None => ExitCode::SUCCESS,
        Some(error) => {
            use std::io::Write as _;
            // with stderr closed there is nobody left to tell; the exit code still says it
            let _ = writeln!(std::io::stderr(), "delurio-desktop: {error:#}");
            ExitCode::FAILURE
        }
    }
}
