//! The Agents and the Graphs screen together, by keyboard alone: the main story of each flow, and that Tab, F6 and the
//! arrows come to everything on them that can be pressed.

use std::collections::BTreeSet;

use delurio_desktop::views::Screen;
use gpui_kit::TestAppContext;
use serde_json::json;

use crate::{
    agent_graph::{shop, steps, touches, until, worktree},
    agents::{Kept, options},
    support::{Desk, main_key},
};

const AT_WORK: &str = "ListBox \"At work\"";

/// Two agents at one step, each in a worktree of its own, the second on another graph before that.
async fn two_at_work(cx: &mut TestAppContext) -> (Desk, Kept) {
    let (desk, kept, shop) = shop(cx).await;
    let fix = worktree(&kept, &shop);
    kept.act("bo1", &fix, 9, json!({ "agent": "Bo", "session": "bo", "touches": touches("shop.ship", &["packing"]) }));
    kept.act(
        "bo2",
        &fix,
        4,
        json!({ "agent": "Bo", "session": "bo", "kind": "editsGraph", "touches": touches("shop.pay", &["charging"]) }),
    );
    kept.act("ann", &shop, 2, json!({ "agent": "Ann", "touches": touches("shop.pay", &["charging"]) }));
    (desk, kept)
}

/// Presses a key until the keyboard is on what begins so.
#[track_caller]
fn press_to(desk: &mut Desk, key: &str, there: &str) {
    let mut passed = Vec::new();
    for _ in 0..40 {
        desk.press(key);
        let on = desk.keyboard();
        if on.starts_with(there) {
            return;
        }
        passed.push(on);
    }
    panic!("{key} never comes to {there}, only to {passed:#?}");
}

#[gpui_kit::test]
async fn both_main_stories_are_walked_by_keyboard(cx: &mut TestAppContext) {
    let (mut desk, _kept) = two_at_work(cx).await;
    desk.press(&main_key("shift-a"));
    steps(&mut desk);
    assert_eq!(desk.keyboard(), "Heading \"Agents\"");

    // F(desktop.agents.watch) `CHOOSE_AGENT`, `CHOOSE_GRAPH`
    press_to(&mut desk, "tab", "ListBoxOption \"Ann");
    desk.press("down enter");
    assert_eq!(options(&mut desk, AT_WORK).1, Some(1));
    press_to(&mut desk, "tab", "ListBoxOption \"Pay, shop.pay\"");
    desk.press("up enter");
    until(&mut desk, "Application \"Graph of Ship\"");
    desk.press("down enter");
    until(&mut desk, "Application \"Graph of Pay\"");

    // `PICK_LIT_STEP`, `OPEN_ACT`, `GO_TO_STEP`
    press_to(&mut desk, "tab", "Button \"Charge it, runs on the server. Bo edits the graph\"");
    desk.press("enter f6");
    press_to(&mut desk, "tab", "Button \"Open the act: Edited the graph shop.pay");
    desk.press("enter");
    until(&mut desk, "Show Charge it in the graph");
    assert_eq!(desk.keyboard(), "Heading \"Edited the graph shop.pay\"");
    press_to(&mut desk, "tab", "Button \"Show Charge it in the graph\"");
    desk.press("enter");
    desk.when(Desk::keyboard, |on| on == "Heading \"Charge it\"");

    // `SHOW_ACTS`, `PICK_ACT`, `SHOW_GRAPH`
    press_to(&mut desk, "shift-tab", "Tab \"Graph\"");
    desk.press("right enter");
    until(&mut desk, "ListBox \"What it did\"");
    press_to(&mut desk, "tab", "ListBoxOption \"today, ");
    desk.press("down enter");
    until(&mut desk, "Show Pack it in the graph");
    press_to(&mut desk, "shift-tab", "Tab \"Acts (2)\"");
    desk.press("left enter");
    steps(&mut desk);

    // F(desktop.graphs.overview) `OPEN_GRAPH`, `PICK_LIT_STEP`, `ALL_GRAPHS`, `OPEN_AGENT`
    desk.press(&main_key("shift-l"));
    until(&mut desk, "2 graphs with agents at work");
    press_to(&mut desk, "tab", "ListBoxOption \"Pay, shop.pay. Ann changes its code; Bo edits the graph\"");
    desk.press("enter");
    assert_eq!(desk.keyboard(), "Heading \"Pay\"");
    steps(&mut desk);
    assert!(desk.tree().contains("Alert \"Bo edits Charge it while Ann changes its code."), "{}", desk.tree());
    press_to(&mut desk, "tab", "Button \"Charge it, runs on the server. Ann changes its code. Bo edits the graph\"");
    desk.press("enter");
    until(&mut desk, "Agents are at work on Charge it");
    press_to(&mut desk, "shift-f6", "Button \"All graphs\"");
    desk.press("enter");
    assert!(desk.keyboard().starts_with("ListBoxOption \"Pay, shop.pay. "), "{}", desk.keyboard());
    desk.press("enter");
    steps(&mut desk);
    press_to(&mut desk, "f6", "ListBoxOption \"Ann");
    desk.press("down enter");
    assert_eq!(desk.view.clone().read_with(&desk.cx, |view, _| view.screen()), Some(Screen::Agents));
    until(&mut desk, "Application \"Graph of Pay\"");
    assert_eq!(options(&mut desk, AT_WORK).1, Some(1));
}

