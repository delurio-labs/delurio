//! The desktop editor's binary: `delurio-desktop [folder]`. It opens the folder's window and runs until the last window
//! closes; when the app runs already, it has that one open the folder, and ends.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::OnceLock;

use anyhow::Context as _;
use delurio_desktop::instance::{self, Instance};
use delurio_desktop::{folders, journal};
use delurio_desktop_source::Place;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            use std::io::Write as _;
            // with stderr closed there is nobody left to tell; the exit code still says it
            let _ = writeln!(std::io::stderr(), "delurio-desktop: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    // GPUI's `run` returns nothing, so why the window did not open is kept here until it ends
    static FAILED: OnceLock<anyhow::Error> = OnceLock::new();

    let folder = named_folder()?.as_deref().map(Place::of).transpose()?;
    let meeting = instance::meeting_place().context("this account has no home folder")?;
    let requests = match instance::claim(&meeting, folder.as_ref().map(Place::path))? {
        Instance::First(requests) => requests,
        Instance::Told => return Ok(()),
    };

    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| {
        delurio_desktop::init(cx);
        folders::watch(cx);
        // with none, quitting asks about edits that are not saved
        if let Some(place) = journal::place() {
            let _ = journal::keep_in(place, cx);
        }
        let opened = folders::open(folder, cx);
        cx.spawn(async move |cx| match opened.await {
            Ok(_) => cx.update(|cx| folders::serve(requests, cx)),
            Err(error) => {
                FAILED.get_or_init(|| error.context("the window did not open"));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });

    match FAILED.get() {
        None => Ok(()),
        Some(error) => Err(anyhow::anyhow!("{error:#}")),
    }
}

/// The folder named on the command line.
fn named_folder() -> anyhow::Result<Option<PathBuf>> {
    let mut arguments = std::env::args_os().skip(1);
    let folder = arguments.next();
    let is_option = folder.as_ref().is_some_and(|folder| folder.as_encoded_bytes().starts_with(b"-"));
    anyhow::ensure!(!is_option && arguments.next().is_none(), "usage: delurio-desktop [folder]");
    Ok(folder.map(PathBuf::from))
}
