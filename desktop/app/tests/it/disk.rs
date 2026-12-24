//! Files on disk: saved as they were but for the edits, read-only where they are, and followed when others change them.

use std::{
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use delurio_desktop::folders;
use gpui_kit::TestAppContext;

use crate::support::{Desk, main_key};

const FLOW: &str = "pay/flow.yaml";

/// A folder with one file, open.
struct Shop {
    dir: tempfile::TempDir,
    desk: Desk,
}

impl Shop {
    async fn with(bytes: impl AsRef<[u8]>, cx: &mut TestAppContext) -> Self {
        cx.update(delurio_desktop::init);
        let dir = tempfile::tempdir().expect("a folder");
        let shop = dir.path().join("shop");
        std::fs::create_dir_all(shop.join("pay")).expect("a folder in it");
        std::fs::write(shop.join(FLOW), bytes).expect("a file in it");
        let mut desk = Desk::open_folder(Some(&shop), cx).await;
        desk.open_path(FLOW).await;
        Self { dir, desk }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join("shop").join(file)
    }

    fn write(&self, text: &str) {
        std::fs::write(self.path(FLOW), text).expect("the file can be written");
    }

    fn on_disk(&self) -> String {
        read(&self.path(FLOW))
    }
}

fn read(path: &Path) -> String {
    let bytes = std::fs::read(path).expect("the file is there");
    bytes.escape_ascii().to_string()
}

fn asks(desk: &mut Desk) -> bool {
    desk.tree().contains("changed on disk while you had edits")
}

/// Presses a button of the question, found as a person with a keyboard finds it.
fn answer(desk: &mut Desk, label: &str) {
    let wanted = format!("Button \"{label}: {FLOW}\"");
    desk.press("shift-f6");
    while desk.keyboard().starts_with("Tree") {
        desk.press("shift-f6");
    }
    if desk.keyboard() != wanted {
        desk.press("tab");
    }
    assert_eq!(desk.keyboard(), wanted);
    desk.press("enter");
}

#[gpui_kit::test]
async fn a_save_keeps_every_byte_outside_the_edit(cx: &mut TestAppContext) {
    let mut shop = Shop::with(b"\xef\xbb\xbfid: a\r\n# \xe9\nend: 1\r\n", cx).await;
    assert_eq!(shop.desk.text(), "id: a\n# \u{fffd}\nend: 1\n");
    shop.desk.press("x enter");
    shop.desk.press(&main_key("s"));
    assert_eq!(shop.on_disk(), r"\xef\xbb\xbfx\r\nid: a\r\n# \xe9\nend: 1\r\n");
    assert_eq!(shop.desk.tabs(), [(FLOW.to_owned(), true)]);

    // and once more, over what the first save wrote
    shop.desk.press("y");
    shop.desk.press(&main_key("s"));
    assert_eq!(shop.on_disk(), r"\xef\xbb\xbfx\r\nyid: a\r\n# \xe9\nend: 1\r\n");
}

#[gpui_kit::test]
async fn a_file_with_no_edits_is_read_again_when_it_changes(cx: &mut TestAppContext) {
    let mut shop = Shop::with("id: a\nb: 1\n", cx).await;
    shop.desk.press("down right");
    shop.write("id: other\nb: 1\n");
    shop.desk.come_back();
    assert_eq!(shop.desk.text(), "id: other\nb: 1\n");
    let tree = shop.desk.tree();
    assert!(tree.contains("pay/flow.yaml changed on disk and was reloaded."), "{tree}");
    assert!(shop.desk.keyboard().contains(FLOW), "{}", shop.desk.keyboard());

    // the caret is where it was, and an edit takes the notice away
    shop.desk.press("x");
    assert_eq!(shop.desk.text(), "id: other\nbx: 1\n");
    assert!(!shop.desk.tree().contains("was reloaded"));
}

#[gpui_kit::test]
async fn a_file_with_edits_is_asked_about_and_nothing_moves(cx: &mut TestAppContext) {
    let mut shop = Shop::with("id: a\n", cx).await;
    shop.desk.press("x");
    shop.write("id: theirs\n");
    shop.desk.come_back();
    insta::assert_snapshot!(shop.desk.tree_of("Alert"));
    assert_eq!(shop.desk.text(), "xid: a\n");
    assert!(shop.desk.keyboard().contains(FLOW), "it takes no focus: {}", shop.desk.keyboard());

    // typing goes on, and the question stays
    shop.desk.press("y");
    shop.desk.come_back();
    assert!(asks(&mut shop.desk));
    assert_eq!(shop.on_disk(), r"id: theirs\n");
}

#[gpui_kit::test]
async fn reload_takes_the_file_on_disk(cx: &mut TestAppContext) {
    let mut shop = Shop::with("id: a\n", cx).await;
    shop.desk.press("x");
    shop.write("id: theirs\n");
    shop.desk.come_back();
    answer(&mut shop.desk, "Reload from disk");
    assert_eq!(shop.desk.text(), "id: theirs\n");
    assert!(!asks(&mut shop.desk));
    assert!(shop.desk.keyboard().contains(FLOW), "{}", shop.desk.keyboard());
    assert_eq!(shop.desk.tabs(), [(FLOW.to_owned(), true)]);
}

#[gpui_kit::test]
async fn edits_undone_leave_nothing_to_ask_about(cx: &mut TestAppContext) {
    let mut shop = Shop::with("id: a\n", cx).await;
    shop.desk.press("x");
    shop.write("id: theirs\n");
    shop.desk.come_back();
    shop.desk.press(&main_key("z"));
    assert_eq!(shop.desk.text(), "id: theirs\n");
    assert!(!asks(&mut shop.desk));
}

#[gpui_kit::test]
async fn keep_mine_writes_over_it_at_the_next_save_alone(cx: &mut TestAppContext) {
    let mut shop = Shop::with("id: a\nb: 1\n", cx).await;
    shop.desk.press("x");
    shop.write("id: theirs\r\nb: 1\r\n");
    shop.desk.come_back();
    answer(&mut shop.desk, "Keep my edits");
    assert!(!asks(&mut shop.desk));
    assert_eq!(shop.on_disk(), r"id: theirs\r\nb: 1\r\n");

    // another change is another question
    shop.write("id: again\r\nb: 1\r\n");
    shop.desk.come_back();
    assert!(asks(&mut shop.desk));
    answer(&mut shop.desk, "Keep my edits");
    shop.desk.press(&main_key("s"));
    assert_eq!(shop.on_disk(), r"xid: a\r\nb: 1\r\n");
    assert_eq!(shop.desk.tabs(), [(FLOW.to_owned(), true)]);
}

#[gpui_kit::test]
async fn a_save_over_a_change_nobody_saw_asks_first(cx: &mut TestAppContext) {
    let mut shop = Shop::with("id: a\n", cx).await;
    shop.desk.press("x");
    shop.write("id: theirs\n");
    shop.desk.press(&main_key("s"));
    assert_eq!(shop.on_disk(), r"id: theirs\n");
    assert!(asks(&mut shop.desk));
    assert!(!shop.desk.tree().contains("couldn't be saved"));

    // so does closing: the window stays
    shop.write("id: again\n");
    shop.desk.press(&main_key("shift-w"));
    shop.desk.press("tab tab enter");
    assert!(shop.desk.is_open() && !shop.desk.tree().contains("AlertDialog"));
    assert_eq!(shop.on_disk(), r"id: again\n");

    // the person sees the question, and saves
    shop.desk.press(&main_key("s"));
    assert_eq!(shop.on_disk(), r"xid: a\n");
    assert!(!asks(&mut shop.desk));
}

#[gpui_kit::test]
async fn a_change_to_the_same_text_asks_nothing(cx: &mut TestAppContext) {
    let mut shop = Shop::with("id: a\n", cx).await;
    shop.desk.press("x");
    shop.write("id: b\n");
    shop.desk.come_back();
    assert!(asks(&mut shop.desk));
    // back as it was
    shop.write("id: a\n");
    shop.desk.come_back();
    assert!(!asks(&mut shop.desk));
    // and then what the person wrote
    shop.write("xid: a\n");
    shop.desk.come_back();
    assert!(!asks(&mut shop.desk));
    assert_eq!(shop.desk.tabs(), [(FLOW.to_owned(), true)]);
}

#[gpui_kit::test]
async fn a_deleted_file_keeps_its_text_unsaved(cx: &mut TestAppContext) {
    let mut shop = Shop::with("id: a\n", cx).await;
    std::fs::remove_file(shop.path(FLOW)).expect("the file is there");
    shop.desk.come_back();
    assert!(shop.desk.tree().contains("pay/flow.yaml was deleted on disk. Its text is kept here, not saved."));
    assert_eq!(shop.desk.tabs(), [(format!("{FLOW}, changed, not saved"), true)]);

    shop.write("id: a\n");
    shop.desk.come_back();
    assert!(!shop.desk.tree().contains("was deleted"));
    assert_eq!(shop.desk.tabs(), [(FLOW.to_owned(), true)]);

    // back with another text, as after a change of branch
    std::fs::remove_file(shop.path(FLOW)).expect("the file is there");
    shop.desk.come_back();
    shop.write("id: b\n");
    shop.desk.come_back();
    assert_eq!(shop.desk.text(), "id: b\n");
    assert_eq!(shop.desk.tabs(), [(FLOW.to_owned(), true)]);

    std::fs::remove_file(shop.path(FLOW)).expect("the file is there");
    shop.desk.come_back();
    shop.desk.press(&main_key("s"));
    assert_eq!(shop.on_disk(), r"id: b\n");
}

#[gpui_kit::test]
async fn a_file_deleted_while_it_had_edits_is_asked_about(cx: &mut TestAppContext) {
    let mut shop = Shop::with("id: a\n", cx).await;
    shop.desk.press("x");
    std::fs::remove_file(shop.path(FLOW)).expect("the file is there");
    shop.desk.come_back();
    answer(&mut shop.desk, "Keep my edits");
    shop.desk.press(&main_key("s"));
    assert_eq!(shop.on_disk(), r"xid: a\n");

    shop.desk.press("y");
    std::fs::remove_file(shop.path(FLOW)).expect("the file is there");
    shop.desk.come_back();
    answer(&mut shop.desk, "Reload from disk");
    assert_eq!(shop.desk.tabs(), [], "there is none to show");
}

#[gpui_kit::test]
#[cfg(unix)]
async fn a_file_a_link_leads_to_from_outside_takes_no_edit(cx: &mut TestAppContext) {
    let mut shop = Shop::with("id: a\n", cx).await;
    let beside = shop.dir.path().join("beside.yaml");
    std::fs::write(&beside, "id: beside\n").expect("a file beside the folder");
    std::os::unix::fs::symlink(&beside, shop.path("link.yaml")).expect("a link to it");
    shop.desk.open_path("link.yaml").await;
    let panel = shop.desk.tree_of("TabPanel");
    insta::assert_snapshot!(panel);

    for keys in ["x", "enter", "backspace", "delete", &main_key("v"), &main_key("x")] {
        shop.desk.press(&main_key("a"));
        shop.desk.press(keys);
        assert_eq!(shop.desk.text(), "id: beside\n", "{keys}");
        assert!(shop.desk.tree().contains("This file is read-only. Nothing was changed."), "{keys}");
        // the notice goes with the next edit, of any file
        shop.desk.press("ctrl-tab right x");
        assert!(!shop.desk.tree().contains("Nothing was changed"), "{keys}");
        shop.desk.press("ctrl-tab");
    }
    shop.desk.press(&main_key("s"));
    assert_eq!(read(&beside), r"id: beside\n");
}

#[gpui_kit::test]
async fn a_generated_file_says_so(cx: &mut TestAppContext) {
    let mut shop = Shop::with("id: a\n", cx).await;
    std::fs::create_dir(shop.path("pay/viz")).expect("a new folder");
    std::fs::write(shop.path("pay/viz/flow.mmd"), "flowchart\n").expect("a file in it");
    shop.desk.open_path("pay/viz/flow.mmd").await;
    assert!(shop.desk.tree_of("TabPanel").contains("pay/viz/flow.mmd is read-only: it is generated."));
}

/// The real watch, with the window in front all the while.
#[gpui_kit::test]
async fn a_change_is_seen_while_the_window_is_in_front(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(delurio_desktop::init);
    cx.update(folders::watch);
    let dir = tempfile::tempdir().expect("a folder");
    let file = dir.path().join("flow.yaml");
    std::fs::write(&file, "id: a\n").expect("a file in it");
    let mut desk = Desk::open_folder(Some(dir.path()), cx).await;
    desk.open_path("flow.yaml").await;

    let until = Instant::now() + Duration::from_secs(30);
    std::fs::write(&file, "id: b\n").expect("the file can be written");
    while desk.text() != "id: b\n" {
        assert!(Instant::now() < until, "the change was not seen");
        thread::sleep(Duration::from_millis(5));
        desk.draw();
    }
}
