//! The Graphs screen, F(desktop.graphs.overview): every graph of the folder, those agents are at work on first, and of
//! the one opened who works on which of its steps. It writes nothing. The graphs are drawn as the window's own servers
//! read them, so that they are those of its graph view.

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use delurio_core::check::VERSION;
use delurio_desktop_layout::{Flow, Graph as Plan, NotRead};
use delurio_desktop_source::Place;
use delurio_record::Kind;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Empty, Entity, EntityId, EventEmitter, FocusHandle,
    Focusable as _, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window, accesskit,
    base::TestSupportExt as _,
    canvas,
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
        live_region::LiveRegion,
    },
    div,
    prelude::FluentBuilder as _,
    px, relative,
};
use serde_json::Value;

use crate::{
    agent_graph::{text, warning, without_places, works},
    agents,
    agents_view::heading,
    drawing,
    fold::Typed,
    graph_view::{AtStep, AtSteps, GraphView, Mark},
    graphs::{Clash, Following, Graph, On, Overview, Stamp},
    language::Change,
    lists::{self, Lists, Shown},
    pinned::Standing,
    rows::Row,
    scene::{Look, Scene, size_of},
    scrolled::Scrolled,
    settings_window::Reached,
    spans::Spans,
    tongue,
    viewport::Viewport,
    window::MainView,
    words::words,
};

/// How often the folder and the record are looked at.
const LOOKS: Duration = Duration::from_secs(1);

/// The room round a small drawing.
const MARGIN: f64 = 5.;

/// The person goes to an agent, with the graph they saw it on (F(desktop.graphs.overview) `OPEN_AGENT`).
pub(crate) struct AgentOpened {
    pub(crate) session: SharedString,
    pub(crate) flow: SharedString,
}

/// Where the flow stands. In `overview` a graph may be open, which is its `graphOpen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// F(desktop.graphs.overview) `reading`.
    Reading,
    /// F(desktop.graphs.overview) `overview`.
    Overview,
    /// F(desktop.graphs.overview) `noGraphs`.
    NoGraphs,
}

/// One of the lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Which {
    /// The graphs that agents are at work on.
    Worked,
    /// Every other.
    Rest,
    /// Those at work on the graph that is open.
    Agents,
}

/// Whether a graph can be drawn (F(desktop.graphs.overview) `drawing`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Drawing {
    /// The server has not read the folder yet, and is asked again.
    Unanswered,
    Drawn,
    /// This version is on its way, or cannot be had.
    Waiting(String),
    /// This version's model is one that this app does not draw.
    Outside(String),
    /// Nothing reads the folder's graphs.
    Unread,
    /// Its text does not read, or it cannot be laid out.
    Failed(SharedString),
}

/// What is known of a graph's drawing.
struct Picture {
    drawing: Drawing,
    /// The last right one.
    flow: Option<Flow>,
    scene: Option<Rc<Scene>>,
    /// The file it was asked about, and who answered.
    stamp: Stamp,
    by: Option<EntityId>,
    /// It is asked about once more: the server may have read the file a moment later than this app did.
    again: bool,
}

pub(crate) struct GraphsView {
    folder: Place,
    window: AnyWindowHandle,
    main: WeakEntity<MainView>,
    step: Step,
    seen: Overview,
    /// The graphs of the two lists, as they stand on screen: see [`Self::arrange`].
    worked: Vec<SharedString>,
    rest: Vec<SharedString>,
    /// The pointer is on the lists.
    is_under_pointer: bool,
    search: Entity<InputState>,
    /// The graph that is open, by its flow's id.
    open: Option<SharedString>,
    graph: Entity<GraphView>,
    /// Its lit steps are to be brought into view once it is drawn.
    to_reveal: bool,
    /// The step picked where there is no drawing.
    picked: Option<SharedString>,
    /// The lit steps there, and what is said of clashes, as they are scrolled.
    lit: Scrolled,
    clashes: Scrolled,
    pictures: BTreeMap<SharedString, Picture>,
    /// The graphs that were not there when the screen was first shown: what judges them may not know of them.
    added: BTreeSet<SharedString>,
    /// The graphs to ask about, and the question on its way.
    due: BTreeSet<SharedString>,
    asking: Option<Task<()>>,
    title: FocusHandle,
    back: FocusHandle,
    try_again: FocusHandle,
    lists: [Shown; 3],
    /// Looks at the folder and the record, for as long as the screen is shown.
    following: Option<Task<()>>,
    _typed: Subscription,
}

impl EventEmitter<AgentOpened> for GraphsView {}

impl GraphsView {
    pub(crate) fn new(
        folder: Place,
        main: WeakEntity<MainView>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe(&search, |view, _, event: &InputEvent, cx| {
            // F(desktop.graphs.overview) `SEARCH`
            if matches!(event, InputEvent::Change) {
                view.relist(cx);
                cx.notify();
            }
        });
        Self {
            folder,
            window: window.window_handle(),
            main,
            step: Step::Reading,
            seen: Overview::default(),
            worked: Vec::new(),
            rest: Vec::new(),
            is_under_pointer: false,
            search,
            open: None,
            graph: cx.new(GraphView::new),
            to_reveal: false,
            picked: None,
            lit: Scrolled::new(cx),
            clashes: Scrolled::new(cx),
            pictures: BTreeMap::new(),
            added: BTreeSet::new(),
            due: BTreeSet::new(),
            asking: None,
            title: cx.focus_handle(),
            back: cx.focus_handle(),
            try_again: cx.focus_handle(),
            lists: std::array::from_fn(|_| Shown::new(cx)),
            following: None,
            _typed: typed,
        }
    }

