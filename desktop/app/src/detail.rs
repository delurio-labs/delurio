//! What the graph view says beside the drawing of the step or the transition that is chosen: what the flow has for it,
//! what was found at it, and where it leads. It is read here and changed in the text.

use std::collections::BTreeMap;

use delurio_desktop_layout::{Kind, Transition};
use gpui_kit::{
    AnyElement, App, Context, Div, FocusHandle, FontWeight, InteractiveElement as _, IntoElement, KeyBinding,
    ParentElement as _, Pixels, Role, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, accesskit, actions,
    base::TestSupportExt as _,
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    div, px, relative,
};

use crate::{
    graph_view::{AtStep, GraphView},
    scene::{Flag, Part, Scene, taken_by},
    settings_window::Reached,
    tongue,
    words::words,
};

actions!(
    graph_detail,
    [
        /// Moves the keyboard back to the drawing.
        BackToGraph,
        /// Shows what is above in the detail.
        ScrollUp,
        /// Shows what is under it.
        ScrollDown,
    ]
);

const CONTEXT: &str = "GraphDetail";
/// How far one press of an arrow scrolls it.
const LINE: Pixels = px(40.);
/// What stands before the items in what is scrolled: the title, and the button to the text.
const BEFORE: usize = 2;
/// How many acts about a step are listed, and how many more at each press of the button for that.
const ACTS: usize = 100;

pub(crate) fn init(cx: &mut App) {
    let here = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("escape", BackToGraph, here),
        KeyBinding::new("up", ScrollUp, here),
        KeyBinding::new("down", ScrollDown, here),
    ]);
}

/// The keyboard's places in it, and how far it is scrolled.
pub(crate) struct Detail {
    frame: FocusHandle,
    title: FocusHandle,
    /// The number of the part it is of.
    of: Option<u64>,
    /// Whether it has the button to the text.
    has_text: bool,
    /// The buttons among the items in their order, each by what it is about: another may come before it.
    ways: Vec<(SharedString, FocusHandle)>,
    /// How many acts about the step are listed.
    acts: usize,
    /// The one that was last brought into view.
    shown: Option<usize>,
    scroll: ScrollHandle,
}

impl Detail {
    pub(crate) fn new(cx: &App) -> Self {
        Self {
            frame: cx.focus_handle(),
            title: cx.focus_handle(),
            of: None,
            has_text: false,
            ways: Vec::new(),
            acts: ACTS,
            shown: None,
            scroll: ScrollHandle::new(),
        }
    }

    /// What takes the keyboard in it: all of it, and its title.
    pub(crate) fn place(&self) -> (FocusHandle, FocusHandle) {
        (self.frame.clone(), self.title.clone())
    }

    pub(crate) fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.frame.contains_focused(window, cx)
    }

    /// Shows the part with this number. Another one is shown from its top, with the first of its acts.
    fn turn_to(&mut self, part: u64) -> bool {
        let is_other = self.of != Some(part);
        if is_other {
            self.of = Some(part);
            self.acts = ACTS;
            self.shown = None;
            self.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        }
        is_other
    }

    /// Has these buttons among the items, those of `is_other` than before all new. The keyboard goes to the title when
    /// the button it was on is gone.
    fn hold(&mut self, ways: Vec<SharedString>, is_other: bool, has_text: bool, window: &mut Window, cx: &mut App) {
        let mut before: BTreeMap<_, _> = std::mem::take(&mut self.ways).into_iter().collect();
        // the button to the text has the keyboard when nothing else in here does
        let has_other = self.title.is_focused(window) || before.values().any(|way| way.is_focused(window));
        let kept = |about: SharedString| {
            let way = before.remove(&about).filter(|_| !is_other);
            let was_on = way.as_ref().is_some_and(|way| way.is_focused(window));
            (was_on, (about, way.unwrap_or_else(|| cx.focus_handle().tab_stop(true))))
        };
        let was_on_way = has_other && !self.title.is_focused(window);
        let (stays, ways): (Vec<_>, Vec<_>) = ways.into_iter().map(kept).unzip();
        self.ways = ways;
        let is_way_gone = was_on_way && !stays.contains(&true);
        let was_there = std::mem::replace(&mut self.has_text, has_text);
        let is_text_gone = was_there && !has_text && !has_other && self.has_keyboard(window, cx);
        if is_way_gone || is_text_gone {
            self.title.focus(window, cx);
        }
    }

    fn turn(&self, by: Pixels) {
        let (at, most) = (self.scroll.offset(), self.scroll.max_offset().y);
        self.scroll.set_offset(gpui_kit::point(at.x, (at.y + by).clamp(-most, px(0.))));
    }
}

