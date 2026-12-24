//! What becomes of an open file that changes on disk: the watch that says it did, and what the window says of it.

use delurio_desktop_source::{Seen, Watch};
use futures::{StreamExt as _, channel::mpsc};
use gpui_kit::{
    App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _,
    component::{ActiveTheme as _, Disableable as _, button::Button, live_region::LiveRegion},
    div,
};

use crate::{panels::FilePanel, window::MainView};

/// Reads the open files of this window again whenever its folder changes on disk. A window that is not watched looks
/// when it comes to the front, and before it saves.
pub(crate) fn watch(view: &Entity<MainView>, cx: &mut App) {
    view.update(cx, |view, cx| {
        let Some(folder) = view.folder() else { return };
        let (tell, mut changes) = mpsc::unbounded();
        let started = Watch::new(folder, move |seen| {
            // what goes unseen is found when the window comes to the front
            if let Seen::Changed(paths) = seen {
                let _ = tell.unbounded_send(paths);
            }
        });
        let Ok(watch) = started else { return };
        view.set_watch(watch, cx);
        cx.spawn(async move |view, cx| {
            while let Some(paths) = changes.next().await {
                let looked = view.update(cx, |view, cx| {
                    view.look_at_disk(cx);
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

/// F(desktop.local.edit) `disk`: the file changed while it had edits. It takes no focus.
pub(crate) fn question(file: &Entity<FilePanel>, cx: &Context<'_, MainView>) -> impl IntoElement + use<> {
    let (path, is_saving) = (file.read(cx).path(), file.read(cx).is_saving());
    let text = SharedString::from(format!("{path} changed on disk while you had edits that aren't saved."));
    let (frame, first) = file.read(cx).question();
    let answer = |id: &'static str, label: &'static str, keep_mine: bool| {
        let file = file.clone();
        Button::new((id, file.entity_id()))
            .label(label)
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
        .child(answer("reload", "Reload from disk", false).track_focus(&first))
        .child(answer("keep-mine", "Keep my edits", true))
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
