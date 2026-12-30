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

use crate::support::{Desk, main_key};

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
    TabList "Views" orientation="Horizontal" size_of_set=2
      Tab "Text" on_action=["Click","Focus"] selected=true position_in_set=0
      Tab "Graph" on_action=["Click","Focus"] selected=false position_in_set=1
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

    let tab = desk.node("Tab", "Graph");
    desk.ask(Action::Click, tab);
    assert_eq!(shown(&mut desk), View::Graph);
}

#[gpui_kit::test]
async fn every_step_and_transition_is_in_the_tree(cx: &mut TestAppContext) {
    let mut desk = graph_of(PAY, cx).await;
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

    let to = at + point(px(-120.), px(40.));
    desk.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    desk.cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    desk.cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    desk.draw();
    assert_eq!(place(&mut desk, "s0"), to);
    assert_eq!(chosen(&mut desk).as_deref(), Some("s0"), "a drag chooses nothing else");

    // the ground
    desk.cx.simulate_click(to + point(px(-200.), px(0.)), Modifiers::default());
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
