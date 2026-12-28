//! The folder's files in their panel, F(desktop.local.edit) `OPEN_FILE`: reached with keys alone, marked, and followed
//! as the disk changes.

use std::path::{Path, PathBuf};

use delurio_desktop::folders;
use gpui_kit::{TestAppContext, accesskit::Action, test::TestWindowExt as _};

use crate::support::{Desk, git, main_key};

/// A folder with these files, each with its path for its text, open in a window.
struct Shop {
    dir: tempfile::TempDir,
    desk: Desk,
}

impl Shop {
    async fn with(files: &[&str], cx: &mut TestAppContext) -> Self {
        cx.update(delurio_desktop::init);
        Self::after(files, |_| {}, cx).await
    }

    /// The same, in an app that is ready, once `then` did its part.
    async fn after(files: &[&str], then: impl FnOnce(&Path), cx: &mut TestAppContext) -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        let shop = dir.path().join("shop");
        std::fs::create_dir(&shop).expect("a folder in it");
        for file in files {
            write(&shop.join(file), file);
        }
        then(&shop);
        let desk = Desk::open_folder(&shop, cx).await;
        Self { dir, desk }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join("shop").join(file)
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("it is in a folder")).expect("its folder");
    std::fs::write(path, format!("id: {text}\n")).expect("a file in it");
}

/// The rows of the tree, as a screen reader has them.
fn rows(desk: &mut Desk) -> Vec<String> {
    let tree = desk.tree_of("Tree \"Files\"");
    let rows = tree.lines().filter_map(|line| line.strip_prefix("  TreeItem \""));
    rows.map(|row| row.split('"').next().unwrap_or_default().to_owned()).collect()
}

const FILES: [&str; 4] = ["delurio.yaml", "pay/flow.yaml", "pay/ui.yaml", "pay/viz/index.html"];
const ALL: [&str; 6] =
    ["pay", "pay/viz", "pay/viz/index.html, read-only, generated", "pay/flow.yaml", "pay/ui.yaml", "delurio.yaml"];

#[gpui_kit::test]
async fn a_folder_opens_on_its_files_and_keys_alone_open_one(cx: &mut TestAppContext) {
    let mut shop = Shop::with(&FILES, cx).await;
    let desk = &mut shop.desk;
    assert_eq!(rows(desk), ALL);
    assert_eq!(desk.keyboard(), "TreeItem \"pay\"");

    desk.press("down down down");
    assert_eq!(desk.keyboard(), "TreeItem \"pay/flow.yaml\"");
    desk.press("enter");
    assert_eq!(desk.keyboard(), "MultilineTextInput \"pay/flow.yaml\"");
    assert_eq!(desk.text(), "id: pay/flow.yaml\n");

    // back to the files with their key, and on from where one was
    desk.press("down");
    desk.press(&main_key("shift-e"));
    assert_eq!(desk.keyboard(), "TreeItem \"pay/flow.yaml\"");
    desk.press("end enter");
    assert_eq!(desk.text(), "id: delurio.yaml\n");
    // one that is open is shown, its caret where it was
    desk.press(&main_key("shift-e"));
    desk.press("up up enter");
    assert_eq!((desk.keyboard().as_str(), desk.caret()), ("MultilineTextInput \"pay/flow.yaml\"", (1, 0)));
    assert_eq!(desk.tabs().len(), 2);
}

#[gpui_kit::test]
async fn folders_close_and_open_with_the_arrows(cx: &mut TestAppContext) {
    let mut shop = Shop::with(&FILES, cx).await;
    let desk = &mut shop.desk;
    desk.press("down down");
    // to the folder it is in, which then closes, and so on up
    for (key, keyboard, count) in [
        ("left", "pay/viz", 6),
        ("left", "pay/viz", 5),
        ("left", "pay", 5),
        ("left", "pay", 2),
        ("left", "pay", 2),
        ("right", "pay", 5),
        ("right", "pay/viz", 5),
        ("enter", "pay/viz", 6),
        ("space", "pay/viz", 5),
    ] {
        desk.press(key);
        assert_eq!((desk.keyboard(), rows(desk).len()), (format!("TreeItem {keyboard:?}"), count), "{key}");
    }
    desk.press("end right left");
    assert_eq!(desk.keyboard(), "TreeItem \"delurio.yaml\"");
}

