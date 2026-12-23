//! What a screen reader finds in the window, whole, in each of its states. A change here is a change to what people
//! hear: read the difference as one.

use gpui_kit::TestAppContext;

use crate::support::{Desk, main_key};

/// All but the menu bar, which macOS draws itself.
fn content(desk: &mut Desk) -> String {
    let tree = desk.tree_of("Main");
    let mut in_menu_bar = false;
    let kept = tree.lines().filter(|line| {
        if !line.starts_with("    ") {
            in_menu_bar = line.starts_with("  MenuBar");
        }
        !in_menu_bar
    });
    kept.collect::<Vec<_>>().join("\n")
}

#[gpui_kit::test]
async fn with_no_file_open(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    insta::assert_snapshot!(content(&mut desk));
}

#[gpui_kit::test]
async fn with_two_files_open(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&["graphs/cafe/order/flow.yaml", "graphs/cafe/pay/flow.yaml"], cx).await;
    insta::assert_snapshot!(content(&mut desk));
}

#[gpui_kit::test]
async fn with_every_panel_hidden(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx).await;
    desk.press("shift-escape shift-escape shift-escape shift-escape");
    insta::assert_snapshot!(content(&mut desk));
}

#[gpui_kit::test]
async fn with_a_folder_open(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("a folder");
    let shop = dir.path().join("shop");
    std::fs::create_dir(&shop).expect("a folder in it");
    cx.update(delurio_desktop::init);
    let mut desk = Desk::open_folder(Some(&shop), cx).await;
    insta::assert_snapshot!(content(&mut desk));
}

#[gpui_kit::test]
async fn with_a_file_edited(cx: &mut TestAppContext) {
    let mut desk = Desk::with_files(&["graphs/cafe/order/flow.yaml", "graphs/cafe/pay/flow.yaml"], cx).await;
    desk.press("x");
    insta::assert_snapshot!(content(&mut desk));
}

#[gpui_kit::test]
async fn with_a_file_that_was_not_saved(cx: &mut TestAppContext) {
    // in a window with no folder there is nowhere to write it
    let mut desk = Desk::with_files(&["flow.yaml"], cx).await;
    desk.press("x");
    desk.press(&main_key("w"));
    desk.press("tab tab enter");
    insta::assert_snapshot!(content(&mut desk));
}
