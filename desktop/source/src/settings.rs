//! What the person set in the app, kept in one TOML file they can read and write themselves. A change writes the keys it
//! changes and leaves all else as it stands: their comments, and keys that this app does not know.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use toml_edit::{Array, DocumentMut, Item, Value, value};

use crate::{Origin, save};

/// The language the app speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    /// The system's, where the app speaks it, or else English.
    #[default]
    System,
    /// English.
    English,
    /// Turkish.
    Turkish,
}

/// The theme the app is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    /// The system's, and it changes with it.
    #[default]
    System,
    /// The light one.
    Light,
    /// The dark one.
    Dark,
}

/// Whether the app downloads the versions of delurio that repositories pin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Downloads {
    /// It does.
    #[default]
    On,
    /// It opens no connection.
    Off,
}

/// A setting that is one of several words.
trait Choice: Copy + PartialEq + 'static {
    const KEY: &str;
    /// Each value, by the word the file has for it.
    const WORDS: &[(&str, Self)];

    fn of(word: &str) -> Option<Self> {
        Self::WORDS.iter().find(|(known, _)| *known == word).map(|(_, choice)| *choice)
    }

    fn word(self) -> &'static str {
        Self::WORDS.iter().find(|(_, choice)| *choice == self).map_or("system", |(word, _)| word)
    }
}

impl Choice for Language {
    const KEY: &str = "language";
    const WORDS: &[(&str, Self)] = &[("system", Self::System), ("en", Self::English), ("tr", Self::Turkish)];
}

impl Choice for Theme {
    const KEY: &str = "theme";
    const WORDS: &[(&str, Self)] = &[("system", Self::System), ("light", Self::Light), ("dark", Self::Dark)];
}

impl Choice for Downloads {
    const KEY: &str = "downloads";
    const WORDS: &[(&str, Self)] = &[("on", Self::On), ("off", Self::Off)];
}

/// What the person set. What they did not set is the default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The language the app speaks.
    pub language: Language,
    /// The theme it is drawn in.
    pub theme: Theme,
    /// The folders whose own copy of delurio may run, by their paths with no link in them.
    pub trusted: BTreeSet<String>,
    /// Whether the versions that repositories pin are downloaded.
    pub downloads: Downloads,
    /// Where from. It is changed in the file alone.
    pub releases: Origin,
}

/// What of the file was not taken, and why. All of it is still in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// This app has no such key.
    Unknown(String),
    /// The key's value is none it can have, so it has its default.
    Broken(String),
    /// The file is no TOML from this line on, counted from 1. Every setting has its default.
    NotToml(usize),
    /// A later version of the app wrote the file. Every setting has its default, and none is written.
    Later,
    /// The system does not give the file, for this reason. Every setting has its default, and none is written.
    Unread(io::ErrorKind),
}

/// The form of the file, which its `version` says.
const VERSION: i64 = 1;
const VERSION_KEY: &str = "version";
const TRUSTED_KEY: &str = "trusted_folders";
const MIRROR_KEY: &str = "releases_mirror";

/// The file that keeps them.
#[derive(Clone, Debug)]
pub struct SettingsFile {
    path: PathBuf,
}

impl SettingsFile {
    /// The file at `path`, which need not be there, what it sets, and what of it was not taken.
    #[must_use]
    pub fn open(path: PathBuf) -> (Self, Settings, Vec<Problem>) {
        let (settings, problems) = match read(&path) {
            Ok(document) => understand(&document),
            Err(problem) => (Settings::default(), vec![problem]),
        };
        (Self { path }, settings, problems)
    }

