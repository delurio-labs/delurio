# Patched crates

`[patch.crates-io]` in `desktop/Cargo.toml` puts these in the place of the published ones.

| Crate | Published | What differs | Until |
| --- | --- | --- | --- |
| `accesskit_atspi_common` | 0.19.1 | [`accesskit_atspi_common.patch`](accesskit_atspi_common.patch): on Linux, telling a reader what changed in a text compares only the lines that differ, not the whole old and new text; and an item that says the size of its set itself (a menu's, a tree's) has it read out. | a release of AccessKit does the same |
| `gpui` | 0.3.0 | [`gpui.patch`](gpui.patch): a frame gives the system's accessibility only the nodes that are new or differ from the last frame's; an element can give the tree a node it keeps between frames (`push_shared_child`), which then costs neither a copy nor a comparison; that element can answer an action asked of such a node (`on_child_action`) and say which of them has the keyboard (`set_active_child`), and a test can ask for an action as a reader does (`simulate_accessibility_action`), with the debug tree saying where each node is; a cached view that is not drawn again keeps its nodes; and a click asked of an element that is scrolled out of sight runs what a click on it runs, where it went to whatever is drawn at that place. | a release of GPUI does the same; its `main` already keeps a cached view's nodes |
| `gpui-base` | 1.0.0 | [`gpui-base.patch`](gpui-base.patch): a text field that is presentational in the accessibility tree no longer copies its text and splits it into runs on every frame. The app gives an open file's text itself (`app/src/lines.rs`). And the app can scroll a field to a place in its text and leave the caret (`reveal_offset`). | a release of gpui-kit does the same |
| `gpui-component` | 1.0.0 | [`gpui-component.patch`](gpui-component.patch): the search box of an editor has a name for each of its fields and buttons, and its words in Turkish; and a menu's and a list's item gives its place from 0, as AccessKit counts, so the first is read out as 1. | a release of gpui-kit does the same |
| `gpui_platform_linux` | 0.3.0 | [`gpui_platform_linux.patch`](gpui_platform_linux.patch): a window that closes leaves the accessibility tree at once. One opened from it held it there until it closed too. | a release of GPUI does the same |

The sources are the published crate's `src` (`gpui`'s `resources` and `build.rs`, and `gpui-component`'s `locales` and `build.rs`, too) with that patch. Its examples,
tests and benches, and what only they depend on, are left out. To move to another version, take that version's `src` and `Cargo.toml` and apply the patch again.
