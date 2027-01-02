//! The editor's window: the menu bar, the docks with the side panels, and the open files between them.

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    io,
    path::PathBuf,
    rc::Rc,
    time::SystemTime,
};

use delurio_core::check::VERSION;
use delurio_desktop_source::{Edits, File, Place, ReadOnly, Watch};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, EntityId, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, Role, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
    base::{
        TestSupportExt as _,
        dock::{DockArea, DockLayout, DockPlacement},
        input::{Copy, Cut, GoToDefinition, Paste, Redo, SelectAll, ShowCompletions, ShowHover, Undo},
    },
    component::{ActiveTheme as _, dock::DockSkin, input::Rope},
    div, px, size,
};
use lsp_types::{Location, Position, Range};
use serde_json::{Map, Value, json};

use crate::{
    agents_view::AgentsView,
    branch::Branch,
    closing::{self, Closing},
    commands::{
        self, CloseFile, CloseWindow, FindReferences, GoToFile, GoToFiles, GoToMenuBar, GoToOutline, GoToProblems,
        GoToReferences, HidePanel, NextFile, NextPart, OpenFolder, PreviousFile, PreviousPart, Rename, Save,
        ShowAgents, ShowDesign, ShowGraph, ShowGraphs, ShowText,
    },
    disk,
    docks::Docks,
    files::Files,
    folders,
    graphs_view::{AgentOpened, GraphsView},
    history::{Edit, History, Step},
    journal,
    judges::{self, Judges},
    language::{Change, Language, News},
    menu_bar::MenuBar,
    panels::{self, Chosen, Did, FilePanel, Folded, Side, SidePanel},
    pinned::{self, Standing},
    places, rename,
    replay::Replay,
    rows, saving, theme, tongue,
    views::{Asked, Screen, View},
    words::words,
};

/// The app's name. The start window has it for its title, and a screen reader calls its content so.
pub const NAME: &str = "delurio";

/// The app's id, which a Linux desktop matches the window to its desktop entry by.
const APP_ID: &str = "io.delur.desktop";

/// Files read from the disk, by their path.
pub(crate) type Read = BTreeMap<SharedString, io::Result<File>>;

/// What was asked for the outline's panel.
#[derive(Default)]
struct Outline {
    /// The file and the text it was last asked of.
    of: Option<(SharedString, Rope)>,
    /// Whether its answer is still to come.
    is_asked: bool,
}

/// Which way to go through the files, the parts of the window or its history. Past an end is the other end.
#[derive(Clone, Copy)]
enum Way {
    Next,
    Previous,
}

impl Way {
    /// The place beside `at`, of `count`.
    fn from(self, at: usize, count: usize) -> usize {
        match self {
            Self::Next => (at + 1) % count,
            Self::Previous => (at + count - 1) % count,
        }
    }
}

/// The window's content.
pub struct MainView {
    folder: Place,
    /// The folder's name and its branch.
    name: SharedString,
    branch: Branch,
    /// Where the keyboard is when no part of the window has it, so that its keys still work.
    keyboard: FocusHandle,
    menu_bar: Entity<MenuBar>,
    docks: Entity<DockArea>,
    sides: [Entity<SidePanel>; Side::ALL.len()],
    /// The files the folder has on disk.
    folder_files: Files,
    /// The open files, in their tabs' order.
    files: Vec<Entity<FilePanel>>,
    /// The file in front, by its place in `files`; past the end when none is open.
    front: usize,
    no_file: Rc<Cell<bool>>,
    /// What the open files are shown as.
    pub(crate) view: View,
    pub(crate) flow_asked: Asked,
    /// The screen in the place of the files, which keep their view behind it.
    pub(crate) screen: Option<Screen>,
    pub(crate) agents: Entity<AgentsView>,
    pub(crate) graphs: Entity<GraphsView>,
    /// What the person did to the files' texts.
    history: History,
    outline: Outline,
    /// Whether an Edit command is on its way to the file in front, which may send it back up.
    editing: bool,
    /// Why a file was not saved, until the next edit.
    not_saved: Option<SharedString>,
    /// What the window last said of a file, until the next edit.
    said: Option<SharedString>,
    window: AnyWindowHandle,
    /// What the server said that is still shown.
    said_by: Option<EntityId>,
    pub(crate) judges: Judges,
    /// The last replay that was asked for here, until its panel closes.
    pub(crate) replay: Option<Entity<Replay>>,
    /// The bar that says why the pinned version does not judge, and its first button.
    unavailable: (FocusHandle, FocusHandle),
    /// Says when the folder changes on disk, once [`disk::watch`] asked it to.
    watch: Option<Watch>,
    /// The folders outside this one that a link leads to, which are watched apart.
    watched: BTreeSet<PathBuf>,
    /// Whether the open files are being read again, and whether to do so once more after that.
    looking: bool,
    look_again: bool,
    _system_theme: Subscription,
    _activated: Subscription,
}

/// A part of the window that takes the keyboard.
struct Part {
    /// All of it, a file's tabs included.
    frame: FocusHandle,
    /// Where the keyboard goes in it.
    content: FocusHandle,
}

