//! The graph of the flow in front, drawn in the place of its text: F(desktop.local.edit) `showGraph`.

use std::{
    fmt::Write as _,
    time::{Duration, Instant},
};

use delurio_core::check::VERSION;
use delurio_desktop::{
    graph_view::{GraphView, Mark},
    views::View,
};
use delurio_desktop_layout::Flow;
use gpui_kit::{
    Entity, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, accesskit::Action, point,
    px,
};

use crate::support::{Desk, FILE_START, main_key};

const FLOW: &str = "pay/flow.yaml";

/// Paying in a shop. One of its transitions goes to a step it has not.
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
      PAY: { target: charging, guard: hasCard }
      LEAVE: { target: left }
  charging:
    title: Charge it
    description: The bank is asked.
    on:
      CHARGED: { target: paid }
      REFUSED: { target: refused }
  paid:
    type: final
    title: Paid
  left:
    type: final
    title: Left
";

/// The transition of it that goes there, once that is found.
const REFUSED: &str = "Button \"REFUSED, Charge it → refused, 1 error\"";

/// A flow that has each thing the detail says of one, and nothing wrong.
const WHOLE: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.pay
title: Pay
context:
  asked: { values: [false, true], initial: false }
effects:
  ask: { set: { asked: true } }
initial: asking
states:
  asking:
    title: Ask for the card
    by: human
    description: The shop asks once.
    on:
      PAY:
        - { target: paid, guard: asked, say: they pay }
        - { target: asking, effect: [ask], say: they are asked first }
  paid:
    type: final
    goal: true
    title: Paid
";

/// A flow of this many steps, one after the other, with a way past every other one.
fn long(steps: usize) -> String {
    let mut text = "schema: delurio-graph/0\nkind: flow\nid: shop.long\ntitle: Long\ninitial: s0\nstates:\n".to_owned();
    for step in 0..steps {
        write!(text, "  s{step}:\n    title: Step number {step}\n    by: human\n").expect("a string takes text");
        if step + 1 < steps {
            write!(text, "    on:\n      NEXT: {{ target: s{} }}\n", step + 1).expect("a string takes text");
        }
        if step % 2 == 0 && step + 2 < steps {
            writeln!(text, "      SKIP: {{ target: s{} }}", step + 2).expect("a string takes text");
        }
    }
    text
}

/// The folder with that flow, its graph shown.
async fn graph_of(text: &str, cx: &mut TestAppContext) -> Desk {
    let pin = format!("delurio: {VERSION}\ngraphs: [.]\n");
    let mut desk = Desk::judged(&[("delurio.yaml", &pin), (FLOW, text)], cx).await;
    desk.open_path(FLOW).await;
    desk.press(&main_key("shift-g"));
    desk.when(Desk::tree, |tree| tree.contains("Application"));
    // the map and the scale are of the frame after the one that found the drawing's place
    desk.draw();
    desk
}

fn view(desk: &mut Desk) -> Entity<GraphView> {
    let view = desk.view.clone();
    desk.cx.update(|_, cx| view.read(cx).front_file().expect("a file is open").read(cx).graph().expect("shown").clone())
}

fn scale(desk: &mut Desk) -> f64 {
    let graph = view(desk);
    desk.cx.update(|_, cx| graph.read(cx).scale().expect("it is drawn"))
}

fn chosen(desk: &mut Desk) -> Option<String> {
    let graph = view(desk);
    desk.cx.update(|_, cx| graph.read(cx).chosen_step().map(str::to_owned))
}

/// Where the middle of a step is in the window.
#[expect(clippy::cast_possible_truncation, reason = "a window's places are small")]
fn place(desk: &mut Desk, step: &str) -> Point<Pixels> {
    use gpui_kit::test::TestWindowExt as _;

    let graph = view(desk);
    desk.cx.update(|window, cx| {
        let at = graph.read(cx).seen_at(step).expect("the step is drawn");
        let middle = point(px((at.x + at.width / 2.) as f32), px((at.y + at.height / 2.) as f32));
        window.find("graph").bounds().origin + middle
    })
}

fn is_in_view(desk: &mut Desk, step: &str) -> bool {
    use gpui_kit::test::TestWindowExt as _;

    let at = place(desk, step);
    desk.cx.update(|window, _| window.find("graph").bounds().contains(&at))
}

