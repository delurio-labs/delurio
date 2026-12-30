//! What the side panels list: F(desktop.local.edit) `problems`, `outline` and `references`.

use std::{
    fmt::Write as _,
    time::{Duration, Instant},
};

use delurio_core::check::VERSION;
use gpui_kit::{
    Pixels, ScrollDelta, ScrollEvent, TestAppContext, accesskit::Action, point, px, test::TestWindowExt as _,
};

use crate::support::{Desk, FILE_END, FILE_START, Hold, main_key};

const FLOW: &str = "öde/flow.yaml";
const UI: &str = "öde/ui.yaml";

/// Paying in a shop. Nothing leads to `yalnız`, and its names stand among characters of every length.
const PAY: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.pay
title: Öde 日本語 😀
initial: asking
states:
  asking:
    title: Sor 日本語
    on: { PAY: { target: paid } } # ğşıİ 日本語 😀
  alone:
    title: Yalnız
    on:
      BACK: { target: asking }
  paid: { type: final, title: Ödendi }
";

const SCREENS: &str = "\
schema: delurio-graph/0
kind: ui
id: shop.pay.ui
flow: shop.pay
catalog: catalog/tr.json
nodes:
  title: { type: heading, name: { literal: \"ğşıİ 日本語 😀\" }, in: [asking, paid] }
";

fn pinned() -> String {
    format!("delurio: {VERSION}\ngraphs: [.]\n")
}

async fn shop(cx: &mut TestAppContext) -> Desk {
    shop_held(cx).await.0
}

/// The same, with a hold on its checks.
async fn shop_held(cx: &mut TestAppContext) -> (Desk, Hold) {
    let files = [("delurio.yaml", &*pinned()), (FLOW, PAY), (UI, SCREENS), ("öde/catalog/tr.json", "{}\n")];
    let (mut desk, hold) = Desk::judged_held(&files, cx).await;
    desk.open_path(FLOW).await;
    (desk, hold)
}

/// Moves the caret to a line and a character of the file in front, both from 0.
fn caret_to(desk: &mut Desk, line: usize, character: usize) {
    desk.press(FILE_START);
    for _ in 0..line {
        desk.press("down");
    }
    desk.press("home");
    for _ in 0..character {
        desk.press("right");
    }
    assert_eq!(desk.caret(), (line, character));
}

#[gpui_kit::test]
async fn the_problems_of_every_file_are_listed_and_lead_to_their_place(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    assert!(desk.tree().contains("Not checked yet. The whole folder is checked each time a file is saved."));

    // the file on screen has no part in what is listed of the others
    desk.open_path("delurio.yaml").await;
    desk.press(FILE_END);
    desk.press("#");
    desk.press(&main_key("s"));
    let rows = desk.when(|desk| desk.rows("Problems"), |rows| rows.len() > 1);
    let unreached = format!(
        "T2: state alone is reached by no situation the flow starts in: no transition leads to it (SPEC.md §2) \
         (state-unreachable, {FLOW} 10:3)"
    );
    assert!(rows.contains(&unreached), "{rows:#?}");
    assert!(rows.iter().any(|row| row.contains(&format!(", {UI} "))), "{rows:#?}");

    desk.press(&main_key("shift-m"));
    for _ in 0..rows.iter().position(|row| *row == unreached).expect("it is listed") {
        desk.press("down");
    }
    assert_eq!(desk.keyboard(), format!("ListBoxOption \"{unreached}\""));
    desk.press("enter");
    desk.when(Desk::keyboard, |keyboard| *keyboard == format!("MultilineTextInput \"{FLOW}\""));
    assert_eq!(desk.when(Desk::caret, |caret| caret.0 == 9), (9, 7));
}

#[gpui_kit::test]
async fn a_problem_older_than_its_text_says_its_age(cx: &mut TestAppContext) {
    let (mut desk, hold) = shop_held(cx).await;
    let listed_when = |desk: &mut Desk, said: &str| {
        let is_it = |row: &String| row.starts_with(&format!("{said}: state alone")) && row.contains(" 10:3)");
        desk.when(|desk| desk.rows("Problems"), |rows| rows.iter().any(is_it));
    };
    desk.press(FILE_END);
    desk.press("#");
    listed_when(&mut desk, "T1");
    desk.press(&main_key("s"));
    listed_when(&mut desk, "T2");
    hold.on();
    desk.press("x");
    listed_when(&mut desk, "T2, under a minute old");
}

#[gpui_kit::test]
async fn a_panel_drawn_alone_leaves_the_others_and_the_keyboard_in_the_tree(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&["one.yaml", "two.yaml"], cx).await;
    desk.press("f6");
    let whole = desk.tree();
    assert!(whole.contains("<- keyboard"), "{whole}");
    let view = desk.view.clone();
    desk.cx.update(|_, cx| {
        let file = view.read(cx).front_file().expect("a file is open").clone();
        file.update(cx, |_, cx| cx.notify());
    });
    desk.cx.run_until_parked();
    assert_eq!(desk.tree(), whole);
}

#[gpui_kit::test]
async fn with_no_pin_the_problems_say_whose_they_are(cx: &mut TestAppContext) {
    let mut desk = Desk::judged(&[(FLOW, PAY)], cx).await;
    desk.open_path(FLOW).await;
    desk.press("x");
    let note = format!(
        "Label value=\"This repository pins no version of delurio, so these findings are this app's {VERSION}."
    );
    desk.when(Desk::tree, |tree| tree.contains(&note));
    assert!(desk.rows("Problems").iter().all(|row| row.contains(", from ")));
}

#[gpui_kit::test]
async fn the_outline_names_every_state_with_its_lines_and_follows_the_text(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    let outline = |desk: &mut Desk| desk.rows("Outline");
    let rows = desk.when(outline, |rows| !rows.is_empty());
    let names = [
        "asking, state, lines 7 to 9",
        "PAY, event, lines 9 to 9",
        "alone, state, lines 10 to 13",
        "BACK, event, lines 13 to 13",
        "paid, state, lines 14 to 14",
    ];
    assert_eq!(rows, names);

    desk.press("enter");
    desk.when(outline, |rows| rows[0] == "asking, state, lines 8 to 10");

    desk.press(&main_key("shift-o"));
    desk.press("down down");
    assert_eq!(desk.keyboard(), "ListBoxOption \"alone, state, lines 11 to 14\"");
    desk.press("enter");
    assert_eq!(desk.caret(), (10, 7));

    desk.open_path(UI).await;
    assert_eq!(desk.when(outline, |rows| rows.len() == 1), ["title, node, lines 7 to 7"]);
    desk.open_path("öde/catalog/tr.json").await;
    desk.when(Desk::tree, |tree| tree.contains("description=\"This file gives no names.\""));
}

#[gpui_kit::test]
async fn the_outline_keeps_names_in_every_script(cx: &mut TestAppContext) {
    let order = PAY.replace("asking", "başla").replace("alone", "yalnız").replace("PAY:", "GİT日本:");
    let mut desk = Desk::judged(&[("delurio.yaml", &pinned()), (FLOW, &order)], cx).await;
    desk.open_path(FLOW).await;
    let rows = desk.when(|desk| desk.rows("Outline"), |rows| !rows.is_empty());
    let first = ["başla, state, lines 7 to 9", "GİT日本, event, lines 9 to 9", "yalnız, state, lines 10 to 13"];
    assert_eq!(rows[..3], first);
    desk.press(&main_key("shift-o"));
    desk.press("down enter");
    // after the name, whose characters are two and three bytes
    assert_eq!(desk.caret(), (8, 15));
}

#[gpui_kit::test]
async fn references_are_listed_with_their_lines_and_go_along_with_edits(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    caret_to(&mut desk, 13, 3);
    desk.press("shift-f12");
    let references = |desk: &mut Desk| desk.rows("References");
    let rows = desk.when(references, |rows| !rows.is_empty());
    let pays = "on: { PAY: { target: paid } } # ğşıİ 日本語 😀";
    let shows = "title: { type: heading, name: { literal: \"ğşıİ 日本語 😀\" }, in: [asking, paid] }";
    assert_eq!(
        rows,
        [
            format!("{FLOW} 9:26: {pays}"),
            format!("{FLOW} 14:3: paid: {{ type: final, title: Ödendi }}"),
            format!("{UI} 7:74: {shows}"),
        ]
    );
    assert_eq!(desk.keyboard(), format!("ListBoxOption \"{}\"", rows[0]));

    // the file of the last one is not open yet
    desk.press("end enter");
    desk.when(Desk::keyboard, |keyboard| *keyboard == format!("MultilineTextInput \"{UI}\""));
    let after = "  title: { type: heading, name: { literal: \"ğşıİ 日本語 😀\" }, in: [asking, paid".chars().count();
    assert_eq!(desk.when(Desk::caret, |caret| caret.0 == 6), (6, after));

    desk.press(FILE_START);
    desk.press("enter");
    assert_eq!(references(&mut desk)[2], format!("{UI} 8:74: {shows}"));

    // where there is no name, the list says so
    desk.press(FILE_START);
    desk.press("shift-f12");
    desk.when(Desk::tree, |tree| tree.contains("description=\"Nothing is known of the place the caret was on.\""));
}

#[gpui_kit::test]
async fn the_panels_with_rows_in_them(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    desk.press(FILE_END);
    desk.press("#");
    desk.press(&main_key("s"));
    desk.when(|desk| desk.rows("Problems"), |rows| rows.iter().any(|row| row.starts_with("T2: state alone")));
    desk.when(|desk| desk.rows("Outline"), |rows| !rows.is_empty());
    caret_to(&mut desk, 13, 3);
    desk.press("shift-f12");
    desk.when(|desk| desk.rows("References"), |rows| !rows.is_empty());
    let [problems, outline, references] =
        ["Problems", "Outline", "References"].map(|name| desk.tree_of(&format!("Region \"{name}\"")));
    insta::assert_snapshot!(format!("{problems}\n{outline}\n{references}"));
}

/// How many states of [`many`] nothing leads to, each a problem of its own.
const ALONE: usize = 2000;

/// The problem of the state `nth`, from 0.
fn alone(nth: usize) -> String {
    format!(
        "T2: state alone{nth} is reached by no situation the flow starts in: no transition leads to it (SPEC.md §2) \
         (state-unreachable, {FLOW} {}:3)",
        nth + 9
    )
}

/// A folder with 2,000 problems, all listed.
async fn many(cx: &mut TestAppContext) -> Desk {
    let mut flow = "schema: delurio-graph/0\nkind: flow\nid: shop.pay\ntitle: Pay\ninitial: asking\nstates:\n  \
                    asking: { title: Asking, on: { PAY: { target: paid } } }\n  paid: { type: final, title: Paid }\n"
        .to_owned();
    for nth in 0..ALONE {
        writeln!(flow, "  alone{nth}: {{ title: Alone, on: {{ BACK: {{ target: asking }} }} }}")
            .expect("a string takes any text");
    }
    let mut desk = Desk::judged(&[("delurio.yaml", &pinned()), (FLOW, &flow)], cx).await;
    desk.open_path("delurio.yaml").await;
    desk.press(FILE_END);
    desk.press("#");
    desk.press(&main_key("s"));
    desk.when_within(Duration::from_mins(1), |desk| desk.rows("Problems").len(), |count| *count == ALONE);
    desk
}

/// Whether the row `nth` of the problems is in the part of the list that is on screen.
fn is_on_screen(desk: &mut Desk, nth: usize) -> bool {
    desk.cx.update(|window, _| {
        let panel = window.within("Problems");
        let list = panel.find("list").bounds();
        panel
            .try_find(("row", nth))
            .map(|row| row.bounds())
            .is_some_and(|row| row.top() >= list.top() && row.bottom() <= list.bottom())
    })
}

#[gpui_kit::test]
async fn the_last_of_2000_problems_is_found_brought_into_view_and_pressed(cx: &mut TestAppContext) {
    let mut desk = many(cx).await;
    let last = ALONE - 1;
    let tree = desk.tree_of("ListBox \"Problems\"");
    assert!(tree.lines().next().is_some_and(|list| list.ends_with(&format!(" size_of_set={ALONE}"))), "{tree:.300}");
    let row = tree.lines().last().expect("the list has rows");
    assert!(row.contains(&format!("{:?}", alone(last))), "{row}");
    assert!(row.contains(&format!("position_in_set={last}")), "{row}");
    let seen = (0..ALONE).filter(|nth| is_on_screen(&mut desk, *nth)).count();
    assert!((1..100).contains(&seen), "{seen} rows are on screen");
    assert!(!is_on_screen(&mut desk, last));

    // without a place AT-SPI has no way to ask for a row, and one that is not on screen may not say it is
    let rows = desk.heights_of("ListBoxOption");
    assert_eq!(rows.len(), ALONE);
    let (top, bottom) = desk.cx.update(|window, _| {
        let bounds = window.within("Problems").find("list").bounds();
        let at = |length: Pixels| f64::from(f32::from(length) * window.scale_factor());
        (at(bounds.top()), at(bounds.bottom()))
    });
    let within = rows.iter().filter(|row| row.0 >= top && row.1 <= bottom).count();
    assert_eq!(within, seen, "the tree says the same rows are on screen");

    let (keyboard, node) = (desk.keyboard(), desk.node("ListBoxOption", &alone(last)));
    desk.ask(Action::ScrollIntoView, node);
    assert!(is_on_screen(&mut desk, last));
    assert_eq!(desk.keyboard(), keyboard, "the keyboard stays where it is");
    assert_eq!(desk.node("ListBoxOption", &alone(last)), node, "it is the same row");

    desk.ask(Action::Click, node);
    desk.when(Desk::keyboard, |keyboard| *keyboard == format!("MultilineTextInput \"{FLOW}\""));
    assert_eq!(desk.when(Desk::caret, |caret| caret.0 > 0), (last + 8, 11));
}

#[gpui_kit::test]
async fn a_problem_out_of_sight_is_pressed_where_it_is(cx: &mut TestAppContext) {
    let mut desk = many(cx).await;
    assert!(!is_on_screen(&mut desk, 1000));
    let node = desk.node("ListBoxOption", &alone(1000));
    desk.ask(Action::Click, node);
    desk.when(Desk::keyboard, |keyboard| *keyboard == format!("MultilineTextInput \"{FLOW}\""));
    assert_eq!(desk.when(Desk::caret, |caret| caret.0 > 0), (1008, 11));
}

#[gpui_kit::test]
async fn problems_that_say_another_age_stay_where_they_were_scrolled_to(cx: &mut TestAppContext) {
    let mut desk = many(cx).await;
    desk.open_path(FLOW).await;
    let node = desk.node("ListBoxOption", &alone(1000));
    desk.ask(Action::ScrollIntoView, node);
    desk.press(FILE_END);
    desk.press("#");
    desk.when(|desk| desk.rows("Problems"), |rows| rows.len() == ALONE && !rows[1000].starts_with("T2: "));
    assert!(is_on_screen(&mut desk, 1000));
}

#[gpui_kit::test]
async fn a_line_out_of_sight_is_brought_into_view_and_the_caret_stays(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&["long.yaml"], cx).await;
    // the first lines wrap, so a line is further down than its number says
    let text = (0..3000).fold(String::new(), |text, n| {
        let more = if n < 50 { " word".repeat(100) } else { String::new() };
        text + &format!("line{n}: öde 日本語{more}\n")
    });
    let view = desk.view.clone();
    desk.cx.update(|window, cx| view.update(cx, |view, cx| view.open_file("two.yaml", text, window, cx)));
    desk.draw();
    let caret = desk.caret();
    for nth in [2999, 60, 1500, 51] {
        let is_on_screen = |desk: &mut Desk| {
            let view = desk.view.clone();
            desk.cx.update(|_, cx| view.read(cx).front_file().expect("a file is open").read(cx).is_on_screen(nth, cx))
        };
        assert!(!is_on_screen(&mut desk), "{nth}");
        let run = desk.node("TextRun", &format!("line{nth}: öde 日本語\n"));
        desk.ask(Action::ScrollIntoView, run);
        assert!(is_on_screen(&mut desk), "{nth}");
    }
    assert_eq!(desk.caret(), caret);
}

