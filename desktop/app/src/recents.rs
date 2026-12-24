//! The folders opened before, which the start window lists: kept from one run to the next as folders open.

use std::{
    io,
    path::{Path, PathBuf},
};

use delurio_desktop_source::{Place, Recents, RecentsFile, Row};
use gpui_kit::{App, AppContext as _, BorrowAppContext as _, Global};

use crate::instance;

/// The app's list, and the file that keeps it once it has one.
#[derive(Default)]
pub(crate) struct Known {
    recents: Recents,
    file: Option<RecentsFile>,
    /// Grows with every change.
    turn: u64,
}

impl Global for Known {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Known::default());
    // a folder opened just now may not be written yet
    cx.on_app_quit(|cx| {
        let Known { recents, file, turn } = cx.global::<Known>();
        if let Some(file) = file {
            // one that cannot be written is not in the list next time
            let _ = file.save(recents, *turn);
        }
        async {}
    })
    .detach();
}

/// Where this person's list is, by the environment.
#[must_use]
pub fn place() -> Option<PathBuf> {
    instance::state_folder().map(|folder| folder.join("recent.json"))
}

/// Takes the list from this file, and keeps it there from now on. Without it the list lasts until the app ends.
///
/// # Errors
///
/// [`RecentsFile::open`]'s.
pub fn keep_in(path: PathBuf, cx: &mut App) -> io::Result<()> {
    let (file, recents) = RecentsFile::open(path)?;
    cx.set_global(Known { recents, file: Some(file), turn: 0 });
    Ok(())
}

pub(crate) fn rows(cx: &App) -> Vec<Row> {
    cx.global::<Known>().recents.rows()
}

/// Puts a folder that opened first.
pub(crate) fn add(place: &Place, cx: &mut App) {
    change(cx, |recents| {
        recents.add(place);
        true
    });
    look(1, cx);
}

/// Takes a folder off the list.
pub(crate) fn remove(path: &Path, cx: &mut App) {
    change(cx, |recents| {
        recents.remove(path);
        true
    });
}

/// Asks git again about every folder of the list. What it says comes to whoever observes [`Known`].
pub(crate) fn look_again(cx: &mut App) {
    look(usize::MAX, cx);
}

fn look(newest: usize, cx: &mut App) {
    let recents = cx.global::<Known>().recents.clone();
    let looked = cx.background_spawn(async move { recents.look(newest) });
    cx.spawn(async move |cx| {
        let looked = looked.await;
        cx.update(|cx| change(cx, |recents| recents.take(looked)));
    })
    .detach();
}

/// Changes the list and writes it. `change` says whether it did.
fn change(cx: &mut App, change: impl FnOnce(&mut Recents) -> bool) {
    let mut recents = cx.global::<Known>().recents.clone();
    if !change(&mut recents) {
        return;
    }
    let write = cx.update_global::<Known, _>(|known, _| {
        known.recents = recents.clone();
        known.turn += 1;
        known.file.clone().map(|file| (file, known.turn))
    });
    if let Some((file, turn)) = write {
        // the next change writes it all again, and so does the app's end
        cx.background_spawn(async move { file.save(&recents, turn) }).detach();
    }
}
