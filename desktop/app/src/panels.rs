//! What the window's docks hold: the side panels, and a tab for each open file. What the side panels list comes with
//! the folder; until then each says it is empty.

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    base::{
        TestSupportExt as _,
        dock::{DockPlacement, Panel, PanelEvent},
    },
    component::{
        ActiveTheme as _,
        input::{Editor, EditorState, InputEvent, Rope},
    },
    div, px,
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
    pub fn name(self) -> &'static str {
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

    fn empty(self, in_folder: bool) -> &'static str {
        match self {
            Self::Files if in_folder => "The folder's files are not listed yet.",
            Self::Files => "No folder is open.",
            Self::Outline => "No outline.",
            Self::References => "No references.",
            Self::Problems => "No findings.",
        }
    }
}

/// A side panel: a region with its heading and its list.
pub(crate) struct SidePanel {
    side: Side,
    /// Whether the window has a folder.
    in_folder: bool,
    shown: bool,
    /// The dock's frame around the panel, no stop of Tab's. The dock tracks what [`Focusable`] gives it ahead of all
    /// that it draws: were that the list, Shift-Tab would stay on it, and in a file Tab would pass the tabs by.
    frame: FocusHandle,
    list: FocusHandle,
    _framed: Subscription,
}

impl SidePanel {
    pub(crate) fn new(side: Side, in_folder: bool, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let frame = cx.focus_handle();
        let framed = cx.on_focus(&frame, window, |this, window, cx| this.list.focus(window, cx));
        Self { side, in_folder, shown: true, frame, list: cx.focus_handle().tab_stop(true), _framed: framed }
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
}

impl EventEmitter<PanelEvent> for SidePanel {}

impl Focusable for SidePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.frame.clone()
    }
}

impl Panel for SidePanel {
    fn panel_name(&self) -> &'static str {
        self.side.name()
    }

    fn visible(&self, _: &App) -> bool {
        self.shown
    }
}

impl Render for SidePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let (name, empty) = (self.side.name(), self.side.empty(self.in_folder));
        div()
            .id(name)
            .role(Role::Region)
            .aria_label(name)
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
                    .aria_label(name)
                    .test_support()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(name),
            )
            .child(
                div()
                    .id("list")
                    .role(self.side.role())
                    .aria_label(name)
                    // the list holds no row to read, so what it says instead goes with its name
                    .aria_description(empty)
                    .test_support()
                    .track_focus(&self.list)
                    .flex_1()
                    .min_h(px(0.))
                    // clear of the line between two docks, which would cover the focus ring
                    .m_px()
                    .overflow_y_scroll()
                    .px_3()
                    .py_1()
                    .border_1()
                    .border_color(cx.theme().transparent)
                    .focus(|style| style.border_color(cx.theme().ring))
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(empty),
            )
    }
}

/// An open file: its tab, and its text.
pub struct FilePanel {
    path: SharedString,
    /// The dock's frame around the panel, its tabs included; see [`SidePanel::frame`].
    frame: FocusHandle,
    editor: Entity<EditorState>,
    /// The text on disk, as far as this app knows.
    saved: Rope,
    _framed: Subscription,
    _edited: Subscription,
}

/// The person changed a file's text.
pub(crate) struct Edited;

impl EventEmitter<Edited> for FilePanel {}

impl FilePanel {
    pub(crate) fn new(path: SharedString, text: SharedString, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let frame = cx.focus_handle();
        let framed = cx.on_focus(&frame, window, |this, window, cx| this.content(cx).focus(window, cx));
        let editor = cx.new(|cx| EditorState::new(window, cx).line_number(true).default_value(text));
        let edited = cx.subscribe(&editor, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.emit(Edited);
            }
        });
        let saved = editor.read(cx).text().clone();
        Self { path, frame, editor, saved, _framed: framed, _edited: edited }
    }

    /// What takes the keyboard in the panel: its text.
    pub(crate) fn content(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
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

    /// Whether the text differs from the one on disk. An edit undone leaves none.
    #[must_use]
    pub fn is_edited(&self, cx: &App) -> bool {
        *self.editor.read(cx).text() != self.saved
    }

    /// Takes note of the text now on disk.
    pub(crate) fn set_saved(&mut self, text: &str, cx: &mut Context<'_, Self>) {
        self.saved = Rope::from(text);
        cx.notify();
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
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .id("file")
            .role(Role::TabPanel)
            .aria_label(self.path.clone())
            .test_support()
            .size_full()
            .child(Editor::new(&self.editor).h_full().appearance(false).bordered(false).aria_label(self.path.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::tab_name;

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
