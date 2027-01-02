//! The graph an agent works on, with its steps lit (F(desktop.agents.watch) `graphTab`). It is drawn from the agent's own
//! worktree, where its edits are, by the version that worktree pins; once the worktree is gone this folder's copy stands
//! in, and the screen says so. A step nobody told is never lit: it is said to be unknown.

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    rc::Rc,
    time::{Duration, SystemTime},
};

use delurio_core::check::VERSION;
use delurio_desktop_layout::{Flow, NotRead};
use delurio_desktop_source::{Pin, Pins, Place};
use delurio_record::{Checkout, Kind};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, accesskit,
    base::TestSupportExt as _,
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        live_region::LiveRegion,
    },
    div,
    prelude::FluentBuilder as _,
    px, relative,
};
use serde_json::Value;

use crate::{
    act_view::title_of,
    acts::Done,
    agents::{Deed, Work},
    graph_view::{AtStep, AtSteps, Did, GraphView, Mark},
    judges::{self, Judge},
    language::{Change, Language, News},
    moments,
    scrolled::Scrolled,
    settings_window::Reached,
    words::words,
};

/// How often the worktree's copy is looked at.
const LOOKS: Duration = Duration::from_secs(1);

/// After how many looks the worktree is searched anew when its copy is as it was: the flow may be in another file.
const QUIET_LOOKS: u32 = 10;

/// The titles of the flows are others now.
pub(crate) struct Titled;

/// The person opens an act about a step, by its id.
pub(crate) struct Opened(pub(crate) SharedString);

/// A flow's file in a worktree.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Found {
    /// From the worktree's folder.
    file: String,
    /// The folder in it whose pin the file is held to, and that pin.
    pinned: (String, Pin),
    stamp: Option<(SystemTime, u64)>,
}

impl Found {
    fn of(place: &Place, file: String) -> Self {
        let stamp = fs::metadata(place.path().join(&file)).ok().and_then(|is| Some((is.modified().ok()?, is.len())));
        Self { pinned: Pins::of_file(place, &file), stamp, file }
    }
}

/// The copy of a flow that is to be drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Copy {
    place: Place,
    /// It is the agent's worktree's, and not this folder's in its place.
    is_own: bool,
    /// None when the flow is not there.
    found: Option<Found>,
    /// What the worktree's flows are called, by their ids.
    titles: BTreeMap<SharedString, SharedString>,
}

/// Looks for the copy, again and again. Each look reads files: none is for the thread that draws.
struct Finder {
    own: PathBuf,
    window: PathBuf,
    flow: SharedString,
    seen: Option<Copy>,
    quiet: u32,
}

impl Finder {
    /// The copy, when it is another than at the last look.
    fn look(&mut self) -> Option<Copy> {
        let is_own = self.own.is_dir();
        if let Some(seen) = &self.seen
            && seen.is_own == is_own
            && self.quiet < QUIET_LOOKS
            && seen.found.as_ref().is_none_or(|found| Found::of(&seen.place, found.file.clone()) == *found)
        {
            self.quiet += 1;
            return None;
        }
        self.quiet = 1;
        // the folder that is open may be one in its worktree, and the graph beside it
        let folder = if is_own { self.own.clone() } else { Checkout::of(&self.window).folder.into() };
        let place = Place::of(&folder).ok()?;
        let flows = place.flows();
        let found = flows.get(&*self.flow).map(|flow| Found::of(&place, flow.path.clone()));
        let titles = flows.into_iter().filter_map(|(id, flow)| Some((id.into(), flow.title?.into()))).collect();
        let copy = Copy { place, is_own, found, titles };
        if self.seen.as_ref() == Some(&copy) {
            return None;
        }
        self.seen = Some(copy.clone());
        Some(copy)
    }
}

/// What reads a worktree's graphs, for as long as they are shown. It is asked for a flow and no finding of it is shown.
struct Server {
    place: Place,
    folder: String,
    judge: Judge,
    language: Entity<Language>,
}

