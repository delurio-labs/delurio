//! What a person can tell the app to do, the keys for it, and the menus that list it. Every command is in a menu, so
//! nothing needs a key learnt first.

use gpui_kit::{
    Action, App, KeyBinding, Menu, MenuItem, SharedString, actions,
    base::input::{Copy, Cut, GoToDefinition, Paste, Redo, SelectAll, ShowCompletions, ShowHover, Undo},
};

use crate::{
    closing, diagnostics,
    panels::Side,
    settings, settings_window,
    theme::{self, Choice},
    views::{Screen, View},
    words::words,
};

actions!(
    delurio,
    [
        /// Asks for a folder, and opens it in a window of its own.
        OpenFolder,
        /// Saves every file of the window that has edits not saved.
        Save,
        /// Closes the file in front.
        CloseFile,
        /// Closes the window.
        CloseWindow,
        /// Quits the app, with every window.
        Quit,
        /// Shows the next open file.
        NextFile,
        /// Shows the open file before this one.
        PreviousFile,
        /// Moves the keyboard to the next part of the window: a panel, or the file in front.
        NextPart,
        /// Moves the keyboard to the part of the window before this one.
        PreviousPart,
        /// Moves the keyboard to the file in front.
        GoToFile,
        /// Shows the files' text (F(desktop.local.edit) `showText`), and moves the keyboard there.
        ShowText,
        /// Shows the graph of the flow in front (F(desktop.local.edit) `showGraph`), and moves the keyboard there.
        ShowGraph,
        /// Shows the screens of the flow in front (F(desktop.local.edit) `showDesign`), and moves the keyboard there.
        ShowDesign,
        /// Shows who works in the repository (F(desktop.local.edit) `SHOW_AGENTS`), and moves the keyboard there.
        ShowAgents,
        /// Shows every graph of the folder (F(desktop.local.edit) `SHOW_GRAPHS`), and moves the keyboard there.
        ShowGraphs,
        /// Shows the files, and moves the keyboard there.
        GoToFiles,
        /// Shows the outline, and moves the keyboard there.
        GoToOutline,
        /// Shows the references, and moves the keyboard there.
        GoToReferences,
        /// Shows the problems, and moves the keyboard there.
        GoToProblems,
        /// Hides the panel the keyboard is in.
        HidePanel,
        /// Lists where the name at the caret is used.
        FindReferences,
        /// Gives the name at the caret another one, in every file.
        Rename,
        /// Moves the keyboard to the menu bar.
        GoToMenuBar,
        /// Follows the system's light or dark theme.
        UseSystemTheme,
        /// Keeps the light theme.
        UseLightTheme,
        /// Keeps the dark theme.
        UseDarkTheme,
        /// Shows the settings, in a window of their own.
        OpenSettings,
        /// Copies what a bug report needs: the versions, and the last lines of the log.
        CopyDiagnostics,
    ]
);

/// The key context of the window's content, which the app's own keys are bound in.
pub(crate) const CONTEXT: &str = "Delurio";

/// The key with the system's main modifier: Command on macOS, Ctrl elsewhere.
macro_rules! main_key {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
    };
}

pub(crate) fn init(cx: &mut App) {
    let here = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new(main_key!("o"), OpenFolder, here),
        KeyBinding::new(main_key!("s"), Save, here),
        KeyBinding::new(main_key!("w"), CloseFile, here),
        KeyBinding::new(main_key!("shift-w"), CloseWindow, here),
        KeyBinding::new(main_key!("q"), Quit, None),
        KeyBinding::new(main_key!(","), OpenSettings, None),
        KeyBinding::new("ctrl-tab", NextFile, here),
        KeyBinding::new("ctrl-shift-tab", PreviousFile, here),
        KeyBinding::new("f6", NextPart, here),
        KeyBinding::new("shift-f6", PreviousPart, here),
        KeyBinding::new(main_key!("1"), GoToFile, here),
        KeyBinding::new(main_key!("shift-t"), ShowText, here),
        KeyBinding::new(main_key!("shift-g"), ShowGraph, here),
        KeyBinding::new(main_key!("shift-d"), ShowDesign, here),
        KeyBinding::new(main_key!("shift-a"), ShowAgents, here),
        KeyBinding::new(main_key!("shift-l"), ShowGraphs, here),
        KeyBinding::new(main_key!("shift-e"), GoToFiles, here),
        KeyBinding::new(main_key!("shift-o"), GoToOutline, here),
        KeyBinding::new(main_key!("shift-r"), GoToReferences, here),
        KeyBinding::new(main_key!("shift-m"), GoToProblems, here),
        KeyBinding::new("shift-escape", HidePanel, here),
        KeyBinding::new("f10", GoToMenuBar, here),
        KeyBinding::new("f12", GoToDefinition, here),
        KeyBinding::new("shift-f12", FindReferences, here),
        KeyBinding::new("f2", Rename, here),
        // the editor binds them for itself; the history is the window's, and is reached from its panels too
        KeyBinding::new(main_key!("z"), Undo, here),
        KeyBinding::new(main_key!("shift-z"), Redo, here),
        KeyBinding::new(main_key!("i"), ShowHover, here),
        // on a Mac too: with Command it is the system's search
        KeyBinding::new("ctrl-space", ShowCompletions, here),
    ]);
    // the window it was pressed in can be asked about only once it is done with the key
    cx.on_action(|_: &Quit, cx| cx.defer(closing::quit));
    cx.on_action(|_: &UseSystemTheme, cx| choose_theme(Choice::System, cx));
    cx.on_action(|_: &UseLightTheme, cx| choose_theme(Choice::Light, cx));
    cx.on_action(|_: &UseDarkTheme, cx| choose_theme(Choice::Dark, cx));
    cx.on_action(|_: &OpenSettings, cx| settings_window::show(cx));
    cx.on_action(|_: &CopyDiagnostics, cx| diagnostics::copy(cx));
    set_system_menus(cx);
}

