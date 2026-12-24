//! Keeps the edits not saved in the journal as they are made, and brings them back when their folder opens again. So
//! quitting asks nothing, and a crash loses nothing.

use std::{
    io,
    path::PathBuf,
    time::{Duration, SystemTime},
};

use delurio_desktop_source::{Edits, Journal, Place};
use gpui_kit::{App, AppContext as _, BorrowAppContext as _, Entity, Global, SharedString, Task};
use jiff::{Timestamp, tz::TimeZone};

use crate::{
    instance,
    panels::{FilePanel, Unkept},
    window::MainView,
};

/// The app's journal, once it has one.
#[derive(Default)]
struct Kept(Option<Journal>);

impl Global for Kept {}

/// How long the app waits for the disk before it takes edits for not kept.
const PATIENCE: Duration = Duration::from_secs(5);

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Kept::default());
    // the system may end the app without the Quit command
    cx.on_app_quit(|cx| {
        settle(cx);
        async {}
    })
    .detach();
}

/// Where this person's journal is, by the environment.
#[must_use]
pub fn place() -> Option<PathBuf> {
    instance::state_folder().map(|folder| folder.join("journal"))
}

/// Keeps edits in this folder from now on. Without it none are kept, and quitting asks about them.
///
/// # Errors
///
/// The system's error when the folder cannot be made.
pub fn keep_in(folder: PathBuf, cx: &mut App) -> io::Result<()> {
    let journal = Journal::open(folder)?;
    cx.update_global::<Kept, _>(|kept, _| kept.0 = Some(journal));
    Ok(())
}

fn journal(cx: &App) -> Option<&Journal> {
    cx.global::<Kept>().0.as_ref()
}

/// Has the journal hold the file's edits as they are now, or nothing when it has none.
pub(crate) fn follow(folder: Option<&Place>, file: &Entity<FilePanel>, cx: &mut App) {
    let (Some(folder), Some(journal)) = (folder, journal(cx).cloned()) else { return };
    let Some(unkept) = file.update(cx, |file, cx| file.take_unkept(cx)) else { return };
    let path = file.read(cx).path();
    match unkept {
        Unkept::Edits(known, text) => {
            journal.keep(folder, path, Edits { known, text: text.as_ref().into(), at: SystemTime::now() });
        }
        Unkept::NoEdits => journal.forget(folder, path),
    }
}

/// Lets go of edits that the person drops.
pub(crate) fn forget(view: &Entity<MainView>, file: &Entity<FilePanel>, cx: &App) {
    if let (Some(folder), Some(journal)) = (view.read(cx).folder(), journal(cx)) {
        journal.forget(folder, file.read(cx).path());
    }
}

/// Waits until the journal has written what it was given.
pub(crate) fn settle(cx: &App) {
    if let Some(journal) = journal(cx) {
        // what is not written by then is not held, and is asked about
        journal.settle(PATIENCE);
    }
}

/// Whether the journal holds the file's edits.
pub(crate) fn holds(folder: Option<&Place>, file: &str, cx: &App) -> bool {
    folder.zip(journal(cx)).is_some_and(|(folder, journal)| journal.is_settled(folder, file))
}

/// The edits kept of a folder's files, the one last edited at the end.
pub(crate) fn kept(folder: Option<&Place>, cx: &App) -> Task<Vec<(String, Edits)>> {
    let (Some(folder), Some(journal)) = (folder.cloned(), journal(cx).cloned()) else {
        return Task::ready(Vec::new());
    };
    cx.background_spawn(async move {
        // the folder's window may have closed just now, its edits dropped
        journal.settle(PATIENCE);
        // a journal that cannot be read has nothing to bring back
        journal.kept(&folder).unwrap_or_default()
    })
}

/// F(desktop.local.edit) `restored`: what the window says of edits that came back.
pub(crate) fn restored(at: SystemTime) -> SharedString {
    let at = Timestamp::try_from(at).unwrap_or_default().to_zoned_datetime(TimeZone::system());
    let at = at.strftime("%B %-d, %Y, %H:%M");
    format!("Your edits that weren't saved on {at} are back. They aren't saved yet.").into()
}
