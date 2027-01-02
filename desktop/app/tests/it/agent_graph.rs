//! The graph an agent works on, F(desktop.agents.watch) `graphTab`: whose copy it is, which steps are lit, and what is
//! said where a graph or a step is not known.

use std::{fs, path::PathBuf};

use delurio_core::check::VERSION;
use gpui_kit::{TestAppContext, accesskit::Action};
use serde_json::{Value, json};

use crate::{
    agents::{Kept, look_again, options, show},
    support::{Desk, git, main_key},
};

const FLOW: &str = "pay/flow.yaml";
const GRAPHS: &str = "ListBox \"The graphs it works on\"";

/// Paying in a shop.
const PAY: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.pay
title: Pay
initial: asking
states:
  asking:
    title: Ask for the card
    by: human
    on:
      PAY: { target: charging }
  charging:
    title: Charge it
    description: The bank is asked.
    on:
      CHARGED: { target: paid }
  paid:
    type: final
    title: Paid
";

const SHIP: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.ship
title: Ship
initial: packing
states:
  packing:
    title: Pack it
    by: human
    on:
      SENT: { target: sent }
  sent:
    type: final
    title: Sent
";

/// A shop with both flows, under git, and a record of who works there.
pub async fn shop(cx: &mut TestAppContext) -> (Desk, Kept, PathBuf) {
    let pin = format!("delurio: {VERSION}\ngraphs: [.]\n");
    let files = [("delurio.yaml", &*pin), (FLOW, PAY), ("ship/flow.yaml", SHIP)];
    let mut desk = Desk::judged(&files, cx).await;
    let kept = Kept::shown_in(&mut desk);
    let shop = desk.path("");
    git(&shop, &["init", "--quiet"]);
    git(&shop, &["add", "."]);
    git(&shop, &["commit", "--quiet", "--message", "a"]);
    (desk, kept, shop)
}

/// A worktree of the shop.
pub fn worktree(kept: &Kept, shop: &std::path::Path) -> PathBuf {
    let fix = kept.dir.path().join("trees/fix");
    git(shop, &["worktree", "add", "--quiet", fix.to_str().expect("a path in Unicode")]);
    fix
}

pub fn touches(flow: &str, steps: &[&str]) -> Value {
    steps.iter().map(|step| json!({ "flow": flow, "step": step, "how": "evidence" })).collect()
}

fn at(path: &str) -> Value {
    json!([{ "path": path }])
}

/// The names of the steps in the drawing, once it is there.
#[track_caller]
pub fn steps(desk: &mut Desk) -> Vec<String> {
    desk.when(
        |desk| {
            let tree = desk.tree();
            if !tree.contains("Application") {
                return vec![tree];
            }
            let tree = desk.tree_of("Application");
            let names = tree.lines().filter_map(|line| line.trim_start().strip_prefix("Button \""));
            names
                .filter_map(|name| name.split('"').next())
                .filter(|name| !name.contains('→'))
                .map(str::to_owned)
                .collect()
        },
        |steps| steps.len() > 1,
    )
}

pub fn detail(desk: &mut Desk) -> String {
    desk.tree_of("Complementary \"Detail\"")
}

/// Waits until the tree says this.
#[track_caller]
pub fn until(desk: &mut Desk, words: &str) -> String {
    desk.when(Desk::tree, |tree| tree.contains(words))
}

/// The same where a second has to pass first, for the folder is looked at once a second.
#[track_caller]
pub fn until_looked(desk: &mut Desk, words: &str) -> String {
    desk.when(
        |desk| {
            look_again(desk);
            desk.tree()
        },
        |tree| tree.contains(words),
    )
}