#[gpui_kit::test]
async fn the_views_are_chosen_by_tab_by_key_and_from_the_menu(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[FLOW], cx).await;
    insta::assert_snapshot!(desk.tree_of("TabList \"Views\""), @r#"
    TabList "Views" orientation="Horizontal" size_of_set=5
      Tab "Text" on_action=["Click","Focus"] selected=true position_in_set=0
      Tab "Graph" on_action=["Click","Focus"] selected=false position_in_set=1
      Tab "Design" on_action=["Click","Focus"] selected=false position_in_set=2
      Tab "Agents" on_action=["Click","Focus"] selected=false position_in_set=3
      Tab "Graphs" on_action=["Click","Focus"] selected=false position_in_set=4
    "#);
    let shown = |desk: &mut Desk| {
        let view = desk.view.clone();
        desk.cx.update(|_, cx| view.read(cx).view())
    };
    desk.press(&main_key("shift-g"));
    assert_eq!(shown(&mut desk), View::Graph);
    assert!(!desk.tree().contains("MultilineTextInput"), "the text is not under it");
    desk.press(&main_key("shift-t"));
    assert_eq!(shown(&mut desk), View::Text);
    assert_eq!(desk.keyboard(), format!("MultilineTextInput \"{FLOW}\""));

    desk.press(&main_key("shift-d"));
    assert_eq!(shown(&mut desk), View::Design);
    assert!(!desk.tree().contains("MultilineTextInput"), "the text is not under it");

    let tab = desk.node("Tab", "Graph");
    desk.ask(Action::Click, tab);
    assert_eq!(shown(&mut desk), View::Graph);
}

#[gpui_kit::test]
async fn every_step_and_transition_is_in_the_tree(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    desk.when(Desk::tree, |tree| tree.contains(REFUSED));
    // the scale that fits depends on the room the system's menu bar leaves
    desk.press("0");
    insta::assert_snapshot!(desk.tree_of("TabPanel"));
}

#[gpui_kit::test]
async fn a_flow_far_larger_than_the_window_is_in_the_tree_whole(cx: &mut TestAppContext) {
    let mut desk = graph_of(&long(300), cx).await;
    let tree = desk.tree_of("Application");
    assert_eq!(tree.matches("Button \"Step number ").count(), 300);
    assert_eq!(tree.matches("Button \"NEXT, ").count(), 299);
    assert_eq!(tree.matches("Button \"SKIP, ").count(), 149);

    // to move and zoom it tells the system of the drawing, not of all that is in it
    for keys in ["down", "right", "-", "shift-1", "0"] {
        let before = desk.sent();
        desk.press(keys);
        let sent = desk.sent() - before;
        assert!(sent <= 6, "{keys}: {sent} nodes");
    }
}

#[gpui_kit::test]
async fn an_agent_chooses_a_step_and_brings_one_into_view(cx: &mut TestAppContext) {
    let mut desk = graph_of(&long(60), cx).await;
    assert!(is_in_view(&mut desk, "s0") && !is_in_view(&mut desk, "s59"));

    let last = desk.node("Button", "Step number 59, human");
    desk.ask(Action::ScrollIntoView, last);
    assert!(is_in_view(&mut desk, "s59"));
    assert_eq!(chosen(&mut desk), None);

    let first = desk.node("Button", "Step number 0, start, human");
    desk.ask(Action::Click, first);
    assert_eq!(chosen(&mut desk).as_deref(), Some("s0"));
    assert!(is_in_view(&mut desk, "s0"));
    let tree = desk.tree_of("Button \"Step number 0, start, human\"");
    assert!(tree.contains("description=\"s0\" toggled=\"True\""), "{tree}");
}

#[gpui_kit::test]
async fn the_keyboard_goes_through_the_steps_and_out_at_the_end(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    assert_eq!(desk.keyboard(), "Button \"Ask for the card, start, human\"");
    desk.press("tab");
    assert_eq!(desk.keyboard(), "Button \"PAY, Ask for the card → Charge it, hasCard\"");
    desk.press("tab tab");
    assert_eq!(desk.keyboard(), "Button \"Charge it, runs on the server\"");
    desk.press("enter");
    assert_eq!(chosen(&mut desk).as_deref(), Some("charging"));
    desk.press("escape");
    assert_eq!(chosen(&mut desk), None);
    desk.press("shift-tab");
    assert_eq!(desk.keyboard(), "Button \"LEAVE, Ask for the card → Left\"");

    desk.press("tab tab tab tab tab tab");
    assert_eq!(desk.keyboard(), "Button \"refused, Missing state\"");
    desk.press("tab");
    assert_eq!(desk.keyboard(), "Button \"Replay on this computer\"");
    desk.press("tab");
    assert_eq!(desk.keyboard(), "Button \"Zoom out\"");
    desk.press("tab tab tab");
    assert_eq!(desk.keyboard(), "Button \"Fit\"");
}