/// Whether the graph can be drawn: F(desktop.agents.watch) `drawing`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Drawing {
    /// Not known yet.
    Reading,
    /// The server knows the file only once it has read the folder: it is asked again.
    Unanswered,
    /// It is drawn, or why not is the reader's to say.
    Read,
    /// The release of this version is not here.
    Waiting(String),
    Outside,
    Gone,
}

/// Whose work is shown, and on what.
#[derive(Clone)]
struct Shown {
    session: SharedString,
    /// The agent's name, as it is said.
    agent: SharedString,
    work: Work,
}

pub(crate) struct AgentGraph {
    /// The folder of the window.
    folder: PathBuf,
    graph: Entity<GraphView>,
    shown: Option<Shown>,
    copy: Option<Copy>,
    drawing: Drawing,
    server: Option<Server>,
    /// Looks at the copy, for as long as it is shown.
    following: Option<Task<()>>,
    /// The question to the server, until it is answered.
    asking: Option<Task<()>>,
    /// The release that is on its way, by its version.
    fetching: Option<(String, Option<Task<()>>)>,
    /// The steps are to be brought into view once they are drawn.
    to_reveal: bool,
    /// The step to pick then.
    to_open: Option<SharedString>,
    /// The step picked among those that are not in the drawing, and how many of its acts are listed.
    picked: Option<SharedString>,
    acts: usize,
    /// Those steps, as they are scrolled.
    aside: Scrolled,
    titles: BTreeMap<SharedString, SharedString>,
}

impl EventEmitter<Titled> for AgentGraph {}
impl EventEmitter<Opened> for AgentGraph {}

impl AgentGraph {
    pub(crate) fn new(folder: &Place, cx: &mut Context<'_, Self>) -> Self {
        let graph = cx.new(GraphView::new);
        cx.subscribe(&graph, |_, _, did: &Did, cx| {
            if let Did::OpenedAct(act) = did {
                cx.emit(Opened(act.clone()));
            }
        })
        .detach();
        Self {
            folder: folder.path().to_owned(),
            graph,
            shown: None,
            copy: None,
            drawing: Drawing::Reading,
            server: None,
            following: None,
            asking: None,
            fetching: None,
            to_reveal: false,
            to_open: None,
            picked: None,
            acts: ACTS,
            aside: Scrolled::new(cx),
            titles: BTreeMap::new(),
        }
    }

    /// What a flow is called, once that is known.
    pub(crate) fn title_of(&self, flow: &str) -> Option<&SharedString> {
        self.titles.get(flow)
    }

    /// Shows the work of an agent, by its session and its name, or that no graph is known for it. What is shown already
    /// follows in place; another agent or graph has its steps brought into view, and none picked.
    pub(crate) fn show(
        &mut self,
        session: &SharedString,
        agent: SharedString,
        work: Option<&Work>,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(work) = work else {
            self.hide();
            self.shown = None;
            return cx.notify();
        };
        let before = self.shown.replace(Shown { session: session.clone(), agent, work: work.clone() });
        let is_other_copy =
            before.as_ref().is_none_or(|before| before.work.folder != work.folder || before.work.flow != work.flow);
        let is_other_choice = before.is_none_or(|before| before.session != *session || before.work.flow != work.flow);
        if is_other_choice {
            (self.picked, self.acts) = (None, ACTS);
            self.to_open = None;
            self.to_reveal = true;
            self.graph.update(cx, |graph, cx| {
                graph.forget_choice(cx);
                if is_other_copy {
                    // another one's graph is not left under this one's name
                    graph.say(words!("Graph.drawing"), cx);
                }
            });
        }
        self.tell(cx);
        if is_other_copy || self.following.is_none() {
            if is_other_choice && is_other_copy {
                self.drawing = Drawing::Reading;
            }
            self.follow(cx);
        } else if self.drawing == Drawing::Read {
            self.reveal(cx);
        }
        cx.notify();
    }

