//! The graph view: a flow's steps and transitions as a drawing that is moved and zoomed (F(desktop.local.edit)
//! `showGraph`). It is moved about as the panel's is, with the same keys. Whatever shows a flow shows it with this
//! view: it is told the flow, what goes on at its steps, and which of them to bring into view.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    sync::Arc,
    time::SystemTime,
};

use delurio_desktop_layout::{Flow, Graph, Point, Rect};
use gpui_kit::{
    AnyElement, App, Bounds, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, PinchEvent, Pixels,
    Render, Role, ScrollEvent, SharedString, StatefulInteractiveElement as _, Styled as _, Task, WeakEntity, Window,
    accesskit, actions,
    base::TestSupportExt as _,
    canvas,
    component::{
        ActiveTheme as _, Disableable as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::Rope,
        live_region::LiveRegion,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use lsp_types::Location;

use crate::{
    detail::{self, Detail},
    drawing,
    scene::{Flag, Level, Look, Part, Results, Scene, size_of},
    spans::Spans,
    stale::Stale,
    steps::{Steps, Told},
    tongue,
    viewport::{PAN, STEP, Size, Viewport},
    words::words,
};

actions!(
    graph,
    [
        /// Moves the keyboard to the next step or transition, and from the last one out of the drawing.
        NextStep,
        /// Moves it to the one before, and from the first one out of the drawing.
        PreviousStep,
        /// Moves it along a transition: from a step to the first one that leaves it, and from that to the step it goes to.
        GoAlong,
        /// Moves it back along one: from a step to the first one that comes to it, and from that to the step it leaves.
        GoBack,
        /// Moves it to the transition before this one, of those that leave the same step or come to it.
        PreviousBeside,
        /// Moves it to the one after.
        NextBeside,
        /// Chooses the one the keyboard is on.
        ChooseStep,
        /// Chooses none.
        ChooseNone,
        /// Shows what is left of the drawing's part in view.
        GoLeft,
        /// Shows what is right of it.
        GoRight,
        /// Shows what is above it.
        GoUp,
        /// Shows what is under it.
        GoDown,
        /// Shows the drawing larger.
        ZoomIn,
        /// Shows it smaller.
        ZoomOut,
        /// Shows it in its own size.
        ActualSize,
        /// Shows the whole of it.
        Fit,
    ]
);

const CONTEXT: &str = "Graph";
/// How far the pointer goes with its button down before that is a drag.
const DRAG: f64 = 4.;
/// How much a turn of the wheel zooms, a pixel.
const WHEEL_ZOOM: f64 = 0.0015;
/// How far one line of a wheel that counts lines goes.
const WHEEL_LINE: Pixels = px(20.);
/// The map in the corner: its size, and the room in it round the drawing.
const MAP: Size = Size { width: 160., height: 100. };
const MAP_MARGIN: f64 = 6.;

pub(crate) fn init(cx: &mut App) {
    detail::init(cx);
    let here = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("tab", NextStep, here),
        KeyBinding::new("shift-tab", PreviousStep, here),
        KeyBinding::new("alt-down", GoAlong, here),
        KeyBinding::new("alt-up", GoBack, here),
        KeyBinding::new("alt-left", PreviousBeside, here),
        KeyBinding::new("alt-right", NextBeside, here),
        KeyBinding::new("enter", ChooseStep, here),
        KeyBinding::new("space", ChooseStep, here),
        KeyBinding::new("escape", ChooseNone, here),
        KeyBinding::new("left", GoLeft, here),
        KeyBinding::new("right", GoRight, here),
        KeyBinding::new("up", GoUp, here),
        KeyBinding::new("down", GoDown, here),
        // each with Shift too, whichever of the two a keyboard has it on
        KeyBinding::new("+", ZoomIn, here),
        KeyBinding::new("=", ZoomIn, here),
        KeyBinding::new("-", ZoomOut, here),
        KeyBinding::new("_", ZoomOut, here),
        KeyBinding::new("0", ActualSize, here),
        KeyBinding::new("shift-1", Fit, here),
        // what Linux makes of Shift and 1
        KeyBinding::new("!", Fit, here),
    ]);
}

/// Work that goes on at a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    /// The step's id.
    pub step: SharedString,
    /// Who works at it and at what, in words: they are drawn, and said after the step's name.
    pub words: SharedString,
}

/// What is said of the work at a step beside the drawing, once the step is chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AtStep {
    /// Who works at it and how, or that nobody does.
    pub(crate) who: Vec<SharedString>,
    /// What was done about it: each act's id, and the words of the button that opens it.
    pub(crate) done: Vec<(SharedString, SharedString)>,
}

/// The work at every step of a flow, where a view is of that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AtSteps {
    pub(crate) steps: BTreeMap<String, AtStep>,
    /// What is said of a step that is not among them.
    pub(crate) idle: SharedString,
}

/// What the person did in the view. A place is that of a step or a transition in the flow's text.
#[derive(Clone, Debug)]
pub enum Did {
    /// They chose one, or none any more. It has no place when the server gave none, or the drawing is older than the
    /// text.
    Picked(Option<Location>),
    /// They ask to see one in the text.
    AskedForText(Location),
    /// They open an act about the step, by its id.
    OpenedAct(SharedString),
    /// F(desktop.local.edit) `REPLAY_HERE`.
    AskedForReplay,
}

/// The button that has the flow replayed.
#[derive(Clone, PartialEq)]
struct Offer {
    words: SharedString,
    is_disabled: bool,
    button: FocusHandle,
}

/// From where the keyboard comes to the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comes {
    Anywhere,
    Drawing,
}

/// Something that was found in the flow's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) at: lsp_types::Position,
    pub(crate) level: Level,
    pub(crate) words: SharedString,
}

