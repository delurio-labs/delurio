//! The desktop editor's views, drawn with GPUI. The binary only opens the window; the views live here, where the
//! headless UI tests reach them.

mod act_view;
mod acts;
mod agent_graph;
pub mod agents;
mod agents_view;
mod answers;
mod branch;
mod closing;
pub mod commands;
pub mod crash;
pub mod design_view;
mod detail;
pub mod diagnostics;
mod disk;
mod docks;
pub mod drawing;
mod files;
mod fold;
pub mod folders;
pub mod graph_view;
mod graphs;
mod graphs_view;
mod history;
pub mod instance;
pub mod journal;
pub mod judges;
pub mod language;
mod lines;
mod listed;
mod lists;
pub mod logs;
mod menu_bar;
mod moments;
pub mod panels;
mod pinned;
mod places;
mod private;
pub mod recents;
mod release;
mod rename;
pub mod replay;
mod rows;
mod saving;
mod scene;
mod scrolled;
pub mod settings;
pub mod settings_window;
mod spans;
mod stale;
pub mod start;
mod steps;
pub mod theme;
mod tongue;
mod trust;
pub mod usage;
mod viewport;
pub mod views;
pub mod window;
pub mod words;

use gpui_kit::App;

/// Readies the app: gpui-kit, delurio's theme, and the commands with their keys. Call it once, before a window opens.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    theme::init(cx);
    folders::init(cx);
    graph_view::init(cx);
    design_view::init(cx);
    journal::init(cx);
    recents::init(cx);
    start::init(cx);
    panels::init(cx);
    settings::init(cx);
    settings_window::init(cx);
    agents::init(cx);
    lists::init(cx);
    scrolled::init(cx);
    replay::init(cx);
    act_view::init(cx);
    commands::init(cx);
}
