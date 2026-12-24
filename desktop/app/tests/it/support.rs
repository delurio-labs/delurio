//! The app's window as a test drives it: by keyboard, and read through its accessibility tree.

use std::{fmt::Write as _, path::Path, process::Command};

use delurio_desktop::{
    folders,
    start::{Notice, StartView},
    window::MainView,
};
use delurio_desktop_source::Place;
use gpui_kit::{AnyWindowHandle, ElementId, Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};
use serde_json::Value;

/// Ctrl, or a Mac's Cmd.
pub fn main_key(key: &str) -> String {
    format!("{}-{key}", if cfg!(target_os = "macos") { "cmd" } else { "ctrl" })
}

/// The app's real window, with no display, and a screen reader connected.
pub struct Desk<V = MainView> {
    pub window: AnyWindowHandle,
    pub view: Entity<V>,
    pub cx: VisualTestContext,
    /// The folder it was given when the test named none.
    dir: Option<tempfile::TempDir>,
}

impl Desk {
    /// Starts the app on an empty folder `shop`.
    pub async fn open(cx: &mut TestAppContext) -> Self {
        cx.update(delurio_desktop::init);
        let dir = tempfile::tempdir().expect("a folder");
        let shop = dir.path().join("shop");
        std::fs::create_dir(&shop).expect("a folder in it");
        let desk = Self::open_folder(&shop, cx).await;
        Self { dir: Some(dir), ..desk }
    }

    /// Opens a folder in an app that is ready, in a window of its own or the one it is in.
    pub async fn open_folder(folder: &Path, cx: &mut TestAppContext) -> Self {
        let place = Place::of(folder).expect("the folder is there");
        let (window, view) =
            cx.update(|cx| folders::open(place, cx)).await.expect("a test window opens with no display");
        Self::of(window, view, cx)
    }

    /// The same, with these files open and the last of them in front.
    pub async fn with_files(files: &[&str], cx: &mut TestAppContext) -> Self {
        let mut desk = Self::open(cx).await;
        for path in files {
            desk.open_file(path);
        }
        desk
    }

    pub fn open_file(&mut self, path: &str) {
        let view = self.view.clone();
        let (path, text) = (path.to_owned(), format!("id: {path}\n"));
        self.cx.update(|window, cx| view.update(cx, |view, cx| view.open_file(path, text, window, cx)));
        self.draw();
    }

    /// Puts a folder where a file would be saved, in the folder the test did not name.
    pub fn put_a_folder_at(&self, path: &str) {
        let dir = self.dir.as_ref().expect("the app started on an empty folder");
        std::fs::create_dir(dir.path().join("shop").join(path)).expect("its place is free");
    }

    /// Opens a file of the folder as it is on disk.
    pub async fn open_path(&mut self, path: &str) {
        let view = self.view.clone();
        let path = path.to_owned();
        let opened = self.cx.update(|window, cx| view.update(cx, |view, cx| view.open_path(path, window, cx)));
        opened.await.expect("the file can be read");
        self.draw();
    }

    /// The text of the file in front.
    pub fn text(&mut self) -> String {
        let view = self.view.clone();
        self.cx.update(|_, cx| view.read(cx).front_file().expect("a file is open").read(cx).text(cx).to_string())
    }

    /// The name on each tab, and which one is in front.
    pub fn tabs(&mut self) -> Vec<(String, bool)> {
        let tree = self.tree();
        tree.lines()
            .map(str::trim_start)
            .filter_map(|line| line.strip_prefix("Tab \""))
            .map(|line| (line.split('"').next().unwrap_or_default().to_owned(), line.contains("selected=true")))
            .collect()
    }
}

impl Desk<StartView> {
    /// Opens the start window in an app that is ready.
    pub async fn start(notice: Option<Notice>, cx: &mut TestAppContext) -> Self {
        let (window, view) =
            cx.update(|cx| folders::start(notice, cx)).await.expect("a test window opens with no display");
        Self::of(window, view, cx)
    }
}

