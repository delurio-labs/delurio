//! What the window's docks hold: the side panels, and a tab for each open file.

use std::{cell::RefCell, ops::Range, rc::Rc, time::SystemTime};

use delurio_desktop_source::{File, ReadOnly};
use gpui_kit::{
    A11ySubtreeBuilder, AnyElement, App, AppContext as _, Context, Empty, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyBinding, KeyDownEvent, List, ListAlignment, ListState, ParentElement as _,
    Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, accesskit,
    base::{
        RoleOverride, TestSupportExt as _,
        actions::{Confirm, SelectDown, SelectFirst, SelectLast, SelectLeft, SelectRight, SelectUp},
        dock::{DockPlacement, Panel, PanelEvent},
        input::{Copy, Cut, Diagnostic, GoToDefinition, Paste, RopeExt as _, SelectAll, ShowHover},
    },
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        input::{Editor, EditorState, InputEvent, Rope},
        live_region::LiveRegion,
        native_menu::NativeMenu,
    },
    div, list,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    design_view::DesignView,
    graph_view::GraphView,
    history::Edit,
    language::Found,
    lines::Lines,
    listed::{self, Listed},
    places,
    rows::{self, Branch, Row},
    tongue,
    views::{Drawing, View},
    words::words,
};

/// A side panel of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The folder's files.
    Files,
    /// The outline of the file in front.
    Outline,
    /// Where the name at the caret is used.
    References,
    /// The findings.
    Problems,
}

impl Side {
    /// Every side panel, in the order [`crate::commands::NextPart`] visits them.
    pub const ALL: [Self; 4] = [Self::Files, Self::Outline, Self::References, Self::Problems];

    /// The panel's name: its heading, and what a screen reader calls it.
    #[must_use]
    pub fn name(self) -> SharedString {
        match self {
            Self::Files => words!("Files.name"),
            Self::Outline => words!("Outline.title"),
            Self::References => words!("References.title"),
            Self::Problems => words!("Problems.title"),
        }
    }

    /// What the dock and the drawn elements know it by, in any language.
    fn id(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Outline => "Outline",
            Self::References => "References",
            Self::Problems => "Problems",
        }
    }

    pub(crate) fn placement(self) -> DockPlacement {
        match self {
            Self::Files => DockPlacement::Left,
            Self::Outline | Self::References => DockPlacement::Right,
            Self::Problems => DockPlacement::Bottom,
        }
    }

    /// The role of the panel's list.
    fn role(self) -> Role {
        match self {
            Self::Files => Role::Tree,
            Self::Outline | Self::References | Self::Problems => Role::ListBox,
        }
    }

    /// What it says before anything is listed in it.
    pub(crate) fn empty(self) -> SharedString {
        match self {
            Self::Files => words!("Files.reading"),
            Self::Outline => words!("Files.none"),
            Self::References => words!("References.hint"),
            Self::Problems => words!("Problems.notChecked"),
        }
    }
}

/// The key context of a side panel's rows.
const LIST: &str = "DelurioRows";

pub(crate) fn init(cx: &mut App) {
    let here = Some(LIST);
    cx.bind_keys([
        KeyBinding::new("up", SelectUp, here),
        KeyBinding::new("down", SelectDown, here),
        KeyBinding::new("left", SelectLeft, here),
        KeyBinding::new("right", SelectRight, here),
        KeyBinding::new("home", SelectFirst, here),
        KeyBinding::new("end", SelectLast, here),
        KeyBinding::new("enter", Confirm { secondary: false }, here),
        KeyBinding::new("space", Confirm { secondary: false }, here),
    ]);
}

/// A side panel: a region with its heading and its list.
pub(crate) struct SidePanel {
    side: Side,
    shown: bool,
    /// The dock's frame around the panel, no stop of Tab's. The dock tracks what [`Focusable`] gives it ahead of all
    /// that it draws: were that the list, Shift-Tab would stay on it, and in a file Tab would pass the tabs by.
    frame: FocusHandle,
    /// The one stop of Tab's in the panel. In the accessibility tree the keyboard is on `current`, or on the list
    /// while it has no row.
    list: FocusHandle,
    rows: Rc<Vec<Row>>,
    /// That row, by its place in `rows`.
    current: usize,
    /// What the list says while it has no row.
    empty: SharedString,
    /// What is said over the rows.
    note: Option<SharedString>,
    /// What changed about what gives the rows, until the next edit. A screen reader says it as it comes.
    news: Option<SharedString>,
    scroll: ListState,
    /// The rows as the accessibility tree has them, while a screen reader or an agent reads that.
    listed: Rc<RefCell<Listed>>,
    _framed: Subscription,
}

/// The person chose a row: the file, and the place in it to go to when the row is of one.
pub(crate) struct Chosen(pub(crate) SharedString, pub(crate) Option<lsp_types::Range>);

impl EventEmitter<Chosen> for SidePanel {}

/// The person opened or closed a folder of the tree: its path.
pub(crate) struct Folded(pub(crate) SharedString);

impl EventEmitter<Folded> for SidePanel {}

impl SidePanel {
    pub(crate) fn new(side: Side, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let frame = cx.focus_handle();
        let framed = cx.on_focus(&frame, window, |this, window, cx| this.list.focus(window, cx));
        Self {
            side,
            shown: true,
            frame,
            list: cx.focus_handle().tab_stop(true),
            rows: Rc::default(),
            current: 0,
            empty: side.empty(),
            note: None,
            news: None,
            // a little more than what is on screen, so that the next row's height is known
            scroll: ListState::new(0, ListAlignment::Top, px(200.)),
            listed: Rc::default(),
            _framed: framed,
        }
    }

    /// What takes the keyboard in the panel: its list.
    pub(crate) fn content(&self) -> FocusHandle {
        self.list.clone()
    }

    pub(crate) fn side(&self) -> Side {
        self.side
    }