impl MainView {
    fn new(folder: &Place, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let no_file = Rc::new(Cell::new(true));
        let view = cx.weak_entity();
        let docks = cx.new(|cx| {
            let look = Docks { edges: DockSkin::new(cx), view, no_file: no_file.clone() };
            DockArea::new("docks", None, window, cx).with_renderer(Rc::new(look))
        });
        let sides = Side::ALL.map(|side| cx.new(|cx| SidePanel::new(side, window, cx)));
        docks.update(cx, |docks, cx| {
            let [files, outline, references, problems] = sides.clone();
            let alone = |panel| DockLayout::tabs().panel(panel);
            docks.set_center_emptiable(true, window, cx);
            docks.set_dock(DockPlacement::Left, alone(files), window, cx);
            let right = DockLayout::v_split().child(alone(outline), None).child(alone(references), None);
            docks.set_dock(DockPlacement::Right, right, window, cx);
            docks.set_dock(DockPlacement::Bottom, alone(problems), window, cx);
            docks.set_dock_size(DockPlacement::Left, px(240.), window, cx);
            docks.set_dock_size(DockPlacement::Right, px(260.), window, cx);
            docks.set_dock_size(DockPlacement::Bottom, px(180.), window, cx);
        });
        // N:desktop/text opens with the keyboard on the files
        sides[0].read(cx).content().focus(window, cx);
        for side in &sides {
            cx.subscribe_in(side, window, |view, _, Chosen(path, range), window, cx| {
                view.go_to_range(path, *range, window, cx);
            })
            .detach();
        }
        cx.subscribe(&sides[0], |view, _, Folded(folder), cx| {
            view.folder_files.turn(folder);
            view.list_files(cx);
        })
        .detach();

        let main = cx.weak_entity();
        let graphs = cx.new(|cx| GraphsView::new(folder.clone(), main, window, cx));
        cx.subscribe_in(&graphs, window, |view, _, AgentOpened { session, flow }, window, cx| {
            // F(desktop.graphs.overview) `agentOpened`
            view.agents.update(cx, |agents, cx| agents.open(session.clone(), flow.clone(), cx));
            view.show_screen(Screen::Agents, window, cx);
        })
        .detach();
        let mut view = Self {
            folder: folder.clone(),
            name: name(folder, None),
            branch: Branch::default(),
            keyboard: cx.focus_handle(),
            menu_bar: cx.new(|cx| MenuBar::new(commands::folder_menus, cx)),
            docks,
            sides,
            folder_files: Files::default(),
            files: Vec::new(),
            front: 0,
            no_file,
            view: View::default(),
            flow_asked: Asked::default(),
            screen: None,
            agents: cx.new(|cx| AgentsView::new(folder.clone(), window.window_handle(), cx)),
            graphs,
            history: History::default(),
            outline: Outline::default(),
            editing: false,
            not_saved: None,
            said: None,
            said_by: None,
            judges: Judges::default(),
            replay: None,
            unavailable: (cx.focus_handle(), cx.focus_handle()),
            window: window.window_handle(),
            watch: None,
            watched: BTreeSet::new(),
            looking: false,
            look_again: false,
            _system_theme: cx.observe_window_appearance(window, |_, window, cx| theme::follow_system(window, cx)),
            // a file system may tell nothing (a network's), and the person comes back from where they changed it
            _activated: cx.observe_window_activation(window, |view, window, cx| {
                if window.is_window_active() {
                    view.look_at_disk(cx);
                    view.look_at_files(cx);
                    view.look_at_branch(cx);
                    view.read_pins(cx);
                }
            }),
        };
        view.list_found(cx);
        view.read_pins(cx);
        view
    }

