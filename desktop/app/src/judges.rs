//! What judges each file of a folder: the version its nearest pin names, or nothing (F(desktop.local.edit) `judge`). Each
//! folder with a pin of its own has a server of its own, since a server reads one pin: this app's where that names this
//! app's version, or none, and else the pinned release's own, fetched when the cache has it not. A release from before
//! `delurio lsp` checks on save. This app's server judges nothing that is pinned to another version, unless the person
//! asks for it for this session. Nor does the folder's own copy, which is the folder's code: it runs only when the person
//! asks for it and trusts the folder.

use std::{collections::BTreeMap, ffi::OsString, path::PathBuf, sync::Arc, time::Duration};

use delurio_check::child::Release;
use delurio_core::{
    check::VERSION,
    config,
    release::{FETCHED_SINCE, LSP_SINCE},
};
use delurio_desktop_source::{Downloads, NotFetched, Origin, OwnCopy, Pin, Pins};
use gpui_kit::{App, AppContext as _, Context, Entity, Global, SharedString, Task};

use crate::{
    answers,
    language::{Found, Language},
    panels::FilePanel,
    pinned::{Standing, Why},
    settings,
    window::MainView,
    words::words,
};

/// The cache the releases are kept in.
struct Releases(String);

impl Global for Releases {}

/// Has every window opened from now on run the releases kept in this cache, for the folders that pin them.
pub fn releases_in(cache: String, cx: &mut App) {
    cx.set_global(Releases(cache));
}

/// The path that Node is looked for on.
struct NodeOn(OsString);

impl Global for NodeOn {}

/// Has every window opened from now on look for Node on this path, to run a folder's own copy of delurio. Without it,
/// no folder has a copy that can be run.
pub fn node_on(path: Option<OsString>, cx: &mut App) {
    if let Some(path) = path {
        cx.set_global(NodeOn(path));
    }
}

/// Fetches a release into the cache ([`releases_in`]), verified, or says why it cannot be had.
struct Fetch(Arc<FetchFn>);

type FetchFn = dyn Fn(&str, &Origin) -> Result<(), NotFetched> + Send + Sync;

impl Global for Fetch {}

/// Has every window opened from now on fetch a pinned release that is not in the cache, from where the settings say.
/// `fetch` is called on a thread where it may wait, from more than one window at once, and leaves the release in the
/// cache only once it is whole and verified.
pub fn fetch_with(fetch: impl Fn(&str, &Origin) -> Result<(), NotFetched> + Send + Sync + 'static, cx: &mut App) {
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
    /// The folder's own copy of its pinned version, which the person trusts the folder to run.
    OwnCopy(OwnCopy),
    /// The release of this version, which is not here.
    Absent(String),
}

impl Judge {
    /// What reads the graphs of a worktree with this pin that no window judges. Nothing was chosen for it.
    pub(crate) fn of_pin(pin: &Pin, cx: &App) -> Self {
        Self::of(pin, None, cx)
    }

    fn of(pin: &Pin, chosen: Option<&Chosen>, cx: &App) -> Self {
        let Pin::Version(version) = pin else { return Self::App };
        if version == VERSION {
            return Self::App;
        }
        match chosen {
            Some(Chosen::SessionOwn(of)) if of == version => return Self::SessionOwn(version.clone()),
            Some(Chosen::OwnCopy(copy)) if copy.version() == version && settings::trusts(copy.folder(), cx) => {
                return Self::OwnCopy(copy.clone());
            }
            _ => {}
        }
        let Some(binary) = kept(version, cx) else { return Self::Absent(version.clone()) };
        let release = Release { version: version.clone(), binary: binary.into(), args: Vec::new() };
        if has_server(version) { Self::Release(release) } else { Self::OnSave(release) }
    }
}

/// What the person has judge a folder whose pinned release does not, while the window is open and that is the pin.
enum Chosen {
    /// This app's own version, for this one.
    SessionOwn(String),
    OwnCopy(OwnCopy),
}