#[gpui_kit::test]
async fn it_is_moved_and_zoomed_by_key_by_button_and_by_wheel(cx: &mut TestAppContext) {
    let mut desk = graph_of(&long(60), cx).await;
    assert!((scale(&mut desk) - 1.).abs() < 1e-9, "one that cannot be read whole begins at its start");
    let before = place(&mut desk, "s0");
    desk.press("down right");
    assert_eq!(place(&mut desk, "s0"), before - point(px(80.), px(80.)));
    desk.press("up left");
    assert_eq!(place(&mut desk, "s0"), before);

    desk.press("+");
    assert!((scale(&mut desk) - 1.25).abs() < 1e-9);
    desk.click("graph-zoom-out");
    desk.click("graph-zoom-out");
    assert!((scale(&mut desk) - 0.8).abs() < 1e-9);
    desk.press("0");
    assert!((scale(&mut desk) - 1.).abs() < 1e-9);
    desk.press("shift-1");
    assert!(is_in_view(&mut desk, "s0") && is_in_view(&mut desk, "s59"), "the whole of it");
    desk.click("graph-actual-size");

    let middle = (0..60).map(|step| format!("s{step}")).find(|step| is_in_view(&mut desk, step)).expect("some are");
    let (at, was) = (place(&mut desk, &middle), scale(&mut desk));
    let turn = |down: f32, modifiers| ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(down))),
        modifiers,
        ..ScrollEvent::default()
    };
    let ctrl = Modifiers { control: true, ..Modifiers::default() };
    desk.cx.simulate_event(turn(100., ctrl));
    desk.draw();
    assert!(scale(&mut desk) > was);
    let there = place(&mut desk, &middle) - at;
    assert!(there.x.abs() < px(0.5) && there.y.abs() < px(0.5), "it stays under the pointer: {there:?}");
    desk.cx.simulate_event(turn(-30., Modifiers::default()));
    desk.draw();
    assert_eq!((place(&mut desk, &middle) - at).y.round(), px(-30.));
}

#[gpui_kit::test]
async fn a_click_chooses_and_a_drag_moves(cx: &mut TestAppContext) {
    let mut desk = graph_of(&long(60), cx).await;
    let at = place(&mut desk, "s0");
    desk.cx.simulate_click(at, Modifiers::default());
    desk.draw();
    assert_eq!(chosen(&mut desk).as_deref(), Some("s0"));
    // the detail took a part of the room
    let at = place(&mut desk, "s0");

    let to = at + point(px(-60.), px(40.));
    desk.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    desk.cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    desk.cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    desk.draw();
    assert_eq!(place(&mut desk, "s0"), to);
    assert_eq!(chosen(&mut desk).as_deref(), Some("s0"), "a drag chooses nothing else");

    // the ground
    desk.cx.simulate_click(to + point(px(-150.), px(0.)), Modifiers::default());
    desk.draw();
    assert_eq!(chosen(&mut desk), None);
}

#[gpui_kit::test]
async fn the_map_goes_where_it_is_pressed_and_is_there_only_when_something_is_out_of_view(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let mut desk = graph_of(&long(60), cx).await;
    let map = desk.cx.update(|window, _| window.find("graph-map").bounds());
    desk.cx.simulate_click(point(map.center().x, map.bottom() - px(7.)), Modifiers::default());
    desk.draw();
    assert!(!is_in_view(&mut desk, "s0") && is_in_view(&mut desk, "s59"));

    desk.press("shift-1");
    assert!(desk.cx.update(|window, _| window.try_find("graph-map").is_none()));
}

#[gpui_kit::test]
async fn what_goes_on_at_a_step_is_said_with_it_and_brought_into_view(cx: &mut TestAppContext) {
    let mut desk = graph_of(&long(60), cx).await;
    let graph = view(&mut desk);
    let mark = |step: &str, words: &str| Mark { step: step.to_owned().into(), words: words.to_owned().into() };
    let marks = [mark("s40", "Codex tests it"), mark("s41", "Claude edits the graph"), mark("s41", "Codex reviews it")];
    desk.cx.update(|_, cx| {
        graph.update(cx, |graph, cx| {
            graph.set_marks(marks, cx);
            graph.bring_into_view(&["s40", "s41"], cx);
        });
    });
    desk.draw();
    assert!(is_in_view(&mut desk, "s40") && is_in_view(&mut desk, "s41"));
    let tree = desk.tree();
    assert!(tree.contains("Button \"Step number 40, human. Codex tests it\""));
    assert!(tree.contains("Button \"Step number 41, human. Claude edits the graph. Codex reviews it\""));

    desk.cx.update(|_, cx| graph.update(cx, |graph, cx| graph.set_marks([], cx)));
    desk.draw();
    assert!(desk.tree().contains("Button \"Step number 40, human\""));
}

