//! What is found in the folder's graphs, shown where it is: F(desktop.local.edit)
//! `findings-in-three-tiers-with-their-age`.

use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};

use delurio_core::check::{CheckResult, VERSION};
use gpui_kit::TestAppContext;

use crate::support::{Desk, FILE_END, FILE_START, checked_by, main_key};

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
async fn a_finding_comes_on_a_pause_on_a_save_and_as_one_types(cx: &mut TestAppContext) {
    let (mut desk, hold) = Desk::judged_held(&[("delurio.yaml", &pinned()), (FLOW, PAY)], cx).await;
    desk.open_path(FLOW).await;
    assert_eq!(desk.marks(), []);
    let unreached = |said: &str| {
        let only = mark("alone", &format!("{said}: {UNREACHED}"));
        move |marks: &[(String, String)]| marks == [only.clone()]
    };

    // the first check on a pause runs however slow the machine is; after one of over 2 s the next waits for a save
    go_to_alone(&mut desk);
    desk.press("space");
    desk.marks_when(unreached("T1"));

    // a check older than the text says so, until the next one
    hold.on();
    desk.press("#");
    desk.marks_when(unreached("T1, under a minute old"));
    hold.off();
    desk.press(&main_key("s"));
    desk.marks_when(unreached("T2"));

    desk.press(FILE_START);
    desk.press("x");
    let missing = mark("xschema", "T0: the file: \"schema\" is missing (schema)");
    desk.marks_when(|marks| marks.contains(&missing));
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
    let from = format!(", from {VERSION}, no pin: ");
    let marks = desk.marks_when(|marks| !marks.is_empty());
    assert!(marks.iter().all(|(_, words)| words[2..].starts_with(&from)), "{marks:#?}");
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_folder_pinned_to_another_version_is_not_judged_and_says_so(cx: &mut TestAppContext) {
    let pin = "delurio: 0.28.0\ngraphs: [.]\n";
    let mut desk = Desk::judged(&[("delurio.yaml", pin), (FLOW, PAY)], cx).await;
    desk.when(Desk::tree, |tree| tree.contains("Alert \"0.28.0, which this repository pins, couldn't be downloaded. "));
    desk.open_path(FLOW).await;
    desk.press("x backspace");
    assert_eq!((desk.marks(), desk.rows("Problems")), (vec![], vec![]));
    desk.open_path("delurio.yaml").await;

    // the pin edited to this app's version, saved or not: from now on it judges
    desk.press("end backspace backspace backspace backspace");
    let minor = VERSION.strip_prefix("0.").expect("this version is 0.something");
    for key in minor.chars() {
        desk.press(&key.to_string());
    }
    desk.when(Desk::tree, |tree| !tree.contains("Alert "));
    desk.open_path(FLOW).await;
    desk.press("x");
    desk.marks_when(says("T0: "));
}

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_check_that_cannot_run_says_so_and_the_text_is_judged_on(cx: &mut TestAppContext) {
    let mut desk =
        Desk::judged_by(checked_by("/nowhere/delurio"), &[("delurio.yaml", &pinned()), (FLOW, PAY)], cx).await;
    desk.open_path(FLOW).await;
    desk.press("space");
    desk.press(&main_key("s"));
    // the pause's check and the save's each say it on the one line; which is last there is up to the machine
    desk.when(Desk::tree, |tree| {
        ["T1", "T2"].iter().any(|tier| tree.contains(&format!("Status \"{tier}: the check could not be started")))
    });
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

/// Its screens, which name a state it does not have after characters of one, two, three and four bytes.
const UI: &str = "\
schema: delurio-graph/0
kind: ui
id: shop.pay.ui
flow: shop.pay
catalog: catalog/tr.json
nodes:
  # 😀 ğşıİ 日本語
  title: { type: heading, name: { literal: \"ğşıİ 日本語 😀\" }, in: [yok, asking] }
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
    desk.press("down down down down down down down end left left left");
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
    desk.marks_when(|marks| !says("T0")(marks));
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

/// What a finding is, however it is told: its line and its UTF-16 column from 0, its rule and its message.
type Is = (usize, usize, String);

/// What is marked in the file in front once it is as `whole`, with none of it older than the text.
#[track_caller]
fn same(desk: &mut Desk, tier: &str, whole: &[Is]) {
    // what one key already finds keeps its tier, so only a finding of a check says that the check has run
    let checked = |marks: &[Is]| marks.iter().any(|(.., words)| words.starts_with(tier));
    let by_a_key = |marks: &[Is]| marks.iter().all(|(.., words)| words.starts_with("T0: "));
    let marks = desk.when(marks_by_place, |marks| !marks.is_empty() && (checked(marks) || by_a_key(marks)));
    let mut found: Vec<Is> = marks
        .into_iter()
        .map(|(line, column, words)| (line, column, words.split_once(": ").expect("its tier is first").1.to_owned()))
        .collect();
    found.sort();
    assert_eq!(found, whole);
}

fn marks_by_place(desk: &mut Desk) -> Vec<Is> {
    let text = desk.text();
    let marks = desk.marked();
    let place = |at: usize| {
        let line = text[..at].rsplit('\n').next().unwrap_or_default();
        (text[..at].matches('\n').count(), line.encode_utf16().count())
    };
    marks.into_iter().map(|(bytes, words)| (place(bytes.start).0, place(bytes.start).1, words)).collect()
}

/// What the whole check finds in a file, run here on the disk with no server, no child and no window.
fn check(found: &[CheckResult], file: &Path) -> Vec<Is> {
    // the check names a file from the folder it runs in
    let real = |path: &Path| path.canonicalize().expect("a file that is there");
    let of_file = found.iter().filter(|found| real(Path::new(&found.file)) == real(file));
    let is = |found: &CheckResult| (found.line - 1, found.column - 1, format!("{} ({})", found.message, found.rule));
    let mut found: Vec<Is> = of_file.map(is).collect();
    found.sort();
    found
}

/// An order whose names are no names of a graph, and stand among characters of every length.
const ORDER: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.order
title: Sipariş 日本語
initial: başla
states:
  başla: { title: \"ğşıİ 日本語 😀\", onn: {}, on: { GİT: { target: bitti } } }
  yalnız: { title: \"😀 İ\", on: { GERİ: { target: başla } } } # 注文 😀 ş
  bitti: { type: final, title: Bitti }
";

#[gpui_kit::test]
#[cfg_attr(windows, ignore = "delurio-core reads no path with a drive letter yet")]
async fn a_file_shows_what_the_whole_check_finds_in_it(cx: &mut TestAppContext) {
    // a unit that cannot be loaded is checked no further, so the screens have a flow of their own
    let screens = PAY.replace("shop.pay", "shop.till");
    let ui = UI.replace("shop.pay", "shop.till");
    let files = [
        ("delurio.yaml", &*pinned()),
        ("kasa/flow.yaml", &*screens),
        ("kasa/catalog/tr.json", "{}\n"),
        (FLOW, PAY),
        ("kasa/ui.yaml", &*ui),
        ("sipariş/flow.yaml", ORDER),
    ];
    let mut desk = Desk::judged(&files, cx).await;
    let root = desk.path("");
    let root = root.to_str().expect("a path in Unicode").trim_end_matches('/').to_owned();
    let whole = delurio_core::check::check_folders(std::slice::from_ref(&root), Some(&root)).results;
    for (file, _) in &files[3..] {
        let whole = check(&whole, &desk.path(file));
        assert!(!whole.is_empty(), "{file} proves nothing");
        desk.open_path(file).await;
        // the edit changes no finding
        desk.press("down up end space");
        same(&mut desk, "T1: ", &whole);
        desk.press(&main_key("s"));
        same(&mut desk, "T2: ", &whole);
    }
}

#[gpui_kit::test]
#[ignore = "takes minutes, and needs delurio and a folder of graphs pinned to this version; run: \
            DELURIO=<binary> GRAPHS=<folder> cargo test -p delurio-desktop --test it own_graphs -- --ignored"]
async fn own_graphs_show_what_delurio_check_finds(cx: &mut TestAppContext) {
    let asked = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not said"));
    let (delurio, graphs) = (asked("DELURIO"), asked("GRAPHS"));
    let check = std::process::Command::new(&delurio).args(["check", "--format", "sarif"]).current_dir(&graphs).output();
    let sarif = String::from_utf8(check.expect("the check runs").stdout).expect("its findings are Unicode");
    let found = delurio_check::sarif::read(&sarif, &graphs).expect("its findings are read");
    let mut whole: BTreeMap<String, Vec<Is>> = BTreeMap::new();
    for one in found.results {
        let file = Path::new(&one.file).strip_prefix(&graphs).expect("a file of the folder").to_str().expect("Unicode");
        let is = (one.line - 1, one.column - 1, format!("{} ({})", one.message, one.rule));
        whole.entry(file.to_owned()).or_default().push(is);
    }
    let mut desk = Desk::judged_in(checked_by(&delurio), Path::new(&graphs), cx).await;
    let count: usize = whole.values().map(Vec::len).sum();
    println!("{count} findings in {} files", whole.len());

    let now = |desk: &mut Desk| {
        let mut marks = marks_by_place(desk);
        for (.., words) in &mut marks {
            *words = words.split_once(": ").expect("its tier is first").1.to_owned();
        }
        marks.sort();
        marks
    };
    let is_new = |marks: &[Is], tier: &str| marks.iter().any(|(.., words)| words.starts_with(tier));
    let (mut unlike, mut aged) = (Vec::new(), Vec::new());
    for (nth, (file, whole)) in whole.iter_mut().enumerate() {
        whole.sort();
        desk.open_path(file).await;
        if nth == 0 {
            // the folder's check, once: it finds what is in every file
            desk.press(FILE_END);
            desk.press("space");
            desk.press(&main_key("s"));
            desk.when_within(Duration::from_mins(5), marks_by_place, |marks| is_new(marks, "T2: "));
        }
        let saved = now(&mut desk);
        desk.press(FILE_END);
        desk.press("space");
        // a unit whose check takes more than two seconds is checked at a save alone, and what it has says its age
        let edited = Instant::now();
        let marks = desk.when(marks_by_place, |marks| is_new(marks, "T1: ") || edited.elapsed().as_secs() > 10);
        if !is_new(&marks, "T1: ") {
            assert!(marks.iter().all(|(.., words)| words.contains(" old")), "{file}: {marks:#?}");
            aged.push(file);
        }
        let paused = now(&mut desk);
        if saved != *whole || paused != *whole {
            unlike.push((file, saved, paused, whole));
        }
    }
    println!("{} files differ; checked at a save alone: {aged:?}", unlike.len());
    assert!(unlike.is_empty(), "{unlike:#?}");
}
