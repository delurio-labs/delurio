//! The Graphs screen, F(desktop.graphs.overview), over folders and records written by hand.

use std::{fs, path::Path};

use delurio_core::check::VERSION;
use delurio_desktop::views::Screen;
use gpui_kit::{TestAppContext, accesskit::Action};
use serde_json::json;

use crate::{
    agent_graph::{detail, shop, steps, touches, until, until_looked, worktree},
    agents::{Kept, look_again, options},
    support::{Desk, main_key},
};

const WORKED: &str = "ListBox \"1 graph with agents at work\"";
const REST: &str = "ListBox \"Every other graph\"";
const HERE: &str = "ListBox \"At work on this graph\"";
const TITLE: &str = "Heading \"Graphs\"";

fn show(desk: &mut Desk) {
    desk.press(&main_key("shift-l"));
}

/// Opens the graph whose row begins so.
#[track_caller]
fn open(desk: &mut Desk, list: &str, title: &str) {
    let (rows, _) = options(desk, list);
    let row = rows.iter().find(|row| row.starts_with(title)).unwrap_or_else(|| panic!("{title} is in {rows:?}"));
    let node = desk.node("ListBoxOption", row);
    desk.ask(Action::Click, node);
}

/// Another flow of the folder, of two steps.
fn add(shop: &Path, id: &str, title: &str) {
    let text = format!(
        "schema: delurio-graph/0\nkind: flow\nid: {id}\ntitle: {title}\ninitial: on\nstates:\n  on:\n    on:\n      END: {{ target: off }}\n  off:\n    type: final\n"
    );
    let folder = shop.join(id);
    fs::create_dir_all(&folder).expect("its folder");
    fs::write(folder.join("flow.yaml"), text).expect("its file");
}

#[gpui_kit::test]
async fn graphs_with_agents_come_first_by_how_many_and_of_equals_those_being_edited(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    for (id, title) in [("shop.a", "A"), ("shop.b", "B"), ("shop.c", "C")] {
        add(&shop, id, title);
    }
    let act = |id: &str, minutes: u64, flow: &str, kind: &str| {
        kept.act(id, &shop, minutes, json!({ "agent": id, "kind": kind, "touches": touches(flow, &["on"]) }));
    };
    act("Ann", 4, "shop.a", "reviews");
    act("Bo", 3, "shop.b", "editsGraph");
    act("Cy", 1, "shop.c", "tests");
    act("Di", 2, "shop.c", "tests");
    // what has ended is not at work
    kept.act("Ed", &shop, 3, json!({ "agent": "Ed", "touches": touches("shop.pay", &["paid"]) }));
    kept.end("Ed", 1, "session");
    show(&mut desk);
    until(&mut desk, "ListBox \"3 graphs with agents at work\"");
    let worked = options(&mut desk, "ListBox \"3 graphs with agents at work\"").0;
    assert_eq!(
        worked,
        ["C, shop.c. Cy tests it; Di tests it", "B, shop.b. Bo edits the graph", "A, shop.a. Ann reviews it"]
    );
    assert_eq!(options(&mut desk, REST).0, ["Pay, shop.pay, 3 steps", "Ship, shop.ship, 2 steps"]);
    let tree = desk.tree();
    assert!(!tree.contains("Image"), "a small drawing says nothing its row does not: {tree}");
    assert_eq!(desk.keyboard(), TITLE);
}

#[gpui_kit::test]
async fn an_act_that_ended_lights_nothing_while_its_agent_works_on(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("1", &shop, 5, json!({ "session": "a", "touches": touches("shop.pay", &["asking"]) }));
    kept.end("1", 3, "session");
    kept.act("2", &shop, 2, json!({ "session": "a", "touches": touches("shop.ship", &["packing"]) }));
    show(&mut desk);
    until(&mut desk, WORKED);
    assert_eq!(options(&mut desk, WORKED).0, ["Ship, shop.ship. Claude Code changes its code"]);
    assert_eq!(options(&mut desk, REST).0, ["Pay, shop.pay, 3 steps"]);
}

