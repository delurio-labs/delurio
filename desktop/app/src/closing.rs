//! Closing a file or a window: with edits not saved, a dialog asks first whether to save them, drop them or go back,
//! and going back changes nothing. Quitting asks only about edits that the journal does not hold.

use gpui_kit::{
    App, AppContext as _, AsyncApp, AsyncWindowContext, ClickEvent, Div, Entity, EntityId, FocusHandle,
    InteractiveElement as _, ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::{DialogEntrance, DialogFooter},
        live_region::LiveRegion,
    },
    div,
    prelude::FluentBuilder as _,
};

use crate::{
    folders, journal,
    panels::FilePanel,
    replay,
    saving::{self, OpenFile},
    window::MainView,
    words::words,
};

/// What closes.
#[derive(Clone)]
pub(crate) enum Closing {
    File(Entity<FilePanel>),
    Window,
    /// Every window, whose edits come back from the journal.
    App,
}

/// The question on screen.
struct Question {
    /// The window's content it was asked from.
    view: Entity<MainView>,
    closing: Closing,
    /// The files it asks about.
    files: Vec<Entity<FilePanel>>,
    saving: bool,
    dont_save: FocusHandle,
    save: FocusHandle,
}

/// Closes at once when all is saved, or else asks.
pub(crate) fn close(closing: Closing, view: &Entity<MainView>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    if unsaved(&closing, view, cx).is_empty() {
        finish(&closing, view, window, cx);
    } else {
        ask(closing, view, window, cx);
    }
}

/// Whether the window may close now, when the system asks. When it may not, the person is being asked.
pub(crate) fn may_close(view: &Entity<MainView>, window: &mut Window, cx: &mut App) -> bool {
    if window.has_active_dialog(cx) {
        return false;
    }
    let may = unsaved(&Closing::Window, view, cx).is_empty();
    if may && replay::runs_in(view, cx) {
        finish(&Closing::Window, view, window, cx);
        return false;
    }
    if !may {
        ask(Closing::Window, view, window, cx);
    }
    may
}

/// Quits. The edits not saved stay in the journal; should it not hold them all, one window asks about the others.
pub(crate) fn quit(cx: &mut App) {
    journal::settle(cx);
    let windows = folders::all(cx);
    let has_edits = |(_, view): &&folders::Opened| unsaved(&Closing::App, view, cx).iter().any(|(of, _)| of == view);
    let Some(edited) = windows.iter().find(has_edits) else { return end(cx) };

    let asked = windows.iter().find(|(window, _)| {
        let asks = window.update(cx, |_, window, cx| window.has_active_dialog(cx));
        asks.unwrap_or(false)
    });
    let front = cx.active_window().and_then(|front| windows.iter().find(|(window, _)| *window == front));
    let (window, view) = asked.or(front).unwrap_or(edited);
    // a window that is gone by now has nothing to ask about
    let _ = window.update(cx, |_, window, cx| {
        window.activate_window();
        close(Closing::App, view, window, cx);
    });
}

fn unsaved(closing: &Closing, view: &Entity<MainView>, cx: &App) -> Vec<OpenFile> {
    let of = |view: &Entity<MainView>| {
        let files = view.read(cx).files().iter().filter(|file| file.read(cx).is_edited(cx));
        files.map(|file| (view.clone(), file.clone())).collect::<Vec<_>>()
    };
    match closing {
        Closing::File(file) if file.read(cx).is_edited(cx) => vec![(view.clone(), file.clone())],
        Closing::File(_) => Vec::new(),
        Closing::Window => of(view),
        Closing::App => {
            let mut files: Vec<_> = folders::all(cx).iter().flat_map(|(_, view)| of(view)).collect();
            files.retain(|(view, file)| !journal::holds(view.read(cx).folder(), file.read(cx).path(), cx));
            files
        }
    }
}