#[gpui_kit::test]
async fn the_tree_says_where_each_row_is(cx: &mut TestAppContext) {
    let mut shop = Shop::with(&FILES, cx).await;
    let desk = &mut shop.desk;
    desk.press("down left");
    insta::assert_snapshot!(desk.tree_of("Region \"Files\""));
}

#[gpui_kit::test]
async fn an_agent_folds_and_opens_what_the_tree_names(cx: &mut TestAppContext) {
    let mut shop = Shop::with(&FILES, cx).await;
    let desk = &mut shop.desk;
    desk.press("down down");
    let folder = desk.node("TreeItem", "pay");
    desk.ask(Action::Collapse, folder);
    assert_eq!(rows(desk), ["pay", "delurio.yaml"]);
    assert_eq!(desk.keyboard(), "TreeItem \"pay\"", "the row the keyboard was on is gone");
    let folder = desk.node("TreeItem", "pay");
    desk.ask(Action::Expand, folder);
    assert_eq!(rows(desk), ALL);
    let file = desk.node("TreeItem", "pay/ui.yaml");
    desk.ask(Action::Click, file);
    assert_eq!(desk.keyboard(), "MultilineTextInput \"pay/ui.yaml\"");
}

#[gpui_kit::test]
async fn a_click_opens_a_file_and_folds_a_folder(cx: &mut TestAppContext) {
    let mut shop = Shop::with(&FILES, cx).await;
    let desk = &mut shop.desk;
    let click = |desk: &mut Desk, row: usize| {
        desk.cx.update(|window, cx| window.within("Files").click(("row", row), cx));
        desk.draw();
    };
    click(desk, 1);
    assert_eq!(rows(desk).len(), 5);
    click(desk, 2);
    assert_eq!(desk.keyboard(), "MultilineTextInput \"pay/flow.yaml\"");
}

#[gpui_kit::test]
async fn an_edit_not_saved_is_marked_until_it_is_saved_or_undone(cx: &mut TestAppContext) {
    let mut shop = Shop::with(&FILES, cx).await;
    let desk = &mut shop.desk;
    desk.press("end enter x");
    let marked = "delurio.yaml, changed, not saved";
    assert_eq!(rows(desk)[5], marked);
    desk.press(&main_key("z"));
    assert_eq!(rows(desk)[5], "delurio.yaml");
    desk.press("y");
    assert_eq!(rows(desk)[5], marked);
    desk.press(&main_key("s"));
    assert_eq!(rows(desk)[5], "delurio.yaml");
}

#[gpui_kit::test]
async fn what_changed_in_git_is_marked(cx: &mut TestAppContext) {
    cx.update(delurio_desktop::init);
    let commit = |shop: &Path| {
        git(shop, &["init", "--quiet", "--initial-branch=main"]);
        git(shop, &["add", "."]);
        git(shop, &["commit", "--quiet", "--message=a"]);
        write(&shop.join("pay/ui.yaml"), "other");
        write(&shop.join("new.yaml"), "new");
    };
    let mut shop = Shop::after(&FILES, commit, cx).await;
    let changed = ["pay/ui.yaml, changed in git", "delurio.yaml", "new.yaml, changed in git"];
    assert_eq!(rows(&mut shop.desk)[4..], changed);

    // an edit that is not saved is said first
    shop.desk.press("end enter x");
    assert_eq!(rows(&mut shop.desk)[6], "new.yaml, changed, not saved, changed in git");

    git(&shop.path(""), &["add", "."]);
    git(&shop.path(""), &["commit", "--quiet", "--message=b"]);
    shop.desk.come_back();
    assert_eq!(rows(&mut shop.desk)[4..], ["pay/ui.yaml", "delurio.yaml", "new.yaml, changed, not saved"]);
}