    pub(crate) fn is_shown(&self) -> bool {
        self.shown
    }

    pub(crate) fn set_shown(&mut self, shown: bool, cx: &mut Context<'_, Self>) {
        self.shown = shown;
        cx.notify();
    }

    pub(crate) fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Lists these rows, or says `empty` when there are none. The keyboard stays on the row it is on.
    pub(crate) fn list(&mut self, rows: Vec<Row>, empty: impl Into<SharedString>, cx: &mut Context<'_, Self>) {
        let empty = empty.into();
        if *self.rows != rows || self.empty != empty {
            self.current = rows::stay(&self.rows, self.current, &rows);
            listed::follow(&self.scroll, &self.rows, &rows);
            (self.rows, self.empty) = (Rc::new(rows), empty);
            cx.notify();
        }
    }

    /// Moves to the first row, for a list of something else than before.
    pub(crate) fn go_to_first(&mut self, cx: &mut Context<'_, Self>) {
        self.go_to(0, cx);
    }

    pub(crate) fn set_note(&mut self, note: Option<SharedString>, cx: &mut Context<'_, Self>) {
        if self.note != note {
            self.note = note;
            cx.notify();
        }
    }

    pub(crate) fn set_news(&mut self, news: Option<SharedString>, cx: &mut Context<'_, Self>) {
        if self.news != news {
            self.news = news;
            cx.notify();
        }
    }

    /// Makes this row the one the keyboard is on, when it is in the list, and brings it into view.
    fn go_to(&mut self, at: usize, cx: &mut Context<'_, Self>) {
        if at < self.rows.len() {
            self.current = at;
            listed::reveal(&self.scroll, at);
            cx.notify();
        }
    }

    /// The person chose this row.
    fn choose(&mut self, at: usize, cx: &mut Context<'_, Self>) {
        self.go_to(at, cx);
        let Some(row) = self.rows.get(at) else { return };
        match row.is_open() {
            Some(is_open) => self.fold(at, is_open, cx),
            None => cx.emit(Chosen(row.path.clone(), row.branch.is_none().then_some(row.range))),
        }
    }

    /// Closes a folder's row, or opens it. The keyboard goes to it from a row that goes away.
    fn fold(&mut self, at: usize, is_folded: bool, cx: &mut Context<'_, Self>) {
        let Some(row) = self.rows.get(at).filter(|row| row.is_open() == Some(is_folded)) else { return };
        let folder = row.path.clone();
        if is_folded && (at..self.end_of(at)).contains(&self.current) {
            self.go_to(at, cx);
        }
        cx.emit(Folded(folder));
    }

    /// The end of the rows inside a row.
    fn end_of(&self, at: usize) -> usize {
        let under = self.rows[at + 1..].iter().take_while(|row| row.depth > self.rows[at].depth);
        at + 1 + under.count()
    }

    /// Right opens a closed folder, and goes into an open one.
    fn right(&mut self, cx: &mut Context<'_, Self>) {
        match self.rows.get(self.current).and_then(Row::is_open) {
            Some(false) => self.fold(self.current, false, cx),
            Some(true) => self.go_to(self.current + 1, cx),
            None => {}
        }
    }

    /// Left closes an open folder, and goes from any other row of the tree to the folder it is in.
    fn left(&mut self, cx: &mut Context<'_, Self>) {
        let Some(row) = self.rows.get(self.current).filter(|row| row.branch.is_some()) else { return };
        if row.is_open() == Some(true) {
            self.fold(self.current, true, cx);
        } else if let Some(folder) = self.rows[..self.current].iter().rposition(|above| above.depth < row.depth) {
            self.go_to(folder, cx);
        }
    }

    /// A row as it is drawn. Its node in the accessibility tree is [`Listed`]'s.
    fn row(&self, at: usize, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let Some(row) = self.rows.get(at) else { return Empty.into_any_element() };
        let has_keyboard = at == self.current && self.list.is_focused(window);
        div()
            .id(("row", at))
            .test_support()
            .w_full()
            .pr_2()
            .py(px(1.))
            .pl(px(8. + 12. * f32::from(u8::try_from(row.depth).unwrap_or(u8::MAX))))
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(if has_keyboard { cx.theme().ring } else { cx.theme().transparent })
            .hover(|style| style.bg(cx.theme().accent))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(at, cx)))
            .map(|this| match &row.branch {
                None => this.child(row.words.clone()),
                Some(branch) => this.flex().items_center().gap_1().children(drawn(branch, cx)),
            })
            .into_any_element()
    }

    /// The rows, those on screen drawn and every one in the accessibility tree.
    fn drawn_rows(&self, cx: &Context<'_, Self>) -> List {
        let row = cx.processor(|this, at, window, cx| this.row(at, window, cx));
        list(self.scroll.clone(), row).size_full().px_1().py_1()
    }

    /// Puts the rows under the list's node, and answers what is asked of one.
    fn tree_rows(&self, window: &Window, cx: &Context<'_, Self>) -> impl FnOnce(&mut A11ySubtreeBuilder<'_>) + use<> {
        let (listed, rows, current) = (self.listed.clone(), self.rows.clone(), self.current);
        let (state, scale, view) = (self.scroll.clone(), window.scale_factor(), cx.weak_entity());
        move |builder| {
            listed.borrow_mut().push(&rows, current, Some(current), &state, scale, builder);
            let mut on = |action, act: fn(&mut Self, usize, &mut Window, &mut Context<'_, Self>)| {
                let view = view.clone();
                builder.on_child_action(action, move |node, _, window, cx| {
                    // a row outlives its panel by no frame
                    let _ = view.update(cx, |this, cx| {
                        let at = this.listed.borrow().row_of(node);
                        if let Some(at) = at {
                            act(this, at, window, cx);
                        }
                    });
                });
            };
            on(accesskit::Action::Click, |this, at, _, cx| this.choose(at, cx));
            on(accesskit::Action::Focus, |this, at, window, cx| {
                this.go_to(at, cx);
                this.list.focus(window, cx);
            });
            on(accesskit::Action::Expand, |this, at, _, cx| this.fold(at, false, cx));
            on(accesskit::Action::Collapse, |this, at, _, cx| this.fold(at, true, cx));
            // it may be scrolled out of sight, and nobody should have to look for it
            on(accesskit::Action::ScrollIntoView, |this, at, _, cx| {
                listed::reveal(&this.scroll, at);
                cx.notify();
            });
        }
    }
}

