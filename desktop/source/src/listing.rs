//! What files a folder holds, for a panel that lists them. The folder may be anyone's, so the walk follows no link to a
//! folder, opens no file and has an end.

use std::cmp::Ordering;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::{fs, io};

use crate::file::ReadOnly;
use crate::{Place, save, watch};

/// A file of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its path from the folder, `/` between its parts: what [`Place::read`] takes.
    pub path: String,
    /// Why it takes no edit, when it takes none.
    pub read_only: Option<ReadOnly>,
}

/// The files of a folder, in the order a tree of them has: in each folder its folders first, then its files, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// The files.
    pub files: Vec<Entry>,
    /// Whether these are all. When not, those left out are the ones deepest in the folder.
    pub is_whole: bool,
}

impl Place {
    /// Lists the folder's files, at most this many. Left out are the folders a [`Watch`](crate::Watch) leaves out, those
    /// a link leads to, what is no file (a pipe, a link to nothing), and names that are not valid Unicode.
    ///
    /// # Errors
    ///
    /// The system's error when the folder itself cannot be read. One in it that cannot be is passed by.
    pub fn files(&self, most: usize) -> io::Result<Listing> {
        let mut listing = Listing { files: Vec::new(), is_whole: true };
        let mut folders = VecDeque::from([(self.real.clone(), String::new())]);
        while let Some((folder, within)) = folders.pop_front() {
            let entries = match fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(error) if within.is_empty() => return Err(error),
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let (name, Ok(kind)) = (entry.file_name(), entry.file_type()) else { continue };
                // a worktree's `.git` is a file, and git's own all the same
                if name == ".git" || save::is_new(&name) {
                    continue;
                }
                let Some(name) = name.to_str() else { continue };
                let path = format!("{within}{name}");
                if kind.is_dir() {
                    if !watch::is_left_out(&entry.path()) {
                        folders.push_back((entry.path(), format!("{path}/")));
                    }
                    continue;
                }
                let Some(real) = file_at(entry.path(), kind) else { continue };
                if listing.files.len() == most {
                    listing.is_whole = false;
                    break;
                }
                listing.files.push(Entry { read_only: self.read_only(&path, &real), path });
            }
            if !listing.is_whole {
                break;
            }
        }
        listing.files.sort_by_cached_key(|file| Key::of(&file.path));
        Ok(listing)
    }
}

/// Where the file is, a link to it followed; none when it is no file.
fn file_at(path: PathBuf, kind: fs::FileType) -> Option<PathBuf> {
    if kind.is_symlink() {
        let real = fs::canonicalize(path).ok()?;
        return fs::metadata(&real).is_ok_and(|there| there.is_file()).then_some(real);
    }
    kind.is_file().then_some(path)
}

/// A path as it is put in order: whether each part is the file's own name, that name in small letters, and as it is.
#[derive(PartialEq, Eq)]
struct Key(Vec<(bool, String, String)>);

impl Key {
    fn of(path: &str) -> Self {
        let last = path.matches('/').count();
        let parts = path.split('/').enumerate();
        Self(parts.map(|(at, part)| (at == last, part.to_lowercase(), part.to_owned())).collect())
    }
}

impl Ord for Key {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.cmp(&other.0)
    }
}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    /// A folder `shop` with these files, and room beside it.
    fn shop(files: &[&str]) -> Result<(tempfile::TempDir, Place), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let shop = dir.path().join("shop");
        fs::create_dir(&shop)?;
        for file in files {
            let file = shop.join(file);
            fs::create_dir_all(file.parent().ok_or("it is in the folder")?)?;
            fs::write(file, "")?;
        }
        let place = Place::of(&shop)?;
        Ok((dir, place))
    }

    fn paths(listing: &Listing) -> Vec<&str> {
        listing.files.iter().map(|file| file.path.as_str()).collect()
    }

    #[test]
    fn folders_come_first_and_names_in_their_order() -> Outcome {
        let (_dir, place) =
            shop(&["b.yaml", "A.yaml", "pay/ui.yaml", "pay/viz/a.html", "pay/Flow.yaml", "öde/a", "a/b"])?;
        let listing = place.files(100)?;
        assert!(listing.is_whole);
        let order = ["a/b", "pay/viz/a.html", "pay/Flow.yaml", "pay/ui.yaml", "öde/a", "A.yaml", "b.yaml"];
        assert_eq!(paths(&listing), order);
        assert_eq!(listing.files[1].read_only, Some(ReadOnly::Generated));
        assert_eq!(listing.files[2].read_only, None);
        Ok(())
    }

    #[test]
    fn what_holds_no_graph_is_left_out() -> Outcome {
        let left_out =
            [".git/config", "app/node_modules/a/index.js", "target/CACHEDIR.TAG", "target/a", ".delurio-1.tmp"];
        let (_dir, place) = shop(&[&left_out[..], &["flow.yaml", ".github/ci.yml", "tree/.git"]].concat())?;
        assert_eq!(paths(&place.files(100)?), [".github/ci.yml", "flow.yaml"]);
        Ok(())
    }

    #[test]
    fn a_folder_with_more_than_the_most_gives_those_nearest_to_it() -> Outcome {
        let (_dir, place) = shop(&["a/b/c/deep.yaml", "a/near.yaml", "top.yaml"])?;
        let listing = place.files(2)?;
        assert_eq!((paths(&listing), listing.is_whole), (vec!["a/near.yaml", "top.yaml"], false));
        assert!(place.files(3)?.is_whole);
        Ok(())
    }

    #[test]
    fn a_folder_that_is_gone_is_an_error() -> Outcome {
        let (_dir, place) = shop(&[])?;
        assert_eq!(place.files(1)?, Listing { files: Vec::new(), is_whole: true });
        fs::remove_dir(place.path())?;
        assert_eq!(place.files(1).map_err(|error| error.kind()), Err(io::ErrorKind::NotFound));
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn a_link_to_a_file_is_listed_and_one_to_a_folder_is_not_walked() -> Outcome {
        use std::os::unix::fs::symlink;

        let (dir, place) = shop(&["pay/flow.yaml"])?;
        let at = |path: &str| place.path().join(path);
        fs::write(dir.path().join("beside.yaml"), "")?;
        symlink(dir.path().join("beside.yaml"), at("beside.yaml"))?;
        symlink("pay/flow.yaml", at("same.yaml"))?;
        symlink(place.path(), at("pay/up"))?;
        symlink("nothing", at("broken.yaml"))?;
        symlink(Path::new("/dev/null"), at("device.yaml"))?;

        let listing = place.files(100)?;
        assert_eq!(paths(&listing), ["pay/flow.yaml", "beside.yaml", "same.yaml"]);
        assert_eq!(listing.files[1].read_only, Some(ReadOnly::Outside));
        assert_eq!(listing.files[2].read_only, None);
        Ok(())
    }
}
