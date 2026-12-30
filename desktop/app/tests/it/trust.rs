//! A folder's own copy of delurio is the folder's code: it runs only once the person asks for it and trusts the folder
//! (F(desktop.local.edit) `folder-code-only-once-trusted`). A script stands for the copy, and a shell for Node.

#![cfg(unix)]

use std::{fs, os::unix::fs::PermissionsExt as _, path::PathBuf};

use delurio_desktop::{judges, settings};
use gpui_kit::{TestAppContext, accesskit::Action};

use crate::{
    judges::{Cache, FLOW, alert, check_as_own, offered, pin, said, status},
    support::{Desk, main_key},
};

const RUN: &str = "Run the folder's own copy…";

/// The setting with which a release that is not here is not to be had.
const OFF: &str = "downloads = \"off\"\n";

/// An app that has no release and finds Node, a folder that pins one, and the settings' file.
struct Shop {
    cache: Cache,
    desk: Desk,
}

impl Shop {
    /// The folder has its own copy installed.
    async fn with_copy(version: &str, cx: &mut TestAppContext) -> Self {
        let cache = Self::app(cx);
        install(&cache.0.path().join("shop"), version);
        Self::open(cache, version, cx).await
    }

    fn app(cx: &mut TestAppContext) -> Cache {
        let cache = Cache::of(&[], cx);
        let bin = cache.0.path().join("bin");
        fs::create_dir(&bin).expect("a folder in it");
        fs::write(bin.join("node"), "#!/bin/sh\nexec /bin/sh \"$@\"\n").expect("a file in it");
        fs::set_permissions(bin.join("node"), fs::Permissions::from_mode(0o755)).expect("it is ours");
        cx.update(|cx| judges::node_on(Some(bin.into()), cx));
        fs::write(cache.0.path().join("desktop.toml"), OFF).expect("a file in it");
        cx.update(|cx| settings::keep_in(cache.0.path().join("desktop.toml"), cx));
        cache
    }

    async fn open(cache: Cache, version: &str, cx: &mut TestAppContext) -> Self {
        let mut desk = cache.open(&[("delurio.yaml", &pin(version)), ("flow.yaml", FLOW)], cx).await;
        desk.open_path("flow.yaml").await;
        desk.when(said, |said| said.1.is_some());
        Self { cache, desk }
    }

    fn folder(&self) -> PathBuf {
        self.cache.0.path().join("shop")
    }

    /// How often the copy ran.
    fn ran(&self, version: &str) -> usize {
        ran(&self.folder(), version).len()
    }

    /// What the settings' file says since the app has it.
    fn settings(&self) -> String {
        fs::read_to_string(self.cache.0.path().join("desktop.toml")).expect("the file is there").replace(OFF, "")
    }

    /// Asks for the copy, as a screen reader does.
    fn ask(&mut self) {
        let button = self.desk.node("Button", RUN);
        self.desk.ask(Action::Click, button);
    }

    fn trust(&mut self) {
        self.ask();
        let button = self.desk.node("Button", "Trust and run");
        self.desk.ask(Action::Click, button);
    }

    fn judged_by_copy(&mut self) {
        let words = "T0, from this folder's own copy of 0.28.0: judged by 0.28.0 in shop (who)";
        self.desk.marks_when(|marks| marks.len() == 1 && marks[0].1 == words);
        assert_eq!(said(&mut self.desk), status("Checked with this folder's own copy of 0.28.0"));
    }
}