pub(crate) fn kept(version: &str, cx: &App) -> Option<String> {
    delurio_desktop_source::kept(&cx.try_global::<Releases>()?.0, version)
}

/// Whether this version has a language server. An older one checks on save.
pub(crate) fn has_server(version: &str) -> bool {
    !is_before(version, LSP_SINCE)
}

/// A folder's own copy, as a release is run.
pub(crate) fn release_of(copy: &OwnCopy) -> Release {
    Release { version: copy.version().to_owned(), binary: copy.node().to_owned(), args: vec![copy.script().to_owned()] }
}

pub(crate) fn is_before(version: &str, since: (u64, u64, u64)) -> bool {
    config::numbers(version).is_some_and(|numbers| numbers < since)
}

/// What judges a folder, from its start on.
struct Server {
    judge: Judge,
    /// None once it stopped, when it did not start, or while its release is not here.
    language: Option<Entity<Language>>,
    /// Why a release that is not here does not come; none while it is on its way.
    why: Option<Why>,
    /// The folder's own copy of the version, looked for while nothing judges. It runs only once it is asked for.
    copy: Option<OwnCopy>,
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
    /// What the person chose, by the folder that pins the version.
    chosen: BTreeMap<String, Chosen>,
    /// The last pin of each folder that could be read: one being typed cannot, for a while.
    known: BTreeMap<String, Pin>,
    reading: bool,
    read_again: bool,
    /// A pin file saved while the pins were read: what judges it may be another once they are.
    saved: Option<SharedString>,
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
            Judge::OwnCopy(copy) if runs => Standing::OwnCopy(copy.version().to_owned()),
            Judge::OwnCopy(copy) => {
                let why = if server.why.is_none() { Why::Stopped } else { Why::OwnCopyStopped };
                Standing::Unavailable(copy.version().to_owned(), why)
            }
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

    /// The folder's own copy of its pinned version, by the folder that pins it, when nothing judges in its place.
    pub(crate) fn own_copy(&self, folder: &str) -> Option<&OwnCopy> {
        let server = self.servers.get(folder)?;
        server.copy.as_ref().filter(|_| server.language.is_none())
    }