    /// F(desktop.agents.watch) `GO_TO_STEP`: picks a step of the graph shown, in the drawing or among those that are not
    /// in it, and takes the keyboard there.
    pub(crate) fn open(&mut self, step: SharedString, cx: &mut Context<'_, Self>) {
        (self.picked, self.acts) = (Some(step.clone()), ACTS);
        self.to_open = Some(step);
        self.to_reveal = true;
        self.graph.update(cx, GraphView::take_keyboard);
        if self.drawing == Drawing::Read {
            self.reveal(cx);
        }
        cx.notify();
    }

    /// Nothing is read for it any more. What is drawn stays for when it is shown again.
    pub(crate) fn hide(&mut self) {
        self.following = None;
        self.asking = None;
        self.fetching = None;
        self.server = None;
    }

    /// Says all of it in the language the app speaks now.
    pub(crate) fn speak_anew(&mut self, agent: SharedString, cx: &mut Context<'_, Self>) {
        let Some(shown) = &mut self.shown else { return };
        shown.agent = agent;
        self.tell(cx);
        if self.following.is_some() {
            self.read(cx);
        }
    }

    /// The places the keyboard goes to, each with what takes it there.
    pub(crate) fn places(&self, cx: &App) -> Vec<(FocusHandle, FocusHandle)> {
        if self.shown.is_none() {
            return Vec::new();
        }
        let graph = self.graph.read(cx);
        let drawn = graph.focus_handle(cx);
        let places = std::iter::once((drawn.clone(), drawn)).chain(graph.detail_place());
        places.chain(self.aside.place()).collect()
    }

    /// Lights the steps, and says who is at each and how.
    fn tell(&self, cx: &mut Context<'_, Self>) {
        let Some(Shown { agent, work, .. }) = &self.shown else { return };
        let mut marks = Vec::new();
        let mut steps = BTreeMap::new();
        for step in work.steps() {
            let who: Vec<_> = work.kinds_at(&step).into_iter().map(|kind| works(kind, agent)).collect();
            marks.extend(who.iter().map(|words| Mark { step: step.clone(), words: words.clone() }));
            let done = work.about(&step).map(|deed| (deed.act.clone(), said(deed, &work.flow))).collect();
            steps.insert(step.to_string(), AtStep { who, done });
        }
        self.graph.update(cx, |graph, cx| {
            graph.set_marks(marks, cx);
            graph.set_work(Some(AtSteps { steps, idle: words!("Step.idle") }), cx);
        });
    }

    /// Brings the steps into view, once after each choice.
    fn reveal(&mut self, cx: &mut Context<'_, Self>) {
        if std::mem::take(&mut self.to_reveal)
            && let Some(shown) = &self.shown
        {
            let (steps, to_open) = (shown.work.steps(), self.to_open.take());
            let steps: Vec<&str> = steps.iter().map(|step| &**step).collect();
            self.graph.update(cx, |graph, cx| match &to_open {
                Some(step) => graph.open(step, cx),
                None => graph.bring_into_view(&steps, cx),
            });
        }
    }

    /// Looks at the copy again and again, until something else is shown.
    fn follow(&mut self, cx: &mut Context<'_, Self>) {
        let Some(Shown { work, .. }) = &self.shown else { return };
        let mut finder = Finder {
            own: work.folder.clone(),
            window: self.folder.clone(),
            flow: work.flow.clone(),
            seen: None,
            quiet: 0,
        };
        self.asking = None;
        self.following = Some(cx.spawn(async move |view, cx| {
            loop {
                let (next, seen) = cx
                    .background_spawn(async move {
                        let seen = finder.look();
                        (finder, seen)
                    })
                    .await;
                finder = next;
                if view.update(cx, |view, cx| view.see(seen, cx)).is_err() {
                    return;
                }
                cx.background_executor().timer(LOOKS).await;
            }
        }));
    }