    /// The screen is shown: what it had stays on it until the folder and the record were read again.
    pub(crate) fn show(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.search.update(cx, |search, cx| search.set_value("", window, cx));
        // an open file may have been edited since
        self.pictures.values_mut().for_each(|picture| picture.again = true);
        self.is_under_pointer = false;
        self.arrange(window, cx);
        self.read(cx);
    }

    /// The screen is left: nothing is read for it any more.
    pub(crate) fn hide(&mut self) {
        self.following = None;
        self.asking = None;
        self.due.clear();
        self.open = None;
    }

    /// Where the keyboard goes as the screen is shown.
    pub(crate) fn title(&self) -> &FocusHandle {
        &self.title
    }

    /// What the window's content is called while this is shown.
    pub(crate) fn page(&self) -> SharedString {
        match self.opened() {
            Some(graph) => words!("Graph.page", title = graph.name()),
            None => words!("Graphs.page", folder = self.folder.name()),
        }
    }

    /// Whether the keyboard is in the search.
    pub(crate) fn is_searching(&self, window: &Window, cx: &App) -> bool {
        self.search.focus_handle(cx).is_focused(window)
    }

    /// The places the keyboard goes to, one after the other, each with what takes it there.
    pub(crate) fn places(&self, cx: &App) -> Vec<(FocusHandle, FocusHandle)> {
        let alone = |place: &FocusHandle| (place.clone(), place.clone());
        let list = |which: Which| {
            Some(&self.list(which)).filter(|list| !list.rows.is_empty()).map(|list| alone(&list.keyboard))
        };
        let again = (self.step == Step::Overview && !self.seen.is_read).then(|| alone(&self.try_again));
        if self.step != Step::Overview {
            vec![alone(&self.title)]
        } else if self.open.is_some() {
            let graph = self.graph.read(cx);
            let drawn = alone(&graph.focus_handle(cx));
            let places = std::iter::once(alone(&self.back)).chain(again).chain(self.clashes.place()).chain([drawn]);
            let places = places.chain(graph.detail_place()).chain(self.lit.place());
            places.chain(list(Which::Agents)).collect()
        } else {
            let search = alone(&self.search.focus_handle(cx));
            again.into_iter().chain(list(Which::Worked)).chain([search]).chain(list(Which::Rest)).collect()
        }
    }

    /// Says all of it in the language the app speaks now.
    pub(crate) fn speak_anew(&mut self, cx: &mut Context<'_, Self>) {
        self.relist(cx);
        self.tell(cx);
        self.draw_open(cx);
        cx.notify();
    }

    fn opened(&self) -> Option<&Graph> {
        self.seen.get(self.open.as_ref()?)
    }

    /// Looks at the folder and the record again and again, until the screen is left.
    fn read(&mut self, cx: &mut Context<'_, Self>) {
        let (record, folder, window) = (agents::record(cx), self.folder.clone(), self.window);
        self.following = Some(cx.spawn(async move |view, cx| {
            let started = cx.background_spawn(async move { Following::start(record.as_ref(), folder) });
            let mut following = started.await;
            loop {
                let (next, seen) = cx
                    .background_spawn(async move {
                        let seen = following.look();
                        (following, seen)
                    })
                    .await;
                following = next;
                let taken = window.update(cx, |_, window, cx| view.update(cx, |view, cx| view.take(seen, window, cx)));
                // a window closed meanwhile shows nothing
                if !matches!(taken, Ok(Ok(()))) {
                    return;
                }
                cx.background_executor().timer(LOOKS).await;
            }
        }));
        cx.notify();
    }

    /// F(desktop.graphs.overview) `RECORD_CHANGED`, `GRAPH_ADDED`, or the end of `reading`. With nothing told all is as
    /// it was, but for who has the pointer and the keyboard, and what the servers know.
    fn take(&mut self, seen: Option<Overview>, window: &mut Window, cx: &mut Context<'_, Self>) {
        let was_at = self.places(cx).into_iter().find(|(place, _)| place.contains_focused(window, cx));
        if let Some(seen) = seen {
            if self.step != Step::Reading {
                let new = seen.graphs.iter().map(|graph| &graph.flow).filter(|flow| self.seen.get(flow).is_none());
                self.added.extend(new.cloned());
            }
            self.seen = seen;
            self.pictures.retain(|flow, _| self.seen.get(flow).is_some());
            if self.opened().is_none() {
                // its file is gone, and the graph with it
                self.open = None;
            }
            self.tell(cx);
            cx.notify();
        }
        self.step = if self.seen.graphs.is_empty() { Step::NoGraphs } else { Step::Overview };
        self.arrange(window, cx);
        // the keyboard goes to the title from what is no longer there
        if let Some((was_at, _)) = was_at
            && !self.places(cx).iter().any(|(place, _)| *place == was_at)
        {
            self.title.focus(window, cx);
        }
        self.look_at_pictures(cx);
    }

