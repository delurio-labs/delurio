//! Closing and quitting with edits not saved: a dialog asks, and nothing is lost unasked.

use std::path::{Path, PathBuf};

use delurio_desktop::folders;
use gpui_kit::TestAppContext;

use crate::support::{Desk, main_key};

const ORDER: &str = "order.yaml";
const PAY: &str = "pay.yaml";

/// A folder with these files on disk, open, with an edit in each.
struct Shop {
    dir: tempfile::TempDir,
    desk: Desk,
}

impl Shop {
    async fn edited(files: &[&str], cx: &mut TestAppContext) -> Self {
        cx.update(delurio_desktop::init);
        Self::another(files, cx).await
    }

    /// The same, in an app that has a window already.
    async fn another(files: &[&str], cx: &mut TestAppContext) -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        let mut desk = Desk::open_folder(Some(dir.path()), cx).await;
        for file in files {
            std::fs::write(dir.path().join(file), format!("id: {file}\n")).expect("a file in it");
            desk.open_file(file);
            desk.press("x");
        }
        Self { dir, desk }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }
}

fn on_disk(path: &Path) -> String {
    std::fs::read_to_string(path).expect("the file is there")
}

fn asks(desk: &mut Desk) -> bool {
    desk.tree().contains("AlertDialog")
}

fn has_quit(cx: &mut TestAppContext) -> bool {
    cx.run_until_parked();
    cx.update(|cx| folders::is_ending(cx))
}

#[gpui_kit::test]
async fn the_question_is_an_alert_dialog_that_starts_on_cancel(cx: &mut TestAppContext) {
    let mut shop = Shop::edited(&[ORDER, PAY], cx).await;
    shop.desk.press(&main_key("shift-w"));
    insta::assert_snapshot!(shop.desk.tree_of("AlertDialog"));
}

#[gpui_kit::test]
async fn cancel_changes_nothing(cx: &mut TestAppContext) {
    let mut shop = Shop::edited(&[ORDER, PAY], cx).await;
    let (tree, text) = (shop.desk.tree(), shop.desk.text());
    for close in ["w", "shift-w", "q"] {
        for back in ["enter", "space", "escape"] {
            shop.desk.press(&main_key(close));
            assert!(asks(&mut shop.desk), "{close}");
            shop.desk.press(back);
            assert_eq!(shop.desk.tree(), tree, "{close}, then {back}");
        }
    }
    assert_eq!(shop.desk.text(), text);
    assert_eq!(on_disk(&shop.path(ORDER)), "id: order.yaml\n");
    assert_eq!(on_disk(&shop.path(PAY)), "id: pay.yaml\n");
}

#[gpui_kit::test]
async fn save_writes_every_file_then_closes_the_window(cx: &mut TestAppContext) {
    let mut shop = Shop::edited(&[ORDER, PAY], cx).await;
    shop.desk.press(&main_key("shift-w"));
    shop.desk.press("tab tab");
    assert_eq!(shop.desk.keyboard(), "Button \"Save\"");
    shop.desk.cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!shop.desk.is_open());
    assert_eq!(on_disk(&shop.path(ORDER)), "xid: order.yaml\n");
    assert_eq!(on_disk(&shop.path(PAY)), "xid: pay.yaml\n");
}

#[gpui_kit::test]
async fn while_it_saves_the_dialog_says_so_and_takes_no_answer(cx: &mut TestAppContext) {
    let mut shop = Shop::edited(&[ORDER], cx).await;
    shop.desk.press(&main_key("shift-w"));
    shop.desk.press("tab tab");
    shop.desk.press_and_look("enter");
    insta::assert_snapshot!(shop.desk.tree_of("AlertDialog"));
    shop.desk.press_and_look("escape");
    assert!(shop.desk.is_open());
    cx.run_until_parked();
    assert!(!shop.desk.is_open());
    assert_eq!(on_disk(&shop.path(ORDER)), "xid: order.yaml\n");
}

#[gpui_kit::test]
async fn discard_closes_the_window_and_leaves_the_disk(cx: &mut TestAppContext) {
    let mut shop = Shop::edited(&[ORDER], cx).await;
    shop.desk.press(&main_key("shift-w"));
    shop.desk.press("tab");
    assert_eq!(shop.desk.keyboard(), "Button \"Don't save\"");
    shop.desk.cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!shop.desk.is_open());
    assert_eq!(on_disk(&shop.path(ORDER)), "id: order.yaml\n");
}

#[gpui_kit::test]
async fn the_systems_close_button_asks_too(cx: &mut TestAppContext) {
    let mut shop = Shop::edited(&[ORDER], cx).await;
    for _ in 0..2 {
        // again while it asks: still one question
        assert!(!shop.desk.cx.simulate_close(), "it stays open");
        shop.desk.draw();
        assert_eq!(shop.desk.tree().matches("AlertDialog").count(), 1);
    }
    shop.desk.press("escape");
    shop.desk.press(&main_key("z"));
    assert!(shop.desk.cx.simulate_close(), "an edit undone leaves nothing to save");
}