#[gpui_kit::test]
async fn the_search_finds_a_title_or_an_id_in_either_case_also_the_turkish_way(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    add(&shop, "shop.refund", "İade isteği");
    add(&shop, "shop.warm", "Isıtıcı");
    show(&mut desk);
    until(&mut desk, "ListBoxOption \"İade isteği, shop.refund, 2 steps\"");
    assert!(desk.tree().contains("No agent is at work in this repository."), "{}", desk.tree());
    desk.press("f6");
    assert_eq!(desk.keyboard(), "SearchInput \"Search the graphs\"");
    for (typed, found) in [
        ("iade", vec!["İade isteği, shop.refund, 2 steps"]),
        ("ISITICI", vec!["Isıtıcı, shop.warm, 2 steps"]),
        ("SHOP.PAY", vec!["Pay, shop.pay, 3 steps"]),
    ] {
        desk.press(&main_key("a"));
        desk.cx.simulate_input(typed);
        desk.draw();
        assert_eq!(options(&mut desk, REST).0, found, "{typed}");
    }
    desk.press(&main_key("a"));
    desk.cx.simulate_input("nothing so");
    desk.draw();
    let tree = desk.tree();
    assert!(tree.contains("No graph matches.") && !tree.contains(REST), "{tree}");
    // one that is found among those worked on is a match
    kept.act("a", &shop, 1, json!({ "touches": touches("shop.pay", &["asking"]) }));
    desk.press(&main_key("a"));
    desk.cx.simulate_input("shop.pay");
    let tree = until_looked(&mut desk, WORKED);
    assert!(!tree.contains("No graph matches.") && !tree.contains(REST), "{tree}");
}

#[gpui_kit::test]
async fn a_graph_opened_has_every_agent_s_steps_and_leads_back_to_its_row(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let fix = worktree(&kept, &shop);
    kept.act("a", &shop, 1, json!({ "agent": "Ann", "touches": touches("shop.pay", &["asking", "charging"]) }));
    kept.act(
        "b",
        &fix,
        2,
        json!({ "agent": "Bo", "job": null, "kind": "reviews", "touches": touches("shop.pay", &["charging"]) }),
    );
    kept.act(
        "c",
        &shop,
        3,
        json!({ "agent": "Cy", "kind": "tests", "touches": [{ "flow": "shop.pay", "how": "evidence" }] }),
    );
    show(&mut desk);
    until(&mut desk, WORKED);
    open(&mut desk, WORKED, "Pay");
    assert_eq!(desk.keyboard(), "Heading \"Pay\"");
    let drawn = steps(&mut desk);
    for name in [
        "Ask for the card, start, human. Ann changes its code",
        "Charge it, runs on the server. Ann changes its code. Bo reviews it",
        "Paid, final",
    ] {
        assert!(drawn.iter().any(|step| step == name), "{name} in {drawn:?}");
    }
    let tree = desk.tree();
    assert!(tree.contains("Main \"Pay, graph\""), "{tree}");
    assert!(tree.contains("Each lit step says who works on it"), "{tree}");
    assert!(!tree.contains("Work that may collide"), "nobody edits it: {tree}");
    assert_eq!(
        options(&mut desk, HERE).0,
        [
            "Ann: Mend the order form. changes its code: Ask for the card, Charge it",
            "Bo: It didn't say what its job is. reviews it: Charge it",
            "Cy: Mend the order form. tests it, step unknown",
        ]
    );

    let step = desk.node("Button", "Paid, final");
    desk.ask(Action::Click, step);
    assert!(detail(&mut desk).contains("No agent is at work on this step."), "{}", detail(&mut desk));
    let step = desk.node("Button", "Charge it, runs on the server. Ann changes its code. Bo reviews it");
    desk.ask(Action::Click, step);
    let said = detail(&mut desk);
    assert!(said.contains("Bo reviews it") && said.contains("Agents are at work on Charge it"), "{said}");

    let back = desk.node("Button", "All graphs");
    desk.ask(Action::Click, back);
    assert!(desk.keyboard().starts_with("ListBoxOption \"Pay, shop.pay. "), "{}", desk.keyboard());
    desk.press("enter");
    assert_eq!(desk.keyboard(), "Heading \"Pay\"", "the keyboard was on the graph that was open");
}