    /// Puts the graphs in the two lists. While the pointer or the keyboard is on those none goes from one to the other,
    /// and only what is said of each follows (F(desktop.graphs.overview) `nothing-moves-under-the-reader`).
    fn arrange(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let has_keyboard = [Which::Worked, Which::Rest].map(|which| self.list(which).keyboard.is_focused(window));
        // of a record that is not read nobody knows who is on any of them, and none is left among those worked on
        let is_held = self.seen.is_read && (self.is_under_pointer || has_keyboard.contains(&true));
        if is_held && self.open.is_none() {
            let seen = &self.seen;
            self.worked.retain(|flow| seen.get(flow).is_some());
            self.rest.retain(|flow| seen.get(flow).is_some());
            let is_new = |flow: &&SharedString| !self.worked.contains(flow) && !self.rest.contains(flow);
            let new: Vec<_> = seen.graphs.iter().map(|graph| &graph.flow).filter(is_new).cloned().collect();
            self.rest.extend(new);
        } else {
            self.worked = self.seen.worked().into_iter().map(|graph| graph.flow.clone()).collect();
            let rest = self.seen.graphs.iter().map(|graph| &graph.flow).filter(|flow| !self.worked.contains(flow));
            self.rest = rest.cloned().collect();
        }
        self.relist(cx);
    }

    /// Whether what is searched for is a graph that agents are at work on, which is listed above the search.
    fn finds_worked(&self, cx: &App) -> bool {
        let typed = self.search.read(cx).value();
        let typed = Typed::new(typed.trim());
        self.worked.iter().filter_map(|flow| self.seen.get(flow)).any(|graph| is_found(graph, &typed))
    }

    /// Makes the rows of the lists anew.
    fn relist(&mut self, cx: &mut Context<'_, Self>) {
        let typed = self.search.read(cx).value();
        let typed = Typed::new(typed.trim());
        let graphs = |flows: &[SharedString]| flows.iter().filter_map(|flow| self.seen.get(flow)).collect::<Vec<_>>();
        let left = |graph: &Graph| {
            // one that nobody is on any more stays for as long as the reader is there
            let words = words!("Worked.item", title = graph.name(), flow = graph.flow, work = words!("On.nobody"));
            row_saying(words, &graph.flow)
        };
        let worked = graphs(&self.worked).into_iter();
        let worked = worked.map(|graph| if graph.on.is_empty() { left(graph) } else { row_of(graph) }).collect();
        let rest = graphs(&self.rest).into_iter().filter(|graph| is_found(graph, &typed)).map(row_of).collect();
        let agents = self.opened().map_or_default(|graph| graph.on.iter().map(|on| row_of_agent(graph, on)).collect());
        for (list, rows) in self.lists.iter_mut().zip([worked, rest, agents]) {
            if list.list(rows) {
                cx.notify();
            }
        }
    }

    /// Lights the steps of the graph that is open, and says who is at each and how.
    fn tell(&mut self, cx: &mut Context<'_, Self>) {
        let Some(graph) = self.opened() else { return };
        let (mut marks, mut steps) = (Vec::new(), BTreeMap::new());
        for step in graph.lit() {
            let mut who = at_step(graph, &step);
            marks.extend(who.iter().map(|words| Mark { step: step.clone(), words: words.clone() }));
            who.push(words!("Step.work", step = graph.step(&step)));
            steps.insert(step.to_string(), AtStep { who, done: Vec::new() });
        }
        // that nobody is at a step is said only when it is known
        let work = self.seen.is_read.then(|| AtSteps { steps, idle: words!("Overview.idle") });
        self.graph.update(cx, |graph, cx| {
            graph.set_marks(marks, cx);
            graph.set_work(work, cx);
        });
    }

    /// F(desktop.graphs.overview) `OPEN_GRAPH`.
    fn open_graph(&mut self, flow: SharedString, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open = Some(flow.clone());
        (self.to_reveal, self.picked, self.is_under_pointer) = (true, None, false);
        // another one's is not left under this one's name
        self.graph.update(cx, |graph, cx| graph.say(words!("Graph.drawing"), cx));
        self.tell(cx);
        self.draw_open(cx);
        self.relist(cx);
        self.due.insert(flow);
        self.ask(cx);
        self.title.focus(window, cx);
        cx.notify();
    }

    /// F(desktop.graphs.overview) `ALL_GRAPHS`: the keyboard goes to the graph that was open.
    fn close_graph(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(flow) = self.open.take() else { return };
        self.arrange(window, cx);
        let at =
            [Which::Worked, Which::Rest].into_iter().find_map(|which| Some((which, self.list(which).place_of(&flow)?)));
        if let Some((which, at)) = at {
            lists::go_to(self, which, at, cx);
            self.list(which).keyboard.clone().focus(window, cx);
        } else {
            self.title.focus(window, cx);
        }
        cx.notify();
    }

    /// F(desktop.graphs.overview) `TRY_AGAIN`.
    fn try_again(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        (self.step, self.open) = (Step::Reading, None);
        self.title.focus(window, cx);
        self.read(cx);
    }

    /// Has every graph drawn that is not as its file is now.
    fn look_at_pictures(&mut self, cx: &mut Context<'_, Self>) {
        let Some(main) = self.main.upgrade() else { return };
        let main = main.read(cx);
        for graph in &self.seen.graphs {
            let is_due = self.pictures.get(&graph.flow).is_none_or(|picture| {
                let by = main.judge_of(&graph.file).map(Entity::entity_id);
                let is_told_anew = match by {
                    Some(_) => match picture.drawing {
                        Drawing::Unanswered => true,
                        Drawing::Unread => !main.has_broken_pin(&graph.file),
                        _ => false,
                    },
                    None => picture.drawing != not_read(&main.standing_of(&graph.file)),
                };
                picture.again || picture.stamp != graph.stamp || picture.by != by || is_told_anew
            });
            if is_due {
                self.due.insert(graph.flow.clone());
            }
        }
        self.ask(cx);
    }

