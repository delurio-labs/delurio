//! The start window, F(desktop.folder.open): the folders opened before, grouped by their repository, and a button that
//! asks for another. Opening one runs nothing in it.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use delurio_desktop_source::{Kind, Place, Row};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, ClickEvent, Context, Entity, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, accesskit,
    base::{
        TestSupportExt as _,
        actions::{SelectDown, SelectFirst, SelectLast, SelectLeft, SelectRight, SelectUp},
    },
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        live_region::LiveRegion,
    },
    div,
    prelude::FluentBuilder as _,
    px, size,
};

use crate::{
    commands::{self, CloseWindow, GoToMenuBar, OpenFolder},
    folders,
    menu_bar::MenuBar,
    recents::{self, Known},
    settings, theme,
    window::{self, NAME},
    words::words,
};

/// The key context of the folders' tree.
const TREE: &str = "DelurioRecent";

/// What the start window says went wrong, until the person goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// F(desktop.folder.open) `gone`: a folder opened before is no longer there.
    Gone(PathBuf),
    /// F(desktop.folder.open) `cannotOpen`: a folder is not there, is none, or cannot be read.
    CannotOpen(PathBuf),
    /// The system gave no chooser or no window, in its own words.
    Failed(SharedString),
}

impl Notice {
    pub(crate) fn failed(error: &anyhow::Error) -> Self {
        Self::Failed(words!("Start.failed", error = format!("{error:#}")))
    }

    fn text(&self) -> SharedString {
        match self {
            Self::Gone(path) => words!("Start.gone", path = shown(path)),
            Self::CannotOpen(path) => words!("Start.cannotOpen", path = shown(path)),
            Self::Failed(text) => text.clone(),
        }
    }
}

/// Where the flow stands.
#[derive(PartialEq, Eq)]
enum Step {
    /// F(desktop.folder.open) `startWindow`.
    Waiting,
    /// F(desktop.folder.open) `choosing`.
    Choosing,
    /// F(desktop.folder.open) `reading`, and the folder's name.
    Reading(SharedString),
}

/// The start window's content.
pub struct StartView {
    menu_bar: Entity<MenuBar>,
    step: Step,
    notice: Option<Notice>,
    /// What a command that opens nothing came to.
    told: Option<SharedString>,
    /// The folders opened before.
    rows: Vec<Row>,
    /// The repositories whose folders are folded away.
    folded: BTreeSet<PathBuf>,
    /// The row Tab stops at: the last one the keyboard was on.
    current: Option<PathBuf>,
    /// What takes the focus on each row.
    handles: BTreeMap<PathBuf, FocusHandle>,
    title: FocusHandle,
    open_folder: FocusHandle,
    scroll: ScrollHandle,
    _recents: Subscription,
    _system_theme: Subscription,
}

/// A row that is not folded away, and its place in the tree.
struct Shown {
    row: Row,
    /// Whether it is folded, when there are folders under it.
    folded: Option<bool>,
    /// Counted from 0, as AccessKit does.
    position: usize,
    size: usize,
}

pub(crate) fn init(cx: &mut App) {
    let here = Some(TREE);
    cx.bind_keys([
        KeyBinding::new("up", SelectUp, here),
        KeyBinding::new("down", SelectDown, here),
        KeyBinding::new("left", SelectLeft, here),
        KeyBinding::new("right", SelectRight, here),
        KeyBinding::new("home", SelectFirst, here),
        KeyBinding::new("end", SelectLast, here),
    ]);
}

/// Opens the start window. [`folders::start`] is the way in: it knows whether there is one already.
pub(crate) fn open(notice: Option<Notice>, cx: &mut App) -> Task<anyhow::Result<(AnyWindowHandle, Entity<StartView>)>> {
    window::open_window(NAME.into(), size(px(840.), px(640.)), cx, |window, cx| {
        cx.new(|cx| StartView::new(notice, window, cx))
    })
}

