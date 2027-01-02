//! F(desktop.replay.here): the flow in front is walked on the running app, on this computer, by the release that the
//! folder pins. Nothing of the folder runs before the person agreed to all that the replay does here (`setup`). What
//! it comes to is said in a panel beside the files (`panel`), and at each step of the drawing.

mod panel;
mod setup;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    thread,
    time::{Duration, SystemTime},
};

use delurio_core::check::VERSION;
use delurio_desktop_source::{
    Pin,
    replay::{Agreed, AgreedFile, Ended, Found, NotRead, Plan, Program, SINCE, project_in, release},
};
use futures::channel::oneshot::{self, Receiver};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Global, SharedString, Task,
    WeakEntity, Window,
    component::{WindowExt as _, input::Rope},
};

use crate::{instance, judges, moments, saving, scene::Results, scrolled::Scrolled, trust::plain, window::MainView};

/// How long the program has to end once it is told to, before it is killed.
const PATIENCE: Duration = Duration::from_secs(20);

/// What the person agreed to, by each folder's whole path.
#[derive(Default)]
struct Kept {
    file: Option<AgreedFile>,
    folders: BTreeMap<String, Agreed>,
}

impl Global for Kept {}

/// The replay that was asked for last, in any window: one runs at a time.
struct Last(WeakEntity<Replay>);

impl Global for Last {}

/// Whether delurio's engine runs on this kind of computer.
struct Fits(bool);

impl Global for Fits {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Kept::default());
    cx.set_global(Fits(cfg!(all(target_os = "linux", target_arch = "x86_64"))));
    // a last resort, where the system ends the app: closing a window and quitting wait for it ([`stop`])
    cx.on_app_quit(|cx| {
        if let Some(replay) = running(cx) {
            replay.read(cx).interrupt();
        }
        async {}
    })
    .detach();
}

/// Where what was agreed to is kept, by the environment.
#[must_use]
pub fn place() -> Option<PathBuf> {
    instance::state_folder().map(|folder| folder.join("replays.json"))
}

/// Reads what was agreed to from this file, and keeps it there from now on. Without it, it lasts until the app ends.
pub fn keep_in(path: PathBuf, cx: &mut App) {
    let file = AgreedFile::at(path);
    cx.set_global(Kept { folders: file.read(), file: Some(file) });
}

/// Takes this computer for one that delurio's engine runs on, or for another.
pub fn fits(fits: bool, cx: &mut App) {
    cx.set_global(Fits(fits));
}

/// The folders whose replays were agreed to.
pub(crate) fn folders(cx: &App) -> Vec<String> {
    cx.global::<Kept>().folders.keys().cloned().collect()
}

/// Forgets what was agreed to for a folder, with its project and its start command.
pub(crate) fn take_back(folder: &str, cx: &mut App) {
    keep(folder, None, cx);
}

fn keep(folder: &str, agreed: Option<Agreed>, cx: &mut App) {
    let kept = cx.global_mut::<Kept>();
    match &agreed {
        Some(agreed) => _ = kept.folders.insert(folder.to_owned(), agreed.clone()),
        None => _ = kept.folders.remove(folder),
    }
    if let Some(Err(error)) = kept.file.as_ref().map(|file| file.put(folder, agreed)) {
        log::warn!("what was agreed to for a folder's replays was not kept: {error}");
    }
}

fn running(cx: &App) -> Option<Entity<Replay>> {
    cx.try_global::<Last>()?.0.upgrade().filter(|replay| replay.read(cx).is_running())
}

/// Whether a flow is being walked from this window, or its walk is being stopped.
pub(crate) fn runs_in(view: &Entity<MainView>, cx: &App) -> bool {
    running(cx).is_some_and(|replay| {
        let replay = replay.read(cx);
        replay.view == *view && matches!(replay.stage, Stage::Walking | Stage::Stopping)
    })
}

/// Has a replay stop because its window closes, or every window does when none is named. What is given ends once the
/// replay has; nothing is when there is nothing to wait for.
pub(crate) fn stop(view: Option<&Entity<MainView>>, cx: &mut App) -> Option<Task<()>> {
    let replay = running(cx)?;
    if view.is_some_and(|view| replay.read(cx).view != *view) {
        return None;
    }
    replay.update(cx, |replay, cx| {
        let program = replay.program.clone();
        if !matches!(replay.stage, Stage::Walking | Stage::Stopping) {
            replay.interrupt();
            return None;
        }
        replay.stop(cx);
        let program = program?;
        let stopped = aside(move || program.stop(PATIENCE));
        Some(cx.background_spawn(async move { _ = stopped.await }))
    })
}