    /// Where the file is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes what differs between the two into the file as it is by now, in one move. A file that is no TOML is kept
    /// beside the new one, under the name this gives.
    ///
    /// # Errors
    ///
    /// The system's error when the file cannot be read or written, and [`Unsupported`](io::ErrorKind::Unsupported) when
    /// a later version of the app wrote it. It is then as it was.
    pub fn save(&self, before: &Settings, now: &Settings) -> io::Result<Option<PathBuf>> {
        // a link, as those who keep their settings in a repository have, stays one
        let is_link = fs::symlink_metadata(&self.path).is_ok_and(|file| file.is_symlink());
        let path = if is_link { fs::canonicalize(&self.path)? } else { self.path.clone() };
        save::create_private(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let (mut document, aside) = match read(&path) {
            Ok(document) if is_later(&document) => return Err(io::ErrorKind::Unsupported.into()),
            Ok(document) => (document, None),
            Err(Problem::Unread(kind)) => return Err(kind.into()),
            Err(_) => (DocumentMut::new(), Some(set_aside(&path)?)),
        };
        if document.get(VERSION_KEY).and_then(Item::as_integer) != Some(VERSION) {
            put(&mut document, VERSION_KEY, VERSION.into());
        }
        write(&mut document, before.language, now.language);
        write(&mut document, before.theme, now.theme);
        write(&mut document, before.downloads, now.downloads);
        write_trusted(&mut document, &before.trusted, &now.trusted);
        save::put(&path, document.to_string().as_bytes())?;
        Ok(aside)
    }
}

fn read(path: &Path) -> Result<DocumentMut, Problem> {
    let text = match fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|error| {
            let valid = &error.as_bytes()[..error.utf8_error().valid_up_to()];
            Problem::NotToml(line_at(valid))
        })?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(Problem::Unread(error.kind())),
    };
    text.parse().map_err(|error: toml_edit::TomlError| {
        let at = error.span().map_or(0, |span| span.start.min(text.len()));
        Problem::NotToml(line_at(&text.as_bytes()[..at]))
    })
}

/// The line that comes after these bytes, from 1.
fn line_at(before: &[u8]) -> usize {
    before.split(|byte| *byte == b'\n').count()
}

fn is_later(document: &DocumentMut) -> bool {
    document.get(VERSION_KEY).and_then(Item::as_integer).is_some_and(|version| version > VERSION)
}

fn understand(document: &DocumentMut) -> (Settings, Vec<Problem>) {
    if is_later(document) {
        return (Settings::default(), vec![Problem::Later]);
    }
    let (mut settings, mut problems) = (Settings::default(), Vec::new());
    for (key, item) in document.iter() {
        let is_taken = match key {
            VERSION_KEY => item.as_integer() == Some(VERSION),
            Language::KEY => take(item, &mut settings.language),
            Theme::KEY => take(item, &mut settings.theme),
            Downloads::KEY => take(item, &mut settings.downloads),
            MIRROR_KEY => take_mirror(item, &mut settings.releases),
            TRUSTED_KEY => take_trusted(item, &mut settings.trusted),
            _ => {
                problems.push(Problem::Unknown(key.to_owned()));
                continue;
            }
        };
        if !is_taken {
            problems.push(Problem::Broken(key.to_owned()));
        }
    }
    (settings, problems)
}

/// Takes a key's value. False when it is none of the setting's.
fn take<T: Choice>(item: &Item, setting: &mut T) -> bool {
    let choice = item.as_str().and_then(T::of);
    *setting = choice.unwrap_or(*setting);
    choice.is_some()
}

/// Takes the mirror. False when it is none.
fn take_mirror(item: &Item, releases: &mut Origin) -> bool {
    let mirror = item.as_str().and_then(Origin::mirror);
    let is_taken = mirror.is_some();
    *releases = mirror.unwrap_or_default();
    is_taken
}

/// Takes the folders trusted. One that is no whole path has none of them trusted.
fn take_trusted(item: &Item, trusted: &mut BTreeSet<String>) -> bool {
    let folder = |value: &Value| value.as_str().filter(|path| Path::new(path).is_absolute()).map(str::to_owned);
    let folders = item.as_array().and_then(|folders| folders.iter().map(folder).collect());
    let is_taken = folders.is_some();
    *trusted = folders.unwrap_or_default();
    is_taken
}

/// Adds and takes out what changed alone: a folder taken out of the file by hand meanwhile does not come back.
fn write_trusted(document: &mut DocumentMut, before: &BTreeSet<String>, now: &BTreeSet<String>) {
    if before == now {
        return;
    }
    let Some(folders) = document.get_mut(TRUSTED_KEY).and_then(Item::as_array_mut) else {
        return put(document, TRUSTED_KEY, now.iter().collect::<Array>().into());
    };
    folders.retain(|folder| folder.as_str().is_none_or(|path| now.contains(path) || !before.contains(path)));
    for new in now.difference(before) {
        if !folders.iter().any(|folder| folder.as_str() == Some(new)) {
            folders.push(new);
        }
    }
}

fn write<T: Choice>(document: &mut DocumentMut, before: T, now: T) {
    if before != now {
        put(document, T::KEY, now.word().into());
    }
}