    /// Reads a file of the folder and opens it. `path` is its path from the folder, `/` between its parts.
    ///
    /// # Errors
    ///
    /// The task ends with the system's error when the file cannot be read.
    pub fn open_path(
        &mut self,
        path: impl Into<SharedString>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Task<io::Result<()>> {
        let path = path.into();
        let (folder, screen) = (self.folder.clone(), self.screen);
        cx.spawn_in(window, async move |view, cx| {
            let name = path.clone();
            let file = cx.background_spawn(async move { folder.read(&name) }).await?;
            // a window closed meanwhile has no use for it
            let _ = view.update_in(cx, |view, window, cx| {
                if view.screen == screen {
                    return view.open_file(path, file, window, cx);
                }
                // the person went on to another screen meanwhile, and is not taken from it
                let open = view.file(&path, cx).cloned();
                let file = open.unwrap_or_else(|| view.add_file(path, file, window, cx));
                view.bring_forward(&file, window, cx);
            });
            Ok(())
        })
    }

    /// Opens a file in a tab after the others, or shows its tab when it is open already.
    pub fn open_file(
        &mut self,
        path: impl Into<SharedString>,
        file: impl Into<File>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let path = path.into();
        if let Some(open) = self.files.iter().find(|file| *file.read(cx).path() == path).cloned() {
            return self.show_file(&open, window, cx);
        }
        let file = self.add_file(path, file.into(), window, cx);
        self.show_file(&file, window, cx);
    }

    /// Brings back edits that the journal kept of this folder's files, the last one's in front, and says so. The
    /// keyboard stays where it is.
    pub(crate) fn restore(&mut self, kept: Vec<(String, Edits)>, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(at) = kept.last().map(|(_, edits)| edits.at) else { return };
        for (path, Edits { known, text, .. }) in kept {
            let file = self.add_file(path.into(), known, window, cx);
            file.update(cx, |file, cx| file.restore(&text, window, cx));
            self.bring_forward(&file, window, cx);
        }
        self.mark_edited(window, cx);
        // one of them may pin a version
        self.read_pins(cx);
        self.say(journal::restored(at), cx);
        // another program may have written them since
        self.look_at_disk(cx);
    }

    /// Adds a file's tab after the others.
    fn add_file(
        &mut self,
        path: SharedString,
        file: File,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Entity<FilePanel> {
        let is_outside = file.read_only() == Some(ReadOnly::Outside);
        let file = cx.new(|cx| FilePanel::new(path, file, window, cx));
        cx.subscribe_in(&file, window, |view, file, did: &Did, window, cx| match did {
            Did::Edited => {
                // none when the window made the edit
                if let Some((before, after, is_composing)) = file.update(cx, |file, cx| file.take_edit(cx)) {
                    view.not_saved = None;
                    view.said = None;
                    view.say_of_pin(None, cx);
                    let edit = Edit::between(file.read(cx).path().clone(), before, after);
                    view.move_references(&edit, cx);
                    view.history.typed(edit, is_composing);
                }
                view.mark_edited(window, cx);
                journal::follow(&view.folder, file, cx);
                view.show_text_to_language(file, cx);
                view.read_pins_of(file, cx);
                view.look_at_replay(cx);
                let file = file.read(cx);
                if file.is_in_question() && !file.is_edited(cx) {
                    // the edits it asked about are undone: the file on disk is the one to show
                    view.look_at_disk(cx);
                }
            }
            Did::Refused => view.say(words!("Editor.readOnlyRefused"), cx),
            Did::Replaced(before) => {
                let (path, now) = (file.read(cx).path().clone(), file.read(cx).editor().read(cx).text().clone());
                view.history.forget(&path);
                view.move_references(&Edit::between(path, before.clone(), now), cx);
                view.read_pins_of(file, cx);
                view.look_at_replay(cx);
            }
            Did::Saved => {
                view.look_at_replay(cx);
                view.look_at_files(cx);
                view.show_text_to_language(file, cx);
                view.tell_saved(file.read(cx).path().clone(), cx);
            }
        })
        .detach();
        cx.observe_in(&file, window, |view, file, window, cx| {
            view.mark_edited(window, cx);
            journal::follow(&view.folder, &file, cx);
            // it may have been read again from the disk
            view.show_text_to_language(&file, cx);
        })
        .detach();
        self.files.push(file.clone());
        // a check may have found something in it before
        self.judge_file(&file, cx);
        self.no_file.set(false);
        self.docks.update(cx, |docks, cx| docks.add_panel(file.clone(), DockPlacement::Center, None, window, cx));
        if is_outside {
            self.watch_outside(cx);
        }
        file
    }

    /// Gives what judges a file its text, when that is not what it has.
    pub(crate) fn show_text_to_language(&self, file: &Entity<FilePanel>, cx: &mut Context<'_, Self>) {
        // a file being closed is seen once more
        if !self.files.contains(file) {
            return;
        }
        let (path, text) = (file.read(cx).path().clone(), file.read(cx).editor().read(cx).text().clone());
        if let Some(judge) = self.judges.of(&path).cloned() {
            judge.update(cx, |judge, _| judge.see(&path, &text));
        }
    }

    /// Goes to a place the language server gave, in the file it is in.
    pub(crate) fn go_to_place(
        &mut self,
        uri: &str,
        range: lsp_types::Range,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(path) = self.file_at(uri, cx) else {
            return self.say(words!("Editor.outsidePlace"), cx);
        };
        self.go_to_range(&path, Some(range), window, cx);
    }

    /// Goes to a file of the folder, and to a place in it when one is given.
    pub(crate) fn go_to_range(
        &mut self,
        path: &SharedString,
        range: Option<Range>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let go_to = move |file: &Entity<FilePanel>, cx: &mut Context<'_, Self>| {
            if let Some(range) = range {
                file.update(cx, |file, cx| file.go_to(range, cx));
            }
        };
        let path = path.clone();
        if let Some(open) = self.file(&path, cx).cloned() {
            self.show_file(&open, window, cx);
            go_to(&open, cx);
            // the graph goes where the caret does
            return self.read_flow(cx);
        }
        let opened = self.open_path(path.clone(), window, cx);
        cx.spawn_in(window, async move |view, cx| {
            let opened = opened.await;
            // a window closed meanwhile shows no place
            let _ = view.update(cx, |view, cx| match opened {
                Ok(()) => {
                    if let Some(file) = view.file(&path, cx).cloned() {
                        go_to(&file, cx);
                        view.read_flow(cx);
                    }
                }
                Err(error) => view.say(words!("Files.cannotOpen", file = path, error = error), cx),
            });
        })
        .detach();
    }

    /// Shows what was found in a file.
    pub(crate) fn show_found(&self, file: &Entity<FilePanel>, cx: &mut Context<'_, Self>) {
        let judge = self.judges.of(file.read(cx).path());
        let found = judge.map_or_else(Vec::new, |judge| judge.read(cx).found(file.read(cx).path()).to_vec());
        file.update(cx, |file, cx| file.set_found(&found, cx));
    }

    /// Tells what judges the folder's files what became of them on disk.
    pub(crate) fn tell_of_disk(&self, changes: &[(String, Change)], cx: &App) {
        self.judges.all().for_each(|judge| judge.read(cx).changed_on_disk(changes));
    }

    /// Has the panels show what the files' judges say, some of which are others now.
    pub(crate) fn judged_anew(&mut self, cx: &mut Context<'_, Self>) {
        self.find_copies(cx);
        self.list_found(cx);
        self.outline.of = None;
        self.read_outline(cx);
        self.read_flow(cx);
    }

    /// Takes back what a server said, which holds no more.
    pub(crate) fn unsay(&mut self, language: &Entity<Language>) {
        if self.said_by == Some(language.entity_id()) {
            self.said = None;
        }
    }

    pub(crate) fn hear(&mut self, language: &Entity<Language>, news: &News, cx: &mut Context<'_, Self>) {
        match news {
            News::Found(path) => {
                if let Some(file) = self.file(path, cx).cloned() {
                    self.show_found(&file, cx);
                }
                self.show_found_in_drawing(cx);
                self.list_found(cx);
            }
            News::Checked => {
                self.list_found(cx);
                self.read_flow(cx);
            }
            News::Said(words) => {
                self.say(words.clone(), cx);
                self.said_by = Some(language.entity_id());
            }
            News::Stopped => {
                let stopped = self.judges.stopped(language);
                self.judged_anew(cx);
                if let Some(stopped) = stopped {
                    self.say(stopped, cx);
                }
            }
        }
    }

    /// Shows an open file, and moves the keyboard to its text.
    pub fn show_file(&mut self, file: &Entity<FilePanel>, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.bring_forward(file, window, cx) {
            self.leave_screen(cx);
            file.read(cx).content(cx).focus(window, cx);
        }
    }

    /// Shows an open file, the keyboard left where it is. False when it is not open.
    fn bring_forward(&mut self, file: &Entity<FilePanel>, window: &mut Window, cx: &mut Context<'_, Self>) -> bool {
        let Some(at) = self.files.iter().position(|open| open == file) else { return false };
        self.front = at;
        self.docks.update(cx, |docks, cx| docks.select_panel(file.entity_id().into(), window, cx));
        // what is said of the findings is said of this file's pin
        self.list_found(cx);
        self.read_outline(cx);
        self.show_view_of_front(cx);
        cx.notify();
        true
    }

    /// Closes an open file, once the person has said what becomes of its unsaved edits.
    pub fn close_file(&mut self, file: &Entity<FilePanel>, window: &mut Window, cx: &mut Context<'_, Self>) {
        if file.read(cx).is_edited(cx) {
            // the question is about what is on screen
            self.show_file(file, window, cx);
        }
        Self::close(Closing::File(file.clone()), window, cx);
    }

    /// Closes something of this window, once this view is free again to say what is not saved.
    fn close(closing: Closing, window: &mut Window, cx: &mut Context<'_, Self>) {
        let view = cx.entity();
        window.defer(cx, move |window, cx| closing::close(closing, &view, window, cx));
    }

    /// Takes a file out, edits and all. The one after it, or else the one before it, takes its place in front.
    pub(crate) fn remove_file(&mut self, file: &Entity<FilePanel>, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(at) = self.files.iter().position(|open| open == file) else { return };
        let was_front = at == self.front;
        let had_keyboard = file.focus_handle(cx).contains_focused(window, cx);
        self.files.remove(at);
        self.history.forget(file.read(cx).path());
        let path = file.read(cx).path().clone();
        if let Some(judge) = self.judges.of(&path).cloned() {
            judge.update(cx, |judge, _| judge.close(&path));
        }
        if judges::is_pin_file(&path) {
            // what was typed in it counts no more
            self.read_pins(cx);
        }
        self.no_file.set(self.files.is_empty());
        self.docks.update(cx, |docks, cx| docks.remove_panel(file.clone(), window, cx));

        if at < self.front || self.front >= self.files.len() {
            self.front = self.front.saturating_sub(1);
        }
        if was_front && let Some(next) = self.front_file().cloned() {
            self.docks.update(cx, |docks, cx| docks.select_panel(next.entity_id().into(), window, cx));
        }
        if had_keyboard {
            self.go_to_file(window, cx);
        }
        self.list_found(cx);
        self.mark_edited(window, cx);
    }

    /// Marks the tabs, and on a Mac the window, that have unsaved edits.
    fn mark_edited(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        window.set_window_edited(self.files.iter().any(|file| file.read(cx).is_edited(cx)));
        self.docks.update(cx, |_, cx| cx.notify());
        self.mark_unsaved(cx);
        self.read_outline(cx);
        self.show_view_of_front(cx);
        cx.notify();
    }

    /// The folder the window is for.
    #[must_use]
    pub fn folder(&self) -> &Place {
        &self.folder
    }

    /// Has `watch` say when the folder changes.
    pub(crate) fn set_watch(&mut self, watch: Watch, cx: &mut Context<'_, Self>) {
        self.watch = Some(watch);
        self.watched.clear();
        self.watch_outside(cx);
        // git's own folder is watched once it is known
        self.look_at_branch(cx);
    }

    /// Watches the folders outside this one that the open files are in, or that its pin may be in.
    pub(crate) fn watch_outside(&mut self, cx: &Context<'_, Self>) {
        let outside = self.files.iter().filter_map(|file| self.folder.folder_outside(file.read(cx).path()));
        for folder in outside.chain(self.judges.folders_above()).collect::<Vec<_>>() {
            self.watch_folder(folder);
        }
    }

    /// Watches the files of one more folder, when this one is watched.
    pub(crate) fn watch_folder(&mut self, folder: PathBuf) {
        if let Some(watch) = &self.watch
            && self.watched.insert(folder.clone())
        {
            watch.add(folder);
        }
    }

    pub(crate) fn folder_files(&mut self) -> &mut Files {
        &mut self.folder_files
    }

    pub(crate) fn branch(&mut self) -> &mut Branch {
        &mut self.branch
    }

    pub(crate) fn window(&self) -> AnyWindowHandle {
        self.window
    }

    /// Names the window after its folder and the folder's branch.
    pub(crate) fn rename(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let name = name(&self.folder, self.branch.name.as_ref());
        if name != self.name {
            window.set_window_title(&name);
            self.name = name;
            cx.notify();
        }
    }

    /// Reads the open files again. One that changed on disk is shown as it is there now; one with edits is asked about.
    pub fn look_at_disk(&mut self, cx: &mut Context<'_, Self>) {
        if self.looking {
            self.look_again = true;
            return;
        }
        if self.files.is_empty() {
            return;
        }
        self.looking = true;
        let folder = self.folder.clone();
        let files = self.files.iter().map(|file| (file.clone(), file.read(cx).path().clone(), file.read(cx).turn()));
        let files: Vec<_> = files.collect();
        let paths: Vec<_> = files.iter().map(|(_, path, _)| path.clone()).collect();
        let read = cx.background_spawn(async move { paths.iter().map(|path| folder.read(path)).collect::<Vec<_>>() });

        let window = self.window;
        cx.spawn(async move |view, cx| {
            let read = read.await;
            // a window closed meanwhile has nothing to say
            let _ = window.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    for ((file, _, turn), now) in files.into_iter().zip(read) {
                        view.see(&file, turn, now, window, cx);
                    }
                    view.looking = false;
                    if std::mem::take(&mut view.look_again) {
                        view.look_at_disk(cx);
                    }
                    view.mark_edited(window, cx);
                })
            });
        })
        .detach();
    }

    /// Takes note of how a file is on disk, as read when it was at `turn`.
    fn see(
        &mut self,
        file: &Entity<FilePanel>,
        turn: u32,
        now: io::Result<File>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if file.read(cx).is_saving() {
            // a save's end looks again
            return;
        }
        if file.read(cx).turn() != turn {
            self.look_again = true;
            return;
        }
        let now = match now {
            Ok(now) => Some(now),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            // it cannot be read now, which says nothing of its text
            Err(_) => return,
        };
        let path = file.read(cx).path().clone();
        match file.update(cx, |file, cx| file.see(now, window, cx)) {
            Some(panels::News::Reloaded) => self.say(words!("Disk.reloaded", file = path), cx),
            Some(panels::News::Deleted) => {
                self.say(words!("Disk.deleted", file = path), cx);
            }
            Some(panels::News::Back) => self.said = None,
            None => {}
        }
    }

    /// Says something of a file, until the next edit.
    pub(crate) fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<'_, Self>) {
        self.said = Some(text.into());
        self.said_by = None;
        cx.notify();
    }

    /// Says something after what the window says already.
    pub(crate) fn say_too(&mut self, text: &str, cx: &mut Context<'_, Self>) {
        let said = self.said.take().map_or_else(|| text.to_owned(), |said| format!("{said} {text}"));
        self.say(said, cx);
    }

    /// Says all that it says in the language the app speaks now.
    pub(crate) fn speak_anew(&mut self, cx: &mut Context<'_, Self>) {
        self.said = None;
        self.side(Side::References).update(cx, |panel, cx| {
            if panel.rows().is_empty() {
                panel.list(Vec::new(), Side::References.empty(), cx);
            }
        });
        self.list_files(cx);
        self.judged_anew(cx);
        self.agents.update(cx, AgentsView::speak_anew);
        self.graphs.update(cx, GraphsView::speak_anew);
        cx.notify();
    }

    /// Says in the problems from which pin to which, until the next edit.
    pub(crate) fn say_of_pin(&self, change: Option<SharedString>, cx: &mut Context<'_, Self>) {
        self.side(Side::Problems).update(cx, |panel, cx| panel.set_news(change, cx));
    }

    /// The folder whose pin the file in front is held to, and what that comes to.
    pub(crate) fn standing(&self, cx: &App) -> (&str, Standing) {
        self.judges.standing(self.front_file().map(|file| file.read(cx).path().as_ref()))
    }

    /// What the pin comes to that a file of the folder is held to.
    pub(crate) fn standing_of(&self, file: &str) -> Standing {
        self.judges.standing(Some(file)).1
    }

    /// Moves the keyboard to the file in front when it is in the bar about the pin, and that goes.
    pub(crate) fn keep_keyboard(&self, cx: &mut Context<'_, Self>) {
        let (window, view, frame) = (self.window, cx.weak_entity(), self.unavailable.0.clone());
        cx.defer(move |cx| {
            // a window closed meanwhile has no keyboard
            let _ = window.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    let is_there = matches!(view.standing(cx).1, Standing::Unavailable(..));
                    if !is_there && frame.contains_focused(window, cx) {
                        view.go_to_file(window, cx);
                    }
                })
            });
        });
    }

    /// Answers the question about a file that changed on disk while it had edits: the file there, or the edits.
    pub(crate) fn answer(
        &mut self,
        file: &Entity<FilePanel>,
        keep_mine: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if keep_mine {
            file.update(cx, FilePanel::keep_mine);
        } else if !file.update(cx, |file, cx| file.reload(window, cx)) {
            // on disk there is no file
            self.remove_file(file, window, cx);
        }
        self.mark_edited(window, cx);
        // the button that had the keyboard is gone
        self.go_to_file(window, cx);
    }

    /// Saves every file that has edits.
    fn save(&mut self, cx: &mut Context<'_, Self>) {
        self.not_saved = None;
        self.said = None;
        self.say_of_pin(None, cx);
        let files = self.files.iter().filter(|file| file.read(cx).is_edited(cx));
        let files: Vec<_> = files.map(|file| (cx.entity(), file.clone())).collect();
        // once this view is free again: the save reads it
        cx.defer(move |cx| saving::save(files, cx).detach());
        cx.notify();
    }

    /// Says that a file could not be saved, and why.
    pub(crate) fn say_not_saved(&mut self, file: &str, why: &str, cx: &mut Context<'_, Self>) {
        self.not_saved = Some(if journal::holds(&self.folder, file, cx) {
            words!("Save.failed", file = file, reason = why)
        } else {
            words!("Save.failedHere", file = file, reason = why)
        });
        cx.notify();
    }

    /// The open files, in their tabs' order.
    #[must_use]
    pub fn files(&self) -> &[Entity<FilePanel>] {
        &self.files
    }

    /// The file in front.
    #[must_use]
    pub fn front_file(&self) -> Option<&Entity<FilePanel>> {
        self.files.get(self.front)
    }

    pub(crate) fn file(&self, path: &str, cx: &App) -> Option<&Entity<FilePanel>> {
        self.files.iter().find(|file| file.read(cx).path() == path)
    }

    /// What judges a file, by its path from the folder.
    pub(crate) fn judge_of(&self, file: &str) -> Option<&Entity<Language>> {
        self.judges.of(file)
    }

    /// The file in front, its text, and the caret's place as the language server counts it.
    pub(crate) fn caret(&self, cx: &App) -> Option<(SharedString, Rope, Position)> {
        let file = self.front_file()?.read(cx);
        let text = file.editor().read(cx).text().clone();
        let place = places::place_of(&text, file.caret(cx));
        Some((file.path().clone(), text, place))
    }

    /// Lists what was found in the folder.
    fn list_found(&self, cx: &mut Context<'_, Self>) {
        let standing = self.standing(cx).1;
        if self.judges.all().next().is_none() && standing.awaited().is_none() {
            return self.side(Side::Problems).update(cx, |panel, cx| {
                panel.list(Vec::new(), words!("Problems.notChecked"), cx);
                panel.set_note(None, cx);
            });
        }
        let (now, found) = (SystemTime::now(), self.judges.found(cx));
        let rows = found.iter().flat_map(|(file, found)| rows::of_found(file, found, now)).collect();
        let note = (standing == Standing::Unpinned).then(|| words!("Problems.unpinned", own = VERSION));
        let empty = match standing.awaited() {
            Some(version) => words!("Problems.none", version = version),
            None if self.judges.all().all(|judge| judge.read(cx).is_checked()) => words!("Problems.clean"),
            None => words!("Problems.notCheckedYet"),
        };
        self.side(Side::Problems).update(cx, |panel, cx| {
            panel.list(rows, empty, cx);
            panel.set_note(note, cx);
        });
    }

    /// Lists the names of the file in front, unless its text is the one they were read from. One question at a time:
    /// what is typed meanwhile is asked about after it.
    fn read_outline(&mut self, cx: &mut Context<'_, Self>) {
        if self.outline.is_asked {
            return;
        }
        let panel = self.side(Side::Outline).clone();
        let front = self.front_file().map(|file| (file.read(cx).path(), file.read(cx).editor().read(cx).text()));
        let judge = front.and_then(|(path, _)| self.judges.of(path)).cloned();
        let (Some((path, text)), Some(language)) = (front, judge) else {
            let empty = if front.is_none() { words!("Files.none") } else { words!("Problems.notChecked") };
            self.outline.of = None;
            return panel.update(cx, |panel, cx| panel.list(Vec::new(), empty, cx));
        };
        if self.outline.of.as_ref().is_some_and(|(of, as_it_was)| of == path && as_it_was == text) {
            return;
        }
        let (path, text) = (path.clone(), text.clone());
        let asked = language.update(cx, |language, _| {
            language.see(&path, &text);
            language.ask_about(&path, "textDocument/documentSymbol", json!({}))
        });
        self.outline.of = Some((path.clone(), text));
        self.outline.is_asked = true;
        cx.spawn(async move |view, cx| {
            let names: Vec<rows::Symbol> = serde_json::from_value(asked.await).unwrap_or_default();
            // a window closed meanwhile lists nothing
            let _ = view.update(cx, |view, cx| {
                view.outline.is_asked = false;
                if let Some(file) = view.front_file().map(|file| file.read(cx)).filter(|file| *file.path() == path) {
                    let rows = rows::of_names(&path, file.tongue(), names);
                    panel.update(cx, |panel, cx| {
                        let is_other = panel.rows().first().is_some_and(|row| row.path != path);
                        panel.list(rows, words!("Outline.noNames"), cx);
                        if is_other {
                            panel.go_to_first(cx);
                        }
                    });
                }
                view.read_outline(cx);
            });
        })
        .detach();
    }

    /// Lists where the name at the caret is used, and moves the keyboard there.
    fn find_references(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.screen.is_some() {
            return;
        }
        let Some((file, text, place)) = self.caret(cx) else { return };
        let Some(language) = self.judges.of(&file).cloned() else { return self.say(words!("Problems.notChecked"), cx) };
        let asked = language.update(cx, |language, _| {
            language.see(&file, &text);
            let of = json!({ "position": place, "context": { "includeDeclaration": true } });
            language.ask_about(&file, "textDocument/references", of)
        });
        cx.spawn_in(window, async move |view, cx| {
            let places: Option<Vec<Location>> = serde_json::from_value(asked.await).unwrap_or_default();
            let Ok((places, read)) = view.update(cx, |view, cx| {
                let file_at = |place: Location| Some((view.file_at(place.uri.as_str(), cx)?, place.range));
                let places: Vec<_> = places.unwrap_or_default().into_iter().filter_map(file_at).collect();
                let read = view.read_closed(places.iter().map(|(path, _)| path), cx);
                (places, read)
            }) else {
                return;
            };
            let read = read.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let row = |(path, range): &(SharedString, Range)| {
                    // one gone meanwhile has no line to show
                    rows::of_reference(path, &view.text_of(path, &read, cx).unwrap_or_default(), *range)
                };
                let mut rows: Vec<_> = places.iter().map(row).collect();
                rows.sort_by(rows::order);
                view.side(Side::References).update(cx, |panel, cx| {
                    panel.list(rows, words!("References.none"), cx);
                    panel.go_to_first(cx);
                });
                // the person may have gone on to a screen, and is not taken from it
                if view.screen.is_none() {
                    view.go_to(Side::References, window, cx);
                }
            });
        })
        .detach();
    }

    /// Has the references listed go along with an edit.
    fn move_references(&self, edit: &Edit, cx: &mut Context<'_, Self>) {
        self.side(Side::References).update(cx, |panel, cx| {
            if panel.rows().iter().any(|row| row.path == edit.path) {
                let rows = rows::follow(panel.rows(), edit);
                panel.list(rows, "", cx);
            }
        });
    }

    pub(crate) fn file_at(&self, uri: &str, cx: &App) -> Option<SharedString> {
        // each names the folder's files the same
        Some(self.judges.all().next()?.read(cx).file_at(uri)?.into())
    }

    /// The places of a server's edit, file by file.
    ///
    /// # Errors
    ///
    /// When one is outside this folder, or none the window can read.
    pub(crate) fn places_in(
        &self,
        changes: &Map<String, Value>,
        cx: &App,
    ) -> Result<BTreeMap<SharedString, Vec<Range>>, String> {
        let of_file = |(uri, edits): (&String, &Value)| {
            let path = self.file_at(uri, cx).ok_or_else(|| words!("Rename.outside").to_string())?;
            let edits: Vec<lsp_types::TextEdit> =
                serde_json::from_value(edits.clone()).map_err(|error| error.to_string())?;
            Ok((path, edits.into_iter().map(|edit| edit.range).collect()))
        };
        changes.iter().map(of_file).collect()
    }

    /// Reads those of the files that are not open.
    pub(crate) fn read_closed<'a>(
        &self,
        paths: impl Iterator<Item = &'a SharedString>,
        cx: &Context<'_, Self>,
    ) -> Task<Read> {
        let closed: BTreeSet<_> = paths.filter(|path| self.file(path, cx).is_none()).cloned().collect();
        let folder = self.folder.clone();
        cx.background_spawn(async move {
            let read = |path: SharedString| {
                let file = folder.read(&path);
                (path, file)
            };
            closed.into_iter().map(read).collect()
        })
    }

    /// The text of a file: the one on screen, or the one just read.
    ///
    /// # Errors
    ///
    /// Why it could not be read.
    pub(crate) fn text_of(&self, path: &SharedString, read: &Read, cx: &App) -> Result<Rope, String> {
        if let Some(open) = self.file(path, cx) {
            return Ok(open.read(cx).editor().read(cx).text().clone());
        }
        match read.get(path) {
            Some(Ok(file)) => Ok(Rope::from(file.text())),
            Some(Err(error)) => Err(words!("Files.cannotOpen", file = path, error = error).to_string()),
            None => Err(words!("Files.closedMeanwhile", file = path).to_string()),
        }
    }

    /// Makes a step's edits in every file, or in none. A file that is not open is opened; the one in front stays there.
    ///
    /// # Errors
    ///
    /// The file that takes no edit, or has another text than the step is of.
    pub(crate) fn make(
        &mut self,
        step: &Step,
        read: &Read,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), String> {
        for edit in &step.edits {
            let path = &edit.path;
            if self.text_of(path, read, cx)? != edit.before {
                return Err(words!("Files.changedSince", file = path).to_string());
            }
            let why = match self.file(path, cx) {
                Some(open) => open.read(cx).why_locked(cx),
                None => read[path].as_ref().ok().and_then(File::read_only).map(|why| panels::why_read_only(path, why)),
            };
            if let Some(why) = why {
                return Err(why.into());
            }
        }

        let front = self.front_file().cloned();
        // a person who typed looks at where they did; what was written in many files moves nobody
        let is_still = step.name.is_some();
        for edit in &step.edits {
            let file = match (self.file(&edit.path, cx), read.get(&edit.path)) {
                (Some(open), _) => open.clone(),
                (None, Some(Ok(file))) => self.add_file(edit.path.clone(), file.clone(), window, cx),
                (None, _) => continue,
            };
            file.update(cx, |file, cx| file.make(edit, is_still, window, cx));
            self.move_references(edit, cx);
        }
        if let Some(front) = front {
            self.bring_forward(&front, window, cx);
        }
        Ok(())
    }

    /// Takes note of a step that was just made.
    pub(crate) fn made(&mut self, step: Step) {
        self.history.made(step);
    }

    /// F(desktop.local.edit) `UNDO`: takes the last step back, in whichever files it was made, or makes it again.
    fn step_history(&mut self, way: Way, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.history.is_waiting {
            return;
        }
        let step = match way {
            Way::Previous => self.history.undo(),
            Way::Next => self.history.redo(),
        };
        let Some(step) = step else { return };
        let edits = if matches!(way, Way::Previous) { step.reversed() } else { step.clone() };
        if edits.edits.iter().all(|edit| self.file(&edit.path, cx).is_some()) {
            return self.stepped(way, step, &edits, &Read::new(), window, cx);
        }
        self.history.is_waiting = true;
        let read = self.read_closed(edits.edits.iter().map(|edit| &edit.path), cx);
        cx.spawn_in(window, async move |view, cx| {
            let read = read.await;
            // a window closed meanwhile has no history
            let _ = view.update_in(cx, |view, window, cx| {
                view.history.is_waiting = false;
                view.stepped(way, step, &edits, &read, window, cx);
            });
        })
        .detach();
    }

    fn stepped(
        &mut self,
        way: Way,
        step: Step,
        edits: &Step,
        read: &Read,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.not_saved = None;
        self.said = None;
        self.say_of_pin(None, cx);
        let is_undo = matches!(way, Way::Previous);
        if let Err(why) = self.make(edits, read, window, cx) {
            let why = rename::sentence(&why);
            let said = if is_undo { words!("Undo.cannot", why = why) } else { words!("Undo.cannotRedo", why = why) };
            return self.say(said, cx);
        }
        if let Some(name) = &step.name {
            let said = if is_undo { words!("Undo.undone", what = name) } else { words!("Undo.redone", what = name) };
            self.say(said, cx);
        }
        let front = self.front_file().map(|file| file.read(cx).path().clone());
        let is_in_front = edits.edits.iter().any(|edit| Some(&edit.path) == front.as_ref());
        let there = if is_in_front { front } else { edits.edits.first().map(|edit| edit.path.clone()) };
        if let Some(file) = there.and_then(|path| self.file(&path, cx).cloned()) {
            self.show_file(&file, window, cx);
        }
        if is_undo {
            self.history.was_undone(step);
        } else {
            self.history.was_redone(step);
        }
    }

    /// Whether the keyboard is in a field of its own inside the file in front, such as its search, or of a screen.
    fn is_in_a_field(&self, window: &Window, cx: &App) -> bool {
        if self.screen == Some(Screen::Graphs) && self.graphs.read(cx).is_searching(window, cx) {
            return true;
        }
        self.front_file().is_some_and(|file| {
            file.focus_handle(cx).contains_focused(window, cx) && !file.read(cx).content(cx).is_focused(window)
        })
    }

    /// Whether a side panel is on screen.
    #[must_use]
    pub fn is_shown(&self, side: Side, cx: &App) -> bool {
        self.side(side).read(cx).is_shown()
    }

    pub(crate) fn side(&self, side: Side) -> &Entity<SidePanel> {
        &self.sides[side as usize]
    }

    /// Shows a side panel, and moves the keyboard to it.
    fn go_to(&mut self, side: Side, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.leave_screen(cx);
        self.set_shown(side, true, window, cx);
        self.side(side).read(cx).content().focus(window, cx);
    }

    /// Hides the panel the keyboard is in, and moves the keyboard to the file in front.
    fn hide_panel(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(side) =
            Side::ALL.into_iter().find(|side| self.side(*side).focus_handle(cx).contains_focused(window, cx))
        else {
            return;
        };
        self.set_shown(side, false, window, cx);
        self.go_to_file(window, cx);
    }

    fn set_shown(&mut self, side: Side, shown: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.side(side).update(cx, |panel, cx| panel.set_shown(shown, cx));
        // a dock with no panel to show would keep its place, empty
        let dock = side.placement();
        let open = self.sides.iter().map(|panel| panel.read(cx)).any(|p| p.side().placement() == dock && p.is_shown());
        self.docks.update(cx, |docks, cx| {
            if docks.is_dock_open(dock) != open {
                docks.toggle_dock(dock, window, cx);
            }
            cx.notify();
        });
        cx.notify();
    }

    /// Moves the keyboard to the file in front, or else to the first panel on screen. While a screen is in the place of
    /// them all, to that.
    pub(crate) fn go_to_file(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(screen) = self.screen {
            return self.go_to_screen(screen, window, cx);
        }
        let place = match self.front_file() {
            Some(file) => file.read(cx).content(cx),
            None => self.parts(cx).into_iter().next().map_or_else(|| self.keyboard.clone(), |part| part.content),
        };
        place.focus(window, cx);
    }

    /// Shows the open file beside the one in front.
    fn step_file(&mut self, way: Way, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.files.is_empty() {
            let file = self.files[way.from(self.front, self.files.len())].clone();
            self.show_file(&file, window, cx);
        }
    }

    /// The parts of the window on screen that take the keyboard: what is asked about files that changed on disk, what
    /// can be done when the pinned version does not judge, the files, the file in front, the other panels.
    fn parts(&self, cx: &App) -> Vec<Part> {
        let mut parts = match self.screen {
            Some(screen) => self.parts_of_screen(screen, cx),
            None => self.parts_of_files(cx),
        };
        // in the text Tab and Shift-Tab indent, so nothing else leads to a question from there
        let asked = self.files.iter().map(|file| file.read(cx)).filter(|file| file.is_in_question());
        parts.splice(
            0..0,
            asked.map(|file| {
                let (frame, content) = file.question();
                Part { frame, content }
            }),
        );
        if matches!(self.standing(cx).1, Standing::Unavailable(..)) {
            let (frame, content) = self.unavailable.clone();
            parts.insert(
                self.files.iter().filter(|file| file.read(cx).is_in_question()).count(),
                Part { frame, content },
            );
        }
        parts
    }

    fn parts_of_files(&self, cx: &App) -> Vec<Part> {
        let mut parts: Vec<_> = self
            .sides
            .iter()
            .filter(|panel| panel.read(cx).is_shown())
            .map(|panel| Part { frame: panel.focus_handle(cx), content: panel.read(cx).content() })
            .collect();
        if let Some(file) = self.front_file() {
            let part = Part { frame: file.focus_handle(cx), content: file.read(cx).content(cx) };
            let at = usize::from(self.is_shown(Side::Files, cx));
            parts.insert(at, part);
            let drawing = file.read(cx).drawing();
            if let Some((frame, content)) = drawing.and_then(|drawing| drawing.detail_place(cx)) {
                parts.insert(at + 1, Part { frame, content });
            }
        }
        let panel = self.replay.as_ref().and_then(|replay| replay.read(cx).place());
        parts.extend(panel.map(|(frame, content)| Part { frame, content }));
        parts
    }

    fn parts_of_screen(&self, screen: Screen, cx: &App) -> Vec<Part> {
        let places = match screen {
            Screen::Agents => self.agents.read(cx).places(cx),
            Screen::Graphs => self.graphs.read(cx).places(cx),
        };
        places.into_iter().map(|(frame, content)| Part { frame, content }).collect()
    }

    /// Moves the keyboard to the part of the window beside the one it is in.
    fn step_part(&mut self, way: Way, window: &mut Window, cx: &mut Context<'_, Self>) {
        let parts = self.parts(cx);
        if parts.is_empty() {
            return;
        }
        // of one inside another, the inner one comes after it
        let next = match parts.iter().rposition(|part| part.frame.contains_focused(window, cx)) {
            Some(at) => way.from(at, parts.len()),
            None => 0,
        };
        parts[next].content.focus(window, cx);
    }

    /// Sends an Edit command to the file in front, when it was given from outside its text.
    fn edit(&mut self, action: &dyn gpui_kit::Action, window: &mut Window, cx: &mut Context<'_, Self>) {
        // what is not on screen is not edited unseen
        if self.editing || self.view != View::Text || self.screen.is_some() {
            return;
        }
        let Some(text) = self.front_file().map(|file| file.read(cx).content(cx)) else { return };
        self.editing = true;
        text.focus(window, cx);
        // once this view is free again: the command may come back up to it
        let (view, action) = (cx.entity(), action.boxed_clone());
        window.defer(cx, move |window, cx| {
            text.dispatch_action(&*action, window, cx);
            view.update(cx, |view, _| view.editing = false);
        });
    }
}