#[gpui_kit::test]
async fn the_graph_is_the_one_of_the_agent_s_own_worktree(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let fix = worktree(&kept, &shop);
    fs::write(fix.join(FLOW), PAY.replace("Charge it", "Charge it once")).expect("it is there");
    kept.act("a", &fix, 2, json!({ "touches": touches("shop.pay", &["charging"]) }));
    show(&mut desk);
    let drawn = steps(&mut desk);
    assert!(
        drawn.contains(&"Charge it once, runs on the server. Claude Code changes its code".to_owned()),
        "{drawn:?}"
    );
    assert_eq!(drawn.iter().filter(|step| step.contains("Claude Code")).count(), 1, "no other is lit: {drawn:?}");
    assert!(!desk.tree().contains("is gone"), "it is no copy: {}", desk.tree());

    // an edit in its worktree is followed
    fs::write(fix.join(FLOW), PAY.replace("Charge it", "Charge the card")).expect("it is there");
    until_looked(&mut desk, "Button \"Charge the card, runs on the server. Claude Code changes its code\"");
    // and one that cannot be read leaves the last right drawing
    fs::write(fix.join(FLOW), "id: shop.pay\nstates: {\n").expect("it is there");
    let tree = until_looked(&mut desk, "The drawing is of the text as it was");
    assert!(tree.contains("Button \"Charge the card, runs on the server. Claude Code changes its code\""), "{tree}");
}

#[gpui_kit::test]
async fn once_the_worktree_is_gone_this_folder_s_copy_stands_in_and_says_so(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let fix = worktree(&kept, &shop);
    fs::write(fix.join(FLOW), PAY.replace("Charge it", "Charge it once")).expect("it is there");
    kept.act("a", &fix, 2, json!({ "touches": touches("shop.pay", &["charging"]) }));
    show(&mut desk);
    steps(&mut desk);
    git(&shop, &["worktree", "remove", "--force", fix.to_str().expect("a path in Unicode")]);
    let tree = until_looked(&mut desk, "trees/fix is gone, so this is this folder's copy of the graph.");
    assert!(!tree.contains("Alert"), "{tree}");
    until(&mut desk, "Button \"Charge it, runs on the server. Claude Code changes its code\"");
}

#[gpui_kit::test]
async fn each_kind_of_work_is_a_word_in_the_step_s_name(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let act = |id: &str, kind: &str, step: &str| {
        kept.act(id, &shop, 2, json!({ "session": "a", "kind": kind, "touches": touches("shop.pay", &[step]) }));
    };
    act("1", "tests", "asking");
    act("2", "editsGraph", "charging");
    act("3", "reviews", "paid");
    act("4", "changesCode", "charging");
    act("5", "changesCode", "charging");
    show(&mut desk);
    let names = [
        "Ask for the card, start, human. Claude Code tests it",
        "Charge it, runs on the server. Claude Code edits the graph. Claude Code changes its code",
        "Paid, final. Claude Code reviews it",
    ];
    let drawn = steps(&mut desk);
    assert!(names.iter().all(|name| drawn.iter().any(|step| step == name)), "{drawn:?}");
    assert!(desk.tree().contains("Each lit step says how it is worked on"), "{}", desk.tree());
}

#[gpui_kit::test]
async fn a_step_picked_says_who_works_on_it_and_what_was_done(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let act = |id: &str, kind: &str, minutes: u64, path: Value| {
        let touched = touches("shop.pay", &["charging"]);
        kept.act(id, &shop, minutes, json!({ "session": "a", "kind": kind, "places": path, "touches": touched }));
    };
    act("1", "editsGraph", 9, at(FLOW));
    act("2", "changesCode", 7, at("src/charge.rs"));
    act("3", "reviews", 5, at("src/charge.rs"));
    act("4", "tests", 3, json!([]));
    show(&mut desk);
    steps(&mut desk);
    let all = "Claude Code edits the graph. Claude Code changes its code. Claude Code reviews it. Claude Code tests it";
    let charge = desk.node("Button", &format!("Charge it, runs on the server. {all}"));
    desk.ask(Action::Click, charge);
    let said = detail(&mut desk);
    let mut from = 0;
    for words in [
        "Claude Code edits the graph",
        "Claude Code tests it",
        "What it did about this step",
        "Replayed the app against shop.pay, ",
        "Compared src/charge.rs with shop.pay, ",
        "Changed code in src/charge.rs, ",
        "Edited the graph shop.pay, ",
        "The bank is asked.",
    ] {
        from += said[from..].find(words).unwrap_or_else(|| panic!("{words:?} comes next in\n{said}"));
    }
    assert!(!said.contains("Show in the text"), "the text is of another folder: {said}");

    let paid = desk.node("Button", "Paid, final");
    desk.ask(Action::Click, paid);
    let said = detail(&mut desk);
    assert!(said.contains("This agent is not on this step.") && !said.contains("What it did"), "{said}");
}