#[gpui_kit::test]
fn a_small_one_is_one_picture_that_says_what_goes_on(cx: &mut TestAppContext) {
    cx.update(delurio_desktop::init);
    let state = |id: &str, title: &str| {
        serde_json::json!({
            "id": id, "title": title, "by": null, "description": null, "ends": false, "goal": false, "invokes": null,
        })
    };
    let states = [state("asking", "Ask for the card"), state("paid", "Paid")];
    let flow = serde_json::json!({ "title": "Pay", "initial": "asking", "states": states, "transitions": [] });
    let mut desk = Desk::small_graph(Flow::read(flow).expect("it is a flow"), cx);
    desk.when(Desk::tree, |tree| tree.contains("Image \"Graph of Pay\""));
    let graph = desk.view.clone();
    let marks = [
        Mark { step: "asking".into(), words: "Claude edits the graph".into() },
        Mark { step: "gone".into(), words: "Codex tests it".into() },
    ];
    desk.cx.update(|_, cx| graph.update(cx, |graph, cx| graph.set_marks(marks, cx)));
    desk.draw();
    let tree = desk.tree();
    assert!(tree.contains("description=\"Ask for the card: Claude edits the graph\""), "{tree}");
    assert!(!tree.contains("Button") && !tree.contains("Codex"), "{tree}");
}

#[gpui_kit::test]
async fn an_edit_is_drawn_from_where_the_drawing_was(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    desk.press("+ tab tab tab enter");
    let was = scale(&mut desk);
    desk.press(&main_key("shift-t"));
    let view = desk.view.clone();
    let editor = desk.text().replace("title: Paid", "title: Paid for");
    std::fs::write(desk.path(FLOW), editor).expect("the file is there");
    desk.come_back();
    desk.press(&main_key("shift-g"));
    desk.when(Desk::tree, |tree| tree.contains("Button \"Paid for, final\""));
    assert!((scale(&mut desk) - was).abs() < 1e-9);
    assert_eq!(chosen(&mut desk).as_deref(), Some("charging"));
    drop(view);
}

#[gpui_kit::test]
async fn a_folder_nothing_judges_says_so_in_the_graphs_place(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[FLOW], cx).await;
    desk.press(&main_key("shift-g"));
    let panel = desk.tree_of("TabPanel");
    assert!(!panel.contains("Application") && panel.lines().count() > 1, "{panel}");
}

/// The folder with a file of the flow open in the text, which is as it is on disk, and the caret at these words.
async fn text_at(text: &str, words: &str, cx: &mut TestAppContext) -> Desk {
    let pin = format!("delurio: {VERSION}\ngraphs: [.]\n");
    let mut desk = Desk::judged(&[("delurio.yaml", &pin), (FLOW, text)], cx).await;
    desk.open_path(FLOW).await;
    let line = text[..text.find(words).expect("it is in the text")].matches('\n').count();
    desk.press(&vec!["down"; line].join(" "));
    desk
}

/// What the detail beside the drawing says, or nothing when there is none.
fn detail(desk: &mut Desk) -> Option<String> {
    let has_one = desk.tree().contains("Complementary \"Detail\"");
    has_one.then(|| desk.tree_of("Complementary"))
}

#[gpui_kit::test]
async fn the_graph_goes_to_the_step_the_caret_is_in(cx: &mut TestAppContext) {
    let text = long(60);
    let mut desk = text_at(&text, "Step number 50", cx).await;
    desk.press(&main_key("shift-g"));
    desk.when(chosen, |chosen| chosen.as_deref() == Some("s50"));
    desk.draw();
    assert!(is_in_view(&mut desk, "s50") && !is_in_view(&mut desk, "s0"));
    assert_eq!(desk.keyboard(), "Button \"Step number 50, human\"");

    // the outline moves the caret with the graph still shown
    desk.press(&main_key("shift-o"));
    desk.when(|desk| desk.rows("Outline"), |rows| rows.len() > 60);
    desk.press("home");
    let row = desk.rows("Outline").iter().position(|row| row.starts_with("s2, ")).expect("it has the step");
    desk.press(&vec!["down"; row].join(" "));
    desk.press("enter");
    desk.when(chosen, |chosen| chosen.as_deref() == Some("s2"));
    desk.draw();
    assert!(is_in_view(&mut desk, "s2"));

    // what is chosen in the graph stays so while the caret stays
    desk.press("tab enter");
    assert_eq!(chosen(&mut desk), None);
    std::fs::write(desk.path(FLOW), text.replace("Step number 55", "Another")).expect("the file is there");
    desk.come_back();
    desk.when(Desk::tree, |tree| tree.contains("Button \"Another, human\""));
    assert!(detail(&mut desk).expect("a transition is chosen").contains("\"NEXT, Step number 2"));

    // the head of the file is in no step
    desk.press(&main_key("shift-t"));
    desk.press(FILE_START);
    desk.press(&main_key("shift-g"));
    desk.when(detail, Option::is_none);
}