#[gpui_kit::test]
async fn an_agent_picked_is_shown_on_the_agents_screen_with_this_graph(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("a", &shop, 1, json!({ "agent": "Ann", "touches": touches("shop.pay", &["asking"]) }));
    kept.act("b", &shop, 2, json!({ "agent": "Bo", "touches": touches("shop.pay", &["charging"]) }));
    kept.act("b2", &shop, 1, json!({ "agent": "Bo", "session": "b", "touches": touches("shop.ship", &["packing"]) }));
    show(&mut desk);
    until(&mut desk, "2 graphs with agents at work");
    open(&mut desk, "ListBox \"2 graphs with agents at work\"", "Pay");
    open(&mut desk, HERE, "Bo");
    assert_eq!(desk.keyboard(), "Heading \"Agents\"");
    assert_eq!(desk.view.clone().read_with(&desk.cx, |view, _| view.screen()), Some(Screen::Agents));
    until(&mut desk, "The graphs it works on");
    let (agents, chosen) = options(&mut desk, "ListBox \"At work\"");
    assert!(agents[chosen.expect("one is chosen")].starts_with("Bo: "), "{agents:?}");
    let (graphs, chosen) = options(&mut desk, "ListBox \"The graphs it works on\"");
    assert!(graphs[chosen.expect("one is chosen")].starts_with("Pay, "), "{graphs:?}");
}

#[gpui_kit::test]
async fn one_that_edits_a_step_another_works_from_is_warned_of(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let minutes = std::cell::Cell::new(0);
    let act = |agent: &str, kind: &str, step: &str| {
        minutes.set(minutes.get() + 1);
        let of = json!({ "agent": agent, "kind": kind, "touches": touches("shop.pay", &[step]) });
        kept.act(&format!("{agent}{kind}{step}"), &shop, minutes.get(), of);
    };
    act("Ann", "editsGraph", "charging");
    act("Bo", "changesCode", "charging");
    act("Cy", "reviews", "charging");
    act("Di", "tests", "charging");
    act("Ed", "editsGraph", "charging");
    // on another step there is nothing to collide with
    act("Fa", "tests", "paid");
    show(&mut desk);
    until(&mut desk, WORKED);
    open(&mut desk, WORKED, "Pay");
    let tree = desk.tree_of("List \"Work that may collide\"");
    let said: Vec<_> =
        tree.lines().filter(|line| line.contains("Alert")).filter_map(|line| line.split('"').nth(1)).collect();
    let expected: Vec<_> = ["Ann", "Ed"]
        .iter()
        .flat_map(|editor| {
            [("Bo", "changes its code"), ("Cy", "reviews it"), ("Di", "tests it")].map(|(other, does)| {
                format!("{editor} edits Charge it while {other} {does}. {other}'s evidence may go stale.")
            })
        })
        .collect();
    assert_eq!(said, expected);
}

#[gpui_kit::test]
async fn two_agents_of_one_name_are_told_apart(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let act = |id: &str, kind: &str, job: &str| {
        kept.act(id, &shop, 2, json!({ "kind": kind, "job": job, "touches": touches("shop.pay", &["charging"]) }));
    };
    act("a", "editsGraph", "Ask twice");
    act("b", "tests", "Test the bank");
    show(&mut desk);
    until(&mut desk, WORKED);
    open(&mut desk, WORKED, "Pay");
    let words = "Claude Code (Ask twice) edits Charge it while Claude Code (Test the bank) tests it.";
    assert!(desk.tree().contains(words), "{}", desk.tree());
}