    /// Asks for the next graph that is due: the one that is open first, then those at the top. One question at a time,
    /// so that the window's own are not kept waiting.
    fn ask(&mut self, cx: &mut Context<'_, Self>) {
        if self.asking.is_some() {
            return;
        }
        let first = self.open.iter().chain(&self.worked).find(|flow| self.due.contains(*flow)).cloned();
        let Some(flow) = first.or_else(|| self.due.first().cloned()) else { return };
        self.due.remove(&flow);
        let Some(graph) = self.seen.get(&flow) else { return self.ask(cx) };
        let (file, stamp, main) = (graph.file.clone(), graph.stamp, self.main.clone());
        // what judges it may not know yet that the file is another. It is told no more than that: it checks the folder
        // anew for each change, and what it was at is lost
        let change = if self.added.remove(&flow) {
            Some(Change::Made)
        } else {
            self.pictures.get(&flow).filter(|picture| picture.stamp != stamp).map(|_| Change::Changed)
        };
        self.asking = Some(cx.spawn(async move |view, cx| {
            let asked = main.update(cx, |main, cx| {
                main.start_judge_of(&file, cx);
                let standing = main.standing_of(&file);
                let Some(language) = main.judge_of(&file).cloned() else { return Err(standing) };
                let is_broken = main.has_broken_pin(&file);
                let answer = language.update(cx, |language, _| {
                    language.changed_on_disk(
                        &change.map(|change| (file.to_string(), change)).into_iter().collect::<Vec<_>>(),
                    );
                    language.ask_for_flow(&file)
                });
                Ok((language, standing, is_broken, answer))
            });
            // a window closed meanwhile draws nothing
            let Ok(asked) = asked else { return };
            let (by, read) = match asked {
                Err(standing) => (None, Err(not_read(&standing))),
                Ok((language, _, true, _)) => (Some(language.entity_id()), Err(Drawing::Unread)),
                Ok((language, standing, false, answer)) => {
                    let answer = answer.await;
                    let answer = answer.map_err(|why| language.read_with(cx, |language, _| language.plainly(&why)));
                    (Some(language.entity_id()), read(answer, &standing))
                }
            };
            let always = words!("Graph.always");
            let plan = read.as_ref().ok().and_then(|flow| Plan::of(flow, &always)).map(Arc::new);
            let laid = match plan {
                Some(plan) => Some((plan.clone(), cx.update(|cx| drawing::lay(plan, cx)).await)),
                None => None,
            };
            let _ = view.update(cx, |view, cx| {
                view.asking = None;
                view.draw(&flow, stamp, by, read, |flow| {
                    let (plan, laid) = laid?;
                    Some(Rc::new(Scene::new(flow.clone(), plan, laid.ok()?, Spans::default())))
                });
                if view.open.as_ref() == Some(&flow) {
                    view.draw_open(cx);
                }
                cx.notify();
                view.ask(cx);
            });
        }));
    }

    /// Takes what was answered about a graph.
    fn draw(
        &mut self,
        flow: &SharedString,
        stamp: Stamp,
        by: Option<EntityId>,
        read: Result<Flow, Drawing>,
        scene: impl FnOnce(&Flow) -> Option<Rc<Scene>>,
    ) {
        let before = self.pictures.remove(flow);
        let again = before.as_ref().is_some_and(|before| before.stamp != stamp);
        let picture = match read {
            Ok(read) => {
                let scene = scene(&read);
                Picture { drawing: Drawing::Drawn, flow: Some(read), scene, stamp, by, again }
            }
            Err(drawing) => {
                // one that is being edited may not read for a while, and then its last drawing stays
                let may_pass = matches!(drawing, Drawing::Failed(_) | Drawing::Unanswered);
                let (flow, scene) =
                    before.filter(|_| may_pass).map_or((None, None), |before| (before.flow, before.scene));
                Picture { drawing, flow, scene, stamp, by, again }
            }
        };
        self.pictures.insert(flow.clone(), picture);
    }

    /// Shows the graph that is open as it is known now, or says why it is not drawn.
    fn draw_open(&mut self, cx: &mut Context<'_, Self>) {
        let Some(graph) = self.opened() else { return };
        let Some(picture) = self.pictures.get(&graph.flow) else { return };
        let (drawing, flow) = (picture.drawing.clone(), picture.flow.clone());
        let lit = graph.lit();
        let is_first = flow.is_some() && std::mem::take(&mut self.to_reveal);
        self.graph.update(cx, |graph, cx| {
            if let Some(flow) = flow {
                graph.show(without_places(flow), cx);
            }
            if is_first {
                let lit: Vec<&str> = lit.iter().map(|step| &**step).collect();
                graph.bring_into_view(&lit, cx);
            }
            match drawing {
                Drawing::Drawn => {}
                Drawing::Unanswered => graph.keep(words!("Problems.notCheckedYet"), cx),
                Drawing::Failed(why) => graph.keep(why, cx),
                Drawing::Unread => graph.say(words!("Problems.notChecked"), cx),
                Drawing::Waiting(version) => graph.say(words!("Overview.waiting", version = version), cx),
                Drawing::Outside(version) => graph.say(words!("Overview.outside", version = version), cx),
            }
        });
    }

