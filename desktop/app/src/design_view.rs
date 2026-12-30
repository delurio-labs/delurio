//! The design view: the screens of a flow as wireframes, one for each step that shows something (F(desktop.local.edit)
//! `showDesign`). Everything on them is an element of its own with the role and the name ui.yaml gives it, so what a
//! screen reader finds here is what it is to find in the product. Nothing on a screen works: a press chooses it.

use std::{cell::Cell, cmp::Ordering, collections::BTreeMap, rc::Rc, time::SystemTime};

use delurio_desktop_layout::{Block, Element, Fact, Look, Row, Screen, Screens};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Div, EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, Pixels, Render, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, accesskit, actions,
    base::{A11yDisabledExt as _, TestSupportExt as _},
    canvas,
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::Rope,
        live_region::LiveRegion,
    },
    div,
    prelude::FluentBuilder as _,
    px, relative,
};
use lsp_types::{Position, Range};

use crate::{
    graph_view::Finding,
    scene::{Flag, Level},
    settings_window::Reached,
    spans::{Key, keys_under},
    stale::Stale,
    tongue,
    words::words,
};

actions!(
    design,
    [
        /// Moves the keyboard to what is next on the screens.
        NextElement,
        /// Moves it to what is before.
        PreviousElement,
        /// Moves it to the next screen.
        NextScreen,
        /// Moves it to the top of this screen, and from there to the one before.
        PreviousScreen,
        /// Moves it to the first screen.
        FirstElement,
        /// Moves it to the last thing on the last one.
        LastElement,
        /// Chooses what the keyboard is on.
        ChooseElement,
        /// Chooses nothing.
        ChooseNone,
        /// Moves the keyboard from the detail back to the screens.
        BackToScreens,
        /// Shows what is above in the detail.
        ScrollUp,
        /// Shows what is under it.
        ScrollDown,
    ]
);

const CONTEXT: &str = "Design";
const DETAIL: &str = "DesignDetail";
/// How far one press of an arrow scrolls the detail.
const LINE: Pixels = px(40.);
/// The room left round what is brought into view.
const MARGIN: Pixels = px(8.);

pub(crate) fn init(cx: &mut App) {
    let here = Some(CONTEXT);
    let detail = Some(DETAIL);
    cx.bind_keys([
        KeyBinding::new("down", NextElement, here),
        KeyBinding::new("up", PreviousElement, here),
        KeyBinding::new("pagedown", NextScreen, here),
        KeyBinding::new("pageup", PreviousScreen, here),
        KeyBinding::new("home", FirstElement, here),
        KeyBinding::new("end", LastElement, here),
        KeyBinding::new("enter", ChooseElement, here),
        KeyBinding::new("space", ChooseElement, here),
        KeyBinding::new("escape", ChooseNone, here),
        KeyBinding::new("escape", BackToScreens, detail),
        KeyBinding::new("up", ScrollUp, detail),
        KeyBinding::new("down", ScrollDown, detail),
    ]);
}

/// A place the keyboard goes to. They are in the order they are read in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    /// What could not be drawn as the graph says.
    Warnings,
    /// One of those.
    Warning(usize),
    /// A screen, by its index: its title.
    Screen(usize),
    /// Something on one.
    Element(usize, usize),
}

impl Stop {
    /// Its screen, from 1, and its place on that, from 1: a screen's title is before all that is on it.
    fn order(self) -> (usize, usize) {
        match self {
            Self::Warnings => (0, 0),
            Self::Warning(at) => (0, at + 1),
            Self::Screen(at) => (at + 1, 0),
            Self::Element(at, element) => (at + 1, element + 1),
        }
    }
}

impl Ord for Stop {
    fn cmp(&self, other: &Self) -> Ordering {
        self.order().cmp(&other.order())
    }
}

impl PartialOrd for Stop {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A place in a file of the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) path: SharedString,
    pub(crate) range: Range,
}

/// What the person did in the view.
#[derive(Clone, Debug)]
pub(crate) enum Did {
    /// They chose something, or nothing any more. It has no place when none is known.
    Picked(Option<Place>),
    /// They ask to see it in the text.
    AskedForText(Place),
}

/// A file the screens were read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct File {
    pub(crate) path: SharedString,
    pub(crate) text: Rope,
    keys: Vec<Key>,
}

impl File {
    fn new(section: &str, path: SharedString, text: Rope) -> Self {
        let keys = keys_under(section, &text.to_string());
        Self { path, text, keys }
    }

    fn key(&self, name: &str) -> Option<&Key> {
        self.keys.iter().find(|key| key.name == name)
    }

    fn key_at(&self, at: Position) -> Option<&Key> {
        self.keys.iter().find(|key| key.block.contains(&at))
    }
}

/// The texts the screens were read from: a step's place is in the flow, and a thing's in the ui.yaml beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    pub(crate) flow: File,
    pub(crate) ui: Option<File>,
    /// The language of the words on the screens.
    tongue: SharedString,
}

impl Source {
    pub(crate) fn new(flow: (SharedString, Rope), ui: Option<(SharedString, Rope)>) -> Self {
        let tongue = ui.as_ref().and_then(|(_, text)| {
            let text = text.to_string();
            let catalog = text.lines().find_map(|line| line.strip_prefix("catalog:"))?;
            Some(tongue::of_file(catalog.split(" #").next()?.trim().trim_matches(['"', '\'']), ""))
        });
        Self {
            flow: File::new("states", flow.0, flow.1),
            ui: ui.map(|(path, text)| File::new("nodes", path, text)),
            tongue: tongue.unwrap_or(tongue::UNKNOWN),
        }
    }

    pub(crate) fn files(&self) -> impl Iterator<Item = &File> {
        std::iter::once(&self.flow).chain(&self.ui)
    }

