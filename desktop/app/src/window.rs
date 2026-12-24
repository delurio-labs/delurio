//! The editor's window: the menu bar, the docks with the side panels, and the open files between them.

use std::{cell::Cell, collections::BTreeSet, io, path::PathBuf, rc::Rc};

use delurio_desktop_source::{Edits, File, Place, ReadOnly, Watch};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, Role, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
    base::{
        TestSupportExt as _,
        dock::{DockArea, DockLayout, DockPlacement},
        input::{Copy, Cut, GoToDefinition, Paste, Redo, SelectAll, ShowCompletions, ShowHover, Undo},
    },
    component::{ActiveTheme as _, dock::DockSkin},
    div, px, size,
};

use crate::{
    answers,
    branch::Branch,
    closing::{self, Closing},
    commands::{
        self, CloseFile, CloseWindow, GoToFile, GoToFiles, GoToMenuBar, GoToOutline, GoToProblems, GoToReferences,
        HidePanel, NextFile, NextPart, OpenFolder, PreviousFile, PreviousPart, Save,
    },
    disk,
    docks::Docks,
    folders, journal,
    language::{Change, Language, News},
    menu_bar::MenuBar,
    panels::{self, Did, FilePanel, Side, SidePanel},
    saving, theme, tongue,
};

/// The app's name. The start window has it for its title, and a screen reader calls its content so.
pub const NAME: &str = "delurio";

/// The app's id, which a Linux desktop matches the window to its desktop entry by.
const APP_ID: &str = "io.delur.desktop";