impl EventEmitter<PanelEvent> for SidePanel {}

impl Focusable for SidePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.frame.clone()
    }
}

impl Panel for SidePanel {
    fn panel_name(&self) -> &'static str {
        self.side.id()
    }

    fn visible(&self, _: &App) -> bool {
        self.shown
    }
}

impl Render for SidePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let name = self.side.name();
        if !window.is_a11y_active() {
            self.listed.take();
        }
        div()
            .id(self.side.id())
            .role(Role::Region)
            .aria_label(name.clone())
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .child(
                div()
                    .id("heading")
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(name.clone())
                    .test_support()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(name.clone()),
            )
            .children(self.news.clone().map(|news| {
                let words = LiveRegion::new("news", news).flex_none().px_3().pb_2().text_sm();
                words.text_color(cx.theme().muted_foreground)
            }))
            .children(self.note.clone().map(|note| {
                let drawn = div().id("note").role(Role::Label).aria_value(note.clone()).test_support();
                drawn.flex_none().px_3().pb_2().text_sm().text_color(cx.theme().muted_foreground).child(note)
            }))
            .child(
                div()
                    .id("list")
                    .role(self.side.role())
                    .aria_label(name)
                    .test_support()
                    .key_context(LIST)
                    .on_action(cx.listener(|this, _: &Confirm, _, cx| this.choose(this.current, cx)))
                    .on_action(cx.listener(|this, _: &SelectUp, _, cx| {
                        this.go_to(this.current.saturating_sub(1), cx);
                    }))
                    .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.go_to(this.current + 1, cx)))
                    .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.left(cx)))
                    .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.right(cx)))
                    .on_action(cx.listener(|this, _: &SelectFirst, _, cx| this.go_to(0, cx)))
                    .on_action(cx.listener(|this, _: &SelectLast, _, cx| {
                        this.go_to(this.rows.len().saturating_sub(1), cx);
                    }))
                    .track_focus(&self.list)
                    .flex_1()
                    .min_h(px(0.))
                    // clear of the line between two docks, which would cover the focus ring
                    .m_px()
                    .border_1()
                    .border_color(cx.theme().transparent)
                    .text_sm()
                    .map(|this| {
                        if !self.rows.is_empty() {
                            return this
                                // in a tree each row says how many it is among
                                .when(self.side.role() == Role::ListBox, |this| this.aria_size_of_set(self.rows.len()))
                                .a11y_synthetic_children(self.tree_rows(window, cx))
                                .child(self.drawn_rows(cx));
                        }
                        // the list holds no row to read, so what it says instead goes with its name
                        this.aria_description(self.empty.clone())
                            .focus(|style| style.border_color(cx.theme().ring))
                            .px_3()
                            .py_1()
                            .text_color(cx.theme().muted_foreground)
                            .child(self.empty.clone())
                    }),
            )
    }
}

/// A row of a tree as it is drawn: whether it is open, when it is a folder, and its name with its marks after it, or
/// under it where the panel is too narrow for both.
fn drawn(branch: &Branch, cx: &App) -> [AnyElement; 2] {
    let chevron = |is_open| Icon::new(if is_open { IconName::ChevronDown } else { IconName::ChevronRight }).small();
    let marks = (!branch.marks.is_empty()).then(|| {
        let marks = div().max_w_full().text_xs().text_color(cx.theme().muted_foreground);
        marks.child(branch.marks.clone())
    });
    let words = div().flex_1().min_w(px(0.)).flex().flex_wrap().items_center().gap_x_1();
    [
        div().flex_none().size_4().children(branch.is_open.map(chevron)).into_any_element(),
        words.child(div().max_w_full().child(branch.name.clone())).children(marks).into_any_element(),
    ]
}

/// An open file: its tab, and its text.
pub struct FilePanel {
    path: SharedString,
    /// The dock's frame around the panel, its tabs included; see [`SidePanel::frame`].
    frame: FocusHandle,
    editor: Entity<EditorState>,
    /// Its text as the accessibility tree has it, while a screen reader or an agent reads that.
    lines: Rc<RefCell<Lines>>,
    /// The file as the person last knew it on disk: what a save writes over.
    disk: File,
    /// Its text, as the editor holds one.
    saved: Rope,
    /// The text the window's history has of it.
    known: Rope,
    /// What is on disk instead, until the person says which text to keep.
    changed: Option<File>,
    /// The question about that, and its first button.
    question: (FocusHandle, FocusHandle),
    /// What the journal was last given: the file as known, and the text.
    kept: Option<(File, Rope)>,
    saving: bool,
    /// Moves with every save's start and end: what was read of the disk before is then out of date.
    turn: u32,
    /// The language it is in.
    tongue: SharedString,
    /// What was found in it, from its top.
    found: Vec<Found>,
    /// What was found on the caret's line, and that in words. A screen reader says the words whenever they change, so
    /// they stay while only an age grows.
    here: (Vec<Found>, SharedString),
    /// The question about the caret's place that a key or a menu asked, and has no answer yet.
    asked: Option<Asked>,
    /// The answer, until the caret moves.
    told: Option<(usize, Told)>,
    /// The caret as last looked at.
    caret: usize,
    /// Whether the caret's line is to be in sight once what is said under the text has taken its room.
    keeps_caret: bool,
    /// What is shown in it.
    view: View,
    /// None until it is first shown.
    graph: Option<Entity<GraphView>>,
    /// The same.
    design: Option<Entity<DesignView>>,
    _framed: Subscription,
    _edited: Subscription,
    _moved: Subscription,
}

