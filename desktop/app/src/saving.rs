//! Saving files: each is written over what the person last saw of it on disk, and over nothing else.

use delurio_desktop_source::SaveError;
use futures::future::join_all;
use gpui_kit::{App, AppContext as _, Entity, Task};

use crate::{panels::FilePanel, usage, window::MainView, words::words};

/// A file and the window's content it is open in.
pub(crate) type OpenFile = (Entity<MainView>, Entity<FilePanel>);

/// Saves these files, but those being saved already. The task gives the content of the first window that has one not
/// saved; that window says which and why, or asks which text to keep when the file changed on disk.
pub(crate) fn save(files: Vec<OpenFile>, cx: &mut App) -> Task<Option<Entity<MainView>>> {
    let files: Vec<_> = files.into_iter().filter(|(_, file)| !file.read(cx).is_saving()).collect();
    let writes: Vec<_> = files
        .iter()
        .map(|(view, file)| {
            let place = view.read(cx).folder().clone();
            let (path, known, text) = file.update(cx, FilePanel::start_saving);
            cx.background_spawn(async move {
                let saved = place.save(&path, &known, &text);
                (text, saved)
            })
        })
        .collect();

    cx.spawn(async move |cx| {
        let written = join_all(writes).await;
        cx.update(|cx| {
            let mut failed = None;
            if written.iter().any(|(_, saved)| saved.is_ok()) {
                usage::saved(cx);
            }
            for ((view, file), (text, saved)) in files.into_iter().zip(written) {
                let (saved, why) = match saved {
                    Ok(saved) => (Some((saved, &*text)), None),
                    Err(why) => (None, Some(why)),
                };
                file.update(cx, |file, cx| file.end_saving(saved, cx));
                // it was not looked at while it was saved
                view.update(cx, MainView::look_at_disk);
                let Some(why) = why else { continue };
                let why = match why {
                    // the look gives the question
                    SaveError::ChangedOnDisk => None,
                    SaveError::ReadOnly(_) => Some(words!("Save.readOnly").to_string()),
                    why => Some(why.to_string()),
                };
                if let Some(why) = why {
                    log::warn!("a file was not saved: {why}");
                    let path = file.read(cx).path().clone();
                    view.update(cx, |view, cx| view.say_not_saved(&path, &why, cx));
                }
                failed.get_or_insert(view);
            }
            failed
        })
    })
}