impl StartView {
    fn new(notice: Option<Notice>, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let title = cx.focus_handle();
        title.focus(window, cx);
        let mut this = Self {
            menu_bar: cx.new(|cx| MenuBar::new(commands::start_menus, cx)),
            step: Step::Waiting,
            notice,
            told: None,
            rows: Vec::new(),
            folded: BTreeSet::new(),
            current: None,
            handles: BTreeMap::new(),
            title,
            open_folder: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            _recents: cx.observe_global::<Known>(Self::list),
            _system_theme: cx.observe_window_appearance(window, |_, window, cx| theme::follow_system(window, cx)),
        };
        this.list(cx);
        this
    }

    /// Lists the folders as they are known now.
    fn list(&mut self, cx: &mut Context<'_, Self>) {
        self.rows = recents::rows(cx);
        let mut before = std::mem::take(&mut self.handles);
        for Row { path, .. } in &self.rows {
            let handle = before.remove(path).unwrap_or_else(|| cx.focus_handle());
            self.handles.insert(path.clone(), handle);
        }
        self.current.take_if(|path| !self.handles.contains_key(path));
        cx.notify();
    }

    /// Says that a folder did not open.
    pub(crate) fn say(&mut self, notice: Notice, cx: &mut Context<'_, Self>) {
        self.notice = Some(notice);
        cx.notify();
    }

    /// Says what a command came to.
    pub(crate) fn tell(&mut self, text: SharedString, cx: &mut Context<'_, Self>) {
        self.told = Some(text);
        cx.notify();
    }

    fn is_busy(&self) -> bool {
        self.step != Step::Waiting
    }

