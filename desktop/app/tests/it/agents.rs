//! The Agents screen, F(desktop.agents.watch), over records written by hand.

use std::{
    fs::OpenOptions,
    io::Write as _,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use delurio_desktop::{agents, views::Screen};
use delurio_record::{Checkout, Record};
use gpui_kit::{TestAppContext, accesskit::Action};
use serde_json::{Value, json};

use crate::support::{Desk, git, main_key};

const ORDER: &str = "cafe/order.yaml";
const TITLE: &str = "Heading \"Agents\"";
const AT_WORK: &str = "ListBox \"At work\"";
const FINISHED: &str = "ListBox \"Finished\"";
const MINUTE: u64 = 60_000;

/// A record, a line of it at a time.
pub struct Kept {
    pub dir: tempfile::TempDir,
    record: Record,
}

impl Kept {
    /// One the app shows from now on.
    pub fn shown_in(desk: &mut Desk) -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        let record = Record::in_folder(dir.path().join("delurio"));
        let shown = record.clone();
        desk.cx.update(|_, cx| agents::read_from(shown, cx));
        Self { dir, record }
    }

    pub fn file(&self) -> PathBuf {
        self.record.file()
    }

    pub fn write(&self, line: &str) {
        let file = self.record.file();
        std::fs::create_dir_all(file.parent().expect("it is in a folder")).expect("its folder");
        let mut file = OpenOptions::new().create(true).append(true).open(file).expect("the record");
        writeln!(file, "{line}").expect("a line of it");
    }

    /// An act that began so many minutes ago, with more said of it, or less where that is null.
    pub fn act(&self, id: &str, folder: &Path, minutes: u64, more: Value) {
        let Checkout { folder, git_common_dir, .. } = Checkout::of(folder);
        let mut act = json!({
            "v": 1, "at": ago(minutes), "event": "act", "act": id,
            "agent": "Claude Code", "session": id, "onBehalfOf": "Ada", "job": "Mend the order form",
            "why": "Two orders were lost", "kind": "changesCode", "repository": folder, "gitCommonDir": git_common_dir,
            "places": [], "touches": [], "evidence": [evidence()],
        });
        let fields = act.as_object_mut().expect("it is one");
        let Value::Object(more) = more else { panic!("what is said of an act has names") };
        fields.extend(more);
        fields.retain(|_, value| !value.is_null());
        self.write(&act.to_string());
    }

    pub fn end(&self, act: &str, minutes: u64, by: &str) {
        self.write(&json!({ "v": 1, "at": ago(minutes), "event": "end", "act": act, "by": by }).to_string());
    }
}

fn evidence() -> Value {
    json!({ "id": "e", "source": "app", "app": "It loses them", "link": "tookFrom", "givenBy": "agent" })
}

pub fn ago(minutes: u64) -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).expect("it is after 1970").as_millis();
    u64::try_from(now).expect("it is long before the end of time") - minutes * MINUTE
}

/// Has the screen look at the record once more.
pub fn look_again(desk: &mut Desk) {
    desk.cx.executor().advance_clock(Duration::from_secs(1));
    desk.draw();
}

pub fn show(desk: &mut Desk) {
    desk.press(&main_key("shift-a"));
}

/// The options of a list, and the one that is selected.
pub fn options(desk: &mut Desk, list: &str) -> (Vec<String>, Option<usize>) {
    let tree = desk.tree_of(list);
    let lines: Vec<_> = tree.lines().filter(|line| line.starts_with("  ListBoxOption \"")).collect();
    let name = |line: &&str| line.split('"').nth(1).unwrap_or_default().to_owned();
    (lines.iter().map(name).collect(), lines.iter().position(|line| line.contains("selected=true")))
}

/// What the screen says of the agent chosen: its job, then each line under it.
fn head(desk: &mut Desk) -> Vec<String> {
    let tree = desk.tree();
    let lines = tree.lines().map(str::trim_start).skip_while(|line| !line.contains("level=2"));
    let said = lines.map_while(|line| line.strip_prefix("Heading ").or_else(|| line.strip_prefix("Label ")));
    said.map(|line| line.split('"').nth(1).unwrap_or_default().to_owned()).collect()
}

fn shop(desk: &mut Desk) -> std::path::PathBuf {
    desk.path("")
}

