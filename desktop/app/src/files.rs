//! The folder's files in their panel, F(desktop.local.edit) `OPEN_FILE`: a tree of the folders and files on disk, each
//! file with its marks (not saved, changed in git, read-only), read again when the folder changes.

use std::{collections::BTreeSet, io};

use delurio_desktop_source::{Entry, Listing, ReadOnly, git::Repository};
use gpui_kit::{AppContext as _, Context, SharedString};
use lsp_types::Range;

use crate::{
    panels::Side,
    rows::{Branch, Row},
    tongue,
    window::MainView,
    words::words,
};

/// The most files that are listed. A tree of more is no way to find one, and the folder may be a whole disk.
const MOST: usize = 20_000;

/// Up to this many files, every folder starts open, and so each file is in the accessibility tree at once
/// (F(desktop.local.edit) `whole-content-in-the-tree`). Of more, the folders start closed.
const OPEN: usize = 2_000;

/// What a window knows of its folder's files.
#[derive(Default)]
pub(crate) struct Files {
    /// None until they are read.
    listing: Option<io::Result<Listing>>,
    /// Those that are not as in the last commit.
    changed: BTreeSet<String>,
    /// The open ones with edits that are not saved.
    unsaved: BTreeSet<SharedString>,
    /// Whether a folder starts open. Settled by the first files there are.
    starts_open: Option<bool>,
    /// The folders that are not as they started.
    turned: BTreeSet<SharedString>,
    looking: bool,
    look_again: bool,
}

impl Files {
    fn take(&mut self, listing: io::Result<Listing>) {
        if let Ok(listing) = &listing
            && self.starts_open.is_none()
            && !listing.files.is_empty()
        {
            self.starts_open = Some(listing.files.len() <= OPEN);
        }
        self.listing = Some(listing);
    }

    /// Opens a closed folder of the tree, or closes an open one.
    pub(crate) fn turn(&mut self, folder: &SharedString) {
        if !self.turned.remove(folder) {
            self.turned.insert(folder.clone());
        }
    }

    fn is_open(&self, folder: &str) -> bool {
        self.starts_open.unwrap_or(true) != self.turned.contains(folder)
    }

    /// The rows of the tree, a folder's own before those in it.
    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        if let Some(Ok(listing)) = &self.listing {
            self.add(&listing.files, 0, 0, &mut rows);
        }
        rows
    }

    /// Adds the rows of these files, which are all of a folder's: `start` is where their paths go on from its own.
    fn add(&self, files: &[Entry], start: usize, depth: usize, rows: &mut Vec<Row>) {
        let name = |file: &Entry| {
            let rest = &file.path[start..];
            rest.find('/').map_or(file.path.len(), |at| start + at)
        };
        let is_together = |a: &Entry, b: &Entry| a.path[start..name(a)] == b.path[start..name(b)];
        let size = files.chunk_by(is_together).count();
        for (position, group) in files.chunk_by(is_together).enumerate() {
            let [first, ..] = group else { continue };
            let end = name(first);
            let path = SharedString::from(first.path[..end].to_owned());
            let is_open = (end < first.path.len()).then(|| self.is_open(&path));
            let marks = if is_open.is_none() { self.marks(first) } else { String::new() };
            rows.push(Row {
                words: if marks.is_empty() { path.clone() } else { words!("Files.item", path = path, marks = marks) },
                about: SharedString::default(),
                path,
                range: Range::default(),
                depth,
                tongue: tongue::own(),
                branch: Some(Branch {
                    name: first.path[start..end].to_owned().into(),
                    marks: marks.into(),
                    is_open,
                    position,
                    size,
                }),
            });
            if is_open == Some(true) {
                self.add(group, end + 1, depth + 1, rows);
            }
        }
    }

    fn marks(&self, file: &Entry) -> String {
        let read_only = file.read_only.map(|why| match why {
            ReadOnly::Generated => words!("Files.markGenerated"),
            _ => words!("Files.markReadOnly"),
        });
        let marks = [
            self.unsaved.contains(file.path.as_str()).then(|| words!("Files.markUnsaved")),
            self.changed.contains(&file.path).then(|| words!("Files.markGit")),
            read_only,
        ];
        marks.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }

    /// What the panel says while it has no row.
    fn empty(&self) -> SharedString {
        match &self.listing {
            None => Side::Files.empty(),
            Some(Ok(_)) => words!("Files.empty"),
            Some(Err(error)) => words!("Files.cannotList", error = error),
        }
    }

    /// What is said over the rows when they are not all.
    fn note(&self) -> Option<SharedString> {
        let Some(Ok(listing)) = &self.listing else { return None };
        (!listing.is_whole).then(|| words!("Files.more", count = listing.files.len()))
    }
}