/// Something it says.
#[derive(Debug, PartialEq, Eq)]
enum Item {
    Heading(SharedString),
    Text(SharedString, Voice),
    /// A button to another part of the drawing. Its first line is what it is called; the others are smaller.
    Way(Vec<SharedString>, Part),
    /// A button that opens an act about the step, by its id.
    Act(SharedString, SharedString),
    /// A button that lists more of the acts.
    More(SharedString),
}

/// Whose words they are, which says the language they are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Voice {
    App,
    Flow,
    Checker,
}

/// What a part is called, and what is said of it.
#[derive(Debug, PartialEq, Eq)]
struct Said {
    kind: SharedString,
    title: SharedString,
    items: Vec<Item>,
}

fn fact(name: &str, value: &str) -> Item {
    Item::Text(format!("{name}: {value}").into(), Voice::App)
}

fn said_of_work(AtStep { who, done }: AtStep, acts: usize) -> Vec<Item> {
    let mut items: Vec<_> = who.into_iter().map(|words| Item::Text(words, Voice::App)).collect();
    if !done.is_empty() {
        items.push(Item::Heading(words!("Step.acts")));
        let left = done.len().saturating_sub(acts);
        items.extend(done.into_iter().take(acts).map(|(act, words)| Item::Act(words, act)));
        items.extend((left > 0).then(|| Item::More(words!("Resting.more", count = left.min(ACTS)))));
    }
    items
}

fn said_of(scene: &Scene, part: Part, flag: Option<&Flag>) -> Said {
    let flow = &scene.flow;
    let title_of = |id: &str| {
        let state = flow.states.iter().find(|state| state.id == id);
        state.map_or_else(|| id.to_owned(), |state| state.title.clone())
    };
    let event =
        |transition: &Transition| transition.event.clone().unwrap_or_else(|| words!("Graph.always").to_string());
    let called = |transition: &Transition| {
        let to = title_of(transition.target.as_deref().unwrap_or_default());
        words!("Graph.transition", event = event(transition), from = title_of(&transition.from), to = to)
    };
    let line_of = |at: usize| scene.graph.edges.iter().position(|edge| edge.transition == Some(at)).map(Part::Line);
    let found = |items: &mut Vec<Item>| {
        if let Some(flag) = flag {
            items.push(Item::Heading(words!("Graph.detailProblems")));
            items.extend(flag.found.iter().map(|words| Item::Text(words.clone(), Voice::Checker)));
        }
    };
    let mut items = Vec::new();

    let at = match part {
        Part::Box(at) => at,
        Part::Line(at) => {
            let Some(transition) = scene.graph.edges[at].transition.map(|at| &flow.transitions[at]) else {
                return Said { kind: SharedString::default(), title: SharedString::default(), items };
            };
            items.extend(transition.say.clone().map(|say| Item::Text(say.into(), Voice::Flow)));
            items.extend(transition.guard.as_ref().map(|guard| fact(&words!("Graph.detailGuard"), guard)));
            if !transition.effects.is_empty() {
                items.push(fact(&words!("Graph.detailEffects"), &transition.effects.join(", ")));
            }
            found(&mut items);
            let edge = &scene.graph.edges[at];
            items.push(Item::Way(vec![title_of(&transition.from).into()], Part::Box(edge.from)));
            if edge.to != edge.from {
                let target = title_of(transition.target.as_deref().unwrap_or_default());
                items.push(Item::Way(vec![target.into()], Part::Box(edge.to)));
            }
            return Said { kind: words!("Graph.detailTransition"), title: called(transition), items };
        }
    };
    match scene.graph.nodes[at].kind {
        Kind::Start => Said { kind: SharedString::default(), title: SharedString::default(), items },
        Kind::Missing(first) => {
            let target = flow.transitions[first].target.clone();
            items.push(Item::Text(words!("Graph.detailMissing"), Voice::App));
            items.push(Item::Heading(words!("Graph.detailTransitionsTo")));
            for (at, transition) in flow.transitions.iter().enumerate().filter(|(_, t)| t.target == target) {
                items.extend(line_of(at).map(|line| Item::Way(vec![called(transition)], line)));
            }
            Said { kind: words!("Graph.missing"), title: target.unwrap_or_default().into(), items }
        }
        Kind::State(at) => {
            let state = &flow.states[at];
            items.extend(state.description.clone().map(|words| Item::Text(words.into(), Voice::Flow)));
            items.extend(match state.by.as_deref() {
                Some(by) => Some(fact(&words!("Graph.detailBy"), &taken_by(by))),
                None => (!state.ends).then(|| Item::Text(words!("Graph.detailByApp"), Voice::App)),
            });
            items.extend(state.invokes.as_ref().map(|what| fact(&words!("Graph.detailInvokes"), what)));
            let is_first = flow.initial.as_ref() == Some(&state.id);
            items.extend(is_first.then(|| Item::Text(words!("Graph.detailInitial"), Voice::App)));
            items.extend(state.ends.then(|| Item::Text(words!("Graph.detailFinal"), Voice::App)));
            items.extend(state.goal.then(|| Item::Text(words!("Graph.detailGoal"), Voice::App)));
            found(&mut items);

            let mut ways = Vec::new();
            for (at, transition) in flow.transitions.iter().enumerate().filter(|(_, t)| t.from == state.id) {
                let mut lines = vec![match &transition.target {
                    Some(target) => format!("{} → {}", event(transition), title_of(target)).into(),
                    None => event(transition).into(),
                }];
                lines.extend(transition.guard.clone().map(Into::into));
                if !transition.effects.is_empty() {
                    lines.push(transition.effects.join(", ").into());
                }
                lines.extend(transition.say.clone().map(Into::into));
                ways.push(match line_of(at) {
                    Some(line) => Item::Way(lines, line),
                    // one that goes nowhere is not drawn
                    None => Item::Text(lines.join(", ").into(), Voice::Flow),
                });
            }
            items.push(Item::Heading(words!("Graph.detailTransitions")));
            if ways.is_empty() {
                items.push(Item::Text(words!("Graph.detailNoTransitions"), Voice::App));
            }
            items.extend(ways);
            Said { kind: words!("Graph.detailState", id = state.id), title: state.title.clone().into(), items }
        }
    }
}

