//! What judges each file of a folder: the version its nearest pin names, or nothing (F(desktop.local.edit) `judge`). Each
//! folder with a pin of its own has a server of its own, since a server reads one pin: this app's where that names this
//! app's version, or none, and else the pinned release's own, when the cache has it. This app's server judges nothing
//! that is pinned to another version, and says so.

use std::{collections::BTreeMap, path::PathBuf};

use delurio_core::{
    check::VERSION,
    config,
    release::{self, LSP_SINCE},
};
use delurio_desktop_source::{Pin, Pins};
use gpui_kit::{App, AppContext as _, Context, Entity, Global, SharedString};

use crate::{
    answers,
    language::{Found, Language},
    panels::FilePanel,
    window::MainView,
};

/// The cache the releases are kept in.
struct Releases(String);

impl Global for Releases {}

/// Has every window opened from now on run the releases kept in this cache, for the folders that pin them.
pub fn releases_in(cache: String, cx: &mut App) {
    cx.set_global(Releases(cache));
}

/// Which server a pin asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Judge {
    /// This app's own.
    App,
    /// That of the release of this version, kept here.
    Release { version: String, binary: PathBuf },
}

impl Judge {
    fn of(pin: &Pin, cx: &App) -> Self {
        let Pin::Version(version) = pin else { return Self::App };
        let has_server = version != VERSION && config::numbers(version).is_some_and(|numbers| numbers >= LSP_SINCE);
        let kept = || release::kept(&cx.try_global::<Releases>()?.0, version);
        match has_server.then(kept).flatten() {
            Some(binary) => Self::Release { version: version.clone(), binary: binary.into() },
            None => Self::App,
        }
    }
}

/// A folder's server, from its start on.
struct Server {
    judge: Judge,
    /// None once it stopped, or when it did not start.
    language: Option<Entity<Language>>,
}

/// What judges a window's files.
#[derive(Default)]
pub(crate) struct Judges {
    /// None until they are read: nothing is judged before.
    pins: Option<Pins>,
    /// By the folder whose pin asks for it, as [`Pins`] names one.
    servers: BTreeMap<String, Server>,
    reading: bool,
    read_again: bool,
}

impl Judges {
    /// What judges a file.
    pub(crate) fn of(&self, file: &str) -> Option<&Entity<Language>> {
        let (folder, _) = self.pins.as_ref()?.of(file);
        self.servers.get(folder)?.language.as_ref()
    }

    /// The folders above the window's own that its pin may be in.
    pub(crate) fn folders_above(&self) -> impl Iterator<Item = PathBuf> {
        self.pins.iter().flat_map(Pins::above).cloned()
    }

    /// Every server that runs.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Entity<Language>> {
        self.servers.values().filter_map(|server| server.language.as_ref())
    }

    /// What was found in every file by what judges it, in the files' order.
    pub(crate) fn found<'a>(&'a self, cx: &'a App) -> Vec<(&'a str, &'a [Found])> {
        let found = self.all().flat_map(|language| language.read(cx).all_found().map(move |found| (language, found)));
        // a server also reads the folders within its own that have a pin of theirs
        let mut found: Vec<_> =
            found.filter(|(language, (file, _))| self.of(file) == Some(*language)).map(|(_, found)| found).collect();
        found.sort_by_key(|(file, _)| *file);
        found
    }

    /// Forgets a server that stopped, and says so. It is not started again until its pin is another.
    pub(crate) fn stopped(&mut self, language: &Entity<Language>) -> Option<SharedString> {
        let (folder, server) =
            self.servers.iter_mut().find(|(_, server)| server.language.as_ref() == Some(language))?;
        server.language = None;
        let why = if server.judge == Judge::App { "the checker stopped" } else { "stopped" };
        Some(not_judged(folder, &server.judge, why))
    }
}

impl MainView {
    /// Reads the folder's pins, and has each file judged as they say. What is typed in a `delurio.yaml` counts at once.
    pub(crate) fn read_pins(&mut self, cx: &mut Context<'_, Self>) {
        if !Language::can_start(cx) {
            return;
        }
        if self.judges.reading {
            self.judges.read_again = true;
            return;
        }
        self.judges.reading = true;
        // a server is told of the files in the folder only, and its pin may be above it
        for above in self.judges.folders_above() {
            if let Some(file) = above.join(config::FILE).to_str() {
                self.judges.all().for_each(|language| language.read(cx).changed_above(file));
            }
        }
        let folder = self.folder().clone();
        let open = self.files().iter().map(|file| file.read(cx));
        let edited = open.filter(|file| is_pin_file(file.path())).map(|file| (file.path().clone(), file.text(cx)));
        let edited: Vec<_> = edited.map(|(path, text)| (path, text.to_string())).collect();
        let read = cx.background_spawn(async move {
            Pins::read(&folder, edited.iter().map(|(path, text)| (path.as_ref(), text.clone())))
        });
        cx.spawn(async move |view, cx| {
            let pins = read.await;
            // a window closed meanwhile judges nothing
            let _ = view.update(cx, |view, cx| {
                view.judges.reading = false;
                view.follow_pins(pins, cx);
                if std::mem::take(&mut view.judges.read_again) {
                    view.read_pins(cx);
                }
            });
        })
        .detach();
    }

