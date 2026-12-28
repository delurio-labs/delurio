//! The branch a window's folder is on, which the window's name says with the folder's.

use std::path::PathBuf;

use delurio_desktop_source::git::{Head, Repository};
use gpui_kit::{AppContext as _, Context, SharedString};

use crate::window::MainView;

/// What a window knows of its folder's branch.
#[derive(Default)]
pub(crate) struct Branch {
    /// Its name, or a commit's first characters when the folder is on none.
    pub(crate) name: Option<SharedString>,
    repository: Option<Repository>,
    looking: bool,
    look_again: bool,
}

impl Branch {
    /// The repository the folder is in, when it was found.
    pub(crate) fn repository(&self) -> Option<&Repository> {
        self.repository.as_ref()
    }
}

impl MainView {
    /// Asks git for the branch again. A folder in no repository has none, and so has one that git says nothing of.
    pub(crate) fn look_at_branch(&mut self, cx: &mut Context<'_, Self>) {
        let folder = self.folder().clone();
        let branch = self.branch();
        if branch.looking {
            branch.look_again = true;
            return;
        }
        branch.looking = true;
        let known = branch.repository.take();
        let asked = cx.background_spawn(async move {
            // one that git no longer answers for may be gone, or be another by now
            if let Some(repository) = known
                && let Ok(head) = repository.head()
            {
                return Some((repository, head));
            }
            let repository = Repository::of(&folder).ok()??;
            let head = repository.head().ok()?;
            Some((repository, head))
        });
        let window = self.window();
        cx.spawn(async move |view, cx| {
            let found = asked.await;
            // a window closed meanwhile has no name to change
            let _ = window.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    let (repository, head) = found.unzip();
                    if let Some(repository) = &repository {
                        view.watch_folder(repository.state_folder().to_owned());
                    }
                    let branch = view.branch();
                    branch.repository = repository;
                    branch.name = head.map(|head| match head {
                        Head::Branch(name) => name.into(),
                        Head::Commit(commit) => commit.short().to_owned().into(),
                    });
                    branch.looking = false;
                    let look_again = std::mem::take(&mut branch.look_again);
                    view.rename(window, cx);
                    if look_again {
                        view.look_at_branch(cx);
                    }
                })
            });
        })
        .detach();
    }

    /// The same, when one of these paths is among what git keeps of the folder, or is all of the folder.
    pub(crate) fn look_at_branch_after(&mut self, changed: &[PathBuf], cx: &mut Context<'_, Self>) {
        let state = self.branch().repository.as_ref().map(|repository| repository.state_folder().to_owned());
        let is_gits = |path: &PathBuf| {
            path.iter().any(|name| name == ".git") || state.as_ref().is_some_and(|state| path.starts_with(state))
        };
        // events that were lost are told as the folder's own
        if changed.iter().any(|path| is_gits(path) || self.folder().is_at(path)) {
            self.look_at_branch(cx);
        }
    }
}
