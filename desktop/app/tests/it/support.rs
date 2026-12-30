//! The app's window as a test drives it: by keyboard, and read through its accessibility tree.

use std::{
    fmt::Write as _,
    ops::Range,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use delurio_check::child::Program;
use delurio_desktop::{
    folders,
    graph_view::GraphView,
    language,
    start::{Notice, StartView},
    window::MainView,
};
use delurio_desktop_layout::Flow;
use delurio_desktop_source::Place;
use gpui_kit::{
    AnyWindowHandle, ElementId, Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext,
    accesskit::{Action, ActionRequest, NodeId, TreeId},
};
use serde_json::Value;

/// Ctrl, or a Mac's Cmd.
pub fn main_key(key: &str) -> String {
    format!("{}-{key}", if cfg!(target_os = "macos") { "cmd" } else { "ctrl" })
}

/// The editor's key for the start of a file, which a Mac has elsewhere.
pub const FILE_START: &str = if cfg!(target_os = "macos") { "cmd-up" } else { "ctrl-home" };
/// And for its end.
pub const FILE_END: &str = if cfg!(target_os = "macos") { "cmd-down" } else { "ctrl-end" };

/// The app's own program, as it runs a check.
pub fn checker() -> Program {
    checked_by(env!("CARGO_BIN_EXE_delurio-desktop"))
}

/// Another program in its place.
pub fn checked_by(program: &str) -> Program {
    Program { path: program.into(), args: vec!["__check".to_owned()] }
}

/// Keeps checks from starting, so that what is seen before one ends does not hang on how fast the machine is.
pub struct Hold(tempfile::TempDir);

impl Hold {
    fn file(&self) -> PathBuf {
        self.0.path().join("held")
    }

    pub fn on(&self) {
        std::fs::write(self.file(), "").expect("a file in it");
    }

    pub fn off(&self) {
        std::fs::remove_file(self.file()).expect("it was held");
    }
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

    /// Opens a folder that holds these files, in an app that judges it.
    pub async fn judged(files: &[(&str, &str)], cx: &mut TestAppContext) -> Self {
        Self::judged_by(checker(), files, cx).await
    }

    /// The same, its checks waiting for as long as the test holds them.
    pub async fn judged_held(files: &[(&str, &str)], cx: &mut TestAppContext) -> (Self, Hold) {
        let hold = Hold(tempfile::tempdir().expect("a folder"));
        let Program { path, args } = checker();
        let wait = "while [ -e \"$0\" ]; do sleep 0.02; done; exec \"$@\"";
        let words = |path: &Path| path.to_str().expect("a path in Unicode").to_owned();
        let shell = ["-c".to_owned(), wait.to_owned(), words(&hold.file()), words(&path)];
        let args = shell.into_iter().chain(args).collect();
        // Windows has the one that comes with git, where the tests' own shell finds it
        let shell = if cfg!(windows) { "sh" } else { "/bin/sh" };
        (Self::judged_by(Program { path: shell.into(), args }, files, cx).await, hold)
    }

    /// The same, its checks run by this program.
    pub async fn judged_by(check: Program, files: &[(&str, &str)], cx: &mut TestAppContext) -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        let shop = dir.path().join("shop");
        std::fs::create_dir(&shop).expect("a folder in it");
        for (path, text) in files {
            let file = shop.join(path);
            std::fs::create_dir_all(file.parent().expect("it is in the folder")).expect("its folder");
            std::fs::write(file, text).expect("a file in it");
        }
        let desk = Self::judged_in(check, &shop, cx).await;
        Self { dir: Some(dir), ..desk }
    }

    /// The same, for a folder that is there.
    pub async fn judged_in(check: Program, folder: &Path, cx: &mut TestAppContext) -> Self {
        // the server and its checks answer when they are ready
        cx.executor().allow_parking();
        cx.update(delurio_desktop::init);
        cx.update(|cx| language::check_with(check, cx));
        Self::open_folder(folder, cx).await
    }

    /// Where a file of the folder is on disk.
    pub fn path(&mut self, file: &str) -> PathBuf {
        let view = self.view.clone();
        self.cx.update(|_, cx| view.read(cx).folder().path().join(file))
    }

    /// What is marked in the file in front: the bytes, and what is said of them.
    pub fn marked(&mut self) -> Vec<(Range<usize>, String)> {
        let view = self.view.clone();
        self.cx.update(|_, cx| {
            let file = view.read(cx).front_file().expect("a file is open").clone();
            file.update(cx, |file, cx| file.marks(cx))
        })
    }

    /// The same, with the words it is on.
    pub fn marks(&mut self) -> Vec<(String, String)> {
        let text = self.text();
        self.marked().into_iter().map(|(bytes, words)| (text[bytes].to_owned(), words)).collect()
    }

    /// Waits until the marks in the file in front are as they should be, and gives them.
    #[track_caller]
    pub fn marks_when(&mut self, are_so: impl Fn(&[(String, String)]) -> bool) -> Vec<(String, String)> {
        self.when(Self::marks, |marks| are_so(marks))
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

    /// The caret's line and character in the file in front, from 0.
    pub fn caret(&mut self) -> (usize, usize) {
        let text = self.text();
        let view = self.view.clone();
        let at = self.cx.update(|_, cx| view.read(cx).front_file().expect("a file is open").read(cx).caret(cx));
        let line = text[..at].rsplit('\n').next().unwrap_or_default();
        (text[..at].matches('\n').count(), line.chars().count())
    }

    /// What a side panel lists, a row each.
    pub fn rows(&mut self, panel: &str) -> Vec<String> {
        let tree = self.tree_of(&format!("ListBox \"{panel}\""));
        let rows = tree.lines().filter_map(|line| line.strip_prefix("  ListBoxOption \""));
        // a name is written as Rust writes a string: up to the first quote with no backslash before it
        let name = |row: &str| {
            let ends = row.match_indices('"').map(|(at, _)| at).find(|at| !row[..*at].ends_with('\\'));
            row[..ends.unwrap_or(row.len())].replace("\\\"", "\"")
        };
        rows.map(name).collect()
    }

    /// The name on each file's tab, and which one is in front.
    pub fn tabs(&mut self) -> Vec<(String, bool)> {
        let tree = self.tree();
        let views = self.tree_of("TabList \"Views\"").lines().count();
        let files = tree.lines().skip_while(|line| !line.trim_start().starts_with("TabList \"Views\"")).skip(views);
        files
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

impl Desk<()> {
    /// Opens the settings with their key, from another window of the app.
    pub fn settings<V: 'static>(from: &mut Desk<V>, cx: &mut TestAppContext) -> Self {
        let before = from.cx.cx.windows();
        from.press(&main_key(","));
        let window = cx.windows().into_iter().find(|window| !before.contains(window)).expect("a window opened");
        let view = cx.update(|cx| gpui_kit::AppContext::new(cx, |_| ()));
        Self::of(window, view, cx)
    }
}

impl Desk<GraphView> {
    /// Shows a flow small, in a window that has nothing else, in an app that is ready.
    pub fn small_graph(flow: Flow, cx: &mut TestAppContext) -> Self {
        let window = cx.add_window(|_, cx| {
            let mut graph = GraphView::small(cx);
            graph.show(flow, cx);
            graph
        });
        let view = window.root(cx).expect("the window has it");
        Self::of(window.into(), view, cx)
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

    /// Looks again until what is seen is as it should be: another thread or process has a part in it.
    #[track_caller]
    pub fn when<T: std::fmt::Debug>(&mut self, look: impl Fn(&mut Self) -> T, is_so: impl Fn(&T) -> bool) -> T {
        self.when_within(Duration::from_secs(20), look, is_so)
    }

    /// The same, for what takes longer than most.
    #[track_caller]
    pub fn when_within<T: std::fmt::Debug>(
        &mut self,
        limit: Duration,
        look: impl Fn(&mut Self) -> T,
        is_so: impl Fn(&T) -> bool,
    ) -> T {
        let deadline = Instant::now() + limit;
        loop {
            self.draw();
            let seen = look(self);
            if is_so(&seen) {
                return seen;
            }
            assert!(Instant::now() < deadline, "after {limit:?} it is still {seen:#?}");
            thread::sleep(Duration::from_millis(5));
        }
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

    /// How many nodes the system's accessibility was given so far.
    pub fn sent(&mut self) -> u64 {
        let json = self.cx.update(|window, _| window.debug_a11y_tree_json()).expect("a screen reader is connected");
        let tree: Value = serde_json::from_str(&json).expect("the tree is JSON");
        tree["frame"]["nodes_sent"].as_u64().expect("a frame says how many")
    }

    /// The id of the one node whose role is this and whose name or text is this, as a screen reader has it.
    #[track_caller]
    pub fn node(&mut self, role: &str, words: &str) -> NodeId {
        let json = self.cx.update(|window, _| window.debug_a11y_tree_json()).expect("a screen reader is connected");
        let tree: Value = serde_json::from_str(&json).expect("the tree is JSON");
        let is_it = |node: &&Value| {
            let aria = &node["aria"];
            aria["role"] == role && (aria["label"] == words || aria["value"] == words)
        };
        let nodes: Vec<_> = tree["nodes"].as_object().expect("it has nodes").values().filter(is_it).collect();
        let [node] = nodes.as_slice() else { panic!("{} nodes are a {role} {words:?}", nodes.len()) };
        NodeId(node["accesskit_id"].as_str().and_then(|id| id.parse().ok()).expect("its id is a number"))
    }

    /// From where to where, up and down, the tree says each node of this role is. Every one says it.
    pub fn heights_of(&mut self, role: &str) -> Vec<(f64, f64)> {
        let json = self.cx.update(|window, _| window.debug_a11y_tree_json()).expect("a screen reader is connected");
        let tree: Value = serde_json::from_str(&json).expect("the tree is JSON");
        let nodes = tree["nodes"].as_object().expect("it has nodes").values();
        let place = |node: &Value| Some((node["bounds"][1].as_f64()?, node["bounds"][3].as_f64()?));
        nodes.filter(|node| node["aria"]["role"] == role).map(|node| place(node).expect("it has a place")).collect()
    }

    /// Asks for an accessibility action, as an agent or a screen reader does.
    pub fn ask(&mut self, action: Action, node: NodeId) {
        self.ask_unseen(action, node);
        self.draw();
    }

    /// Asks for one that may close the window, which could not be drawn after it.
    pub fn ask_unseen(&mut self, action: Action, target_node: NodeId) {
        let request = ActionRequest { action, target_tree: TreeId::ROOT, target_node, data: None };
        self.cx.simulate_accessibility_action(request);
    }

    /// The text of the first node of this role, as the runs under it have it.
    pub fn said(&mut self, role: &str) -> String {
        let json = self.cx.update(|window, _| window.debug_a11y_tree_json()).expect("a screen reader is connected");
        let tree: Value = serde_json::from_str(&json).expect("the tree is JSON");
        let nodes = tree["nodes"].as_object().expect("it has nodes");
        let node = nodes.values().find(|node| node["aria"]["role"] == role).unwrap_or_else(|| panic!("no {role}"));
        let runs = node["children"].as_array().into_iter().flatten().map(|id| {
            let key = id.as_str().map_or_else(|| id.to_string(), str::to_owned);
            nodes[&key]["aria"]["value"].as_str().unwrap_or_default()
        });
        runs.collect()
    }

    /// The part of the tree under the first node of this role, or of this role and name.
    pub fn tree_of(&mut self, role: &str) -> String {
        let tree = self.tree();
        let depth = |line: &str| line.len() - line.trim_start().len();
        let mut lines = tree.lines().skip_while(|line| {
            line.trim_start().strip_prefix(role).is_none_or(|rest| !rest.is_empty() && !rest.starts_with(' '))
        });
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
    // the system reads plain text from its value, and nothing from a label
    assert!(aria["role"] != "Label" || aria["value"].is_string() && aria["label"].is_null(), "no value: {node}");
    let rest = aria
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, value)| !matches!(name.as_str(), "role" | "label") && !value.is_null());
    for (name, value) in rest {
        write!(text, " {name}={value}").expect("a string takes any text");
    }
    // where the keyboard is on a row of a list, the list says so
    let active = &tree["active_descendant_focus"];
    if *(if active.is_null() { &tree["gpui_focus"] } else { active }) == *id {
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