impl<V: 'static> Desk<V> {
    fn of(window: AnyWindowHandle, view: Entity<V>, cx: &TestAppContext) -> Self {
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.update(|window, _| window.activate_window());
        cx.simulate_accessibility_activation();
        let mut desk = Self { window, view, cx, dir: None };
        desk.draw();
        desk
    }

    /// Clicks once what has this id.
    pub fn click(&mut self, id: impl Into<ElementId>) {
        use gpui_kit::test::TestWindowExt as _;

        self.cx.update(|window, cx| window.click(id, cx));
        self.cx.run_until_parked();
    }

    /// Goes to another program and comes back.
    pub fn come_back(&mut self) {
        self.cx.deactivate_window();
        self.cx.update(|window, _| window.activate_window());
        self.draw();
    }

    /// Presses keys one after the other, each as GPUI writes it: `ctrl-w f6`.
    pub fn press(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.press_unseen(key);
            self.draw();
        }
    }

    /// Presses a key that may close the window, which could not be drawn after it.
    pub fn press_unseen(&mut self, key: &str) {
        self.cx.simulate_keystrokes(key);
        // a button is pressed when its key comes back up
        let os = self.cx.update(|_, cx| cx.platform_info().os);
        let keystroke = Keystroke::parse_with_os(key, os).expect("a key as GPUI writes it");
        self.cx.simulate_event(KeyUpEvent { keystroke });
    }

    /// Presses a key and draws what is there before any work it started goes on.
    pub fn press_and_look(&mut self, key: &str) {
        use gpui_kit::test::TestWindowExt as _;

        self.cx.update(|window, cx| {
            let os = cx.platform_info().os;
            let keystroke = Keystroke::parse_with_os(key, os).expect("a key as GPUI writes it");
            window.dispatch_keystroke(keystroke, cx);
            window.render_frame(cx);
        });
    }

    /// Whether the window is open.
    pub fn is_open(&mut self) -> bool {
        self.cx.cx.windows().contains(&self.window)
    }

    pub fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| {
            use gpui_kit::test::TestWindowExt as _;
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        self.cx.run_until_parked();
    }

    /// Role and name of what has the keyboard.
    pub fn keyboard(&mut self) -> String {
        let tree = self.tree();
        let line = tree.lines().find(|line| line.ends_with("<- keyboard"));
        line.map_or_else(
            || format!("nothing in the tree:\n{tree}"),
            |line| line.trim().split_inclusive('"').take(2).collect(),
        )
    }

    /// The accessibility tree as text: a line a node, its role, its name, and what else a screen reader says of it.
    pub fn tree(&mut self) -> String {
        let json = self.cx.update(|window, _| window.debug_a11y_tree_json()).expect("a screen reader is connected");
        let tree: Value = serde_json::from_str(&json).expect("the tree is JSON");
        let mut text = String::new();
        write_node(&tree, &tree["root"], 0, &mut text);
        text
    }

    /// The part of the tree under the first node of this role.
    pub fn tree_of(&mut self, role: &str) -> String {
        let tree = self.tree();
        let depth = |line: &str| line.len() - line.trim_start().len();
        let mut lines = tree.lines().skip_while(|line| line.split_whitespace().next() != Some(role));
        let first = lines.next().unwrap_or_else(|| panic!("no {role} in the tree:\n{tree}"));
        let under = lines.take_while(|line| depth(line) > depth(first));
        let lines: Vec<_> = std::iter::once(first).chain(under).map(|line| &line[depth(first)..]).collect();
        lines.join("\n")
    }
}

fn write_node(tree: &Value, id: &Value, depth: usize, text: &mut String) {
    let key = id.as_str().map_or_else(|| id.to_string(), str::to_owned);
    let node = &tree["nodes"][&key];
    let aria = &node["aria"];
    let said = |name: &str| aria[name].as_str().map_or_else(|| aria[name].to_string(), str::to_owned);
    write!(text, "{:1$}{2}", "", depth * 2, said("role")).expect("a string takes any text");
    if let Some(label) = aria["label"].as_str() {
        write!(text, " {label:?}").expect("a string takes any text");
    }
    let rest = aria
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, value)| !matches!(name.as_str(), "role" | "label") && !value.is_null());
    for (name, value) in rest {
        write!(text, " {name}={value}").expect("a string takes any text");
    }
    if tree["gpui_focus"] == *id {
        text.push_str(" <- keyboard");
    }
    text.push('\n');
    for child in node["children"].as_array().into_iter().flatten() {
        write_node(tree, child, depth + 1, text);
    }
}

/// Git as a person runs it, with none of their settings.
#[track_caller]
pub fn git(folder: &Path, arguments: &[&str]) {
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
