//! The start window, F(desktop.folder.open). A test named after a need of its needs.yaml shows that need.

use std::path::{Path, PathBuf};

use delurio_desktop::{
    folders, recents,
    start::{Notice, StartView},
    window::NAME,
};
use gpui_kit::{
    AppContext as _, Role, SharedString, TestAppContext,
    accesskit::{Action, NodeId},
    point, px,
    test::{TestQueryExt as _, TestWindowExt as _},
};

use crate::support::{Desk, git, main_key};

/// A person's folders: the repository `shop` with its worktree `pay`, and `notes`, in no repository.
struct Folders {
    dir: tempfile::TempDir,
}

impl Folders {
    fn new() -> Self {
        let folders = Self { dir: tempfile::tempdir().expect("a folder") };
        for name in ["shop", "notes"] {
            std::fs::create_dir(folders.path(name)).expect("a folder in it");
        }
        git(&folders.path("shop"), &["init", "--quiet", "--initial-branch=main"]);
        git(&folders.path("shop"), &["commit", "--quiet", "--allow-empty", "--message=a"]);
        git(&folders.path("shop"), &["worktree", "add", "--quiet", "../pay", "-b", "feat/pay"]);
        folders
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The id of a folder's row.
    fn id(&self, name: &str) -> SharedString {
        self.path(name).to_string_lossy().into_owned().into()
    }

    /// A row as the tree and the keyboard name it.
    fn item(&self, said: &str, name: &str) -> String {
        format!("TreeItem {:?}", format!("{said}, {}", self.path(name).display()))
    }

    /// Starts the app for a person who opened these before, the last one last, and closed them all.
    async fn start(&self, opened: &[&str], cx: &mut TestAppContext) -> Desk<StartView> {
        cx.update(delurio_desktop::init);
        for name in opened {
            let mut desk = Desk::open_folder(&self.path(name), cx).await;
            desk.cx.simulate_keystrokes(&main_key("shift-w"));
            assert!(!desk.is_open());
        }
        Desk::start(None, cx).await
    }

    /// The tree with what changes from run to run left out.
    fn tree(&self, desk: &mut Desk<StartView>) -> String {
        let written = |path: &Path| format!("{:?}", path.display().to_string()).trim_matches('"').to_owned();
        let separator = written(Path::new(std::path::MAIN_SEPARATOR_STR));
        let tree = desk.tree_of("Main").replace(&format!("{}{separator}", written(self.dir.path())), "/");
        // a Mac has the menus in its own bar
        let is_bar = |line: &&str| line.starts_with("  MenuBar") || line.starts_with("    MenuItem");
        tree.lines().filter(|line| !is_bar(line)).collect::<Vec<_>>().join("\n")
    }
}

/// The name of the app's one window, when that is a folder's.
fn opened(cx: &mut TestAppContext) -> Option<String> {
    cx.run_until_parked();
    let windows = cx.windows();
    let [window] = windows[..] else { panic!("{} windows", windows.len()) };
    let name = cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find_all_by_role(Role::Main)[0].label().map(ToString::to_string)
    });
    name.expect("it is open").filter(|name| name != NAME)
}