    /// Takes the copy as it is now. With none told it is as it was.
    fn see(&mut self, copy: Option<Copy>, cx: &mut Context<'_, Self>) {
        if let Some(copy) = copy {
            let titles = self.titles.len();
            let mut is_new = false;
            for (flow, title) in &copy.titles {
                is_new |= self.titles.insert(flow.clone(), title.clone()).as_ref() != Some(title);
            }
            if is_new || self.titles.len() != titles {
                cx.emit(Titled);
            }
            self.copy = Some(copy);
            self.read(cx);
        } else if self.asking.is_some() {
            // an answer that takes longer than a look is waited for
        } else if self.drawing == Drawing::Unanswered
            || matches!(self.drawing, Drawing::Waiting(_)) && !self.awaits_release(cx)
        {
            self.read(cx);
        }
    }

    fn awaits_release(&self, cx: &App) -> bool {
        let found = self.copy.as_ref().and_then(|copy| copy.found.as_ref());
        found.is_some_and(|found| matches!(Judge::of_pin(&found.pinned.1, cx), Judge::Absent(_)))
    }

    /// Says why the graph is not drawn, in its place.
    fn say(&mut self, drawing: Drawing, why: SharedString, cx: &mut Context<'_, Self>) {
        self.drawing = drawing;
        self.graph.update(cx, |graph, cx| graph.say(why, cx));
        cx.notify();
    }

    /// Has the copy read by the version it is pinned to.
    fn read(&mut self, cx: &mut Context<'_, Self>) {
        let (Some(copy), Some(shown)) = (&self.copy, &self.shown) else { return };
        let Some(found) = copy.found.clone() else {
            let why = words!("Graph.gone", flow = shown.work.flow);
            self.server = None;
            self.asking = None;
            return self.say(Drawing::Gone, why, cx);
        };
        let (place, (folder, pin)) = (copy.place.clone(), found.pinned);
        let judge = Judge::of_pin(&pin, cx);
        if let Judge::Absent(version) = judge {
            self.server = None;
            self.asking = None;
            if self.fetching.as_ref().is_none_or(|(of, _)| *of != version) {
                self.fetching = Some((version.clone(), judges::fetch(&version, cx)));
            }
            let why = words!("Graph.waiting", version = version);
            return self.say(Drawing::Waiting(version), why, cx);
        }
        self.fetching = None;

        let is_it = |server: &&Server| server.place == place && server.folder == folder && server.judge == judge;
        let language = if let Some(server) = self.server.as_ref().filter(is_it) {
            // the file may be there only now
            server.language.read(cx).changed_on_disk(&[(found.file.clone(), Change::Made)]);
            server.language.clone()
        } else {
            self.server = None;
            match Language::start(&place, &folder, &judge, cx) {
                Ok(Some(language)) => {
                    cx.subscribe(&language, |view, language, news, _| {
                        // it is started again once the copy is another
                        if matches!(news, News::Stopped) {
                            view.server.take_if(|server| server.language == language);
                        }
                    })
                    .detach();
                    self.server = Some(Server { place, folder, judge, language: language.clone() });
                    language
                }
                Ok(None) => return self.say(Drawing::Read, words!("Problems.notChecked"), cx),
                Err(error) => return self.say(Drawing::Read, error.to_string().into(), cx),
            }
        };
        let version = if let Pin::Version(version) = pin { version } else { VERSION.to_owned() };
        let answer = language.update(cx, |language, _| language.ask_for_flow(&found.file));
        self.asking = Some(cx.spawn(async move |view, cx| {
            let answer = answer.await;
            // a view that is gone draws nothing
            let _ = view.update(cx, |view, cx| {
                let answer = answer.map_err(|why| language.read(cx).plainly(&why));
                view.asking = None;
                view.take(answer, &version, cx);
            });
        }));
    }