#[gpui_kit::test]
async fn what_is_chosen_stays_so_when_lines_come_above_it(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    let step = desk.node("Button", "Charge it, runs on the server");
    desk.ask(Action::Click, step);
    let more = "    description: One.\n    by: human\n";
    let text = PAY.replacen("    by: human\n", more, 1).replace("title: Paid", "title: Settled");
    std::fs::write(desk.path(FLOW), text).expect("the file is there");
    desk.come_back();
    desk.when(Desk::tree, |tree| tree.contains("Button \"Settled, final\""));
    assert_eq!(chosen(&mut desk).as_deref(), Some("charging"));
}

#[gpui_kit::test]
async fn a_choice_goes_before_an_answer_that_was_on_its_way(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    desk.press(&main_key("shift-t"));
    let line = PAY.lines().position(|line| line == "  charging:").expect("it is in the text");
    desk.press(&vec!["down"; line].join(" "));
    // the graph asks where the caret is, and a transition is chosen before the server says
    // all in one turn, in which no answer is heard
    desk.cx.update(|window, cx| {
        for key in [main_key("shift-g"), "tab".to_owned(), "enter".to_owned()] {
            window.dispatch_keystroke(gpui_kit::Keystroke::parse(key.leak()).expect("it is a key"), cx);
            window.draw(cx).clear(cx);
        }
    });
    let said = detail(&mut desk).expect("it is chosen");
    assert!(said.contains("Heading \"PAY, Ask for the card → Charge it\""), "{said}");
    std::fs::write(desk.path(FLOW), PAY.replace("title: Paid", "title: Settled")).expect("the file is there");
    desk.come_back();
    desk.when(Desk::tree, |tree| tree.contains("Button \"Settled, final\""));
    let said = detail(&mut desk).expect("it is chosen");
    assert!(said.contains("Heading \"PAY, Ask for the card → Charge it\""), "{said}");
}

#[gpui_kit::test]
async fn the_keyboard_stays_in_the_detail_when_its_button_goes(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    desk.press("enter f6 tab");
    assert_eq!(desk.keyboard(), "Button \"Show in the text\"");
    std::fs::write(desk.path(FLOW), PAY.replace("title: Pay", "title: [Pay")).expect("the file is there");
    desk.come_back();
    desk.when(Desk::tree, |tree| tree.contains("The drawing is of the text as it was"));
    desk.draw();
    assert_eq!(desk.keyboard(), "Heading \"Ask for the card\"");

    std::fs::write(desk.path(FLOW), PAY).expect("the file is there");
    desk.come_back();
    desk.when(Desk::tree, |tree| tree.contains("Button \"Show in the text\""));
    desk.press("tab tab tab");
    assert_eq!(desk.keyboard(), "Button \"LEAVE → Left\"");
    let fewer: String = PAY.split_inclusive('\n').filter(|line| !line.contains("LEAVE")).collect();
    std::fs::write(desk.path(FLOW), fewer).expect("the file is there");
    desk.come_back();
    desk.when(Desk::tree, |tree| !tree.contains("Button \"LEAVE"));
    desk.draw();
    assert_eq!(desk.keyboard(), "Heading \"Ask for the card\"");
}

#[gpui_kit::test]
async fn a_step_chosen_in_the_graph_is_where_the_text_is_then(cx: &mut TestAppContext) {
    let mut desk = graph_of(&long(60), cx).await;
    let far = desk.node("Button", "Step number 48, human");
    desk.ask(Action::Click, far);
    desk.press(&main_key("shift-t"));
    desk.draw();
    let (line, _) = desk.caret();
    assert_eq!(desk.text().lines().nth(line), Some("  s48:"));
    let view = desk.view.clone();
    assert!(desk.cx.update(|_, cx| view.read(cx).front_file().expect("it is open").read(cx).is_on_screen(line, cx)));

    // and from the detail, in one press
    desk.press(&main_key("shift-g"));
    desk.press("tab enter");
    let button = desk.node("Button", "Show in the text");
    desk.ask(Action::Click, button);
    assert_eq!(desk.keyboard(), format!("MultilineTextInput \"{FLOW}\""));
    let (line, _) = desk.caret();
    assert_eq!(desk.text().lines().nth(line), Some("      NEXT: { target: s49 }"));
}

