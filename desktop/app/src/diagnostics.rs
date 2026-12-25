//! Help › Copy diagnostics, N:desktop: the versions and the last lines of the log, on the clipboard for a bug report. It
//! opens nothing and sends nothing: the person pastes it where they want.

use std::env::consts::{ARCH, OS};

use delurio_core::check;
use gpui_kit::{App, ClipboardItem};

use crate::{folders, logs, private, words::words};

/// GPUI's version, as `Cargo.lock` has it. A test holds it to that.
const GPUI: &str = "0.3.0";

/// gpui-kit's, likewise.
const GPUI_KIT: &str = "1.0.0";

/// How many of the log's lines go along.
const LINES: usize = 200;

/// What the app is made of and runs on, a line each.
pub(crate) fn versions() -> String {
    format!(
        "delurio-desktop {}\ndelurio-core {}\nGPUI {GPUI}\ngpui-kit {GPUI_KIT}\n{OS} {ARCH}",
        env!("CARGO_PKG_VERSION"),
        check::VERSION,
    )
}

/// The diagnostics as they are copied.
#[must_use]
pub fn text() -> String {
    // scrubbed as they were written, and again: the file may have been written by another version, or by hand
    let lines: Vec<_> = logs::last_lines(LINES).iter().map(|line| private::scrubbed(line)).collect();
    format!("{}\n\n{}\n", versions(), lines.join("\n")).trim_end().to_owned() + "\n"
}

pub(crate) fn copy(cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text()));
    folders::say_in_front(words!("Diagnostics.copied"), cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_versions_are_those_of_the_build() {
        let lock = include_str!("../../Cargo.lock");
        for (name, version) in [("gpui", GPUI), ("gpui-kit", GPUI_KIT)] {
            // a checkout on Windows may end its lines otherwise
            let lock = lock.replace("\r\n", "\n");
            assert!(lock.contains(&format!("name = \"{name}\"\nversion = \"{version}\"\n")), "{name} is not {version}");
        }
    }
}
