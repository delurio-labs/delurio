//! F2: a name given another one in every file that names it, as one step of the window's history
//! (F(desktop.local.edit) `editing`). The language server finds the places, and refuses where not all can be written.

use std::cell::Cell;

use gpui_kit::{
    App, AppContext as _, AsyncWindowContext, ClickEvent, Context, Entity, Focusable as _, InteractiveElement as _,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::{DialogEntrance, DialogFooter},
        input::{Input, InputState},
    },
    div,
};
use lsp_types::Position;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    history::{Edit, Step},
    places,
    window::MainView,
    words::words,
};

/// The question on screen.
struct Question {
    view: Entity<MainView>,
    /// The file and the place the name was asked at.
    file: SharedString,
    place: Position,
    name: SharedString,
    input: Entity<InputState>,
    /// Why the last name given was refused.
    refused: Option<SharedString>,
    busy: bool,
    /// Whether the person went back, which renames nothing.
    closed: bool,
}

/// What the server says of the name at the caret.
#[derive(Deserialize)]
struct Prepared {
    placeholder: String,
}

/// Asks for another name for the one at the caret, when it can have one.
pub(crate) fn ask(view: &mut MainView, window: &Window, cx: &mut Context<'_, MainView>) {
    let Some((file, text, place)) = view.caret(cx) else { return };
    let Some(language) = view.judge_of(&file).cloned() else { return view.say(words!("Problems.notChecked"), cx) };
    let asked = language.update(cx, |language, _| {
        language.see(&file, &text);
        language.ask_about_or_why(&file, "textDocument/prepareRename", json!({ "position": place }))
    });
    cx.spawn_in(window, async move |view, cx| {
        let answer = asked.await;
        // a window closed meanwhile asks nothing
        let _ = view.update_in(cx, |view, window, cx| {
            match answer.map(|answer| serde_json::from_value::<Option<Prepared>>(answer).ok().flatten()) {
                Ok(Some(Prepared { placeholder })) => {
                    let view = cx.entity();
                    // once the view is free again: the dialog reads it
                    window.defer(cx, move |window, cx| open(view, file, place, placeholder.into(), window, cx));
                }
                Ok(None) => view.say(words!("Rename.nothing"), cx),
                Err(why) => view.say(sentence(&why), cx),
            }
        });
    })
    .detach();
}

fn open(
    view: Entity<MainView>,
    file: SharedString,
    place: Position,
    name: SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let input = cx.new(|cx| InputState::new(window, cx).default_value(name.clone()));
    let question = cx.new(|_| Question { view, file, place, name, input, refused: None, busy: false, closed: false });
    let is_new = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        let Question { name, input, refused, busy, .. } = question.read(cx);
        let (title, input, refused, busy) =
            (words!("Rename.title", name = name), input.clone(), refused.clone(), *busy);
        if is_new.replace(false) {
            input.focus_handle(cx).focus(window, cx);
            input.update(cx, |input, cx| input.select_all(window, cx));
        }
        let on_ok = question.clone();
        let on_click = question.clone();
        let on_close = question.clone();
        let on_cancel = question.clone();
        dialog
            .title(title.clone())
            .entrance(DialogEntrance::None)
            .on_ok(move |_, window, cx| {
                submit(&on_ok, window, cx);
                false
            })
            .on_close(move |_, _, cx| on_close.update(cx, |question, _| question.closed = true))
            .child(Input::new(&input).aria_label(words!("Rename.newName")))
            .children(refused.map(|why| {
                let drawn = div().id("refused").role(Role::Alert).aria_label(why.clone());
                drawn.text_sm().text_color(cx.theme().danger).child(why)
            }))
            .footer(
                DialogFooter::new()
                    // gpui-kit draws the title, and gives it no node of its own
                    .child(div().id("title").role(Role::Heading).aria_level(2).aria_label(title).absolute().size_0())
                    .child(Button::new("cancel").label(words!("Close.cancel")).on_click(
                        move |_: &ClickEvent, window, cx| {
                            on_cancel.update(cx, |question, _| question.closed = true);
                            window.close_dialog(cx);
                        },
                    ))
                    .child(
                        Button::new("rename")
                            .label(words!("Rename.button"))
                            .primary()
                            .disabled(busy)
                            .on_click(move |_: &ClickEvent, window, cx| submit(&on_click, window, cx)),
                    ),
            )
    });
}