#[gpui_kit::test]
async fn a_step_only_an_agent_s_worktree_has_is_named_and_not_drawn(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let fix = worktree(&kept, &shop);
    let file = fix.join("pay/flow.yaml");
    let text = fs::read_to_string(&file).expect("it is there");
    fs::write(&file, text + "  refunded:\n    type: final\n    title: Give it back\n").expect("it is there");
    kept.act("a", &fix, 2, json!({ "kind": "editsGraph", "touches": touches("shop.pay", &["refunded", "nowhere"]) }));
    show(&mut desk);
    until(&mut desk, WORKED);
    open(&mut desk, WORKED, "Pay");
    let drawn = steps(&mut desk);
    assert!(!drawn.iter().any(|step| step.contains("Give it back")), "{drawn:?}");
    let words = "Agents are also on steps that this folder's copy doesn't have yet: nowhere, Give it back.";
    assert!(desk.tree().contains(words), "{}", desk.tree());
    // once this copy has the step, it is lit as any other
    fs::copy(&file, shop.join("pay/flow.yaml")).expect("both are there");
    until_looked(&mut desk, "Button \"Give it back, final. Claude Code edits the graph\"");
    until_looked(&mut desk, "doesn't have yet: nowhere.");
}

#[gpui_kit::test]
async fn agents_on_no_known_graph_are_counted(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("a", &shop, 2, json!({}));
    kept.act("b", &shop, 2, json!({ "touches": touches("shop.gone", &["asking"]) }));
    kept.act("c", &shop, 2, json!({ "touches": touches("shop.pay", &["asking"]) }));
    show(&mut desk);
    let tree = until(&mut desk, "2 agents are at work on something no graph is known for.");
    assert!(tree.contains(WORKED) && !tree.contains("No agent is at work"), "{tree}");
}

#[gpui_kit::test]
async fn without_the_record_the_graphs_are_there_and_it_can_be_tried_again(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    // a folder is in the record's place
    let record = kept.file();
    fs::create_dir_all(&record).expect("a folder in its place");
    show(&mut desk);
    let tree = until(&mut desk, "Alert \"The record of the agents' work can't be read");
    assert_eq!(options(&mut desk, REST).0, ["Pay, shop.pay, 3 steps", "Ship, shop.ship, 2 steps"]);
    assert!(!tree.contains("No agent is at work"), "nobody knows: {tree}");
    open(&mut desk, REST, "Pay");
    steps(&mut desk);
    assert!(!desk.tree().contains("No agent is at work"), "{}", desk.tree());
    fs::remove_dir(&record).expect("it is there");
    kept.act("a", &shop, 2, json!({ "touches": touches("shop.pay", &["asking"]) }));
    let again = desk.node("Button", "Try again");
    desk.ask(Action::Click, again);
    let tree = until(&mut desk, WORKED);
    assert!(!tree.contains("Alert"), "{tree}");
}

#[gpui_kit::test]
async fn no_graph_moves_while_the_keyboard_is_on_the_lists(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("a", &shop, 2, json!({ "touches": touches("shop.pay", &["asking"]) }));
    show(&mut desk);
    until(&mut desk, WORKED);
    desk.press("f6");
    assert!(desk.keyboard().starts_with("ListBoxOption \"Pay, "), "{}", desk.keyboard());
    kept.end("a", 0, "session");
    kept.act("b", &shop, 1, json!({ "agent": "Bo", "touches": touches("shop.ship", &["packing"]) }));
    until_looked(&mut desk, "ListBoxOption \"Ship, shop.ship. Bo changes its code\"");
    let left = "Pay, shop.pay. No agent is at work on this graph.";
    assert_eq!(options(&mut desk, WORKED).0, [left], "its words follow in its place");
    assert_eq!(desk.keyboard(), format!("ListBoxOption {left:?}"));
    // one that is added meanwhile comes after those that are there
    add(&shop, "shop.a", "A");
    until_looked(&mut desk, "ListBoxOption \"A, shop.a, 2 steps\"");
    assert_eq!(options(&mut desk, WORKED).0, [left]);
    assert_eq!(options(&mut desk, REST).0, ["Ship, shop.ship. Bo changes its code", "A, shop.a, 2 steps"]);
    desk.press("f6");
    look_again(&mut desk);
    until_looked(&mut desk, WORKED);
    assert_eq!(options(&mut desk, WORKED).0, ["Ship, shop.ship. Bo changes its code"]);
}

