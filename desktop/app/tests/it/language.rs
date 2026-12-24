//! What is found in the folder's graphs, shown where it is: F(desktop.local.edit)
//! `findings-in-three-tiers-with-their-age`.

use delurio_core::check::VERSION;
use gpui_kit::TestAppContext;

use crate::support::{Desk, main_key};

const FLOW: &str = "pay/flow.yaml";

/// Paying in a shop. Nothing leads to `yalnız`, which only a whole check finds.
const PAY: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.pay
title: Öde 日本語
initial: asking
states:
  asking:
    title: Sor
    on:
      PAY: { target: paid }
  alone:
    title: Yalnız 日本語
    on:
      BACK: { target: asking }
  paid:
    type: final
    title: Ödendi
";

fn pinned() -> String {
    format!("delurio: {VERSION}\ngraphs: [.]\n")
}

const UNREACHED: &str = "state alone is reached by no situation the flow starts in: no transition leads to it \
                         (SPEC.md §2) (state-unreachable)";

/// The folder with that flow, open.
async fn shop(cx: &mut TestAppContext) -> Desk {
    let mut desk = Desk::judged(&[("delurio.yaml", &pinned()), (FLOW, PAY)], cx).await;
    desk.open_path(FLOW).await;
    desk
}

fn mark(on: &str, words: &str) -> (String, String) {
    (on.to_owned(), words.to_owned())
}

fn says(words: &'static str) -> impl Fn(&[(String, String)]) -> bool {
    move |marks| marks.iter().any(|(_, said)| said.starts_with(words))
}

