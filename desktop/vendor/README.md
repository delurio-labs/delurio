# Patched crates

`[patch.crates-io]` in `desktop/Cargo.toml` puts these in the place of the published ones.

| Crate | Published | What differs | Until |
| --- | --- | --- | --- |
| `gpui` | 0.3.0 | [`gpui.patch`](gpui.patch): a frame gives the system's accessibility only the nodes that are new or differ from the last frame's, instead of the whole tree; and an element can give the tree a node it keeps between frames (`push_shared_child`), which then costs neither a copy nor a comparison. | a release of GPUI does the same |
| `gpui-base` | 1.0.0 | [`gpui-base.patch`](gpui-base.patch): a text field that is presentational in the accessibility tree no longer copies its text and splits it into runs on every frame. The app gives an open file's text itself (`app/src/lines.rs`). | a release of gpui-kit does the same |

The sources are the published crate's `src` (and `gpui`'s `resources` and `build.rs`) with that patch. Its examples,
tests and benches, and what only they depend on, are left out. To move to another version, take that version's `src` and `Cargo.toml` and apply the patch again.