fn choose_theme(theme: Choice, cx: &mut App) {
    settings::change(|settings| settings.theme = theme, cx);
}

/// A Mac draws the menus in its own bar; elsewhere the window draws them ([`crate::menu_bar`]).
pub(crate) fn set_system_menus(cx: &App) {
    if cfg!(target_os = "macos") {
        cx.set_menus(folder_menus(cx).into_iter().map(MenuModel::into_system));
    }
}

/// One menu of the menu bar.
pub(crate) struct MenuModel {
    pub(crate) name: SharedString,
    pub(crate) entries: Vec<Entry>,
}

/// A row of a menu.
pub(crate) enum Entry {
    Command(SharedString, Box<dyn Action>),
    /// One of several, marked when it is the one in use.
    Choice(SharedString, bool, Box<dyn Action>),
    Separator,
}

impl MenuModel {
    fn into_system(self) -> Menu {
        Menu::new(self.name).items(self.entries.into_iter().map(|entry| match entry {
            Entry::Command(name, action) => system_item(name, action, false),
            Entry::Choice(name, checked, action) => system_item(name, action, checked),
            Entry::Separator => MenuItem::separator(),
        }))
    }
}

fn system_item(name: SharedString, action: Box<dyn Action>, checked: bool) -> MenuItem {
    MenuItem::Action { name, action, os_action: None, checked, disabled: false }
}

fn command(name: SharedString, action: impl Action) -> Entry {
    Entry::Command(name, Box::new(action))
}

/// The themes, the one in use marked.
fn themes(cx: &App) -> [Entry; 3] {
    let theme = |name, choice, action: Box<dyn Action>| Entry::Choice(name, theme::choice(cx) == choice, action);
    [
        theme(words!("Menu.themeSystem"), Choice::System, Box::new(UseSystemTheme)),
        theme(words!("Menu.themeLight"), Choice::Light, Box::new(UseLightTheme)),
        theme(words!("Menu.themeDark"), Choice::Dark, Box::new(UseDarkTheme)),
    ]
}

/// N:desktop `notModeled`: Help copies the diagnostics, and opens nothing.
fn help() -> MenuModel {
    MenuModel { name: words!("Menu.help"), entries: vec![command(words!("Menu.copyDiagnostics"), CopyDiagnostics)] }
}

/// The start window's menus as they are now.
pub(crate) fn start_menus(cx: &App) -> Vec<MenuModel> {
    let file = vec![
        command(words!("Start.openFolder"), OpenFolder),
        Entry::Separator,
        command(words!("Menu.closeWindow"), CloseWindow),
        Entry::Separator,
        command(words!("Nav.settings"), OpenSettings),
        Entry::Separator,
        command(words!("Menu.quit"), Quit),
    ];
    vec![
        MenuModel { name: words!("Menu.file"), entries: file },
        MenuModel { name: words!("Menu.view"), entries: themes(cx).into() },
        help(),
    ]
}

/// The menus of a folder's window as they are now.
pub(crate) fn folder_menus(cx: &App) -> Vec<MenuModel> {
    let mut view = vec![
        command(View::Text.name(), ShowText),
        command(View::Graph.name(), ShowGraph),
        command(View::Design.name(), ShowDesign),
        command(Screen::Agents.name(), ShowAgents),
        command(Screen::Graphs.name(), ShowGraphs),
        Entry::Separator,
        command(words!("Menu.fileInFront"), GoToFile),
        command(Side::Files.name(), GoToFiles),
        command(Side::Outline.name(), GoToOutline),
        command(Side::References.name(), GoToReferences),
        command(Side::Problems.name(), GoToProblems),
        command(words!("Menu.hidePanel"), HidePanel),
        Entry::Separator,
        command(words!("Menu.nextFile"), NextFile),
        command(words!("Menu.previousFile"), PreviousFile),
        command(words!("Menu.nextPart"), NextPart),
        command(words!("Menu.previousPart"), PreviousPart),
        Entry::Separator,
    ];
    view.extend(themes(cx));
    vec![
        MenuModel {
            name: words!("Menu.file"),
            entries: vec![
                command(words!("Start.openFolder"), OpenFolder),
                command(words!("Menu.save"), Save),
                Entry::Separator,
                command(words!("Menu.closeFile"), CloseFile),
                command(words!("Menu.closeWindow"), CloseWindow),
                Entry::Separator,
                command(words!("Nav.settings"), OpenSettings),
                Entry::Separator,
                command(words!("Menu.quit"), Quit),
            ],
        },
        MenuModel {
            name: words!("Menu.edit"),
            entries: vec![
                command(words!("Menu.undo"), Undo),
                command(words!("Menu.redo"), Redo),
                Entry::Separator,
                command(words!("Menu.cut"), Cut),
                command(words!("Menu.copy"), Copy),
                command(words!("Menu.paste"), Paste),
                command(words!("Menu.selectAll"), SelectAll),
                Entry::Separator,
                command(words!("Menu.completeName"), ShowCompletions),
                command(words!("Menu.whatIsThis"), ShowHover),
                command(words!("Menu.goToDefinition"), GoToDefinition),
                command(words!("Menu.findReferences"), FindReferences),
                command(words!("Menu.rename"), Rename),
            ],
        },
        MenuModel { name: words!("Menu.view"), entries: view },
        help(),
    ]
}