#[gpui_kit::test]
#[ignore = "times frames, so it needs a machine at rest; run: CARGO_PROFILE_DEV_OPT_LEVEL=2 cargo test \
            -p delurio-desktop --test it scroll_at_50 -- --ignored --nocapture"]
async fn the_2000_problems_scroll_at_50_frames_a_second(cx: &mut TestAppContext) {
    let mut desk = many(cx).await;
    let position = desk.cx.update(|window, _| window.within("Problems").find("list").bounds().center());
    let mut took: Vec<_> = (0..200)
        .map(|nth| {
            let delta = ScrollDelta::Pixels(point(px(0.), px(if nth < 100 { -60. } else { 60. })));
            let started = Instant::now();
            desk.cx.simulate_event(ScrollEvent { position, delta, ..Default::default() });
            started.elapsed()
        })
        .collect();
    took.sort();
    println!("a frame: half within {:?}, 95 % within {:?}, the longest {:?}", took[100], took[190], took[199]);
    assert!(took[190] <= Duration::from_millis(20));
}

#[gpui_kit::test]
async fn a_folder_is_said_to_have_no_findings_only_once_it_was_checked(cx: &mut TestAppContext) {
    let reached = PAY.replace("PAY: { target: paid }", "PAY: { target: paid }, WAIT: { target: alone }");
    let mut desk = Desk::judged(&[("delurio.yaml", &pinned()), (FLOW, &reached)], cx).await;
    desk.open_path("delurio.yaml").await;
    let said = |desk: &mut Desk| {
        let tree = desk.tree();
        (tree.contains("Not checked yet. The whole folder"), tree.contains("No findings. The whole folder"))
    };
    desk.when(said, |said| *said == (true, false));
    desk.press(FILE_END);
    desk.press("#");
    desk.press(&main_key("s"));
    desk.when(said, |said| *said == (false, true));
}

