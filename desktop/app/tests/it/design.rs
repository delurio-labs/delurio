//! The screens of the flow in front, as wireframes in the place of its text: F(desktop.local.edit) `showDesign`.

use std::fmt::Write as _;

use delurio_core::check::VERSION;
use gpui_kit::{SharedString, TestAppContext, accesskit::Action};

use crate::support::{Desk, main_key};

const FLOW: &str = "pay/flow.yaml";
const UI: &str = "pay/ui.yaml";
const CATALOG: &str = "pay/catalog/en.json";

/// Paying in a shop. Its second step shows nothing.
const PAY: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.pay
title: Pay
context:
  method: { values: [card, cash], initial: card }
initial: asking
states:
  asking:
    title: Ask for the card
    by: human
    description: The shop asks once.
    on:
      PAY: { target: charging }
  charging:
    title: Charge it
    on:
      CHARGED: { target: paid }
  paid:
    type: final
    title: Paid
";

const SCREENS: &str = "\
schema: delurio-graph/0
kind: ui
id: shop.pay
flow: shop.pay
catalog: catalog/en.json
locales: [en]
samples:
  cart.lines: [ { name: Tea, price: '3' }, { name: Bread, price: '2' } ]
nodes:
  page: { type: page, component: Page, role: main, name: { labelledBy: title }, in: [asking, paid], initialFocus: pay }
  title: { type: text, component: Heading, role: heading, text: { key: Pay.title }, in: [asking, paid] }
  cart: { type: list, component: List, role: table, name: { key: Pay.cart }, in: [asking] }
  colName: { type: text, component: Text, role: columnheader, text: { key: Pay.name }, in: [asking] }
  colPrice: { type: text, component: Text, role: columnheader, text: { key: Pay.price }, in: [asking] }
  name: { type: text, component: Text, role: cell, repeat: cart.lines, text: { key: Pay.line, params: { words: row.name } }, in: [asking] }
  price: { type: text, component: Text, role: cell, repeat: cart.lines, text: { key: Pay.line, params: { words: row.price } }, in: [asking] }
  code:
    type: field
    component: TextField
    role: textbox
    text: { key: Pay.code }
    in: [asking]
  keep: { type: field, component: Checkbox, role: checkbox, text: { key: Pay.keep }, checked: true, in: [asking] }
  pay:
    type: action
    component: Button
    role: button
    intent: confirm
    text: { key: Pay.pay }
    when: \"method == 'card'\"
    in: [asking]
    emits: PAY
  told: { type: text, component: Text, text: { key: Pay.told, params: { sum: cart.sum } }, in: [paid] }
";

const WORDS: &str = r#"{
  "Pay.cart": "Basket",
  "Pay.code": "Code",
  "Pay.keep": "Keep the card",
  "Pay.line": "{words}",
  "Pay.name": "Name",
  "Pay.pay": "Pay",
  "Pay.price": "Price",
  "Pay.title": "Your basket",
  "Pay.told": "You paid {sum}."
}
"#;

/// The folder with these files of the flow, one of them open, and the caret at these words of it.
async fn desk_at(ui: &str, file: &str, words: &str, cx: &mut TestAppContext) -> Desk {
    let pin = format!("delurio: {VERSION}\ngraphs: [.]\n");
    let files = [("delurio.yaml", &*pin), (FLOW, PAY), (UI, ui), (CATALOG, WORDS)];
    let mut desk = Desk::judged(&files, cx).await;
    desk.open_path(file).await;
    let text = desk.text();
    let line = text[..text.find(words).expect("it is in the text")].matches('\n').count();
    // a long line is several on screen
    while desk.caret().0 < line {
        desk.press("down");
    }
    desk
}

/// The same, with the screens shown.
async fn screens_at(ui: &str, file: &str, words: &str, cx: &mut TestAppContext) -> Desk {
    let mut desk = desk_at(ui, file, words, cx).await;
    desk.press(&main_key("shift-d"));
    desk.when(Desk::tree, |tree| tree.contains("List \"Screens of shop.pay\""));
    desk.draw();
    desk
}