#[gpui_kit::test]
async fn from_a_file_beside_the_flow_the_text_opens_at_the_step(cx: &mut TestAppContext) {
    let pin = format!("delurio: {VERSION}\ngraphs: [.]\n");
    let needs = "schema: delurio-graph/0\nkind: needs\nid: shop.pay\nneeds:\n  - id: pays\n    need: It pays.\n    evidence:\n      - state: charging\n";
    let files = [("delurio.yaml", &*pin), (FLOW, PAY), ("pay/needs.yaml", needs)];
    let mut desk = Desk::judged(&files, cx).await;
    desk.open_path("pay/needs.yaml").await;
    // its folder is checked, the flow's text with it
    desk.press(FILE_START);
    desk.press("#");
    desk.when(|desk| desk.rows("Problems"), |rows| rows.iter().any(|row| row.contains("flow.yaml")));
    desk.press(&main_key("shift-g"));
    desk.when(Desk::tree, |tree| tree.contains("Application"));
    let before = desk.caret();
    let step = desk.node("Button", "Charge it, runs on the server");
    desk.ask(Action::Click, step);
    assert_eq!(desk.caret(), before, "the file in front has no such line");
    // what is found in the flow's text is on its steps here too
    desk.when(Desk::tree, |tree| tree.contains(REFUSED));

    let button = desk.node("Button", "Show in the text");
    desk.ask(Action::Click, button);
    desk.when(Desk::keyboard, |keyboard| *keyboard == format!("MultilineTextInput \"{FLOW}\""));
    let (line, _) = desk.when(Desk::caret, |caret| caret.0 > 0);
    assert_eq!(desk.text().lines().nth(line), Some("  charging:"));
}

#[gpui_kit::test]
async fn a_finding_is_at_the_step_or_the_transition_it_is_in(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    let tree = desk.when(Desk::tree, |tree| tree.contains(REFUSED));
    assert!(tree.contains("description=\"T0: "), "it is read out whole: {tree}");
    assert!(tree.contains("Button \"Paid, final\""), "{tree}");

    let step = desk.node("Button", "REFUSED, Charge it → refused, 1 error");
    desk.ask(Action::Click, step);
    let said = detail(&mut desk).expect("it is chosen");
    assert!(said.contains("Heading \"Problems\"") && said.contains("value=\"T0: "), "{said}");

    // a state nothing leads to, which a check in a process of its own finds
    let text =
        WHOLE.replace("  paid:\n", "  lost: { title: Lost, by: human, on: { GO: { target: paid } } }\n  paid:\n");
    std::fs::write(desk.path(FLOW), text).expect("the file is there");
    desk.come_back();
    let tree = desk.when(Desk::tree, |tree| tree.contains("Button \"Lost, human, 1 "));
    assert!(tree.contains("Button \"PAY, Ask for the card → Paid, asked\""), "{tree}");
}

#[gpui_kit::test]
async fn the_detail_says_what_a_step_has(cx: &mut TestAppContext) {
    let mut desk = graph_of(WHOLE, cx).await;
    desk.press("enter");
    let step = detail(&mut desk).expect("the step is chosen");
    desk.press("tab enter");
    let transition = detail(&mut desk).expect("the transition is");
    let end = desk.node("Button", "Paid, final");
    desk.ask(Action::Click, end);
    let end = detail(&mut desk).expect("the end is");
    insta::assert_snapshot!([step, transition, end].join("\n\n"));
}

#[gpui_kit::test]
async fn the_detail_of_a_state_that_is_not_there_leads_to_who_asks_for_it(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    let missing = desk.node("Button", "refused, Missing state");
    desk.ask(Action::Click, missing);
    let said = detail(&mut desk).expect("it is chosen");
    assert!(said.contains("Heading \"Transitions to it\""), "{said}");
    desk.press("f6 tab tab enter");
    let said = detail(&mut desk).expect("the transition is");
    assert!(said.contains("Heading \"REFUSED, Charge it → refused\""), "{said}");
}

#[gpui_kit::test]
async fn the_detail_is_reached_used_and_left_by_keyboard(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    desk.press("enter f6");
    assert_eq!(desk.keyboard(), "Heading \"Ask for the card\"");
    desk.press("tab tab");
    assert_eq!(desk.keyboard(), "Button \"PAY → Charge it, hasCard\"");
    desk.press("enter");
    assert_eq!(desk.keyboard(), "Heading \"PAY, Ask for the card → Charge it\"", "the button is gone");
    desk.press("tab tab tab enter");
    assert_eq!(chosen(&mut desk).as_deref(), Some("charging"));
    // on to what comes after it, and back
    desk.press("f6");
    assert!(!desk.keyboard().starts_with("Heading \"Charge it\""));
    desk.press("shift-f6");
    assert_eq!(desk.keyboard(), "Heading \"Charge it\"");

    desk.press("escape");
    assert_eq!(desk.keyboard(), "Button \"Charge it, runs on the server\"");
    assert!(detail(&mut desk).is_some(), "it stays until none is chosen");
    desk.press("escape");
    assert_eq!(detail(&mut desk), None);

    desk.press("enter f6");
    let close = desk.node("Button", "Close the detail");
    desk.ask(Action::Click, close);
    assert_eq!((detail(&mut desk), chosen(&mut desk)), (None, None));
    assert_eq!(desk.keyboard(), "Button \"Charge it, runs on the server\"");
}