    /// Draws what the server answered.
    fn take(&mut self, answer: Result<Value, String>, version: &str, cx: &mut Context<'_, Self>) {
        let why: SharedString = match answer {
            Ok(Value::Null) => {
                self.drawing = Drawing::Unanswered;
                self.graph.update(cx, |graph, cx| graph.keep(words!("Problems.notCheckedYet"), cx));
                return cx.notify();
            }
            Ok(answer) => match Flow::read(answer) {
                Ok(flow) => {
                    self.drawing = Drawing::Read;
                    self.graph.update(cx, |graph, cx| graph.show(without_places(flow), cx));
                    self.reveal(cx);
                    return cx.notify();
                }
                Err(NotRead::OtherVersion(_)) => {
                    return self.say(Drawing::Outside, words!("Graph.outside", version = version), cx);
                }
                Err(error) => error.to_string().into(),
            },
            Err(why) => why.into(),
        };
        // one that is being edited may not read for a while
        self.drawing = Drawing::Read;
        self.graph.update(cx, |graph, cx| graph.keep(why, cx));
        cx.notify();
    }

    /// The lit steps that are not in the drawing: all of them, while there is none.
    fn not_drawn(&self, cx: &App) -> Vec<SharedString> {
        let graph = self.graph.read(cx);
        if self.drawing == Drawing::Reading || graph.is_laying() {
            return Vec::new();
        }
        let steps = self.shown.as_ref().map_or_default(|shown| shown.work.steps());
        steps.into_iter().filter(|step| !graph.has_step(step)).collect()
    }

    /// Has a button for each of these steps, and for each act listed of the one picked.
    fn hold_aside(&mut self, steps: &[SharedString], window: &mut Window, cx: &mut Context<'_, Self>) {
        let mut buttons: Vec<SharedString> = steps.iter().map(|step| button_of(step)).collect();
        if let (Some(picked), Some(shown)) = (self.picked.as_ref().filter(|picked| steps.contains(picked)), &self.shown)
        {
            let mut acts = shown.work.about(picked).map(|deed| button_of(&deed.act));
            buttons.extend(acts.by_ref().take(self.acts));
            buttons.extend(acts.next().map(|_| MORE));
        }
        let drawing = self.graph.read(cx).focus_handle(cx);
        self.aside.hold(&buttons, &drawing, window, cx);
    }

