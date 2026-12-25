//! What judges each file of a folder: the version its nearest pin names, or nothing (F(desktop.local.edit) `judge`). Each
//! folder with a pin of its own has a server of its own, since a server reads one pin: this app's where that names this
//! app's version, or none, and else the pinned release's own, fetched when the cache has it not. A release from before
//! `delurio lsp` checks on save. This app's server judges nothing that is pinned to another version, unless the person
//! asks for it for this session.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Duration};

use delurio_check::child::Release;
use delurio_core::{
    check::VERSION,
    config,
    release::{self, FETCHED_SINCE, LSP_SINCE},
};
use delurio_desktop_source::{Pin, Pins};
use gpui_kit::{App, AppContext as _, Context, Entity, Global, SharedString, Task};

use crate::{
    answers,
    language::{Found, Language},
    panels::FilePanel,
    pinned::{Standing, Why},
    window::MainView,
    words::words,
};

pub use crate::pinned::NotFetched;

/// The cache the releases are kept in.
struct Releases(String);

impl Global for Releases {}

/// Has every window opened from now on run the releases kept in this cache, for the folders that pin them.
pub fn releases_in(cache: String, cx: &mut App) {
    cx.set_global(Releases(cache));
}

/// Fetches a release into the cache ([`releases_in`]), verified, or says why it cannot be had.
struct Fetch(Arc<FetchFn>);

type FetchFn = dyn Fn(&str) -> Result<(), NotFetched> + Send + Sync;

impl Global for Fetch {}

/// Has every window opened from now on fetch a pinned release that is not in the cache. `fetch` is called on a thread
/// where it may wait, from more than one window at once, and leaves the release in the cache only once it is whole and
/// verified.
pub fn fetch_with(fetch: impl Fn(&str) -> Result<(), NotFetched> + Send + Sync + 'static, cx: &mut App) {
    cx.set_global(Fetch(Arc::new(fetch)));
}

/// How long a pin must stay before its release is fetched: one being typed goes through others.
const PIN_STAYS: Duration = Duration::from_secs(1);

/// How often a release that could not be fetched offline is tried again: that it comes is how this app learns that the
/// computer is online.
const OFFLINE_AGAIN: Duration = Duration::from_secs(30);

/// What a pin asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Judge {
    /// This app's own server.
    App,
    /// That of the release of this version, kept here.
    Release(Release),
    /// This release's own check on save, as it has no server. This app's server gives the answers, and no finding.
    OnSave(Release),
    /// This app's own server in place of this version, for this session.
    SessionOwn(String),
    /// The release of this version, which is not here.
    Absent(String),
}

impl Judge {
    fn of(pin: &Pin, own_for_now: Option<&String>, cx: &App) -> Self {
        let Pin::Version(version) = pin else { return Self::App };
        if version == VERSION {
            return Self::App;
        }
        if own_for_now == Some(version) {
            return Self::SessionOwn(version.clone());
        }
        let kept = cx.try_global::<Releases>().and_then(|cache| release::kept(&cache.0, version));
        let Some(binary) = kept else { return Self::Absent(version.clone()) };
        let release = Release { version: version.clone(), binary: binary.into() };
        if is_before(version, LSP_SINCE) { Self::OnSave(release) } else { Self::Release(release) }
    }
}

fn is_before(version: &str, since: (u64, u64, u64)) -> bool {
    config::numbers(version).is_some_and(|numbers| numbers < since)
}

/// What judges a folder, from its start on.
struct Server {
    judge: Judge,
    /// None once it stopped, when it did not start, or while its release is not here.
    language: Option<Entity<Language>>,
    /// Why a release that is not here does not come; none while it is on its way.
    why: Option<Why>,
    /// Has the release come. It ends with this.
    _fetch: Option<Task<()>>,
}

/// What judges a window's files.
#[derive(Default)]
pub(crate) struct Judges {
    /// None until they are read: nothing is judged before.
    pins: Option<Pins>,
    /// By the folder whose pin asks for it, as [`Pins`] names one.
    servers: BTreeMap<String, Server>,
    /// The versions the person has this app's own stand for, by the folder that pins them.
    own_for_now: BTreeMap<String, String>,
    /// The last pin of each folder that could be read: one being typed cannot, for a while.
    known: BTreeMap<String, Pin>,
    reading: bool,
    read_again: bool,
}