fn files_of(closing: &Closing, view: &Entity<MainView>, cx: &App) -> Vec<Entity<FilePanel>> {
    unsaved(closing, view, cx).into_iter().map(|(_, file)| file).collect()
}

fn finish(closing: &Closing, view: &Entity<MainView>, window: &mut Window, cx: &mut App) {
    match closing {
        Closing::File(file) => view.update(cx, |view, cx| view.remove_file(file, window, cx)),
        Closing::Window => match replay::stop(Some(view), cx) {
            None => window.remove_window(),
            // F(desktop.replay.here) `CLOSE_WINDOW`: what the replay started goes before the window does
            Some(stopped) => {
                let (view, before) = (view.clone(), texts(&Closing::Window, view, cx));
                let ended = async move |cx: &mut AsyncWindowContext| {
                    stopped.await;
                    let _ = cx.update(|window, cx| {
                        // what was typed meanwhile was not asked about
                        if texts(&Closing::Window, &view, cx) == before || may_close(&view, window, cx) {
                            window.remove_window();
                        }
                    });
                };
                window.spawn(cx, ended).detach();
            }
        },
        Closing::App => end(cx),
    }
}

/// The edits that are not saved, as they are now.
fn texts(closing: &Closing, view: &Entity<MainView>, cx: &App) -> Vec<(EntityId, String)> {
    let text = |(_, file): &OpenFile| (file.entity_id(), file.read(cx).editor().read(cx).text().to_string());
    unsaved(closing, view, cx).iter().map(text).collect()
}

/// Ends the app, a replay that runs first.
fn end(cx: &mut App) {
    match replay::stop(None, cx) {
        None => folders::quit(cx),
        Some(stopped) => {
            let all = |cx: &App| -> Vec<_> {
                folders::all(cx).iter().flat_map(|(_, view)| texts(&Closing::Window, view, cx)).collect()
            };
            let before = all(cx);
            let ended = async move |cx: &mut AsyncApp| {
                stopped.await;
                // what was typed meanwhile was not asked about
                cx.update(|cx| if all(cx) == before { folders::quit(cx) } else { quit(cx) });
            };
            cx.spawn(ended).detach();
        }
    }
}

fn ask(closing: Closing, view: &Entity<MainView>, window: &mut Window, cx: &mut App) {
    let files = files_of(&closing, view, cx);
    let question = cx.new(|cx| Question {
        view: view.clone(),
        closing,
        files,
        saving: false,
        dont_save: cx.focus_handle(),
        save: cx.focus_handle(),
    });
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let Question { files, saving, dont_save, save: save_button, .. } = question.read(cx);
        let (count, saving, dont_save, save_button) = (files.len(), *saving, dont_save.clone(), save_button.clone());
        let on = |act: fn(&Entity<Question>, &mut Window, &mut App)| {
            let question = question.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| act(&question, window, cx)
        };
        dialog
            .title(words!("Close.title"))
            .description(body(count))
            .entrance(DialogEntrance::None)
            // Escape goes back, until the files are being written
            .keyboard(!saving)
            // the dialog takes both keys itself, and would close with nothing done
            .on_ok({
                let question = question.clone();
                move |_, window, cx| {
                    press_focused(&question, window, cx);
                    false
                }
            })
            .on_cancel(|_, window, cx| {
                window.close_dialog(cx);
                false
            })
            .when(saving, |dialog| {
                dialog.child(
                    LiveRegion::new("saving", words!("Save.saving")).text_sm().text_color(cx.theme().muted_foreground),
                )
            })
            .footer(
                // the keyboard starts on the first one, which changes nothing
                DialogFooter::new()
                    // gpui-kit draws the title and the words under it, and gives them no node of their own
                    .child(unseen("title", Role::Heading, words!("Close.title")).aria_level(2))
                    .child(unseen("body", Role::Label, body(count)))
                    .child(
                        Button::new("cancel")
                            .label(words!("Close.cancel"))
                            .disabled(saving)
                            .on_click(on(|_, window, cx| window.close_dialog(cx))),
                    )
                    .child(
                        Button::new("discard")
                            .label(words!("Close.discard"))
                            .track_focus(&dont_save)
                            .disabled(saving)
                            .on_click(on(discard)),
                    )
                    .child(
                        Button::new("save")
                            .label(words!("Close.save"))
                            .primary()
                            .track_focus(&save_button)
                            .disabled(saving)
                            .on_click(on(save)),
                    ),
            )
    });
}

