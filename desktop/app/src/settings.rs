//! The person's settings, `desktop.toml` ([`SettingsFile`]): applied as the app starts and as they change, and written
//! where they were read. What of the file cannot be used is said, and stays in the file.

use std::{io, path::PathBuf};

use delurio_desktop_source::{Language, Problem, Settings, SettingsFile};
use gpui_kit::{App, BorrowAppContext as _, Global, SharedString};

use crate::{
    commands, folders, instance,
    start::shown,
    theme,
    words::{self, words},
};

/// What the last change came to, when the file did not take it as it is.
enum Outcome {
    /// The file was no TOML, and is kept under this name.
    SetAside(PathBuf),
    /// It could not be written.
    NotKept(io::Error),
}

#[derive(Default)]
pub(crate) struct Known {
    settings: Settings,
    file: Option<SettingsFile>,
    problems: Vec<Problem>,
    outcome: Option<Outcome>,
    /// What the system speaks.
    system: words::Language,
    /// Whether a folder's window has said what is wrong with the file.
    is_said: bool,
}

impl Global for Known {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Known::default());
}

/// Where this person's settings are, by the environment.
#[must_use]
pub fn place() -> Option<PathBuf> {
    instance::config_folder().map(|folder| folder.join("desktop.toml"))
}

/// Speaks the system's language from now on, unless the person chose one. Without it that is English.
pub fn follow_system_language(cx: &mut App) {
    let system = sys_locale::get_locale().map_or_default(|locale| words::Language::of_locale(&locale));
    cx.global_mut::<Known>().system = system;
    speak(cx);
}

/// Takes the settings from this file, which need not be there, and keeps them there from now on.
pub fn keep_in(path: PathBuf, cx: &mut App) {
    let (file, settings, problems) = SettingsFile::open(path);
    if !problems.is_empty() {
        // no key by its name: the person may have put anything there
        log::warn!("parts of the settings file that cannot be used: {}", problems.len());
    }
    let theme = settings.theme;
    cx.update_global::<Known, _>(|known, _| {
        *known = Known { settings, file: Some(file), problems, system: known.system, ..Known::default() };
    });
    theme::choose(theme, cx);
    speak(cx);
}

/// The settings in use.
#[must_use]
pub fn now(cx: &App) -> Settings {
    cx.global::<Known>().settings.clone()
}

/// Whether the person trusts a folder to run its own copy of delurio.
pub(crate) fn trusts(folder: &str, cx: &App) -> bool {
    cx.global::<Known>().settings.trusted.contains(folder)
}

/// Changes the settings, everywhere at once and in the file.
pub(crate) fn change(change: impl FnOnce(&mut Settings), cx: &mut App) {
    let before = now(cx);
    let mut settings = before.clone();
    change(&mut settings);
    if settings == before {
        return;
    }
    cx.update_global::<Known, _>(|known, _| {
        known.settings = settings.clone();
        let Some(file) = &known.file else { return };
        match file.save(&before, &settings) {
            Ok(aside) => {
                known.outcome = aside.map(Outcome::SetAside);
                // a value that was broken may be the one that changed
                known.problems = SettingsFile::open(file.path().to_owned()).2;
            }
            // said already, as what is wrong with the file
            Err(_) if matches!(known.problems[..], [Problem::Later | Problem::Unread(_)]) => {}
            Err(error) => {
                log::warn!("the settings were not written: {error}");
                known.outcome = Some(Outcome::NotKept(error));
            }
        }
    });
    if settings.theme != before.theme {
        theme::choose(settings.theme, cx);
    }
    if settings.downloads != before.downloads {
        for (_, view) in folders::all(cx) {
            view.update(cx, super::window::MainView::follow_downloads);
        }
    }
    if settings.trusted != before.trusted {
        for (_, view) in folders::all(cx) {
            view.update(cx, super::window::MainView::follow_trust);
        }
    }
    speak(cx);
}

/// Has all that is on screen speak the language the settings come to.
fn speak(cx: &mut App) {
    let known = cx.global::<Known>();
    let language = match known.settings.language {
        Language::System => known.system,
        Language::English => words::Language::English,
        Language::Turkish => words::Language::Turkish,
    };
    if language != words::language() {
        words::speak(language);
        for (_, view) in folders::all(cx) {
            view.update(cx, super::window::MainView::speak_anew);
        }
        cx.refresh_windows();
    }
    // the system's menu bar keeps the names and the marks it was given
    commands::set_system_menus(cx);
}

/// What is wrong with the file, a sentence or more each. Empty when all of it is in use.
pub(crate) fn said(cx: &App) -> Vec<SharedString> {
    let known = cx.global::<Known>();
    let Some(file) = &known.file else { return Vec::new() };
    let file = shown(file.path());
    let mut said = Vec::new();

    let keys = |of: fn(&Problem) -> Option<&String>| known.problems.iter().filter_map(of).cloned().collect::<Vec<_>>();
    let unknown = keys(|problem| if let Problem::Unknown(key) = problem { Some(key) } else { None });
    let broken = keys(|problem| if let Problem::Broken(key) = problem { Some(key) } else { None });
    for problem in &known.problems {
        match problem {
            Problem::NotToml(line) => said.push(words!("Settings.notToml", file = file, line = line)),
            Problem::Later => said.push(words!("Settings.later", file = file)),
            Problem::Unread(kind) => said.push(words!("Settings.unread", file = file, error = kind)),
            Problem::Unknown(_) | Problem::Broken(_) => {}
        }
    }
    if !broken.is_empty() {
        said.push(words!("Settings.broken", file = file, keys = broken.join(", "), count = broken.len()));
    }
    if !unknown.is_empty() {
        said.push(words!("Settings.unknown", file = file, keys = unknown.join(", "), count = unknown.len()));
    }
    match &known.outcome {
        Some(Outcome::SetAside(aside)) => {
            said.push(words!("Settings.setAside", file = file, aside = shown(aside)));
        }
        Some(Outcome::NotKept(error)) => said.push(words!("Settings.notKept", file = file, error = error)),
        None => {}
    }
    said
}

/// The same for a folder's window, which says it once: the next one has nothing new to say.
pub(crate) fn said_once(cx: &mut App) -> Option<SharedString> {
    let said = said(cx);
    if said.is_empty() || std::mem::replace(&mut cx.global_mut::<Known>().is_said, true) {
        return None;
    }
    Some(said.join(" ").into())
}

/// The file they are kept in, as people write it.
pub(crate) fn file(cx: &App) -> Option<String> {
    cx.global::<Known>().file.as_ref().map(|file| shown(file.path()))
}