#[gpui_kit::test]
async fn the_keyboard_stays_on_an_act_as_newer_ones_come(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let act = |id: &str, minutes: u64, path: &str, step: &str| {
        let of = json!({ "session": "a", "places": at(path), "touches": touches("shop.pay", &[step]) });
        kept.act(id, &shop, minutes, of);
    };
    act("1", 9, "src/first.rs", "charging");
    act("2", 8, "src/first.rs", "voided");
    show(&mut desk);
    steps(&mut desk);
    let first = "Button \"Open the act: Changed code in src/first.rs, ";
    let charge = desk.node("Button", "Charge it, runs on the server. Claude Code changes its code");
    desk.ask(Action::Click, charge);
    let press_to = |desk: &mut Desk, there: &str| {
        let came = (0..40).any(|_| {
            desk.press("tab");
            desk.keyboard().starts_with(there)
        });
        assert!(came, "{}", desk.tree());
    };
    press_to(&mut desk, first);
    act("3", 7, "src/second.rs", "charging");
    until_looked(&mut desk, "Changed code in src/second.rs");
    assert!(desk.keyboard().starts_with(first), "{}", desk.keyboard());

    // the same of a step that is not in the drawing, once another of those comes before it
    press_to(&mut desk, "Button \"voided. Claude Code changes its code\"");
    desk.press("enter tab");
    assert!(desk.keyboard().starts_with(first), "{}", desk.keyboard());
    act("4", 6, "src/third.rs", "voided");
    act("5", 5, "src/third.rs", "refused");
    until_looked(&mut desk, "Button \"refused. Claude Code changes its code\"");
    assert!(desk.keyboard().starts_with(first), "{}", desk.keyboard());
}

#[gpui_kit::test]
async fn many_acts_about_a_step_are_listed_a_part_at_a_time(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    for nth in 0..130 {
        let of = json!({ "session": "a", "touches": touches("shop.pay", &["charging", "voided"]) });
        kept.act(&format!("m{nth}"), &shop, 200 - nth, of);
    }
    show(&mut desk);
    steps(&mut desk);
    let count = |tree: &str| tree.matches("Button \"Open the act: ").count();
    for step in ["Charge it, runs on the server. Claude Code changes its code", "voided. Claude Code changes its code"]
    {
        let step = desk.node("Button", step);
        let before = count(&desk.tree());
        desk.ask(Action::Click, step);
        assert_eq!(count(&desk.tree()) - before, 100);
        let more = desk.node("Button", "Show 30 more");
        desk.ask(Action::Click, more);
        assert_eq!(count(&desk.tree()) - before, 130);
        assert!(!desk.tree().contains(" more\""), "{}", desk.tree());
    }
}

#[gpui_kit::test]
async fn a_step_nobody_told_is_said_to_be_unknown_and_none_is_lit(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("a", &shop, 2, json!({ "touches": [{ "flow": "shop.pay", "how": "affected" }] }));
    show(&mut desk);
    let drawn = steps(&mut desk);
    assert!(drawn.iter().all(|step| !step.contains("Claude Code")), "{drawn:?}");
    assert!(desk.tree().contains("The step is unknown. The agent has been asked for its evidence."), "{}", desk.tree());

    kept.act("b", &shop, 1, json!({ "session": "a", "touches": touches("shop.pay", &["paid"]) }));
    let tree = until_looked(&mut desk, "Button \"Paid, final. Claude Code changes its code\"");
    assert!(!tree.contains("The step is unknown"), "{tree}");
}

#[gpui_kit::test]
async fn with_no_graph_known_that_is_said_and_nothing_drawn(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("a", &shop, 2, json!({}));
    show(&mut desk);
    let tree = until(&mut desk, "No graph is known for this agent's work. It has been asked for its evidence.");
    assert!(!tree.contains("Application"), "{tree}");
}

