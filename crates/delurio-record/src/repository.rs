//! Which repository a folder is of. A repository's worktrees are many folders and one repository: they share git's common
//! directory, and that is what their acts are found by.

use std::path::Path;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

/// A worktree, as an act met it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkout {
    /// The worktree's folder on this machine; the folder itself where there is no git.
    #[serde(rename = "repository")]
    pub folder: String,
    /// The git directory all of the repository's worktrees share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_common_dir: Option<String>,
    /// The commit the worktree was at; `None` before the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

impl Checkout {
    /// The worktree this folder is in, asked of git.
    #[must_use]
    pub fn of(folder: &Path) -> Self {
        let asked = git(folder, &["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-common-dir"]);
        let Some((top, common)) = asked.as_deref().and_then(|out| out.split_once('\n')) else {
            return Self { folder: written(folder), git_common_dir: None, commit: None };
        };
        Self {
            folder: written(Path::new(top)),
            git_common_dir: Some(written(Path::new(common))),
            commit: git(folder, &["rev-parse", "--verify", "--quiet", "HEAD"]),
        }
    }

    /// Whether both are the same repository, in whatever worktree.
    #[must_use]
    pub fn is_of(&self, other: &Self) -> bool {
        self.folder == other.folder || (self.git_common_dir.is_some() && self.git_common_dir == other.git_common_dir)
    }

    /// Whether the worktree's folder is still there.
    #[must_use]
    pub fn is_there(&self) -> bool {
        Path::new(&self.folder).is_dir()
    }
}

/// A path's one spelling: links are followed as far as it is there, so a worktree that is gone keeps the name it had.
#[must_use]
pub fn written(folder: &Path) -> String {
    let whole = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
    let found = whole.ancestors().find_map(|above| Some((above, std::fs::canonicalize(above).ok()?)));
    let spelled = found.and_then(|(above, real)| {
        let rest = whole.strip_prefix(above).ok()?;
        Some(if rest.as_os_str().is_empty() { real } else { real.join(rest) })
    });
    let spelled = spelled.unwrap_or(whole).to_string_lossy().into_owned();
    // Windows spells a real path `\\?\C:\shop`, in which `/` parts nothing: nobody else writes it so
    match spelled.strip_prefix(r"\\?\") {
        Some(plain) if cfg!(windows) && plain.as_bytes().get(1) == Some(&b':') => plain.to_string(),
        _ => spelled,
    }
}

fn git(folder: &Path, args: &[&str]) -> Option<String> {
    let mut git = Command::new("git");
    // a hook of git's names its own repository in these, and the folder is what is asked about
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE", "GIT_PREFIX"] {
        git.env_remove(name);
    }
    let out = git.arg("-C").arg(folder).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let text = out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())?;
    Some(text.trim_end_matches(['\n', '\r']).to_string())
}
