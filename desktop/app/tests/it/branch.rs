//! The window's name says the folder and its branch, and follows a change of branch.

use std::{
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use delurio_desktop::folders;
use gpui_kit::TestAppContext;

use crate::support::Desk;

/// Git as a person runs it, with none of their settings.
#[track_caller]
fn git(folder: &Path, arguments: &[&str]) {
    let no_file = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let ran = Command::new("git")
        .args(["-c", "user.name=a", "-c", "user.email=a@example.com"])
        .args(arguments)
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", no_file)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status();
    assert!(ran.expect("git is installed").success(), "git {arguments:?}");
}

#[gpui_kit::test]
async fn the_window_is_named_after_the_folder_and_its_branch(cx: &mut TestAppContext) {
    cx.update(delurio_desktop::init);
    let dir = tempfile::tempdir().expect("a folder");
    let shop = dir.path().join("shop");
    std::fs::create_dir(&shop).expect("a folder in it");
    let mut desk = Desk::open_folder(Some(&shop), cx).await;
    assert!(desk.tree_of("Main").starts_with("Main \"shop\""));

    git(&shop, &["init", "--quiet", "--initial-branch=main"]);
    desk.come_back();
    assert!(desk.tree_of("Main").starts_with("Main \"shop, main\""));
    assert_eq!(desk.cx.window_title().as_deref(), Some("shop, main"));

    git(&shop, &["commit", "--quiet", "--allow-empty", "--message=a"]);
    git(&shop, &["switch", "--quiet", "--create", "ödeme"]);
    desk.come_back();
    assert_eq!(desk.cx.window_title().as_deref(), Some("shop, ödeme"));

    git(&shop, &["switch", "--quiet", "--detach"]);
    desk.come_back();
    let title = desk.cx.window_title().expect("the window has a name");
    assert_eq!(title.len(), "shop, ".len() + 7, "a commit's first characters: {title}");

    std::fs::remove_dir_all(shop.join(".git")).expect("it is there");
    desk.come_back();
    assert_eq!(desk.cx.window_title().as_deref(), Some("shop"));
}

/// The real watch, with the window in front all the while.
#[gpui_kit::test]
async fn a_change_of_branch_is_seen_while_the_window_is_in_front(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(delurio_desktop::init);
    cx.update(folders::watch);
    let dir = tempfile::tempdir().expect("a folder");
    git(dir.path(), &["init", "--quiet", "--initial-branch=main"]);
    let mut desk = Desk::open_folder(Some(dir.path()), cx).await;
    let title = |desk: &mut Desk| desk.cx.window_title().unwrap_or_default();

    let until = Instant::now() + Duration::from_secs(60);
    for branch in ["main", "pay"] {
        if branch != "main" {
            git(dir.path(), &["switch", "--quiet", "--create", branch]);
        }
        while !title(&mut desk).ends_with(&format!(", {branch}")) {
            assert!(Instant::now() < until, "the branch was not seen: {}", title(&mut desk));
            thread::sleep(Duration::from_millis(5));
            desk.draw();
        }
    }
}