#[gpui_kit::test]
async fn a_graph_or_a_step_that_is_not_there_is_named_with_its_work(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("gone", &shop, 3, json!({ "touches": touches("shop.refund", &["asked"]), "places": at("src/a.rs") }));
    kept.act("there", &shop, 2, json!({ "touches": touches("shop.pay", &["asking", "voided"]) }));
    show(&mut desk);
    steps(&mut desk);
    let list = "List \"Steps it works on that aren't in the drawing\"";
    until(&mut desk, list);
    let aside = desk.tree_of(list);
    assert!(aside.contains("Button \"voided. Claude Code changes its code\""), "{aside}");
    assert!(!aside.contains("asking"), "that one is drawn: {aside}");

    desk.press("tab down enter");
    until(&mut desk, "shop.refund is no longer in the repository, so it can't be drawn.");
    let tree = until(&mut desk, "Button \"asked. Claude Code changes its code\"");
    assert!(!tree.contains("Ask for the card"), "the other agent's graph is not left there: {tree}");
    let step = desk.node("Button", "asked. Claude Code changes its code");
    desk.ask(Action::Click, step);
    let acts = desk.tree_of("List \"What it did about this step\"");
    assert!(acts.contains("Button \"Open the act: Changed code in src/a.rs, "), "{acts}");
}

#[gpui_kit::test]
async fn of_several_graphs_the_last_is_shown_and_another_can_be_chosen(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("1", &shop, 9, json!({ "session": "a", "touches": touches("shop.pay", &["paid"]) }));
    kept.act("2", &shop, 5, json!({ "session": "a", "touches": touches("shop.ship", &["packing"]) }));
    show(&mut desk);
    until(&mut desk, "Button \"Pack it, start, human. Claude Code changes its code\"");
    let listed = |desk: &mut Desk| options(desk, GRAPHS);
    let both = vec!["Pay, shop.pay".to_owned(), "Ship, shop.ship".to_owned()];
    assert_eq!(listed(&mut desk), (both.clone(), Some(1)));

    desk.press("f6 f6 f6");
    assert!(desk.keyboard().starts_with("ListBoxOption \"Pay, shop.pay"), "{}", desk.keyboard());
    desk.press("enter");
    until(&mut desk, "Button \"Paid, final. Claude Code changes its code\"");
    assert_eq!(listed(&mut desk), (both, Some(0)));

    // work on the other goes on, and what was chosen stays
    kept.act("3", &shop, 1, json!({ "session": "a", "touches": touches("shop.ship", &["sent"]) }));
    look_again(&mut desk);
    assert_eq!(listed(&mut desk).1, Some(0));
    assert!(desk.tree().contains("Button \"Paid, final. Claude Code changes its code\""), "{}", desk.tree());
    assert!(desk.keyboard().starts_with("ListBoxOption \"Pay, shop.pay"), "{}", desk.keyboard());
}

#[gpui_kit::test]
async fn it_is_followed_in_place(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("1", &shop, 9, json!({ "session": "a", "touches": touches("shop.pay", &["asking"]) }));
    show(&mut desk);
    steps(&mut desk);
    let paid = desk.node("Button", "Paid, final");
    desk.ask(Action::Click, paid);
    desk.press("f6 f6 f6");
    let places = |desk: &mut Desk| desk.heights_of("Button");
    let (before, keyboard) = (places(&mut desk), desk.keyboard());

    kept.act("2", &shop, 1, json!({ "session": "a", "kind": "tests", "touches": touches("shop.pay", &["charging"]) }));
    until_looked(&mut desk, "Button \"Charge it, runs on the server. Claude Code tests it\"");
    assert_eq!(places(&mut desk), before, "nothing moved");
    assert_eq!(desk.keyboard(), keyboard);
    assert!(detail(&mut desk).contains("This agent is not on this step."), "{}", detail(&mut desk));

    // and what it does at the step picked is said there
    kept.act("3", &shop, 0, json!({ "session": "a", "kind": "reviews", "touches": touches("shop.pay", &["paid"]) }));
    until_looked(&mut desk, "Button \"Paid, final. Claude Code reviews it\"");
    assert!(detail(&mut desk).contains("Claude Code reviews it"), "{}", detail(&mut desk));
}

#[gpui_kit::test]
async fn f6_goes_to_the_graph_and_to_what_is_said_of_a_step(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("a", &shop, 2, json!({ "touches": touches("shop.pay", &["charging"]) }));
    show(&mut desk);
    steps(&mut desk);
    desk.press("f6 f6 f6");
    let in_graph = desk.keyboard();
    assert!(in_graph.starts_with("Button \"") || in_graph.starts_with("Application"), "{in_graph}");
    let charge = desk.node("Button", "Charge it, runs on the server. Claude Code changes its code");
    desk.ask(Action::Click, charge);
    desk.press("f6");
    assert!(desk.tree_of("Complementary \"Detail\"").contains("<- keyboard"), "{}", desk.tree());
    desk.press(&main_key("shift-a"));
    desk.press("f6");
    assert!(desk.keyboard().starts_with("ListBoxOption"), "{}", desk.keyboard());
}

