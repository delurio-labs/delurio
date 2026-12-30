//! The desktop editor's views, drawn with GPUI. The binary only opens the window; the views live here, where the
//! headless UI tests reach them.

mod answers;
mod branch;
mod closing;
pub mod commands;
pub mod crash;
pub mod diagnostics;
mod disk;
mod docks;
pub mod drawing;
mod files;
mod fold;
pub mod folders;
mod history;
pub mod instance;
pub mod journal;
pub mod judges;
pub mod language;
mod lines;
mod listed;
pub mod logs;
mod menu_bar;
pub mod panels;
mod pinned;
mod places;
mod private;
pub mod recents;
mod release;
mod rename;
mod rows;
mod saving;
pub mod settings;
pub mod settings_window;
pub mod start;
pub mod theme;
mod tongue;
mod trust;
pub mod usage;
pub mod window;
pub mod words;

use gpui_kit::App;

/// Readies the app: gpui-kit, delurio's theme, and the commands with their keys. Call it once, before a window opens.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    theme::init(cx);
    folders::init(cx);
    journal::init(cx);
    recents::init(cx);
    start::init(cx);
    panels::init(cx);
    settings::init(cx);
    settings_window::init(cx);
    commands::init(cx);
}