/// Where the buttons are among the items, and what each is about, which tells it from the others as items come and go.
fn ways_in(items: &[Item]) -> (Vec<usize>, Vec<SharedString>) {
    let mut nth = 0;
    let about = |(at, item): (usize, &Item)| match item {
        Item::Way(..) => {
            nth += 1;
            Some((at, format!("way {nth}").into()))
        }
        Item::Act(_, act) => Some((at, format!("act {act}").into())),
        Item::More(_) => Some((at, "more".into())),
        Item::Heading(_) | Item::Text(..) => None,
    };
    items.iter().enumerate().filter_map(about).unzip()
}

impl GraphView {
    /// The detail of a part.
    pub(crate) fn drawn_detail(
        &mut self,
        scene: &Scene,
        part: Part,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let number_of = |part| scene.named.iter().find(|named| named.part == part).map(|named| named.number);
        // every part that can be chosen is named
        let Some(number) = number_of(part) else { return div().into_any_element() };
        let mut said = said_of(scene, part, self.flag_of(part));
        let is_other = self.detail_mut().turn_to(number);
        if let Some(work) = self.work_at(part) {
            // who is at the step goes before what the flow has for it
            let acts = self.detail_mut().acts;
            said.items.splice(..0, said_of_work(work, acts));
        }
        let (flow_tongue, can_show_text) = (self.tongue(), self.has_text() && scene.text_place_of(part).is_some());
        let detail = self.detail_mut();
        let (ways, abouts) = ways_in(&said.items);
        detail.hold(abouts, is_other, can_show_text, window, cx);
        // the button the keyboard came to is brought into view
        let now = ways.iter().zip(&detail.ways).find(|(_, (_, way))| way.is_focused(window)).map(|(at, _)| *at);
        if detail.shown != now {
            detail.shown = now;
            if let Some(at) = now {
                detail.scroll.scroll_to_item(BEFORE + at);
            }
        }

        let mut next_way = detail.ways.iter();
        let items: Vec<_> = said
            .items
            .into_iter()
            .enumerate()
            .map(|(at, item)| {
                let way = match &item {
                    Item::Way(..) | Item::Act(..) | Item::More(_) => next_way.next(),
                    Item::Heading(_) | Item::Text(..) => None,
                };
                let to = if let Item::Way(_, to) = &item { number_of(*to) } else { None };
                Self::drawn_item(at, item, way, to, &flow_tongue, cx)
            })
            .collect();

        let title = div()
            .id("graph-detail-title")
            .role(Role::Heading)
            .aria_level(2)
            .aria_label(said.title.clone())
            .test_support()
            .track_focus(&detail.title)
            .flex_none()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().transparent)
            .focus(|style| style.border_color(cx.theme().ring))
            .font_weight(FontWeight::SEMIBOLD)
            .child(said.title);
        let to_text = can_show_text.then(|| {
            let button = Button::new("graph-detail-to-text")
                .small()
                .label(words!("Graph.detailText"))
                .on_click(cx.listener(move |view, _, _, cx| view.ask_for_text(number, cx)));
            let view = cx.entity();
            let press = move |_: Option<&accesskit::ActionData>, _: &mut Window, cx: &mut App| {
                view.update(cx, |view, cx| view.ask_for_text(number, cx));
            };
            Reached(button).on_a11y_action(accesskit::Action::Click, press).0
        });
        let content = div()
            .id("graph-detail-content")
            .track_scroll(&detail.scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(tongue::within(flow_tongue.clone(), title))
            // a place of its own, so that the items after it are where they are counted
            .child(div().flex().flex_none().children(to_text))
            .children(items);
        let panel = div()
            .id("graph-detail")
            .role(Role::Complementary)
            .aria_label(words!("Graph.detail"))
            .test_support()
            .key_context(CONTEXT)
            .track_focus(&detail.frame)
            .on_action(cx.listener(|view, _: &BackToGraph, window, cx| view.back_to_graph(window, cx)))
            .on_action(cx.listener(|view, _: &ScrollUp, _, cx| {
                view.detail_mut().turn(LINE);
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &ScrollDown, _, cx| {
                view.detail_mut().turn(-LINE);
                cx.notify();
            }))
            .flex_none()
            .h_full()
            .w(px(280.))
            .max_w(relative(0.5))
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(cx.theme().border)
            .text_sm()
            .child(Self::drawn_head(said.kind, cx))
            .child(content);
        tongue::within(tongue::own(), panel).into_any_element()
    }
    fn drawn_item(
        at: usize,
        item: Item,
        way: Option<&(SharedString, FocusHandle)>,
        to: Option<u64>,
        flow_tongue: &SharedString,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        match item {
            Item::Heading(words) => div()
                .id(("graph-detail-heading", at))
                .role(Role::Heading)
                .aria_level(3)
                .aria_label(words.clone())
                .flex_none()
                .pt_2()
                .font_weight(FontWeight::MEDIUM)
                .child(words)
                .into_any_element(),
            Item::Text(words, voice) => {
                let text = div().id(("graph-detail-text", at)).role(Role::Label).aria_value(words.clone());
                let language = match voice {
                    Voice::App => tongue::own(),
                    Voice::Flow => flow_tongue.clone(),
                    Voice::Checker => tongue::CHECKER,
                };
                tongue::within(language, text.flex_none().child(words)).into_any_element()
            }
            Item::Way(lines, _) => {
                let (Some(way), Some(to)) = (way, to) else { return div().into_any_element() };
                let name = lines.join(", ");
                let mut lines = lines.into_iter();
                let button = Self::drawn_button(name.into(), way, move |view, cx| view.choose_number(to, cx), cx)
                    .children(lines.next())
                    .children(lines.map(|line| div().text_xs().text_color(cx.theme().muted_foreground).child(line)));
                tongue::within(flow_tongue.clone(), button).into_any_element()
            }
            Item::Act(words, act) => {
                let Some(way) = way else { return div().into_any_element() };
                let open = move |_: &mut Self, cx: &mut Context<'_, Self>| Self::open_act(act.clone(), cx);
                let button = Self::drawn_button(words.clone(), way, open, cx).child(words);
                tongue::within(tongue::own(), button).into_any_element()
            }
            Item::More(words) => {
                let Some(way) = way else { return div().into_any_element() };
                let more = |view: &mut Self, cx: &mut Context<'_, Self>| {
                    view.detail_mut().acts += ACTS;
                    cx.notify();
                };
                let button = Self::drawn_button(words.clone(), way, more, cx).child(words);
                tongue::within(tongue::own(), button).into_any_element()
            }
        }
    }