    /// F(desktop.folder.open) `OPEN_FOLDER`.
    fn choose(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if self.is_busy() {
            return;
        }
        self.step = Step::Choosing;
        cx.notify();
        let asked = folders::ask(cx);
        cx.spawn_in(window, async move |view, cx| {
            let chosen = asked.await;
            // a window closed meanwhile opens nothing
            let _ = view.update_in(cx, |view, window, cx| {
                view.step = Step::Waiting;
                match chosen {
                    Ok(Some(path)) => view.read(path, false, window, cx),
                    Ok(None) => {}
                    Err(error) => view.say(Notice::failed(&error), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// F(desktop.folder.open) `reading`: reads the folder and opens its window, which closes this one.
    fn read(&mut self, path: PathBuf, is_recent: bool, window: &Window, cx: &mut Context<'_, Self>) {
        if self.is_busy() {
            return;
        }
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        self.step = Step::Reading(name.into());
        (self.notice, self.told) = (None, None);
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let asked = path.clone();
            let notice = match cx.background_spawn(async move { Place::of(&asked) }).await {
                Err(error) if is_recent && error.is_gone() => Some(Notice::Gone(path)),
                Err(_) => Some(Notice::CannotOpen(path)),
                // closed while it was read, this window opens nothing
                Ok(_) if view.upgrade().is_none() => None,
                Ok(place) => match cx.update(|_, cx| folders::open(place, cx)) {
                    Ok(opened) => opened.await.err().map(|error| Notice::failed(&error)),
                    Err(_) => None,
                },
            };
            let _ = view.update(cx, |view, cx| {
                view.step = Step::Waiting;
                view.notice = notice;
                cx.notify();
            });
        })
        .detach();
    }

    /// F(desktop.folder.open) `REMOVE_RECENT`: takes the folder that is gone off the list.
    fn remove(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.is_busy() {
            return;
        }
        let Some(Notice::Gone(path)) = self.notice.take() else { return };
        recents::remove(&path, cx);
        self.list(cx);
        // the button that had the keyboard is gone with the notice
        match self.rows.first().map(|row| row.path.clone()) {
            Some(first) => self.go_to(&first, window, cx),
            None => self.open_folder.focus(window, cx),
        }
    }

    /// The rows on the list, but those folded away.
    fn shown(&self) -> Vec<Shown> {
        let mut shown: Vec<Shown> = Vec::new();
        let mut rows = self.rows.iter().peekable();
        while let Some(row) = rows.next() {
            let mut under = Vec::new();
            while let Some(nested) = rows.next_if(|row| row.is_nested) {
                under.push(nested.clone());
            }
            let folded = (!under.is_empty()).then(|| self.folded.contains(&row.path));
            shown.push(Shown { row: row.clone(), folded, position: 0, size: 0 });
            if folded == Some(false) {
                let size = under.len();
                let under = under.into_iter().enumerate();
                shown.extend(under.map(|(position, row)| Shown { row, folded: None, position, size }));
            }
        }
        let size = shown.iter().filter(|one| !one.row.is_nested).count();
        for (position, one) in shown.iter_mut().filter(|one| !one.row.is_nested).enumerate() {
            (one.position, one.size) = (position, size);
        }
        shown
    }

    /// Moves the keyboard to a row, and the row into view.
    fn go_to(&mut self, path: &Path, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(handle) = self.handles.get(path) {
            handle.focus(window, cx);
            self.current = Some(path.to_owned());
            self.bring_into_view(path, cx);
        }
    }

    /// Scrolls the list until the folder's row is on screen. The keyboard stays where it is.
    fn bring_into_view(&mut self, path: &Path, cx: &mut Context<'_, Self>) {
        if let Some(at) = self.shown().iter().position(|one| one.row.path == path) {
            self.scroll.scroll_to_item(at);
            cx.notify();
        }
    }

    /// Moves the keyboard to the row that `to` picks, given the rows and the place of the one it is on.
    fn step_to(
        &mut self,
        to: impl FnOnce(&[Shown], usize) -> Option<usize>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let shown = self.shown();
        let at = shown.iter().position(|one| Some(&one.row.path) == self.current.as_ref()).unwrap_or(0);
        if let Some(next) = to(&shown, at).and_then(|at| shown.get(at)) {
            self.go_to(&next.row.path, window, cx);
        }
    }

    /// Folds a repository's folders away, or shows them.
    fn fold(&mut self, path: &Path, is_folded: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        if is_folded {
            self.folded.insert(path.to_owned());
        } else {
            self.folded.remove(path);
        }
        let is_shown = |current: &PathBuf| self.shown().iter().any(|one| one.row.path == *current);
        if self.current.as_ref().is_some_and(|current| !is_shown(current)) {
            let has_keyboard = self.handles.values().any(|handle| handle.is_focused(window));
            self.current = Some(path.to_owned());
            if has_keyboard {
                self.go_to(path, window, cx);
            }
        }
        cx.notify();
    }

    /// Right shows what is under the row, and then goes there.
    fn right(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.unfold_or(true, |_, at| Some(at + 1), window, cx);
    }

    /// Left folds what is under the row, or goes to the row it is under.
    fn left(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let parent = |shown: &[Shown], at: usize| {
            shown[at].row.is_nested.then(|| shown[..at].iter().rposition(|one| !one.row.is_nested))?
        };
        self.unfold_or(false, parent, window, cx);
    }

    fn unfold_or(
        &mut self,
        unfold: bool,
        or: impl FnOnce(&[Shown], usize) -> Option<usize>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let shown = self.shown();
        let Some(one) = shown.iter().find(|one| Some(&one.row.path) == self.current.as_ref()) else { return };
        match one.folded {
            Some(folded) if folded == unfold => self.fold(&one.row.path, !unfold, window, cx),
            // nothing is under it to go to
            None if unfold => {}
            _ => self.step_to(or, window, cx),
        }
    }

    fn row(&self, at: usize, one: Shown, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let Shown { row: Row { kind, path, is_nested }, folded, position, size } = one;
        let (Kind::Repository(name) | Kind::Worktree(name) | Kind::Loose(name)) = kind;
        let where_it_is = shown(&path);
        let is_busy = self.is_busy();
        // Tab stops at the row the keyboard was last on, or at the first
        let is_stop = self.current.as_ref().map_or(at == 0, |current| *current == path);
        let handle = self.handles.get(&path).map(|handle| handle.clone().tab_stop(is_stop));
        // what the row does, by its path
        let on = |act: fn(&mut Self, &Path, &mut Window, &mut Context<'_, Self>)| {
            let (view, path) = (cx.weak_entity(), path.clone());
            move |window: &mut Window, cx: &mut App| {
                // a row outlives its window's content by no frame
                let _ = view.update(cx, |view, cx| act(view, &path, window, cx));
            }
        };
        let (bring, unfold, fold) = (
            on(|view, path, _, cx| view.bring_into_view(path, cx)),
            on(|view, path, window, cx| view.fold(path, false, window, cx)),
            on(|view, path, window, cx| view.fold(path, true, window, cx)),
        );
        let (open, press, toggle) = (
            on(|view, path, window, cx| view.read(path.to_owned(), true, window, cx)),
            on(|view, path, window, cx| view.read(path.to_owned(), true, window, cx)),
            on(|view, path, window, cx| view.fold(path, !view.folded.contains(path), window, cx)),
        );

        div()
            .id(SharedString::from(path.to_string_lossy().into_owned()))
            .role(Role::TreeItem)
            .aria_label(format!("{name}, {where_it_is}"))
            .aria_level(if is_nested { 2 } else { 1 })
            .aria_position_in_set(position)
            .aria_size_of_set(size)
            .test_support()
            .when_some(folded, |this, folded| {
                let this = this.aria_expanded(!folded);
                if folded {
                    this.on_a11y_action(accesskit::Action::Expand, move |_, window, cx| unfold(window, cx))
                } else {
                    this.on_a11y_action(accesskit::Action::Collapse, move |_, window, cx| fold(window, cx))
                }
            })
            // it may be scrolled out of sight, and nobody should have to look for it
            .on_a11y_action(accesskit::Action::ScrollIntoView, move |_, window, cx| bring(window, cx))
            .when_some(handle, |this, handle| this.track_focus(&handle))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .pr_2()
            .py_1()
            .pl(px(if is_nested { 32. } else { 8. }))
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().transparent)
            .focus(|style| style.border_color(cx.theme().ring))
            .when(!is_busy, |this| {
                this.hover(|style| style.bg(cx.theme().accent))
                    .on_click(move |_, window, cx| open(window, cx))
                    // GPUI would click where the row was drawn, and out of sight that is on something else
                    .on_a11y_action(accesskit::Action::Click, move |_, window, cx| press(window, cx))
            })
            .child(div().id("fold").flex_none().size_4().when_some(folded, |this, folded| {
                this.child(Icon::new(if folded { IconName::ChevronRight } else { IconName::ChevronDown }).small())
                    .on_click(move |_: &ClickEvent, window, cx| {
                        // the row under it opens its folder
                        cx.stop_propagation();
                        toggle(window, cx);
                    })
            }))
            .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(name))
            .child(div().min_w(px(0.)).truncate().text_sm().text_color(cx.theme().muted_foreground).child(where_it_is))
    }

    /// The folders opened before. Every row is drawn, on screen or not, and so every one is in the accessibility tree.
    fn tree(&self, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let rows = self.shown().into_iter().enumerate().map(|(at, one)| self.row(at, one, cx)).collect::<Vec<_>>();
        div()
            .id("recent")
            .role(Role::Tree)
            .aria_label(words!("Recent.title"))
            .test_support()
            .key_context(TREE)
            .on_action(cx.listener(|this, _: &SelectUp, window, cx| {
                this.step_to(|_, at| at.checked_sub(1), window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectDown, window, cx| this.step_to(|_, at| Some(at + 1), window, cx)))
            .on_action(cx.listener(|this, _: &SelectFirst, window, cx| this.step_to(|_, _| Some(0), window, cx)))
            .on_action(cx.listener(|this, _: &SelectLast, window, cx| {
                this.step_to(|shown, _| shown.len().checked_sub(1), window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectRight, window, cx| this.right(window, cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, window, cx| this.left(window, cx)))
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .children(rows)
    }

    fn notice(&self, notice: &Notice, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let text = notice.text();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .text_sm()
            .child(
                div()
                    .id("notice")
                    .role(Role::Alert)
                    .aria_label(text.clone())
                    .test_support()
                    .flex_1()
                    .min_w(px(0.))
                    .text_color(cx.theme().danger)
                    .child(text),
            )
            .when(matches!(notice, Notice::Gone(_)), |this| {
                this.child(
                    Button::new("remove")
                        .label(words!("Start.removeRecent"))
                        .disabled(self.is_busy())
                        .on_click(cx.listener(|this, _, window, cx| this.remove(window, cx))),
                )
            })
    }
}

impl Render for StartView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        // a click or a screen reader moves the keyboard by itself, and that draws the window again
        let focused = self.handles.iter().find(|(_, handle)| handle.is_focused(window)).map(|(path, _)| path.clone());
        if focused.is_some() && focused != self.current {
            self.current = focused;
        }

        let heading = |id: &'static str, level: usize, text: SharedString| {
            div()
                .id(id)
                .role(Role::Heading)
                .aria_level(level)
                .aria_label(text.clone())
                .test_support()
                .flex_none()
                .child(text)
        };
        let text = |id: &'static str, text: SharedString| {
            let text = div().id(id).role(Role::Label).aria_label(text.clone()).test_support().flex_none().child(text);
            text.text_sm().text_color(cx.theme().muted_foreground)
        };
        // what is wrong with the settings file is said for as long as it is
        let status = settings::said(cx).into_iter().chain(self.told.clone()).collect::<Vec<_>>();
        let status = (!status.is_empty()).then(|| SharedString::from(status.join(" ")));
        let reading = match &self.step {
            Step::Reading(name) => Some(LiveRegion::new("reading", words!("Start.reading", folder = name))),
            _ => None,
        };

        div()
            .id("main")
            .role(Role::Main)
            .aria_label(NAME)
            .test_support()
            .key_context(commands::CONTEXT)
            .on_action(cx.listener(|this, _: &OpenFolder, window, cx| this.choose(window, cx)))
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(cx.listener(|this, _: &GoToMenuBar, window, cx| {
                this.menu_bar.update(cx, |menu_bar, cx| menu_bar.enter(window, cx));
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            // a Mac has them in its own bar
            .children((!cfg!(target_os = "macos")).then(|| self.menu_bar.clone()))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .max_w(px(720.))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_6()
                    .child(
                        heading("title", 1, words!("Start.title"))
                            .track_focus(&self.title)
                            .text_2xl()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(text("intro", words!("Start.intro")))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                Button::new("open-folder")
                                    .label(words!("Start.openFolder"))
                                    .primary()
                                    .track_focus(&self.open_folder)
                                    .disabled(self.is_busy())
                                    .on_click(cx.listener(|this, _, window, cx| this.choose(window, cx))),
                            )
                            .children(reading.map(|it| it.text_sm().text_color(cx.theme().muted_foreground))),
                    )
                    .children(self.notice.as_ref().map(|notice| self.notice(notice, cx)))
                    .children(status.map(|text| {
                        LiveRegion::new("status", text).flex_none().text_sm().text_color(cx.theme().muted_foreground)
                    }))
                    .map(|this| {
                        if self.rows.is_empty() {
                            this.child(text("no-recent", words!("Recent.none")))
                        } else {
                            this.child(
                                heading("recent-title", 2, words!("Recent.title"))
                                    .mt_3()
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(self.tree(cx))
                        }
                    }),
            )
    }
}

/// A path as people write it, the home folder short.
pub(crate) fn shown(path: &Path) -> String {
    match std::env::home_dir().filter(|_| !cfg!(windows)) {
        Some(home) => under_home(path, &home),
        None => path.display().to_string(),
    }
}

fn under_home(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        // a home that is the root shortens nothing
        Ok(rest) if home.parent().is_some() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn a_path_in_the_home_folder_is_short() {
        for (path, home, short) in [
            ("/home/a/projects/shop", "/home/a", "~/projects/shop"),
            ("/home/a", "/home/a", "~"),
            ("/home/ab/shop", "/home/a", "/home/ab/shop"),
            ("/shop", "/", "/shop"),
        ] {
            assert_eq!(under_home(Path::new(path), Path::new(home)), short, "{path}");
        }
    }
}
