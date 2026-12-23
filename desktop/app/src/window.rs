//! The editor's window: the menu bar, the docks with the side panels, and the open files between them.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
};

use delurio_desktop_source::Place;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
    base::{
        TestSupportExt as _,
        dock::{DockArea, DockLayout, DockPlacement},
        input::{Copy, Cut, Paste, Redo, SelectAll, Undo},
    },
    component::{ActiveTheme as _, dock::DockSkin},
    div, px, size,
};

use crate::{
    closing::{self, Closing},
    commands::{
        self, CloseFile, CloseWindow, GoToFile, GoToFiles, GoToMenuBar, GoToOutline, GoToProblems, GoToReferences,
        HidePanel, NextFile, NextPart, PreviousFile, PreviousPart,
    },
    docks::Docks,
    menu_bar::MenuBar,
    panels::{Edited, FilePanel, Side, SidePanel},
    theme,
};

/// The app's name. A window with no folder has it for its title, and a screen reader calls its content so.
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
    folder: Option<PathBuf>,
    /// The folder's name, or else the app's.
    name: SharedString,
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
    _system_theme: Subscription,
}

/// A part of the window that takes the keyboard.
struct Part {
    /// All of it, a file's tabs included.
    frame: FocusHandle,
    /// Where the keyboard goes in it.
    content: FocusHandle,
}

impl MainView {
    fn new(folder: Option<&Place>, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let no_file = Rc::new(Cell::new(true));
        let view = cx.weak_entity();
        let docks = cx.new(|cx| {
            let look = Docks { edges: DockSkin::new(cx), view, no_file: no_file.clone() };
            DockArea::new("docks", None, window, cx).with_renderer(Rc::new(look))
        });
        let sides = Side::ALL.map(|side| cx.new(|cx| SidePanel::new(side, folder.is_some(), window, cx)));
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

        Self {
            folder: folder.map(|folder| folder.path().to_owned()),
            name: name(folder),
            keyboard: cx.focus_handle(),
            menu_bar: cx.new(MenuBar::new),
            docks,
            sides,
            files: Vec::new(),
            front: 0,
            no_file,
            editing: false,
            not_saved: None,
            _system_theme: cx.observe_window_appearance(window, |_, window, cx| theme::follow_system(window, cx)),
        }
    }

    /// Opens a file in a tab after the others, or shows its tab when it is open already.
    pub fn open_file(
        &mut self,
        path: impl Into<SharedString>,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let path = path.into();
        if let Some(open) = self.files.iter().find(|file| *file.read(cx).path() == path).cloned() {
            return self.show_file(&open, window, cx);
        }
        let file = cx.new(|cx| FilePanel::new(path, text.into(), window, cx));
        cx.subscribe_in(&file, window, |view, _, _: &Edited, window, cx| {
            view.not_saved = None;
            view.mark_edited(window, cx);
        })
        .detach();
        cx.observe_in(&file, window, |view, _, window, cx| view.mark_edited(window, cx)).detach();
        self.files.push(file.clone());
        self.no_file.set(false);
        self.docks.update(cx, |docks, cx| docks.add_panel(file.clone(), DockPlacement::Center, None, window, cx));
        self.show_file(&file, window, cx);
    }

    /// Shows an open file, and moves the keyboard to its text.
    pub fn show_file(&mut self, file: &Entity<FilePanel>, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(at) = self.files.iter().position(|open| open == file) else { return };
        self.front = at;
        self.docks.update(cx, |docks, cx| docks.select_panel(file.entity_id().into(), window, cx));
        file.read(cx).content(cx).focus(window, cx);
        cx.notify();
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

    /// Where a file of the folder is on disk.
    pub(crate) fn path_of(&self, file: &str) -> Option<PathBuf> {
        self.folder.as_deref().map(|folder: &Path| folder.join(file))
    }

    /// Says that a file could not be saved, and why.
    pub(crate) fn say_not_saved(&mut self, file: &str, why: &str, cx: &mut Context<'_, Self>) {
        self.not_saved = Some(format!("{file} couldn't be saved: {why}. Your edits are kept here.").into());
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

    /// The parts of the window on screen that take the keyboard: the files, the file in front, the other panels.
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
        div()
            .id("main")
            .role(Role::Main)
            .aria_label(self.name.clone())
            .test_support()
            .key_context(commands::CONTEXT)
            .track_focus(&self.keyboard)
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
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            // a Mac has them in its own bar
            .children((!cfg!(target_os = "macos")).then(|| self.menu_bar.clone()))
            .children(self.not_saved.as_ref().map(|text| closing::not_saved(text, cx)))
            .child(div().flex_1().min_h(px(0.)).child(self.docks.clone()))
    }
}

fn name(folder: Option<&Place>) -> SharedString {
    folder.map_or_else(|| NAME.into(), |folder| folder.name().to_owned().into())
}

/// Opens a window for the folder, centred on the main display. [`crate::folders::open`] is the way in: it knows
/// whether the folder has a window already.
pub(crate) fn open(folder: Option<&Place>, cx: &mut App) -> Task<anyhow::Result<(AnyWindowHandle, Entity<MainView>)>> {
    // with no display named, GPUI on Linux starts without one and gives a window nobody can see or close
    if cx.compositor_name() == "headless" {
        return Task::ready(Err(anyhow::anyhow!("there is no display: neither WAYLAND_DISPLAY nor DISPLAY names one")));
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(800.)), cx))),
        titlebar: Some(TitlebarOptions { title: Some(name(folder)), ..Default::default() }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let folder = folder.cloned();
    gpui_kit::open_window(options, cx, move |window, cx| {
        theme::follow_system(window, cx);
        let view = cx.new(|cx| MainView::new(folder.as_ref(), window, cx));
        let content = view.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            content.upgrade().is_none_or(|view| closing::may_close(&view, window, cx))
        });
        view
    })
}