#[gpui_kit::test]
async fn a_record_lost_leaves_no_graph_among_those_worked_on(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("a", &shop, 2, json!({ "touches": touches("shop.pay", &["asking"]) }));
    show(&mut desk);
    until(&mut desk, WORKED);
    desk.press("f6");
    let record = kept.file();
    fs::remove_file(&record).expect("it is there");
    fs::create_dir(&record).expect("a folder in its place");
    let tree = until_looked(&mut desk, "Alert \"The record of the agents' work can't be read");
    assert!(!tree.contains("with agents at work") && !tree.contains("No agent is at work"), "nobody knows: {tree}");
    assert_eq!(options(&mut desk, REST).0, ["Pay, shop.pay, 3 steps", "Ship, shop.ship, 2 steps"]);
    assert_eq!(desk.keyboard(), TITLE);
}

#[gpui_kit::test]
async fn a_graph_half_written_stays_as_it_was_for_a_look(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    kept.act("a", &shop, 2, json!({ "touches": touches("shop.pay", &["asking"]) }));
    show(&mut desk);
    until(&mut desk, WORKED);
    open(&mut desk, WORKED, "Pay");
    steps(&mut desk);
    let flow = shop.join("pay/flow.yaml");
    let whole = fs::read_to_string(&flow).expect("it is there");
    fs::write(&flow, "schema: delurio-graph/0\n").expect("it is there");
    look_again(&mut desk);
    assert_eq!(desk.keyboard(), "Heading \"Pay\"");
    fs::write(&flow, whole.replace("title: Paid", "title: It is paid")).expect("it is there");
    until_looked(&mut desk, "Button \"It is paid, final\"");
    assert_eq!(desk.keyboard(), "Heading \"Pay\"");
    // one that stays so is a graph no more
    fs::write(&flow, "schema: delurio-graph/0\n").expect("it is there");
    until_looked(&mut desk, "ListBoxOption \"Ship, shop.ship, 2 steps\"");
    assert_eq!(desk.keyboard(), TITLE);
}

#[gpui_kit::test]
async fn a_graph_under_a_pin_of_its_own_is_drawn_with_no_file_of_it_open(cx: &mut TestAppContext) {
    let (mut desk, _kept, shop) = shop(cx).await;
    add(&shop.join("apps/till"), "graphs", "Till");
    let pin = shop.join("apps/till/delurio.yaml");
    fs::write(&pin, format!("delurio: {VERSION}\n")).expect("its file");
    desk.come_back();
    show(&mut desk);
    until(&mut desk, "ListBoxOption \"Till, graphs, 2 steps\"");
    open(&mut desk, REST, "Till");
    until_looked(&mut desk, "Application \"Graph of Till\"");
}

#[gpui_kit::test]
async fn a_graph_whose_pin_cannot_be_read_is_drawn_once_it_can(cx: &mut TestAppContext) {
    let (mut desk, _kept, shop) = shop(cx).await;
    let pin = shop.join("delurio.yaml");
    let whole = fs::read_to_string(&pin).expect("it is there");
    fs::write(&pin, "delurio: [\n").expect("it is there");
    desk.come_back();
    show(&mut desk);
    until(&mut desk, "ListBoxOption \"Pay, ");
    open(&mut desk, REST, "Pay");
    until_looked(&mut desk, "This folder isn't checked.");
    fs::write(&pin, whole).expect("it is there");
    desk.come_back();
    until_looked(&mut desk, "Application \"Graph of Pay\"");
}