fn choose(folder: &Path, cx: &mut TestAppContext) {
    assert!(cx.did_prompt_for_paths(), "the system's chooser is on screen");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        Some(vec![folder.to_owned()])
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn opening_runs_nothing_of_the_folder(cx: &mut TestAppContext) {
    let folders = Folders::new();
    let (shop, marks) = (folders.path("shop"), folders.path("marks"));
    let mark = format!("echo ran >>'{}'", marks.display().to_string().replace('\\', "/"));
    std::fs::write(shop.join(".gitattributes"), "*.yaml filter=own diff=own\n").expect("a file in it");
    std::fs::write(shop.join("flow.yaml"), "id: a\n").expect("another");
    git(&shop, &["add", "."]);
    git(&shop, &["config", "core.fsmonitor", &format!("{mark}; false")]);
    git(&shop, &["config", "filter.own.clean", &format!("{mark}; cat")]);
    std::fs::write(shop.join("flow.yaml"), "id: b\n").expect("a change");

    let mut desk = folders.start(&["pay", "shop"], cx).await;
    desk.click(folders.id("shop"));
    assert_eq!(opened(cx).as_deref(), Some("shop, main"));
    assert!(!marks.exists(), "a program of the folder ran");

    // were they never to run, that would show nothing
    git(&shop, &["status", "--short"]);
    assert!(marks.exists(), "git asked the usual way runs them");
}

#[gpui_kit::test]
async fn a_folder_used_before_in_one_click(cx: &mut TestAppContext) {
    let folders = Folders::new();
    let mut desk = folders.start(&["shop", "notes", "pay"], cx).await;
    insta::assert_snapshot!(folders.tree(&mut desk));

    desk.click(folders.id("pay"));
    assert_eq!(opened(cx).as_deref(), Some("pay, feat/pay"));
}

#[gpui_kit::test]
async fn a_new_folder_in_two_clicks(cx: &mut TestAppContext) {
    let folders = Folders::new();
    let mut desk = folders.start(&[], cx).await;
    insta::assert_snapshot!(folders.tree(&mut desk));

    desk.click("open-folder");
    choose(&folders.path("notes"), cx);
    assert_eq!(opened(cx).as_deref(), Some("notes"));
}

#[gpui_kit::test]
async fn a_folder_named_when_the_app_starts(cx: &mut TestAppContext) {
    let folders = Folders::new();
    cx.update(delurio_desktop::init);
    let shown = cx.update(|cx| folders::open_path(folders.path("notes"), cx)).await.expect("a window opens");
    assert!(shown.is_ok());
    // the one window there is, and there was no other: a start window would have closed only after it
    assert_eq!(opened(cx).as_deref(), Some("notes"));
}

#[gpui_kit::test]
async fn one_window_a_folder(cx: &mut TestAppContext) {
    let folders = Folders::new();
    cx.update(delurio_desktop::init);
    let shop = Desk::open_folder(&folders.path("shop"), cx).await;
    Desk::open_folder(&folders.path("notes"), cx).await;

    // a second start of the app has the start window beside them
    let mut desk = Desk::start(None, cx).await;
    desk.click(folders.id("shop"));
    assert!(!desk.is_open());
    assert_eq!(cx.windows().len(), 2);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(shop.window), "its window comes to the front");
}

#[gpui_kit::test]
async fn a_folder_gone_is_said(cx: &mut TestAppContext) {
    let folders = Folders::new();
    let mut desk = folders.start(&["shop", "pay", "notes"], cx).await;
    std::fs::remove_dir(folders.path("notes")).expect("it is empty");
    desk.click(folders.id("notes"));
    desk.draw();
    insta::assert_snapshot!(folders.tree(&mut desk));

    desk.click("remove");
    desk.draw();
    let tree = desk.tree();
    assert!(!tree.contains("Alert") && !tree.contains(&folders.item("notes", "notes")), "{tree}");
    assert_eq!(desk.keyboard(), folders.item("shop", "shop"));
}

#[gpui_kit::test]
async fn a_folder_that_cannot_be_opened_is_said(cx: &mut TestAppContext) {
    let folders = Folders::new();
    let said = |name: &str| {
        let path = folders.path(name);
        format!(
            "Alert {:?}",
            format!("{} can't be opened: it isn't there, it isn't a folder, or you can't read it.", path.display())
        )
    };
    std::fs::write(folders.path("flow.yaml"), "").expect("a file");

    // chosen on the start window
    let mut desk = folders.start(&["notes"], cx).await;
    desk.click("open-folder");
    choose(&folders.path("flow.yaml"), cx);
    desk.draw();
    let tree = desk.tree();
    assert!(tree.contains(&said("flow.yaml")) && !tree.contains("Remove from the list"), "{tree}");

    // opened before, and a file by now
    std::fs::remove_dir(folders.path("notes")).expect("it is empty");
    std::fs::write(folders.path("notes"), "").expect("its place is free");
    desk.click(folders.id("notes"));
    desk.draw();
    let tree = desk.tree();
    assert!(tree.contains(&said("notes")) && !tree.contains("Remove from the list"), "{tree}");

    // named on the command line of a second start
    let shown = cx.update(|cx| folders::open_path(folders.path("gone"), cx)).await.expect("a window is open");
    assert!(shown.is_err_and(|error| error.is_gone()));
    desk.draw();
    assert!(desk.tree().contains(&said("gone")));
    assert_eq!(cx.windows().len(), 1);
}