/// What the journal does not know of a file yet.
pub(crate) enum Unkept {
    /// Its edits: the file as known on disk, and the text.
    Edits(File, SharedString),
    NoEdits,
}

/// What the person asks of the place the caret is on. The mouse asks too, and gets its answer without a word.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    WhatItIs,
    WhereItIsGiven,
}

/// An answer in words.
enum Told {
    /// The editor's popover shows it, and only a screen reader needs to be told.
    Shown(SharedString),
    /// Nothing else shows it.
    Here(SharedString),
}

/// What the person did to a file's text.
pub(crate) enum Did {
    Edited,
    /// They tried to, and the file is read-only.
    Refused,
    /// They saved it.
    Saved,
    /// Nothing: it was read again from the disk. The text before.
    Replaced(Rope),
}

impl EventEmitter<Did> for FilePanel {}

/// What came of a look at a file's disk, for the window to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum News {
    /// It changed there, and was read again.
    Reloaded,
    /// It was deleted there, and its text is all there is.
    Deleted,
    /// It was deleted, and is there again as it was.
    Back,
}

impl FilePanel {
    pub(crate) fn new(path: SharedString, file: File, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let frame = cx.focus_handle();
        let framed = cx.on_focus(&frame, window, |this, window, cx| this.content(cx).focus(window, cx));
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("yaml") // JSON is YAML too
                .line_number(true)
                // the released gpui-kit's fold buttons have no name for a screen reader
                .folding(false)
                .default_value(file.text().to_owned())
        });
        let edited = cx.subscribe_in(&editor, window, |this, _, event: &InputEvent, window, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            if this.is_locked(cx) {
                // the editor refuses what a person types; whatever got past it is undone here
                let text = this.disk.text().to_owned();
                this.show(text, window, cx);
                cx.emit(Did::Refused);
            } else {
                this.mark_found(cx);
                cx.emit(Did::Edited);
            }
        });
        let moved = cx.observe(&editor, |this, _, cx| this.read_line(cx));
        editor.update(cx, |editor, cx| editor.set_readonly(file.read_only().is_some(), cx));
        let saved = editor.read(cx).text().clone();
        let tongue = tongue::of_file(&path, file.text());
        Self {
            path,
            frame,
            editor,
            lines: Rc::default(),
            disk: file,
            known: saved.clone(),
            saved,
            changed: None,
            question: (cx.focus_handle(), cx.focus_handle()),
            kept: None,
            saving: false,
            turn: 0,
            tongue,
            found: Vec::new(),
            here: (Vec::new(), SharedString::default()),
            asked: None,
            told: None,
            caret: 0,
            keeps_caret: false,
            view: View::Text,
            graph: None,
            design: None,
            _framed: framed,
            _edited: edited,
            _moved: moved,
        }
    }

    pub(crate) fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// Selects a range the language server gave, and brings it into view.
    pub(crate) fn go_to(&mut self, range: lsp_types::Range, cx: &mut Context<'_, Self>) {
        self.editor.update(cx, |editor, cx| {
            let bytes = places::bytes_of(editor.text(), range);
            editor.set_selected_range(bytes, cx);
        });
    }

    /// What the person did to the text since this was last asked: the text before, the one now, and whether an input
    /// method is still at it.
    pub(crate) fn take_edit(&mut self, cx: &App) -> Option<(Rope, Rope, bool)> {
        let editor = self.editor.read(cx);
        if *editor.text() == self.known {
            return None;
        }
        let now = editor.text().clone();
        Some((std::mem::replace(&mut self.known, now.clone()), now, editor.is_composing()))
    }

    /// Makes an edit that is not typed: a rename, or a step of the history. The caret goes to the end of what changed,
    /// or with `is_still` stays by the words it is at.
    pub(crate) fn make(&mut self, edit: &Edit, is_still: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.editor.update(cx, |editor, cx| {
            let (text, scrolled) = (editor.text().clone(), editor.scroll_offset());
            let caret = match edit.patches.first() {
                Some(patch) if !is_still => patch.after.end,
                _ => edit.moved(&(editor.cursor()..editor.cursor())).end,
            };
            // from the end, so that the places before stay as they are
            let changes = edit.patches.iter().rev().map(|patch| lsp_types::TextEdit {
                range: places::for_editor(&text, &patch.before),
                new_text: edit.after.slice(patch.after.clone()).to_string(),
            });
            editor.apply_lsp_edits(&changes.collect(), window, cx);
            editor.set_selected_range(caret..caret, cx);
            if is_still {
                editor.set_scroll_offset(scrolled, cx);
            }
            self.known = editor.text().clone();
        });
        debug_assert!(self.known == edit.after, "the edit is of another text");
    }

    /// Why nothing can be written in it now.
    pub(crate) fn why_locked(&self, cx: &App) -> Option<SharedString> {
        let why = self.disk.read_only().filter(|_| self.is_locked(cx))?;
        Some(why_read_only(&self.path, why))
    }

    /// The language it is in.
    pub(crate) fn tongue(&self) -> &SharedString {
        &self.tongue
    }

    /// Shows what was found in the file.
    pub(crate) fn set_found(&mut self, found: &[Found], cx: &mut Context<'_, Self>) {
        found.clone_into(&mut self.found);
        self.mark_found(cx);
        self.read_line(cx);
    }

    /// What is marked in the text: the bytes each finding is on, and its words.
    #[must_use]
    pub fn marks(&self, cx: &mut App) -> Vec<(Range<usize>, String)> {
        let now = SystemTime::now();
        let places: Vec<_> = self.editor.update(cx, |editor, _| {
            editor.diagnostics_mut().into_iter().flat_map(|shown| shown.iter().map(|mark| mark.range.clone())).collect()
        });
        places.into_iter().zip(self.found.iter().map(|found| found.words(now))).collect()
    }

    /// Takes the server's words for the name at the caret, or that it has none.
    pub(crate) fn described(&mut self, words: Option<&str>, cx: &mut Context<'_, Self>) {
        self.tell(Asked::WhatItIs, cx, || match words {
            Some(words) => Told::Shown(spoken(words).into()),
            None => Told::Here(words!("Editor.nothingKnown")),
        });
    }

    /// Takes how many places the name at the caret is given in. The editor goes to the first.
    pub(crate) fn found_definitions(&mut self, count: usize, cx: &mut Context<'_, Self>) {
        if count == 0 {
            self.tell(Asked::WhereItIsGiven, cx, || Told::Here(words!("Editor.givenNowhere")));
        }
    }

    /// Takes the names offered at the caret. A screen reader is told of the first ones; the keyboard stays in the text.
    pub(crate) fn offered(&mut self, names: &[&str], cx: &mut Context<'_, Self>) {
        const SAID: usize = 5;
        if names.is_empty() {
            return;
        }
        let first = names[..names.len().min(SAID)].join(", ");
        let words = words!("Editor.offered", count = names.len(), names = first);
        self.told = Some((self.editor.read(cx).cursor(), Told::Shown(words)));
        cx.notify();
    }

    fn tell(&mut self, answered: Asked, cx: &mut Context<'_, Self>, words: impl FnOnce() -> Told) {
        if self.asked.take_if(|asked| *asked == answered).is_some() {
            let caret = self.editor.read(cx).cursor();
            self.told = Some((caret, words()));
            self.keeps_caret |= self.is_on_screen(self.editor.read(cx).text().offset_to_point(caret).row, cx);
            cx.notify();
        }
    }

    /// Marks what was found where it is. The editor lets go of its marks with every change of the text.
    fn mark_found(&mut self, cx: &mut Context<'_, Self>) {
        self.tongue = tongue::of_file(&self.path, &self.text(cx));
        let now = SystemTime::now();
        self.editor.update(cx, |editor, cx| {
            let text = editor.text().clone();
            let marks = self.found.iter().map(|found| {
                let bytes = places::visible(&text, places::bytes_of(&text, found.range));
                let range = places::for_editor(&text, &bytes);
                Diagnostic::new(range.start..range.end, plain(&found.words(now)))
                    .with_severity(found.severity)
                    .with_code(found.rule.clone())
            });
            let marks: Vec<_> = marks.collect();
            if let Some(shown) = editor.diagnostics_mut() {
                shown.clear();
                shown.extend(marks);
            }
            cx.notify();
        });
    }

    /// Says what was found on the line the caret is on, when that is not what was said last.
    fn read_line(&mut self, cx: &mut Context<'_, Self>) {
        let editor = self.editor.read(cx);
        let caret = editor.cursor();
        let row = editor.text().offset_to_point(caret).row;
        let has_moved = std::mem::replace(&mut self.caret, caret) != caret;
        if self.told.take_if(|(at, _)| *at != caret).is_some() {
            cx.notify();
        }
        let is_here = |found: &&Found| (found.range.start.line as usize..=found.range.end.line as usize).contains(&row);
        let here: Vec<_> = self.found.iter().filter(is_here).cloned().collect();
        if here != self.here.0 {
            let now = SystemTime::now();
            let words: Vec<_> = here.iter().map(|found| found.words(now)).collect();
            self.here = (here, words.join("\n").into());
            // one who scrolled away from the caret stays where they are
            self.keeps_caret |= has_moved || self.is_on_screen(row, cx);
            cx.notify();
        }
    }

    /// Brings the caret's line back into view when what is said under the text took its place.
    fn show_caret(&mut self, cx: &mut Context<'_, Self>) {
        let editor = self.editor.read(cx);
        let caret = editor.cursor();
        if !self.is_on_screen(editor.text().offset_to_point(caret).row, cx) {
            self.editor.update(cx, |editor, cx| editor.reveal_offset(caret, cx));
        }
    }

    /// What takes the keyboard in the panel: its text, or what is shown in its place.
    pub(crate) fn content(&self, cx: &App) -> FocusHandle {
        match self.view {
            View::Graph => self.graph.as_ref().map(|graph| graph.focus_handle(cx)),
            View::Design => self.design.as_ref().map(|design| design.focus_handle(cx)),
            View::Text => None,
        }
        .unwrap_or_else(|| self.editor.focus_handle(cx))
    }

    /// Shows the file as its text, or the flow it is of as a graph or as its screens.
    /// Gives the view of the flow when it was not there before.
    pub(crate) fn show_view(&mut self, view: View, cx: &mut Context<'_, Self>) -> Option<Drawing> {
        if self.view == view {
            return None;
        }
        self.view = view;
        cx.notify();
        match view {
            // what was chosen in the graph is where the caret is now
            View::Text => self.keeps_caret = true,
            View::Graph if self.graph.is_none() => {
                self.graph = Some(cx.new(GraphView::new));
                return self.drawing();
            }
            View::Design if self.design.is_none() => {
                self.design = Some(cx.new(DesignView::new));
                return self.drawing();
            }
            View::Graph | View::Design => {}
        }
        None
    }

    /// The view of the flow that is shown in the text's place.
    pub(crate) fn drawing(&self) -> Option<Drawing> {
        match self.view {
            View::Text => None,
            View::Graph => self.graph.clone().map(Drawing::Graph),
            View::Design => self.design.clone().map(Drawing::Design),
        }
    }

    /// The graph of the flow the file is of, once it was asked to be shown.
    #[must_use]
    pub fn graph(&self) -> Option<&Entity<GraphView>> {
        self.graph.as_ref()
    }

    /// The file's path in its folder, `/` between its parts.
    #[must_use]
    pub fn path(&self) -> &SharedString {
        &self.path
    }

    /// The text as it is now, edits included.
    #[must_use]
    pub fn text(&self, cx: &App) -> SharedString {
        self.editor.read(cx).value()
    }

    /// The byte the caret is before.
    #[must_use]
    pub fn caret(&self, cx: &App) -> usize {
        self.editor.read(cx).cursor()
    }

    /// The words selected in it.
    #[must_use]
    pub fn selected(&self, cx: &App) -> SharedString {
        let editor = self.editor.read(cx);
        editor.text().slice(editor.selected_range()).to_string().into()
    }

    /// Whether the text is not the one on disk, as far as this app knows. An edit undone leaves none.
    #[must_use]
    pub fn is_edited(&self, cx: &App) -> bool {
        !self.disk.is_on_disk() || self.has_edits(cx)
    }

    /// Whether the person changed the text.
    fn has_edits(&self, cx: &App) -> bool {
        *self.editor.read(cx).text() != self.saved
    }

    /// Whether the file changed on disk while it had edits, and the person has not said which to keep.
    #[must_use]
    pub fn is_in_question(&self) -> bool {
        self.changed.is_some()
    }

    /// What takes the keyboard in the question about the file: all of it, and its first button.
    pub(crate) fn question(&self) -> (FocusHandle, FocusHandle) {
        self.question.clone()
    }

    /// Whether the text takes no edit. A file that became read-only while it had edits still does: a save says so.
    fn is_locked(&self, cx: &App) -> bool {
        !self.editor.read(cx).is_editable()
    }

    pub(crate) fn is_saving(&self) -> bool {
        self.saving
    }

    /// See [`FilePanel::turn`].
    pub(crate) fn turn(&self) -> u32 {
        self.turn
    }

    /// Brings back edits that the journal kept.
    pub(crate) fn restore(&mut self, text: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.show(text.to_owned(), window, cx);
        self.kept = Some((self.disk.clone(), self.editor.read(cx).text().clone()));
        cx.notify();
    }

    /// What the journal is to hold, when that is not what it was last given.
    pub(crate) fn take_unkept(&mut self, cx: &App) -> Option<Unkept> {
        let now = self.is_edited(cx).then(|| (self.disk.clone(), self.editor.read(cx).text().clone()));
        let is_same = match (&now, &self.kept) {
            (Some((known, text)), Some((kept, kept_text))) => {
                known.is_on_disk() == kept.is_on_disk() && known.bytes() == kept.bytes() && text == kept_text
            }
            (None, None) => true,
            _ => false,
        };
        if is_same {
            return None;
        }
        self.kept = now;
        Some(match &self.kept {
            Some((known, _)) => Unkept::Edits(known.clone(), self.text(cx)),
            None => Unkept::NoEdits,
        })
    }

    /// The file's path, what a save writes over, and the text it writes. With the question on screen that is the file
    /// it is about: the person saw that it changed, and saves.
    pub(crate) fn start_saving(&mut self, cx: &mut Context<'_, Self>) -> (SharedString, File, SharedString) {
        self.saving = true;
        self.turn = self.turn.wrapping_add(1);
        cx.notify();
        let known = self.changed.as_ref().unwrap_or(&self.disk).clone();
        (self.path.clone(), known, self.text(cx))
    }

    /// Takes note of the file now on disk and the text it was saved with, or that it was not saved.
    pub(crate) fn end_saving(&mut self, saved: Option<(File, &str)>, cx: &mut Context<'_, Self>) {
        self.saving = false;
        self.turn = self.turn.wrapping_add(1);
        if let Some((file, text)) = saved {
            self.disk = file;
            self.saved = Rope::from(text);
            self.changed = None;
            cx.emit(Did::Saved);
        }
        cx.notify();
    }

    /// Takes note of the file as it is on disk, or that it is not there. Edits stay, and are asked about.
    pub(crate) fn see(&mut self, now: Option<File>, window: &mut Window, cx: &mut Context<'_, Self>) -> Option<News> {
        let Some(now) = now else {
            if !self.disk.is_on_disk() {
                self.changed = None;
                return None;
            }
            let gone = self.disk.clone().deleted();
            cx.notify();
            if self.has_edits(cx) {
                self.changed = Some(gone);
                return None;
            }
            self.disk = gone;
            self.set_read_only(cx);
            return Some(News::Deleted);
        };

        if self.disk.is_on_disk() && now.bytes() == self.disk.bytes() {
            // as it was, or once more
            let is_news = self.changed.take().is_some() || now.read_only() != self.disk.read_only();
            // an edit is not taken away: a save says that the file is read-only by now
            if is_news && !self.has_edits(cx) {
                self.disk = now;
                self.set_read_only(cx);
            }
            if is_news {
                cx.notify();
            }
            None
        } else if self.has_edits(cx) && now.text() != &*self.text(cx) {
            self.changed = Some(now);
            cx.notify();
            None
        } else {
            let (is_same_text, was_there) = (now.text() == &*self.text(cx), self.disk.is_on_disk());
            self.take(now, window, cx);
            if is_same_text { (!was_there).then_some(News::Back) } else { Some(News::Reloaded) }
        }
    }

    /// Answers the question: the text on disk, the edits dropped. False when the file is gone, and there is none.
    pub(crate) fn reload(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> bool {
        match self.changed.take() {
            Some(now) if now.is_on_disk() => self.take(now, window, cx),
            Some(_) => return false,
            None => {}
        }
        true
    }

    /// Answers the question: the edits, which the next save writes over what is on disk now.
    pub(crate) fn keep_mine(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(now) = self.changed.take() {
            self.saved = Rope::from(now.text());
            self.disk = now;
            cx.notify();
        }
    }

    /// Shows the file as it is on disk.
    fn take(&mut self, now: File, window: &mut Window, cx: &mut Context<'_, Self>) {
        if now.text() != &*self.text(cx) {
            let before = self.editor.read(cx).text().clone();
            self.show(now.text().to_owned(), window, cx);
            cx.emit(Did::Replaced(before));
        }
        self.saved = self.editor.read(cx).text().clone();
        self.disk = now;
        self.changed = None;
        self.set_read_only(cx);
        cx.notify();
    }

    /// Puts another text in the editor. The caret and the view stay where they were, as far as the text goes, and the
    /// keyboard where it is.
    fn show(&mut self, text: String, window: &mut Window, cx: &mut Context<'_, Self>) {
        let before = self.caret(cx);
        self.editor.update(cx, |editor, cx| {
            let caret = same_place(&editor.value(), editor.cursor(), &text);
            let scrolled = editor.scroll_offset();
            editor.set_value(text, window, cx);
            editor.set_selected_range(caret..caret, cx);
            editor.set_scroll_offset(scrolled, cx);
            self.known = editor.text().clone();
        });
        if let Some(graph) = &self.graph {
            let now = self.caret(cx);
            graph.update(cx, |graph, _| graph.caret_moved_by_itself(before, now));
        }
        if let Some(design) = &self.design {
            let now = self.caret(cx);
            design.update(cx, |design, _| design.caret_moved_by_itself(before, now));
        }
        self.mark_found(cx);
    }

    fn set_read_only(&mut self, cx: &mut Context<'_, Self>) {
        let is_read_only = self.disk.read_only().is_some();
        self.editor.update(cx, |editor, cx| editor.set_readonly(is_read_only, cx));
    }

    /// What the accessibility tree has for the editor: the text whole, as [`Lines`] keeps it. The editor's own node
    /// has no more than 4 KB of a file of over 1 MB.
    fn text_node(&self, window: &Window, cx: &Context<'_, Self>) -> Option<impl IntoElement> {
        if !window.is_a11y_active() {
            self.lines.take();
            return None;
        }
        let editor = self.editor.read(cx);
        let selected = editor.selected_range();
        let selection = if editor.is_selection_reversed() {
            (selected.end, selected.start)
        } else {
            (selected.start, selected.end)
        };
        let (lines, text, focus) = (self.lines.clone(), editor.text().clone(), editor.focus_handle(cx));
        // the keyboard is in the editor: the tree says it is here, and Tab stops there alone. A handle writes that down
        // for all of its kind, so the editor's is given back what it had
        let (here, focus) = (focus.clone().tab_stop(false), focus.tab_stop(true));
        let view = cx.weak_entity();
        let node = div()
            .id("text")
            .role(Role::MultilineTextInput)
            .aria_label(self.path.clone())
            .absolute()
            .size_full()
            .track_focus(&here)
            .on_a11y_action(accesskit::Action::Focus, move |_, window, cx| focus.focus(window, cx))
            .a11y_synthetic_children(move |builder| {
                lines.borrow_mut().push(&text, selection, builder);
                builder.on_child_action(accesskit::Action::ScrollIntoView, move |run, _, _, cx| {
                    // a run outlives its file by no frame
                    let _ = view.update(cx, |this, cx| this.bring_into_view(run, cx));
                });
            });
        if self.is_locked(cx) {
            return Some(node);
        }
        let write = cx.listener(|this, text: &String, window, cx| {
            this.editor.update(cx, |editor, cx| {
                if editor.is_editable() {
                    editor.replace_all(text.clone(), window, cx);
                }
            });
        });
        Some(node.on_a11y_action(accesskit::Action::SetValue, move |data, window, cx| {
            if let Some(accesskit::ActionData::Value(text)) = data {
                write(&text.to_string(), window, cx);
            }
        }))
    }

    /// Whether the line, from 0, is on screen, the whole of it.
    pub fn is_on_screen(&self, line: usize, cx: &App) -> bool {
        let editor = self.editor.read(cx);
        let (field, line) = (editor.input_bounds(), editor.row_bounds(line));
        line.is_some_and(|line| line.top() >= field.top() && line.bottom() <= field.bottom())
    }

    /// Scrolls the text until a run of it is on screen. The caret stays where it is.
    fn bring_into_view(&mut self, run: accesskit::NodeId, cx: &mut Context<'_, Self>) {
        let Some(start) = self.lines.borrow().start_of(run) else { return };
        self.editor.update(cx, |editor, cx| editor.reveal_offset(start, cx));
    }

    /// Says so when the person types in a read-only file.
    fn refuse(&mut self, cx: &mut Context<'_, Self>) {
        if self.is_locked(cx) {
            cx.emit(Did::Refused);
        } else {
            cx.propagate();
        }
    }

    pub(crate) fn tab_name(&self) -> SharedString {
        tab_name(&self.path).to_owned().into()
    }
}