#[gpui_kit::test]
async fn every_view_leads_to_it_and_back_to_the_text_with_its_edits(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER], cx).await;
    let _kept = Kept::shown_in(&mut desk);
    desk.press("x right");
    let (text, caret) = (desk.text(), desk.caret());
    for view in ["shift-t", "shift-g", "shift-d"] {
        desk.press(&main_key(view));
        let (before, keyboard) = (desk.tree(), desk.keyboard());
        for (screen, name, key) in [(Screen::Agents, "Agents", "shift-a"), (Screen::Graphs, "Graphs", "shift-l")] {
            desk.press(&main_key(key));
            assert_eq!(desk.keyboard(), format!("Heading \"{name}\""), "from {view}");
            let tree = desk.tree();
            assert!(tree.contains(&format!("Main \"{name} in shop\"")), "{tree}");
            assert!(tree.contains(&format!("Tab \"{name}\" on_action=[\"Click\",\"Focus\"] selected=true")), "{tree}");
            assert_eq!(tree.matches("selected=true position_in_set").count(), 1, "one tab is shown: {tree}");
            assert!(!tree.contains(ORDER), "the files are behind it: {tree}");
            assert_eq!(desk.view.clone().read_with(&desk.cx, |view, _| view.screen()), Some(screen));
        }
        desk.press(&main_key(view));
        assert_eq!((desk.tree(), desk.keyboard()), (before, keyboard), "back in {view}");
    }
    desk.press(&main_key("shift-t"));
    assert_eq!((desk.text(), desk.caret()), (text, caret));
}

#[gpui_kit::test]
async fn a_panel_or_a_file_asked_for_brings_the_files_back(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER, "cafe/pay.yaml"], cx).await;
    let _kept = Kept::shown_in(&mut desk);
    for (key, there) in [
        (main_key("1"), "MultilineTextInput \"cafe/pay.yaml\""),
        (main_key("shift-e"), "Tree \"Files\""),
        ("ctrl-tab".to_owned(), "MultilineTextInput \"cafe/order.yaml\""),
    ] {
        show(&mut desk);
        desk.press(&key);
        assert_eq!(desk.keyboard(), there, "{key}");
    }
}

#[gpui_kit::test]
async fn no_key_changes_or_closes_a_file_that_is_behind_it(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER], cx).await;
    let _kept = Kept::shown_in(&mut desk);
    desk.press("x");
    let (text, tabs) = (desk.text(), desk.tabs());
    show(&mut desk);
    for key in ["w", "x", "v", "a", "i"].map(main_key).iter().map(String::as_str).chain(["f2", "f12", "shift-f12", "y"])
    {
        desk.press(key);
        assert_eq!(desk.keyboard(), TITLE, "{key}");
    }
    desk.press(&main_key("1"));
    assert_eq!((desk.text(), desk.tabs()), (text, tabs));
}

#[gpui_kit::test]
async fn it_lists_the_repository_in_every_worktree_and_no_other(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    let kept = Kept::shown_in(&mut desk);
    let shop = shop(&mut desk);
    git(&shop, &["init", "--quiet"]);
    git(&shop, &["commit", "--quiet", "--allow-empty", "--message", "a"]);
    let fix = kept.dir.path().join("trees/fix");
    git(&shop, &["worktree", "add", "--quiet", fix.to_str().expect("a path in Unicode")]);
    let other = kept.dir.path().join("other");
    std::fs::create_dir(&other).expect("a folder");

    kept.act("here", &shop, 5, json!({}));
    kept.act("there", &fix, 3, json!({ "agent": "Codex", "kind": "tests" }));
    kept.act("elsewhere", &other, 1, json!({}));
    show(&mut desk);
    let at_work = [
        "Codex: Mend the order form. Testing for 3 minutes, in trees/fix",
        "Claude Code: Mend the order form. Changing code for 5 minutes, in shop",
    ];
    assert_eq!(options(&mut desk, AT_WORK), (at_work.map(str::to_owned).into(), Some(0)));
}

#[gpui_kit::test]
async fn each_agent_says_what_it_does_and_what_it_rests_on(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    let kept = Kept::shown_in(&mut desk);
    let shop = shop(&mut desk);
    kept.act("a", &shop, 1, json!({ "kind": "editsGraph" }));
    kept.act("b", &shop, 90, json!({ "kind": "reviews", "evidence": [] }));
    kept.act("c", &shop, 100, json!({ "job": null, "kind": "tests" }));
    // it changes code since its second act, and the one before that is over
    kept.act("d1", &shop, 120, json!({ "session": "d", "kind": "tests" }));
    kept.end("d1", 110, "session");
    kept.act("d2", &shop, 30, json!({ "session": "d" }));
    kept.act("d3", &shop, 2, json!({ "session": "d" }));
    // who was started by another stands under it
    kept.act("e", &shop, 0, json!({ "parentSession": "b" }));
    show(&mut desk);
    let at_work = [
        "Claude Code: Mend the order form. Editing a graph for 1 minute, in shop",
        "Claude Code: Mend the order form. Reviewing for 1 hour, in shop. An act has no evidence",
        "Claude Code, subagent: Mend the order form. Changing code for less than a minute, in shop",
        "Claude Code: It didn't say what its job is. Testing for 1 hour, in shop",
        "Claude Code: Mend the order form. Changing code for 30 minutes, in shop",
    ];
    let (listed, chosen) = options(&mut desk, AT_WORK);
    assert_eq!(chosen, Some(0));
    assert_eq!(listed, at_work);
}

