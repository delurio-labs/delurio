//! What this crate's tests share.

use std::path::{Path, PathBuf};

/// A folder of files under the temporary folder, removed at the end of its test.
pub struct Folder(PathBuf);

impl Folder {
    pub fn with(files: &[(&str, &str)]) -> Self {
        let mut id = [0; 8];
        getrandom::fill(&mut id).unwrap();
        let root = std::env::temp_dir().join(format!("delurio-replay-{:x}", u64::from_ne_bytes(id)));
        std::fs::create_dir_all(&root).unwrap();
        let folder = Self(root.canonicalize().unwrap());
        for (name, text) in files {
            folder.write(name, text);
        }
        folder
    }
    pub fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new("/"))).unwrap();
        std::fs::write(path, text).unwrap();
    }
    pub fn path(&self, name: &str) -> PathBuf {
        if name.is_empty() { self.0.clone() } else { self.0.join(name) }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