    /// The node of ui.yaml that a place in a file is in.
    pub(crate) fn node_at(&self, path: &str, at: Position) -> Option<String> {
        let ui = self.ui.as_ref().filter(|ui| ui.path == path)?;
        ui.key_at(at).map(|key| key.name.clone())
    }
}

/// Where the caret is, in the flow's own terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum At {
    /// In a step, or in none.
    Step(Option<String>),
    /// In a node of ui.yaml.
    Node(String),
}

/// What takes the keyboard in the detail, and how far that is scrolled.
struct Detail {
    frame: FocusHandle,
    title: FocusHandle,
    scroll: ScrollHandle,
    has_text: bool,
}

/// The screens of a flow, drawn.
pub struct DesignView {
    /// The one place of the keyboard. What it is on is what tracks it.
    focus: FocusHandle,
    shown: Option<Rc<Screens>>,
    /// What is said over the screens, or in their place.
    note: Option<SharedString>,
    source: Option<Source>,
    /// When the screens were last known to be of the text.
    confirmed: SystemTime,
    stale: Option<Stale>,
    keyboard: Stop,
    chosen: Option<Stop>,
    /// How often the person chose something here, or nothing.
    choices: usize,
    /// What to bring into view once its place is known, which a frame says.
    to_show: Rc<Cell<Option<Stop>>>,
    scroll: ScrollHandle,
    /// The caret as it was last followed, or put, from here.
    followed: Option<usize>,
    /// The step the caret is in, when it shows no screen.
    without: Option<String>,
    findings: BTreeMap<SharedString, Vec<Finding>>,
    flags: BTreeMap<Stop, Flag>,
    detail: Detail,
}

impl EventEmitter<Did> for DesignView {}

