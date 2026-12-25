//! Which version judges the folder (F(lsp.serve) `readingPin`; the desktop plan's §5.3): the repository's one pin,
//! `delurio:` in the project's file (SPEC.md §14, d-1217-63 and d-1217-75), read as data, through the editor's buffers
//! (an edit there is a pin change too, F(lsp.serve) `PIN_CHANGED`). Nothing of the folder runs, and no other version
//! is fetched: a folder pinned to another version is served nothing but the words that name the version to start.

use std::sync::Arc;

use delurio_check::request::Settings;
use delurio_core::check::{CheckResult, Level, VERSION};
use delurio_core::config::{self, App, Config, DEFAULT_BASELINE, LoadError};
use delurio_core::nodepath::join2;
use delurio_core::sources::{self, Sources};

use crate::Judging;

/// the folder's pin, as the server reads it
#[derive(Debug, Clone, PartialEq)]
pub enum Pin {
    /// `pinOwn`: the project's file pins this server's version
    Own(Config),
    /// `pinOther`: it pins another
    Other(Config),
    /// `noPin`: no project's file up to the repository's root, or the folder is in no repository
    None,
    /// the project's file cannot be read (an error of the rule `load`, as every command says it): its pin is not known,
    /// so the folder is judged by no version until it can be read
    Broken(LoadError),
}

/// the pin of the workspace folder `folder`, read through `sources` (the editor's buffers over the disk)
pub fn read(folder: &str, sources: Arc<dyn Sources>) -> Pin {
    sources::reading(sources, || match config::find(folder) {
        None => Pin::None,
        Some(file) => match config::read(&file) {
            Ok(config) if config.version == VERSION => Pin::Own(config),
            Ok(config) => Pin::Other(config),
            Err(e) => Pin::Broken(e),
        },
    })
}

impl Pin {
    /// the file that holds it, where there is one
    pub fn file(&self) -> Option<&str> {
        match self {
            Pin::Own(c) | Pin::Other(c) => Some(&c.file),
            Pin::Broken(e) => Some(&e.file),
            Pin::None => None,
        }
    }

    /// what a folder served is checked as: its graphs folder (the project's file's first, else the workspace folder),
    /// and the settings `delurio check` takes from the file where no flag gives them (`project::with_settings`); None
    /// for a folder not served
    pub fn served(&self, folder: &str, judging: &Judging) -> Option<(String, Settings)> {
        match self {
            Pin::Other(_) if *judging == Judging::Pinned => None,
            Pin::Own(config) | Pin::Other(config) => {
                let root = config.graph_folders().into_iter().next().unwrap_or_else(|| folder.to_string());
                Some((root, settings_of(config)))
            }
            Pin::None => Some((folder.to_string(), Settings { app: Some(folder.to_string()), ..Settings::default() })),
            Pin::Broken(_) => None,
        }
    }

    /// the one finding a folder not served gets (F(lsp.serve) `refusing`): on the pin's line, the pinned version, the
    /// server's, and to start the pinned version's server; or, for a file that cannot be read, its error
    pub fn refusal(&self) -> Option<CheckResult> {
        let (file, at, rule, level, message) = match self {
            Pin::Other(c) => (&c.file, c.version_at, "pin", Level::Warning, other_words(c)),
            Pin::Broken(e) => (
                &e.file,
                e.at,
                "load",
                Level::Error,
                format!("{}: its pin cannot be read, so no version checks this folder", words(&e.message)),
            ),
            Pin::Own(_) | Pin::None => return None,
        };
        Some(CheckResult {
            rule: rule.to_string(),
            level,
            file: file.clone(),
            line: at.line,
            column: at.column,
            message,
            graph: String::new(),
            element: "pin".to_string(),
            notes: Vec::new(),
            baseline_state: None,
        })
    }

    /// the `window/showMessage` a folder pinned to another version gets once (F(lsp.serve) `refusing`); a project's
    /// file that cannot be read is named from the workspace folder `folder`
    pub fn message(&self, folder: &str) -> Option<String> {
        match self {
            Pin::Other(c) => Some(other_words(c)),
            Pin::Broken(e) => {
                Some(format!("delurio lsp {VERSION}: {}: {}", config::shown(folder, &e.file), words(&e.message)))
            }
            Pin::Own(_) | Pin::None => None,
        }
    }
}

/// a load error's words, to be followed by more: without the colon a YAML parser's message ends on (where its own
/// excerpt of the text would follow)
fn words(message: &str) -> &str {
    message.trim_end_matches(':')
}

fn other_words(c: &Config) -> String {
    format!(
        "this folder pins {}; this server is {VERSION}: start the pinned version's server (delurio {} lsp)",
        c.version, c.version
    )
}

/// `check`'s settings from the project's file: `check.strict`, `check.baseline` (or delurio.baseline.sarif beside the
/// file, where it exists), `check.app` (the file's folder where it names none)
fn settings_of(config: &Config) -> Settings {
    let beside = join2(&config.dir, DEFAULT_BASELINE);
    let baseline = match &config.baseline {
        Some(b) => Some(config.path(b)),
        None => sources::is_file(&beside).then_some(beside),
    };
    let app = match &config.app {
        Some(App::None) => None,
        Some(App::Folder(f)) => Some(config.path(f)),
        None => Some(config.dir.clone()),
    };
    Settings { app, strict: config.strict == Some(true), baseline }
}
