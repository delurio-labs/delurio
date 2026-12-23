//! The window by keyboard alone.

use delurio_desktop::panels::Side;
use gpui_kit::TestAppContext;

use crate::support::Desk;

const ORDER: &str = "cafe/order.yaml";
const PAY: &str = "cafe/pay.yaml";
const MENU: &str = "cafe/menu.yaml";

/// Ctrl, or a Mac's Cmd.
fn main_key(key: &str) -> String {
    format!("{}-{key}", if cfg!(target_os = "macos") { "cmd" } else { "ctrl" })
}

fn front(desk: &mut Desk) -> Option<String> {
    desk.tabs().into_iter().find_map(|(name, front)| front.then_some(name))
}

fn text(desk: &mut Desk) -> String {
    let view = desk.view.clone();
    desk.cx.update(|_, cx| view.read(cx).front_file().expect("a file is open").read(cx).text(cx).to_string())
}

#[gpui_kit::test]
async fn starts_on_the_files(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    assert_eq!(desk.keyboard(), "Tree \"Files\"");
}

#[gpui_kit::test]
async fn f6_goes_round_the_parts_of_the_window_and_shift_f6_back(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER], cx).await;
    let file = desk.keyboard();
    assert!(file.contains(ORDER), "a file opens with the keyboard in its text: {file}");

    let round = ["ListBox \"Outline\"", "ListBox \"References\"", "ListBox \"Problems\"", "Tree \"Files\"", &file];
    for part in round {
        desk.press("f6");
        assert_eq!(desk.keyboard(), part);
    }
    for part in round.iter().rev().skip(1).chain([&&*file]) {
        desk.press("shift-f6");
        assert_eq!(desk.keyboard(), *part);
    }
}

#[gpui_kit::test]
async fn each_panel_has_a_key_that_shows_it_and_one_that_hides_it(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER], cx).await;
    let file = desk.keyboard();
    for (side, key) in [(Side::Files, "e"), (Side::Outline, "o"), (Side::References, "r"), (Side::Problems, "m")] {
        let (name, key) = (side.name(), main_key(&format!("shift-{key}")));
        desk.press(&key);
        assert!(desk.keyboard().ends_with(&format!("\"{name}\"")), "{name}: {}", desk.keyboard());

        desk.press("shift-escape");
        assert_eq!(desk.keyboard(), file, "{name} hidden");
        assert!(!desk.tree().contains(&format!("Region \"{name}\"")), "{name} is still in the tree");

        desk.press(&key);
        assert!(desk.tree().contains(&format!("Region \"{name}\"")), "{name} is back");
    }
}

#[gpui_kit::test]
async fn keys_still_work_with_every_panel_hidden(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    desk.press("shift-escape shift-escape shift-escape shift-escape");
    desk.press(&main_key("shift-m"));
    assert_eq!(desk.keyboard(), "ListBox \"Problems\"");
}

#[gpui_kit::test]
async fn ctrl_tab_goes_through_the_files_and_round(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER, PAY, MENU], cx).await;
    for (key, file) in [("ctrl-tab", ORDER), ("ctrl-tab", PAY), ("ctrl-shift-tab", ORDER), ("ctrl-shift-tab", MENU)] {
        desk.press(key);
        assert_eq!(front(&mut desk).as_deref(), Some(file), "{key}");
        assert!(desk.keyboard().contains(file), "{key}: the keyboard is in {}", desk.keyboard());
    }
}

#[gpui_kit::test]
async fn a_tab_is_reached_by_tab_and_the_arrows(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER, PAY], cx).await;
    // Tab indents in the text, so on from the panel before it
    desk.press(&main_key("shift-e"));
    desk.press("tab");
    assert_eq!(desk.keyboard(), format!("Tab \"{PAY}\""));
    desk.press("left enter");
    assert_eq!(front(&mut desk).as_deref(), Some(ORDER));
}

#[gpui_kit::test]
async fn closing_the_file_in_front_shows_its_neighbour(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER, PAY, MENU], cx).await;
    desk.press("ctrl-shift-tab");
    for (left, in_front) in [(2, Some(MENU)), (1, Some(ORDER)), (0, None)] {
        desk.press(&main_key("w"));
        assert_eq!(desk.tabs().len(), left);
        assert_eq!(front(&mut desk).as_deref(), in_front, "{left} left");
    }
    assert_eq!(desk.keyboard(), "Tree \"Files\"", "with no file left");
}

#[gpui_kit::test]
async fn tab_and_shift_tab_walk_the_window_and_stop_nowhere_twice(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER, PAY], cx).await;
    let (front, text) = (format!("Tab \"{PAY}\""), format!("MultilineTextInput \"{PAY}\""));

    desk.press(&main_key("shift-e"));
    for stop in [&front, &text] {
        desk.press("tab");
        assert_eq!(desk.keyboard(), *stop);
    }

    desk.press(&main_key("shift-r"));
    for stop in ["ListBox \"Outline\"", "ListBox \"Problems\"", &text] {
        desk.press("shift-tab");
        assert_eq!(desk.keyboard(), stop);
    }
}

#[gpui_kit::test]
async fn opening_an_open_file_shows_its_tab_and_keeps_its_edits(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&[ORDER], cx).await;
    let before = text(&mut desk);
    desk.press("x");
    let edited = text(&mut desk);
    assert_ne!(edited, before);

    desk.open_file(PAY);
    desk.open_file(ORDER);
    assert_eq!(desk.tabs(), [(ORDER.to_owned(), true), (PAY.to_owned(), false)]);
    assert_eq!(text(&mut desk), edited);
}

#[gpui_kit::test]
async fn the_window_closes_by_key(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    desk.cx.simulate_keystrokes(&main_key("shift-w"));
    assert_eq!(cx.windows().len(), 0);
}