#[gpui_kit::test]
async fn those_that_finished_come_after_the_last_one_first(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    let kept = Kept::shown_in(&mut desk);
    let shop = shop(&mut desk);
    kept.act("early", &shop, 50, json!({ "agent": "Early" }));
    kept.end("early", 40, "session");
    kept.act("late", &shop, 60, json!({ "agent": "Late", "evidence": [] }));
    kept.end("late", 10, "session");
    // delurio found these over: when they were is not known
    kept.act("gone", &shop, 20, json!({ "agent": "Gone" }));
    kept.end("gone", 1, "delurio");
    kept.act("silent", &shop, 3000, json!({ "agent": "Silent" }));
    kept.act("works", &shop, 5, json!({ "agent": "Works" }));
    show(&mut desk);
    assert_eq!(options(&mut desk, AT_WORK).0.len(), 1);
    let (finished, chosen) = options(&mut desk, FINISHED);
    let names: Vec<_> = finished.iter().filter_map(|row| row.split(':').next()).collect();
    assert_eq!((names, chosen), (vec!["Late", "Gone", "Early", "Silent"], None));
    assert!(finished[0].ends_with("in shop. An act has no evidence"), "{}", finished[0]);
    assert!(finished[1].contains("Finished some time after "), "{}", finished[1]);
    assert!(!finished[2].contains("some time after"), "{}", finished[2]);
}

#[gpui_kit::test]
async fn the_head_says_the_job_for_whom_and_why_or_that_nobody_said(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    let kept = Kept::shown_in(&mut desk);
    let shop = shop(&mut desk);
    kept.act("said", &shop, 2, json!({}));
    kept.act("unsaid", &shop, 3, json!({ "onBehalfOf": null, "job": null, "why": null }));
    kept.act("done", &shop, 9, json!({ "job": "Read it\nagain" }));
    kept.end("done", 4, "session");
    show(&mut desk);
    insta::assert_snapshot!("head_of_one_at_work", head(&mut desk).join("\n"));
    desk.press("tab down enter");
    insta::assert_snapshot!("head_of_one_that_said_nothing", head(&mut desk).join("\n"));
    desk.press("tab enter");
    let done = head(&mut desk);
    assert_eq!(done[0], "Read it again");
    assert!(done[3].starts_with("Finished ") && done[3].contains(':'), "it says when: {done:?}");
    assert!(options(&mut desk, AT_WORK).1.is_none() && options(&mut desk, FINISHED).1 == Some(0));
}

#[gpui_kit::test]
async fn it_follows_the_record_and_moves_nothing_under_the_reader(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    let kept = Kept::shown_in(&mut desk);
    let shop = shop(&mut desk);
    kept.act("first", &shop, 9, json!({ "agent": "First" }));
    kept.act("second", &shop, 8, json!({ "agent": "Second" }));
    show(&mut desk);
    desk.press("tab down enter");
    let on = |desk: &mut Desk| desk.keyboard().split(':').next().unwrap_or_default().to_owned();
    assert_eq!(on(&mut desk), "ListBoxOption \"First");

    kept.act("third", &shop, 1, json!({ "agent": "Third" }));
    look_again(&mut desk);
    let (at_work, chosen) = options(&mut desk, AT_WORK);
    assert_eq!((at_work.len(), chosen), (3, Some(2)), "a new one came, and the same one is chosen: {at_work:?}");
    assert_eq!(on(&mut desk), "ListBoxOption \"First");

    kept.end("first", 0, "session");
    look_again(&mut desk);
    assert_eq!(options(&mut desk, AT_WORK).1, None);
    assert_eq!(options(&mut desk, FINISHED).1, Some(0), "it stays chosen once it has finished");
    assert_eq!(on(&mut desk), "ListBoxOption \"First", "and the keyboard goes along with it");
    assert!(head(&mut desk)[3].starts_with("Finished "), "{:?}", head(&mut desk));
}