/// F(desktop.local.edit) `REPLAY_HERE`: has a flow of the window replayed, or brings forward the replay that runs.
pub(crate) fn ask(view: Entity<MainView>, file: SharedString, title: SharedString, window: &mut Window, cx: &mut App) {
    // once the view is free again: its files are saved first
    window.defer(cx, move |window, cx| {
        if window.has_active_dialog(cx) {
            return;
        }
        if let Some(replay) = running(cx) {
            return come_forward(&replay, window, cx);
        }
        let handle = window.window_handle();
        let replay = cx.new(|cx| Replay::new(view.downgrade(), handle, file, title, cx));
        view.update(cx, |view, cx| view.follow_replay(replay.clone(), window, cx));
        replay.update(cx, Replay::begin);
    });
}

fn come_forward(replay: &Entity<Replay>, window: &mut Window, cx: &mut App) {
    if !replay.read(cx).is_shown {
        // it is about to ask, and has nowhere for the keyboard yet
        return;
    }
    let Replay { view, window: of, title_place, .. } = replay.read(cx);
    let (view, of, title) = (view.clone(), *of, title_place.clone());
    let show = move |window: &mut Window, cx: &mut App| {
        // a window that is gone by now has no panel
        let _ = view.update(cx, MainView::leave_screen);
        title.focus(window, cx);
    };
    if of == window.window_handle() {
        show(window, cx);
    } else {
        let _ = of.update(cx, |_, window, cx| {
            window.activate_window();
            show(window, cx);
        });
    }
}

/// Where a replay is. The names are the flow's own states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Saving,
    Reading,
    Setup,
    FetchingCli,
    CheckingSignIn,
    SignInNeeded { has_failed: bool },
    SigningIn,
    Walking,
    Stopping,
    Told,
}

/// What it came to.
#[derive(Clone, Debug)]
enum Told {
    Walked { found: Found, is_match: bool, at: SharedString },
    Stopped { was_killed: bool },
    Not(Why),
}

/// Why it could not run.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Why {
    Machine,
    Unbound,
    /// The pinned version.
    TooOld(String),
    NoCli(String),
    Refused,
    Offline,
    /// In somebody else's words.
    Other(String),
}

/// What its window hears from it.
#[derive(Clone, Debug)]
pub(crate) enum Did {
    /// The person goes to the step that [`Replay::take_step`] gives.
    WentToStep,
    Closed,
}

/// One replay of a flow, from the button to its panel's closing.
pub(crate) struct Replay {
    view: WeakEntity<MainView>,
    window: AnyWindowHandle,
    /// The flow's file, by its path from the window's folder.
    file: SharedString,
    /// What the flow is called.
    title: SharedString,
    stage: Stage,
    /// The last result, which stays while its settings are looked at again.
    told: Option<Told>,
    /// What it does here, as it was read last.
    plan: Option<Arc<Plan>>,
    /// What was walked last, or is: the result is of this one.
    walked: Option<Arc<Plan>>,
    /// The release that walks it.
    version: String,
    sends_pictures: bool,
    /// Whether the flow's text is another than the one that was walked.
    is_earlier: bool,
    step: Option<String>,
    program: Option<Program>,
    work: Option<Task<()>>,
    looking: Option<Task<()>>,
    /// Whether the panel is there.
    is_shown: bool,
    frame: FocusHandle,
    title_place: FocusHandle,
    scrolled: Scrolled,
}

impl EventEmitter<Did> for Replay {}

impl Replay {
    fn new(
        view: WeakEntity<MainView>,
        window: AnyWindowHandle,
        file: SharedString,
        title: SharedString,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        cx.on_release(|replay, _| replay.interrupt()).detach();
        Self {
            view,
            window,
            file,
            title,
            stage: Stage::Reading,
            told: None,
            plan: None,
            walked: None,
            version: VERSION.to_owned(),
            sends_pictures: false,
            is_earlier: false,
            step: None,
            program: None,
            work: None,
            looking: None,
            is_shown: false,
            frame: cx.focus_handle(),
            title_place: cx.focus_handle(),
            scrolled: Scrolled::new(cx),
        }
    }

