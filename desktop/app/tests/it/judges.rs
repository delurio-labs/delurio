//! Each file is judged by the version its nearest pin names, or not at all: F(desktop.local.edit)
//! `judged-by-the-pin-or-not-at-all` and `pin-changes-are-followed`. A script stands for the releases.

#![cfg(unix)]

use std::{fs, os::unix::fs::PermissionsExt as _, path::Path};

use delurio_core::{check::VERSION, release};
use delurio_desktop::{folders, judges, language};
use gpui_kit::TestAppContext;

use crate::support::{Desk, checker, main_key};

/// A cache that keeps these releases.
struct Cache(tempfile::TempDir);

impl Cache {
    fn of(versions: &[&str], cx: &mut TestAppContext) -> Self {
        let cache = Self(tempfile::tempdir().expect("a folder"));
        for version in versions {
            let folder = cache.folder(version);
            fs::create_dir_all(&folder).expect("a folder in it");
            let binary = release::binary_in(&folder);
            fs::write(&binary, include_str!("release.sh")).expect("a file in it");
            fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).expect("it is ours");
        }
        let root = cache.0.path().to_str().expect("a path in Unicode").to_owned();
        cx.executor().allow_parking();
        cx.update(delurio_desktop::init);
        cx.update(folders::watch);
        cx.update(|cx| language::check_with(checker(), cx));
        cx.update(|cx| judges::releases_in(root, cx));
        cache
    }

    /// Opens a folder `shop` that holds these files, in an app that has this cache and is told of what changes on disk.
    async fn open(&self, files: &[(&str, &str)], cx: &mut TestAppContext) -> Desk {
        let shop = self.0.path().join("shop");
        for (path, text) in files {
            let file = shop.join(path);
            fs::create_dir_all(file.parent().expect("it is in the folder")).expect("its folder");
            fs::write(file, text).expect("a file in it");
        }
        Desk::open_folder(&shop, cx).await
    }

    fn folder(&self, version: &str) -> String {
        release::release_dir(self.0.path().to_str().expect("a path in Unicode"), version)
    }

    /// The processes that ran a release, by their ids, from the first.
    fn ran(&self, version: &str) -> Vec<String> {
        let ran = fs::read_to_string(Path::new(&self.folder(version)).join("ran")).unwrap_or_default();
        ran.lines().map(str::to_owned).collect()
    }

    /// Those of them that run still.
    fn running(&self, version: &str) -> Vec<String> {
        let runs = |id: &String| {
            let asked =
                std::process::Command::new("kill").args(["-0", id]).stderr(std::process::Stdio::null()).status();
            asked.expect("there is a kill").success()
        };
        self.ran(version).into_iter().filter(runs).collect()
    }
}

fn pin(version: &str) -> String {
    format!("delurio: {version}\ngraphs: [.]\n")
}

/// A flow this app's own server finds something in as it is opened.
const FLOW: &str = "schema: delurio-graph/0\nkind: flaw\n";

fn judged_by(version: &str, folder: &str) -> Vec<(String, String)> {
    vec![("schema".to_owned(), format!("T0: judged by {version} in {folder} (who)"))]
}

fn by_this_app(marks: &[(String, String)]) -> bool {
    !marks.is_empty() && marks.iter().all(|(_, words)| words.starts_with("T0") && !words.contains("judged by"))
}

