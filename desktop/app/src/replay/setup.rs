//! N:desktop/replaySetup: the question before a replay. It shows, whole, every command the folder has it run, every
//! address it opens and every value it reads, and says what is sent. The keyboard starts on the button that runs
//! nothing.

use std::{cell::Cell, sync::Arc};

use delurio_desktop_source::replay::{Act, Plan, project_in};
use gpui_kit::{
    App, AppContext as _, ClickEvent, Entity, FocusHandle, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    base::TestSupportExt as _,
    component::{
        ActiveTheme as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        dialog::{DialogEntrance, DialogFooter},
        input::{Input, InputState},
    },
    div, px,
};

use super::{Kept, Replay, key};
use crate::{closing::unseen, scrolled::Scrolled, trust::plain, words::words};

/// How high the list of what is done may be before it scrolls.
const LONGEST: f32 = 240.;

/// The question on screen.
struct Question {
    replay: Entity<Replay>,
    shown: Arc<Plan>,
    /// What is done, as it is told.
    acts: Vec<SharedString>,
    project: Entity<InputState>,
    start: Entity<InputState>,
    sends_pictures: bool,
    /// What was given as the project last is none.
    is_no_project: bool,
    agree: FocusHandle,
    dont: FocusHandle,
    /// A long list of what is done, which the arrows go through.
    scrolled: Scrolled,
}

/// An act in words. One that was not agreed to yet says so.
fn told(act: &Act, is_new: bool) -> SharedString {
    match (act, is_new) {
        (Act::Runs(what), false) => words!("Does.runs", what = plain(what)),
        (Act::Runs(what), true) => words!("Does.runsNew", what = plain(what)),
        (Act::Reaches(what), false) => words!("Does.reaches", what = plain(what)),
        (Act::Reaches(what), true) => words!("Does.reachesNew", what = plain(what)),
        (Act::Reads(what), false) => words!("Does.reads", what = plain(what)),
        (Act::Reads(what), true) => words!("Does.readsNew", what = plain(what)),
    }
}

/// Asks about what was read. Its replay may be in use still.
pub(super) fn open(replay: Entity<Replay>, shown: Arc<Plan>, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| {
        let agreed = cx.global::<Kept>().folders.get(&key(&shown)).cloned().unwrap_or_default();
        let acts = shown.acts.iter().map(|act| told(act, !agreed.has(act))).collect();
        let sends_pictures = replay.read(cx).sends_pictures;
        let mut field = |value: &str| cx.new(|cx| InputState::new(window, cx).default_value(value.to_owned()));
        let (project, start) = (field(&agreed.project), field(&agreed.start));
        let question = cx.new(|cx| Question {
            replay,
            shown,
            acts,
            project,
            start,
            sends_pictures,
            is_no_project: false,
            agree: cx.focus_handle(),
            dont: cx.focus_handle(),
            scrolled: Scrolled::new(cx),
        });
        show(question, window, cx);
    });
}

fn show(question: Entity<Question>, window: &mut Window, cx: &mut App) {
    let is_new = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        let Question { replay, agree, dont, .. } = question.read(cx);
        let (agree, dont) = (agree.clone(), dont.clone());
        let title = words!("Setup.title", flow = plain(&replay.read(cx).title));
        if is_new.replace(false) {
            dont.focus(window, cx);
        }
        let on = |act: fn(&Entity<Question>, &mut Window, &mut App)| {
            let question = question.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| act(&question, window, cx)
        };
        dialog
            .title(title.clone())
            .entrance(DialogEntrance::None)
            .w(px(640.))
            .close_button(false)
            .overlay_closable(false)
            // Enter does what the button under the keyboard says, and in a field nothing
            .on_ok({
                let (question, agree, dont) = (question.clone(), agree.clone(), dont.clone());
                move |_, window, cx| {
                    if agree.is_focused(window) {
                        submit(&question, window, cx);
                    } else if dont.is_focused(window) {
                        refuse(&question, window, cx);
                    }
                    false
                }
            })
            .on_cancel({
                let question = question.clone();
                move |_, window, cx| {
                    refuse(&question, window, cx);
                    false
                }
            })
            .child(body(&question, window, cx))
            .footer(
                DialogFooter::new()
                    // gpui-kit draws the title, and gives it no node of its own
                    .child(unseen("title", Role::Heading, title).aria_level(2))
                    .child(
                        Button::new("dont-replay").label(words!("Setup.dont")).track_focus(&dont).on_click(on(refuse)),
                    )
                    .child(
                        Button::new("agree")
                            .label(words!("Setup.agree"))
                            .primary()
                            .track_focus(&agree)
                            .on_click(on(submit)),
                    ),
            )
    });
}