impl Judges {
    /// What judges a file.
    pub(crate) fn of(&self, file: &str) -> Option<&Entity<Language>> {
        let (folder, _) = self.pins.as_ref()?.of(file);
        self.servers.get(folder)?.language.as_ref()
    }

    /// The folder whose pin a file is held to, or with none open the window's own, and what that pin comes to.
    pub(crate) fn standing(&self, file: Option<&str>) -> (&str, Standing) {
        let Some(pins) = &self.pins else { return ("", Standing::Quiet) };
        // the window's own holds a file of any name in it
        let (folder, pin) = pins.of(file.unwrap_or(config::FILE));
        let Some(server) = self.servers.get(folder) else { return (folder, Standing::Quiet) };
        let runs = server.language.is_some();
        let standing = match &server.judge {
            Judge::App if runs && *pin == Pin::None => Standing::Unpinned,
            Judge::Release(release) if runs => Standing::Other(release.version.clone()),
            Judge::Release(release) => Standing::Unavailable(release.version.clone(), Why::Stopped),
            Judge::OnSave(release) if runs => Standing::BeforeLsp(release.version.clone()),
            Judge::SessionOwn(version) if runs => Standing::SessionOwn(version.clone()),
            Judge::Absent(version) => match server.why {
                Some(why) => Standing::Unavailable(version.clone(), why),
                None => Standing::Fetching(version.clone()),
            },
            Judge::App | Judge::OnSave(_) | Judge::SessionOwn(_) => Standing::Quiet,
        };
        (folder, standing)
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

    /// Forgets a server that stopped. It is not started again until its pin is another, or the person asks. What is to
    /// be said of this app's own is given; a release's standing says it.
    pub(crate) fn stopped(&mut self, language: &Entity<Language>) -> Option<SharedString> {
        let mut servers = self.servers.iter_mut();
        let (folder, server) = servers.find(|(_, server)| server.language.as_ref() == Some(language))?;
        server.language = None;
        let is_release = matches!(server.judge, Judge::Release(_));
        (!is_release).then(|| not_judged(folder, &words!("Problems.checkerStopped")))
    }

    /// Takes the pins as they are now. What became of those that could be read before is given, in words.
    fn take_pins(&mut self, pins: Pins) -> Option<SharedString> {
        let mut changes = Vec::new();
        let is_first = self.pins.is_none();
        let now: Vec<_> = pins.all().map(|(folder, pin)| (folder.to_owned(), pin.clone())).collect();
        // one whose own pin is gone is held to the one above it
        let gone = self.known.keys().filter(|folder| pins.at(folder).is_none()).cloned();
        let gone: Vec<_> = gone.map(|folder| (folder.clone(), pins.of(&format!("{folder}/")).1.clone())).collect();
        for (folder, pin) in now.into_iter().chain(gone) {
            if pin == Pin::Broken {
                continue;
            }
            let before = self.known.get(&folder).cloned().or_else(|| {
                // and one that has its own only now was held to that
                let (above, _) = self.pins.as_ref()?.of(&format!("{folder}/"));
                self.known.get(above).cloned()
            });
            if !is_first && let Some(before) = before.filter(|before| *before != pin) {
                let of = if folder.is_empty() { String::new() } else { format!("{folder}: ") };
                changes.push(format!("{of}{}", words!("Pin.changed", from = name_of(&before), to = name_of(&pin))));
            }
            if pins.at(&folder).is_some() {
                self.known.insert(folder, pin);
            } else {
                self.known.remove(&folder);
            }
        }
        self.pins = Some(pins);
        (!changes.is_empty()).then(|| changes.join("\n").into())
    }
}

/// A pin as its change is said.
fn name_of(pin: &Pin) -> SharedString {
    match pin {
        Pin::Version(version) => version.clone().into(),
        Pin::None => words!("Pin.nameNone"),
        Pin::Broken => words!("Pin.nameBroken"),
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
            let own_for_now = self.judges.own_for_now.get(folder);
            pins.at(folder).is_some_and(|pin| Judge::of(pin, own_for_now, cx) == server.judge)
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
        self.keep_keyboard(cx);
        for language in end.values().filter_map(|server| server.language.as_ref()) {
            self.unsay(language);
        }
        if let Some(changed) = self.judges.take_pins(pins) {
            self.say_of_pin(Some(changed), cx);
        }
        self.watch_outside(cx);
        self.judge_all(cx);
    }

    /// Has the folder, and each file open in it, judged by what its pin asks for.
    fn judge_all(&mut self, cx: &mut Context<'_, Self>) {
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
        let judge = Judge::of(pin, self.judges.own_for_now.get(folder), cx);
        if let Judge::Absent(version) = &judge {
            let (why, fetch) = Self::fetch(folder, version, cx);
            self.judges.servers.insert(folder.to_owned(), Server { judge, language: None, why, _fetch: fetch });
            return;
        }
        let language = match Language::start(self.folder(), folder, &judge, cx) {
            Ok(Some(language)) => {
                cx.subscribe(&language, |view, language, news, cx| view.hear(&language, news, cx)).detach();
                Some(language)
            }
            Ok(None) => return,
            // the standing of one with no server says that it does not run
            Err(_) if matches!(judge, Judge::Release(_)) => None,
            Err(error) => {
                self.say(not_judged(folder, &error.to_string()), cx);
                None
            }
        };
        self.judges.servers.insert(folder.to_owned(), Server { judge, language, why: None, _fetch: None });
    }

    /// Has a release come for the folder that pins it, or says why none will.
    fn fetch(folder: &str, version: &str, cx: &Context<'_, Self>) -> (Option<Why>, Option<Task<()>>) {
        if is_before(version, FETCHED_SINCE) {
            return (Some(Why::TooOld), None);
        }
        let Some(Fetch(fetch)) = cx.try_global::<Fetch>() else { return (Some(Why::NoFetch), None) };
        let (fetch, folder, version) = (fetch.clone(), folder.to_owned(), version.to_owned());
        let task = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(PIN_STAYS).await;
            loop {
                let fetched = cx.background_spawn({
                    let (fetch, version) = (fetch.clone(), version.clone());
                    async move { fetch(&version) }
                });
                let fetched = fetched.await;
                let told = view.update(cx, |view, cx| view.fetched(&folder, &version, fetched, cx));
                if told.is_err() || fetched != Err(NotFetched::Offline) {
                    break;
                }
                cx.background_executor().timer(OFFLINE_AGAIN).await;
            }
        });
        (None, Some(task))
    }

    /// Takes what came of fetching a release.
    fn fetched(&mut self, folder: &str, version: &str, came: Result<(), NotFetched>, cx: &mut Context<'_, Self>) {
        let Some(server) = self.judges.servers.get_mut(folder) else { return };
        if !matches!(&server.judge, Judge::Absent(absent) if absent == version) {
            return;
        }
        let is_kept = cx.try_global::<Releases>().is_some_and(|cache| release::kept(&cache.0, version).is_some());
        let why = match came {
            Ok(()) if is_kept => return self.judge_again(folder, cx),
            Ok(()) => NotFetched::Failed,
            Err(why) => why,
        };
        let why = Some(Why::NotFetched(why));
        if server.why != why {
            server.why = why;
            self.judged_anew(cx);
        }
    }

    /// Starts anew what judges a folder.
    fn judge_again(&mut self, folder: &str, cx: &mut Context<'_, Self>) {
        self.keep_keyboard(cx);
        if let Some(Server { language: Some(language), .. }) = self.judges.servers.remove(folder) {
            self.unsay(&language);
        }
        self.judge_all(cx);
    }

    /// F(desktop.local.edit) `TRY_AGAIN`: the fetch, or the release that stopped.
    pub(crate) fn try_again(&mut self, folder: &str, cx: &mut Context<'_, Self>) {
        self.judge_again(folder, cx);
    }

    /// F(desktop.local.edit) `CHECK_AS_OWN`: has this app's own version stand for the pinned one, for as long as the
    /// window is open and that is the pin.
    pub(crate) fn check_as_own(&mut self, folder: &str, cx: &mut Context<'_, Self>) {
        let pin = self.judges.pins.as_ref().and_then(|pins| pins.at(folder));
        if let Some(Pin::Version(version)) = pin.cloned() {
            self.judges.own_for_now.insert(folder.to_owned(), version);
        }
        self.judge_again(folder, cx);
    }
}

/// Whether a file, by its path, is one that pins a version.
pub(crate) fn is_pin_file(path: &str) -> bool {
    path.rsplit('/').next() == Some(config::FILE)
}

/// Says that the findings of a folder, by its path from the window's, are not shown, and why.
fn not_judged(folder: &str, why: &str) -> SharedString {
    if folder.is_empty() {
        words!("Problems.thisNotChecked", why = why)
    } else {
        words!("Problems.folderNotChecked", folder = folder, why = why)
    }
}