/// Moves the caret to the end of the line with `alone`.
fn go_to_alone(desk: &mut Desk) {
    desk.press("down down down down down down down down down down end");
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_finding_comes_as_one_types_on_a_pause_and_on_a_save(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    assert_eq!(desk.marks(), []);

    desk.press("x");
    let missing = mark("xschema", "T0: the file: \"schema\" is missing (schema)");
    assert!(desk.marks_when(|marks| !marks.is_empty()).contains(&missing));

    desk.press("backspace");
    assert_eq!(desk.marks_when(says("T1")), [mark("alone", &format!("T1: {UNREACHED}"))]);

    // a check older than the text says so, until the next one
    go_to_alone(&mut desk);
    desk.press("space #");
    assert_eq!(desk.marks_when(says("T1, ")), [mark("alone", &format!("T1, under a minute old: {UNREACHED}"))]);
    desk.press(&main_key("s"));
    assert_eq!(desk.marks_when(says("T2: ")), [mark("alone", &format!("T2: {UNREACHED}"))]);
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_finding_is_read_as_the_caret_enters_its_line(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    desk.press(&main_key("s"));
    desk.press("space backspace");
    desk.marks_when(says("T1: "));
    assert!(!desk.tree().contains("Status"));

    go_to_alone(&mut desk);
    insta::assert_snapshot!(desk.tree_of("TabPanel"));
    desk.press("down");
    assert!(!desk.tree().contains("Status"));
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn with_no_pin_every_finding_names_the_version_it_is_from(cx: &mut TestAppContext) {
    let mut desk = Desk::judged(&[(FLOW, PAY)], cx).await;
    desk.open_path(FLOW).await;
    desk.press("x");
    let from = format!("T0, from {VERSION}, no pin: ");
    let marks = desk.marks_when(|marks| !marks.is_empty());
    assert!(marks.iter().all(|(_, words)| words.starts_with(&from)), "{marks:#?}");
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_folder_pinned_to_another_version_is_not_judged_and_says_so(cx: &mut TestAppContext) {
    let pin = "delurio: 0.28.0\ngraphs: [.]\n";
    let mut desk = Desk::judged(&[("delurio.yaml", pin), (FLOW, PAY)], cx).await;
    desk.when(Desk::tree, |tree| tree.contains("pins 0.28.0"));
    desk.open_path("delurio.yaml").await;
    let marks = desk.marks_when(|marks| !marks.is_empty());
    assert!(marks[0].1.contains("0.28.0") && !marks[0].1.starts_with('T'), "{marks:#?}");

    // the pin edited to this app's version, saved or not: from now on it judges
    desk.press("end backspace backspace backspace backspace");
    let minor = VERSION.strip_prefix("0.").expect("this version is 0.something");
    for key in minor.chars() {
        desk.press(&key.to_string());
    }
    desk.marks_when(<[_]>::is_empty);
    desk.open_path(FLOW).await;
    desk.press("x");
    desk.marks_when(says("T0: "));
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_check_that_cannot_run_says_so_and_the_text_is_judged_on(cx: &mut TestAppContext) {
    let mut desk = Desk::judged_by("/nowhere/delurio", &[("delurio.yaml", &pinned()), (FLOW, PAY)], cx).await;
    desk.open_path(FLOW).await;
    desk.press("space");
    desk.press(&main_key("s"));
    desk.when(Desk::tree, |tree| tree.contains("Status \"T2: the check could not be started"));
    desk.press("x");
    desk.marks_when(says("T0: "));
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn what_a_check_found_in_a_file_is_there_when_it_is_opened(cx: &mut TestAppContext) {
    let mut desk = Desk::judged(&[("delurio.yaml", &pinned()), (FLOW, PAY), ("notes.yaml", "a: 1\n")], cx).await;
    desk.open_path("notes.yaml").await;
    desk.press("#");
    desk.press(&main_key("s"));
    // the check has no news of a file that is not open: open it until it does
    desk.open_path(FLOW).await;
    assert_eq!(desk.marks_when(says("T2: ")), [mark("alone", &format!("T2: {UNREACHED}"))]);
    desk.press(&main_key("w"));
    desk.open_path(FLOW).await;
    assert_eq!(desk.marks_when(says("T2: ")).len(), 1);
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_file_that_changed_on_disk_is_judged_as_it_is_there(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    std::fs::write(desk.path(FLOW), PAY.replace("kind: flow", "kind: flaw")).expect("the file can be written");
    desk.come_back();
    let marks = desk.marks_when(says("T0: "));
    assert!(marks.iter().any(|(on, _)| on.contains("flaw")), "{marks:#?}");
}

/// The screens of that flow.
const UI: &str = "\
schema: delurio-graph/0
kind: ui
id: shop.pay.ui
flow: shop.pay
nodes:
  # 😀 ğşıİ 日本語
  heading: { type: text, text: Öde, in: [asking] }
";

/// What is selected in the file in front, and the file.
fn selected(desk: &mut Desk) -> (String, String) {
    let view = desk.view.clone();
    desk.cx.update(|_, cx| {
        let file = view.read(cx).front_file().expect("a file is open").read(cx);
        (file.path().to_string(), file.selected(cx).to_string())
    })
}

/// The names offered at the caret.
fn offered(desk: &mut Desk) -> Vec<String> {
    let tree = desk.tree();
    let menu = tree.lines().skip_while(|line| !line.starts_with("  List "));
    let names = menu.filter_map(|line| line.trim_start().strip_prefix("MenuItem \""));
    names.map(|line| line.split('"').next().unwrap_or_default().to_owned()).collect()
}

const NONE: [&str; 0] = [];

/// Moves the caret into `paid` of `PAY: { target: paid }`.
const TO_PAID: &str = "down down down down down down down down down end left left left";

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn f12_goes_to_where_a_name_is_given(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    desk.press(TO_PAID);
    desk.press("f12");
    let there = desk.when(selected, |(_, words)| !words.is_empty());
    assert_eq!(there, (FLOW.to_owned(), "paid".to_owned()));
    // the one that gives it, not the one that names it
    desk.press("left");
    assert_eq!(desk.caret(), (14, 2));
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn f12_opens_the_file_a_name_is_given_in(cx: &mut TestAppContext) {
    let mut desk = Desk::judged(&[("delurio.yaml", &pinned()), (FLOW, PAY), ("pay/ui.yaml", UI)], cx).await;
    desk.open_path("pay/ui.yaml").await;
    // on `asking` of the last line, after a comment whose characters are of every length
    desk.press("down down down down down down end left left left");
    desk.press("f12");
    let there = desk.when(selected, |(file, words)| file == FLOW && !words.is_empty());
    assert_eq!(there.1, "asking");
    assert_eq!(desk.tabs(), [("pay/ui.yaml".to_owned(), false), (FLOW.to_owned(), true)]);
    assert_eq!(desk.keyboard(), format!("MultilineTextInput \"{FLOW}\""));
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_name_is_offered_as_one_types_it(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    desk.press(TO_PAID);
    desk.press("right backspace backspace i");
    assert_eq!(desk.when(offered, |names| !names.is_empty()), ["paid"]);
    desk.press("enter");
    desk.when(Desk::text, |text| text == PAY);

    // the whole name typed leaves nothing to choose
    desk.press("backspace d");
    desk.marks_when(<[_]>::is_empty);
    assert_eq!(offered(&mut desk), NONE);
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn every_name_that_fits_is_offered_by_key(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    desk.press(TO_PAID);
    desk.press("right backspace backspace backspace backspace ctrl-space");
    // in the order the flow gives them
    assert_eq!(desk.when(offered, |names| !names.is_empty()), ["asking", "alone", "paid"]);
    let said = "Status \"3 names offered: asking, alone, paid\"";
    assert!(desk.tree().contains(said), "a screen reader is told: {}", desk.tree());
    desk.press("escape");
    assert_eq!(offered(&mut desk), NONE);
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_name_says_what_it_is(cx: &mut TestAppContext) {
    let mut desk = shop(cx).await;
    desk.press(TO_PAID);
    desk.press(&main_key("i"));
    let words = "state paid · flow shop.pay\\nÖdendi\\nan exit (type: final)";
    desk.when(Desk::tree, |tree| tree.contains(&format!("Status \"{words}")));

    // told until the caret moves, and that there is nothing to tell too
    desk.press("home");
    assert!(!desk.tree().contains("Status"));
    desk.press(&main_key("i"));
    desk.when(Desk::tree, |tree| tree.contains("Status \"Nothing is known of this place.\""));
    desk.press("f12");
    desk.when(Desk::tree, |tree| tree.contains("Status \"This is given nowhere in the folder.\""));
}