/// Gives a key its value, and leaves what stands round it.
fn put(document: &mut DocumentMut, key: &str, new: toml_edit::Value) {
    match document.get_mut(key) {
        Some(Item::Value(old)) => {
            let decor = old.decor().clone();
            *old = new;
            *old.decor_mut() = decor;
        }
        _ => {
            document.insert(key, value(new));
        }
    }
}

/// Copies a file that is no TOML to a name of its own beside it.
fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let mut old = fs::File::open(path)?;
    let name = |n: u32| {
        let mut name = path.as_os_str().to_owned();
        name.push(if n == 0 { ".broken".to_owned() } else { format!(".broken-{n}") });
        PathBuf::from(name)
    };
    for aside in (0..).map(name) {
        match fs::File::create_new(&aside) {
            Ok(mut new) => {
                io::copy(&mut old, &mut new)?;
                new.sync_all()?;
                return Ok(aside);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    const TURKISH: Settings = Settings {
        language: Language::Turkish,
        theme: Theme::System,
        trusted: BTreeSet::new(),
        downloads: Downloads::On,
        releases: Origin::GitHub,
    };

    fn file(text: &str) -> io::Result<(tempfile::TempDir, PathBuf)> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("desktop.toml");
        fs::write(&path, text)?;
        Ok((dir, path))
    }

    #[test]
    fn with_no_file_all_is_the_default_and_the_first_change_makes_one() -> Outcome {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("delurio/desktop.toml");
        let (file, settings, problems) = SettingsFile::open(path.clone());
        assert_eq!((&settings, problems), (&Settings::default(), vec![]));
        assert!(!path.exists(), "nothing is written before the person changes something");

        assert_eq!(file.save(&settings, &TURKISH)?, None);
        assert_eq!(fs::read_to_string(&path)?, "version = 1\nlanguage = \"tr\"\n");
        assert_eq!(SettingsFile::open(path).1, TURKISH);
        Ok(())
    }

    #[test]
    fn what_cannot_be_taken_has_its_default_and_is_said() -> Outcome {
        let (unknown, broken) =
            (|key: &str| Problem::Unknown(key.to_owned()), |key: &str| Problem::Broken(key.to_owned()));
        let dark = || Settings { theme: Theme::Dark, ..Settings::default() };
        for (text, settings, problems) in [
            ("language = \"tr\"", TURKISH, vec![]),
            ("version = 1\ntheme = \"dark\"\nfont = 3\n[keys]\na = 1", dark(), vec![unknown("font"), unknown("keys")]),
            ("language = \"xx\"\ntheme = \"dark\"", dark(), vec![broken("language")]),
            ("language = 5\ntheme = [\"dark\"]", Settings::default(), vec![broken("language"), broken("theme")]),
            ("trusted_folders = [\"/shop\", \"pay\"]", Settings::default(), vec![broken("trusted_folders")]),
            ("trusted_folders = \"/shop\"", Settings::default(), vec![broken("trusted_folders")]),
            ("downloads = \"no\"", Settings::default(), vec![broken("downloads")]),
            ("releases_mirror = \"http://mirror.example\"", Settings::default(), vec![broken("releases_mirror")]),
            ("version = \"one\"\ntheme = \"dark\"", dark(), vec![broken("version")]),
            ("theme = \"dark\"\n\nlanguage = ", Settings::default(), vec![Problem::NotToml(3)]),
            ("version = 2\ntheme = \"dark\"", Settings::default(), vec![Problem::Later]),
        ] {
            let (_dir, path) = file(text)?;
            let (_, taken, said) = SettingsFile::open(path.clone());
            assert_eq!((taken, said), (settings, problems), "{text}");
            assert_eq!(fs::read_to_string(path)?, text, "reading writes nothing");
        }
        Ok(())
    }

    #[test]
    fn a_change_leaves_all_else_as_the_person_wrote_it() -> Outcome {
        let written =
            "# mine\nversion = 1\ntheme = 'dusk' # one day\n\nfont = \"Iosevka\"\n[keys]\nsave = \"ctrl-s\"\n";
        let (_dir, path) = file(written)?;
        let (file, settings, _) = SettingsFile::open(path.clone());

        file.save(&settings, &TURKISH)?;
        let now = fs::read_to_string(&path)?;
        assert_eq!(now, written.replace("[keys]", "language = \"tr\"\n[keys]"), "the broken value stays too");

        // written meanwhile in another program
        fs::write(&path, now.replace("Iosevka", "Fira"))?;
        file.save(&TURKISH, &Settings { theme: Theme::Dark, ..TURKISH })?;
        let now = fs::read_to_string(&path)?;
        assert!(now.contains("theme = \"dark\" # one day") && now.contains("Fira") && now.contains("# mine"), "{now}");
        Ok(())
    }

    #[test]
    fn downloads_are_turned_off_and_the_mirror_stays() -> Outcome {
        let written = "releases_mirror = \"https://mirror.example/delurio\" # ours\n";
        let (_dir, path) = file(written)?;
        let (file, before, problems) = SettingsFile::open(path.clone());
        assert_eq!(problems, []);
        assert_eq!(before.releases, Origin::Web("https://mirror.example/delurio".to_owned()));
        file.save(&before, &Settings { downloads: Downloads::Off, ..before.clone() })?;
        let now = fs::read_to_string(&path)?;
        assert!(now.contains(written) && now.contains("downloads = \"off\""), "{now}");
        assert_eq!(SettingsFile::open(path).1, Settings { downloads: Downloads::Off, ..before });
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn a_folder_is_trusted_and_that_is_taken_back() -> Outcome {
        let written = "trusted_folders = [\n  \"/pay\", # ours\n]\n";
        let (_dir, path) = file(written)?;
        let (file, before, problems) = SettingsFile::open(path.clone());
        assert_eq!(problems, []);
        let mut both = before.clone();
        both.trusted.insert("/shop".to_owned());
        file.save(&before, &both)?;
        assert_eq!(SettingsFile::open(path.clone()).1, both);
        assert!(fs::read_to_string(&path)?.contains("# ours"));

        // one that was taken out by hand meanwhile stays out
        fs::write(&path, "trusted_folders = [\"/shop\"]\n")?;
        let mut more = both.clone();
        more.trusted.insert("/new".to_owned());
        file.save(&both, &more)?;
        let trusted = |path: &Path| SettingsFile::open(path.to_owned()).1.trusted.into_iter().collect::<Vec<_>>();
        assert_eq!(trusted(&path), ["/new", "/shop"]);
        file.save(&more, &before)?;
        assert_eq!(trusted(&path), <[String; 0]>::default());
        Ok(())
    }

    #[test]
    fn a_file_that_is_no_toml_is_kept_beside_the_new_one() -> Outcome {
        let (_dir, path) = file("theme = \n")?;
        let (file, settings, _) = SettingsFile::open(path.clone());
        let first = file.save(&settings, &TURKISH)?.ok_or("it is kept")?;
        assert_eq!(first, path.with_extension("toml.broken"), "named as the person named the file");
        assert_eq!(fs::read_to_string(&first)?, "theme = \n");
        assert_eq!(SettingsFile::open(path.clone()).1, TURKISH);

        fs::write(&path, [b'a', 0xff])?;
        assert_eq!(SettingsFile::open(path.clone()).2, [Problem::NotToml(1)]);
        let second = file.save(&settings, &TURKISH)?.ok_or("it is kept")?;
        assert_ne!(first, second);
        assert_eq!(fs::read(second)?, [b'a', 0xff]);
        Ok(())
    }

    #[test]
    fn a_later_versions_file_is_not_written() -> Outcome {
        let text = "version = 2\nlanguage = \"tr\"\n";
        let (_dir, path) = file(text)?;
        let refused = SettingsFile::open(path.clone()).0.save(&Settings::default(), &TURKISH);
        assert_eq!(refused.map_err(|error| error.kind()), Err(io::ErrorKind::Unsupported));
        assert_eq!(fs::read_to_string(path)?, text);
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn a_link_to_the_file_stays_one() -> Outcome {
        let (dir, path) = file("theme = \"dark\"\n")?;
        let link = dir.path().join("link.toml");
        std::os::unix::fs::symlink(&path, &link)?;
        let (file, settings, _) = SettingsFile::open(link.clone());
        file.save(&settings, &Settings { language: Language::Turkish, ..settings.clone() })?;
        assert!(fs::symlink_metadata(&link)?.is_symlink());
        assert!(fs::read_to_string(path)?.contains("language = \"tr\""));
        Ok(())
    }
}
