//! What becomes of an open file that changes on disk: the watch that says it did, and what the window says of it.

use std::path::PathBuf;

use delurio_desktop_source::{Place, Seen, Watch};
use futures::{StreamExt as _, channel::mpsc};
use gpui_kit::{
    App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _,
    component::{ActiveTheme as _, Disableable as _, button::Button, live_region::LiveRegion},
    div,
};

use crate::{language::Change, panels::FilePanel, window::MainView, words::words};

/// Reads the open files of this window again whenever its folder changes on disk. A window that is not watched looks
/// when it comes to the front, and before it saves.
pub(crate) fn watch(view: &Entity<MainView>, cx: &mut App) {
    view.update(cx, |view, cx| {
        let (tell, mut changes) = mpsc::unbounded();
        let folder = view.folder().clone();
        let started = Watch::new(view.folder(), move |seen| {
            // what goes unseen is found when the window comes to the front
            if let Seen::Changed(paths) = seen {
                let changes = changes_in(&folder, &paths);
                let _ = tell.unbounded_send((paths, changes));
            }
        });
        let Ok(watch) = started else { return };
        view.set_watch(watch, cx);
        cx.spawn(async move |view, cx| {
            while let Some((paths, changes)) = changes.next().await {
                let looked = view.update(cx, |view, cx| {
                    view.look_at_disk(cx);
                    view.look_at_files(cx);
                    view.tell_of_disk(&changes, cx);
                    view.read_pins_after(&paths, cx);
                    view.look_at_replay(cx);
                    view.look_at_branch_after(&paths, cx);
                });
                if looked.is_err() {
                    break;
                }
            }
        })
        .detach();
    });
}

/// What became of the folder's files, for what judges them. Git's own are none of them.
fn changes_in(folder: &Place, paths: &[PathBuf]) -> Vec<(String, Change)> {
    let names = paths.iter().filter_map(|path| Some((path, folder.name_of(path)?)));
    names
        .filter(|(_, name)| !name.split('/').any(|part| part == ".git"))
        .map(|(path, name)| {
            let may_be_new = path.extension().is_some_and(|kind| kind == "yaml" || kind == "yml" || kind == "json");
            let change = match path.metadata() {
                Err(_) => Change::Deleted,
                Ok(there) if there.is_dir() || may_be_new => Change::Made,
                // new or not, it is no graph
                Ok(_) => Change::Changed,
            };
            (name, change)
        })
        .collect()
}

/// F(desktop.local.edit) `disk`: the file changed while it had edits. It takes no focus.
pub(crate) fn question(file: &Entity<FilePanel>, cx: &Context<'_, MainView>) -> impl IntoElement + use<> {
    let (path, is_saving) = (file.read(cx).path(), file.read(cx).is_saving());
    let text = words!("Disk.changed", file = path);
    let (frame, first) = file.read(cx).question();
    let answer = |id: &'static str, label: SharedString, keep_mine: bool| {
        let file = file.clone();
        Button::new((id, file.entity_id()))
            .label(label.clone())
            // several files may ask at once
            .accessibility_label(format!("{label}: {path}"))
            .disabled(is_saving)
            .on_click(cx.listener(move |view, _, window, cx| view.answer(&file, keep_mine, window, cx)))
    };
    div()
        .id(("changed-on-disk", file.entity_id()))
        .role(Role::Alert)
        .track_focus(&frame)
        .aria_label(text.clone())
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .text_sm()
        .child(div().flex_1().child(text))
        .child(answer("reload", words!("Disk.reload"), false).track_focus(&first))
        .child(answer("keep-mine", words!("Disk.keepMine"), true))
}

/// What the window last said of a file.
pub(crate) fn said(text: &SharedString, cx: &App) -> impl IntoElement + use<> {
    LiveRegion::new("said", text.clone())
        .flex_none()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .text_sm()
        .text_color(cx.theme().muted_foreground)
}