impl Focusable for DesignView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DesignView {
    pub(crate) fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            shown: None,
            note: None,
            source: None,
            confirmed: SystemTime::now(),
            stale: None,
            keyboard: Stop::Screen(0),
            chosen: None,
            choices: 0,
            to_show: Rc::default(),
            scroll: ScrollHandle::new(),
            followed: None,
            without: None,
            findings: BTreeMap::new(),
            flags: BTreeMap::new(),
            detail: Detail {
                frame: cx.focus_handle(),
                title: cx.focus_handle(),
                scroll: ScrollHandle::new(),
                has_text: false,
            },
        }
    }

    /// Shows a flow's screens. What was chosen stays so when it is still there, and what is in view stays there.
    pub(crate) fn show(&mut self, mut screens: Screens, source: Option<Source>, cx: &mut Context<'_, Self>) {
        // where the caret is does not make them others
        screens.at = None;
        if screens.screens.is_empty() {
            return self.say(words!("Design.empty"), cx);
        }
        self.confirmed = SystemTime::now();
        let was_said = self.stale.take().is_some() | self.note.take().is_some();
        if self.source == source && self.shown.as_ref().is_some_and(|shown| **shown == screens) {
            if was_said {
                self.place_findings();
                cx.notify();
            }
            return;
        }
        let before = self.shown.replace(Rc::new(screens)).filter(|before| {
            // a flow may get another id in the same file
            Some(&before.file) == self.shown.as_ref().map(|shown| &shown.file)
        });
        self.source = source;
        if let Some(before) = before {
            self.chosen = self.chosen.and_then(|stop| self.same(&before, stop));
            // the keyboard stays near when what it was on is gone
            self.keyboard = self.same(&before, self.keyboard).unwrap_or_else(|| self.nearest(self.keyboard));
        } else {
            self.chosen = None;
            self.keyboard = Stop::Screen(0);
            self.findings.clear();
            self.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        }
        let has_one = |step: &String| self.shown.iter().flat_map(|shown| &shown.screens).any(|it| it.state == *step);
        if self.without.as_ref().is_some_and(has_one) {
            // the step the caret is in shows something now: it is followed there
            self.without = None;
            self.followed = None;
        }
        self.place_findings();
        cx.notify();
    }

    /// Where something of the screens before is on those shown now.
    fn same(&self, before: &Screens, stop: Stop) -> Option<Stop> {
        let now = self.shown.as_ref()?;
        let screen = |at: usize| {
            let state = &before.screens.get(at)?.state;
            now.screens.iter().position(|screen| screen.state == *state)
        };
        Some(match stop {
            Stop::Warnings => return (!now.warnings.is_empty()).then_some(stop),
            Stop::Warning(at) => {
                Stop::Warning(now.warnings.iter().position(|now| Some(now) == before.warnings.get(at))?)
            }
            Stop::Screen(at) => Stop::Screen(screen(at)?),
            Stop::Element(at, element) => {
                let (there, was) = (screen(at)?, before.screens[at].elements.get(element)?);
                let is_it = |it: &Element| (&it.node, it.nth) == (&was.node, was.nth);
                Stop::Element(there, now.screens[there].elements.iter().position(is_it)?)
            }
        })
    }

    fn nearest(&self, stop: Stop) -> Stop {
        let stops = self.stops();
        let before = stops.iter().rev().find(|there| **there <= stop);
        before.or(stops.first()).copied().unwrap_or(Stop::Screen(0))
    }

    /// Says why no screen is shown, in their place.
    pub(crate) fn say(&mut self, words: impl Into<SharedString>, cx: &mut Context<'_, Self>) {
        self.shown = None;
        self.source = None;
        self.stale = None;
        self.chosen = None;
        self.without = None;
        // the caret is followed anew once there are screens
        self.followed = None;
        self.flags.clear();
        self.set_note(Some(words.into()), cx);
    }

    /// Says something over the screens, which stay.
    pub(crate) fn set_note(&mut self, words: Option<SharedString>, cx: &mut Context<'_, Self>) {
        self.note = words;
        cx.notify();
    }

    /// Says why the screens cannot be drawn as they are now. The last that were right stay, and say their age.
    pub(crate) fn keep(&mut self, why: impl Into<SharedString>, cx: &mut Context<'_, Self>) {
        if self.shown.is_none() {
            return self.say(why, cx);
        }
        self.stale = Some(Stale::new(why, cx));
        // where they are now is in a text that these are no screens of
        self.place_findings();
        cx.notify();
    }

    pub(crate) fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    pub(crate) fn choices(&self) -> usize {
        self.choices
    }

    /// Goes to the screen of the step the caret is in, or to the node it is in, once the caret is not where it was when
    /// this was last asked.
    pub(crate) fn follow(&mut self, caret: usize, at: &At, cx: &mut Context<'_, Self>) {
        let Some(shown) = self.shown.clone() else { return };
        if self.followed.replace(caret) == Some(caret) {
            return;
        }
        self.without = None;
        let there = match at {
            At::Step(None) => None,
            At::Step(Some(step)) => {
                let at = shown.screens.iter().position(|screen| screen.state == *step);
                if at.is_none() {
                    self.without = Some(step.clone());
                }
                at.map(Stop::Screen)
            }
            At::Node(node) => {
                let on = |at: usize| {
                    let elements = &shown.screens.get(at)?.elements;
                    elements.iter().position(|element| element.node == *node).map(|element| Stop::Element(at, element))
                };
                // the screen the person looks at goes first
                let here = self.screen().and_then(on);
                here.or_else(|| (0..shown.screens.len()).find_map(on))
            }
        };
        self.set_chosen(there);
        if let Some(there) = there {
            self.go_to(there, cx);
        }
        cx.notify();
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

    /// Shows what was found in each of the files at the screens and the things it is about.
    pub(crate) fn set_findings(&mut self, findings: BTreeMap<SharedString, Vec<Finding>>, cx: &mut Context<'_, Self>) {
        if self.findings != findings {
            self.findings = findings;
            self.place_findings();
            cx.notify();
        }
    }

    fn place_findings(&mut self) {
        let mut found: BTreeMap<Stop, Vec<_>> = BTreeMap::new();
        if let (Some(shown), Some(source), None) = (&self.shown, &self.source, &self.stale) {
            for file in source.files() {
                for finding in self.findings.get(&file.path).into_iter().flatten() {
                    // one of no step and of no node is in the problems alone
                    let Some(key) = file.key_at(finding.at) else { continue };
                    let mut add = |stop| {
                        found.entry(stop).or_default().push((finding.level, finding.words.clone()));
                    };
                    for (at, screen) in shown.screens.iter().enumerate() {
                        if file.path == source.flow.path {
                            if screen.state == key.name {
                                add(Stop::Screen(at));
                            }
                            continue;
                        }
                        let of_node = screen.elements.iter().enumerate().filter(|(_, it)| it.node == key.name);
                        of_node.for_each(|(element, _)| add(Stop::Element(at, element)));
                    }
                }
            }
        }
        self.flags = found.into_iter().filter_map(|(stop, found)| Some((stop, Flag::of(found)?))).collect();
    }

    /// The screen the keyboard is on.
    fn screen(&self) -> Option<usize> {
        match self.keyboard {
            Stop::Warnings | Stop::Warning(_) => None,
            Stop::Screen(at) | Stop::Element(at, _) => Some(at),
        }
    }

    /// All the places the keyboard goes to, in their order.
    fn stops(&self) -> Vec<Stop> {
        let Some(shown) = &self.shown else { return Vec::new() };
        let of_screen = |(at, screen): (usize, &Screen)| {
            std::iter::once(Stop::Screen(at)).chain((0..screen.elements.len()).map(move |it| Stop::Element(at, it)))
        };
        let warnings = (!shown.warnings.is_empty()).then_some(Stop::Warnings);
        let each = (0..shown.warnings.len()).map(Stop::Warning);
        warnings.into_iter().chain(each).chain(shown.screens.iter().enumerate().flat_map(of_screen)).collect()
    }

    /// Moves the keyboard, and brings what it is on into view.
    fn go_to(&mut self, stop: Stop, cx: &mut Context<'_, Self>) {
        self.keyboard = stop;
        self.reveal(stop, cx);
    }

    fn reveal(&self, stop: Stop, cx: &mut Context<'_, Self>) {
        self.to_show.set(Some(stop));
        cx.notify();
    }

    /// Moves the keyboard to the first of these places that is after it, or to the last that is before it.
    fn step(&mut self, is_back: bool, is_one: impl Fn(&Stop) -> bool, cx: &mut Context<'_, Self>) {
        let mut stops = self.stops().into_iter().filter(is_one);
        let now = self.keyboard;
        let there = if is_back { stops.rfind(|stop| *stop < now) } else { stops.find(|stop| *stop > now) };
        if let Some(there) = there {
            self.go_to(there, cx);
        }
    }

    /// The detail of another thing begins at its top.
    fn set_chosen(&mut self, stop: Option<Stop>) {
        if self.chosen != stop {
            self.chosen = stop;
            self.detail.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        }
    }

    fn choose(&mut self, stop: Option<Stop>, cx: &mut Context<'_, Self>) {
        // what could not be drawn has no place of its own
        let stop = stop.filter(|stop| !matches!(stop, Stop::Warnings | Stop::Warning(_)));
        self.choices += 1;
        self.without = None;
        if let Some(stop) = stop {
            // the detail may take the room it is in
            self.go_to(stop, cx);
        }
        if self.chosen != stop {
            self.set_chosen(stop);
            cx.emit(Did::Picked(stop.and_then(|stop| self.text_of(stop))));
        }
        cx.notify();
    }

    /// Where something is in the text: not when that went on without the screens.
    fn text_of(&self, stop: Stop) -> Option<Place> {
        let (shown, source) = (self.shown.as_ref()?, self.source.as_ref().filter(|_| self.stale.is_none())?);
        let (file, name) = match stop {
            Stop::Warnings | Stop::Warning(_) => return None,
            Stop::Screen(at) => (&source.flow, &shown.screens.get(at)?.state),
            Stop::Element(at, element) => (source.ui.as_ref()?, &shown.screens.get(at)?.elements.get(element)?.node),
        };
        Some(Place { path: file.path.clone(), range: file.key(name)?.range })
    }

    fn ask_for_text(&self, cx: &mut Context<'_, Self>) {
        if let Some(place) = self.chosen.and_then(|stop| self.text_of(stop)) {
            cx.emit(Did::AskedForText(place));
        }
    }

    /// What takes the keyboard in the detail, all of it and its title, while there is one.
    pub(crate) fn detail_place(&self) -> Option<(FocusHandle, FocusHandle)> {
        self.chosen.map(|_| (self.detail.frame.clone(), self.detail.title.clone()))
    }

    /// Readies an element to be a place of the keyboard, with what the tree says of it.
    fn as_stop(
        &self,
        stop: Stop,
        element: Stateful<Div>,
        said: Said,
        role: Role,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> Stateful<Div> {
        let flag = self.flags.get(&stop);
        let mut name = said.name;
        let mut description = said.description;
        if let Some(flag) = flag {
            name = if name.is_empty() { flag.count.to_string() } else { format!("{name}, {}", flag.count) };
            description.extend(flag.found.iter().map(ToString::to_string));
        }
        let is_chosen = self.chosen == Some(stop);
        let (is_here, is_to_show) = (self.keyboard == stop, self.to_show.get() == Some(stop));
        let view = cx.entity();
        let on = |act: fn(&mut Self, Stop, &mut Window, &mut Context<'_, Self>)| {
            let view = view.clone();
            move |_: Option<&accesskit::ActionData>, window: &mut Window, cx: &mut App| {
                view.update(cx, |view, cx| act(view, stop, window, cx));
            }
        };
        let has_keyboard = is_here && self.focus.is_focused(window);
        let element = element
            .role(role)
            // plain text is read from its value
            .map(|it| if role == Role::Label { it.aria_value(name) } else { it.aria_label(name) })
            .when(!description.is_empty(), |it| it.aria_description(description.join("\n")))
            // said of the one alone: a tab of a screen is not one of this window that could be selected
            .when(is_chosen, |it| it.aria_selected(true))
            .relative()
            // a long word on a button goes on in the next line, not out of the screen
            .min_w_0()
            .max_w_full()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().transparent)
            .when(is_here, |it| it.track_focus(&self.focus))
            // that it is chosen is not said by colour alone: it has a frame, and the detail beside it
            .when(is_chosen, |it| it.bg(cx.theme().accent).border_color(cx.theme().foreground))
            .when(has_keyboard, |it| it.border_color(cx.theme().ring))
            .on_click(cx.listener(move |view, _, window, cx| {
                // or else what it is in is chosen after it
                cx.stop_propagation();
                view.choose(Some(stop), cx);
                view.focus.focus(window, cx);
            }))
            .on_a11y_action(accesskit::Action::Click, on(|view, stop, _, cx| view.choose(Some(stop), cx)))
            .on_a11y_action(
                accesskit::Action::Focus,
                on(|view, stop, window, cx| {
                    view.go_to(stop, cx);
                    view.focus.focus(window, cx);
                }),
            )
            .on_a11y_action(accesskit::Action::ScrollIntoView, on(|view, stop, _, cx| view.reveal(stop, cx)));
        element.when(is_to_show, |it| it.child(self.brought_into_view(stop, cx)))
    }

    /// Scrolls as little as shows what this is laid over, once that has a place.
    fn brought_into_view(&self, stop: Stop, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let (to_show, scroll, view) = (self.to_show.clone(), self.scroll.clone(), cx.weak_entity());
        let settled = move |place: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            if to_show.get() != Some(stop) {
                return;
            }
            to_show.set(None);
            let (seen, at) = (scroll.bounds(), scroll.offset());
            let (top, bottom) = (seen.top() + MARGIN, seen.bottom() - MARGIN);
            let by = if place.top() < top || place.size.height > bottom - top {
                top - place.top()
            } else {
                (bottom - place.bottom()).min(px(0.))
            };
            if by != px(0.) {
                scroll.set_offset(gpui_kit::point(at.x, at.y + by));
                // this frame is drawn where it was
                window.on_next_frame(move |_, cx| {
                    let _ = view.update(cx, |_, cx| cx.notify());
                });
            }
        };
        canvas(settled, |_, (), _, _| {}).absolute().inset_0()
    }

    fn drawn_screens(&self, shown: &Rc<Screens>, window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let flow = shown.id.clone().unwrap_or_default();
        let warnings = (!shown.warnings.is_empty()).then(|| self.drawn_warnings(&shown.warnings, window, cx));
        let count = shown.screens.len();
        let screens =
            shown.screens.iter().enumerate().map(|(at, screen)| self.drawn_screen(at, count, screen, window, cx));
        let screens = div()
            .id("design-screens")
            .role(Role::List)
            .aria_label(words!("Design.name", flow = flow))
            .aria_description(words!("Design.help"))
            .flex()
            .flex_col()
            .gap_4()
            .children(screens);
        div()
            .id("design")
            .test_support()
            .key_context(CONTEXT)
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_4()
            .on_action(cx.listener(|view, _: &NextElement, _, cx| view.step(false, |_| true, cx)))
            .on_action(cx.listener(|view, _: &PreviousElement, _, cx| view.step(true, |_| true, cx)))
            .on_action(cx.listener(|view, _: &NextScreen, _, cx| {
                view.step(false, |stop| matches!(stop, Stop::Screen(_)), cx);
            }))
            .on_action(cx.listener(|view, _: &PreviousScreen, _, cx| {
                let here = view.screen();
                let is_on_it = matches!(view.keyboard, Stop::Element(..));
                match here.filter(|_| is_on_it) {
                    Some(at) => view.go_to(Stop::Screen(at), cx),
                    None => view.step(true, |stop| matches!(stop, Stop::Screen(_) | Stop::Warnings), cx),
                }
            }))
            .on_action(cx.listener(|view, _: &FirstElement, _, cx| {
                if let Some(first) = view.stops().first() {
                    view.go_to(*first, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &LastElement, _, cx| {
                if let Some(last) = view.stops().last() {
                    view.go_to(*last, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &ChooseElement, _, cx| view.choose(Some(view.keyboard), cx)))
            .on_action(cx.listener(|view, _: &ChooseNone, _, cx| view.choose(None, cx)))
            .child(div().flex().flex_col().gap_4().children(warnings).child(screens))
            .into_any_element()
    }

    /// What the server could not draw as the graph says: a sample value or the words of a key that are missing.
    fn drawn_warnings(&self, warnings: &[String], window: &Window, cx: &Context<'_, Self>) -> AnyElement {
        let title = words!("Design.warnings", count = warnings.len());
        let said = Said { name: title.to_string(), description: Vec::new() };
        let rows = div().id("design-warning-list").role(Role::List).aria_label(title.clone());
        let rows = rows.children(warnings.iter().enumerate().map(|(at, words)| {
            let said = Said { name: words.clone(), description: Vec::new() };
            let row = div().id(("design-warning", at)).text_sm();
            self.as_stop(Stop::Warning(at), row, said, Role::ListItem, window, cx).child(words.clone())
        }));
        let head = self.as_stop(Stop::Warnings, div().id("design-warnings"), said, Role::Heading, window, cx);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().warning)
            .child(tongue::within(tongue::own(), head.aria_level(2).font_weight(FontWeight::MEDIUM).child(title)))
            .child(tongue::within(tongue::CHECKER, rows))
            .into_any_element()
    }

    fn drawn_screen(
        &self,
        at: usize,
        count: usize,
        screen: &Screen,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let stop = Stop::Screen(at);
        let muted = cx.theme().muted_foreground;
        let ends = screen.ends.then(|| words!("Graph.final"));
        let mut description: Vec<_> = screen.description.iter().cloned().collect();
        description.extend(ends.iter().map(|_| words!("Design.ends").to_string()));
        let said = Said { name: screen.title.clone(), description };
        let head = self.as_stop(stop, div().id("design-screen-title"), said, Role::Heading, window, cx);
        let head = head
            .aria_level(2)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(screen.title.clone()))
            .child(div().text_xs().text_color(muted).child(screen.state.clone()))
            .children(ends.map(|ends| div().text_xs().text_color(muted).child(ends)))
            .children(self.flags.get(&stop).map(|flag| drawn_flag(flag, cx)));
        let tongue = self.source.as_ref().map_or(tongue::UNKNOWN, |source| source.tongue.clone());
        let blocks = self.drawn_blocks(at, screen, &screen.blocks, window, cx);
        let content = div().id("design-content").flex().flex_col().gap_1().p_3().children(blocks);
        let region = div()
            .id("design-region")
            .role(Role::Region)
            .aria_label(screen.title.clone())
            .max_w(px(720.))
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .child(div().border_b_1().border_color(cx.theme().border).p_1().child(head))
            .child(tongue::within(tongue, content));
        div()
            .id(SharedString::from(format!("design-screen-{}", screen.state)))
            .role(Role::ListItem)
            .aria_position_in_set(at)
            .aria_size_of_set(count)
            .child(tongue::within(tongue::UNKNOWN, region))
            .into_any_element()
    }

    fn drawn_blocks(
        &self,
        at: usize,
        screen: &Screen,
        blocks: &[Block],
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> Vec<AnyElement> {
        let drawn = |(nth, block): (usize, &Block)| match block {
            Block::Element(element) => self.drawn_element(at, screen, *element, window, cx),
            Block::Row(row, inside) => {
                let cells = self.drawn_blocks(at, screen, inside, window, cx);
                let drawn = div().id(("design-row", nth)).min_w_0().max_w_full().flex().gap_3();
                match row {
                    Row::Beside => drawn.flex_wrap().items_center().children(cells),
                    Row::Item => drawn.role(Role::ListItem).flex_wrap().items_center().children(cells),
                    Row::Cells | Row::Header => drawn
                        .role(Role::Row)
                        .when(*row == Row::Header, |row| row.font_weight(FontWeight::SEMIBOLD))
                        // the columns of one row are under those of another
                        .children(
                            cells.into_iter().map(|cell| div().flex_1().flex_basis(px(0.)).min_w_0().child(cell)),
                        ),
                }
                .into_any_element()
            }
        };
        blocks.iter().enumerate().map(drawn).collect()
    }

    fn drawn_element(
        &self,
        at: usize,
        screen: &Screen,
        index: usize,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let (stop, element) = (Stop::Element(at, index), &screen.elements[index]);
        let id = (SharedString::from(format!("design-node-{}", element.node)), element.nth);
        let said = Said {
            name: element.name.clone().unwrap_or_else(|| element.words.clone()),
            description: facts_of(element).into_iter().map(|(name, value)| fact(&name, value.as_deref())).collect(),
        };
        let role = role_of(element);
        let is_there_always = !element.facts.iter().any(|fact| matches!(fact, Fact::ShownWhen(_)));
        let is_disabled = element.facts.contains(&Fact::Disabled);
        let tone = element.tone.as_deref().and_then(|tone| {
            let theme = cx.theme();
            Some(match tone {
                "danger" => theme.danger,
                "warning" => theme.warning,
                "success" => theme.success,
                "info" => theme.info,
                "neutral" => theme.muted_foreground,
                _ => return None,
            })
        });
        let flag = self.flags.get(&stop).map(|flag| drawn_flag(flag, cx));
        let has_frame = self.chosen == Some(stop) || (self.keyboard == stop && self.focus.is_focused(window));

        let (line, border) = (cx.theme().input, cx.theme().border);
        let words = element.words.clone();
        let boxed =
            |shown: String| div().h(px(30.)).px_2().py_1().rounded(px(4.)).border_1().border_color(line).child(shown);
        let look = match &element.look {
            Look::Heading => div().text_lg().font_weight(FontWeight::SEMIBOLD).child(words),
            Look::Text | Look::Item => div().child(words),
            Look::Button { confirms } => {
                let (ground, ink) = (tone.unwrap_or(cx.theme().foreground), cx.theme().background);
                let button = div().px_3().py_1().rounded(px(4.)).border_1().border_color(ground).child(words);
                button.when(*confirms, |button| button.bg(ground).text_color(ink))
            }
            Look::Link => div().underline().child(words),
            Look::Field => div().flex().flex_col().gap_1().child(words).child(boxed(String::new())),
            Look::Select(value) => div().flex().flex_col().gap_1().child(words).child(boxed(format!("{value} ▾"))),
            Look::Check { is_radio, is_checked } => {
                let mark = div().flex_none().size(px(16.)).border_1().border_color(cx.theme().foreground);
                let mark = if *is_radio { mark.rounded_full() } else { mark.rounded(px(3.)) };
                let mark = mark.flex().items_center().justify_center().text_xs();
                let mark = mark.when(*is_checked, |mark| mark.child(if *is_radio { "●" } else { "✓" }));
                div().flex().items_center().gap_2().child(mark).child(words)
            }
            Look::Status => div().pl_2().border_l_2().border_color(tone.unwrap_or(line)).child(words),
            Look::Alert => div().px_2().py_1().border_1().border_color(tone.unwrap_or(cx.theme().danger)).child(words),
            Look::List | Look::Table => div(),
            Look::Other(caption) => {
                div().px_2().py_1().border_1().border_dashed().border_color(line).child(caption.clone())
            }
        };
        let inside = self.drawn_blocks(at, screen, &element.inside, window, cx);
        let is_plain = !matches!(element.look, Look::Button { confirms: true });
        let look = look.min_w_0().max_w_full().when_some(tone.filter(|_| is_plain), Div::text_color);
        let holds = matches!(element.look, Look::List | Look::Table);
        let drawn = self
            .as_stop(stop, div().id(id), said, role, window, cx)
            .when(role == Role::Heading, |it| it.aria_level(3))
            .when(role == Role::RadioButton || role == Role::CheckBox || role == Role::Switch, |it| {
                let is_checked = matches!(element.look, Look::Check { is_checked: true, .. });
                it.aria_toggled(is_checked.into())
            })
            .px_1()
            .when(!is_there_always && !has_frame, |it| it.border_dashed().border_color(line))
            .when(is_disabled, |it| it.opacity(0.6));
        let drawn = if holds {
            // the place of a list with nothing in it
            drawn
                .flex()
                .flex_col()
                .gap_1()
                .min_h(px(12.))
                .pl_2()
                .border_l_2()
                .when(!has_frame, |it| it.border_color(border))
        } else {
            drawn.flex().flex_wrap().items_center().gap_3().child(look)
        };
        drawn.children(inside).children(flag).a11y_disabled(is_disabled).test_support().into_any_element()
    }

    /// What the detail says: what it is of, its title, and a line each, with the language of those.
    fn detail_of(&self, shown: &Screens, stop: Stop) -> Option<(SharedString, SharedString, Vec<Line>)> {
        let mut lines = Vec::new();
        let of_flow = |words: &String| Line { words: words.clone().into(), tongue: tongue::UNKNOWN, is_heading: false };
        let own = |words: SharedString| Line { words, tongue: tongue::own(), is_heading: false };
        let (kind, title) = match stop {
            Stop::Warnings | Stop::Warning(_) => return None,
            Stop::Screen(at) => {
                let screen = shown.screens.get(at)?;
                lines.extend(screen.description.iter().map(of_flow));
                lines.extend(screen.ends.then(|| own(words!("Design.ends"))));
                (words!("Graph.detailState", id = screen.state), screen.title.clone())
            }
            Stop::Element(at, element) => {
                let element = shown.screens.get(at)?.elements.get(element)?;
                let name = element.name.as_ref().filter(|name| !name.is_empty());
                let title = name.or(Some(&element.words)).filter(|words| !words.is_empty()).unwrap_or(&element.node);
                if name.is_some_and(|name| *name != element.words) && !element.words.is_empty() {
                    lines.push(own(fact(&words!("Design.words"), Some(&element.words)).into()));
                }
                lines.extend(element.role.as_ref().map(|role| own(fact(&words!("Design.role"), Some(role)).into())));
                lines.extend(
                    facts_of(element).into_iter().map(|(name, value)| own(fact(&name, value.as_deref()).into())),
                );
                (words!("Design.node", id = element.node), title.clone())
            }
        };
        if let Some(flag) = self.flags.get(&stop) {
            lines.push(Line { is_heading: true, ..own(words!("Graph.detailProblems")) });
            let found = flag.found.iter();
            lines.extend(found.map(|words| Line { words: words.clone(), tongue: tongue::CHECKER, is_heading: false }));
        }
        Some((kind, title.into(), lines))
    }

    fn drawn_detail(&mut self, stop: Stop, window: &mut Window, cx: &mut Context<'_, Self>) -> Option<AnyElement> {
        let shown = self.shown.clone()?;
        let (kind, title, lines) = self.detail_of(&shown, stop)?;
        let has_text = self.text_of(stop).is_some();
        let was_there = std::mem::replace(&mut self.detail.has_text, has_text);
        if was_there && !has_text && self.detail.frame.contains_focused(window, cx) {
            // the button that may have had the keyboard is gone
            self.detail.title.focus(window, cx);
        }
        let tongue = self.source.as_ref().filter(|_| matches!(stop, Stop::Element(..)));
        let tongue = tongue.map_or(tongue::UNKNOWN, |source| source.tongue.clone());
        let head = div()
            .id("design-detail-title")
            .role(Role::Heading)
            .aria_level(2)
            .aria_label(title.clone())
            .test_support()
            .track_focus(&self.detail.title)
            .flex_none()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().transparent)
            .focus(|style| style.border_color(cx.theme().ring))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title);
        let to_text = has_text.then(|| {
            let button = Button::new("design-detail-to-text")
                .small()
                .label(words!("Graph.detailText"))
                .on_click(cx.listener(|view, _, _, cx| view.ask_for_text(cx)));
            let view = cx.entity();
            let press = move |_: Option<&accesskit::ActionData>, _: &mut Window, cx: &mut App| {
                view.update(cx, |view, cx| view.ask_for_text(cx));
            };
            div().flex().flex_none().child(Reached(button).on_a11y_action(accesskit::Action::Click, press).0)
        });
        let lines = lines.into_iter().enumerate().map(|(at, Line { words, tongue, is_heading })| {
            let line = div().id(("design-detail-line", at)).flex_none();
            let line = if is_heading {
                line.role(Role::Heading).aria_level(3).aria_label(words.clone()).pt_2().font_weight(FontWeight::MEDIUM)
            } else {
                line.role(Role::Label).aria_value(words.clone())
            };
            tongue::within(tongue, line.child(words))
        });
        let content = div()
            .id("design-detail-content")
            .track_scroll(&self.detail.scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(tongue::within(tongue, head))
            .children(to_text)
            .children(lines);
        let close = Button::new("design-detail-close")
            .ghost()
            .small()
            .icon(IconName::Close)
            .accessibility_label(words!("Graph.detailClose"))
            .on_click(cx.listener(|view, _, window, cx| {
                view.choose(None, cx);
                view.focus.focus(window, cx);
            }));
        let kind = div()
            .id("design-detail-kind")
            .role(Role::Label)
            .aria_value(kind.clone())
            .flex_1()
            .min_w_0()
            .text_color(cx.theme().muted_foreground)
            .child(kind);
        let bar = div().flex().flex_none().items_center().gap_2().pl_3().pr_1().py_1();
        let panel = div()
            .id("design-detail")
            .role(Role::Complementary)
            .aria_label(words!("Graph.detail"))
            .test_support()
            .key_context(DETAIL)
            .track_focus(&self.detail.frame)
            .on_action(cx.listener(|view, _: &BackToScreens, window, cx| view.focus.focus(window, cx)))
            .on_action(cx.listener(|view, _: &ScrollUp, _, cx| view.turn_detail(LINE, cx)))
            .on_action(cx.listener(|view, _: &ScrollDown, _, cx| view.turn_detail(-LINE, cx)))
            .flex_none()
            .h_full()
            .w(px(280.))
            .max_w(relative(0.5))
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(cx.theme().border)
            .text_sm()
            .child(bar.border_b_1().border_color(cx.theme().border).child(kind).child(close))
            .child(content);
        Some(tongue::within(tongue::own(), panel).into_any_element())
    }

    fn turn_detail(&self, by: Pixels, cx: &mut Context<'_, Self>) {
        let scroll = &self.detail.scroll;
        let (at, most) = (scroll.offset(), scroll.max_offset().y);
        scroll.set_offset(gpui_kit::point(at.x, (at.y + by).clamp(-most, px(0.))));
        cx.notify();
    }
}

/// What the tree says of an element.
struct Said {
    name: String,
    description: Vec<String>,
}

/// A line of the detail.
struct Line {
    words: SharedString,
    tongue: SharedString,
    is_heading: bool,
}

fn fact(name: &str, value: Option<&str>) -> String {
    value.map_or_else(|| name.to_owned(), |value| format!("{name}: {value}"))
}

/// What there is to say of an element besides its role and its name.
fn facts_of(element: &Element) -> Vec<(SharedString, Option<String>)> {
    let mut facts = Vec::new();
    match (&element.role, &element.native) {
        (_, Some(native)) => facts.push((words!("Design.native"), Some(native.clone()))),
        (None, None) => facts.push((words!("Design.noRole"), None)),
        (Some(_), None) => {}
    }
    match &element.look {
        Look::Select(value) => facts.push((words!("Design.value"), Some(value.clone()))),
        Look::Check { is_checked: true, .. } => facts.push((words!("Design.checked"), None)),
        _ => {}
    }
    facts.extend(element.facts.iter().map(|fact| match fact {
        Fact::Sends(event) => (words!("Design.sends"), Some(event.clone())),
        Fact::Disabled => (words!("Design.disabled"), None),
        Fact::DisabledWhen(when) => (words!("Design.disabledWhen"), Some(when.clone())),
        Fact::ShownWhen(when) => (words!("Design.shownWhen"), Some(when.clone())),
        Fact::FirstFocus => (words!("Design.firstFocus"), None),
        Fact::Tone(tone) => (words!("Design.tone"), Some(tone.clone())),
    }));
    facts
}

/// How much was found at something, in words.
fn drawn_flag(flag: &Flag, cx: &App) -> AnyElement {
    let color = match flag.level {
        Level::Error => cx.theme().danger,
        Level::Warning => cx.theme().warning,
        Level::Note => cx.theme().muted_foreground,
    };
    let drawn = div().flex_none().px_1().rounded(px(4.)).border_1().border_color(color);
    drawn.text_xs().text_color(cx.theme().foreground).child(flag.count.clone()).into_any_element()
}

/// The role AccessKit has for the one ui.yaml gives. A control with none is a group, which says no more than its name.
fn role_of(element: &Element) -> Role {
    let Some(role) = &element.role else {
        return match element.native.as_deref() {
            Some("date") => Role::DateInput,
            Some("month") => Role::MonthInput,
            Some("time") => Role::TimeInput,
            Some("datetime-local") => Role::DateTimeInput,
            Some("week") => Role::WeekInput,
            Some("color") => Role::ColorWell,
            Some("file") => Role::Button,
            Some("summary") => Role::DisclosureTriangle,
            _ => Role::Group,
        };
    };
    match &**role {
        "text" => Role::Label,
        "alert" => Role::Alert,
        "alertdialog" => Role::AlertDialog,
        "application" => Role::Application,
        "article" => Role::Article,
        "banner" => Role::Banner,
        "blockquote" => Role::Blockquote,
        "button" => Role::Button,
        "caption" => Role::Caption,
        "cell" => Role::Cell,
        "checkbox" => Role::CheckBox,
        "code" => Role::Code,
        "columnheader" => Role::ColumnHeader,
        "combobox" => Role::ComboBox,
        "complementary" => Role::Complementary,
        "contentinfo" => Role::ContentInfo,
        "definition" => Role::Definition,
        "dialog" => Role::Dialog,
        "document" => Role::Document,
        "feed" => Role::Feed,
        "figure" => Role::Figure,
        "form" => Role::Form,
        "grid" => Role::Grid,
        "gridcell" => Role::GridCell,
        "heading" => Role::Heading,
        "img" | "image" => Role::Image,
        "link" => Role::Link,
        "list" => Role::List,
        "listbox" => Role::ListBox,
        "listitem" => Role::ListItem,
        "log" => Role::Log,
        "main" => Role::Main,
        "marquee" => Role::Marquee,
        "math" => Role::Math,
        "menu" => Role::Menu,
        "menubar" => Role::MenuBar,
        "menuitem" => Role::MenuItem,
        "menuitemcheckbox" => Role::MenuItemCheckBox,
        "menuitemradio" => Role::MenuItemRadio,
        "meter" => Role::Meter,
        "navigation" => Role::Navigation,
        "note" => Role::Note,
        "option" => Role::ListBoxOption,
        "paragraph" => Role::Paragraph,
        "progressbar" => Role::ProgressIndicator,
        "radio" => Role::RadioButton,
        "radiogroup" => Role::RadioGroup,
        "region" => Role::Region,
        "row" => Role::Row,
        "rowgroup" => Role::RowGroup,
        "rowheader" => Role::RowHeader,
        "scrollbar" => Role::ScrollBar,
        "search" => Role::Search,
        "searchbox" => Role::SearchInput,
        "separator" => Role::Splitter,
        "slider" => Role::Slider,
        "spinbutton" => Role::SpinButton,
        "status" => Role::Status,
        "switch" => Role::Switch,
        "tab" => Role::Tab,
        "table" => Role::Table,
        "tablist" => Role::TabList,
        "tabpanel" => Role::TabPanel,
        "term" => Role::Term,
        "textbox" => Role::TextInput,
        "time" => Role::Time,
        "timer" => Role::Timer,
        "toolbar" => Role::Toolbar,
        "tooltip" => Role::Tooltip,
        "tree" => Role::Tree,
        "treegrid" => Role::TreeGrid,
        "treeitem" => Role::TreeItem,
        // a role this app does not know still has its name, and the detail says the role
        _ => Role::Group,
    }
}

impl Render for DesignView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if self.chosen.is_none() && self.detail.frame.contains_focused(window, cx) {
            // what it was the detail of is gone
            self.focus.focus(window, cx);
        }
        let view = div().size_full().flex().flex_col();
        let live = |id: &'static str, words: SharedString| LiveRegion::new(id, words).px_3().py_2().text_sm();
        let Some(shown) = self.shown.clone() else {
            // the keyboard has a place here too, before there is a screen
            let place = div().id("design").test_support().track_focus(&self.focus).flex_1();
            let note = self.note.clone().map(|words| live("design-note", words));
            return view.child(place.text_color(cx.theme().muted_foreground).children(note));
        };
        let over = |id, words| {
            tongue::within(tongue::own(), live(id, words).flex_none().border_b_1().border_color(cx.theme().border))
        };
        let note = self.note.clone().map(|words| over("design-note", words));
        let without = self.without.as_ref().map(|step| over("design-without", words!("Design.noScreen", step = step)));
        let stale = self.stale.as_ref().map(|stale| stale.drawn(self.confirmed, cx));
        let screens = self.drawn_screens(&shown, window, cx);
        let detail = self.chosen.and_then(|stop| self.drawn_detail(stop, window, cx));
        let both = div().flex().flex_1().min_h(px(0.)).child(screens).children(detail);
        view.children(note).children(stale).children(without).child(both)
    }
}