/// Installs the script that stands for a release in a folder's packages.
fn install(folder: &std::path::Path, version: &str) {
    let package = folder.join("node_modules/@delurio/cli");
    fs::create_dir_all(package.join(version)).expect("a folder in it");
    let manifest = format!(r#"{{ "version": "{version}", "bin": {{ "delurio": "{version}/cli.js" }} }}"#);
    fs::write(package.join("package.json"), manifest).expect("a file in it");
    fs::write(package.join(version).join("cli.js"), include_str!("release.sh")).expect("a file in it");
}

/// The processes that ran a folder's copy, by their ids.
fn ran(folder: &std::path::Path, version: &str) -> Vec<String> {
    let ran = folder.join("node_modules/@delurio/cli").join(version).join("ran");
    fs::read_to_string(ran).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn asks(desk: &mut Desk) -> bool {
    desk.tree().contains("AlertDialog")
}

fn no_fetch(version: &str) -> (Option<String>, Option<String>) {
    alert(&format!(
        "{version}, which this repository pins, isn't here, and downloading other versions is turned off in Settings. No \
         findings until it runs."
    ))
}

#[gpui_kit::test]
async fn nothing_of_a_folder_runs_before_the_person_trusts_it(cx: &mut TestAppContext) {
    let mut shop = Shop::with_copy("0.28.0", cx).await;
    assert_eq!(said(&mut shop.desk), no_fetch("0.28.0"));
    assert_eq!(offered(&mut shop.desk), [RUN, &check_as_own()]);

    // each way out of the question runs nothing, and the keyboard is back where it was
    shop.desk.press("shift-f6 shift-f6");
    let button = format!("Button \"{RUN}\"");
    assert_eq!(shop.desk.keyboard(), button);
    for back in ["enter", "space", "escape"] {
        shop.desk.press("enter");
        assert_eq!(shop.desk.keyboard(), "Button \"Don't run it\"", "{back}");
        if back == "enter" {
            let folder = fs::canonicalize(shop.folder()).expect("it is there").display().to_string();
            insta::assert_snapshot!(shop.desk.tree_of("AlertDialog").replace(&folder, "/shop"));
        }
        shop.desk.press(back);
        assert!(!asks(&mut shop.desk), "{back}");
        assert_eq!(shop.desk.keyboard(), button, "{back}");
        assert_eq!(said(&mut shop.desk), no_fetch("0.28.0"), "{back}");
    }
    // nor does an edit, a save, or coming back to the window
    shop.desk.press("shift-f6");
    shop.desk.open_path("flow.yaml").await;
    shop.desk.press("end x");
    shop.desk.press(&main_key("s"));
    shop.desk.come_back();
    assert_eq!((shop.ran("0.28.0"), shop.settings()), (0, String::new()));

    shop.desk.press("backspace");
    shop.desk.press("shift-f6 shift-f6 enter tab");
    assert_eq!(shop.desk.keyboard(), "Button \"Trust and run\"");
    shop.desk.press("enter");
    shop.judged_by_copy();
    assert_eq!(shop.desk.keyboard(), "MultilineTextInput \"flow.yaml\"");
    assert_eq!(shop.ran("0.28.0"), 1);
    let folder = fs::canonicalize(shop.folder()).expect("it is there");
    assert_eq!(shop.settings(), format!("version = 1\ntrusted_folders = [{:?}]\n", folder.display().to_string()));
}

/// The repository's root has the copy, and a package of it is open.
#[gpui_kit::test]
async fn the_question_names_the_folder_that_is_trusted_and_not_the_one_open(cx: &mut TestAppContext) {
    let cache = Shop::app(cx);
    let root = cache.0.path().join("shop");
    install(&root, "0.28.0");
    fs::create_dir(root.join(".git")).expect("a folder in it");
    let package = root.join("packages/pay");
    fs::create_dir_all(&package).expect("a folder in it");
    fs::write(root.join("delurio.yaml"), pin("0.28.0")).expect("a file in it");
    let mut desk = Desk::open_folder(&package, cx).await;
    desk.when(said, |said| said.1.is_some());
    let button = desk.node("Button", RUN);
    desk.ask(Action::Click, button);
    let root = fs::canonicalize(root).expect("it is there");
    let line = format!("The copy is installed in {}. Your trust is kept for that folder.", root.display());
    assert!(desk.tree_of("AlertDialog").contains(&line), "{}", desk.tree_of("AlertDialog"));
}

#[gpui_kit::test]
async fn a_folder_opened_again_runs_nothing_until_it_is_asked_to(cx: &mut TestAppContext) {
    let mut shop = Shop::with_copy("0.28.0", cx).await;
    // opened before, and not trusted
    for trusted in [false, true] {
        shop.desk.cx.simulate_keystrokes(&main_key("shift-w"));
        cx.update(|_| ());
        // the next run of the app reads the trust from the file
        let file = shop.cache.0.path().join("desktop.toml");
        cx.update(|cx| settings::keep_in(file, cx));
        shop = Shop::open(shop.cache, "0.28.0", cx).await;
        let before = shop.ran("0.28.0");
        shop.desk.come_back();
        assert_eq!((said(&mut shop.desk), before), (no_fetch("0.28.0"), usize::from(trusted)));
        shop.ask();
        assert_eq!(asks(&mut shop.desk), !trusted);
        if !trusted {
            let button = shop.desk.node("Button", "Trust and run");
            shop.desk.ask(Action::Click, button);
        }
        shop.judged_by_copy();
        assert_eq!(shop.ran("0.28.0"), before + 1);
    }

    // the trust is for that folder alone
    let other = shop.cache.0.path().join("other");
    install(&other, "0.28.0");
    fs::write(other.join("delurio.yaml"), pin("0.28.0")).expect("a file in it");
    let mut desk = Desk::open_folder(&other, cx).await;
    desk.when(said, |said| said.1.is_some());
    let button = desk.node("Button", RUN);
    desk.ask(Action::Click, button);
    assert!(asks(&mut desk));
    assert_eq!(ran(&other, "0.28.0").len(), 0);
}

#[gpui_kit::test]
async fn the_copy_stops_when_the_trust_is_taken_back(cx: &mut TestAppContext) {
    let mut shop = Shop::with_copy("0.28.0", cx).await;
    shop.trust();
    shop.judged_by_copy();
    let folder = fs::canonicalize(shop.folder()).expect("it is there").display().to_string();
    let mut window = Desk::settings(&mut shop.desk, cx);
    let listed = window.tree_of("Group \"Trusted folders\"").replace(&folder, "/shop");
    insta::assert_snapshot!(listed);

    let button = window.node("Button", &format!("Stop trusting {folder}"));
    window.ask(Action::Click, button);
    assert!(window.tree().contains("You trust no folder"), "{}", window.tree());
    assert_eq!(window.keyboard(), "Heading \"Settings\"");
    let copy = ran(&shop.folder(), "0.28.0").remove(0);
    let runs = |_: &mut Desk| {
        let asked = std::process::Command::new("kill").args(["-0", &copy]).stderr(std::process::Stdio::null()).status();
        asked.expect("there is a kill").success()
    };
    shop.desk.when(runs, |runs| !runs);
    assert_eq!(said(&mut shop.desk), no_fetch("0.28.0"));
    assert_eq!(shop.desk.marks(), []);
    assert_eq!(shop.settings(), "version = 1\ntrusted_folders = []\n");

    // and it is asked for again
    shop.ask();
    assert!(asks(&mut shop.desk));
    assert_eq!(shop.ran("0.28.0"), 1);
}

#[gpui_kit::test]
async fn a_copy_that_stops_is_started_again_when_it_is_asked_for(cx: &mut TestAppContext) {
    let mut shop = Shop::with_copy("0.28.0", cx).await;
    shop.trust();
    shop.judged_by_copy();
    shop.desk.press("!");
    let stopped = alert("0.28.0, which this repository pins, stopped. No findings until it runs again.");
    shop.desk.when(said, |said| *said == stopped);
    // there is no release to try again
    assert_eq!(offered(&mut shop.desk), [RUN, &check_as_own()]);
    shop.desk.press("backspace");
    shop.ask();
    shop.judged_by_copy();
    assert_eq!(shop.ran("0.28.0"), 2);
}

#[gpui_kit::test]
async fn a_copy_from_before_the_language_server_checks_on_save(cx: &mut TestAppContext) {
    let mut shop = Shop::with_copy("0.10.0", cx).await;
    shop.trust();
    shop.desk.when(said, |said| *said == status("Checked with this folder's own copy of 0.10.0"));
    assert_eq!((shop.desk.marks(), shop.ran("0.10.0")), (vec![], 0));
    shop.desk.press("end x");
    shop.desk.press(&main_key("s"));
    let words = "T2, from this folder's own copy of 0.10.0: judged by 0.10.0: schema: delurio-graph/0x (who)";
    shop.desk.marks_when(|marks| marks.len() == 1 && marks[0].1 == words);
}

#[gpui_kit::test]
async fn a_pin_that_changes_under_the_question_is_not_answered_by_it(cx: &mut TestAppContext) {
    let mut shop = Shop::with_copy("0.28.0", cx).await;
    shop.ask();
    fs::write(shop.folder().join("delurio.yaml"), pin("0.28.1")).expect("the file can be written");
    shop.desk.when(Desk::tree, |tree| tree.contains("→ 0.28.1"));
    assert!(asks(&mut shop.desk));
    let button = shop.desk.node("Button", "Trust and run");
    shop.desk.ask(Action::Click, button);
    assert!(!asks(&mut shop.desk));
    assert_eq!((shop.ran("0.28.0"), shop.settings()), (0, String::new()));
}

#[gpui_kit::test]
async fn a_folder_with_no_copy_says_what_it_needs(cx: &mut TestAppContext) {
    let cache = Shop::app(cx);
    install(&cache.0.path().join("shop"), "0.28.1");
    let mut shop = Shop::open(cache, "0.28.0", cx).await;
    let missing = "This folder has no copy of 0.28.0 installed that this app can run. It needs the folder's packages \
                   installed, and Node.";
    assert!(shop.desk.tree().contains(missing), "{}", shop.desk.tree());
    assert_eq!(offered(&mut shop.desk), [check_as_own()]);

    // its packages are installed meanwhile
    install(&shop.folder(), "0.28.0");
    shop.desk.come_back();
    shop.desk.when(offered, |offered| offered[0] == RUN);
    assert!(!shop.desk.tree().contains(missing));
}

#[gpui_kit::test]
#[ignore = "needs Node and a folder with @delurio/cli 0.10.0 or later installed; run: COPY=<folder> cargo test -p delurio-desktop --test it \
            a_real_copy -- --ignored"]
async fn a_real_copy_judges_its_folder(cx: &mut TestAppContext) {
    let copy = PathBuf::from(std::env::var("COPY").expect("COPY names a folder"));
    let manifest = fs::read_to_string(copy.join("node_modules/@delurio/cli/package.json")).expect("it is installed");
    let manifest: serde_json::Value = serde_json::from_str(&manifest).expect("it is JSON");
    let version = manifest["version"].as_str().expect("it has a version").to_owned();
    let cache = Shop::app(cx);
    cx.update(|cx| judges::node_on(std::env::var_os("PATH"), cx));
    let shop = cache.0.path().join("shop");
    fs::create_dir(&shop).expect("a folder in it");
    std::os::unix::fs::symlink(copy.join("node_modules"), shop.join("node_modules")).expect("a link in it");
    let mut shop = Shop::open(cache, &version, cx).await;
    let flow = "schema: delurio-graph/0\nkind: flow\nid: a.b\ntitle: ğ\ninitial: a\nstates:\n  a: { title: A, on: { GO: { \
                target: c } } }\n  b: { title: B, on: { GO: { target: c } } }\n  c: { type: final, title: C }\n";
    // what is wrong with it stops the oldest versions
    fs::remove_file(shop.folder().join("flow.yaml")).expect("it is there");
    fs::create_dir(shop.folder().join("a.b")).expect("a folder in it");
    fs::write(shop.folder().join("a.b/flow.yaml"), flow).expect("a file in it");
    shop.desk.open_path("a.b/flow.yaml").await;
    shop.trust();
    shop.desk.press("end enter");
    shop.desk.press(&main_key("s"));
    let from = format!(", from this folder's own copy of {version}: ");
    let marks = shop.desk.marks_when(|marks| marks.iter().any(|(_, words)| words.contains("(state-unreachable)")));
    assert!(marks.iter().all(|(_, words)| words.contains(&from)), "{marks:#?}");
    println!("{version}: {marks:#?}");
}