/// What the detail says, or nothing when there is none.
fn detail(desk: &mut Desk) -> Option<String> {
    let has_one = desk.tree().contains("Complementary \"Detail\"");
    has_one.then(|| desk.tree_of("Complementary"))
}

/// Whether a node of the tree is wholly in what is seen of the screens.
fn is_in_view(desk: &mut Desk, role: &str, name: &str) -> bool {
    use gpui_kit::test::TestWindowExt as _;

    let (seen, scale, tree) = desk.cx.update(|window, _| {
        let tree = window.debug_a11y_tree_json().expect("a screen reader is connected");
        (window.find("design").bounds(), f64::from(window.scale_factor()), tree)
    });
    let tree: serde_json::Value = serde_json::from_str(&tree).expect("the tree is JSON");
    let nodes = tree["nodes"].as_object().expect("it has nodes");
    let node = nodes.values().find(|node| node["aria"]["role"] == role && node["aria"]["label"] == name);
    let bounds = &node.expect("it is in the tree")["bounds"];
    let (top, bottom) = (bounds[1].as_f64().expect("a place"), bounds[3].as_f64().expect("a place"));
    top >= f64::from(f32::from(seen.top())) * scale && bottom <= f64::from(f32::from(seen.bottom())) * scale
}

#[gpui_kit::test]
async fn everything_on_every_screen_is_in_the_tree_with_its_role_and_name(cx: &mut TestAppContext) {
    let mut desk = screens_at(SCREENS, FLOW, "schema", cx).await;
    insta::assert_snapshot!(desk.tree_of("TabPanel"));
}

#[gpui_kit::test]
async fn it_goes_to_the_screen_of_the_step_the_caret_is_in(cx: &mut TestAppContext) {
    let mut desk = screens_at(SCREENS, FLOW, "title: Paid", cx).await;
    desk.when(Desk::keyboard, |keyboard| keyboard == "Heading \"Paid\"");
    assert!(detail(&mut desk).expect("the screen is chosen").contains("value=\"Step, paid\""));

    // the outline moves the caret with the screens still shown
    desk.press(&main_key("shift-o"));
    desk.when(|desk| desk.rows("Outline"), |rows| rows.len() > 3);
    let row = desk.rows("Outline").iter().position(|row| row.starts_with("charging, ")).expect("it has the step");
    desk.press("home");
    desk.press(&vec!["down"; row].join(" "));
    desk.press("enter");
    let tree = desk.when(Desk::tree, |tree| tree.contains("charging shows no screen."));
    assert!(tree.contains("Heading \"Ask for the card\""), "the screens stay: {tree}");
    assert_eq!(detail(&mut desk), None);
    // it gets one, with the caret where it was
    let ui = SCREENS.replace(
        "text: { key: Pay.title }, in: [asking, paid]",
        "text: { key: Pay.title }, in: [asking, charging, paid]",
    );
    std::fs::write(desk.path(UI), ui).expect("the file is there");
    desk.come_back();
    let tree = desk.when(Desk::tree, |tree| tree.contains("Heading \"Charge it\""));
    assert!(!tree.contains("shows no screen"), "{tree}");
    assert!(detail(&mut desk).expect("its screen is chosen").contains("value=\"Step, charging\""));
}