    /// The record could not be read: that is said, and what can be done.
    fn unreadable(&self, cx: &Context<'_, Self>) -> Option<impl IntoElement + use<>> {
        let why = (!self.seen.is_read).then(|| words!("Graphs.unreadable"))?;
        let alert = div().id("unreadable").role(Role::Alert).aria_label(why.clone()).test_support();
        let again = Button::new("try-again").label(words!("Graphs.tryAgain")).track_focus(&self.try_again);
        let again = again.on_click(cx.listener(|view, _, window, cx| view.try_again(window, cx)));
        let both = div().flex_none().px_6().pb_3().flex().flex_col().items_start().gap_2().text_sm();
        Some(both.child(alert.text_color(cx.theme().danger).child(why)).child(again))
    }

    /// What is said once of the drawings that are not there.
    fn undrawn(&self) -> impl Iterator<Item = AnyElement> {
        let why = |drawing: &Drawing| match drawing {
            Drawing::Waiting(version) => Some(words!("Overview.waiting", version = version)),
            Drawing::Outside(version) => Some(words!("Overview.outside", version = version)),
            _ => None,
        };
        // folders in it may pin others
        let all: BTreeSet<_> = self.pictures.values().filter_map(|picture| why(&picture.drawing)).collect();
        all.into_iter().enumerate().map(|(at, why)| {
            let text = div().id(("undrawn", at)).role(Role::Label).aria_value(why.clone()).test_support();
            text.flex_none().px_6().py_1().text_sm().child(why).into_any_element()
        })
    }

    fn overview(&self, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let worked = self.seen.graphs.iter().filter(|graph| !graph.on.is_empty()).count();
        let headed = |id: &'static str, words: SharedString| heading(id, 2, words).flex_none().text_base();
        // while the pointer is on it, a graph that nobody works on any more stays in its place
        let top = (!self.list(Which::Worked).rows.is_empty()).then(|| {
            let name = words!("Worked.title", count = worked);
            let list =
                lists::drawn(self, Which::Worked, "worked", name.clone(), SharedString::default(), false, window, cx);
            let whole = div().flex_none().max_h(relative(0.55)).flex().flex_col().min_h(px(0.)).px_3();
            whole.child(headed("worked-title", name).px_3().pb_1()).child(list)
        });
        let nobody = self.seen.is_read && worked == 0 && self.seen.unplaced == 0;
        let nobody = nobody.then(|| text("nobody", words!("Worked.none")).px_6());
        let unplaced = (self.seen.is_read && self.seen.unplaced > 0).then(|| {
            let words = words!("Worked.unplaced", count = self.seen.unplaced);
            div().flex_none().px_2().child(warning("unplaced", words, cx))
        });
        let name = words!("Rest.title");
        let search = Input::new(&self.search).id("search-graphs").role(Role::SearchInput);
        let search = search.aria_label(words!("Rest.search"));
        let label = div().text_sm().text_color(cx.theme().muted_foreground).child(words!("Rest.search"));
        let head = div().flex_none().flex().items_center().gap_3().px_3().pt_4().pb_1();
        let head =
            head.child(headed("rest-title", name.clone()).flex_1()).child(label).child(div().w(px(260.)).child(search));
        let is_empty = self.list(Which::Rest).rows.is_empty();
        let rest = if !is_empty {
            lists::drawn(self, Which::Rest, "rest", name, SharedString::default(), true, window, cx).into_any_element()
        } else if self.search.read(cx).value().trim().is_empty() || self.finds_worked(cx) {
            Empty.into_any_element()
        } else {
            div()
                .px_3()
                .py_2()
                .text_sm()
                .child(LiveRegion::new("nothing-found", words!("Rest.nothing")))
                .into_any_element()
        };
        let under = div().flex_1().min_h(px(0.)).flex().flex_col().px_3().pb_2().child(head).child(rest);
        div()
            .id("graph-lists")
            .flex_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .on_mouse_move(cx.listener(|view, _, _, _| view.is_under_pointer = true))
            // that it is over them is told of a pointer that has left the window too, at the next frame
            .on_hover(cx.listener(|view, is_over: &bool, _, _| view.is_under_pointer &= *is_over))
            .children(nobody)
            .children(unplaced)
            .children(self.undrawn())
            .children(top)
            .child(under)
            .into_any_element()
    }