    /// Whether this is that copy.
    pub(crate) fn offers(&self, folder: &str, copy: &OwnCopy) -> bool {
        self.own_copy(folder) == Some(copy)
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
        let is_release = matches!(server.judge, Judge::Release(_) | Judge::OwnCopy(_));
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
                } else if let Some(file) = view.judges.saved.take() {
                    view.tell_saved(file, cx);
                }
            });
        })
        .detach();
    }

    /// Tells what judges a file that it was saved.
    pub(crate) fn tell_saved(&mut self, file: SharedString, cx: &mut Context<'_, Self>) {
        if self.judges.reading && is_pin_file(&file) {
            self.judges.saved = Some(file);
        } else if let Some(language) = self.judges.of(&file).cloned() {
            language.update(cx, |language, _| language.saved(&file));
        }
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
            let chosen = self.judges.chosen.get(folder);
            pins.at(folder).is_some_and(|pin| Judge::of(pin, chosen, cx) == server.judge)
        };
        // a release may have come into the cache since
        if self.judges.pins.as_ref() == Some(&pins) && self.judges.servers.iter().all(is_same) {
            // and the folder's packages may have been installed
            return self.find_copies(cx);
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

    /// Looks for the folders' own copies of what they pin, where nothing judges.
    pub(crate) fn find_copies(&mut self, cx: &mut Context<'_, Self>) {
        let path = cx.try_global::<NodeOn>().map(|NodeOn(path)| path.clone());
        let window_folder = self.folder().path().to_owned();
        for (folder, server) in &mut self.judges.servers {
            let version = match &server.judge {
                Judge::Release(release) => &release.version,
                Judge::OwnCopy(copy) => copy.version(),
                Judge::Absent(version) => version,
                Judge::App | Judge::OnSave(_) | Judge::SessionOwn(_) => continue,
            };
            if server.language.is_some() {
                continue;
            }
            let copy = path.as_deref().and_then(|path| OwnCopy::find(&window_folder.join(folder), version, Some(path)));
            if server.copy != copy {
                server.copy = copy;
                cx.notify();
            }
        }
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

    /// Has what the pin of a file asks for started, also where no file of that pin is open.
    pub(crate) fn start_judge_of(&mut self, file: &str, cx: &mut Context<'_, Self>) {
        if let Some(folder) = self.judges.pins.as_ref().map(|pins| pins.of(file).0.to_owned()) {
            self.start_judge(&folder, cx);
        }
    }

    /// Whether the pin of a file cannot be read, and so nothing tells what reads the file.
    pub(crate) fn has_broken_pin(&self, file: &str) -> bool {
        self.judges.pins.as_ref().is_some_and(|pins| *pins.of(file).1 == Pin::Broken)
    }

    /// Starts the server for a folder with a pin, unless it was started before.
    fn start_judge(&mut self, folder: &str, cx: &mut Context<'_, Self>) {
        let Some(pin) = self.judges.pins.as_ref().and_then(|pins| pins.at(folder)) else { return };
        if self.judges.servers.contains_key(folder) {
            return;
        }
        let judge = Judge::of(pin, self.judges.chosen.get(folder), cx);
        if let Judge::Absent(version) = &judge {
            let (why, fetch) = Self::fetch(folder, version, cx);
            let server = Server { judge, language: None, why, copy: None, _fetch: fetch };
            self.judges.servers.insert(folder.to_owned(), server);
            return self.find_copies(cx);
        }
        let language = match Language::start(self.folder(), folder, &judge, cx) {
            Ok(Some(language)) => {
                cx.subscribe(&language, |view, language, news, cx| view.hear(&language, news, cx)).detach();
                Some(language)
            }
            Ok(None) => return,
            // the standing of one with no server says that it does not run
            Err(_) if matches!(judge, Judge::Release(_) | Judge::OwnCopy(_)) => None,
            Err(error) => {
                self.say(not_judged(folder, &error.to_string()), cx);
                None
            }
        };
        let why = if let Judge::OwnCopy(copy) = &judge { never_fetched(copy.version(), cx) } else { None };
        self.judges.servers.insert(folder.to_owned(), Server { judge, language, why, copy: None, _fetch: None });
        self.find_copies(cx);
    }

    /// Has a release come for the folder that pins it, or says why none will.
    fn fetch(folder: &str, version: &str, cx: &Context<'_, Self>) -> (Option<Why>, Option<Task<()>>) {
        if let Some(why) = never_fetched(version, cx) {
            return (Some(why), None);
        }
        // with no home folder there is no cache to fetch it into
        let Some(Fetch(fetch)) = cx.try_global::<Fetch>() else {
            return (Some(Why::NotFetched(NotFetched::Failed)), None);
        };
        let (fetch, folder, version) = (fetch.clone(), folder.to_owned(), version.to_owned());
        let from = settings::now(cx).releases;
        let task = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(PIN_STAYS).await;
            loop {
                let fetched = cx.background_spawn({
                    let (fetch, version, from) = (fetch.clone(), version.clone(), from.clone());
                    async move { fetch(&version, &from) }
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
        let is_kept = kept(version, cx).is_some();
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
        // of a copy that stopped, the release is had again; the copy has a button of its own
        self.judges.chosen.remove(folder);
        self.judge_again(folder, cx);
    }

    /// F(desktop.local.edit) `CHECK_AS_OWN`: has this app's own version stand for the pinned one, for as long as the
    /// window is open and that is the pin.
    pub(crate) fn check_as_own(&mut self, folder: &str, cx: &mut Context<'_, Self>) {
        let pin = self.judges.pins.as_ref().and_then(|pins| pins.at(folder));
        if let Some(Pin::Version(version)) = pin.cloned() {
            self.judges.chosen.insert(folder.to_owned(), Chosen::SessionOwn(version));
        }
        self.judge_again(folder, cx);
    }

    /// F(desktop.local.edit) `RUN_OWN_COPY`: has the folder's own copy judge it, for as long as the window is open and
    /// that is the pin. The person trusts the folder the copy is from ([`crate::trust`]), or nothing runs.
    pub(crate) fn run_own_copy(&mut self, folder: &str, copy: &OwnCopy, cx: &mut Context<'_, Self>) {
        if !self.judges.offers(folder, copy) || !settings::trusts(copy.folder(), cx) {
            return;
        }
        self.judges.chosen.insert(folder.to_owned(), Chosen::OwnCopy(copy.clone()));
        self.judge_again(folder, cx);
    }

    /// Fetches what is not here, or stops waiting for it, once the person turned downloads on or off.
    pub(crate) fn follow_downloads(&mut self, cx: &mut Context<'_, Self>) {
        let mut absent = Vec::new();
        for (folder, server) in &mut self.judges.servers {
            match &server.judge {
                Judge::Absent(_) => absent.push(folder.clone()),
                Judge::OwnCopy(copy) => server.why = never_fetched(copy.version(), cx),
                _ => {}
            }
        }
        for folder in absent {
            self.judge_again(&folder, cx);
        }
        cx.notify();
    }

    /// Stops the copies whose folder the person trusts no more.
    pub(crate) fn follow_trust(&mut self, cx: &mut Context<'_, Self>) {
        let is_out = |chosen: &Chosen| matches!(chosen, Chosen::OwnCopy(copy) if !settings::trusts(copy.folder(), cx));
        let chosen = self.judges.chosen.iter();
        let out: Vec<_> = chosen.filter(|(_, chosen)| is_out(chosen)).map(|(folder, _)| folder.clone()).collect();
        for folder in out {
            self.judges.chosen.remove(&folder);
            if self.judges.servers.get(&folder).is_some_and(|server| matches!(server.judge, Judge::OwnCopy(_))) {
                self.judge_again(&folder, cx);
            }
        }
    }
}

/// Has a release come that a worktree pins, when this app fetches any. It goes on asking for as long as the computer is
/// offline, and ends with the task. That the release came is seen by [`Judge::of_pin`].
pub(crate) fn fetch(version: &str, cx: &App) -> Option<Task<()>> {
    if never_fetched(version, cx).is_some() {
        return None;
    }
    let Fetch(fetch) = cx.try_global::<Fetch>()?;
    let (fetch, version, from) = (fetch.clone(), version.to_owned(), settings::now(cx).releases);
    let background = cx.background_executor().clone();
    Some(cx.background_spawn(async move {
        background.timer(PIN_STAYS).await;
        while fetch(&version, &from) == Err(NotFetched::Offline) {
            background.timer(OFFLINE_AGAIN).await;
        }
    }))
}

/// Whether a release that is not here could come.
pub(crate) fn may_fetch(version: &str, cx: &App) -> bool {
    never_fetched(version, cx).is_none() && cx.has_global::<Fetch>()
}

/// Fetches a release once, or gives nothing when it is not to be had. It is in the cache only once it is verified.
pub(crate) fn fetch_once(version: &str, cx: &App) -> Option<Task<Result<(), NotFetched>>> {
    if never_fetched(version, cx).is_some() {
        return None;
    }
    let Fetch(fetch) = cx.try_global::<Fetch>()?;
    let (fetch, version, from) = (fetch.clone(), version.to_owned(), settings::now(cx).releases);
    Some(cx.background_spawn(async move { fetch(&version, &from) }))
}

/// Why this app does not even ask for a release, when it does not.
fn never_fetched(version: &str, cx: &App) -> Option<Why> {
    if is_before(version, FETCHED_SINCE) {
        return Some(Why::TooOld);
    }
    (settings::now(cx).downloads == Downloads::Off).then_some(Why::Off)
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