#[gpui_kit::test]
async fn closing_a_file_asks_about_that_file_alone(cx: &mut TestAppContext) {
    let mut shop = Shop::edited(&[ORDER, PAY], cx).await;
    shop.desk.press(&main_key("w"));
    assert!(shop.desk.tree_of("AlertDialog").contains("1 file has edits"));
    shop.desk.press("tab tab enter");
    assert_eq!(on_disk(&shop.path(PAY)), "xid: pay.yaml\n");
    assert_eq!(on_disk(&shop.path(ORDER)), "id: order.yaml\n");
    assert_eq!(shop.desk.tabs(), [(format!("{ORDER}, changed, not saved"), true)]);

    shop.desk.press(&main_key("w"));
    shop.desk.press("tab enter");
    assert_eq!(shop.desk.tabs(), []);
    assert_eq!(on_disk(&shop.path(ORDER)), "id: order.yaml\n");
}

#[gpui_kit::test]
async fn a_file_that_cannot_be_saved_keeps_the_window_open_and_says_why(cx: &mut TestAppContext) {
    let mut shop = Shop::edited(&[ORDER, PAY], cx).await;
    // a folder in the file's place
    std::fs::remove_file(shop.path(ORDER)).expect("the file is there");
    std::fs::create_dir(shop.path(ORDER)).expect("its place is free");

    shop.desk.press(&main_key("shift-w"));
    shop.desk.press("tab tab enter");
    assert!(shop.desk.is_open() && !asks(&mut shop.desk));
    let alert = shop.desk.tree_of("Alert");
    assert!(alert.contains("order.yaml couldn't be saved: "), "{alert}");
    assert_eq!(on_disk(&shop.path(PAY)), "xid: pay.yaml\n", "the other one is saved");
    let tabs = shop.desk.tabs();
    assert_eq!(tabs, [(format!("{ORDER}, changed, not saved"), false), (PAY.to_owned(), true)]);

    shop.desk.press("y");
    assert!(!shop.desk.tree().contains("Alert"), "an edit takes the notice away");
}

#[gpui_kit::test]
async fn quitting_asks_once_for_every_window(cx: &mut TestAppContext) {
    let mut one = Shop::edited(&[ORDER], cx).await;
    let mut two = Shop::another(&[PAY], cx).await;

    two.desk.press(&main_key("q"));
    one.desk.draw();
    assert!(!asks(&mut one.desk), "one question for them all");
    assert!(two.desk.tree_of("AlertDialog").contains("2 files have edits"));
    two.desk.press("escape");
    assert!(!has_quit(cx));

    two.desk.press(&main_key("q"));
    two.desk.press("tab tab");
    two.desk.cx.simulate_keystrokes("enter");
    assert!(has_quit(cx));
    assert_eq!(on_disk(&one.path(ORDER)), "xid: order.yaml\n");
    assert_eq!(on_disk(&two.path(PAY)), "xid: pay.yaml\n");
}

#[gpui_kit::test]
async fn quitting_asks_again_about_edits_made_since(cx: &mut TestAppContext) {
    let mut one = Shop::edited(&[ORDER], cx).await;
    let mut two = Shop::another(&[PAY], cx).await;
    one.desk.press(&main_key("z"));

    two.desk.press(&main_key("q"));
    assert!(two.desk.tree_of("AlertDialog").contains("1 file has edits"));
    one.desk.press("y");
    two.desk.press("tab enter");
    assert!(!has_quit(cx));
    assert!(two.desk.tree_of("AlertDialog").contains("2 files have edits"));
}

#[gpui_kit::test]
async fn quitting_asks_again_when_it_is_another_file_that_is_edited(cx: &mut TestAppContext) {
    let mut one = Shop::edited(&[ORDER], cx).await;
    let mut two = Shop::another(&[ORDER], cx).await;
    let mut three = Shop::another(&[PAY], cx).await;
    one.desk.press(&main_key("z"));

    three.desk.press(&main_key("q"));
    // as many files as it asked about, but not the same
    one.desk.press("y");
    two.desk.press(&main_key("z"));
    three.desk.press("tab enter");
    assert!(!has_quit(cx));
    assert!(asks(&mut three.desk));
}

#[gpui_kit::test]
async fn quitting_with_all_saved_asks_nothing(cx: &mut TestAppContext) {
    let mut shop = Shop::edited(&[ORDER], cx).await;
    shop.desk.press(&main_key("z"));
    shop.desk.cx.simulate_keystrokes(&main_key("q"));
    assert!(has_quit(cx));
}