    /// The graph that is open, with those at work on it beside it.
    fn drawn_open(&self, graph: &Graph, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let clashes = graph.clashes();
        let clashes = (!clashes.is_empty()).then(|| {
            let items = clashes.iter().enumerate().map(|(at, clash)| {
                let words = words_of_clash(graph, clash);
                let item = div().id(("clash", at)).role(Role::Alert).aria_label(words.clone()).test_support();
                item.pl_2().border_l_2().border_color(cx.theme().warning).child(words)
            });
            let list = div().id("clashes").role(Role::List).aria_label(words!("Clash.name"));
            let list = self
                .clashes
                .frame(list, window, cx)
                .test_support()
                .flex_none()
                .max_h(relative(0.25))
                .px_6()
                .pb_2()
                .text_sm();
            list.flex().flex_col().gap_2().children(items)
        });
        let is_drawn = self.graph.read(cx).has_drawing();
        let lit = graph.lit();
        let legend = (is_drawn && !lit.is_empty())
            .then(|| text("legend", words!("Overview.legend")).text_color(cx.theme().muted_foreground));
        let names: Vec<_> = graph.elsewhere().map(|name| &**name).collect();
        let elsewhere =
            (!names.is_empty()).then(|| warning("elsewhere", words!("Graph.elsewhere", names = names.join(", ")), cx));
        let aside = self.lists_lit(cx).then(|| self.list_of(graph, &lit, window, cx));
        let canvas = div().min_h(px(0.)).border_t_1().border_color(cx.theme().border).child(self.graph.clone());
        // what is said in its place is short, and the steps come under that
        let canvas = if aside.is_none() { canvas.flex_1() } else { canvas.flex_none().h(px(64.)) };
        let drawn = div().flex_1().min_w(px(0.)).h_full().flex().flex_col();
        let drawn = drawn.child(canvas).children(legend).children(elsewhere).children(aside);

        let side = div().w(px(300.)).flex_none().h_full().flex().flex_col().pt_3();
        let side = side.border_t_1().border_l_1().border_color(cx.theme().border);
        let side = if graph.on.is_empty() {
            side.children(self.seen.is_read.then(|| text("nobody-here", words!("On.nobody"))))
        } else {
            let name = words!("On.title");
            let title = heading("agents-title", 2, name.clone()).flex_none().text_base().px_3().pb_1();
            let empty = SharedString::default();
            side.child(title).child(lists::drawn(self, Which::Agents, "at-work-here", name, empty, true, window, cx))
        };
        let both = div().flex_1().min_h(px(0.)).flex().child(drawn).child(side);
        div().flex_1().min_h(px(0.)).flex().flex_col().children(clashes).child(both).into_any_element()
    }

    /// Whether the lit steps are listed: there is no drawing to have them in, and none on its way.
    fn lists_lit(&self, cx: &App) -> bool {
        let Some(graph) = self.opened().filter(|graph| !graph.on.is_empty()) else { return false };
        let is_due = self.pictures.get(&graph.flow).is_none_or(|picture| picture.drawing == Drawing::Unanswered);
        let drawn = self.graph.read(cx);
        !is_due && !drawn.has_drawing() && !drawn.is_laying()
    }

    /// Has a button for each lit step where those are listed, and the keyboard nowhere that is gone.
    fn hold_lit(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let lit = if self.lists_lit(cx) { self.opened().map_or_default(Graph::lit) } else { Vec::new() };
        let drawing = self.graph.read(cx).focus_handle(cx);
        let title = self.title.clone();
        self.lit.hold(&lit, if self.open.is_some() { &drawing } else { &title }, window, cx);
        if self.opened().is_none_or(|graph| graph.clashes().is_empty()) {
            self.clashes.hold(&[], &title, window, cx);
        }
    }

    /// The lit steps, where there is no drawing to have them in.
    fn list_of(
        &self,
        graph: &Graph,
        lit: &[SharedString],
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement + use<> {
        let items = lit.iter().map(|step| {
            let is_picked = self.picked.as_ref() == Some(step);
            let name = words!("Step.lit", step = graph.step(step), agents = joined(at_step(graph, step)));
            let (view, title) = (cx.entity(), graph.step(step).clone());
            let (id, place) = (SharedString::from(format!("lit {step}")), self.lit.button(step));
            let step = step.clone();
            // F(desktop.graphs.overview) `PICK_LIT_STEP`
            let pick = Rc::new(move |cx: &mut App| {
                view.update(cx, |view, cx| {
                    view.picked = if view.picked.as_ref() == Some(&step) { None } else { Some(step.clone()) };
                    cx.notify();
                });
            });
            let again = pick.clone();
            let button = Button::new(id.clone()).small().ghost().label(name).toggled(is_picked);
            let button = button.when_some(place, Button::track_focus);
            let button = button.on_click(move |_, _, cx| pick(cx));
            // GPUI would click where it was drawn, and out of sight that is on nothing
            let button = Reached(button).on_a11y_action(accesskit::Action::Click, move |_, _, cx| again(cx)).0;
            let button = match place {
                Some(place) => self.lit.around(button, place).into_any_element(),
                None => button.into_any_element(),
            };
            let item = div().id(id).role(Role::ListItem).flex().flex_col().items_start().child(button);
            item.when(is_picked, |item| item.child(text("step-work", words!("Step.work", step = title))))
        });
        let steps = div().id("lit-steps").role(Role::List).aria_label(words!("Overview.lit"));
        self.lit
            .frame(steps, window, cx)
            .test_support()
            .flex_1()
            .min_h(px(0.))
            .px_4()
            .py_2()
            .text_sm()
            .flex()
            .flex_col()
            .children(items)
    }

    /// A graph small, its lit steps marked. It is the eye's alone: the row's name says all that it shows.
    fn small(&self, graph: &Graph, width: f32, height: f32, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let scene = self.pictures.get(&graph.flow).and_then(|picture| picture.scene.clone());
        let marks: BTreeMap<String, SharedString> =
            graph.lit().into_iter().map(|step| (step.to_string(), SharedString::default())).collect();
        let painted = scene.map(|scene| {
            let paint = move |bounds, (), window: &mut Window, cx: &mut App| {
                let viewport = Viewport::fitted_within(scene.whole(), size_of(bounds), MARGIN);
                let flags = BTreeMap::new();
                let look = Look { viewport, chosen: None, keyboard: None, marks: &marks, flags: &flags, results: None };
                scene.paint_small(&look, None, bounds, window, cx);
            };
            canvas(|_, _, _| {}, paint).size_full()
        });
        let frame = div().flex_none().w(px(width)).h(px(height)).mr_3().rounded(cx.theme().radius);
        frame.border_1().border_color(cx.theme().border).bg(cx.theme().background).children(painted)
    }
}

impl Lists for GraphsView {
    type Which = Which;

