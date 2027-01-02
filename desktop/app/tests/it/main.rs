//! The headless UI tests: each opens the app's real window with no display, and reads and drives it as a person with
//! a screen reader and a keyboard would.

mod acts;
mod agent_graph;
mod agents;
// a Mac and Windows always have a display to open on
#[cfg(target_os = "linux")]
mod binary;
mod branch;
mod closing;
mod design;
mod disk;
mod drawing;
mod files;
mod graph;
mod graphs;
mod instance;
mod journal;
mod judges;
mod keyboard;
mod language;
// a Mac draws the menus in its own bar, which no test can open
#[cfg(not(target_os = "macos"))]
mod menus;
mod panels;
mod rename;
mod replay;
mod screens;
mod settings;
mod start;
mod support;
mod trees;
mod trust;
mod window;