#[gpui_kit::test]
async fn from_the_screens_own_file_it_goes_to_the_node_the_caret_is_in(cx: &mut TestAppContext) {
    let mut desk = screens_at(SCREENS, UI, "intent: confirm", cx).await;
    desk.when(Desk::keyboard, |keyboard| keyboard == "Button \"Pay\"");
    let said = detail(&mut desk).expect("the node is chosen");
    for words in ["Node, pay", "Role: button", "Sends: PAY", "Shown when: method == 'card'", "The keyboard starts here"]
    {
        assert!(
            said.contains(&format!("value={words:?}")) || said.contains(&format!("value={words}")),
            "{words}: {said}"
        );
    }
    // and from the very start of its line
    desk.press(&main_key("shift-t"));
    while !desk.text().lines().nth(desk.caret().0).is_some_and(|line| line.starts_with("  keep:")) {
        desk.press("up");
    }
    desk.press("home home");
    assert_eq!(desk.caret().1, 0);
    desk.press(&main_key("shift-d"));
    desk.when(Desk::keyboard, |keyboard| keyboard == "CheckBox \"Keep the card\"");
    // what is chosen on the screens moves the caret of the file they are in
    let field = desk.node("TextInput", "Code");
    desk.ask(Action::Click, field);
    let (line, _) = desk.caret();
    assert_eq!(desk.text().lines().nth(line), Some("  code:"));
    assert_eq!(desk.keyboard(), "TextInput \"Code\"");
}

#[gpui_kit::test]
async fn the_screens_are_gone_through_by_keyboard(cx: &mut TestAppContext) {
    let mut desk = screens_at(SCREENS, FLOW, "schema", cx).await;
    // a sample value is missing, which is said first
    desk.press("home");
    assert_eq!(desk.keyboard(), "Heading \"1 thing isn't drawn as the graph says\"");
    desk.press("enter");
    assert_eq!(detail(&mut desk), None, "it has no place of its own");
    for (key, there) in [
        ("down", "ListItem \"no sample value"),
        ("down", "Heading \"Ask for the card\""),
        ("down", "Heading \"Your basket\""),
        ("down", "Table \"Basket\""),
        ("down", "ColumnHeader \"Name\""),
        ("pagedown", "Heading \"Paid\""),
        ("pagedown", "Heading \"Paid\""),
        ("end", "Label "),
        ("down", "Label "),
        ("pageup", "Heading \"Paid\""),
        ("up", "Button \"Pay\""),
        ("pageup", "Heading \"Ask for the card\""),
    ] {
        desk.press(key);
        let tree = desk.tree();
        let line = tree.lines().find(|line| line.ends_with("<- keyboard")).unwrap_or_default().trim_start();
        assert!(line.starts_with(there), "{key}: {line}");
    }

    desk.press("enter f6");
    assert_eq!(desk.keyboard(), "Heading \"Ask for the card\"");
    assert!(detail(&mut desk).expect("it is chosen").contains("<- keyboard"));
    desk.press("tab");
    assert_eq!(desk.keyboard(), "Button \"Show in the text\"");
    desk.press("escape");
    assert!(!detail(&mut desk).expect("it stays").contains("<- keyboard"));
    desk.press("escape");
    assert_eq!(detail(&mut desk), None);
    desk.press("enter f6 tab tab");
    let close = desk.node("Button", "Close the detail");
    desk.ask(Action::Click, close);
    assert_eq!((detail(&mut desk), desk.keyboard()), (None, "Heading \"Ask for the card\"".to_owned()));
}

#[gpui_kit::test]
async fn a_node_is_shown_in_the_text_it_is_in(cx: &mut TestAppContext) {
    let mut desk = screens_at(SCREENS, FLOW, "schema", cx).await;
    let before = desk.caret();
    let pay = desk.node("Button", "Pay");
    desk.ask(Action::Click, pay);
    assert_eq!(desk.caret(), before, "the file in front has no such line");
    let button = desk.node("Button", "Show in the text");
    desk.ask(Action::Click, button);
    desk.when(Desk::keyboard, |keyboard| *keyboard == format!("MultilineTextInput \"{UI}\""));
    let (line, _) = desk.when(Desk::caret, |caret| caret.0 > 0);
    assert_eq!(desk.text().lines().nth(line), Some("  pay:"));
}