#[gpui_kit::test]
#[cfg(unix)]
async fn a_file_that_cannot_be_written_or_is_elsewhere_is_marked(cx: &mut TestAppContext) {
    use std::{fs, os::unix::fs::symlink};

    cx.update(delurio_desktop::init);
    let link = |shop: &Path| {
        let beside = shop.with_file_name("beside.yaml");
        write(&beside, "beside");
        symlink(beside, shop.join("a.yaml")).expect("a link in the folder");
        let mut permissions = fs::metadata(shop.join("b.yaml")).expect("it is there").permissions();
        permissions.set_readonly(true);
        fs::set_permissions(shop.join("b.yaml"), permissions).expect("it is the person's");
    };
    let mut shop = Shop::after(&["b.yaml", "c.yaml"], link, cx).await;
    // nothing is read-only to root
    let is_root = fs::File::options().write(true).open(shop.path("b.yaml")).is_ok();
    let b = if is_root { "b.yaml" } else { "b.yaml, read-only" };
    assert_eq!(rows(&mut shop.desk), ["a.yaml, read-only", b, "c.yaml"]);
}

#[gpui_kit::test]
async fn files_made_and_deleted_are_followed_and_the_keyboard_stays(cx: &mut TestAppContext) {
    // the watch tells when it does
    cx.executor().allow_parking();
    cx.update(delurio_desktop::init);
    cx.update(folders::watch);
    let mut shop = Shop::after(&["b.yaml", "c.yaml"], |_| {}, cx).await;
    shop.desk.press("down");
    assert_eq!(shop.desk.keyboard(), "TreeItem \"c.yaml\"");

    write(&shop.path("a.yaml"), "a");
    shop.desk.when(rows, |rows| rows.len() == 3);
    write(&shop.path("pay/flow.yaml"), "pay");
    shop.desk.when(rows, |rows| rows == &["pay", "pay/flow.yaml", "a.yaml", "b.yaml", "c.yaml"]);
    assert_eq!(shop.desk.keyboard(), "TreeItem \"c.yaml\"");
    std::fs::remove_dir_all(shop.path("pay")).expect("it is there");
    std::fs::remove_file(shop.path("c.yaml")).expect("it is there");
    shop.desk.when(rows, |rows| rows == &["a.yaml", "b.yaml"]);
    assert_eq!(shop.desk.keyboard(), "TreeItem \"b.yaml\"");
}

#[gpui_kit::test]
async fn a_file_gone_since_it_was_listed_is_said(cx: &mut TestAppContext) {
    let mut shop = Shop::with(&["a.yaml"], cx).await;
    std::fs::remove_file(shop.path("a.yaml")).expect("it is there");
    shop.desk.press("enter");
    assert!(shop.desk.tree().contains("a.yaml couldn't be opened: "), "{}", shop.desk.tree());
    assert_eq!(shop.desk.keyboard(), "TreeItem \"a.yaml\"");
}

#[gpui_kit::test]
async fn the_last_of_1000_files_is_in_the_tree_and_brought_into_view(cx: &mut TestAppContext) {
    let names: Vec<_> = (0..1000).map(|nth| format!("pay/{nth:03}.yaml")).collect();
    let mut shop = Shop::with(&names.iter().map(String::as_str).collect::<Vec<_>>(), cx).await;
    let desk = &mut shop.desk;
    assert_eq!(rows(desk).len(), 1001);
    let is_on_screen = |desk: &mut Desk| {
        desk.cx.update(|window, _| {
            let panel = window.within("Files");
            let list = panel.find("list").bounds();
            panel.try_find(("row", 1000_usize)).is_some_and(|row| row.bounds().bottom() <= list.bottom())
        })
    };
    assert!(!is_on_screen(desk));
    let last = desk.node("TreeItem", "pay/999.yaml");
    desk.ask(Action::ScrollIntoView, last);
    assert!(is_on_screen(desk));
    assert_eq!(desk.keyboard(), "TreeItem \"pay\"", "the keyboard stays where it is");
}
