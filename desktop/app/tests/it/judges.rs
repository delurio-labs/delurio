//! Each file is judged by the version its nearest pin names, or not at all: F(desktop.local.edit)
//! `judged-by-the-pin-or-not-at-all` and `pin-changes-are-followed`. The window says what each pin comes to, and what
//! can be done where that is nothing. A script stands for the releases, and a table for the server they come from.

#![cfg(unix)]

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt as _,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use delurio_core::{check::VERSION, release};
use delurio_desktop::{folders, judges, language, settings};
use delurio_desktop_source::{NotFetched, Origin};
use gpui_kit::{TestAppContext, accesskit::Action};

use crate::support::{Desk, checker, main_key};

/// A cache that keeps these releases.
pub struct Cache(pub tempfile::TempDir);

impl Cache {
    pub fn of(versions: &[&str], cx: &mut TestAppContext) -> Self {
        let cache = Self(tempfile::tempdir().expect("a folder"));
        for version in versions {
            keep(&cache.folder(version));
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
    pub async fn open(&self, files: &[(&str, &str)], cx: &mut TestAppContext) -> Desk {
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
    pub fn ran(&self, version: &str) -> Vec<String> {
        let ran = fs::read_to_string(Path::new(&self.folder(version)).join("ran")).unwrap_or_default();
        ran.lines().map(str::to_owned).collect()
    }

    /// Those of them that run still.
    pub fn running(&self, version: &str) -> Vec<String> {
        let runs = |id: &String| {
            let asked =
                std::process::Command::new("kill").args(["-0", id]).stderr(std::process::Stdio::null()).status();
            asked.expect("there is a kill").success()
        };
        self.ran(version).into_iter().filter(runs).collect()
    }
}

/// Puts a release in its folder of a cache.
fn keep(folder: &str) {
    fs::create_dir_all(folder).expect("a folder in it");
    let binary = release::binary_in(folder);
    fs::write(&binary, include_str!("release.sh")).expect("a file in it");
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).expect("it is ours");
}

/// What gives the releases: each version it was told of comes, or does not and why. Any other was never released.
#[derive(Clone, Default)]
pub struct Releases {
    has: Arc<Mutex<BTreeMap<String, Result<(), NotFetched>>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Releases {
    /// Has the app fetch from here into the cache.
    pub fn serve(cache: &Cache, cx: &mut TestAppContext) -> Self {
        let releases = Self::default();
        let (this, root) = (releases.clone(), cache.0.path().to_str().expect("a path in Unicode").to_owned());
        let fetch = move |version: &str, _: &Origin| {
            this.asked.lock().expect("no test failed in it").push(version.to_owned());
            let has = this.has.lock().expect("no test failed in it").get(version).copied();
            has.unwrap_or(Err(NotFetched::Unreleased))?;
            keep(&release::release_dir(&root, version));
            Ok(())
        };
        cx.update(|cx| judges::fetch_with(fetch, cx));
        releases
    }

    pub fn give(&self, version: &str, what: Result<(), NotFetched>) {
        self.has.lock().expect("no test failed in it").insert(version.to_owned(), what);
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("no test failed in it").clone()
    }
}

/// Lets time pass, for what waits before it fetches.
fn wait(desk: &mut Desk, seconds: u64) {
    desk.draw();
    desk.cx.executor().advance_clock(Duration::from_secs(seconds));
    desk.draw();
}

/// What the status bar says of the pin, and what the bar over the files does.
pub fn said(desk: &mut Desk) -> (Option<String>, Option<String>) {
    let tree = desk.tree();
    let of = |role: &str, words: &[&str]| {
        let mut names = tree.lines().filter_map(|line| line.trim_start().strip_prefix(role)?.strip_prefix(" \""));
        names.find(|name| words.iter().any(|word| name.contains(word))).and_then(|name| name.split('"').next())
    };
    let status = of("Status", &["Checked with", "checked with", "Downloading", "language server"]);
    (status.map(str::to_owned), of("Alert", &["No findings until"]).map(str::to_owned))
}

pub fn status(words: &str) -> (Option<String>, Option<String>) {
    (Some(words.to_owned()), None)
}

/// What it says of a release from before the attestations that judges the file.
fn checked_with(version: &str) -> (Option<String>, Option<String>) {
    status(&format!("Checked with {version}, the version this repository pins. {CHECKSUM_ALONE}"))
}

const CHECKSUM_ALONE: &str = "Only its checksum was checked: releases up to 0.29.0 carry no attestation.";

pub fn alert(words: &str) -> (Option<String>, Option<String>) {
    (None, Some(words.to_owned()))
}

/// The buttons of the bar that says why nothing is found.
pub fn offered(desk: &mut Desk) -> Vec<String> {
    let tree = desk.tree();
    let mut lines = tree.lines().skip_while(|line| !line.trim_start().starts_with("Alert "));
    let depth = |line: &str| line.len() - line.trim_start().len();
    let Some(bar) = lines.next() else { return Vec::new() };
    let under = lines.take_while(|line| depth(line) > depth(bar));
    let buttons = under.filter_map(|line| line.trim_start().strip_prefix("Button \""));
    buttons.map(|line| line.split('"').next().unwrap_or_default().to_owned()).collect()
}

pub fn check_as_own() -> String {
    format!("Check with this app's {VERSION} for now")
}

pub fn pin(version: &str) -> String {
    format!("delurio: {version}\ngraphs: [.]\n")
}

/// A flow this app's own server finds something in as it is opened.
pub const FLOW: &str = "schema: delurio-graph/0\nkind: flaw\n";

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
    assert_eq!(said(&mut desk), checked_with("0.28.0"));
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
    assert_eq!(said(&mut desk), (None, None), "of its own version it says nothing");
    // none runs before a file it judges is open
    assert_eq!((cache.ran("0.28.0").len(), cache.ran("0.28.1").len()), (0, 0));
    desk.open_path("eski/flow.yaml").await;
    desk.marks_when(|marks| marks == judged_by("0.28.0", "eski"));
    desk.open_path("yeni/pay/flow.yaml").await;
    desk.marks_when(|marks| marks == judged_by("0.28.1", "yeni"));
    assert_eq!(said(&mut desk), checked_with("0.28.1"));
    desk.open_path("eski/delurio.yaml").await;
    assert_eq!(said(&mut desk), checked_with("0.28.0"));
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
    let change = |desk: &mut Desk, words: &str| {
        let problems = desk.tree_of("Region \"Problems\"");
        assert!(problems.contains(&format!("Status \"{words}\"")), "{words}: {problems}");
    };

    let file = desk.path("delurio.yaml");
    fs::write(&file, pin("0.28.1")).expect("the file can be written");
    desk.marks_when(|marks| marks == judged_by("0.28.1", "shop"));
    desk.when(|_| cache.running("0.28.0"), Vec::is_empty);
    assert_eq!(desk.text(), edited);
    change(&mut desk, "Pin 0.28.0 → 0.28.1");

    // to this app's own, and to none
    fs::write(&file, pin(VERSION)).expect("the file can be written");
    desk.marks_when(by_this_app);
    desk.when(|_| cache.running("0.28.1"), Vec::is_empty);
    change(&mut desk, &format!("Pin 0.28.1 → {VERSION}"));
    fs::remove_file(&file).expect("the file is there");
    desk.marks_when(|marks| by_this_app(marks) && marks.iter().all(|(_, words)| words.contains("no pin")));
    assert_eq!(desk.text(), edited);
    change(&mut desk, &format!("Pin {VERSION} → none"));
    assert_eq!(said(&mut desk), status(&format!("No pin: checked with this app's {VERSION}")));

    // until the next edit
    desk.press("x");
    assert!(!desk.tree().contains("Status \"Pin "), "{}", desk.tree());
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
    let stopped = alert("0.28.0, which this repository pins, stopped. No findings until it runs again.");
    desk.when(said, |said| *said == stopped);
    assert_eq!(offered(&mut desk), ["Try again", &check_as_own()]);
    assert_eq!((desk.marks(), desk.rows("Problems")), (vec![], vec![]));
    assert!(desk.text().starts_with('!'));
    // it is not started again and again on the text that ended it
    desk.press("x");
    assert_eq!(cache.ran("0.28.0").len(), 1);

    // it is started again when it is asked for, and the keyboard goes back to the text
    desk.press("backspace backspace");
    desk.press("shift-f6 shift-f6");
    assert_eq!(desk.keyboard(), "Button \"Try again\"");
    desk.press("enter");
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
    assert_eq!(desk.keyboard(), "MultilineTextInput \"flow.yaml\"");
    assert_eq!(cache.ran("0.28.0").len(), 2);

    // another pin starts anew
    desk.press("!");
    desk.when(said, |said| *said == stopped);
    desk.press("backspace");
    let file = desk.path("delurio.yaml");
    fs::write(file, pin("0.28.1")).expect("the file can be written");
    desk.marks_when(|marks| marks == judged_by("0.28.1", "shop"));
}

/// Only Linux holds a process to its memory (delurio-check's `child`).
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_server_that_outgrows_its_memory_leaves_the_window_and_its_text(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.0"], cx);
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.0")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
    desk.press("^");
    let stopped = alert("0.28.0, which this repository pins, stopped. No findings until it runs again.");
    desk.when(said, |said| *said == stopped);
    let refused = fs::read_to_string(Path::new(&cache.folder("0.28.0")).join("refused")).expect("it said so");
    assert!(refused.contains("memory"), "it ended of its memory: {refused}");
    assert!(desk.is_open());
    desk.press("x");
    assert!(desk.text().starts_with("^x"), "the text is edited on: {}", desk.text());
    assert_eq!(cache.ran("0.28.0").len(), 1, "it is not started again by itself");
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
    let absent = alert("0.28.0, which this repository pins, couldn't be downloaded. No findings until it runs.");
    desk.when(said, |said| *said == absent);
    assert_eq!(offered(&mut desk), ["Try again", &check_as_own()]);
    assert_eq!(desk.marks(), []);
    fs::rename(&away, &binary).expect("it is there");
    desk.come_back();
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
    assert_eq!(said(&mut desk), checked_with("0.28.0"));
}

#[gpui_kit::test]
async fn a_pinned_release_is_fetched_while_the_text_is_edited(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.0"], cx);
    let releases = Releases::serve(&cache, cx);
    releases.give("0.28.1", Ok(()));
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.1")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    let fetching = status("Downloading 0.28.1, the version this repository pins. No findings until it runs.");
    desk.when(said, |said| *said == fetching);
    desk.press("end x");
    assert_eq!(desk.text(), FLOW.replacen("/0\n", "/0x\n", 1));
    assert_eq!((desk.marks(), desk.rows("Problems")), (vec![], vec![]));
    let problems = desk.tree_of("ListBox \"Problems\"");
    assert!(problems.contains("No findings: 0.28.1 isn't running."), "{problems}");
    // no other version stands in for it, not even one that is here
    assert_eq!((cache.ran("0.28.0").len(), releases.asked().len()), (0, 0));

    wait(&mut desk, 1);
    desk.marks_when(|marks| marks == judged_by("0.28.1", "shop"));
    assert_eq!(said(&mut desk), checked_with("0.28.1"));
    assert_eq!(releases.asked(), ["0.28.1"]);
    // no pin changed
    assert!(!desk.tree().contains("Status \"Pin "), "{}", desk.tree());
}

#[gpui_kit::test]
async fn a_release_that_cannot_be_had_says_why_and_what_can_be_done(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.0"], cx);
    let releases = Releases::serve(&cache, cx);
    let why = [
        ("0.28.1", Some(NotFetched::Failed), "couldn't be downloaded.", true),
        ("0.28.2", Some(NotFetched::NotVerified), "didn't match its release, so it wasn't run.", true),
        ("0.28.4", Some(NotFetched::NotAttested), "isn't attested as delurio's own release, so it wasn't run.", true),
        ("0.28.3", Some(NotFetched::Offline), "can't be downloaded while you're offline.", true),
        ("0.28.5", None, "was never released.", false),
        ("0.10.0", None, "it is older than 0.11.0.", false),
    ];
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.0")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
    let file = desk.path("delurio.yaml");
    for (version, reason, words, may_pass) in why {
        if let Some(reason) = reason {
            releases.give(version, Err(reason));
        }
        fs::write(&file, pin(version)).expect("the file can be written");
        desk.when(Desk::tree, |tree| tree.contains(&format!("→ {version}")));
        wait(&mut desk, 1);
        let (in_status, in_bar) = said(&mut desk);
        let in_bar = in_bar.unwrap_or_else(|| panic!("{version} is in no bar: {in_status:?}"));
        assert!(in_bar.contains(version) && in_bar.contains(words), "{in_bar}");
        assert_eq!(in_status, None);
        let mut buttons = vec![check_as_own()];
        if may_pass {
            buttons.insert(0, "Try again".to_owned());
        }
        assert_eq!(offered(&mut desk), buttons, "{version}");
        assert_eq!((desk.marks(), desk.rows("Problems")), (vec![], vec![]), "{version}");
        assert_eq!(desk.keyboard(), "MultilineTextInput \"flow.yaml\"", "the bar takes no focus");
    }
    // one too old has nothing to fetch
    assert!(!releases.asked().contains(&"0.10.0".to_owned()));

    // tried again, it comes
    fs::write(&file, pin("0.28.1")).expect("the file can be written");
    desk.when(Desk::tree, |tree| tree.contains("→ 0.28.1"));
    wait(&mut desk, 1);
    releases.give("0.28.1", Ok(()));
    let button = desk.node("Button", "Try again");
    desk.ask(Action::Click, button);
    assert!(said(&mut desk).0.is_some_and(|said| said.starts_with("Downloading 0.28.1")));
    wait(&mut desk, 1);
    desk.marks_when(|marks| marks == judged_by("0.28.1", "shop"));
}

#[gpui_kit::test]
async fn with_downloads_turned_off_nothing_is_asked_for_until_they_are_on(cx: &mut TestAppContext) {
    let cache = Cache::of(&[], cx);
    let kept_in = cache.0.path().join("desktop.toml");
    fs::write(&kept_in, "downloads = \"off\"\n").expect("a file in it");
    cx.update(|cx| settings::keep_in(kept_in, cx));
    let releases = Releases::serve(&cache, cx);
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.0")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    let off = alert(
        "0.28.0, which this repository pins, isn't here, and downloading other versions is turned off in Settings. No \
         findings until it runs.",
    );
    desk.when(said, |said| *said == off);
    assert_eq!(offered(&mut desk), [check_as_own()]);
    wait(&mut desk, 60);
    assert_eq!(releases.asked(), <[String; 0]>::default());

    // turned on it is fetched, and off again it is waited for no more
    let mut window = Desk::settings(&mut desk, cx);
    window.click("downloads-on");
    desk.when(said, |said| said.0.as_ref().is_some_and(|said| said.starts_with("Downloading 0.28.0")));
    window.click("downloads-off");
    desk.when(said, |said| *said == off);
    wait(&mut desk, 60);
    assert_eq!(releases.asked(), <[String; 0]>::default());
    releases.give("0.28.0", Ok(()));
    window.click("downloads-on");
    wait(&mut desk, 1);
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
    assert_eq!(releases.asked(), ["0.28.0"]);
}

/// The app's own fetcher, from a mirror that is a folder.
#[gpui_kit::test]
async fn a_release_of_the_mirror_the_settings_name_runs_only_when_it_matches(cx: &mut TestAppContext) {
    let cache = Cache::of(&[], cx);
    let root = cache.0.path().to_str().expect("a path in Unicode").to_owned();
    let (mirror, kept_in) = (cache.0.path().join("mirror"), cache.0.path().join("desktop.toml"));
    fs::write(&kept_in, format!("releases_mirror = {:?}\n", mirror.display().to_string())).expect("a file in it");
    cx.update(|cx| settings::keep_in(kept_in, cx));
    let fetcher = delurio_desktop_source::Releases::new(root);
    cx.update(|cx| judges::fetch_with(move |version, from| fetcher.fetch(version, from), cx));

    let (released, binary) = (mirror.join("v0.28.0"), include_str!("release.sh"));
    let asset = release::asset("0.28.0").expect("the tests run where releases do");
    fs::create_dir_all(&released).expect("a folder in it");
    let sum = delurio_core::check::sha256_hex(binary.as_bytes());
    fs::write(released.join(release::SUMS), format!("{sum}  {asset}\n")).expect("a file in it");
    fs::write(released.join(&asset), format!("{binary}# and more\n")).expect("a file in it");

    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.0")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    desk.when(said, |said| said.0.is_some());
    wait(&mut desk, 1);
    let refused = "The download of 0.28.0 didn't match its release, so it wasn't run. No findings until it runs.";
    desk.when(said, |said| *said == alert(refused));
    assert!(!Path::new(&cache.folder("0.28.0")).exists(), "nothing of it is kept");

    fs::write(released.join(&asset), binary).expect("a file in it");
    let button = desk.node("Button", "Try again");
    desk.ask(Action::Click, button);
    wait(&mut desk, 1);
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
}

#[gpui_kit::test]
async fn a_release_is_fetched_by_itself_once_the_computer_is_online(cx: &mut TestAppContext) {
    let cache = Cache::of(&[], cx);
    let releases = Releases::serve(&cache, cx);
    releases.give("0.28.0", Err(NotFetched::Offline));
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.0")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    desk.when(said, |said| said.0.is_some());
    wait(&mut desk, 1);
    let offline = said(&mut desk);
    assert!(offline.1.is_some(), "{offline:?}");
    // the keyboard is in the bar as that goes
    desk.press("shift-f6 shift-f6");
    assert_eq!(desk.keyboard(), "Button \"Try again\"");
    wait(&mut desk, 30);
    assert_eq!((said(&mut desk), releases.asked().len()), (offline, 2));
    releases.give("0.28.0", Ok(()));
    wait(&mut desk, 30);
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
    assert_eq!(desk.keyboard(), "MultilineTextInput \"flow.yaml\"");
    wait(&mut desk, 60);
    assert_eq!(releases.asked().len(), 3);
}

#[gpui_kit::test]
async fn a_pin_being_typed_fetches_only_what_it_comes_to(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.1"], cx);
    let releases = Releases::serve(&cache, cx);
    releases.give("0.28.12", Ok(()));
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.28.1")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    desk.marks_when(|marks| marks == judged_by("0.28.1", "shop"));
    desk.open_path("delurio.yaml").await;
    // 0.28., then 0.28.3, 0.28., 0.28.1 and 0.28.12
    desk.press("end backspace 3");
    desk.when(said, |said| said.0.as_ref().is_some_and(|said| said.starts_with("Downloading 0.28.3")));
    desk.press("backspace 1 2");
    desk.when(said, |said| said.0.as_ref().is_some_and(|said| said.starts_with("Downloading 0.28.12")));
    wait(&mut desk, 1);
    desk.when(said, |said| *said == checked_with("0.28.12"));
    assert_eq!(releases.asked(), ["0.28.12"]);
}

#[gpui_kit::test]
async fn a_release_from_before_the_language_server_checks_on_save(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.27.0", "0.28.0"], cx);
    let mut desk = cache.open(&[("delurio.yaml", &pin("0.27.0")), ("flow.yaml", FLOW)], cx).await;
    desk.open_path("flow.yaml").await;
    let before = "0.27.0, which this repository pins, came before delurio's language server: it checks the folder when \
                  you save, and nothing as you type.";
    desk.when(said, |said| *said == status(&format!("{before} {CHECKSUM_ALONE}")));
    desk.press("end x");
    assert_eq!((desk.marks(), cache.ran("0.27.0")), (vec![], vec![]));
    let problems = desk.tree_of("ListBox \"Problems\"");
    assert!(problems.contains("The whole folder is checked each time a file is saved."), "{problems}");

    desk.press(&main_key("s"));
    let words = "T2: judged by 0.27.0: schema: delurio-graph/0x (who)";
    desk.marks_when(|marks| marks.len() == 1 && marks[0].1 == words);
    assert_eq!(cache.ran("0.27.0").len(), 1);
    let rows = desk.rows("Problems");
    assert_eq!(rows, ["T2: judged by 0.27.0: schema: delurio-graph/0x (who, flow.yaml 1:1)"]);
    // what is typed since is older than the check
    desk.press("y");
    desk.marks_when(|marks| marks.len() == 1 && marks[0].1.starts_with("T2, under a minute old: "));

    let file = desk.path("delurio.yaml");
    fs::write(file, pin("0.28.0")).expect("the file can be written");
    desk.marks_when(|marks| marks == judged_by("0.28.0", "shop"));
}

#[gpui_kit::test]
async fn this_app_s_own_stands_for_the_pinned_one_when_asked_and_every_finding_says_so(cx: &mut TestAppContext) {
    let cache = Cache::of(&["0.28.0"], cx);
    Releases::serve(&cache, cx);
    let files = [
        ("delurio.yaml", &*pin("0.28.7")),
        ("flow.yaml", FLOW),
        ("eski/delurio.yaml", &pin("0.28.6")),
        ("eski/flow.yaml", FLOW),
    ];
    let mut desk = cache.open(&files, cx).await;
    desk.open_path("flow.yaml").await;
    desk.when(said, |said| said.0.is_some());
    wait(&mut desk, 1);
    let button = desk.node("Button", &check_as_own());
    desk.ask(Action::Click, button);
    let own = |marks: &[(String, String)]| {
        let from = format!(", from {VERSION}, not the pinned 0.28.7: ");
        by_this_app(marks) && marks.iter().all(|(_, words)| words.contains(&from))
    };
    desk.marks_when(own);
    let words = format!("Checked with this app's {VERSION} for this session, not the pinned 0.28.7");
    assert_eq!(said(&mut desk), status(&words));
    assert_eq!(desk.keyboard(), "MultilineTextInput \"flow.yaml\"");

    // for that folder alone, and that pin
    desk.open_path("eski/flow.yaml").await;
    wait(&mut desk, 1);
    assert!(said(&mut desk).1.is_some_and(|said| said.starts_with("0.28.6, which this repository pins, was never")));
    assert_eq!(desk.marks(), []);
    let file = desk.path("delurio.yaml");
    fs::write(&file, pin("0.28.0")).expect("the file can be written");
    desk.when(|desk| desk.rows("Problems"), |rows| rows == &["T0: judged by 0.28.0 in shop (who, flow.yaml 1:1)"]);
}

#[gpui_kit::test]
#[ignore = "needs the release 0.27.0 kept; run: DELURIO_CACHE=<cache> cargo test -p delurio-desktop --test it \
            a_real_release_with_no_server -- --ignored"]
async fn a_real_release_with_no_server_judges_on_save(cx: &mut TestAppContext) {
    let kept = release::cache_root().expect("DELURIO_CACHE names one");
    for version in ["0.11.0", "0.26.1", "0.27.0"].into_iter().filter(|version| release::kept(&kept, version).is_some())
    {
        let cache = Cache::of(&[], cx);
        cx.update(|cx| judges::releases_in(kept.clone(), cx));
        let flow = "schema: delurio-graph/0\nkind: flow\nid: a.b\ntitle: ğ 日本語\ninitial: a\nstates:\n  a: { title: A, on: \
                    { GO: { target: c } } }\n  b: { title: B, on: { GO: { target: c } } }\n  c: { type: final, title: C }\n";
        let mut desk = cache.open(&[("delurio.yaml", &pin(version)), ("a.b/flow.yaml", flow)], cx).await;
        desk.open_path("a.b/flow.yaml").await;
        desk.press("end enter");
        desk.press(&main_key("s"));
        let marks = desk.marks_when(|marks| marks.iter().any(|(_, words)| words.contains("(state-unreachable)")));
        assert!(marks.iter().all(|(_, words)| words.starts_with("T2: ")), "{version}: {marks:#?}");
        println!("{version}: {marks:#?}");
    }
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

/// How long a key takes to be on screen, and what is found of it, over 200 keys in a flow of real graphs.
#[gpui_kit::test]
#[ignore = "measures; needs a folder of graphs pinned to this version or to a release that is kept; run: \
            DELURIO_CACHE=<cache> GRAPHS=<folder> FILE=<a flow of it> cargo test -p delurio-desktop --test it \
            how_long_a_key_takes -- --ignored --nocapture"]
async fn how_long_a_key_takes(cx: &mut TestAppContext) {
    let asked = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not said"));
    let (graphs, file) = (asked("GRAPHS"), asked("FILE"));
    let root = release::cache_root().expect("DELURIO_CACHE names one");
    cx.executor().allow_parking();
    cx.update(delurio_desktop::init);
    cx.update(|cx| language::check_with(checker(), cx));
    cx.update(|cx| judges::releases_in(root, cx));
    let mut desk = Desk::open_folder(Path::new(&graphs), cx).await;
    desk.open_path(&file).await;
    desk.when(|desk| desk.rows("Outline"), |rows| !rows.is_empty());
    let is_found = |desk: &mut Desk| desk.marks().iter().any(|(_, words)| words.starts_with("T0: "));
    let (mut drawn, mut found) = (Vec::new(), Vec::new());
    for key in ["x", "backspace"].into_iter().cycle().take(200) {
        let start = Instant::now();
        desk.press_and_look(key);
        drawn.push(start.elapsed());
        while is_found(&mut desk) != (key == "x") {
            assert!(start.elapsed() < Duration::from_secs(20), "nothing came of {key}");
            desk.draw();
        }
        found.push(start.elapsed());
    }
    for (what, times) in [("on screen", &mut drawn), ("judged", &mut found)] {
        times.sort();
        println!("{what}: median {:?}, p95 {:?}, most {:?}", times[100], times[190], times[199]);
    }
}
