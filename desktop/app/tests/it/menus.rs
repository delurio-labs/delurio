//! The menu bar, by keyboard and by mouse.

use delurio_desktop::theme::{Choice, choice};
use gpui_kit::TestAppContext;

use crate::support::Desk;

const ORDER: &str = "cafe/order.yaml";
const MENUS: [&str; 4] = ["File", "Edit", "View", "Help"];

fn text(desk: &mut Desk) -> String {
    let view = desk.view.clone();
    desk.cx.update(|_, cx| view.read(cx).front_file().expect("a file is open").read(cx).text(cx).to_string())
}

/// Chooses an item as a person does: to the menu, open it, down to the item, Enter.
fn choose(desk: &mut Desk, menu: &str, item: &str) {
    let at = MENUS.iter().position(|name| *name == menu).expect("a menu of the bar");
    desk.press("f10");
    for _ in 0..at {
        desk.press("right");
    }
    desk.press("down");
    let items = items(desk);
    let at = items.iter().position(|name| name == item).unwrap_or_else(|| panic!("no {item} in {items:?}"));
    for _ in 0..=at {
        desk.press("down");
    }
    desk.press("enter");
}

fn items(desk: &mut Desk) -> Vec<String> {
    let menu = desk.tree_of("Menu");
    menu.lines()
        .filter_map(|line| line.trim_start().strip_prefix("MenuItem"))
        .filter_map(|line| line.split('"').nth(1).map(str::to_owned))
        .collect()
}

#[gpui_kit::test]
async fn f10_goes_to_the_bar_and_the_arrows_round_it(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    desk.press("f10");
    assert_eq!(desk.keyboard(), "MenuItem \"File\"");
    // Home and End do not leave an open menu
    desk.press("down end");
    assert!(desk.tree_of("MenuBar").contains("\"File\" on_action=[\"Click\",\"Focus\"] expanded=true"));
    desk.press("escape f10");
    for (key, menu) in [
        ("right", "Edit"),
        ("right", "View"),
        ("right", "Help"),
        ("right", "File"),
        ("left", "Help"),
        ("home", "File"),
        ("end", "Help"),
    ] {
        desk.press(key);
        assert_eq!(desk.keyboard(), format!("MenuItem \"{menu}\""), "{key}");
    }
    desk.press("escape");
    assert_eq!(desk.keyboard(), "Tree \"Files\"", "back where it was");
}

#[gpui_kit::test]
async fn every_menu_opens_with_its_items_in_the_tree(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER], cx).await;
    desk.press("f10 down");
    insta::assert_snapshot!(desk.tree_of("MenuBar"));
    for menu in MENUS {
        insta::assert_snapshot!(format!("menu_{menu}"), desk.tree_of("Menu"));
        desk.press("right");
    }
    desk.press("escape");
    assert!(desk.keyboard().contains(ORDER), "back in the text: {}", desk.keyboard());
}

#[gpui_kit::test]
async fn an_edit_item_acts_on_the_text_the_person_came_from(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER], cx).await;
    let before = text(&mut desk);
    desk.press("x");
    choose(&mut desk, "Edit", "Undo");
    assert_eq!(text(&mut desk), before);
    choose(&mut desk, "Edit", "Redo");
    assert_ne!(text(&mut desk), before);
}

#[gpui_kit::test]
async fn an_edit_item_reaches_the_file_from_a_side_panel(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER], cx).await;
    desk.press("f6");
    choose(&mut desk, "Edit", "Select all");
    choose(&mut desk, "Edit", "Cut");
    assert_eq!(text(&mut desk), "");
}

#[gpui_kit::test]
async fn a_file_closes_and_a_panel_hides_from_the_menus(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER], cx).await;
    choose(&mut desk, "File", "Close file");
    assert_eq!(desk.tabs(), []);
    choose(&mut desk, "View", "Problems");
    assert_eq!(desk.keyboard(), "ListBox \"Problems\"");
    choose(&mut desk, "View", "Hide this panel");
    assert!(!desk.tree().contains("Region \"Problems\""));
}

#[gpui_kit::test]
async fn the_theme_in_use_is_marked(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    for (item, chosen, dark) in [
        ("Dark theme", Choice::Dark, true),
        ("Light theme", Choice::Light, false),
        ("System theme", Choice::System, false),
    ] {
        choose(&mut desk, "View", item);
        let now = desk.cx.update(|_, cx| {
            use gpui_kit::component::ActiveTheme as _;
            (choice(cx), cx.theme().mode.is_dark())
        });
        assert_eq!(now, (chosen, dark), "{item}");

        desk.press("f10 end left down");
        let menu = desk.tree_of("Menu");
        let marked: Vec<_> = menu.lines().filter(|line| line.contains("toggled=\"True\"")).collect();
        assert!(marked.len() == 1 && marked[0].contains(item), "{item}: {menu}");
        desk.press("escape");
    }
}

#[gpui_kit::test]
async fn help_copies_the_diagnostics_and_says_so(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    choose(&mut desk, "Help", "Copy diagnostics");
    let copied = desk.cx.read_from_clipboard().and_then(|item| item.text()).expect("something was copied");
    assert!(copied.starts_with("delurio-desktop ") && copied.contains("\ngpui-kit "), "{copied}");
    assert!(desk.tree().contains("Status \"Diagnostics copied: "), "{}", desk.tree());
}