#[gpui_kit::test]
async fn a_graph_that_starts_another_is_drawn_as_itself(cx: &mut TestAppContext) {
    let (mut desk, _kept, shop) = shop(cx).await;
    let text = "schema: delurio-graph/0\nkind: flow\nid: shop.cart\ntitle: Fill the cart\ninitial: filling\nstates:\n  filling:\n    by: human\n    on: { PAY: { target: toPay, starts: { flow: shop.pay } } }\n  toPay:\n    type: final\n";
    fs::create_dir_all(shop.join("cart")).expect("its folder");
    fs::write(shop.join("cart/flow.yaml"), text).expect("its file");
    show(&mut desk);
    until(&mut desk, "ListBoxOption \"Fill the cart, ");
    open(&mut desk, REST, "Fill the cart");
    let drawn = steps(&mut desk);
    assert!(drawn.iter().any(|step| step.starts_with("Filling, ")), "{drawn:?}");
}

#[gpui_kit::test]
async fn a_folder_without_graphs_says_so_until_one_is_added(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    let _kept = Kept::shown_in(&mut desk);
    let shop = desk.path("");
    let files: Vec<_> =
        fs::read_dir(&shop).expect("it is there").map(|entry| entry.expect("it reads").path()).collect();
    for path in files {
        if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }.expect("it goes");
    }
    show(&mut desk);
    until(&mut desk, "This folder has no graph yet.");
    add(&shop, "shop.first", "First");
    desk.when(
        |desk| {
            look_again(desk);
            desk.tree()
        },
        |tree| tree.contains("ListBoxOption \"First, shop.first, 2 steps\""),
    );
    assert_eq!(desk.keyboard(), TITLE);
    // one that is open and deleted leads back to the rest
    open(&mut desk, REST, "First");
    fs::remove_dir_all(shop.join("shop.first")).expect("it is there");
    until_looked(&mut desk, "This folder has no graph yet.");
    assert_eq!(desk.keyboard(), TITLE);
}

#[gpui_kit::test]
async fn where_a_graph_cannot_be_drawn_its_lit_steps_are_listed(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    fs::write(shop.join("pay/flow.yaml"), "id: shop.pay\ntitle: Pay\nstates: {\n").expect("it is there");
    kept.act("a", &shop, 2, json!({ "touches": touches("shop.pay", &["asking"]) }));
    show(&mut desk);
    until(&mut desk, WORKED);
    open(&mut desk, WORKED, "Pay");
    until_looked(&mut desk, "List \"Steps with agents at work\"");
    let step = desk.node("Button", "asking. Claude Code changes its code");
    desk.ask(Action::Click, step);
    assert!(desk.tree().contains("Agents are at work on asking;"), "{}", desk.tree());
}

#[gpui_kit::test]
async fn every_graph_is_in_the_tree_on_screen_or_not(cx: &mut TestAppContext) {
    let (mut desk, _kept, shop) = shop(cx).await;
    for at in 0..57 {
        add(&shop, &format!("shop.z{at:02}"), &format!("Z{at:02}"));
    }
    show(&mut desk);
    until(&mut desk, "Z56");
    assert_eq!(options(&mut desk, REST).0.len(), 59);
    let node = desk.node("ListBoxOption", "Z56, shop.z56, 2 steps");
    desk.ask(Action::ScrollIntoView, node);
    desk.ask(Action::Click, node);
    steps(&mut desk);
    assert_eq!(desk.keyboard(), "Heading \"Z56\"");
}

