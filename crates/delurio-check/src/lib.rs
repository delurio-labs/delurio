//! The whole check of a folder of graphs while an editor edits it, each check in a child process, so a runaway one
//! never takes the editor down (the desktop plan's §4.1 and §5.1, and S1's measures: `docs/plans/desktop-editor.md`
//! and `desktop-s1-check-costs.md` in the workhouse):
//!
//! - **T1** is the check of the part being edited: a unit is `delurio check <unit>` itself (`units::check_unit`), so
//!   its findings are the whole check's on its files (K6) by construction; the files of no unit are the panel's folder
//!   run (`units::check_shared`); a folder the units do not cover is checked whole.
//! - **T2** is the whole folder's check, `delurio check <folder>`.
//!
//! `plan` splits a folder into its parts and says what each reads; `request` is what a child is asked, the buffers
//! its check reads laid over the disk, and the child's own side (`delurio __check`); `child` starts one, held to its
//! memory, and says how it ended; `checks` coalesces them; `cache` keeps a result by the texts its check read, and
//! `sarif` reads a child's findings back for an editor to place. It lives beside `delurio-lang` rather than in it, as it
//! starts processes, and `delurio-lang` does no I/O of its own; the desktop app takes it by path, with its own binary
//! answering `__check` through `request::child_main`.

pub mod cache;
pub mod checks;
pub mod child;
pub mod plan;
pub mod request;
pub mod sarif;