#[gpui_kit::test]
async fn a_click_chooses_what_it_is_on_and_not_what_that_is_in(cx: &mut TestAppContext) {
    let mut desk = screens_at(SCREENS, FLOW, "schema", cx).await;
    desk.click(("design-node-name", 1_usize));
    desk.draw();
    let said = detail(&mut desk).expect("it is chosen");
    assert!(said.contains("Heading \"Bread\"") && said.contains("Node, name"), "{said}");
}

#[gpui_kit::test]
async fn a_finding_is_on_each_screen_that_shows_its_node_and_on_its_steps_own(cx: &mut TestAppContext) {
    let ui = SCREENS.replace("text: { key: Pay.title }", "text: { key: Pay.titel }");
    let mut desk = screens_at(SCREENS, UI, "schema", cx).await;
    // the folder is checked as a file of it is written
    std::fs::write(desk.path(UI), ui).expect("the file is there");
    desk.come_back();
    let found =
        |tree: &str| tree.lines().filter(|line| line.contains("Heading \"⟨") && line.contains("1 error")).count();
    let tree = desk.when(Desk::tree, |tree| found(tree) == 2);
    assert!(tree.contains("Button \"Pay\" "), "{tree}");
    assert!(tree.contains("Pay.titel"), "it is read out whole: {tree}");
    desk.press("home pagedown down enter");
    let said = detail(&mut desk).expect("it is chosen");
    assert!(said.contains("Heading \"Problems\"") && said.contains("value=\"T"), "{said}");

    // a step that nothing leads to
    std::fs::write(desk.path(FLOW), format!("{PAY}  lost:\n    type: final\n    title: Lost\n"))
        .expect("the file is there");
    std::fs::write(desk.path(UI), SCREENS.replace("in: [asking, paid] }", "in: [asking, paid, lost] }"))
        .expect("the file is there");
    desk.come_back();
    let tree = desk.when(Desk::tree, |tree| tree.contains("Heading \"Lost, 1 "));
    assert!(!tree.contains("Pay.titel"), "{tree}");
}

#[gpui_kit::test]
async fn the_last_right_screens_stay_while_the_text_cannot_be_read_and_say_their_age(cx: &mut TestAppContext) {
    let mut desk = screens_at(SCREENS, UI, "schema", cx).await;
    let pay = desk.node("Button", "Pay");
    desk.ask(Action::Click, pay);
    desk.press("f6 tab");
    assert_eq!(desk.keyboard(), "Button \"Show in the text\"");
    std::fs::write(desk.path(UI), SCREENS.replace("locales: [en]", "locales: [en")).expect("the file is there");
    desk.come_back();
    let tree = desk.when(Desk::tree, |tree| tree.contains("The drawing is of the text as it was"));
    assert!(tree.contains("Button \"Pay\" "), "{tree}");
    assert!(!tree.contains("Show in the text"), "its place is in another text: {tree}");
    assert_eq!(desk.keyboard(), "Heading \"Pay\"");

    // what is chosen stays so, by its name
    let more = SCREENS.replace(
        "  title: {",
        "  first: { type: text, component: Text, text: { literal: Hello }, in: [asking] }\n  title: {",
    );
    std::fs::write(desk.path(UI), more).expect("the file is there");
    desk.come_back();
    let tree = desk.when(Desk::tree, |tree| tree.contains("value=\"Hello\""));
    assert!(!tree.contains("The drawing is of the text"), "{tree}");
    assert!(detail(&mut desk).expect("it is chosen").contains("Node, pay"));
}

#[gpui_kit::test]
async fn a_flow_with_no_screen_and_a_file_of_no_flow_say_so(cx: &mut TestAppContext) {
    let pin = format!("delurio: {VERSION}\ngraphs: [.]\n");
    let mut desk = Desk::judged(&[("delurio.yaml", &pin), (FLOW, PAY)], cx).await;
    desk.open_path(FLOW).await;
    desk.press(&main_key("shift-d"));
    desk.when(|desk| desk.tree_of("TabPanel"), |panel| panel.contains("This flow shows no screens."));
    desk.open_path("delurio.yaml").await;
    desk.when(|desk| desk.tree_of("TabPanel"), |panel| panel.contains("is of no flow"));
}