fn submit(question: &Entity<Question>, window: &mut Window, cx: &mut App) {
    let Question { view, file, place, input, busy, name, .. } = question.read(cx);
    if *busy {
        return;
    }
    let (view, file, place, name) = (view.clone(), file.clone(), *place, name.clone());
    let new = input.read(cx).value().trim().to_owned();
    let Some(language) = view.read(cx).judge_of(&file).cloned() else {
        return refuse(question, words!("Problems.notChecked"), window, cx);
    };
    question.update(cx, |question, _| (question.busy, question.refused) = (true, None));
    window.refresh();

    let params = json!({ "position": place, "newName": new });
    let asked = language.update(cx, |language, _| language.ask_about_or_why(&file, "textDocument/rename", params));
    let question = question.clone();
    window
        .spawn(cx, async move |cx| {
            let made = match asked.await {
                Ok(answer) => rename(&question, &view, &answer, &name, &new, cx).await,
                Err(why) => Err(why),
            };
            // the window outlives its question; were it gone, so would be where to say it
            let _ = cx.update(|window, cx| match made {
                _ if question.read(cx).closed => {}
                Ok(()) => window.close_dialog(cx),
                Err(why) => refuse(&question, sentence(&why), window, cx),
            });
        })
        .detach();
}

/// Writes the new name in every place of the server's answer, or in none.
async fn rename(
    question: &Entity<Question>,
    view: &Entity<MainView>,
    answer: &Value,
    name: &str,
    new: &str,
    cx: &mut AsyncWindowContext,
) -> Result<(), String> {
    let gone = |_| words!("Rename.windowClosed").to_string();
    let changes = answer["changes"].as_object().cloned().unwrap_or_default();
    if changes.is_empty() {
        return Ok(());
    }
    let places = view.read_with(cx, |view, cx| view.places_in(&changes, cx))?;
    let read = view.update(cx, |view, cx| view.read_closed(places.keys(), cx)).await;
    cx.update(|window, cx| {
        if question.read(cx).closed {
            return Ok(());
        }
        view.update(cx, |view, cx| {
            let edits = places.iter().map(|(path, ranges)| {
                let text = view.text_of(path, &read, cx)?;
                let mut places: Vec<_> = ranges.iter().map(|range| places::bytes_of(&text, *range)).collect();
                places.sort_by_key(|place| place.start);
                // the server may have read another text of it than this one
                if places.iter().any(|place| text.slice(place.clone()) != name) {
                    return Err(words!("Rename.changedMeanwhile", file = path).to_string());
                }
                Ok(Edit::writing(path.clone(), text, &places, new))
            });
            let edits = edits.collect::<Result<Vec<_>, String>>()?;
            let count = edits.len();
            let step = Step { edits, name: Some(words!("Rename.step", name = name, new = new, count = count)) };
            view.make(&step, &read, window, cx)?;
            view.made(step);
            view.say(words!("Rename.done", name = name, new = new, count = count), cx);
            Ok(())
        })
    })
    .map_err(gone)?
}

fn refuse(question: &Entity<Question>, why: SharedString, window: &mut Window, cx: &mut App) {
    question.update(cx, |question, _| (question.busy, question.refused) = (false, Some(why)));
    window.refresh();
}

/// Why something was not done, as a sentence. The app's own words are one; the server's start small and end with no full
/// stop.
pub(crate) fn sentence(words: &str) -> SharedString {
    if words.ends_with('.') {
        return words.to_owned().into();
    }
    let mut letters = words.chars();
    let first: String = letters.next().into_iter().flat_map(char::to_uppercase).collect();
    format!("{first}{}.", letters.as_str()).into()
}