#[gpui_kit::test]
async fn no_graph_moves_under_the_pointer(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (mut desk, kept, shop) = shop(cx).await;
    show(&mut desk);
    until(&mut desk, "ListBoxOption \"Pay, shop.pay, 3 steps\"");
    desk.cx.update(|window, cx| window.hover("rest", cx));
    kept.act("a", &shop, 1, json!({ "touches": touches("shop.pay", &["asking"]) }));
    until_looked(&mut desk, "ListBoxOption \"Pay, shop.pay. Claude Code changes its code\"");
    assert_eq!(options(&mut desk, REST).0.len(), 2, "it stays where it is: {}", desk.tree());
    desk.cx.update(|window, cx| window.hover(("view", 0_usize), cx));
    until_looked(&mut desk, WORKED);
    assert_eq!(options(&mut desk, REST).0, ["Ship, shop.ship, 2 steps"]);
}

#[gpui_kit::test]
async fn its_whole_tree(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let act = |id: &str, minutes: u64, kind: &str| {
        let of = json!({ "agent": id, "kind": kind, "touches": touches("shop.pay", &["charging", "elsewhere"]) });
        kept.act(id, &shop, minutes, of);
    };
    act("Ann", 1, "editsGraph");
    act("Bo", 2, "tests");
    kept.act("Cy", &shop, 3, json!({ "agent": "Cy" }));
    show(&mut desk);
    until(&mut desk, WORKED);
    let screen =
        |desk: &mut Desk| desk.tree_of("Main").split_once("position_in_set=4\n").expect("the tabs end").1.to_owned();
    insta::assert_snapshot!(screen(&mut desk));
    open(&mut desk, WORKED, "Pay");
    steps(&mut desk);
    // how far it is zoomed out follows how wide the system's letters are
    let opened = screen(&mut desk);
    let (before, after) = opened.split_once("%, show in actual size").expect("it says how large it is drawn");
    let before = before.trim_end_matches(|digit: char| digit.is_ascii_digit());
    insta::assert_snapshot!("opened", format!("{before}[zoom]%, show in actual size{after}"));
}

/// Releases are kept by links, which Windows gives to few.
#[cfg(unix)]
mod pinned {
    use delurio_core::check::VERSION;
    use gpui_kit::TestAppContext;

    use super::{REST, open, show};
    use crate::{
        agent_graph::{until, until_looked},
        agents::{Kept, options},
        judges::{Cache, Releases},
        support::Desk,
    };

    const SHIP: &str = "schema: delurio-graph/0\nkind: flow\nid: shop.ship\ntitle: Ship\ninitial: sent\nstates:\n  sent:\n    type: final\n";

    async fn pinned_to(version: &str, cache: &Cache, cx: &mut TestAppContext) -> (Desk, Kept) {
        let pin = format!("delurio: {version}\ngraphs: [.]\n");
        let mut desk = cache.open(&[("delurio.yaml", &pin), ("ship/flow.yaml", SHIP)], cx).await;
        let kept = Kept::shown_in(&mut desk);
        show(&mut desk);
        (desk, kept)
    }

    #[gpui_kit::test]
    async fn that_the_graphs_wait_for_their_release_is_said_once(cx: &mut TestAppContext) {
        assert_ne!(VERSION, "0.31.0");
        let cache = Cache::of(&[], cx);
        let _releases = Releases::serve(&cache, cx);
        let (mut desk, _kept) = pinned_to("0.31.0", &cache, cx).await;
        let tree = until_looked(&mut desk, "The graphs are drawn once 0.31.0 runs.");
        assert_eq!(tree.matches("once 0.31.0 runs").count(), 1, "{tree}");
        assert_eq!(options(&mut desk, REST).0, ["Ship, shop.ship, 1 step"]);
        open(&mut desk, REST, "Ship");
        until(&mut desk, "The graphs are drawn once 0.31.0 runs.");
    }

    #[gpui_kit::test]
    async fn a_release_whose_graphs_this_app_cannot_draw_is_said(cx: &mut TestAppContext) {
        let cache = Cache::of(&["0.99.0"], cx);
        let (mut desk, _kept) = pinned_to("0.99.0", &cache, cx).await;
        until_looked(&mut desk, "This folder pins 0.99.0, whose graphs this app can't draw.");
    }
}