/// The words on a file's tab: its name with its folder's, since every flow's file is a `flow.yaml`.
fn tab_name(path: &str) -> &str {
    path.rmatch_indices('/').nth(1).map_or(path, |(at, _)| &path[at + 1..])
}

impl EventEmitter<PanelEvent> for FilePanel {}

impl Focusable for FilePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.frame.clone()
    }
}

impl Panel for FilePanel {
    fn panel_name(&self) -> &'static str {
        "File"
    }
}

impl Render for FilePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if std::mem::take(&mut self.keeps_caret) {
            // the text's new height is known once this frame is laid out
            cx.on_next_frame(window, |this, _, cx| this.show_caret(cx));
        }
        let drawing = self.drawing().map(Drawing::into_element);
        let is_text = drawing.is_none();
        let panel = div()
            .id("file")
            .role(Role::TabPanel)
            .aria_label(self.path.clone())
            .test_support()
            .capture_action(cx.listener(|this, _: &ShowHover, _, _| this.asked = Some(Asked::WhatItIs)))
            .capture_action(cx.listener(|this, _: &GoToDefinition, _, _| this.asked = Some(Asked::WhereItIsGiven)))
            // a read-only editor leaves these to whatever holds it
            .on_action(cx.listener(|this, _: &Cut, _, cx| this.refuse(cx)))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.refuse(cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.view == View::Text && this.is_locked(cx) && would_edit(event) {
                    cx.emit(Did::Refused);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .children(self.disk.read_only().map(|why| {
                let text = why_read_only(&self.path, why);
                div()
                    .id("read-only")
                    .role(Role::Label)
                    .aria_value(text.clone())
                    .flex_none()
                    .px_3()
                    .py_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(text)
            }))
            .children(drawing.map(|drawing| div().flex_1().min_h(px(0.)).child(drawing)))
            .children(is_text.then(|| {
                div().relative().flex_1().min_h(px(0.)).children(self.text_node(window, cx)).child(
                    Editor::new(&self.editor)
                        .h_full()
                        .appearance(false)
                        .bordered(false)
                        .readonly(self.is_locked(cx))
                        .context_menu(menu_of(&self.editor))
                        // the node beside it stands for it
                        .role(RoleOverride::Presentational),
                )
            }))
            .children((is_text && !self.here.1.is_empty()).then(|| {
                let words = LiveRegion::new("found-here", self.here.1.clone()).flex_none().px_3().py_1().text_sm();
                tongue::within(tongue::CHECKER, words.border_t_1().border_color(cx.theme().border))
            }))
            .children(self.told.as_ref().map(|(_, told)| match told {
                // the names in it are the file's
                Told::Shown(words) => {
                    let words = LiveRegion::new("told", words.clone()).absolute().size_0().overflow_hidden();
                    tongue::within(self.tongue.clone(), words)
                }
                Told::Here(words) => {
                    let words = LiveRegion::new("told", words.clone()).flex_none().px_3().py_1().text_sm();
                    tongue::within(tongue::own(), words.border_t_1().border_color(cx.theme().border))
                }
            }));
        tongue::within(self.tongue.clone(), panel)
    }
}