#[gpui_kit::test]
async fn a_folder_pinned_to_a_release_that_is_kept_is_judged_by_it(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.0"], cx);
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.0")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
    assert_eq!(desk.rows("Problems"), ["T0: judged by 0.28.0 in shop (who, flow.yaml 1:1)"]);
    assert!(!desk.tree().contains("isn't checked"), "nothing went wrong: {}", desk.tree());
    assert_eq!(cache.ran("0.28.0").len(), 1);
    if cfg!(target_os = "linux") {
        let held = fs::read_to_string(Path::new(&cache.folder("0.28.0")).join("held")).expect("it said so");
        assert_eq!(held, "2097152\n", "it is held to its memory, in KB");
    }

    // the server ends with the window
    desk.cx.simulate_keystrokes(&main_key("shift-w"));
    assert!(!desk.is_open());
    drop(desk);
    // what nothing holds any more is let go of after the next update
    cx.update(|_| ());
    let gone = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !cache.running("0.28.0").is_empty() {
        assert!(std::time::Instant::now() < gone, "it runs on");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[gpui_kit::test]
async fn folders_that_pin_different_versions_are_each_judged_by_their_own(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.0", "0.28.1"], cx);
    let files = [
        ("delurio.yaml", &*pin(VERSION)),
        ("flow.yaml", FLOW),
        ("eski/delurio.yaml", &pin("0.28.0")),
        ("eski/flow.yaml", FLOW),
        ("yeni/delurio.yaml", &pin("0.28.1")),
        ("yeni/pay/flow.yaml", FLOW),
    ];
    let mut desk = cache.open(&files, cx).await;
    desk.open_path("flow.yaml").await;
    desk.marks_when(by_this_app);
    // none runs before a file it judges is open
    assert_eq!((cache.ran("0.28.0").len(), cache.ran("0.28.1").len()), (0, 0));
    desk.open_path("eski/flow.yaml").await;
    desk.marks_when(|marks| marks == judged_by("0.28.0", "eski"));
    desk.open_path("yeni/pay/flow.yaml").await;
    desk.marks_when(|marks| marks == judged_by("0.28.1", "yeni"));
    desk.open_path("eski/delurio.yaml").await;
    desk.when(Desk::marked, |marks| !marks.is_empty());
    assert_eq!((cache.ran("0.28.0").len(), cache.ran("0.28.1").len()), (1, 1));

    // and each one's findings are listed, with none this app's own server has of the others' files
    let rows = desk.rows("Problems");
    let of = |file: &str| rows.iter().filter(|row| row.contains(&format!(", {file} "))).collect::<Vec<_>>();
    assert_eq!(of("eski/flow.yaml"), ["T0: judged by 0.28.0 in eski (who, eski/flow.yaml 1:1)"]);
    assert_eq!(of("yeni/pay/flow.yaml"), ["T0: judged by 0.28.1 in yeni (who, yeni/pay/flow.yaml 1:1)"]);
    assert!(!of("flow.yaml").is_empty() && !of("flow.yaml").iter().any(|row| row.contains("judged by")), "{rows:#?}");
}

#[gpui_kit::test]
async fn a_pin_that_changes_on_disk_changes_the_judge_and_no_edit(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.0", "0.28.1"], cx);
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.0")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
    desk.press("end x");
    let edited = desk.text();
    assert_ne!(edited, FLOW);

    let file = desk.path("delurio.yaml");
    fs::write(&file, pin("0.28.1")).expect("the file can be written");
    desk.marks_when(|marks| marks == judged_by("0.28.1", "shop"));
    desk.when(|_| cache.running("0.28.0"), Vec::is_empty);
    assert_eq!(desk.text(), edited);

    // to this app's own, and to none
    fs::write(&file, pin(VERSION)).expect("the file can be written");
    desk.marks_when(by_this_app);
    desk.when(|_| cache.running("0.28.1"), Vec::is_empty);
    fs::remove_file(&file).expect("the file is there");
    desk.marks_when(|marks| by_this_app(marks) && marks.iter().all(|(_, words)| words.contains("no pin")));
    assert_eq!(desk.text(), edited);
}

#[gpui_kit::test]
async fn a_pin_above_the_folder_is_followed_too(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.0", "0.28.1"], cx);
    let dir = cache.0.path().join("repository");
    let (pinned, graphs) = (dir.join("delurio.yaml"), dir.join("graphs"));
    fs::create_dir_all(dir.join(".git")).expect("a folder in it");
    fs::create_dir_all(&graphs).expect("a folder in it");
    fs::write(&pinned, pin("0.28.0")).expect("a file in it");
    fs::write(graphs.join("flow.yaml"), FLOW).expect("a file in it");
    let mut desk = Desk::open_folder(&graphs, cx).await;
    desk.open_path("flow.yaml").await;
    desk.marks_when(|marks| marks == judged_by("0.28.0", "graphs"));
    fs::write(&pinned, pin("0.28.1")).expect("the file can be written");
    desk.marks_when(|marks| marks == judged_by("0.28.1", "graphs"));
    fs::write(&pinned, pin(VERSION)).expect("the file can be written");
    desk.marks_when(by_this_app);
}

#[gpui_kit::test]
async fn a_pin_counts_as_it_is_typed_and_no_more_once_its_edits_are_dropped(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.0", "0.28.1"], cx);
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.0")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    desk.open_path("delurio.yaml").await;
    desk.press("end backspace 1");
    assert_eq!(desk.text(), pin("0.28.1"));
    desk.when(|desk| desk.rows("Problems"), |rows| rows.iter().any(|row| row.contains("judged by 0.28.1")));
    // the last thing typed, then what was deleted before it
    desk.press(&main_key("z"));
    desk.press(&main_key("z"));
    desk.when(|desk| desk.rows("Problems"), |rows| rows.iter().all(|row| row.contains("judged by 0.28.0")));
}

#[gpui_kit::test]
async fn a_server_that_dies_leaves_the_window_and_its_text(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.0", "0.28.1"], cx);
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.0")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
    desk.press("!");
    desk.when(Desk::tree, |tree| tree.contains("This folder isn't checked: 0.28.0, which it pins, stopped."));
    assert_eq!((desk.marks(), desk.rows("Problems")), (vec![], vec![]));
    assert!(desk.text().starts_with('!'));
    // it is not started again and again on the text that ended it
    desk.press("x");
    assert_eq!(cache.ran("0.28.0").len(), 1);

    // another pin starts anew
    desk.press("backspace backspace");
    let file = desk.path("delurio.yaml");
    fs::write(file, pin("0.28.1")).expect("the file can be written");
    desk.marks_when(|marks| marks == judged_by("0.28.1", "shop"));
}

#[gpui_kit::test]
async fn a_release_that_comes_into_the_cache_judges_from_then_on(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.0"], cx);
    let binary = release::binary_in(&cache.folder("0.28.0"));
    let away = format!("{binary}.away");
    fs::rename(&binary, &away).expect("it is there");
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.0")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    // this app's server does not judge it in its place
    desk.when(Desk::tree, |tree| tree.contains("this folder pins 0.28.0"));
    assert_eq!(desk.marks(), []);
    fs::rename(&away, &binary).expect("it is there");
    desk.come_back();
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
    assert!(!desk.tree().contains("this folder pins"), "that holds no more");
}

#[gpui_kit::test]
#[ignore = "needs a release and a folder of graphs pinned to it; run: DELURIO_CACHE=<cache> GRAPHS=<folder> \
            FILE=<a flow of it> cargo test -p delurio-desktop --test it a_real_release -- --ignored"]
async fn a_real_release_judges_its_folder(cx: &mut TestAppContext) {
    let asked = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not said"));
    let (graphs, file) = (asked("GRAPHS"), asked("FILE"));
    let root = release::cache_root().expect("DELURIO_CACHE names one");
    cx.executor().allow_parking();
    cx.update(delurio_desktop::init);
    cx.update(|cx| language::check_with(checker(), cx));
    cx.update(|cx| judges::releases_in(root, cx));
    let mut desk = Desk::open_folder(Path::new(&graphs), cx).await;
    desk.open_path(&file).await;
    let names = desk.when(|desk| desk.rows("Outline"), |rows| !rows.is_empty());
    assert!(names.iter().any(|name| name.contains(", state, lines ")), "{names:#?}");
    desk.press("x");
    let marks = desk.marks_when(|marks| marks.iter().any(|(_, words)| words.starts_with("T0: ")));
    println!("{marks:#?}");
    desk.press("backspace");
    desk.marks_when(|marks| !marks.iter().any(|(_, words)| words.starts_with("T0: ")));
}
