# Patched crates

`[patch.crates-io]` in `desktop/Cargo.toml` puts these in the place of the published ones.

| Crate | Published | What differs | Until |
| --- | --- | --- | --- |
| `accesskit_atspi_common` | 0.19.1 | [`accesskit_atspi_common.patch`](accesskit_atspi_common.patch): on Linux, telling a reader what changed in a text compares only the lines that differ, not the whole old and new text. | a release of AccessKit does the same |
| `gpui` | 0.3.0 | [`gpui.patch`](gpui.patch): a frame gives the system's accessibility only the nodes that are new or differ from the last frame's; an element can give the tree a node it keeps between frames (`push_shared_child`), which then costs neither a copy nor a comparison; and a cached view that is not drawn again keeps its nodes. | a release of GPUI does the same; its `main` already keeps a cached view's nodes |
| `gpui-base` | 1.0.0 | [`gpui-base.patch`](gpui-base.patch): a text field that is presentational in the accessibility tree no longer copies its text and splits it into runs on every frame. The app gives an open file's text itself (`app/src/lines.rs`). | a release of gpui-kit does the same |

The sources are the published crate's `src` (`gpui`'s `resources` and `build.rs` too) with that patch. Its examples,
tests and benches, and what only they depend on, are left out. To move to another version, take that version's `src` and `Cargo.toml` and apply the patch again.