#[gpui_kit::test]
async fn a_long_detail_is_in_the_tree_whole_and_goes_to_the_button_the_keyboard_is_on(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let mut text =
        "schema: delurio-graph/0\nkind: flow\nid: shop.wide\ntitle: Wide\ninitial: all\nstates:\n".to_owned();
    text.push_str("  all:\n    title: All\n    by: human\n    on:\n");
    for way in 0..40 {
        writeln!(text, "      GO{way}: {{ target: end }}").expect("a string takes text");
    }
    text.push_str("  end: { type: final, title: End }\n");
    let mut desk = graph_of(&text, cx).await;
    desk.press("enter f6");
    let said = detail(&mut desk).expect("it is chosen");
    assert_eq!(said.matches("Button \"GO").count(), 40, "{said}");
    // an agent presses one that is out of sight
    let last = desk.node("Button", "GO39 → End");
    desk.ask(Action::Click, last);
    assert!(detail(&mut desk).expect("it is chosen").contains("Heading \"GO39, All → End\""));
    let all = desk.node("Button", "All, start, human");
    desk.ask(Action::Click, all);
    assert_eq!(desk.keyboard(), "Heading \"All\"", "an agent's press leaves the keyboard in the detail");
    desk.press(&vec!["tab"; 41].join(" "));
    assert_eq!(desk.keyboard(), "Button \"GO39 → End\"");
    desk.draw();
    let (panel, tree) = desk.cx.update(|window, _| {
        (window.find("graph-detail").bounds(), window.debug_a11y_tree_json().expect("a screen reader is connected"))
    });
    let tree: serde_json::Value = serde_json::from_str(&tree).expect("the tree is JSON");
    let nodes = tree["nodes"].as_object().expect("it has nodes");
    let last = nodes.values().find(|node| node["aria"]["label"] == "GO39 → End").expect("it is there");
    let (top, bottom) = (last["bounds"][1].as_f64().expect("a place"), last["bounds"][3].as_f64().expect("a place"));
    let scale = f64::from(desk.cx.update(|window, _| window.scale_factor()));
    let within = f64::from(f32::from(panel.top())) * scale..=f64::from(f32::from(panel.bottom())) * scale;
    assert!(within.contains(&top) && within.contains(&bottom), "{top} to {bottom} is in {within:?}");
}

#[gpui_kit::test]
async fn the_keyboard_goes_along_the_transitions(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    for (key, there) in [
        ("alt-down", "PAY, Ask for the card → Charge it, hasCard"),
        ("alt-right", "LEAVE, Ask for the card → Left"),
        ("alt-right", "PAY, Ask for the card → Charge it, hasCard"),
        ("alt-left", "LEAVE, Ask for the card → Left"),
        ("alt-down", "Left, final"),
        // nothing leaves it
        ("alt-down", "Left, final"),
        ("alt-up", "LEAVE, Ask for the card → Left"),
        // the only one that comes to it
        ("alt-right", "LEAVE, Ask for the card → Left"),
        ("alt-up", "Ask for the card, start, human"),
        ("alt-up", "Ask for the card, start, human"),
        // a step has none beside it
        ("alt-right", "Ask for the card, start, human"),
    ] {
        desk.press(key);
        let keyboard = desk.keyboard();
        // what is found in it may be said by now
        assert!(keyboard.starts_with(&format!("Button \"{there}")), "{key}: {keyboard}");
    }
}