#[gpui_kit::test]
async fn start_window_by_keyboard_and_screen_reader(cx: &mut TestAppContext) {
    let folders = Folders::new();
    let mut desk = folders.start(&["shop", "notes", "pay"], cx).await;
    let [shop, pay, notes] =
        [("shop", "shop"), ("feat/pay", "pay"), ("notes", "notes")].map(|(said, name)| folders.item(said, name));
    assert_eq!(desk.keyboard(), "Heading \"Open a folder\"", "Enter opens nothing yet");
    for (key, there) in [
        ("tab", "Button \"Open folder…\""),
        ("tab", &shop),
        ("up", &shop),
        ("down", &pay),
        ("down", &notes),
        ("down", &notes),
        ("home", &shop),
        ("end", &notes),
        ("left", &notes),
        ("right", &notes),
        ("up", &pay),
        ("right", &pay),
        // to its repository, and then that one folds
        ("left", &shop),
        ("left", &shop),
        ("down", &notes),
        ("up", &shop),
        ("right", &shop),
        ("right", &pay),
        ("shift-tab", "Button \"Open folder…\""),
        // Tab comes back to the row it left
        ("tab", &pay),
    ] {
        desk.press(key);
        assert_eq!(desk.keyboard(), there, "{key}");
    }
    desk.press_unseen("enter");
    assert_eq!(opened(cx).as_deref(), Some("pay, feat/pay"));
}

/// Enough folders to run off the window's end, the list's last at the bottom.
async fn many(cx: &mut TestAppContext) -> (tempfile::TempDir, Vec<PathBuf>, Desk<StartView>) {
    cx.update(delurio_desktop::init);
    let dir = tempfile::tempdir().expect("a folder");
    let paths: Vec<_> = (0..60).map(|at| dir.path().join(format!("folder {at}"))).collect();
    let list = serde_json::json!({
        "version": 1,
        "folders": paths.iter().map(|path| {
            std::fs::create_dir(path).expect("a folder in it");
            serde_json::json!({ "path": path, "real": std::fs::canonicalize(path).expect("it is there"), "within": null })
        }).collect::<Vec<_>>(),
    });
    let file = dir.path().join("recent.json");
    std::fs::write(&file, list.to_string()).expect("the list can be written");
    cx.update(|cx| recents::keep_in(file, cx)).expect("the list can be read");
    let desk = Desk::start(None, cx).await;
    (dir, paths, desk)
}

#[gpui_kit::test]
async fn whole_content_in_the_tree(cx: &mut TestAppContext) {
    let (_dir, paths, mut desk) = many(cx).await;
    let tree = desk.tree();
    for path in &paths {
        let name = path.file_name().expect("it has a name").display();
        let item = format!("TreeItem {:?}", format!("{name}, {}", path.display()));
        assert_eq!(tree.matches(&item).count(), 1, "{item}");
    }
    assert!(!is_on_screen(&mut desk, &paths[59]), "the last one is scrolled out of sight");
}

fn row_of(desk: &mut Desk<StartView>, path: &Path) -> NodeId {
    let name = path.file_name().expect("it has a name").display();
    desk.node("TreeItem", &format!("{name}, {}", path.display()))
}

fn is_on_screen(desk: &mut Desk<StartView>, path: &Path) -> bool {
    let id = SharedString::from(path.to_string_lossy().into_owned());
    desk.cx.update(|window, _| {
        let (list, row) = (window.find("recent").bounds(), window.find(id).bounds());
        row.top() >= list.top() && row.bottom() <= list.bottom()
    })
}

#[gpui_kit::test]
async fn a_place_is_brought_into_view(cx: &mut TestAppContext) {
    let (_dir, paths, mut desk) = many(cx).await;
    let tree = desk.tree();
    let rows = tree.lines().filter(|line| line.trim_start().starts_with("TreeItem"));
    assert_eq!(rows.filter(|row| row.contains("ScrollIntoView")).count(), paths.len());

    let keyboard = desk.keyboard();
    for at in [59, 0, 30] {
        assert!(!is_on_screen(&mut desk, &paths[at]), "{at}");
        let row = row_of(&mut desk, &paths[at]);
        desk.ask(Action::ScrollIntoView, row);
        assert!(is_on_screen(&mut desk, &paths[at]), "{at}");
    }
    assert_eq!(desk.keyboard(), keyboard, "the keyboard stays where it is");
    desk.press("tab tab end");
    assert!(is_on_screen(&mut desk, &paths[59]), "and the keyboard brings its row along");
}

#[gpui_kit::test]
async fn a_folder_out_of_sight_is_pressed_where_it_is(cx: &mut TestAppContext) {
    let (_dir, paths, mut desk) = many(cx).await;
    assert!(!is_on_screen(&mut desk, &paths[59]));
    let row = row_of(&mut desk, &paths[59]);
    desk.ask_unseen(Action::Click, row);
    assert_eq!(opened(cx).as_deref(), Some("folder 59"));
}

