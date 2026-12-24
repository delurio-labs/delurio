//! Edits not saved outlive the app: they come back unsaved, and the window says so.

use std::path::{Path, PathBuf};

use delurio_desktop::{folders, journal};
use gpui_kit::TestAppContext;

use crate::support::{Desk, main_key};

const FLOW: &str = "pay/flow.yaml";

/// A folder with two files, and beside it the journal of a person who comes back to it.
struct Shop {
    dir: tempfile::TempDir,
}

impl Shop {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        std::fs::create_dir_all(dir.path().join("shop/pay")).expect("a folder in it");
        std::fs::write(dir.path().join("shop").join(FLOW), "id: a\r\n").expect("a file in it");
        std::fs::write(dir.path().join("shop/nav.yaml"), "id: nav\n").expect("another");
        Self { dir }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join("shop").join(file)
    }

    fn journal(&self) -> PathBuf {
        self.dir.path().join("journal")
    }

    /// Starts the app, and opens the folder in it.
    async fn start(&self, cx: &mut TestAppContext) -> Desk {
        cx.update(delurio_desktop::init);
        cx.update(|cx| journal::keep_in(self.journal(), cx)).expect("the journal can be made");
        self.open(cx).await
    }

    async fn open(&self, cx: &mut TestAppContext) -> Desk {
        Desk::open_folder(Some(&self.path("")), cx).await
    }

    /// Waits until this many files have an entry, as they do moments after an edit.
    fn wait_for_entries(&self, count: usize) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let is_entry = |path: &Path| path.extension().is_some_and(|extension| extension == "edits");
        loop {
            let entries = std::fs::read_dir(self.journal()).expect("the journal is there").flatten();
            let now = entries.filter(|entry| is_entry(&entry.path())).count();
            if now == count {
                return;
            }
            assert!(std::time::Instant::now() < until, "{now} entries, not {count}");
            std::thread::yield_now();
        }
    }
}

fn has_quit(cx: &mut TestAppContext) -> bool {
    cx.run_until_parked();
    cx.update(|cx| folders::is_ending(cx))
}

/// The first app is never told to end: to the second it is one that was killed.
#[gpui_kit::test]
async fn edits_come_back_unsaved_and_the_window_says_so(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let shop = Shop::new();
    let mut desk = shop.start(cx).await;
    desk.open_path(FLOW).await;
    desk.press("x");
    shop.wait_for_entries(1);

    let mut desk = shop.start(later).await;
    assert_eq!(desk.text(), "xid: a\n");
    assert_eq!(desk.tabs(), [(format!("{FLOW}, changed, not saved"), true)]);
    let tree = desk.tree();
    assert!(tree.contains("Your edits that weren't saved on ") && tree.contains(" are back. They aren't"), "{tree}");
    assert!(desk.keyboard().starts_with("Tree \"Files\""), "it takes no focus: {}", desk.keyboard());
    assert_eq!(std::fs::read(shop.path(FLOW)).expect("the file is there"), b"id: a\r\n");

    // saved, they are the file's, and the journal has none
    desk.press(&main_key("s"));
    assert_eq!(std::fs::read(shop.path(FLOW)).expect("the file is there"), b"xid: a\r\n");
    assert!(!desk.tree().contains("are back"));
    shop.wait_for_entries(0);
}

#[gpui_kit::test]
async fn quitting_asks_nothing_and_every_file_comes_back(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let shop = Shop::new();
    let mut desk = shop.start(cx).await;
    for file in [FLOW, "nav.yaml"] {
        desk.open_path(file).await;
        desk.press("x");
    }
    desk.cx.simulate_keystrokes(&main_key("q"));
    assert!(has_quit(cx));

    let mut desk = shop.start(later).await;
    let tabs = [FLOW, "nav.yaml"].map(|file| format!("{file}, changed, not saved"));
    let [first, last] = tabs;
    assert_eq!(desk.tabs(), [(first, false), (last, true)]);
}

#[gpui_kit::test]
async fn edits_come_back_to_a_file_that_changed_and_are_asked_about(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let shop = Shop::new();
    let mut desk = shop.start(cx).await;
    desk.open_path(FLOW).await;
    desk.press("x");
    shop.wait_for_entries(1);
    std::fs::write(shop.path(FLOW), "id: theirs\n").expect("the file can be written");

    let mut desk = shop.start(later).await;
    assert_eq!(desk.text(), "xid: a\n");
    assert!(desk.tree().contains("changed on disk while you had edits"));
}

#[gpui_kit::test]
async fn edits_undone_or_dropped_do_not_come_back(cx: &mut TestAppContext) {
    let shop = Shop::new();
    let mut desk = shop.start(cx).await;
    desk.open_path(FLOW).await;
    desk.press("x");
    shop.wait_for_entries(1);
    desk.press(&main_key("z"));
    shop.wait_for_entries(0);

    desk.press("x");
    desk.press(&main_key("shift-w"));
    desk.press("tab");
    assert_eq!(desk.keyboard(), "Button \"Don't save\"");
    desk.cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!desk.is_open());
    let mut desk = shop.open(cx).await;
    assert_eq!(desk.tabs(), []);
    assert!(!desk.tree().contains("are back"));
}

#[gpui_kit::test]
async fn quitting_asks_about_edits_the_journal_could_not_keep(cx: &mut TestAppContext) {
    let shop = Shop::new();
    let mut desk = shop.start(cx).await;
    desk.open_path(FLOW).await;
    // a file in the journal's place
    std::fs::remove_dir(shop.journal()).expect("it is empty");
    std::fs::write(shop.journal(), "").expect("its place is free");
    desk.press("x");
    desk.press(&main_key("q"));
    assert!(!has_quit(cx));
    assert!(desk.tree_of("AlertDialog").contains("1 file has edits"));
}