/// The text a flow was read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    /// Its path from the folder.
    pub(crate) path: SharedString,
    pub(crate) text: Rope,
    pub(crate) spans: Spans,
    pub(crate) tongue: SharedString,
}

/// The step the caret is in, or none.
struct InStep(Option<String>);

/// Where the drawing is seen from. A frame reads and settles it while it is drawn, before the view could be told.
#[derive(Default)]
struct Eye {
    size: Cell<Size>,
    /// None until the drawing is first seen.
    viewport: Cell<Option<Viewport>>,
    /// A part to bring into view once the size is known.
    to_show: Cell<Option<Rect>>,
}

impl Eye {
    /// The viewport for a view of this size.
    fn settle(&self, scene: &Scene, size: Size, is_small: bool) -> Viewport {
        if size.width <= 0. || size.height <= 0. {
            return self.viewport.get().unwrap_or_default();
        }
        self.size.set(size);
        let mut viewport = match self.viewport.get() {
            _ if is_small => Viewport::fitted_within(scene.whole(), size, MAP_MARGIN),
            Some(viewport) => viewport,
            None => Viewport::first(scene.whole(), scene.start(), size),
        };
        if let Some(part) = self.to_show.take().filter(|_| !is_small) {
            viewport = viewport.revealing_whole(part, size);
        }
        self.viewport.set(Some(viewport));
        viewport
    }

    /// Changes the viewport of a drawing that was seen.
    fn turn(&self, turned: impl FnOnce(Viewport, Size) -> Viewport) {
        if let Some(viewport) = self.viewport.get() {
            self.viewport.set(Some(turned(viewport, self.size.get())));
        }
    }

    fn middle(&self) -> Point {
        Point { x: self.size.get().width / 2., y: self.size.get().height / 2. }
    }
}

/// The pointer with its button down.
#[derive(Clone, Copy)]
struct Held {
    from: gpui_kit::Point<Pixels>,
    viewport: Viewport,
    /// It went far enough to move the drawing, and chooses nothing.
    is_drag: bool,
}

/// A flow, drawn.
pub struct GraphView {
    focus: FocusHandle,
    /// Drawn whole and small, with no word and nothing to press.
    is_small: bool,
    scene: Option<Rc<Scene>>,
    /// What is said over the drawing, or in its place.
    note: Option<SharedString>,
    /// The flow whose places are being worked out. The drawing before it stays until then.
    laying: Option<Task<()>>,
    eye: Rc<Eye>,
    chosen: Option<Part>,
    /// Where the keyboard is, among the drawing's named parts.
    keyboard: usize,
    marks: Rc<BTreeMap<String, SharedString>>,
    /// What a replay of this text found.
    results: Option<Rc<Results>>,
    /// The button that has the flow replayed here, where the window has one.
    replay: Option<Offer>,
    work: Option<Rc<AtSteps>>,
    /// The steps to bring into view with the drawing that is on its way, and the one to choose in it.
    to_bring: Vec<String>,
    to_open: Option<String>,
    /// The keyboard comes here: from wherever it is, or only on to the detail of what was chosen since.
    to_focus: Option<Comes>,
    held: Option<Held>,
    steps: Rc<RefCell<Steps>>,
    /// The text of the flow shown last, its drawing done or not.
    source: Option<Source>,
    /// The path of the text of the flow that is drawn.
    drawn_from: Option<SharedString>,
    /// Whether that is the flow shown last, and not one before it.
    is_current: bool,
    /// When the drawing was last known to be of the text.
    confirmed: SystemTime,
    /// How often the person chose something here, or none.
    choices: usize,
    findings: Vec<Finding>,
    /// The findings at the part each is in.
    flags: Rc<BTreeMap<Part, Flag>>,
    stale: Option<Stale>,
    /// The caret as it was last followed, or put, from here.
    followed: Option<usize>,
    /// The step the caret is in, or none, once the flow is drawn.
    to_follow: Option<InStep>,
    /// The keyboard came to a transition from the step it goes to.
    is_back: bool,
    detail: Detail,
}