    /// The same, when this file is one that pins a version.
    pub(crate) fn read_pins_of(&mut self, file: &Entity<FilePanel>, cx: &mut Context<'_, Self>) {
        if is_pin_file(file.read(cx).path()) {
            self.read_pins(cx);
        }
    }

    /// The same, when one of these may hold a pin.
    pub(crate) fn read_pins_after(&mut self, changed: &[PathBuf], cx: &mut Context<'_, Self>) {
        let Some(pins) = &self.judges.pins else { return };
        if !pins.may_change(self.folder(), changed) {
            return;
        }
        self.read_pins(cx);
    }

    fn follow_pins(&mut self, pins: Pins, cx: &mut Context<'_, Self>) {
        let is_same = |(folder, server): (&String, &Server)| {
            pins.at(folder).is_some_and(|pin| Judge::of(pin, cx) == server.judge)
        };
        // a release may have come into the cache since
        if self.judges.pins.as_ref() == Some(&pins) && self.judges.servers.iter().all(is_same) {
            return;
        }
        // a server whose pin is another, or gone, ends as it is dropped, and what it said goes with it
        let (stay, end): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut self.judges.servers)
            .into_iter()
            .partition(|(folder, server)| is_same((folder, server)));
        self.judges.servers = stay;
        for language in end.values().filter_map(|server| server.language.as_ref()) {
            self.unsay(language);
        }
        self.judges.pins = Some(pins);
        self.watch_outside(cx);
        // the folder's own, whether or not a file of it is open: its check finds what is in the others
        self.start_judge("", cx);
        for file in self.files().to_vec() {
            self.judge_file(&file, cx);
        }
        self.judged_anew(cx);
    }

    /// Has a file judged by the version its pin names, and by no other.
    pub(crate) fn judge_file(&mut self, file: &Entity<FilePanel>, cx: &mut Context<'_, Self>) {
        let path = file.read(cx).path().clone();
        let Some(pins) = &self.judges.pins else { return };
        let folder = pins.of(&path).0.to_owned();
        self.start_judge(&folder, cx);
        let judge = self.judges.of(&path).cloned();
        for other in self.judges.all().filter(|other| Some(*other) != judge.as_ref()).cloned().collect::<Vec<_>>() {
            other.update(cx, |language, _| language.close(&path));
        }
        if let Some(language) = &judge {
            answers::give(file, language, cx.weak_entity(), cx);
        }
        self.show_text_to_language(file, cx);
        self.show_found(file, cx);
    }

    /// Starts the server for a folder with a pin, unless it was started before.
    fn start_judge(&mut self, folder: &str, cx: &mut Context<'_, Self>) {
        let Some(pin) = self.judges.pins.as_ref().and_then(|pins| pins.at(folder)) else { return };
        if self.judges.servers.contains_key(folder) {
            return;
        }
        let judge = Judge::of(pin, cx);
        let language = match Language::start(self.folder(), folder, &judge, cx) {
            Ok(Some(language)) => {
                cx.subscribe(&language, |view, language, news, cx| view.hear(&language, news, cx)).detach();
                Some(language)
            }
            Ok(None) => return,
            Err(error) => {
                self.say(not_judged(folder, &judge, &error.to_string()), cx);
                None
            }
        };
        self.judges.servers.insert(folder.to_owned(), Server { judge, language });
    }
}

/// Whether a file, by its path, is one that pins a version.
pub(crate) fn is_pin_file(path: &str) -> bool {
    path.rsplit('/').next() == Some(config::FILE)
}

/// Says that the findings of a folder, by its path from the window's, are not shown, and why.
fn not_judged(folder: &str, judge: &Judge, why: &str) -> SharedString {
    let what = if folder.is_empty() { "This folder" } else { folder };
    match judge {
        Judge::App => format!("{what} isn't checked: {why}. Open it again to check it."),
        Judge::Release { version, .. } => format!("{what} isn't checked: {version}, which it pins, {why}."),
    }
    .into()
}