#[gpui_kit::test]
async fn a_record_erased_takes_the_graph_and_leaves_the_keyboard_somewhere(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("a", &shop, 2, json!({ "touches": touches("shop.pay", &["charging"]) }));
    show(&mut desk);
    steps(&mut desk);
    desk.press("f6 f6 f6");
    let other = Kept::shown_in(&mut desk);
    other.act("b", &shop, 1, json!({}));
    // the app reads the other record once it is shown again
    desk.press(&main_key("1"));
    show(&mut desk);
    let tree = until(&mut desk, "No graph is known for this agent's work.");
    assert!(!tree.contains("Application") && tree.contains("<- keyboard"), "{tree}");
}

#[gpui_kit::test]
async fn its_whole_tree(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let fix = kept.dir.path().join("trees/gone");
    git(&shop, &["worktree", "add", "--quiet", fix.to_str().expect("a path in Unicode")]);
    kept.act("1", &fix, 9, json!({ "session": "a", "touches": touches("shop.ship", &["sent"]) }));
    kept.act("2", &fix, 2, json!({ "session": "a", "touches": touches("shop.pay", &["charging", "voided"]) }));
    fs::remove_dir_all(&fix).expect("it is there");
    show(&mut desk);
    steps(&mut desk);
    desk.draw();
    insta::assert_snapshot!(desk.tree_of("Main").split_once("Heading").expect("it has a title").1);
}

#[cfg(unix)]
mod pinned {
    use super::*;
    use crate::judges::{Cache, Releases};

    async fn shop_pinned_to(version: &str, cache: &Cache, cx: &mut TestAppContext) -> (Desk, Kept) {
        let pin = format!("delurio: {version}\ngraphs: [.]\n");
        let mut desk = cache.open(&[("delurio.yaml", &pin), (FLOW, PAY)], cx).await;
        let kept = Kept::shown_in(&mut desk);
        let shop = desk.path("");
        kept.act("a", &shop, 2, json!({ "touches": touches("shop.pay", &["charging"]) }));
        show(&mut desk);
        (desk, kept)
    }

    #[gpui_kit::test]
    async fn a_graph_waits_for_its_release_and_its_steps_are_named_meanwhile(cx: &mut TestAppContext) {
        let cache = Cache::of(&[], cx);
        let releases = Releases::serve(&cache, cx);
        releases.give("0.31.0", Ok(()));
        let (mut desk, _kept) = shop_pinned_to("0.31.0", &cache, cx).await;
        until(&mut desk, "The graph is drawn once 0.31.0 runs.");
        until(&mut desk, "Button \"charging. Claude Code changes its code\"");
        // the window asks for it too: it is the folder's own pin
        until_looked(&mut desk, "Not checked yet");
        assert_ne!(releases.asked(), <[String; 0]>::default());
        assert!(!cache.ran("0.31.0").is_empty(), "the release that came is what reads it");
    }

    #[gpui_kit::test]
    async fn a_graph_of_a_version_this_app_does_not_draw_says_which(cx: &mut TestAppContext) {
        let cache = Cache::of(&["0.99.0"], cx);
        let (mut desk, _kept) = shop_pinned_to("0.99.0", &cache, cx).await;
        let tree = until(&mut desk, "This worktree pins 0.99.0, whose graphs this app can't draw.");
        assert!(!tree.contains("Application"), "{tree}");
        assert!(tree.contains("Button \"charging. Claude Code changes its code\""), "its steps are named: {tree}");
    }

    #[gpui_kit::test]
    async fn nothing_reads_the_worktree_once_the_screen_is_left(cx: &mut TestAppContext) {
        let cache = Cache::of(&["0.31.0"], cx);
        let (mut desk, _kept) = shop_pinned_to("0.31.0", &cache, cx).await;
        // the window's own and the worktree's, which are one folder here
        desk.when(|_| cache.running("0.31.0").len(), |running| *running == 2);
        desk.press(&main_key("1"));
        desk.when(|_| cache.running("0.31.0").len(), |running| *running == 1);
    }
}