/// What can be pressed on the screen, but for the rows of a list and what is in a drawing: each of those is one stop,
/// gone through by keys of its own.
fn controls(desk: &mut Desk) -> BTreeSet<String> {
    let main = desk.tree_of("Main");
    let depth = |line: &str| line.len() - line.trim_start().len();
    let mut controls = BTreeSet::new();
    let mut inside = None;
    for line in main.lines() {
        if inside.is_some_and(|of| depth(line) > of) {
            continue;
        }
        let is_one_stop = line.trim_start().starts_with("Application ");
        inside = is_one_stop.then(|| depth(line));
        let can_be_pressed = line.contains("\"Click\"") || line.contains("\"SetValue\"");
        if can_be_pressed && !line.trim_start().starts_with("ListBoxOption") {
            controls.insert(line.trim_start().split_inclusive('"').take(2).collect());
        }
    }
    controls
}

/// Everything the keyboard comes to by Tab, by F6 and, among tabs and menus, by the arrow.
fn reached(desk: &mut Desk) -> BTreeSet<String> {
    let mut reached = BTreeSet::new();
    for key in ["tab", "f6"] {
        for _ in 0..60 {
            desk.press(key);
            let on = desk.keyboard();
            if on.starts_with("Tab ") || on.starts_with("MenuItem ") {
                for _ in 0..5 {
                    desk.press("right");
                    reached.insert(desk.keyboard());
                }
            }
            reached.insert(on);
        }
    }
    reached
}

#[track_caller]
fn assert_all_reached(desk: &mut Desk, screen: &str) {
    let controls = controls(desk);
    let reached = reached(desk);
    let missed: Vec<_> = controls.difference(&reached).collect();
    assert!(!controls.is_empty() && missed.is_empty(), "on {screen} no key comes to {missed:#?}, only to {reached:#?}");
}

#[gpui_kit::test]
async fn a_key_comes_to_everything_that_can_be_pressed(cx: &mut TestAppContext) {
    let (mut desk, kept) = two_at_work(cx).await;
    let shop = desk.path("");
    kept.act(
        "ann2",
        &shop,
        1,
        json!({ "agent": "Ann", "session": "ann", "touches": touches("shop.pay", &["voided"]) }),
    );
    desk.press(&main_key("shift-a"));
    steps(&mut desk);
    until(&mut desk, "voided. Ann changes its code");
    assert_all_reached(&mut desk, "an agent's graph");
    press_to(&mut desk, "tab", "Tab \"Graph\"");
    desk.press("right enter");
    until(&mut desk, "Show voided in the graph");
    assert_all_reached(&mut desk, "an agent's acts");

    desk.press(&main_key("shift-l"));
    until(&mut desk, "2 graphs with agents at work");
    assert_all_reached(&mut desk, "every graph");
    press_to(&mut desk, "tab", "ListBoxOption \"Pay");
    desk.press("enter");
    steps(&mut desk);
    assert_all_reached(&mut desk, "one graph");
}