/// The menu of a click with the right button. gpui-kit's own has no Turkish.
fn menu_of(editor: &Entity<EditorState>) -> impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static {
    let editor = editor.downgrade();
    move |menu, _, cx| {
        let Some(editor) = editor.upgrade() else { return menu };
        let can = editor.read(cx).context_menu_capabilities();
        let writes = !can.is_disabled() && !can.is_readonly();
        menu.menu_with_disabled(
            words!("Menu.goToDefinition"),
            can.is_disabled() || !can.has_definition(),
            Box::new(GoToDefinition),
        )
        .separator()
        .menu_with_disabled(words!("Menu.cut"), !(writes && can.is_copyable()), Box::new(Cut))
        .menu_with_disabled(words!("Menu.copy"), !can.is_copyable(), Box::new(Copy))
        .menu_with_disabled(words!("Menu.paste"), !writes, Box::new(Paste))
        .separator()
        .menu(words!("Menu.selectAll"), Box::new(SelectAll))
    }
}

/// The server's Markdown as it is said: with no mark for bold or code, and no empty line.
fn spoken(markdown: &str) -> String {
    let words = markdown.replace("**", "").replace('`', "");
    words.lines().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

/// Words the editor's popover shows as they are: it reads Markdown.
fn plain(words: &str) -> String {
    let mut plain = String::with_capacity(words.len());
    for c in words.chars() {
        if c.is_ascii_punctuation() {
            plain.push('\\');
        }
        plain.push(c);
    }
    plain
}

/// The place in `new` on the line and at the character that `at` is on and at in `old`, or the end of that line.
fn same_place(old: &str, at: usize, new: &str) -> usize {
    let before = &old[..at];
    let row = before.matches('\n').count();
    let column = before.rsplit('\n').next().unwrap_or_default().chars().count();
    let Some(line) = new.split('\n').nth(row) else { return new.len() };
    let start: usize = new.split_inclusive('\n').take(row).map(str::len).sum();
    start + line.chars().take(column).map(char::len_utf8).sum::<usize>()
}

/// Whether the key would change the text of a file that takes edits.
fn would_edit(event: &KeyDownEvent) -> bool {
    let key = &event.keystroke;
    let is_command = key.modifiers.control || key.modifiers.platform;
    matches!(key.key.as_str(), "backspace" | "delete") || !is_command && (key.key_char.is_some() || key.key == "enter")
}

pub(crate) fn why_read_only(path: &str, why: ReadOnly) -> SharedString {
    match why {
        ReadOnly::Generated => words!("Editor.readOnlyGenerated", file = path),
        ReadOnly::Outside => words!("Editor.readOnlyOutside", file = path),
        ReadOnly::NoPermission => words!("Editor.readOnlyNoPermission", file = path),
        // a reason this window does not know yet
        _ => words!("Editor.readOnly", file = path),
    }
}

#[cfg(test)]
mod tests {
    use super::{same_place, tab_name};

    #[test]
    fn the_caret_keeps_its_line_and_character() {
        for (old, at, new, there) in [
            ("a\nbcd\n", 4, "a\nbcd\ne\n", 4),
            // ğ is two bytes
            ("a\nbcd\n", 4, "a\nğcd\n", 5),
            ("a\nbcd\n", 5, "a\nb\n", 3),
            ("a\nbcd\n", 5, "a", 1),
            ("a\nb", 0, "", 0),
        ] {
            assert_eq!(same_place(old, at, new), there, "{new:?}");
        }
    }

    #[test]
    fn a_tab_names_the_file_with_its_folder() {
        for (path, tab) in [
            ("delurio.yaml", "delurio.yaml"),
            ("cafe/flow.yaml", "cafe/flow.yaml"),
            ("graphs/panel/draft.edit/flow.yaml", "draft.edit/flow.yaml"),
        ] {
            assert_eq!(tab_name(path), tab, "{path}");
        }
    }
}