    /// The steps that are not in the drawing, by the name the record has for them. The one picked has its acts under it.
    fn list_of(&self, steps: Vec<SharedString>, window: &Window, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let shown = self.shown.as_ref();
        let item = |step: SharedString| {
            let Some(Shown { agent, work, .. }) = shown else { return div().into_any_element() };
            let is_picked = self.picked.as_ref() == Some(&step);
            let kinds = work.kinds_at(&step).into_iter().map(|kind| works_at(kind, agent, &step));
            let name = kinds.map(String::from).collect::<Vec<_>>().join(". ");
            let about = || work.about(&step).filter(|_| is_picked);
            let done = about().take(self.acts).map(|deed| {
                let act = deed.act.clone();
                let open = move |_: &mut Self, cx: &mut Context<'_, Self>| cx.emit(Opened(act.clone()));
                let id = button_of(&deed.act);
                let button = self.button(&id, |button| button.label(said(deed, &work.flow)), open, cx);
                div().id(id).role(Role::ListItem).pl_4().child(button)
            });
            let acts = div().id(SharedString::from(format!("acts at {step}"))).role(Role::List);
            let acts = acts.aria_label(words!("Step.acts")).children(done);
            let left = about().count().saturating_sub(self.acts);
            let more = (left > 0).then(|| {
                let more = |view: &mut Self, cx: &mut Context<'_, Self>| {
                    view.acts += ACTS;
                    cx.notify();
                };
                let words = words!("Resting.more", count = left.min(ACTS));
                div().pl_4().child(self.button(&MORE, |button| button.label(words), more, cx))
            });
            let id = button_of(&step);
            // F(desktop.agents.watch) `PICK_LIT_STEP`
            let pick = move |view: &mut Self, cx: &mut Context<'_, Self>| {
                view.picked = if view.picked.as_ref() == Some(&step) { None } else { Some(step.clone()) };
                view.acts = ACTS;
                cx.notify();
            };
            let button = self.button(&id, |button| button.label(name).toggled(is_picked), pick, cx);
            let item = div().id(id).role(Role::ListItem).flex().flex_col().items_start();
            item.child(button).when(is_picked, |item| item.child(acts)).children(more).into_any_element()
        };
        let name = words!("Graph.notDrawn");
        let list = div().id("steps-aside").role(Role::List).aria_label(name.clone()).test_support();
        let list = list.flex().flex_col().children(steps.into_iter().map(item));
        let whole = self.aside.frame(div().id("steps-aside-whole"), window, cx).flex_none().max_h(relative(0.4));
        // a screen reader has these words as the list's name
        whole.px_4().py_2().text_sm().child(div().font_weight(FontWeight::SEMIBOLD).child(name)).child(list)
    }

    /// A button among those steps, pressed out of sight too.
    fn button(
        &self,
        id: &SharedString,
        as_it_is: impl FnOnce(Button) -> Button,
        press: impl Fn(&mut Self, &mut Context<'_, Self>) + 'static,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let Some(place) = self.aside.button(id) else { return div().into_any_element() };
        let press = Rc::new(press);
        let (again, view) = (press.clone(), cx.entity());
        let button = as_it_is(Button::new(id.clone()).small().ghost()).track_focus(place);
        let button = button.on_click(cx.listener(move |view, _, _, cx| press(view, cx)));
        // GPUI would click where it was drawn, and out of sight that is on nothing
        let button = Reached(button).on_a11y_action(accesskit::Action::Click, move |_, _, cx| {
            view.update(cx, |view, cx| again(view, cx));
        });
        self.aside.around(button.0, place).into_any_element()
    }
}

/// What the button about a step or an act is told from the others by.
fn button_of(about: &str) -> SharedString {
    format!("aside {about}").into()
}

/// The button that lists more acts.
const MORE: SharedString = SharedString::new_static("more acts aside");
/// How many acts about a step are listed, and how many more at each press of that.
const ACTS: usize = 100;

impl Render for AgentGraph {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let whole = div().size_full().flex().flex_col();
        let aside = self.not_drawn(cx);
        self.hold_aside(&aside, window, cx);
        let Some(Shown { work, .. }) = &self.shown else {
            return whole.child(warning("graph-unknown", words!("Graph.unknown"), cx));
        };
        let is_unknown = work.steps().is_empty();
        let is_drawn = self.graph.read(cx).has_drawing();
        let is_folders = is_drawn && self.copy.as_ref().is_some_and(|copy| !copy.is_own);
        let copy = is_folders.then(|| text("folder-copy", words!("Graph.folderCopy", worktree = work.worktree)));
        let legend = is_drawn.then(|| text("legend", words!("Graph.legend")).text_color(cx.theme().muted_foreground));
        let aside = (!aside.is_empty()).then(|| self.list_of(aside, window, cx));
        let graph = div().min_h(px(0.)).border_t_1().border_color(cx.theme().border).child(self.graph.clone());
        // what is said in its place is short, and the steps come under that
        let graph = if is_drawn || aside.is_none() { graph.flex_1() } else { graph.flex_none().h(px(64.)) };
        whole
            .when(is_unknown, |whole| whole.child(warning("step-unknown", words!("Graph.stepUnknown"), cx)))
            .children(copy)
            .child(graph)
            .children(legend)
            .children(aside)
    }
}

pub(crate) fn text(id: &'static str, words: SharedString) -> gpui_kit::Stateful<Div> {
    let text = div().id(id).role(Role::Label).aria_value(words.clone());
    text.flex_none().px_4().py_2().text_sm().child(words)
}