impl GraphView {
    /// One to read and move about in.
    #[must_use]
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            is_small: false,
            scene: None,
            note: None,
            laying: None,
            eye: Rc::default(),
            chosen: None,
            keyboard: 0,
            marks: Rc::default(),
            results: None,
            replay: None,
            work: None,
            to_bring: Vec::new(),
            to_open: None,
            to_focus: None,
            held: None,
            steps: Rc::default(),
            source: None,
            drawn_from: None,
            is_current: false,
            confirmed: SystemTime::now(),
            choices: 0,
            findings: Vec::new(),
            flags: Rc::default(),
            stale: None,
            followed: None,
            to_follow: None,
            is_back: false,
            detail: Detail::new(cx),
        }
    }

    /// A small one: the whole flow with its marks, as one picture.
    #[must_use]
    pub fn small(cx: &mut Context<'_, Self>) -> Self {
        Self { is_small: true, ..Self::new(cx) }
    }

    /// Shows a flow. One that is shown already is looked at from where it was.
    pub fn show(&mut self, flow: Flow, cx: &mut Context<'_, Self>) {
        self.show_from(flow, None, cx);
    }

    /// The same, of a flow whose text is known.
    pub(crate) fn show_from(&mut self, mut flow: Flow, source: Option<Source>, cx: &mut Context<'_, Self>) {
        // where the caret is does not make it another flow
        flow.at = None;
        let (stale, note) = (self.stale.take(), self.note.take());
        let is_shown = self.laying.is_none() && self.scene.as_ref().is_some_and(|scene| scene.flow == flow);
        if is_shown && self.source == source {
            self.confirmed = SystemTime::now();
            if stale.is_some() || note.is_some() {
                self.place_findings();
                cx.notify();
            }
            return;
        }
        let is_other = self.source.as_ref().map(|source| &source.path) != source.as_ref().map(|source| &source.path);
        if is_other {
            self.findings.clear();
        }
        let spans = source.as_ref().map_or_else(Spans::default, |source| source.spans.clone());
        self.source = source;
        self.is_current = false;
        cx.notify();
        let always = words!("Graph.always");
        if flow.states.is_empty() {
            return self.say(words!("Graph.empty"), cx);
        }
        let Some(graph) = Graph::of(&flow, &always).map(Arc::new) else {
            return self.say(words!("Graph.tooLarge"), cx);
        };
        let laid = drawing::lay(graph.clone(), cx);
        self.laying = Some(cx.spawn(async move |view, cx| {
            let laid = laid.await;
            // a view that is gone draws nothing
            let _ = view.update(cx, |view, cx| {
                view.laying = None;
                match laid {
                    Ok(layout) => view.take(Scene::new(flow, graph, layout, spans), cx),
                    Err(error) => view.keep(error.to_string(), cx),
                }
                cx.notify();
            });
        }));
    }

    /// Takes another scene in the place of the one shown. What was chosen stays so, when it is still there.
    fn take(&mut self, mut scene: Scene, cx: &mut Context<'_, Self>) {
        if let Some(before) = self.scene.take() {
            let path = self.source().map(|source| &source.path);
            // a flow may get another id in the same file
            let is_same =
                if path.is_some() { self.drawn_from.as_ref() == path } else { before.flow.id == scene.flow.id };
            scene.follow(&before, is_same);
            if is_same {
                let same = |number: u64| scene.named.iter().position(|named| named.number == number);
                let chosen = before.named.iter().find(|named| Some(named.part) == self.chosen);
                self.chosen = chosen.and_then(|named| same(named.number)).map(|at| scene.named[at].part);
                let keyboard = before.named.get(self.keyboard).and_then(|named| same(named.number));
                self.keyboard = keyboard.unwrap_or_default();
            } else {
                self.chosen = None;
                self.keyboard = 0;
                self.eye.viewport.set(None);
            }
        }
        self.scene = Some(Rc::new(scene));
        self.drawn_from = self.source().map(|source| source.path.clone());
        self.is_current = true;
        self.confirmed = SystemTime::now();
        self.place_findings();
        self.follow_now();
        self.bring();
        self.open_now(cx);
    }

    /// Says why the flow cannot be drawn as it is now. The last drawing that was right stays, and says its age.
    pub(crate) fn keep(&mut self, why: impl Into<SharedString>, cx: &mut Context<'_, Self>) {
        if self.scene.is_none() && self.laying.is_none() {
            return self.say(why, cx);
        }
        self.stale = Some(Stale::new(why, cx));
        // where they are now is in a text that this is no drawing of
        self.place_findings();
        cx.notify();
    }

    /// Goes to the step the caret is in, or to none, once the caret is not where it was when this was last asked.
    pub(crate) fn follow(&mut self, caret: usize, step: Option<String>, cx: &mut Context<'_, Self>) {
        if self.followed.replace(caret) != Some(caret) {
            self.to_follow = Some(InStep(step));
            if self.laying.is_none() {
                self.follow_now();
                cx.notify();
            }
        }
    }

    /// Takes note of the caret where it was put for what was chosen here.
    pub(crate) fn set_followed(&mut self, caret: usize) {
        self.followed = Some(caret);
    }

    /// Takes note that another text came in the file's place, which moved the caret with nobody moving it.
    pub(crate) fn caret_moved_by_itself(&mut self, from: usize, to: usize) {
        if self.followed == Some(from) {
            self.followed = Some(to);
        }
    }

    pub(crate) fn choices(&self) -> usize {
        self.choices
    }

    fn follow_now(&mut self) {
        let Some(scene) = &self.scene else { return };
        let Some(InStep(step)) = self.to_follow.take() else { return };
        self.chosen = step.and_then(|step| scene.box_of(&step));
        if let Some(at) = scene.named.iter().position(|named| Some(named.part) == self.chosen) {
            self.keyboard = at;
            self.is_back = false;
            self.eye.to_show.set(Some(scene.named[at].place));
        }
    }

    /// The text the flow was read from.
    pub(crate) fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    /// Shows what was found in the flow's text at the steps and the transitions it is in.
    pub(crate) fn set_findings(&mut self, findings: Vec<Finding>, cx: &mut Context<'_, Self>) {
        if self.findings != findings {
            self.findings = findings;
            self.place_findings();
            cx.notify();
        }
    }

    fn place_findings(&mut self) {
        if !self.is_current && self.stale.is_none() {
            // they are placed on the drawing that is on its way
            return;
        }
        let mut found: BTreeMap<Part, Vec<_>> = BTreeMap::new();
        if let Some(scene) = self.scene.as_ref().filter(|_| self.stale.is_none()) {
            for finding in &self.findings {
                // one of no step is in the problems alone
                if let Some(part) = scene.part_at(finding.at) {
                    found.entry(part).or_default().push((finding.level, finding.words.clone()));
                }
            }
        }
        self.flags = Rc::new(found.into_iter().filter_map(|(part, found)| Some((part, Flag::of(found)?))).collect());
    }

    pub(crate) fn flag_of(&self, part: Part) -> Option<&Flag> {
        self.flags.get(&part)
    }

    /// The language the flow is written in, when its text says one.
    pub(crate) fn tongue(&self) -> SharedString {
        self.source.as_ref().map_or(tongue::UNKNOWN, |source| source.tongue.clone())
    }

    pub(crate) fn detail_mut(&mut self) -> &mut Detail {
        &mut self.detail
    }

    /// What takes the keyboard in the detail, all of it and its title, while there is one.
    pub(crate) fn detail_place(&self) -> Option<(FocusHandle, FocusHandle)> {
        self.chosen.map(|_| self.detail.place())
    }

    /// The part with this number, when it is still there: a button may be pressed before a new drawing is on screen.
    fn part_of(&self, number: u64) -> Option<Part> {
        self.scene.as_ref()?.named.iter().find(|named| named.number == number).map(|named| named.part)
    }

    pub(crate) fn choose_number(&mut self, number: u64, cx: &mut Context<'_, Self>) {
        if let Some(part) = self.part_of(number) {
            self.choose(Some(part), cx);
        }
    }

    /// Whether the text can be shown at the parts: not when it went on without the drawing.
    pub(crate) fn has_text(&self) -> bool {
        self.stale.is_none()
    }

    /// Where a part is in the flow's text.
    fn text_of(&self, part: Part) -> Option<Location> {
        let scene = self.scene.as_ref().filter(|_| self.has_text() && self.is_current)?;
        scene.text_place_of(part).cloned()
    }

    pub(crate) fn ask_for_text(&self, number: u64, cx: &mut Context<'_, Self>) {
        if let Some(place) = self.part_of(number).and_then(|part| self.text_of(part)) {
            cx.emit(Did::AskedForText(place));
        }
    }

    pub(crate) fn back_to_graph(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.focus.focus(window, cx);
    }

    pub(crate) fn close_detail(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.choose(None, cx);
        self.back_to_graph(window, cx);
    }

    /// Moves the keyboard along the transitions: see [`GoAlong`] and [`GoBack`].
    fn go_along(&mut self, is_back: bool, cx: &mut Context<'_, Self>) {
        let Some(scene) = self.scene.clone() else { return };
        let there = match scene.named.get(self.keyboard).map(|named| named.part) {
            Some(Part::Box(_)) => self.beside(is_back).into_iter().next(),
            Some(Part::Line(at)) => {
                let edge = &scene.graph.edges[at];
                let to = Part::Box(if is_back { edge.from } else { edge.to });
                scene.named.iter().position(|named| named.part == to)
            }
            None => None,
        };
        if let Some(there) = there {
            self.go_to(there, cx);
            self.is_back = is_back;
        }
    }

    /// The transitions that leave the step the keyboard is at, or that come to it, by their place among what is named.
    fn beside(&self, is_back: bool) -> Vec<usize> {
        let Some(scene) = &self.scene else { return Vec::new() };
        let end = |line: usize| if is_back { scene.graph.edges[line].to } else { scene.graph.edges[line].from };
        let step = match scene.named.get(self.keyboard).map(|named| named.part) {
            Some(Part::Box(at)) => at,
            Some(Part::Line(at)) => end(at),
            None => return Vec::new(),
        };
        let is_there = |part| matches!(part, Part::Line(line) if end(line) == step);
        scene.named.iter().enumerate().filter(|(_, named)| is_there(named.part)).map(|(at, _)| at).collect()
    }

    /// Moves the keyboard from a transition to the one beside it, and round at an end.
    fn go_beside(&mut self, by: usize, cx: &mut Context<'_, Self>) {
        let (all, is_back) = (self.beside(self.is_back), self.is_back);
        if let Some(at) = all.iter().position(|at| *at == self.keyboard) {
            self.go_to(all[(at + by) % all.len()], cx);
            self.is_back = is_back;
        }
    }

    /// Says why no flow is drawn, in its place.
    pub fn say(&mut self, words: impl Into<SharedString>, cx: &mut Context<'_, Self>) {
        self.scene = None;
        self.laying = None;
        self.to_bring.clear();
        self.to_open = None;
        self.chosen = None;
        self.stale = None;
        // the caret is followed anew once there is a drawing
        self.followed = None;
        self.to_follow = None;
        self.flags = Rc::default();
        self.eye.viewport.set(None);
        self.set_note(Some(words.into()), cx);
    }

    /// Says something over the drawing, which stays.
    pub fn set_note(&mut self, words: Option<SharedString>, cx: &mut Context<'_, Self>) {
        self.note = words;
        cx.notify();
    }

    /// Marks the steps that work goes on at, and no other.
    pub fn set_marks(&mut self, marks: impl IntoIterator<Item = Mark>, cx: &mut Context<'_, Self>) {
        let mut all: BTreeMap<String, SharedString> = BTreeMap::new();
        for Mark { step, words } in marks {
            let said = all.entry(step.to_string()).or_default();
            *said = if said.is_empty() { words } else { format!("{said}. {words}").into() };
        }
        if *self.marks != all {
            self.marks = Rc::new(all);
            cx.notify();
        }
    }

    /// Shows what a replay of this text found at each step, or takes that back.
    pub(crate) fn set_results(&mut self, results: Option<Rc<Results>>, cx: &mut Context<'_, Self>) {
        if self.results != results {
            self.results = results;
            cx.notify();
        }
    }

    /// Offers to have the flow replayed here, or does not. The keyboard goes from a button that is gone to the drawing.
    pub(crate) fn offer_replay(&mut self, offer: Option<(SharedString, bool)>, cx: &mut Context<'_, Self>) {
        let before = self.replay.take();
        let button = before.as_ref().map_or_else(|| cx.focus_handle().tab_stop(true), |offer| offer.button.clone());
        self.replay = offer.map(|(words, is_disabled)| Offer { words, is_disabled, button });
        if self.replay != before {
            cx.notify();
        }
    }

    /// What the flow that is drawn is called.
    pub(crate) fn flow_title(&self) -> Option<SharedString> {
        let flow = &self.scene.as_ref()?.flow;
        Some(flow.title.clone().or_else(|| flow.id.clone())?.into())
    }

    /// Brings these steps into view together, from further away when they are far from each other. While a drawing is on
    /// its way, they are those of that one.
    pub fn bring_into_view(&mut self, steps: &[&str], cx: &mut Context<'_, Self>) {
        self.to_bring = steps.iter().map(|step| (*step).to_owned()).collect();
        if self.laying.is_none() {
            self.bring();
        }
        cx.notify();
    }

    fn bring(&mut self) {
        let steps = std::mem::take(&mut self.to_bring);
        let steps: Vec<_> = steps.iter().map(String::as_str).collect();
        if let Some(place) = self.scene.as_ref().and_then(|scene| scene.place_of(&steps)) {
            self.eye.to_show.set(Some(place));
        }
    }

    /// Chooses a step, in the drawing on its way if there is one, and takes the keyboard to what is said of it. One that
    /// is not in the drawing is not chosen.
    pub(crate) fn open(&mut self, step: &str, cx: &mut Context<'_, Self>) {
        self.to_open = Some(step.to_owned());
        if self.laying.is_none() {
            self.open_now(cx);
        }
    }

    fn open_now(&mut self, cx: &mut Context<'_, Self>) {
        let Some(step) = self.to_open.take() else { return };
        if let Some(part) = self.scene.as_ref().and_then(|scene| scene.box_of(&step)) {
            self.choose(Some(part), cx);
            self.to_focus.get_or_insert(Comes::Drawing);
        }
    }

    /// Takes the keyboard to the view.
    pub(crate) fn take_keyboard(&mut self, cx: &mut Context<'_, Self>) {
        self.to_focus = Some(Comes::Anywhere);
        cx.notify();
    }

    /// F(desktop.agents.watch) `OPEN_ACT`.
    pub(crate) fn open_act(act: SharedString, cx: &mut Context<'_, Self>) {
        cx.emit(Did::OpenedAct(act));
    }

    /// Says the work at the steps in their detail, or none of it.
    pub(crate) fn set_work(&mut self, work: Option<AtSteps>, cx: &mut Context<'_, Self>) {
        if self.work.as_deref() != work.as_ref() {
            self.work = work.map(Rc::new);
            cx.notify();
        }
    }

    /// What is said of the work at a part: of a transition nothing.
    pub(crate) fn work_at(&self, part: Part) -> Option<AtStep> {
        let (work, step) = (self.work.as_ref()?, self.scene.as_ref()?.step_of(part)?);
        let idle = || AtStep { who: vec![work.idle.clone()], done: Vec::new() };
        Some(work.steps.get(step).cloned().unwrap_or_else(idle))
    }

    /// Chooses none, with nobody told: what was chosen was of another drawing.
    pub(crate) fn forget_choice(&mut self, cx: &mut Context<'_, Self>) {
        self.chosen = None;
        cx.notify();
    }

    /// Whether the drawing has this step. It has none while there is no drawing.
    pub(crate) fn has_step(&self, step: &str) -> bool {
        self.scene.as_ref().is_some_and(|scene| scene.box_of(step).is_some())
    }

    pub(crate) fn has_drawing(&self) -> bool {
        self.scene.is_some()
    }

    /// Whether a drawing is on its way.
    pub(crate) fn is_laying(&self) -> bool {
        self.laying.is_some()
    }

    /// The step that is chosen, by its id.
    #[must_use]
    pub fn chosen_step(&self) -> Option<&str> {
        self.scene.as_ref()?.step_of(self.chosen?)
    }

    /// Where a step is seen, from the view's corner. It may be out of sight.
    #[must_use]
    pub fn seen_at(&self, step: &str) -> Option<Rect> {
        Some(self.eye.viewport.get()?.rect(self.scene.as_ref()?.place_of(&[step])?))
    }

    /// How large the drawing is seen, 1 its own size. None before it is first drawn.
    #[must_use]
    pub fn scale(&self) -> Option<f64> {
        self.eye.viewport.get().filter(|_| self.scene.is_some()).map(|viewport| viewport.scale)
    }

    /// Chooses a part, or none.
    fn choose(&mut self, part: Option<Part>, cx: &mut Context<'_, Self>) {
        let Some(scene) = self.scene.clone() else { return };
        if let Some(at) = scene.named.iter().position(|named| Some(named.part) == part) {
            self.keyboard = at;
            self.is_back = false;
            // the detail may take the room it is in
            self.eye.to_show.set(Some(scene.named[at].place));
        }
        // it goes before what the caret asked for
        self.to_follow = None;
        self.choices += 1;
        cx.notify();
        if self.chosen != part {
            self.chosen = part;
            cx.emit(Did::Picked(part.and_then(|part| self.text_of(part))));
        }
    }

    /// Moves the keyboard to one of the named parts, and brings that into view.
    fn go_to(&mut self, at: usize, cx: &mut Context<'_, Self>) {
        if let Some(named) = self.scene.as_ref().and_then(|scene| scene.named.get(at)) {
            self.keyboard = at;
            self.is_back = false;
            self.eye.turn(|viewport, size| viewport.revealing(named.place, size));
            cx.notify();
        }
    }

    fn turn(&mut self, turned: impl FnOnce(Viewport, Size) -> Viewport, cx: &mut Context<'_, Self>) {
        self.eye.turn(turned);
        cx.notify();
    }

    fn zoom(&mut self, by: f64, cx: &mut Context<'_, Self>) {
        let middle = self.eye.middle();
        self.turn(|viewport, _| viewport.zoomed(by, middle), cx);
    }

    fn actual_size(&mut self, cx: &mut Context<'_, Self>) {
        let middle = self.eye.middle();
        self.turn(|viewport, _| viewport.zoomed(1. / viewport.scale, middle), cx);
    }

    fn fit(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(scene) = &self.scene {
            let whole = scene.whole();
            self.turn(|_, size| Viewport::fitted(whole, size), cx);
        }
    }

    fn scrolled(&mut self, event: &ScrollEvent, at: Point, cx: &mut Context<'_, Self>) {
        let delta = event.delta.pixel_delta(WHEEL_LINE);
        let (across, down) = (f64::from(f32::from(delta.x)), f64::from(f32::from(delta.y)));
        if event.modifiers.secondary(cx) || event.modifiers.control {
            self.turn(|viewport, _| viewport.zoomed((down * WHEEL_ZOOM).exp(), at), cx);
        } else if event.modifiers.shift && across == 0. {
            self.turn(|viewport, _| viewport.moved(down, 0.), cx);
        } else {
            self.turn(|viewport, _| viewport.moved(across, down), cx);
        }
    }

    fn pressed(&mut self, event: &MouseDownEvent) {
        if let Some(viewport) = self.eye.viewport.get() {
            self.held = Some(Held { from: event.position, viewport, is_drag: false });
        }
    }

    fn dragged(&mut self, event: &MouseMoveEvent, cx: &mut Context<'_, Self>) {
        let Some(held) = &mut self.held else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            // it came up where no one saw it
            self.held = None;
            return cx.notify();
        }
        let gone = event.position - held.from;
        let (across, down) = (f64::from(f32::from(gone.x)), f64::from(f32::from(gone.y)));
        held.is_drag |= across.hypot(down) >= DRAG;
        if held.is_drag {
            let viewport = held.viewport.moved(across, down);
            self.turn(|_, _| viewport, cx);
        }
    }

    fn released(&mut self, at: Point, cx: &mut Context<'_, Self>) {
        let Some(held) = self.held.take() else { return };
        if !held.is_drag
            && let Some(scene) = &self.scene
        {
            let part = scene.at(held.viewport.under(at), held.viewport.scale);
            self.choose(part, cx);
        }
        cx.notify();
    }

    /// What is painted, and what follows the pointer once it left the view with its button down.
    fn painted(&self, scene: &Rc<Scene>, window: &Window, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let (scene, eye, marks) = (scene.clone(), self.eye.clone(), self.marks.clone());
        let (flags, results) = (self.flags.clone(), self.results.clone());
        let (chosen, is_small, was_seen) = (self.chosen, self.is_small, self.eye.viewport.get());
        let has_keyboard = !is_small && self.focus.is_focused(window);
        let keyboard = scene.named.get(self.keyboard).map(|named| named.part).filter(|_| has_keyboard);
        let view = cx.weak_entity();
        let settled = {
            let (scene, eye, view) = (scene.clone(), eye, view.clone());
            move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
                let viewport = eye.settle(&scene, size_of(bounds), is_small);
                if was_seen != Some(viewport) {
                    // the scale and the map beside it are of the frame before
                    window.on_next_frame(move |_, cx| {
                        let _ = view.update(cx, |_, cx| cx.notify());
                    });
                }
                viewport
            }
        };
        canvas(settled, move |bounds, viewport, window, cx| {
            let results = results.as_deref();
            let look = Look { viewport, chosen, keyboard, marks: &marks, flags: &flags, results };
            if is_small {
                return scene.paint_small(&look, None, bounds, window, cx);
            }
            scene.paint(&look, bounds, window, cx);
            let moved = view.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase.bubble() {
                    let _ = moved.update(cx, |view, cx| view.dragged(event, cx));
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase.bubble() && event.button == MouseButton::Left {
                    let at = within(bounds, event.position);
                    let _ = view.update(cx, |view, cx| view.released(at, cx));
                }
            });
        })
        .size_full()
    }

    /// The whole drawing small, with the part in view framed. It is the pointer's alone: the keyboard has the keys that
    /// move the drawing, and the tree has all of it.
    fn map(&self, scene: &Rc<Scene>, cx: &Context<'_, Self>) -> Option<impl IntoElement + use<>> {
        let (viewport, size) = (self.eye.viewport.get()?, self.eye.size.get());
        let (seen, whole) = (viewport.seen(size), scene.whole());
        let is_all_there =
            seen.x <= 0. && seen.y <= 0. && seen.x + seen.width >= whole.width && seen.y + seen.height >= whole.height;
        if is_all_there {
            return None;
        }
        let small = Viewport::fitted_within(whole, MAP, MAP_MARGIN);
        let (scene, marks, flags) = (scene.clone(), self.marks.clone(), self.flags.clone());
        let place = Rc::new(Cell::new(Bounds::default()));
        let painted = {
            let place = place.clone();
            canvas(
                move |bounds, _, _| place.set(bounds),
                move |bounds, (), window, cx| {
                    let (marks, flags) = (&*marks, &*flags);
                    let look = Look { viewport: small, chosen: None, keyboard: None, marks, flags, results: None };
                    scene.paint_small(&look, Some(seen), bounds, window, cx);
                },
            )
        };
        let go = move |view: &mut Self, at: gpui_kit::Point<Pixels>, cx: &mut Context<'_, Self>| {
            let at = small.under(within(place.get(), at));
            view.turn(|viewport, size| viewport.centred(at, size), cx);
        };
        let go_on = go.clone();
        Some(
            div()
                .id("graph-map")
                .test_support()
                .absolute()
                .left_3()
                .bottom_3()
                .w(px(160.))
                .h(px(100.))
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().popover)
                .occlude()
                .child(painted.size_full())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                        // the keyboard stays where it is
                        window.prevent_default();
                        go(view, event.position, cx);
                    }),
                )
                .on_mouse_move(cx.listener(move |view, event: &MouseMoveEvent, _, cx| {
                    if event.pressed_button == Some(MouseButton::Left) && view.held.is_none() {
                        go_on(view, event.position, cx);
                    }
                })),
        )
    }

    /// The buttons that zoom.
    fn controls(&self, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let percent = (self.eye.viewport.get().unwrap_or_default().scale * 100.).round();
        let button = |id: &'static str, name: SharedString| Button::new(id).ghost().small().accessibility_label(name);
        div()
            .id("graph-zoom")
            .role(Role::Toolbar)
            .aria_label(words!("Graph.zoom"))
            .absolute()
            .right_3()
            .bottom_3()
            .flex()
            .items_center()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .occlude()
            .child(
                button("graph-zoom-out", words!("Graph.zoomOut"))
                    .icon(IconName::Minus)
                    .on_click(cx.listener(|view, _, _, cx| view.zoom(1. / STEP, cx))),
            )
            .child(
                button("graph-actual-size", words!("Graph.actualSize", percent = percent))
                    .label(words!("Graph.scale", percent = percent))
                    .on_click(cx.listener(|view, _, _, cx| view.actual_size(cx))),
            )
            .child(
                button("graph-zoom-in", words!("Graph.zoomIn"))
                    .icon(IconName::Plus)
                    .on_click(cx.listener(|view, _, _, cx| view.zoom(STEP, cx))),
            )
            .child(
                button("graph-fit", words!("Graph.fit"))
                    .icon(IconName::Maximize)
                    .on_click(cx.listener(|view, _, _, cx| view.fit(cx))),
            )
    }

    /// N:desktop/graph `replayHere` and `saveAndReplayHere`, over the drawing.
    fn replay_button(&self, cx: &Context<'_, Self>) -> Option<impl IntoElement + use<>> {
        let Offer { words, is_disabled, button } = self.replay.clone()?;
        let button = Button::new("replay-here").small().label(words).track_focus(&button).disabled(is_disabled);
        let button = button.on_click(cx.listener(|_, _, _, cx| cx.emit(Did::AskedForReplay)));
        Some(div().absolute().right_3().top_3().occlude().child(button))
    }

    /// The drawing with its keys and what the tree has of it.
    fn drawn(&self, scene: &Rc<Scene>, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let flow = scene.flow.title.clone().or_else(|| scene.flow.id.clone()).unwrap_or_default();
        let place = Rc::new(Cell::new(Bounds::default()));
        let measured = {
            let place = place.clone();
            canvas(move |bounds, _, _| place.set(bounds), |_, (), _, _| {}).absolute().size_full()
        };
        let drawn = div()
            .id("graph")
            .test_support()
            .aria_label(words!("Graph.name", flow = flow))
            .absolute()
            .size_full()
            .overflow_hidden()
            .bg(cx.theme().background)
            .child(measured)
            .child(self.painted(scene, window, cx));
        if self.is_small {
            // the marks are drawn as colour alone at this size
            let mut marks = String::new();
            for state in &scene.flow.states {
                if let Some(words) = self.marks.get(&state.id) {
                    let before = if marks.is_empty() { "" } else { ". " };
                    marks.extend([before, &state.title, ": ", words]);
                }
            }
            return drawn
                .role(Role::Image)
                .when(!marks.is_empty(), |drawn| drawn.aria_description(marks))
                .into_any_element();
        }
        let (at_wheel, at_pinch) = (place.clone(), place);
        drawn
            .role(Role::Application)
            .aria_description(words!("Graph.help"))
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .when(self.held.is_some_and(|held| held.is_drag), gpui_kit::Styled::cursor_grabbing)
            .on_mouse_down(MouseButton::Left, cx.listener(|view, event, _, _| view.pressed(event)))
            .on_scroll(cx.listener(move |view, event: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                view.scrolled(event, within(at_wheel.get(), event.position), cx);
            }))
            .on_pinch(cx.listener(move |view, event: &PinchEvent, _, cx| {
                let at = within(at_pinch.get(), event.position);
                view.turn(|viewport, _| viewport.zoomed((1. + f64::from(event.delta)).max(0.1), at), cx);
            }))
            .on_action(cx.listener(|view, _: &NextStep, window, cx| {
                let count = view.scene.as_ref().map_or(0, |scene| scene.named.len());
                if view.keyboard + 1 < count {
                    view.go_to(view.keyboard + 1, cx);
                } else {
                    view.keyboard = 0;
                    window.focus_next(cx);
                }
            }))
            .on_action(cx.listener(|view, _: &PreviousStep, window, cx| match view.keyboard.checked_sub(1) {
                Some(before) => view.go_to(before, cx),
                None => window.focus_prev(cx),
            }))
            .on_action(cx.listener(|view, _: &GoAlong, _, cx| view.go_along(false, cx)))
            .on_action(cx.listener(|view, _: &GoBack, _, cx| view.go_along(true, cx)))
            .on_action(cx.listener(|view, _: &NextBeside, _, cx| view.go_beside(1, cx)))
            .on_action(cx.listener(|view, _: &PreviousBeside, _, cx| {
                let all = view.beside(view.is_back).len();
                view.go_beside(all.saturating_sub(1), cx);
            }))
            .on_action(cx.listener(|view, _: &ChooseStep, _, cx| {
                let part = view.scene.as_ref().and_then(|scene| scene.named.get(view.keyboard)).map(|named| named.part);
                view.choose(part, cx);
            }))
            .on_action(cx.listener(|view, _: &ChooseNone, _, cx| view.choose(None, cx)))
            .on_action(cx.listener(|view, _: &GoLeft, _, cx| view.turn(|viewport, _| viewport.moved(PAN, 0.), cx)))
            .on_action(cx.listener(|view, _: &GoRight, _, cx| view.turn(|viewport, _| viewport.moved(-PAN, 0.), cx)))
            .on_action(cx.listener(|view, _: &GoUp, _, cx| view.turn(|viewport, _| viewport.moved(0., PAN), cx)))
            .on_action(cx.listener(|view, _: &GoDown, _, cx| view.turn(|viewport, _| viewport.moved(0., -PAN), cx)))
            .on_action(cx.listener(|view, _: &ZoomIn, _, cx| view.zoom(STEP, cx)))
            .on_action(cx.listener(|view, _: &ZoomOut, _, cx| view.zoom(1. / STEP, cx)))
            .on_action(cx.listener(|view, _: &ActualSize, _, cx| view.actual_size(cx)))
            .on_action(cx.listener(|view, _: &Fit, _, cx| view.fit(cx)))
            .map(|this| self.with_steps(this, scene, window, cx))
            .into_any_element()
    }

    /// Gives the tree a node of each step and transition.
    fn with_steps<D: gpui_kit::StatefulInteractiveElement>(
        &self,
        drawn: D,
        scene: &Rc<Scene>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> D {
        if !window.is_a11y_active() {
            self.steps.take();
            return drawn;
        }
        let (steps, scene, eye, marks) = (self.steps.clone(), scene.clone(), self.eye.clone(), self.marks.clone());
        let (flags, tongue, results) = (self.flags.clone(), self.tongue(), self.results.clone());
        let (chosen, keyboard, scale) = (self.chosen, self.keyboard, f64::from(window.scale_factor()));
        let view = cx.weak_entity();
        drawn.a11y_synthetic_children(move |builder| {
            let at = |size| eye.settle(&scene, size, false);
            let told = Told {
                scene: &scene,
                marks: &marks,
                flags: &flags,
                results: results.as_deref(),
                tongue: &tongue,
                chosen,
                keyboard,
                scale,
            };
            steps.borrow_mut().push(&told, at, builder);
            let mut on = |action, act: fn(&mut Self, usize, &mut Window, &mut Context<'_, Self>)| {
                let view: WeakEntity<Self> = view.clone();
                builder.on_child_action(action, move |node, _, window, cx| {
                    // a node outlives its view by no frame
                    let _ = view.update(cx, |view, cx| {
                        let part = view.steps.borrow().named(node).and_then(|number| view.part_of(number));
                        let scene = view.scene.as_ref().filter(|_| part.is_some());
                        let at = scene.and_then(|scene| scene.named.iter().position(|named| Some(named.part) == part));
                        if let Some(at) = at {
                            act(view, at, window, cx);
                        }
                    });
                });
            };
            on(accesskit::Action::Click, |view, at, _, cx| {
                view.go_to(at, cx);
                let part = view.scene.as_ref().and_then(|scene| scene.named.get(at)).map(|named| named.part);
                view.choose(part, cx);
            });
            on(accesskit::Action::Focus, |view, at, window, cx| {
                view.go_to(at, cx);
                view.focus.clone().focus(window, cx);
            });
            on(accesskit::Action::ScrollIntoView, |view, at, _, cx| {
                let place = view.scene.as_ref().and_then(|scene| scene.named.get(at)).map(|named| named.place);
                if let Some(place) = place {
                    view.turn(|viewport, size| viewport.revealing(place, size), cx);
                }
            });
        })
    }
}

