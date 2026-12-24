# Patched crates

`[patch.crates-io]` in `desktop/Cargo.toml` puts these in the place of the published ones.

| Crate | Published | What differs | Until |
| --- | --- | --- | --- |
| `gpui-base` | 1.0.0 | [`gpui-base.patch`](gpui-base.patch): a text field that is presentational in the accessibility tree no longer copies its text and splits it into runs on every frame. The app gives an open file's text itself (`app/src/lines.rs`). | a release of gpui-kit does the same |

The sources are the published crate's `src` with that patch. Its tests and benches, and what only they depend on, are
left out. To move to another version, take that version's `src` and `Cargo.toml` and apply the patch again.