#[gpui_kit::test]
async fn nobody_is_said_only_of_a_record_that_was_read(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    // the app was told of no record
    show(&mut desk);
    assert!(desk.tree().contains("Alert "), "{}", desk.tree());
    desk.press(&main_key("1"));

    let kept = Kept::shown_in(&mut desk);
    show(&mut desk);
    insta::assert_snapshot!("nobody", desk.tree_of("Main").split_once("Heading").expect("it has a title").1);
    let shop = shop(&mut desk);
    kept.write("{ not a line");
    look_again(&mut desk);
    assert!(desk.tree().contains("Alert "), "what cannot be read may have been of this repository: {}", desk.tree());

    std::fs::remove_file(kept.record.file()).expect("it was written");
    kept.act("a", &shop, 1, json!({}));
    desk.press("tab enter");
    assert_eq!(options(&mut desk, AT_WORK).0.len(), 1);
    assert_eq!(desk.keyboard(), TITLE, "the button that had the keyboard is gone");
}

#[gpui_kit::test]
async fn a_record_lost_is_no_empty_one_and_can_be_tried_again(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    let kept = Kept::shown_in(&mut desk);
    let shop = shop(&mut desk);
    kept.act("a", &shop, 1, json!({}));
    show(&mut desk);
    desk.press("tab");
    let file = kept.record.file();
    let aside = file.with_extension("aside");
    std::fs::rename(&file, &aside).expect("it was written");
    std::fs::create_dir(&file).expect("its place is free");
    look_again(&mut desk);
    insta::assert_snapshot!("unreadable", desk.tree_of("Main").split_once("Heading").expect("it has a title").1);

    desk.press("tab enter");
    assert!(desk.tree().contains("Alert "), "it still cannot be read");
    std::fs::remove_dir(&file).expect("it is empty");
    std::fs::rename(&aside, &file).expect("its place is free");
    desk.press("tab enter");
    assert_eq!(options(&mut desk, AT_WORK).0.len(), 1);

    // an erased record is another one, and is read anew
    std::fs::remove_file(&file).expect("it was written");
    look_again(&mut desk);
    assert!(!desk.tree().contains("ListBox ") && !desk.tree().contains("Alert "), "{}", desk.tree());
}

#[gpui_kit::test]
async fn every_agent_is_in_the_tree_on_screen_or_not(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    let kept = Kept::shown_in(&mut desk);
    let shop = shop(&mut desk);
    for at in 0..150 {
        kept.act(&format!("w{at}"), &shop, at, json!({ "agent": format!("W{at}") }));
        kept.act(&format!("f{at}"), &shop, at, json!({ "agent": format!("F{at}") }));
        kept.end(&format!("f{at}"), at, "session");
    }
    show(&mut desk);
    for (list, last) in [(AT_WORK, "W149: "), (FINISHED, "F149: ")] {
        let (all, _) = options(&mut desk, list);
        assert_eq!(all.len(), 150);
        assert!(all[149].starts_with(last), "{}", all[149]);
        let node = desk.node("ListBoxOption", &all[149]);
        desk.ask(Action::ScrollIntoView, node);
        desk.ask(Action::Click, node);
        assert_eq!(options(&mut desk, list).1, Some(149));
    }
}

#[gpui_kit::test]
async fn f6_goes_through_its_lists(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    let kept = Kept::shown_in(&mut desk);
    let shop = shop(&mut desk);
    kept.act("a", &shop, 1, json!({}));
    show(&mut desk);
    desk.press("f6");
    assert!(desk.keyboard().starts_with("ListBoxOption \"Claude Code"), "{}", desk.keyboard());
    desk.press("f6");
    assert_eq!(desk.keyboard(), FINISHED);
    desk.press("f6");
    assert!(desk.keyboard().starts_with("ListBoxOption \"Claude Code"), "{}", desk.keyboard());
}

/// macOS has its menus outside the window.
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
async fn the_menu_leads_to_it(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    let _kept = Kept::shown_in(&mut desk);
    desk.press("f10 right right down down down down down enter");
    assert_eq!(desk.keyboard(), TITLE);
}

#[gpui_kit::test]
async fn its_whole_tree(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    let kept = Kept::shown_in(&mut desk);
    let shop = shop(&mut desk);
    kept.act("a", &shop, 2, json!({}));
    kept.act("b", &shop, 1, json!({ "parentSession": "a", "evidence": [] }));
    show(&mut desk);
    insta::assert_snapshot!(desk.tree_of("Main").split_once("Heading").expect("it has a title").1);
}