    pub(crate) fn file(&self) -> &SharedString {
        &self.file
    }

    pub(crate) fn is_shown(&self) -> bool {
        self.is_shown
    }

    /// Where the keyboard goes: the whole panel, by its title.
    pub(crate) fn place(&self) -> Option<(FocusHandle, FocusHandle)> {
        self.is_shown.then(|| (self.frame.clone(), self.title_place.clone()))
    }

    /// What is said at the steps: nothing once the text is another.
    pub(crate) fn results(&self) -> Option<Rc<Results>> {
        let Some(Told::Walked { found, at, .. }) = &self.told else { return None };
        let results = || Rc::new(Results { steps: found.steps.clone(), at: at.clone() });
        (!self.is_earlier).then(results)
    }

    /// The step to go to, once.
    pub(crate) fn take_step(&mut self) -> Option<String> {
        self.step.take()
    }

    fn is_running(&self) -> bool {
        !matches!(self.stage, Stage::Setup | Stage::Told)
    }

    fn turn_to(&mut self, stage: Stage, cx: &mut Context<'_, Self>) {
        self.stage = stage;
        self.is_shown = match stage {
            // one that is there stays while the files are read, and a result under the question about the next replay
            Stage::Reading => self.is_shown,
            Stage::Setup => self.told.is_some(),
            _ => true,
        };
        cx.notify();
    }

    fn tell(&mut self, told: Told, cx: &mut Context<'_, Self>) {
        self.told = Some(told);
        self.program = None;
        self.turn_to(Stage::Told, cx);
        self.look_again(cx);
    }

    fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.stage = Stage::Told;
        self.told = None;
        self.work = None;
        self.program = None;
        self.is_shown = false;
        cx.emit(Did::Closed);
        cx.notify();
    }

    /// F(desktop.replay.here) `starting`, for the first time or again. No file of this view's may be in use.
    fn begin(&mut self, cx: &mut Context<'_, Self>) {
        let last = cx.try_global::<Last>().and_then(|last| last.0.upgrade()).filter(|last| *last != cx.entity());
        if let Some(other) = last.filter(|last| last.read(cx).is_running()) {
            // one at a time: it was started from another window since this one was last asked
            self.refuse(cx);
            let window = self.window;
            return cx.defer(move |cx| _ = window.update(cx, |_, window, cx| come_forward(&other, window, cx)));
        }
        let this = cx.entity().downgrade();
        cx.set_global(Last(this));
        self.told = None;
        self.is_earlier = false;
        if !cx.global::<Fits>().0 {
            return self.tell(Told::Not(Why::Machine), cx);
        }
        let Some(view) = self.view.upgrade() else { return };
        let edited = view.read(cx).files().iter().filter(|file| file.read(cx).is_edited(cx));
        let edited: Vec<_> = edited.map(|file| (view.clone(), file.clone())).collect();
        if edited.is_empty() {
            return self.read(false, cx);
        }
        self.turn_to(Stage::Saving, cx);
        let saved = saving::save(edited, cx);
        self.work = Some(cx.spawn(async move |replay, cx| {
            let failed = saved.await;
            let _ = replay.update(cx, |replay, cx| match failed {
                None => replay.read(false, cx),
                // the window says which file, and why
                Some(_) => replay.close(cx),
            });
        }));
    }

    /// F(desktop.replay.here) `reading`. `must_ask` has the dialog come with nothing new in it too.
    fn read(&mut self, must_ask: bool, cx: &mut Context<'_, Self>) {
        self.turn_to(Stage::Reading, cx);
        let Some(read) = self.plan_of_now(cx) else { return };
        let window = self.window;
        self.work = Some(cx.spawn(async move |replay, cx| {
            let plan = read.await;
            let _ = window
                .update(cx, |_, window, cx| replay.update(cx, |replay, cx| replay.decide(plan, must_ask, window, cx)));
        }));
    }

    fn plan_of_now(&self, cx: &Context<'_, Self>) -> Option<Task<Result<Plan, NotRead>>> {
        let folder = self.view.upgrade()?.read(cx).folder().clone();
        let file = self.file.clone();
        Some(cx.background_spawn(async move { Plan::read(&folder, &file) }))
    }

    fn decide(&mut self, plan: Result<Plan, NotRead>, must_ask: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        let plan = match plan {
            Ok(plan) => Arc::new(plan),
            Err(NotRead(why)) => return self.tell(Told::Not(Why::Other(why)), cx),
        };
        let version = match &plan.pin {
            Pin::Version(version) => version.clone(),
            Pin::None | Pin::Broken => VERSION.to_owned(),
        };
        self.version.clone_from(&version);
        if !plan.is_bound() {
            return self.tell(Told::Not(Why::Unbound), cx);
        }
        if judges::is_before(&version, SINCE) {
            return self.tell(Told::Not(Why::TooOld(version)), cx);
        }
        if judges::kept(&version, cx).is_none() && !judges::may_fetch(&version, cx) {
            return self.tell(Told::Not(Why::NoCli(version)), cx);
        }
        let is_agreed = is_agreed(&plan, cx);
        self.plan = Some(plan.clone());
        if must_ask || !is_agreed {
            self.turn_to(Stage::Setup, cx);
            return setup::open(cx.entity(), plan, window, cx);
        }
        self.told = None;
        self.go_on(cx);
    }

    /// F(desktop.replay.here) `AGREE`: keeps the agreement to what was shown. Then it is saved and read once more, so
    /// that what was typed or pulled meanwhile asks for itself.
    fn agree(
        &mut self,
        shown: &Plan,
        project: String,
        start: String,
        sends_pictures: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let folder = key(shown);
        let mut agreed = cx.global::<Kept>().folders.get(&folder).cloned().unwrap_or_default();
        agreed.add(shown.acts.iter().cloned());
        (agreed.project, agreed.start) = (project, start);
        keep(&folder, Some(agreed), cx);
        self.sends_pictures = sends_pictures;
        self.begin(cx);
    }

    /// F(desktop.replay.here) `DONT_REPLAY`.
    fn refuse(&mut self, cx: &mut Context<'_, Self>) {
        if self.told.is_some() {
            self.turn_to(Stage::Told, cx);
        } else {
            self.close(cx);
        }
    }

    /// Nothing is new: the release comes if it is not here, and is asked who is signed in.
    fn go_on(&mut self, cx: &mut Context<'_, Self>) {
        if judges::kept(&self.version, cx).is_some() {
            return self.check_sign_in(cx);
        }
        let Some(fetched) = judges::fetch_once(&self.version, cx) else {
            return self.tell(Told::Not(Why::NoCli(self.version.clone())), cx);
        };
        self.turn_to(Stage::FetchingCli, cx);
        self.work = Some(cx.spawn(async move |replay, cx| {
            let fetched = fetched.await;
            let _ = replay.update(cx, |replay, cx| match fetched {
                Ok(()) => replay.check_sign_in(cx),
                Err(_) => replay.tell(Told::Not(Why::NoCli(replay.version.clone())), cx),
            });
        }));
    }

    /// Starts the release with these arguments, where the replay runs.
    fn start(&mut self, arguments: &[&str], cx: &mut Context<'_, Self>) -> Option<Program> {
        let plan = self.plan.as_ref()?;
        let Some(binary) = judges::kept(&self.version, cx) else {
            self.tell(Told::Not(Why::NoCli(self.version.clone())), cx);
            return None;
        };
        match Program::start(release(&binary, &plan.folder).args(arguments)) {
            Ok(program) => {
                self.program = Some(program.clone());
                Some(program)
            }
            Err(error) => {
                self.tell(Told::Not(Why::Other(error.to_string())), cx);
                None
            }
        }
    }

    /// Runs the release with these arguments to its end, and goes on by what it said.
    fn run(
        &mut self,
        arguments: &[&str],
        then: impl FnOnce(&mut Self, &Ended, &mut Context<'_, Self>) + 'static,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(program) = self.start(arguments, cx) else { return };
        let ended = aside(move || program.wait());
        self.work = Some(cx.spawn(async move |replay, cx| {
            let Ok(ended) = ended.await else { return };
            let _ = replay.update(cx, |replay, cx| {
                replay.program = None;
                then(replay, &ended, cx);
            });
        }));
    }

    fn check_sign_in(&mut self, cx: &mut Context<'_, Self>) {
        self.turn_to(Stage::CheckingSignIn, cx);
        let then = |replay: &mut Self, ended: &Ended, cx: &mut Context<'_, Self>| match ended.code {
            Some(0) => replay.walk(cx),
            _ if ended.is_nobody() => replay.turn_to(Stage::SignInNeeded { has_failed: false }, cx),
            _ => replay.tell(Told::Not(Why::Offline), cx),
        };
        self.run(&["whoami"], then, cx);
    }

    fn sign_in(&mut self, cx: &mut Context<'_, Self>) {
        self.turn_to(Stage::SigningIn, cx);
        let then = |replay: &mut Self, ended: &Ended, cx: &mut Context<'_, Self>| match ended.code {
            Some(0) => replay.walk(cx),
            _ => replay.turn_to(Stage::SignInNeeded { has_failed: true }, cx),
        };
        self.run(&["login"], then, cx);
    }

    /// F(desktop.replay.here) `walking`: what it does is read once more right before, and held against what was agreed.
    fn walk(&mut self, cx: &mut Context<'_, Self>) {
        self.turn_to(Stage::Walking, cx);
        let Some(read) = self.plan_of_now(cx) else { return };
        let window = self.window;
        self.work = Some(cx.spawn(async move |replay, cx| {
            let plan = read.await;
            let _ = window.update(cx, |_, window, cx| {
                replay.update(cx, |replay, cx| {
                    let is_same_pin = |plan: &Plan| replay.plan.as_ref().is_some_and(|before| before.pin == plan.pin);
                    match plan {
                        Ok(plan) if plan.is_bound() && is_same_pin(&plan) && is_agreed(&plan, cx) => {
                            replay.walk_as(Arc::new(plan), cx);
                        }
                        // `NEW_COMMAND`, or another release
                        plan => replay.decide(plan, false, window, cx),
                    }
                })
            });
        }));
    }

    fn walk_as(&mut self, plan: Arc<Plan>, cx: &mut Context<'_, Self>) {
        let Some(agreed) = cx.global::<Kept>().folders.get(&key(&plan)).cloned() else { return };
        self.plan = Some(plan.clone());
        let mut arguments = vec!["replay", &plan.flow, "--here", "--project", &agreed.project];
        if !agreed.start.is_empty() {
            arguments.extend(["--start", &agreed.start]);
        }
        if self.sends_pictures {
            arguments.push("--pictures");
        }
        self.walked = Some(plan.clone());
        let before = plan.before();
        let Some(program) = self.start(&arguments, cx) else { return };
        let walked = aside(move || {
            let ended = program.wait();
            let found = matches!(ended.code, Some(0 | 1)).then(|| plan.found(&before, &ended));
            (ended, found)
        });
        self.work = Some(cx.spawn(async move |replay, cx| {
            let Ok((ended, found)) = walked.await else { return };
            let _ = replay.update(cx, |replay, cx| replay.walked(&ended, found, cx));
        }));
        // what was typed since it was saved is not walked
        self.look_again(cx);
    }

    fn walked(&mut self, ended: &Ended, found: Option<Found>, cx: &mut Context<'_, Self>) {
        self.program = None;
        let told = match (ended.code, found) {
            (Some(code), Some(found)) => {
                Told::Walked { found, is_match: code == 0, at: moments::time(SystemTime::now()) }
            }
            // somebody else stopped it
            (Some(130), _) => Told::Stopped { was_killed: false },
            (None, _) => Told::Stopped { was_killed: true },
            _ if ended.is_refused() => Told::Not(Why::Refused),
            _ if ended.is_nobody() => return self.turn_to(Stage::SignInNeeded { has_failed: false }, cx),
            _ => Told::Not(Why::Other(ended.why())),
        };
        self.tell(told, cx);
    }

    /// F(desktop.replay.here) `STOP`.
    fn stop(&mut self, cx: &mut Context<'_, Self>) {
        match (self.stage, self.program.clone()) {
            (Stage::Stopping | Stage::Told, _) => {}
            (Stage::Walking, Some(program)) => {
                self.turn_to(Stage::Stopping, cx);
                let stopped = aside(move || program.stop(PATIENCE));
                self.work = Some(cx.spawn(async move |replay, cx| {
                    let Ok(was_killed) = stopped.await else { return };
                    let _ = replay.update(cx, |replay, cx| replay.tell(Told::Stopped { was_killed }, cx));
                }));
            }
            // it did not start yet
            (Stage::Walking, None) => {
                self.work = None;
                self.tell(Told::Stopped { was_killed: false }, cx);
            }
            _ => {
                self.interrupt();
                self.close(cx);
            }
        }
    }

    fn interrupt(&self) {
        if let Some(program) = &self.program {
            program.interrupt();
        }
    }

    /// Has the window look whether the text is still the one that was walked.
    fn look_again(&self, cx: &mut Context<'_, Self>) {
        let view = self.view.clone();
        cx.defer(move |cx| _ = view.update(cx, |view, cx| view.look_at_replay(cx)));
    }

    /// F(desktop.replay.here) `TEXT_CHANGED` and `TEXT_BACK`: whether the files that were walked are as they were, by
    /// these texts where one is open, and by the disk.
    pub(crate) fn look(&mut self, open: Vec<(PathBuf, Rope)>, cx: &mut Context<'_, Self>) {
        let is_walked = self.program.is_some() || matches!(self.told, Some(Told::Walked { .. }));
        let Some(plan) = self.walked.clone().filter(|_| is_walked) else { return };
        let same = cx.background_spawn(async move {
            let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
            let open: BTreeMap<_, _> = open.iter().map(|(path, text)| (real(path), text)).collect();
            plan.is_of_now(|path| open.get(&real(path)).map(ToString::to_string))
        });
        self.looking = Some(cx.spawn(async move |replay, cx| {
            let is_same = same.await;
            let _ = replay.update(cx, |replay, cx| {
                if replay.is_earlier == is_same {
                    replay.is_earlier = !is_same;
                    cx.notify();
                }
            });
        }));
    }
}