#[gpui_kit::test]
async fn a_click_on_the_arrow_folds_a_repository_and_opens_nothing(cx: &mut TestAppContext) {
    let folders = Folders::new();
    let mut desk = folders.start(&["shop", "pay"], cx).await;
    let pay = folders.item("feat/pay", "pay");
    for is_shown in [false, true] {
        desk.cx.update(|window, cx| {
            window.click_at(folders.id("shop"), point(px(18.), px(14.)), cx);
        });
        desk.draw();
        assert!(desk.is_open());
        assert_eq!(desk.tree().contains(&pay), is_shown);
    }
}

#[gpui_kit::test]
async fn nothing_else_opens_while_the_person_chooses(cx: &mut TestAppContext) {
    let folders = Folders::new();
    let mut desk = folders.start(&["notes"], cx).await;
    desk.press("tab enter");
    cx.simulate_path_prompt_response(|_| None);
    desk.draw();
    assert_eq!(desk.keyboard(), "Button \"Open folder…\"", "with nothing chosen all is as it was");

    desk.press("enter");
    assert!(cx.did_prompt_for_paths());
    desk.click(folders.id("notes"));
    desk.press(&main_key("o"));
    assert!(desk.is_open());

    cx.simulate_path_prompt_response(|_| None);
    desk.draw();
    assert!(!cx.did_prompt_for_paths(), "it was asked for once");
    desk.click(folders.id("notes"));
    assert_eq!(opened(cx).as_deref(), Some("notes"));
}

#[gpui_kit::test]
async fn a_folders_window_opens_another_beside_it(cx: &mut TestAppContext) {
    let folders = Folders::new();
    cx.update(delurio_desktop::init);
    let mut shop = Desk::open_folder(&folders.path("shop"), cx).await;
    shop.press(&main_key("o"));
    choose(&folders.path("notes"), cx);
    assert!(shop.is_open());
    assert_eq!(cx.windows().len(), 2);

    // what cannot be opened is said on the start window
    shop.press(&main_key("o"));
    choose(&folders.path("gone"), cx);
    assert_eq!(cx.windows().len(), 3);
    let mut start = Desk::start(None, cx).await;
    assert_eq!(cx.windows().len(), 3, "it is the same one");
    assert!(start.tree().contains("Alert"));
}

#[gpui_kit::test]
async fn the_start_window_follows_the_last_folder_and_closing_it_quits(cx: &mut TestAppContext) {
    let folders = Folders::new();
    cx.update(delurio_desktop::init);
    let mut shop = Desk::open_folder(&folders.path("shop"), cx).await;
    let mut notes = Desk::open_folder(&folders.path("notes"), cx).await;
    shop.cx.simulate_keystrokes(&main_key("shift-w"));
    assert_eq!(opened(cx).as_deref(), Some("notes"));
    notes.cx.simulate_keystrokes(&main_key("shift-w"));
    assert_eq!(opened(cx), None, "the start window");

    let mut desk = Desk::start(None, cx).await;
    desk.cx.simulate_keystrokes(&main_key("shift-w"));
    cx.run_until_parked();
    assert!(cx.update(|cx| folders::is_ending(cx)));
    assert_eq!(cx.windows().len(), 0);
}

#[gpui_kit::test]
async fn the_folders_are_there_the_next_time(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let folders = Folders::new();
    let file = folders.path("state/recent.json");
    cx.update(delurio_desktop::init);
    cx.update(|cx| recents::keep_in(file.clone(), cx)).expect("it can be made");
    for name in ["shop", "pay"] {
        Desk::open_folder(&folders.path(name), cx).await;
    }
    cx.run_until_parked();

    // gone by then, the worktree still stands in its repository's group
    std::fs::remove_dir_all(folders.path("pay")).expect("it is there");
    later.update(delurio_desktop::init);
    later.update(|cx| recents::keep_in(file, cx)).expect("it is there");
    let mut desk = Desk::start(Some(Notice::Gone(folders.path("pay"))), later).await;
    let tree = desk.tree_of("Tree");
    let rows: Vec<_> = tree.lines().skip(1).map(str::trim_start).collect();
    assert!(rows[0].starts_with(&folders.item("shop", "shop")) && rows[0].contains("level=1"), "{tree}");
    assert!(rows[1].starts_with(&folders.item("feat/pay", "pay")) && rows[1].contains("level=2"), "{tree}");
    assert_eq!(rows.len(), 2);
}
