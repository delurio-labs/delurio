//! What the side panels list: F(desktop.local.edit) `problems`, `outline` and `references`.

use delurio_core::check::VERSION;
use gpui_kit::TestAppContext;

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
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn the_problems_of_every_file_are_listed_and_lead_to_their_place(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    assert!(desk.tree().contains("No findings. The whole folder is checked each time a file is saved."));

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
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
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
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn with_no_pin_the_problems_say_whose_they_are(cx: &mut TestAppContext) {
    let mut desk = Desk::judged(&[(FLOW, PAY)], cx).await;
    desk.open_path(FLOW).await;
    desk.press("x");
    let note =
        format!("Label \"This repository pins no version of delurio, so these findings are this app's {VERSION}.");
    desk.when(Desk::tree, |tree| tree.contains(&note));
    assert!(desk.rows("Problems").iter().all(|row| row.contains(", from ")));
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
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
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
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
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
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
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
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