/// Does this on a thread of its own: it waits for a program, minutes long, and the app's own threads are few.
fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tell, told) = oneshot::channel();
    thread::spawn(move || tell.send(work()));
    told
}

/// The folder as what was agreed to is kept under.
fn key(plan: &Plan) -> String {
    plan.folder.to_string_lossy().into_owned()
}

/// Whether the person agreed to all of it before, and the project is known.
fn is_agreed(plan: &Plan, cx: &App) -> bool {
    let agreed = cx.global::<Kept>().folders.get(&key(plan));
    agreed.is_some_and(|agreed| project_in(&agreed.project).is_some() && plan.acts.iter().all(|act| agreed.has(act)))
}

/// Words that came from a file, a page or a program, on one line and as they are.
fn one_line(words: &str) -> String {
    plain(&words.split_whitespace().collect::<Vec<_>>().join(" "))
}

impl MainView {
    /// Shows this replay in the place of the one before.
    fn follow_replay(&mut self, replay: Entity<Replay>, window: &mut Window, cx: &mut Context<'_, Self>) {
        cx.observe(&replay, |view, _, cx| {
            view.show_replay_in_drawing(cx);
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&replay, window, |view, replay, did: &Did, window, cx| match did {
            Did::WentToStep => view.go_to_replayed_step(replay, window, cx),
            Did::Closed => view.forget_replay(replay, window, cx),
        })
        .detach();
        self.replay = Some(replay);
    }

    fn forget_replay(&mut self, replay: &Entity<Replay>, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.replay.as_ref() != Some(replay) {
            return;
        }
        let Replay { frame, title_place, .. } = replay.read(cx);
        let had_keyboard = frame.contains_focused(window, cx) || title_place.is_focused(window);
        self.replay = None;
        self.show_replay_in_drawing(cx);
        if had_keyboard {
            self.go_to_file(window, cx);
        }
        cx.notify();
    }

    /// Shows the flow that was replayed, and its step once it is drawn.
    fn go_to_replayed_step(&mut self, replay: &Entity<Replay>, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.view = crate::views::View::Graph;
        let file = replay.read(cx).file.clone();
        self.show_replay_in_drawing(cx);
        if replay.read(cx).step.is_some() {
            self.go_to_range(&file, None, window, cx);
        }
    }

    /// Has the replay look whether its text is still the one in this window and on disk.
    pub(crate) fn look_at_replay(&self, cx: &mut Context<'_, Self>) {
        let Some(replay) = self.replay.clone() else { return };
        let of = |file: &Entity<crate::panels::FilePanel>| {
            let file = file.read(cx);
            (self.folder().path().join(file.path().as_ref()), file.editor().read(cx).text().clone())
        };
        let open = self.files().iter().map(of).collect();
        replay.update(cx, |replay, cx| replay.look(open, cx));
    }
}