pub(crate) fn warning(id: &'static str, words: SharedString, cx: &App) -> AnyElement {
    let line = div().flex_none().mx_4().my_2().pl_2().border_l_2().border_color(cx.theme().warning).text_sm();
    line.child(LiveRegion::new(id, words)).into_any_element()
}

/// The flow with no place in a text: that is the worktree's, and no window may have it open.
pub(crate) fn without_places(mut flow: Flow) -> Flow {
    flow.states.iter_mut().for_each(|state| state.place = None);
    flow.transitions.iter_mut().for_each(|transition| transition.place = None);
    flow
}

/// How an agent works, said after a step's own name.
pub(crate) fn works(kind: Kind, agent: &str) -> SharedString {
    match kind {
        Kind::EditsGraph => words!("Works.edits", agent = agent),
        Kind::ChangesCode => words!("Works.codes", agent = agent),
        Kind::Reviews => words!("Works.reviews", agent = agent),
        Kind::Tests => words!("Works.tests", agent = agent),
    }
}

/// The same with the step.
fn works_at(kind: Kind, agent: &str, step: &str) -> SharedString {
    match kind {
        Kind::EditsGraph => words!("Step.edits", agent = agent, step = step),
        Kind::ChangesCode => words!("Step.codes", agent = agent, step = step),
        Kind::Reviews => words!("Step.reviews", agent = agent, step = step),
        Kind::Tests => words!("Step.tests", agent = agent, step = step),
    }
}

/// The words of the button that opens an act: when it was and what was done.
fn said(deed: &Deed, flow: &str) -> SharedString {
    let act = title_of(&Done { kind: deed.kind, path: deed.path.clone(), flow: Some(flow.to_owned().into()) });
    words!("Step.act", act = words!("Step.did", at = moments::within_a_sentence(deed.at), act = act))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn a_copy_is_told_once_and_again_when_it_is_another() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let put = |path: &str, text: &str| {
            let file = dir.path().join(path);
            fs::create_dir_all(file.parent().unwrap_or(Path::new("")))?;
            fs::write(file, text)
        };
        put("window/pay/flow.yaml", "id: shop.pay\ntitle: Pay\n")?;
        put("fix/graphs/pay/flow.yaml", "id: shop.pay\ntitle: Pay twice\n")?;
        let (own, window) = (dir.path().join("fix"), dir.path().join("window"));
        let mut finder = Finder { own: own.clone(), window, flow: "shop.pay".into(), seen: None, quiet: 0 };
        let file = |copy: &Copy| copy.found.as_ref().map(|found| found.file.clone());

        let first = finder.look().ok_or("it is there")?;
        assert_eq!((first.is_own, file(&first).as_deref()), (true, Some("graphs/pay/flow.yaml")));
        assert_eq!(first.titles.get("shop.pay").map(|title| &**title), Some("Pay twice"));
        assert!((0..2 * QUIET_LOOKS).all(|_| finder.look().is_none()), "nothing is new");

        put("fix/graphs/pay/flow.yaml", "id: shop.pay\ntitle: Pay three times\n")?;
        assert!(finder.look().is_some(), "its text is another");
        put("fix/delurio.yaml", "delurio: 0.29.0\n")?;
        let pinned = finder.look().and_then(|copy| copy.found).map(|found| found.pinned);
        assert_eq!(pinned, Some((String::new(), Pin::Version("0.29.0".to_owned()))));

        fs::rename(own.join("graphs/pay"), own.join("graphs/till"))?;
        assert_eq!(finder.look().as_ref().and_then(file).as_deref(), Some("graphs/till/flow.yaml"));
        fs::remove_dir_all(own.join("graphs"))?;
        assert_eq!(finder.look().map(|copy| (copy.is_own, copy.found)), Some((true, None)));

        fs::remove_dir_all(&own)?;
        let stands_in = finder.look().ok_or("the worktree is gone")?;
        assert_eq!((stands_in.is_own, file(&stands_in).as_deref()), (false, Some("pay/flow.yaml")));
        Ok(())
    }
}
