use delurio_desktop::{folders, window::NAME};
// never `gpui_kit::*` here: it brings gpui-kit's `test` attribute in under the name of Rust's own
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::{AppContext as _, Role, TestAppContext};

use crate::support::Desk;

#[gpui_kit::test]
async fn opens_with_its_content_found_by_role_and_name(cx: &mut TestAppContext) {
    cx.update(delurio_desktop::init);
    let (window, _) = cx.update(|cx| folders::start(None, cx)).await.expect("a test window opens with no display");

    cx.update_window(window, |_, window, cx| {
        use gpui_kit::test::TestWindowExt as _;
        window.render_frame(cx);

        let mains = window.find_all_by_role(Role::Main);
        let names: Vec<_> = mains.iter().map(|main| main.label()).collect();
        assert_eq!(names, [Some(NAME)], "one main region, named");
        assert!(mains[0].visible(), "it is on screen: {:?}", mains[0]);
        assert_eq!(mains[0].bounds().size, window.viewport_size(), "it fills the window");
    })
    .expect("the window is still open");
}

#[gpui_kit::test]
async fn a_file_of_two_megabytes_is_in_the_tree_whole(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(delurio_desktop::init);
    let dir = tempfile::tempdir().expect("a folder");
    let text = (0..60_000).fold(String::new(), |text, n| text + &format!("line {n}: ğşıİ 日本語 😀\n"));
    assert!(text.len() > 2 * 1024 * 1024);
    std::fs::write(dir.path().join("notes.txt"), &text).expect("a file in it");
    let mut desk = Desk::open_folder(dir.path(), cx).await;
    desk.open_path("notes.txt").await;
    desk.press("x");
    assert!(desk.said("MultilineTextInput") == format!("x{text}"), "the tree has another text");
}

#[gpui_kit::test]
async fn a_key_sends_what_it_changed_and_not_the_file(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(delurio_desktop::init);
    let dir = tempfile::tempdir().expect("a folder");
    let text = (0..3000).fold(String::new(), |text, n| text + &format!("line {n}\n"));
    std::fs::write(dir.path().join("notes.txt"), &text).expect("a file in it");
    let mut desk = Desk::open_folder(dir.path(), cx).await;
    desk.open_path("notes.txt").await;
    desk.press("x");
    for key in ["y", "enter", "right"] {
        let before = desk.sent();
        desk.press(key);
        let sent = desk.sent() - before;
        assert!((1..=3).contains(&sent), "{key}: {sent} nodes of over 3000");
    }
    assert!(desk.said("MultilineTextInput") == format!("xy\n{text}"), "the tree has another text");
}