/// Text for the accessibility tree alone, where what is drawn is not in it.
pub(crate) fn unseen(id: &'static str, role: Role, text: impl Into<SharedString>) -> Stateful<Div> {
    let node = div().id(id).role(role).absolute().size_0();
    // plain text is read from its value; the label of such a node is read by nothing
    if role == Role::Label { node.aria_value(text) } else { node.aria_label(text) }
}

/// Enter does what the button under the keyboard says. With none there, it goes back.
fn press_focused(question: &Entity<Question>, window: &mut Window, cx: &mut App) {
    let Question { dont_save, save: save_button, .. } = question.read(cx);
    if save_button.is_focused(window) {
        save(question, window, cx);
    } else if dont_save.is_focused(window) {
        discard(question, window, cx);
    } else {
        window.close_dialog(cx);
    }
}

fn body(count: usize) -> SharedString {
    words!("Close.body", count = count)
}

fn discard(question: &Entity<Question>, window: &mut Window, cx: &mut App) {
    let Question { view, closing, files, .. } = question.read(cx);
    let (view, closing) = (view.clone(), closing.clone());
    // another window may have edits by now that this one did not ask about
    if files_of(&closing, &view, cx).iter().any(|file| !files.contains(file)) {
        return ask_again(question, window, cx);
    }
    for (view, file) in unsaved(&closing, &view, cx) {
        journal::forget(&view, &file, cx);
    }
    window.close_dialog(cx);
    finish(&closing, &view, window, cx);
}

fn ask_again(question: &Entity<Question>, window: &mut Window, cx: &mut App) {
    question.update(cx, |question, cx| {
        question.saving = false;
        question.files = files_of(&question.closing, &question.view, cx);
    });
    window.refresh();
}

fn save(question: &Entity<Question>, window: &mut Window, cx: &mut App) {
    let files = question.update(cx, |question, cx| {
        question.saving = true;
        unsaved(&question.closing, &question.view, cx)
    });
    window.refresh();

    let written = saving::save(files, cx);
    let question = question.clone();
    window
        .spawn(cx, async move |cx| {
            let failed = written.await;
            // the window outlives its question; were it gone, so would be what to close
            let _ = cx.update(|window, cx| saved(&question, failed, window, cx));
        })
        .detach();
}

fn saved(question: &Entity<Question>, failed: Option<Entity<MainView>>, window: &mut Window, cx: &mut App) {
    let Question { view, closing, .. } = question.read(cx);
    let (view, closing) = (view.clone(), closing.clone());
    if let Some(failed) = failed {
        window.close_dialog(cx);
        if failed != view
            && let Some((other, _)) = folders::all(cx).into_iter().find(|(_, view)| *view == failed)
        {
            let _ = other.update(cx, |_, window, _| window.activate_window());
        }
    } else if unsaved(&closing, &view, cx).is_empty() {
        window.close_dialog(cx);
        finish(&closing, &view, window, cx);
    } else {
        // edited meanwhile, here or in another window
        ask_again(question, window, cx);
    }
}

/// Says that a file was not saved, over the files, until the next edit.
pub(crate) fn not_saved(text: &SharedString, cx: &App) -> impl gpui_kit::IntoElement + use<> {
    div()
        .id("not-saved")
        .role(Role::Alert)
        .aria_label(text.clone())
        .flex_none()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .text_sm()
        .text_color(cx.theme().danger)
        .child(text.clone())
}