    fn list(&self, which: Which) -> &Shown {
        &self.lists[which as usize]
    }

    fn list_mut(&mut self, which: Which) -> &mut Shown {
        &mut self.lists[which as usize]
    }

    /// A row leads on to what it is about, and none stays chosen.
    fn chosen_in(&self, _: Which) -> Option<usize> {
        None
    }

    fn choose(&mut self, which: Which, at: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(about) = self.list(which).about(at).cloned() else { return };
        match (which, &self.open) {
            (Which::Worked | Which::Rest, _) => self.open_graph(about, window, cx),
            (Which::Agents, Some(flow)) => cx.emit(AgentOpened { session: about, flow: flow.clone() }),
            (Which::Agents, None) => {}
        }
    }

    fn row(&self, which: Which, at: usize, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let list = self.list(which);
        let Some(about) = list.about(at) else { return Empty.into_any_element() };
        let has_keyboard = at == list.current && list.keyboard.is_focused(window);
        // the list measures its rows before it knows its width, so none wraps
        let line = |words: SharedString| div().truncate().child(words);
        let muted = |words: SharedString| line(words).text_xs().text_color(cx.theme().muted_foreground);
        let words = div().flex_1().min_w(px(0.));
        if which == Which::Agents {
            let on = self.opened().and_then(|graph| Some((graph, graph.on.iter().find(|on| on.session == *about)?)));
            let Some((graph, on)) = on else { return Empty.into_any_element() };
            let words = words.child(line(name(on)).font_weight(FontWeight::SEMIBOLD)).child(line(job(on)));
            // a step a line: in one they would not fit
            let work = work_of(graph, on).into_iter().flat_map(|(work, steps)| {
                let steps = steps.into_iter().map(|step| line(step).text_xs().pl_3());
                std::iter::once(muted(work)).chain(steps).collect::<Vec<_>>()
            });
            let words = words.children(work);
            return lists::framed(which, "on-graph", at, has_keyboard, false, cx).child(words).into_any_element();
        }
        let Some(graph) = self.seen.get(about) else { return Empty.into_any_element() };
        let is_worked = which == Which::Worked;
        let (id, width, height) = if is_worked { ("worked-graph", 148., 92.) } else { ("rest-graph", 72., 44.) };
        let count =
            graph.count().map(|count| words!("Rest.item", title = graph.name(), flow = graph.flow, count = count));
        let words = words.child(line(graph.name().clone()).font_weight(FontWeight::SEMIBOLD));
        let words = match count {
            _ if is_worked || !graph.on.is_empty() => {
                let work = if graph.on.is_empty() { vec![words!("On.nobody")] } else { work_on(graph) };
                words.child(muted(graph.flow.clone())).children(work.into_iter().map(|work| line(work).text_xs()))
            }
            // its title is above, and is not said twice
            Some(count) => {
                let rest = count.strip_prefix(&**graph.name()).map(|rest| rest.trim_start_matches(", ").to_owned());
                words.child(muted(rest.map_or(count, Into::into)))
            }
            None => words.child(muted(graph.flow.clone())),
        };
        let row = lists::framed(which, id, at, has_keyboard, false, cx);
        row.child(self.small(graph, width, height, cx)).child(words).into_any_element()
    }
}

impl Render for GraphsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !window.is_a11y_active() {
            self.lists.iter().for_each(Shown::forget_tree);
        }
        self.hold_lit(window, cx);
        let whole = div().size_full().flex().flex_col();
        if let Some(graph) = self.opened().filter(|_| self.step == Step::Overview) {
            let back = Button::new("all-graphs").small().ghost().label(words!("Graph.back")).track_focus(&self.back);
            let back = back.on_click(cx.listener(|view, _, window, cx| view.close_graph(window, cx)));
            let title =
                heading("graph-title", 1, graph.name().clone()).track_focus(&self.title).min_w(px(0.)).truncate();
            let id = text("graph-id", graph.flow.clone()).text_color(cx.theme().muted_foreground);
            let head = div().flex_none().flex().items_center().gap_2().px_4().py_3().child(back);
            let head = head.child(tongue::within(tongue::UNKNOWN, title)).child(id);
            return whole.child(head).children(self.unreadable(cx)).child(self.drawn_open(graph, window, cx));
        }
        let title = heading("graphs-title", 1, words!("Graphs.title")).track_focus(&self.title);
        let whole = whole.child(title.flex_none().px_6().py_3());
        match self.step {
            Step::Reading => whole.child(div().px_6().child(LiveRegion::new("reading", words!("Graphs.reading")))),
            Step::NoGraphs => whole.child(text("no-graphs", words!("Graphs.none")).px_6()),
            Step::Overview => whole.children(self.unreadable(cx)).child(self.overview(window, cx)),
        }
    }
}