/// A place of the window, from the corner of a part of it.
fn within(bounds: Bounds<Pixels>, at: gpui_kit::Point<Pixels>) -> Point {
    let at = at - bounds.origin;
    Point { x: f32::from(at.x).into(), y: f32::from(at.y).into() }
}

impl EventEmitter<Did> for GraphView {}

impl Focusable for GraphView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for GraphView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if self.replay.as_ref().is_some_and(|offer| offer.is_disabled && offer.button.is_focused(window)) {
            self.focus.focus(window, cx);
        }
        if self.chosen.is_none() && self.detail.has_keyboard(window, cx) {
            // what it was the detail of is gone
            self.focus.focus(window, cx);
        }
        if let Some(comes) = self.to_focus.take()
            && (comes == Comes::Anywhere || self.focus.is_focused(window))
        {
            let place = if self.chosen.is_some() { self.detail.place().1 } else { self.focus.clone() };
            place.focus(window, cx);
        }
        let view = div().size_full().flex().flex_col();
        let waits = (self.scene.is_none() && self.laying.is_some()).then(|| words!("Graph.drawing"));
        let note =
            self.note.clone().or(waits).map(|words| LiveRegion::new("graph-note", words).px_3().py_2().text_sm());
        let Some(scene) = self.scene.clone() else {
            // the keyboard has a place here too, before there is a drawing
            let place = div().id("graph").test_support().track_focus(&self.focus).flex_1();
            return view.child(place.text_color(cx.theme().muted_foreground).children(note));
        };
        let note = note.map(|note| note.flex_none().border_b_1().border_color(cx.theme().border));
        let stale = self.stale.as_ref().map(|stale| stale.drawn(self.confirmed, cx));
        let whole = div().relative().flex_1().min_w(px(0.)).h_full().child(self.drawn(&scene, window, cx));
        let whole = whole.when(!self.is_small, |whole| {
            whole.children(self.map(&scene, cx)).children(self.replay_button(cx)).child(self.controls(cx))
        });
        let chosen = self.chosen.filter(|_| !self.is_small);
        let detail = chosen.map(|part| self.drawn_detail(&scene, part, window, cx));
        view.children(note).children(stale).child(div().flex().flex_1().min_h(px(0.)).child(whole).children(detail))
    }
}