fn body(question: &Entity<Question>, window: &Window, cx: &App) -> impl IntoElement + use<> {
    let Question { shown, acts, project, start, sends_pictures, is_no_project, scrolled, .. } = question.read(cx);
    let muted = cx.theme().muted_foreground;
    let text = |id: &'static str, words: SharedString| {
        div().id(id).role(Role::Label).aria_value(words.clone()).test_support().child(words)
    };
    let heading = |id: &'static str, words: SharedString| {
        let heading = div().id(id).role(Role::Heading).aria_level(3).aria_label(words.clone()).test_support();
        heading.pt_2().font_weight(FontWeight::MEDIUM).child(words)
    };
    let rows = acts.iter().enumerate().map(|(at, act)| {
        let row = div().id(("does", at)).role(Role::ListItem).aria_label(act.clone()).test_support();
        row.w_full().flex_none().font_family(cx.theme().mono_font_family.clone()).child(act.clone())
    });
    let list = div().id("does-list").role(Role::List).aria_label(words!("Does.title"));
    let list = list.max_h(px(LONGEST)).flex_none().flex().flex_col().gap_1().children(rows);
    let wrong = is_no_project.then(|| words!("Setup.projectWrong"));
    // gpui-kit's field takes a name and no description, so its frame has that
    let field = |id: &'static str, name: SharedString, hint: SharedString, input: &Entity<InputState>| {
        let frame = div().id(id).role(Role::Group).aria_label(name.clone()).test_support();
        let frame = frame.flex().flex_col().gap_1().pt_2();
        let drawn = frame.child(div().font_weight(FontWeight::MEDIUM).child(name.clone()));
        let drawn = drawn.child(Input::new(input).aria_label(name));
        (drawn, hint)
    };
    let (project, project_hint) = field("project", words!("Setup.project"), words!("Setup.projectHint"), project);
    let described = wrong.iter().chain([&project_hint]).map(|words| &**words).collect::<Vec<_>>().join(" ");
    let wrong = wrong.map(|words| {
        let alert = div().id("project-wrong").role(Role::Alert).aria_label(words.clone()).test_support();
        alert.text_color(cx.theme().danger).child(words)
    });
    let (start, start_hint) = field("start", words!("Setup.start"), words!("Setup.startHint"), start);
    let pictures = {
        let question = question.clone();
        let turn = move |is_on: &bool, window: &mut Window, cx: &mut App| {
            question.update(cx, |question, _| question.sends_pictures = *is_on);
            window.refresh();
        };
        Checkbox::new("pictures").label(words!("Sends.pictures")).checked(*sends_pictures).on_click(turn)
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .text_sm()
        .child(text("code", words!("Setup.code", path = plain(&shown.folder.to_string_lossy()))))
        .child(heading("does-title", words!("Does.title")))
        .child(scrolled.frame(list, window, cx).test_support())
        .child(
            project
                .aria_description(described)
                .children(wrong)
                .child(text("project-hint", project_hint).text_color(muted)),
        )
        .child(start.aria_description(start_hint.clone()).child(text("start-hint", start_hint).text_color(muted)))
        .child(heading("sends-title", words!("Sends.title")))
        .child(text("sends", words!("Sends.text")))
        .child(pictures)
}

fn submit(question: &Entity<Question>, window: &mut Window, cx: &mut App) {
    let Question { replay, shown, project, start, sends_pictures, .. } = question.read(cx);
    let (replay, shown, sends_pictures) = (replay.clone(), shown.clone(), *sends_pictures);
    let Some(id) = project_in(&project.read(cx).value()) else {
        project.focus_handle(cx).focus(window, cx);
        question.update(cx, |question, _| question.is_no_project = true);
        return window.refresh();
    };
    let start = start.read(cx).value().trim().to_owned();
    window.close_dialog(cx);
    replay.update(cx, |replay, cx| replay.agree(&shown, id, start, sends_pictures, cx));
}

fn refuse(question: &Entity<Question>, window: &mut Window, cx: &mut App) {
    window.close_dialog(cx);
    let replay = question.read(cx).replay.clone();
    replay.update(cx, Replay::refuse);
}