/// Why there is no model where nothing reads the file.
fn not_read(standing: &Standing) -> Drawing {
    standing.awaited().map_or(Drawing::Unread, |version| Drawing::Waiting(version.to_owned()))
}

/// What a server answered, or what that says of the drawing.
fn read(answer: Result<Value, String>, standing: &Standing) -> Result<Flow, Drawing> {
    let answer = answer.map_err(|why| Drawing::Failed(why.into()))?;
    if answer.is_null() {
        return Err(Drawing::Unanswered);
    }
    Flow::read(answer).map_err(|error| match error {
        NotRead::OtherVersion(_) => Drawing::Outside(standing.version().unwrap_or(VERSION).to_owned()),
        error => Drawing::Failed(error.to_string().into()),
    })
}

fn is_found(graph: &Graph, typed: &Typed) -> bool {
    let names = [Some(&graph.flow), graph.title.as_ref()];
    names.into_iter().flatten().any(|name| typed.fit(name).is_some())
}

fn joined(words: impl IntoIterator<Item = SharedString>) -> String {
    words.into_iter().map(String::from).collect::<Vec<_>>().join("; ")
}

fn name(on: &On) -> SharedString {
    if on.is_subagent { words!("Agents.subagent", agent = on.name) } else { on.name.clone() }
}

fn job(on: &On) -> SharedString {
    on.job.clone().unwrap_or_else(|| words!("Job.unsaid"))
}

/// An agent's name among the others on the graph. Of several with one name each is told by its job, or else by where it
/// works.
fn called(graph: &Graph, on: &On) -> SharedString {
    let own = name(on);
    let mut alike = graph.on.iter().filter(|other| other.session != on.session && name(other) == own).peekable();
    if alike.peek().is_none() {
        return own;
    }
    let which = on.job.as_ref().filter(|job| alike.all(|other| other.job.as_ref() != Some(*job)));
    words!("On.which", agent = own, which = which.unwrap_or(&on.worktree))
}

/// Who works on a step and how, a sentence each.
fn at_step(graph: &Graph, step: &str) -> Vec<SharedString> {
    let who = |on: &On| {
        let called = called(graph, on);
        on.kinds_at(step).map(|kind| works(kind, &called)).collect::<Vec<_>>()
    };
    graph.on.iter().flat_map(who).collect()
}

/// Who works on the graph and how, a line an agent.
fn work_on(graph: &Graph) -> Vec<SharedString> {
    let who = |on: &On| {
        let called = called(graph, on);
        joined(on.kinds().map(|kind| works(kind, &called))).into()
    };
    graph.on.iter().map(who).collect()
}

/// How an agent works on the graph: each kind, which says so where its steps are not known, with what those are called.
fn work_of(graph: &Graph, on: &On) -> Vec<(SharedString, Vec<SharedString>)> {
    let lit = graph.lit();
    let one = |kind: Kind| {
        let work = match kind {
            Kind::EditsGraph => words!("On.edits"),
            Kind::ChangesCode => words!("On.codes"),
            Kind::Reviews => words!("On.reviews"),
            Kind::Tests => words!("On.tests"),
        };
        let at = lit.iter().filter(|step| on.kinds_at(step).any(|of| of == kind));
        let steps: Vec<_> = at.map(|step| graph.step(step).clone()).collect();
        let work = if steps.is_empty() { words!("On.stepUnknown", work = work) } else { work };
        (work, steps)
    };
    on.kinds().map(one).collect()
}

fn words_of_clash(graph: &Graph, clash: &Clash<'_>) -> SharedString {
    let (step, editor, other) = (graph.step(&clash.step), called(graph, clash.editor), called(graph, clash.other));
    match clash.kind {
        // it is never told of two that edit alone
        Kind::ChangesCode | Kind::EditsGraph => words!("Clash.codes", step = step, editor = editor, other = other),
        Kind::Reviews => words!("Clash.reviews", step = step, editor = editor, other = other),
        Kind::Tests => words!("Clash.tests", step = step, editor = editor, other = other),
    }
}

/// What a screen reader says of a graph in its list.
fn row_of(graph: &Graph) -> Row {
    let (title, flow) = (graph.name(), &graph.flow);
    let words = if !graph.on.is_empty() {
        words!("Worked.item", title = title, flow = flow, work = joined(work_on(graph)))
    } else if let Some(count) = graph.count() {
        words!("Rest.item", title = title, flow = flow, count = count)
    } else {
        words!("Graph.item", title = title, flow = flow)
    };
    row_saying(words, flow)
}

/// What a screen reader says of an agent on the graph that is open.
fn row_of_agent(graph: &Graph, on: &On) -> Row {
    let work = work_of(graph, on).into_iter().map(|(work, steps)| match &*steps {
        [] => work,
        steps => words!("On.at", work = work, steps = steps.join(", ")),
    });
    row_saying(words!("On.item", agent = name(on), job = job(on), work = joined(work)), &on.session)
}

fn row_saying(words: SharedString, about: &SharedString) -> Row {
    Row {
        words,
        about: about.clone(),
        path: SharedString::default(),
        range: lsp_types::Range::default(),
        depth: 0,
        tongue: tongue::own(),
        branch: None,
    }
}