/// Which way to go through the files or the parts of the window. Past an end is the other end.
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
    /// The open files, in their tabs' order.
    files: Vec<Entity<FilePanel>>,
    /// The file in front, by its place in `files`; past the end when none is open.
    front: usize,
    no_file: Rc<Cell<bool>>,
    /// Whether an Edit command is on its way to the file in front, which may send it back up.
    editing: bool,
    /// Why a file was not saved, until the next edit.
    not_saved: Option<SharedString>,
    /// What the window last said of a file, until the next edit.
    said: Option<SharedString>,
    window: AnyWindowHandle,
    /// What judges the folder; None in an app that judges nothing, or once it stopped.
    language: Option<Entity<Language>>,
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
        let (language, not_judged) = match Language::start(folder, cx) {
            Ok(language) => (language, None),
            Err(error) => (None, Some(not_judged(&error.to_string()))),
        };
        if let Some(language) = &language {
            cx.subscribe(language, |view, _, news, cx| view.hear(news, cx)).detach();
        }

        Self {
            folder: folder.clone(),
            name: name(folder, None),
            branch: Branch::default(),
            keyboard: cx.focus_handle(),
            menu_bar: cx.new(|cx| MenuBar::new(commands::folder_menus, cx)),
            docks,
            sides,
            files: Vec::new(),
            front: 0,
            no_file,
            editing: false,
            not_saved: None,
            said: not_judged,
            window: window.window_handle(),
            language,
            watch: None,
            watched: BTreeSet::new(),
            looking: false,
            look_again: false,
            _system_theme: cx.observe_window_appearance(window, |_, window, cx| theme::follow_system(window, cx)),
            // a file system may tell nothing (a network's), and the person comes back from where they changed it
            _activated: cx.observe_window_activation(window, |view, window, cx| {
                if window.is_window_active() {
                    view.look_at_disk(cx);
                    view.look_at_branch(cx);
                }
            }),
        }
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
        let folder = self.folder.clone();
        cx.spawn_in(window, async move |view, cx| {
            let name = path.clone();
            let file = cx.background_spawn(async move { folder.read(&name) }).await?;
            // a window closed meanwhile has no use for it
            let _ = view.update_in(cx, |view, window, cx| view.open_file(path, file, window, cx));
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
                view.not_saved = None;
                view.said = None;
                view.mark_edited(window, cx);
                journal::follow(&view.folder, file, cx);
                view.show_text_to_language(file, cx);
                let file = file.read(cx);
                if file.is_in_question() && !file.is_edited(cx) {
                    // the edits it asked about are undone: the file on disk is the one to show
                    view.look_at_disk(cx);
                }
            }
            Did::Refused => view.say("This file is read-only. Nothing was changed.", cx),
            Did::Saved => {
                view.show_text_to_language(file, cx);
                if let Some(language) = &view.language {
                    language.read(cx).saved(file.read(cx).path());
                }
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
        if let Some(language) = &self.language {
            answers::give(&file, &language.clone(), cx.weak_entity(), cx);
        }
        self.show_text_to_language(&file, cx);
        // the folder's check may have found something in it before
        self.show_found(&file, cx);
        self.no_file.set(false);
        self.docks.update(cx, |docks, cx| docks.add_panel(file.clone(), DockPlacement::Center, None, window, cx));
        if is_outside {
            self.watch_outside(cx);
        }
        file
    }

    /// Gives what judges the folder a file's text, when that is not what it has.
    fn show_text_to_language(&self, file: &Entity<FilePanel>, cx: &mut Context<'_, Self>) {
        // a file being closed is seen once more
        if let Some(language) = &self.language
            && self.files.contains(file)
        {
            let file = file.read(cx);
            let (path, text) = (file.path().clone(), file.editor().read(cx).text().clone());
            language.update(cx, |language, _| language.see(&path, &text));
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
        let Some(path) = self.language.as_ref().and_then(|language| language.read(cx).file_at(uri)) else {
            return self.say("That is given in a file outside this folder.", cx);
        };
        if let Some(open) = self.files.iter().find(|file| *file.read(cx).path() == path).cloned() {
            self.show_file(&open, window, cx);
            return open.update(cx, |file, cx| file.go_to(range, cx));
        }
        let opened = self.open_path(path.clone(), window, cx);
        cx.spawn_in(window, async move |view, cx| {
            let opened = opened.await;
            // a window closed meanwhile shows no place
            let _ = view.update(cx, |view, cx| match opened {
                Ok(()) => {
                    if let Some(file) = view.files.iter().find(|file| *file.read(cx).path() == path).cloned() {
                        file.update(cx, |file, cx| file.go_to(range, cx));
                    }
                }
                Err(error) => view.say(format!("{path} couldn't be opened: {error}."), cx),
            });
        })
        .detach();
    }

    /// Shows what was found in a file.
    fn show_found(&self, file: &Entity<FilePanel>, cx: &mut Context<'_, Self>) {
        if let Some(language) = &self.language {
            let found = language.read(cx).found(file.read(cx).path()).to_vec();
            file.update(cx, |file, cx| file.set_found(&found, cx));
        }
    }

    /// Tells what judges the folder what became of its files on disk.
    pub(crate) fn tell_of_disk(&self, changes: &[(String, Change)], cx: &App) {
        if let Some(language) = &self.language {
            language.read(cx).changed_on_disk(changes);
        }
    }

    fn hear(&mut self, news: &News, cx: &mut Context<'_, Self>) {
        match news {
            News::Found(path) => {
                if let Some(file) = self.files.iter().find(|file| file.read(cx).path() == path).cloned() {
                    self.show_found(&file, cx);
                }
            }
            News::Said(words) => self.say(words.clone(), cx),
            News::Stopped => {
                self.language = None;
                self.say(not_judged("the checker stopped"), cx);
            }
        }
    }

    /// Shows an open file, and moves the keyboard to its text.
    pub fn show_file(&mut self, file: &Entity<FilePanel>, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.bring_forward(file, window, cx) {
            file.read(cx).content(cx).focus(window, cx);
        }
    }

    /// Shows an open file, the keyboard left where it is. False when it is not open.
    fn bring_forward(&mut self, file: &Entity<FilePanel>, window: &mut Window, cx: &mut Context<'_, Self>) -> bool {
        let Some(at) = self.files.iter().position(|open| open == file) else { return false };
        self.front = at;
        self.docks.update(cx, |docks, cx| docks.select_panel(file.entity_id().into(), window, cx));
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
        if let Some(language) = &self.language {
            let path = file.read(cx).path().clone();
            language.update(cx, |language, _| language.close(&path));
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
        self.mark_edited(window, cx);
    }

    /// Marks the tabs, and on a Mac the window, that have unsaved edits.
    fn mark_edited(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        window.set_window_edited(self.files.iter().any(|file| file.read(cx).is_edited(cx)));
        self.docks.update(cx, |_, cx| cx.notify());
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

    /// Watches the folders outside this one that the open files are in.
    fn watch_outside(&mut self, cx: &Context<'_, Self>) {
        let outside = self.files.iter().filter_map(|file| self.folder.folder_outside(file.read(cx).path()));
        for folder in outside.collect::<Vec<_>>() {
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
            Some(panels::News::Reloaded) => self.say(format!("{path} changed on disk and was reloaded."), cx),
            Some(panels::News::Deleted) => {
                self.say(format!("{path} was deleted on disk. Its text is kept here, not saved."), cx);
            }
            Some(panels::News::Back) => self.said = None,
            None => {}
        }
    }

    /// Says something of a file, until the next edit.
    fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<'_, Self>) {
        self.said = Some(text.into());
        cx.notify();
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
        let files = self.files.iter().filter(|file| file.read(cx).is_edited(cx));
        let files: Vec<_> = files.map(|file| (cx.entity(), file.clone())).collect();
        // once this view is free again: the save reads it
        cx.defer(move |cx| saving::save(files, cx).detach());
        cx.notify();
    }

    /// Says that a file could not be saved, and why.
    pub(crate) fn say_not_saved(&mut self, file: &str, why: &str, cx: &mut Context<'_, Self>) {
        let kept = if journal::holds(&self.folder, file, cx) { "kept, here and in the journal" } else { "kept here" };
        self.not_saved = Some(format!("{file} couldn't be saved: {why}. Your edits are {kept}.").into());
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

    /// Whether a side panel is on screen.
    #[must_use]
    pub fn is_shown(&self, side: Side, cx: &App) -> bool {
        self.side(side).read(cx).is_shown()
    }

    fn side(&self, side: Side) -> &Entity<SidePanel> {
        &self.sides[side as usize]
    }

    /// Shows a side panel, and moves the keyboard to it.
    fn go_to(&mut self, side: Side, window: &mut Window, cx: &mut Context<'_, Self>) {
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

    /// Moves the keyboard to the file in front, or else to the first panel on screen.
    fn go_to_file(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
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

    /// The parts of the window on screen that take the keyboard: what is asked about files that changed on disk, the
    /// files, the file in front, the other panels.
    fn parts(&self, cx: &App) -> Vec<Part> {
        let mut parts: Vec<_> = self
            .sides
            .iter()
            .filter(|panel| panel.read(cx).is_shown())
            .map(|panel| Part { frame: panel.focus_handle(cx), content: panel.read(cx).content() })
            .collect();
        if let Some(file) = self.front_file() {
            let part = Part { frame: file.focus_handle(cx), content: file.read(cx).content(cx) };
            parts.insert(usize::from(self.is_shown(Side::Files, cx)), part);
        }
        // in the text Tab and Shift-Tab indent, so nothing else leads to a question from there
        let asked = self.files.iter().map(|file| file.read(cx)).filter(|file| file.is_in_question());
        parts.splice(
            0..0,
            asked.map(|file| {
                let (frame, content) = file.question();
                Part { frame, content }
            }),
        );
        parts
    }

    /// Moves the keyboard to the part of the window beside the one it is in.
    fn step_part(&mut self, way: Way, window: &mut Window, cx: &mut Context<'_, Self>) {
        let parts = self.parts(cx);
        if parts.is_empty() {
            return;
        }
        let next = match parts.iter().position(|part| part.frame.contains_focused(window, cx)) {
            Some(at) => way.from(at, parts.len()),
            None => 0,
        };
        parts[next].content.focus(window, cx);
    }

    /// Sends an Edit command to the file in front, when it was given from outside its text.
    fn edit(&mut self, action: &dyn gpui_kit::Action, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing {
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
        let main = div()
            .id("main")
            .role(Role::Main)
            .aria_label(self.name.clone())
            .test_support()
            .key_context(commands::CONTEXT)
            .track_focus(&self.keyboard)
            .on_action(|_: &OpenFolder, _, cx| folders::choose(cx))
            .on_action(cx.listener(|this, _: &Save, _, cx| this.save(cx)))
            .on_action(cx.listener(|this, _: &CloseFile, window, cx| {
                if let Some(file) = this.front_file().cloned() {
                    this.close_file(&file, window, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &CloseWindow, window, cx| Self::close(Closing::Window, window, cx)))
            .on_action(cx.listener(|this, _: &NextFile, window, cx| this.step_file(Way::Next, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousFile, window, cx| this.step_file(Way::Previous, window, cx)))
            .on_action(cx.listener(|this, _: &NextPart, window, cx| this.step_part(Way::Next, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousPart, window, cx| this.step_part(Way::Previous, window, cx)))
            .on_action(cx.listener(|this, _: &GoToFile, window, cx| this.go_to_file(window, cx)))
            .on_action(cx.listener(|this, _: &GoToFiles, window, cx| this.go_to(Side::Files, window, cx)))
            .on_action(cx.listener(|this, _: &GoToOutline, window, cx| this.go_to(Side::Outline, window, cx)))
            .on_action(cx.listener(|this, _: &GoToReferences, window, cx| this.go_to(Side::References, window, cx)))
            .on_action(cx.listener(|this, _: &GoToProblems, window, cx| this.go_to(Side::Problems, window, cx)))
            .on_action(cx.listener(|this, _: &HidePanel, window, cx| this.hide_panel(window, cx)))
            .on_action(cx.listener(|this, _: &GoToMenuBar, window, cx| {
                this.menu_bar.update(cx, |menu_bar, cx| menu_bar.enter(window, cx));
            }))
            .on_action(cx.listener(|this, action: &Undo, window, cx| this.edit(action, window, cx)))
            .on_action(cx.listener(|this, action: &Redo, window, cx| this.edit(action, window, cx)))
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
            // a Mac has them in its own bar
            .children((!cfg!(target_os = "macos")).then(|| self.menu_bar.clone()))
            .children(self.not_saved.as_ref().map(|text| closing::not_saved(text, cx)))
            .children(
                self.files.iter().filter(|file| file.read(cx).is_in_question()).map(|file| disk::question(file, cx)),
            )
            .children(self.said.as_ref().map(|text| disk::said(text, cx)))
            .child(div().flex_1().min_h(px(0.)).child(self.docks.clone()));
        tongue::within(tongue::OWN, main)
    }
}

/// Says that the folder's findings are not shown, and why.
fn not_judged(why: &str) -> SharedString {
    format!("This folder isn't checked: {why}. Open it again to check it.").into()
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