#[gpui_kit::test]
async fn a_pin_that_is_put_right_and_saved_has_the_folder_checked(cx: &mut TestAppContext) {
    // the graphs are in a folder of their own, so the pin is not among them
    let pin = |version: &str| format!("delurio: {version}\ngraphs: [öde]\n");
    let mut desk = Desk::judged(&[("delurio.yaml", &pin("0.28.0")), (FLOW, PAY)], cx).await;
    desk.open_path("delurio.yaml").await;
    desk.press("end backspace backspace backspace backspace");
    for key in VERSION.strip_prefix("0.").expect("this version is 0.something").chars() {
        desk.press(&key.to_string());
    }
    // at once, while the pins are read
    desk.press(&main_key("s"));
    assert_eq!(desk.text(), pin(VERSION));
    desk.when(|desk| desk.rows("Problems"), |rows| rows.iter().any(|row| row.starts_with("T2: state alone")));
}

#[gpui_kit::test]
async fn the_line_of_a_problem_one_goes_to_stays_above_what_is_said_of_it(cx: &mut TestAppContext) {
    let mut desk = many(cx).await;
    let last = ALONE - 1;
    for nth in [300, 1000, last] {
        let node = desk.node("ListBoxOption", &alone(nth));
        desk.ask(Action::Click, node);
        let line = nth + 8;
        desk.when(Desk::caret, |caret| caret.0 == line);
        desk.when(|desk| desk.tree_of("TabPanel"), |tree| tree.contains(&format!("state alone{nth} is reached")));
        desk.draw();
        let view = desk.view.clone();
        let is_seen =
            desk.cx.update(|_, cx| view.read(cx).front_file().expect("a file is open").read(cx).is_on_screen(line, cx));
        assert!(is_seen, "line {line}");
    }
}