#[gpui_kit::test]
async fn a_flow_of_many_screens_is_in_the_tree_whole_and_any_of_it_is_brought_into_view(cx: &mut TestAppContext) {
    let mut flow = "schema: delurio-graph/0\nkind: flow\nid: shop.pay\ntitle: Pay\ninitial: s0\nstates:\n".to_owned();
    let mut ui = SCREENS[..SCREENS.find("samples:").expect("it has some")].to_owned() + "nodes:\n";
    for step in 0..20 {
        let next =
            if step < 19 { format!("on: {{ NEXT: {{ target: s{} }} }}", step + 1) } else { "type: final".into() };
        writeln!(flow, "  s{step}: {{ title: Step {step}, {next} }}").expect("a string takes text");
        for node in 0..15 {
            writeln!(ui, "  n{step}x{node}: {{ type: action, component: Button, role: button, text: {{ literal: Press {step} {node} }}, in: [s{step}] }}")
                .expect("a string takes text");
        }
    }
    let pin = format!("delurio: {VERSION}\ngraphs: [.]\n");
    let files = [("delurio.yaml", &*pin), (FLOW, &*flow), (UI, &*ui), (CATALOG, WORDS)];
    let mut desk = Desk::judged(&files, cx).await;
    desk.open_path(FLOW).await;
    desk.press(&main_key("shift-d"));
    let tree = desk.when(Desk::tree, |tree| tree.contains("Region \"Step 19\""));
    assert_eq!(tree.matches("Button \"Press ").count(), 300);

    assert!(!is_in_view(&mut desk, "Button", "Press 12 7"));
    let far = desk.node("Button", "Press 12 7");
    desk.ask(Action::ScrollIntoView, far);
    desk.draw();
    assert!(is_in_view(&mut desk, "Button", "Press 12 7"));
    assert_eq!(desk.keyboard(), "Heading \"Step 0\"", "to look moves nothing");
    desk.press("end");
    desk.draw();
    assert!(is_in_view(&mut desk, "Button", "Press 19 14"));
    desk.press("pageup pageup");
    desk.draw();
    assert!(is_in_view(&mut desk, "Heading", "Step 18"));
    // an agent presses one that is out of sight
    let first = desk.node("Button", "Press 0 3");
    desk.ask(Action::Click, first);
    desk.draw();
    assert!(is_in_view(&mut desk, "Button", "Press 0 3"));
    assert!(detail(&mut desk).expect("it is chosen").contains("Node, n0x3"));
}

#[gpui_kit::test]
async fn a_control_says_that_it_is_disabled_and_which_one_it_is_when_it_has_no_role(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let ui = SCREENS
        .replace("    in: [asking]\n    emits: PAY", "    in: [asking]\n    disabledIn: [asking]\n    emits: PAY")
        .replace("    role: textbox\n", "    native: date\n");
    let mut desk = screens_at(&ui, FLOW, "schema", cx).await;
    let tree = desk.tree_of("TabPanel");
    let line = |name: &str| tree.lines().find(|line| line.contains(name)).expect("it is there").trim().to_owned();
    assert!(line("Button \"Pay\"").contains("It is disabled in this step"), "{tree}");
    let disabled = desk.cx.update(|window, _| {
        ["pay", "keep"].map(|node| window.find((SharedString::from(format!("design-node-{node}")), 0_usize)).disabled())
    });
    assert_eq!(disabled, [Some(true), None]);
    assert!(line("DateInput \"Code\"").contains("HTML control with no role: date"), "{tree}");
    assert!(!tree.contains("It has no role"), "{tree}");
}