impl MainView {
    /// Reads which files the folder has, and then asks git which of them changed.
    pub(crate) fn look_at_files(&mut self, cx: &mut Context<'_, Self>) {
        let files = self.folder_files();
        if files.looking {
            files.look_again = true;
            return;
        }
        files.looking = true;
        let (folder, known) = (self.folder().clone(), self.branch().repository().cloned());
        cx.spawn(async move |view, cx| {
            let place = folder.clone();
            let listing = cx.background_spawn(async move { place.files(MOST) }).await;
            let listed = view.update(cx, |view, cx| {
                view.folder_files().take(listing);
                view.list_files(cx);
            });
            if listed.is_err() {
                // the window was closed meanwhile
                return;
            }
            // git takes longer, and says nothing of a folder that is in no repository
            let changed = cx.background_spawn(async move {
                let known = known.and_then(|repository| repository.changed(None).ok());
                known.or_else(|| Repository::of(&folder).ok()??.changed(None).ok())
            });
            let changed = changed.await.unwrap_or_default().into_keys().collect();
            let _ = view.update(cx, |view, cx| {
                let files = view.folder_files();
                files.looking = false;
                let look_again = std::mem::take(&mut files.look_again);
                if files.changed != changed {
                    files.changed = changed;
                    view.list_files(cx);
                }
                if look_again {
                    view.look_at_files(cx);
                }
            });
        })
        .detach();
    }

    /// Lists the files as they are known now.
    pub(crate) fn list_files(&mut self, cx: &mut Context<'_, Self>) {
        let files = self.folder_files();
        let (rows, empty, note) = (files.rows(), files.empty(), files.note());
        self.side(Side::Files).update(cx, |panel, cx| {
            panel.list(rows, empty, cx);
            panel.set_note(note, cx);
        });
    }

    /// Marks the files that have edits now, when they are not the ones that had.
    pub(crate) fn mark_unsaved(&mut self, cx: &mut Context<'_, Self>) {
        let open = self.files().iter().map(|file| file.read(cx));
        let unsaved = open.filter(|file| file.is_edited(cx)).map(|file| file.path().clone()).collect();
        if self.folder_files().unsaved != unsaved {
            self.folder_files().unsaved = unsaved;
            self.list_files(cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> Files {
        let entry = |path: &&str| Entry { path: (*path).to_owned(), read_only: None };
        let mut files = Files::default();
        files.take(Ok(Listing { files: paths.iter().map(entry).collect(), is_whole: true }));
        files
    }

    /// Each row: how deep it is, its name, and its place among its own.
    fn drawn(files: &Files) -> Vec<String> {
        let row = |row: &Row| {
            let branch = row.branch.as_ref().expect("every row is in the tree");
            let fold = branch.is_open.map_or("", |is_open| if is_open { "v " } else { "> " });
            let depth = "  ".repeat(row.depth);
            format!("{depth}{fold}{} {}/{}", branch.name, branch.position + 1, branch.size)
        };
        files.rows().iter().map(row).collect()
    }

    #[test]
    fn files_are_under_their_folders() {
        let mut files = files(&["a/b/x", "a/b/y", "a/z", "ab/z", "a.yaml"]);
        let all = ["v a 1/3", "  v b 1/2", "    x 1/2", "    y 2/2", "  z 2/2", "v ab 2/3", "  z 1/1", "a.yaml 3/3"];
        assert_eq!(drawn(&files), all);
        assert_eq!(files.rows()[2].path, "a/b/x");

        files.turn(&"a".into());
        assert_eq!(drawn(&files), ["> a 1/3", "v ab 2/3", "  z 1/1", "a.yaml 3/3"]);
        files.turn(&"a".into());
        assert_eq!(drawn(&files), all);
    }

    #[test]
    fn a_folder_of_many_files_starts_closed_and_stays_as_the_person_left_it() {
        let names: Vec<_> = (0..=OPEN).map(|nth| format!("a/{nth}")).collect();
        let mut many = files(&names.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(drawn(&many), ["> a 1/1"]);
        many.turn(&"a".into());
        assert_eq!(many.rows().len(), OPEN + 2);
        // fewer by now, which closes and opens nothing
        many.take(Ok(Listing { files: vec![Entry { path: "a/0".into(), read_only: None }], is_whole: true }));
        assert_eq!(drawn(&many), ["v a 1/1", "  0 1/1"]);
    }
}
