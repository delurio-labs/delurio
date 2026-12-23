//! The headless UI tests: each opens the app's real window with no display, and reads and drives it as a person with
//! a screen reader and a keyboard would.

// a Mac and Windows always have a display to open on
#[cfg(target_os = "linux")]
mod binary;
mod window;