impl Render for MainView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let (folder, standing) = self.standing(cx);
        let content = match self.screen {
            None => self.docks.clone().into_any_element(),
            Some(Screen::Agents) => self.agents.clone().into_any_element(),
            Some(Screen::Graphs) => self.graphs.clone().into_any_element(),
        };
        let main = div()
            .id("main")
            .role(Role::Main)
            .aria_label(self.screen.map_or_else(|| self.name.clone(), |screen| self.page(screen, cx)))
            .test_support()
            .key_context(commands::CONTEXT)
            .track_focus(&self.keyboard)
            .on_action(|_: &OpenFolder, _, cx| folders::choose(cx))
            .on_action(cx.listener(|this, _: &Save, _, cx| this.save(cx)))
            .on_action(cx.listener(|this, _: &CloseFile, window, cx| {
                // behind a screen no file is in front
                if let Some(file) = this.front_file().filter(|_| this.screen.is_none()).cloned() {
                    this.close_file(&file, window, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &CloseWindow, window, cx| Self::close(Closing::Window, window, cx)))
            .on_action(cx.listener(|this, _: &NextFile, window, cx| this.step_file(Way::Next, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousFile, window, cx| this.step_file(Way::Previous, window, cx)))
            .on_action(cx.listener(|this, _: &NextPart, window, cx| this.step_part(Way::Next, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousPart, window, cx| this.step_part(Way::Previous, window, cx)))
            .on_action(cx.listener(|this, _: &GoToFile, window, cx| {
                this.leave_screen(cx);
                this.go_to_file(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowText, window, cx| this.show_view(View::Text, window, cx)))
            .on_action(cx.listener(|this, _: &ShowGraph, window, cx| this.show_view(View::Graph, window, cx)))
            .on_action(cx.listener(|this, _: &ShowDesign, window, cx| this.show_view(View::Design, window, cx)))
            .on_action(cx.listener(|this, _: &ShowAgents, window, cx| this.show_screen(Screen::Agents, window, cx)))
            .on_action(cx.listener(|this, _: &ShowGraphs, window, cx| this.show_screen(Screen::Graphs, window, cx)))
            .on_action(cx.listener(|this, _: &GoToFiles, window, cx| this.go_to(Side::Files, window, cx)))
            .on_action(cx.listener(|this, _: &GoToOutline, window, cx| this.go_to(Side::Outline, window, cx)))
            .on_action(cx.listener(|this, _: &GoToReferences, window, cx| this.go_to(Side::References, window, cx)))
            .on_action(cx.listener(|this, _: &GoToProblems, window, cx| this.go_to(Side::Problems, window, cx)))
            .on_action(cx.listener(|this, _: &HidePanel, window, cx| this.hide_panel(window, cx)))
            .on_action(cx.listener(|this, _: &GoToMenuBar, window, cx| {
                this.menu_bar.update(cx, |menu_bar, cx| menu_bar.enter(window, cx));
            }))
            // ahead of the editor, whose own history knows one file
            .capture_action(cx.listener(|this, _: &Undo, window, cx| {
                if !this.is_in_a_field(window, cx) {
                    cx.stop_propagation();
                    this.step_history(Way::Previous, window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &Redo, window, cx| {
                if !this.is_in_a_field(window, cx) {
                    cx.stop_propagation();
                    this.step_history(Way::Next, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FindReferences, window, cx| this.find_references(window, cx)))
            .on_action(cx.listener(|this, _: &Rename, window, cx| {
                if this.screen.is_none() {
                    rename::ask(this, window, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &Cut, window, cx| this.edit(action, window, cx)))
            .on_action(cx.listener(|this, action: &Copy, window, cx| this.edit(action, window, cx)))
            .on_action(cx.listener(|this, action: &Paste, window, cx| this.edit(action, window, cx)))
            .on_action(cx.listener(|this, action: &SelectAll, window, cx| this.edit(action, window, cx)))
            .on_action(cx.listener(|this, action: &GoToDefinition, window, cx| this.edit(action, window, cx)))
            .on_action(cx.listener(|this, action: &ShowHover, window, cx| this.edit(action, window, cx)))
            .on_action(cx.listener(|this, action: &ShowCompletions, window, cx| this.edit(action, window, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().title_bar)
                    // a Mac has the menus in its own bar
                    .child(div().flex_1().children((!cfg!(target_os = "macos")).then(|| self.menu_bar.clone())))
                    .child(self.view_tabs(cx)),
            )
            .children(self.not_saved.as_ref().map(|text| closing::not_saved(text, cx)))
            .children(
                self.files.iter().filter(|file| file.read(cx).is_in_question()).map(|file| disk::question(file, cx)),
            )
            .children(pinned::unavailable(&standing, folder, self.judges.own_copy(folder), &self.unavailable, cx))
            .children(self.said.as_ref().map(|text| disk::said(text, cx)))
            .child({
                let replay = self.replay.clone().filter(|replay| self.screen.is_none() && replay.read(cx).is_shown());
                let row = div().flex().flex_1().min_h(px(0.));
                row.child(div().flex_1().min_w(px(0.)).h_full().child(content)).children(replay)
            })
            .children(pinned::status(&standing, cx));
        tongue::within(tongue::own(), main)
    }
}

fn name(folder: &Place, branch: Option<&SharedString>) -> SharedString {
    match branch {
        Some(branch) => format!("{}, {branch}", folder.name()).into(),
        None => folder.name().to_owned().into(),
    }
}

/// Opens a window of the app, centred on the main display.
pub(crate) fn open_window<V: Render>(
    title: SharedString,
    size: Size<Pixels>,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<V>)>> {
    // with no display named, GPUI on Linux starts without one and gives a window nobody can see or close
    if cx.compositor_name() == "headless" {
        return Task::ready(Err(anyhow::anyhow!("there is no display: neither WAYLAND_DISPLAY nor DISPLAY names one")));
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size, cx))),
        titlebar: Some(TitlebarOptions { title: Some(title), ..Default::default() }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        theme::follow_system(window, cx);
        build(window, cx)
    })
}

/// Opens a window for the folder. [`crate::folders::open`] is the way in: it knows whether the folder has a window
/// already.
pub(crate) fn open(folder: &Place, cx: &mut App) -> Task<anyhow::Result<(AnyWindowHandle, Entity<MainView>)>> {
    let (title, folder) = (name(folder, None), folder.clone());
    open_window(title, size(px(1280.), px(800.)), cx, move |window, cx| {
        let view = cx.new(|cx| MainView::new(&folder, window, cx));
        let content = view.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            content.upgrade().is_none_or(|view| closing::may_close(&view, window, cx))
        });
        view
    })
}