#[gpui_kit::test]
async fn a_name_changed_in_the_file_is_the_same_step(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    desk.when(Desk::tree, |tree| tree.contains(REFUSED));
    let ids = |desk: &mut Desk| {
        ["Charge it, runs on the server", "Paid, final", "LEAVE, Ask for the card → Left"]
            .map(|it| desk.node("Button", it))
    };
    let before = ids(&mut desk);
    let charge = before[0];
    desk.ask(Action::Click, charge);
    let text = PAY.replace("charging", "taking").replace("LEAVE", "GO");
    std::fs::write(desk.path(FLOW), text).expect("the file is there");
    desk.come_back();
    desk.when(Desk::tree, |tree| tree.contains("Button \"GO, Ask for the card → Left\""));
    let after = ["Charge it, runs on the server", "Paid, final", "GO, Ask for the card → Left"]
        .map(|it| desk.node("Button", it));
    assert_eq!(after, before);
    assert_eq!(chosen(&mut desk).as_deref(), Some("taking"));

    // one more is another
    let text = PAY.replace("  paid:", "  paused: { title: Paused, by: human, on: { GO: { target: paid } } }\n  paid:");
    std::fs::write(desk.path(FLOW), text).expect("the file is there");
    desk.come_back();
    desk.when(Desk::tree, |tree| tree.contains("Button \"Paused, human"));
    let paused = desk.tree().lines().find(|line| line.contains("Button \"Paused, human")).map(str::to_owned);
    let name: String = paused.expect("it is there").split('"').nth(1).expect("its name").to_owned();
    let paused = desk.node("Button", &name);
    assert!(!before.contains(&paused));
    assert_eq!(desk.node("Button", "Paid, final"), before[1]);
}

#[gpui_kit::test]
async fn the_last_right_drawing_stays_while_the_text_cannot_be_read_and_says_its_age(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
    desk.press("enter");
    std::fs::write(desk.path(FLOW), PAY.replace("title: Pay", "title: [Pay")).expect("the file is there");
    desk.come_back();
    let tree = desk.when(Desk::tree, |tree| tree.contains("The drawing is of the text as it was"));
    assert!(tree.contains("pay/flow.yaml is no YAML"), "{tree}");
    assert!(!tree.contains("/pay/flow.yaml is no YAML"), "the file is named as the window names it: {tree}");
    assert!(tree.contains("under a minute ago"), "{tree}");
    assert!(tree.contains("Button \"Ask for the card, start, human\""), "{tree}");
    // its places are of another text
    let said = detail(&mut desk).expect("what was chosen stays");
    assert!(!said.contains("Show in the text"), "{said}");
    let caret = desk.caret();
    desk.press("tab tab enter");
    assert_eq!(desk.caret(), caret);

    std::fs::write(desk.path(FLOW), PAY).expect("the file is there");
    desk.come_back();
    desk.when(Desk::tree, |tree| !tree.contains("The drawing is of the text") && tree.contains("1 error"));
}

#[gpui_kit::test]
async fn a_file_of_no_flow_says_so_in_the_graphs_place(cx: &mut TestAppContext) {
    let pin = format!("delurio: {VERSION}\ngraphs: [.]\n");
    let mut desk = Desk::judged(&[("delurio.yaml", &pin), (FLOW, PAY)], cx).await;
    desk.open_path("delurio.yaml").await;
    desk.press(&main_key("shift-g"));
    let panel = desk.when(|desk| desk.tree_of("TabPanel"), |panel| panel.contains("is of no flow"));
    assert!(panel.contains("\"delurio.yaml is of no flow") && !panel.contains("Application"), "{panel}");
}

#[gpui_kit::test]
#[ignore = "times frames, so it needs a machine at rest; run: CARGO_PROFILE_DEV_OPT_LEVEL=2 cargo test \
            -p delurio-desktop --test it a_moved_drawing -- --ignored --nocapture; FLOW=<flow.yaml> times another"]
async fn a_moved_drawing_takes_little_of_a_frame(cx: &mut TestAppContext) {
    let given = std::env::var("FLOW").ok().map(|path| std::fs::read_to_string(path).expect("the flow is there"));
    let mut desk = graph_of(&given.unwrap_or_else(|| long(300)), cx).await;
    let ctrl = Modifiers { control: true, ..Modifiers::default() };
    let mut slowest = Duration::ZERO;
    for (what, first, modifiers) in [
        ("moved, in its own size", "0", Modifiers::default()),
        ("moved, seen whole", "shift-1", Modifiers::default()),
        ("zoomed, from its own size", "0", ctrl),
        ("zoomed, from the whole", "shift-1", ctrl),
    ] {
        desk.press(first);
        let position = desk.cx.update(|window, _| {
            use gpui_kit::test::TestWindowExt as _;
            window.find("graph").bounds().center()
        });
        let mut took: Vec<_> = (0..200)
            .map(|nth| {
                let delta = ScrollDelta::Pixels(point(px(0.), px(if nth < 100 { 12. } else { -12. })));
                let started = Instant::now();
                desk.cx.simulate_event(ScrollEvent { position, delta, modifiers, ..ScrollEvent::default() });
                started.elapsed()
            })
            .collect();
        took.sort();
        println!("{what}: half within {:?}, 95 % within {:?}, the longest {:?}", took[100], took[190], took[199]);
        slowest = slowest.max(took[190]);
    }
    assert!(slowest <= Duration::from_millis(16), "{slowest:?}");
}