    /// A button among the items.
    fn drawn_button(
        name: SharedString,
        (about, way): &(SharedString, FocusHandle),
        press: impl Fn(&mut Self, &mut Context<'_, Self>) + Clone + 'static,
        cx: &Context<'_, Self>,
    ) -> Stateful<Div> {
        let (again, view) = (press.clone(), cx.entity());
        div()
            .id(SharedString::from(format!("graph-detail {about}")))
            .role(Role::Button)
            .aria_label(name)
            .track_focus(way)
            .flex_none()
            .px_2()
            .py_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .cursor_pointer()
            .hover(|style| style.bg(cx.theme().accent))
            .focus(|style| style.border_color(cx.theme().ring).bg(cx.theme().accent))
            .on_click(cx.listener(move |view, _, _, cx| press(view, cx)))
            // GPUI would click where it was drawn, and out of sight that is on nothing
            .on_a11y_action(accesskit::Action::Click, move |_, _, cx| view.update(cx, |view, cx| again(view, cx)))
    }

    /// The row over what is scrolled: what kind of part it is, and the button that closes the detail.
    fn drawn_head(kind: SharedString, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .pl_3()
            .pr_1()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .id("graph-detail-kind")
                    .role(Role::Label)
                    .aria_value(kind.clone())
                    .flex_1()
                    .min_w_0()
                    .text_color(cx.theme().muted_foreground)
                    .child(kind),
            )
            .child(
                Button::new("graph-detail-close")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .accessibility_label(words!("Graph.detailClose"))
                    .on_click(cx.listener(|view, _, window, cx| view.close_detail(window, cx))),
            )
    }
}
