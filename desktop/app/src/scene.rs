//! What the graph view draws: a flow's boxes and lines at their places, with the words on them. It is painted, not
//! made of an element a box: three hundred elements take a frame several times as long. Only what is in view is
//! painted, from far away without its words, and a second time, small, as the map in the corner.

use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::Arc,
};

use delurio_desktop_layout::{Flow, Graph, Kind, Layout, Point, Rect, State, Transition};
use delurio_desktop_source::replay::StepResult;
use gpui_kit::{
    App, Background, BorderStyle, Bounds, ContentMask, FontWeight, Hsla, PathBuilder, Pixels, SharedString, TextAlign,
    TextRun, Window, component::ActiveTheme as _, fill, font, point, px, quad, size, transparent_black,
};

use similar::{Algorithm, DiffOp};

use crate::{
    spans::{Element, Spans},
    viewport::{Size, Viewport, around, meet},
    words::words,
};

/// Under this scale a box says its title alone, larger than it is drawn from near.
const OVERVIEW: f64 = 0.5;
/// Under this one no word could be read, and none is drawn.
const WORDLESS: f64 = 0.33;
/// How near a line the pointer is on it, on screen.
const NEAR_LINE: f64 = 6.;
/// The least the frame on the map is across and down.
const MAP_FRAME: f64 = 8.;
/// The size of the words that say what was found at a part.
const FLAG: f64 = 10.;
/// How much is left of what the chosen step has nothing to do with.
const DIMMED: f32 = 0.3;

/// Something of the drawing that can be chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Part {
    /// A box, by its index in the graph.
    Box(usize),
    /// A line, by its index in the graph.
    Line(usize),
}

/// What the accessibility tree says of a part.
pub(crate) struct Named {
    pub(crate) part: Part,
    /// Its id, in the graph.
    pub(crate) key: String,
    /// What it keeps when the flow changes, its own id too: see [`Scene::follow`].
    pub(crate) number: u64,
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    /// Where it is in the drawing. Of a line it is where its words are.
    pub(crate) place: Rect,
}

/// How much something that was found matters. The first matters most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    Error,
    Warning,
    Note,
}

/// What was found at a part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Flag {
    /// The gravest of it.
    pub(crate) level: Level,
    /// How much of what: "2 errors, 1 warning".
    pub(crate) count: SharedString,
    /// Each finding, in full.
    pub(crate) found: Vec<SharedString>,
}

impl Flag {
    pub(crate) fn of(mut found: Vec<(Level, SharedString)>) -> Option<Self> {
        found.sort_by_key(|(level, _)| *level);
        let count = |of: Level| found.iter().filter(|(level, _)| *level == of).count();
        let (errors, warnings, notes) = (count(Level::Error), count(Level::Warning), count(Level::Note));
        let said = [
            (errors > 0).then(|| words!("Graph.errors", count = errors)),
            (warnings > 0).then(|| words!("Graph.warnings", count = warnings)),
            (notes > 0).then(|| words!("Graph.notes", count = notes)),
        ];
        Some(Self {
            level: found.first()?.0,
            count: said.into_iter().flatten().collect::<Vec<_>>().join(", ").into(),
            found: found.into_iter().map(|(_, words)| words).collect(),
        })
    }
}

/// The words on a box.
struct Written {
    title: SharedString,
    id: SharedString,
    /// Who takes the step.
    by: Option<SharedString>,
}

/// A flow with its places.
pub(crate) struct Scene {
    pub(crate) flow: Flow,
    pub(crate) graph: Arc<Graph>,
    layout: Arc<Layout>,
    /// The words on each box.
    written: Vec<Written>,
    /// The words on each line, and whether a person takes it.
    labels: Vec<(SharedString, bool)>,
    /// All that each line covers.
    reaches: Vec<Rect>,
    /// The boxes and lines as they are read: each step, then what leads on from it.
    pub(crate) named: Vec<Named>,
    /// The number of the next part that comes in.
    next: u64,
    /// Where each is in the flow's text.
    spans: Spans,
}

/// What a replay found at the steps of a flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Results {
    pub(crate) steps: BTreeMap<String, StepResult>,
    /// The time it was made, in words.
    pub(crate) at: SharedString,
}

impl Results {
    fn of(&self, step: &str) -> StepResult {
        self.steps.get(step).copied().unwrap_or(StepResult::NotReached)
    }

    /// A step's name with its result.
    pub(crate) fn said(&self, step: &str, name: &str) -> SharedString {
        match self.of(step) {
            StepResult::Matched => words!("Step.matched", step = name, at = self.at),
            StepResult::Differs => words!("Step.differs", step = name, at = self.at),
            StepResult::NotReached => words!("Step.notReached", step = name, at = self.at),
        }
    }

    /// The result alone, as the end of that name.
    fn words(&self, step: &str) -> SharedString {
        self.said(step, "").trim_start_matches(['.', ' ']).to_owned().into()
    }
}

/// How a scene is seen.
pub(crate) struct Look<'a> {
    pub(crate) viewport: Viewport,
    pub(crate) chosen: Option<Part>,
    /// Where the keyboard is.
    pub(crate) keyboard: Option<Part>,
    /// What goes on at a step, by its id.
    pub(crate) marks: &'a BTreeMap<String, SharedString>,
    pub(crate) flags: &'a BTreeMap<Part, Flag>,
    /// What a replay found at each step.
    pub(crate) results: Option<&'a Results>,
}

impl Scene {
    pub(crate) fn new(flow: Flow, graph: Arc<Graph>, layout: Arc<Layout>, spans: Spans) -> Self {
        let written = graph.nodes.iter().map(|node| written_on(&flow, node.kind)).collect();
        let labels = graph.edges.iter().map(|edge| {
            let is_a_person_s = edge.transition.is_some_and(|at| is_by_a_person(&flow, &flow.transitions[at]));
            (edge.label.as_ref().map_or_else(SharedString::default, |label| one_line(&label.text)), is_a_person_s)
        });
        let labels = labels.collect();
        let reaches = layout.edges.iter().map(|route| {
            let points = route.points.iter().map(|at| Rect { x: at.x, y: at.y, width: 0., height: 0. });
            around(points.chain(route.label)).unwrap_or_default()
        });
        let reaches = reaches.collect();
        let mut named = named(&flow, &graph, &layout);
        let mut next = 0;
        for named in &mut named {
            named.number = next;
            next += 1;
        }
        Self { flow, graph, layout, written, labels, reaches, named, next, spans }
    }

    /// Has each part keep the number it has in the scene before this one. A state or an event with another name in the
    /// place of the old one is the same, renamed: whoever reads the tree hears a change to it, not of one that goes
    /// and another that comes. Of another flow every one is new.
    pub(crate) fn follow(&mut self, before: &Self, is_same_flow: bool) {
        let states = renamed(&ids(&before.flow), &ids(&self.flow));
        let mut was: HashMap<String, String> = HashMap::new();
        for (now, then) in &states {
            was.insert((*now).to_owned(), (*then).to_owned());
            for (event, then_event) in renamed(&events(&before.flow, then), &events(&self.flow, now)) {
                was.insert(format!("{now}|{event}"), format!("{then}|{then_event}"));
            }
        }
        let is_box = |part| matches!(part, Part::Box(_));
        let known: HashMap<_, _> = before
            .named
            .iter()
            .filter(|_| is_same_flow)
            .map(|named| ((is_box(named.part), &*named.key), named.number))
            .collect();
        let mut next = before.next;
        for named in &mut self.named {
            let then = match named.part {
                // the number of the alternative comes last
                Part::Line(_) => {
                    named.key.rsplit_once('|').and_then(|(event, which)| Some(format!("{}|{which}", was.get(event)?)))
                }
                // what stands for a state that is not there is named by who asks for it
                Part::Box(_) => Some(was.get(&named.key).unwrap_or(&named.key).clone()),
            };
            named.number =
                then.and_then(|then| known.get(&(is_box(named.part), &*then)).copied()).unwrap_or_else(|| {
                    next += 1;
                    next - 1
                });
        }
        self.next = next;
    }

    /// Where a part is in the flow's text, when the server gave that.
    pub(crate) fn text_place_of(&self, part: Part) -> Option<&lsp_types::Location> {
        match part {
            Part::Box(at) => match self.graph.nodes[at].kind {
                Kind::State(at) => self.flow.states[at].place.as_ref(),
                Kind::Missing(at) => self.flow.transitions[at].place.as_ref(),
                Kind::Start => None,
            },
            Part::Line(at) => self.flow.transitions[self.graph.edges[at].transition?].place.as_ref(),
        }
    }

    /// The box of a step, by its id.
    pub(crate) fn box_of(&self, step: &str) -> Option<Part> {
        self.graph.nodes.iter().position(|node| self.step(node.kind) == Some(step)).map(Part::Box)
    }

    /// The part a place of the flow's text is of: a transition, or the step around it.
    pub(crate) fn part_at(&self, place: lsp_types::Position) -> Option<Part> {
        match self.spans.at(place)? {
            Element::State(at) => self.box_of(&self.flow.states[at].id),
            Element::Transition(at) => {
                let line = self.graph.edges.iter().position(|edge| edge.transition == Some(at));
                line.map(Part::Line).or_else(|| self.box_of(&self.flow.transitions[at].from))
            }
        }
    }

    /// The place of the whole drawing.
    pub(crate) fn whole(&self) -> Rect {
        Rect { x: 0., y: 0., width: self.layout.width, height: self.layout.height }
    }

    /// Where a person begins to read it: the middle of the start's top, or of the first box's.
    pub(crate) fn start(&self) -> Point {
        let first = self.layout.nodes.first();
        first.map_or_else(Point::default, |first| Point { x: first.x + first.width / 2., y: first.y })
    }

    /// Where these steps are, all of them together.
    pub(crate) fn place_of(&self, steps: &[&str]) -> Option<Rect> {
        let places = self.graph.nodes.iter().zip(&self.layout.nodes);
        around(places.filter(|(node, _)| self.step(node.kind).is_some_and(|id| steps.contains(&id))).map(|(_, at)| *at))
    }

    /// The id of the step that a box is.
    fn step(&self, kind: Kind) -> Option<&str> {
        match kind {
            Kind::State(at) => Some(&self.flow.states[at].id),
            Kind::Start | Kind::Missing(_) => None,
        }
    }

    /// The id of the step that a part is.
    pub(crate) fn step_of(&self, part: Part) -> Option<&str> {
        match part {
            Part::Box(at) => self.step(self.graph.nodes[at].kind),
            Part::Line(_) => None,
        }
    }

    /// What is at a point of the drawing, seen at this scale. A box is above the words of a line, and those above the
    /// lines.
    pub(crate) fn at(&self, at: Point, scale: f64) -> Option<Part> {
        let holds = |place: &Rect| {
            (place.x..=place.x + place.width).contains(&at.x) && (place.y..=place.y + place.height).contains(&at.y)
        };
        let boxes = self.graph.nodes.iter().zip(&self.layout.nodes);
        if let Some(found) = boxes.enumerate().find(|(_, (node, place))| node.kind != Kind::Start && holds(place)) {
            return Some(Part::Box(found.0));
        }
        // the line from the start stands for no transition
        let lines =
            || self.layout.edges.iter().enumerate().filter(|(at, _)| self.graph.edges[*at].transition.is_some());
        if let Some((found, _)) = lines().find(|(_, route)| route.label.as_ref().is_some_and(holds)) {
            return Some(Part::Line(found));
        }
        let near = NEAR_LINE / scale;
        let distance =
            |points: &[Point]| points.windows(2).map(|ends| away(at, ends[0], ends[1])).fold(f64::MAX, f64::min);
        let nearest = lines().map(|(line, route)| (line, distance(&route.points))).min_by(|a, b| a.1.total_cmp(&b.1));
        nearest.filter(|(_, away)| *away <= near).map(|(line, _)| Part::Line(line))
    }

    /// Whether a part has to do with the chosen one: it is that, leads from or to it, or is at an end of it.
    fn is_near(&self, part: Part, chosen: Part) -> bool {
        let is_end = |line: usize, of: usize| self.graph.edges[line].from == of || self.graph.edges[line].to == of;
        match (part, chosen) {
            (Part::Box(at), Part::Box(chosen)) => {
                at == chosen || (0..self.graph.edges.len()).any(|line| is_end(line, at) && is_end(line, chosen))
            }
            (Part::Line(line), Part::Box(of)) | (Part::Box(of), Part::Line(line)) => is_end(line, of),
            (Part::Line(at), Part::Line(chosen)) => at == chosen,
        }
    }

    /// Paints what is in view of it.
    pub(crate) fn paint(&self, look: &Look<'_>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let brush = Brush { at: bounds.origin, viewport: look.viewport };
        let seen = look.viewport.seen(size_of(bounds));
        let opacity = |part| if look.chosen.is_none_or(|chosen| self.is_near(part, chosen)) { 1. } else { DIMMED };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            // of one layer the boxes and lines come first, in this order, then the arrows, then the words
            window.paint_layer(|window| {
                let lines = || (0..self.reaches.len()).filter(|line| meet(self.reaches[*line], seen));
                for at in lines() {
                    let part = Part::Line(at);
                    let route = &self.layout.edges[at];
                    let is_chosen = look.chosen == Some(part);
                    let colour = if is_chosen { cx.theme().primary } else { cx.theme().muted_foreground };
                    brush.line(&route.points, colour.opacity(opacity(part)), if is_chosen { 2. } else { 1.25 }, window);
                }
                for at in lines() {
                    if let Some(label) = self.layout.edges[at].label {
                        self.paint_label(at, label, look, opacity(Part::Line(at)), &brush, window, cx);
                    }
                }
                // the words of a mark hang under its box
                let around = |place: &Rect| Rect { y: place.y - 24., height: place.height + 48., ..*place };
                for (at, place) in self.layout.nodes.iter().enumerate().filter(|(_, at)| meet(around(at), seen)) {
                    self.paint_box(at, *place, look, opacity(Part::Box(at)), &brush, window, cx);
                }
            });
        });
    }

    #[expect(clippy::too_many_arguments, reason = "a painter is given the window, the app and what it paints with")]
    fn paint_label(
        &self,
        at: usize,
        place: Rect,
        look: &Look<'_>,
        opacity: f32,
        brush: &Brush,
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = cx.theme();
        let (part, scale) = (Part::Line(at), look.viewport.scale);
        let is_chosen = look.chosen == Some(part);
        let (ground, text) = (theme.background.opacity(opacity), theme.foreground.opacity(opacity));
        let border = if is_chosen { theme.primary } else { theme.border }.opacity(opacity);
        if look.keyboard == Some(part) {
            brush.ring(place, theme.ring, window);
        }
        if scale < OVERVIEW {
            if let Some(flag) = look.flags.get(&part) {
                brush.dot(flag, Point { x: place.x + place.width / 2., y: place.y + place.height / 2. }, window, cx);
            }
            return;
        }
        brush.block(place, 4., ground, (1., border), BorderStyle::Solid, window);
        let (words, is_a_person_s) = &self.labels[at];
        let mut middle = Point { x: place.x + place.width / 2., y: place.y + place.height / 2. };
        if *is_a_person_s {
            // a head over shoulders, before the words
            let (x, y) = (place.x + 10., middle.y);
            brush.block(
                Rect { x: x - 2., y: y - 5., width: 4., height: 4. },
                2.,
                text,
                NONE,
                BorderStyle::Solid,
                window,
            );
            brush.block(Rect { x: x - 3.5, y, width: 7., height: 4.5 }, 2., text, NONE, BorderStyle::Solid, window);
            middle.x += 8.;
        }
        brush.write(words, &Hand { size: 11., colour: text, ..Hand::default() }, middle, window, cx);
        if let Some(flag) = look.flags.get(&part) {
            brush.flag(flag, Point { x: place.x + place.width - 4., y: place.y - 11. }, window, cx);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "a painter is given the window, the app and what it paints with")]
    fn paint_box(
        &self,
        at: usize,
        place: Rect,
        look: &Look<'_>,
        opacity: f32,
        brush: &Brush,
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = cx.theme();
        let (part, scale) = (Part::Box(at), look.viewport.scale);
        let (ground, text) = (theme.popover.opacity(opacity), theme.foreground.opacity(opacity));
        let faint = theme.muted_foreground.opacity(opacity);
        let accent = theme.primary.opacity(opacity);
        let kind = self.graph.nodes[at].kind;
        let (mut style, mut border) = (BorderStyle::Solid, (1.25, theme.foreground.opacity(0.5 * opacity)));
        let state = match kind {
            Kind::Start => return brush.block(place, 7., text, NONE, style, window),
            Kind::State(at) => Some(&self.flow.states[at]),
            Kind::Missing(_) => None,
        };
        if state.is_none_or(is_the_app_s) {
            style = BorderStyle::Dashed;
        }
        if state.is_none() {
            border = (1.5, theme.danger.opacity(opacity));
        }
        let flag = look.flags.get(&part);
        if let Some(flag) = flag.filter(|flag| flag.level != Level::Note) {
            border = (1.5, flag_colour(flag.level, cx).opacity(opacity));
        }
        if look.chosen == Some(part) {
            border = (2., accent);
        }
        let mark = state.and_then(|state| look.marks.get(&state.id));
        let marked = theme.primary;
        if mark.is_some() {
            let out = grown(place, 5.);
            brush.block(out, 12., marked.opacity(0.18), (3., marked), BorderStyle::Solid, window);
        }
        brush.block(place, 8., ground, border, style, window);
        if state.is_some_and(|state| state.ends) {
            brush.block(grown(place, -3.), 6., transparent_black(), (1., border.1), BorderStyle::Solid, window);
        }
        if look.keyboard == Some(part) {
            brush.ring(if mark.is_some() { grown(place, 6.) } else { place }, theme.ring, window);
        }
        if let Some(flag) = flag.filter(|_| scale < OVERVIEW) {
            brush.dot(flag, Point { x: place.x + place.width, y: place.y }, window, cx);
        }
        if scale < WORDLESS {
            return;
        }

        let (middle, written) = (place.x + place.width / 2., &self.written[at]);
        let most = place.width - 12.;
        let title = Hand { size: 13., colour: text, is_strong: true, most, ..Hand::default() };
        if scale < OVERVIEW {
            let at = Point { x: middle, y: place.y + place.height / 2. };
            return brush.write(&written.title, &Hand { size: 15., ..title }, at, window, cx);
        }
        brush.write(&written.title, &title, Point { x: middle, y: place.y + 23. }, window, cx);
        let colour = if state.is_none() { theme_danger(cx).opacity(opacity) } else { faint };
        let id = Hand { size: 11., colour, is_code: state.is_some(), most, ..Hand::default() };
        brush.write(&written.id, &id, Point { x: middle, y: place.y + 41. }, window, cx);
        if let Some(by) = &written.by {
            let hand = Hand { size: 10., colour: text, ..Hand::default() };
            let chip = Point { x: place.x + 10., y: place.y - 8. };
            brush.chip(by, &hand, chip, (cx.theme().background.opacity(opacity), border.1), window, cx);
        }
        if let Some(flag) = flag {
            // it ends where the box does: the other corner says who takes the step
            let width = brush.width_of(&flag.count, window, cx);
            let corner = Point { x: place.x + place.width - width + 8., y: place.y - 8. };
            brush.flag(flag, corner, window, cx);
        }
        if let Some(mark) = mark {
            let hand = Hand { size: 11., colour: cx.theme().primary_foreground, ..Hand::default() };
            let chip = Point { x: place.x + 4., y: place.y + place.height - 4. };
            brush.chip(mark, &hand, chip, (marked, marked), window, cx);
        }
        if let Some((results, state)) = look.results.zip(state) {
            // in words on the drawing's own ground, with no frame round the step: nothing like an agent's mark, and under it
            let words = results.words(&state.id);
            let mut hand = Hand { size: 11., colour: cx.theme().foreground, ..Hand::default() };
            // no wider than leaves the step beside it its own
            let (line, _) = brush.shaped(&words, &hand, window, cx);
            let wide = f64::from(f32::from(line.width)) / brush.viewport.scale;
            hand.size *= ((place.width + 4.) / wide.max(1.)).min(1.);
            let under = if mark.is_some() { 16. } else { -4. };
            let chip = Point { x: place.x + 4., y: place.y + place.height + under };
            let border = match results.of(&state.id) {
                StepResult::Differs => cx.theme().danger,
                StepResult::Matched => cx.theme().success,
                StepResult::NotReached => cx.theme().muted_foreground,
            };
            brush.chip(&words, &hand, chip, (cx.theme().background, border), window, cx);
        }
    }

    /// Paints the whole of it small, without a word, and round the part in view a frame.
    pub(crate) fn paint_small(
        &self,
        look: &Look<'_>,
        frame: Option<Rect>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &App,
    ) {
        let theme = cx.theme();
        let &Look { viewport, marks, flags, .. } = look;
        let brush = Brush { at: bounds.origin, viewport };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_layer(|window| {
                for route in &self.layout.edges {
                    brush.line(&route.points, theme.muted_foreground.opacity(0.5), 0., window);
                }
                for (at, (node, place)) in self.graph.nodes.iter().zip(&self.layout.nodes).enumerate() {
                    let is_marked = self.step(node.kind).is_some_and(|id| marks.contains_key(id));
                    let least = 2. / viewport.scale;
                    let place = Rect { width: place.width.max(least), height: place.height.max(least), ..*place };
                    // a marked one is larger too, for whom the colour says nothing
                    let larger = grown(place, 3. / viewport.scale);
                    let (place, colour) = match (is_marked, flags.get(&Part::Box(at)), node.kind) {
                        (true, ..) => (larger, theme.primary),
                        (false, Some(flag), _) if flag.level != Level::Note => (larger, flag_colour(flag.level, cx)),
                        (false, _, Kind::Missing(_)) => (place, theme.danger),
                        (false, ..) => (place, theme.muted_foreground),
                    };
                    window.paint_quad(fill(brush.bounds(place), colour));
                }
                for (part, flag) in flags.iter().filter(|(_, flag)| flag.level != Level::Note) {
                    // that of a step is in its box
                    let Part::Line(at) = part else { continue };
                    let Some(label) = self.layout.edges[*at].label else { continue };
                    let least = 5. / viewport.scale;
                    let (x, y) = (label.x + label.width / 2. - least / 2., label.y + label.height / 2. - least / 2.);
                    let place = Rect { x, y, width: least, height: least };
                    window.paint_quad(fill(brush.bounds(place), flag_colour(flag.level, cx)));
                }
                if let Some(frame) = frame {
                    let within = Rect { x: 0., y: 0., width: bounds_width(bounds), height: bounds_height(bounds) };
                    // of a long flow the part in view is a speck, which no one would find
                    let part = cut(viewport.rect(frame), within);
                    let aside = |length: f64| (MAP_FRAME - length).max(0.) / 2.;
                    let (across, down) = (aside(part.width), aside(part.height));
                    let part = Rect {
                        x: part.x - across,
                        y: part.y - down,
                        width: part.width + across * 2.,
                        height: part.height + down * 2.,
                    };
                    let part = Bounds::new(
                        bounds.origin + point(px_of(part.x), px_of(part.y)),
                        size(px_of(part.width), px_of(part.height)),
                    );
                    let line = theme.primary;
                    window.paint_quad(quad(part, px(2.), line.opacity(0.12), px(1.5), line, BorderStyle::Solid));
                }
            });
        });
    }
}

fn flag_colour(level: Level, cx: &App) -> Hsla {
    match level {
        Level::Error => cx.theme().danger,
        Level::Warning => cx.theme().warning,
        Level::Note => cx.theme().muted_foreground,
    }
}

fn theme_danger(cx: &App) -> Hsla {
    cx.theme().danger
}

/// No border.
const NONE: (f64, Hsla) = (0., Hsla { h: 0., s: 0., l: 0., a: 0. });

/// Puts what has its place in the drawing on the screen.
struct Brush {
    at: gpui_kit::Point<Pixels>,
    viewport: Viewport,
}

/// How words are written: sizes in the drawing's units.
struct Hand {
    size: f64,
    colour: Hsla,
    is_strong: bool,
    /// In the font of code.
    is_code: bool,
    /// How wide they may be. What is over it is not drawn.
    most: f64,
}

impl Default for Hand {
    fn default() -> Self {
        Self { size: 13., colour: transparent_black(), is_strong: false, is_code: false, most: f64::MAX }
    }
}

impl Brush {
    fn bounds(&self, place: Rect) -> Bounds<Pixels> {
        let place = self.viewport.rect(place);
        Bounds::new(self.at + point(px_of(place.x), px_of(place.y)), size(px_of(place.width), px_of(place.height)))
    }

    /// A length of the drawing on screen, and no less than this.
    fn length(&self, length: f64, least: f64) -> Pixels {
        px_of((length * self.viewport.scale).max(least))
    }

    fn block(
        &self,
        place: Rect,
        round: f64,
        ground: impl Into<Background>,
        (width, colour): (f64, Hsla),
        style: BorderStyle,
        window: &mut Window,
    ) {
        let border = if width > 0. { self.length(width, 1.) } else { px(0.) };
        window.paint_quad(quad(self.bounds(place), self.length(round, 0.), ground, border, colour, style));
    }

    /// Where the keyboard is, as a dashed ring around it.
    fn ring(&self, place: Rect, colour: Hsla, window: &mut Window) {
        let out = self.bounds(place).dilate(px(4.));
        window.paint_quad(quad(out, self.length(10., 4.), transparent_black(), px(3.), colour, BorderStyle::Dashed));
    }

    /// A line with an arrow at its end. Each stretch of it goes across or down, so it is a thin box. Width 0 is the
    /// thinnest there is, with no arrow.
    fn line(&self, points: &[Point], colour: Hsla, width: f64, window: &mut Window) {
        let half = self.length(width, 1.) / 2.;
        for ends in points.windows(2) {
            let (a, b) = (ends[0], ends[1]);
            let place = Rect { x: a.x.min(b.x), y: a.y.min(b.y), width: (a.x - b.x).abs(), height: (a.y - b.y).abs() };
            window.paint_quad(fill(self.bounds(place).dilate(half), colour));
        }
        if width <= 0. || self.viewport.scale < WORDLESS {
            return;
        }
        let [.., before, tip] = points else { return };
        let length = (tip.x - before.x).hypot(tip.y - before.y);
        if length <= 0. {
            return;
        }
        let (along, down) = ((tip.x - before.x) / length, (tip.y - before.y) / length);
        let corner = |back: f64, aside: f64| {
            let at = Point { x: tip.x - along * back - down * aside, y: tip.y - down * back + along * aside };
            let at = self.viewport.point(at);
            self.at + point(px_of(at.x), px_of(at.y))
        };
        let mut arrow = PathBuilder::fill();
        arrow.move_to(corner(0., 0.));
        arrow.line_to(corner(8., 4.));
        arrow.line_to(corner(8., -4.));
        arrow.close();
        if let Ok(arrow) = arrow.build() {
            window.paint_path(arrow, colour);
        }
    }

    /// Writes words around a point of the drawing, and gives how wide they came out there.
    fn write(&self, words: &SharedString, hand: &Hand, middle: Point, window: &mut Window, cx: &mut App) {
        let (line, height) = self.shaped(words, hand, window, cx);
        let at = self.viewport.point(middle);
        let most = px_of((hand.most * self.viewport.scale).min(f64::from(f32::MAX)));
        let width = line.width.min(most);
        let origin = self.at + point(px_of(at.x) - width / 2., px_of(at.y) - height / 2.);
        let mask = (line.width > most).then(|| ContentMask { bounds: Bounds::new(origin, size(width, height)) });
        window.with_content_mask(mask, |window| {
            // a glyph that cannot be drawn is a gap, as in any text
            let _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
        });
    }

    /// The same on a ground of their own, from its corner.
    fn chip(
        &self,
        words: &SharedString,
        hand: &Hand,
        corner: Point,
        (ground, border): (Hsla, Hsla),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (line, _) = self.shaped(words, hand, window, cx);
        let width = f64::from(f32::from(line.width)) / self.viewport.scale + 12.;
        let place = Rect { x: corner.x, y: corner.y, width, height: hand.size + 6. };
        self.block(place, 5., ground, (1., border), BorderStyle::Solid, window);
        let middle = Point { x: place.x + width / 2., y: place.y + place.height / 2. };
        self.write(words, hand, middle, window, cx);
    }

    /// What was found at a part, where the words would be too small to read: a shape that nothing else has.
    fn dot(&self, flag: &Flag, middle: Point, window: &mut Window, cx: &App) {
        let place = Rect { x: middle.x - 12., y: middle.y - 12., width: 24., height: 24. };
        let border = (3., cx.theme().background);
        self.block(place, 12., flag_colour(flag.level, cx), border, BorderStyle::Solid, window);
    }

    /// What was found at a part, on a chip of its own. It is as clear at a part that is dimmed.
    fn flag(&self, flag: &Flag, corner: Point, window: &mut Window, cx: &mut App) {
        let (colour, ground) = (cx.theme().foreground, cx.theme().background);
        let border = flag_colour(flag.level, cx);
        self.chip(&flag.count, &Hand { size: FLAG, colour, ..Hand::default() }, corner, (ground, border), window, cx);
    }

    /// How wide the chip of a flag with these words is, in the drawing.
    fn width_of(&self, words: &SharedString, window: &Window, cx: &App) -> f64 {
        let (line, _) = self.shaped(words, &Hand { size: FLAG, ..Hand::default() }, window, cx);
        f64::from(f32::from(line.width)) / self.viewport.scale + 12.
    }

    /// Words in their size on screen, to half a pixel: while a zoom goes on, most frames then have their letters from
    /// the frame before.
    fn shaped(&self, words: &SharedString, hand: &Hand, window: &Window, cx: &App) -> (gpui_kit::ShapedLine, Pixels) {
        let theme = cx.theme();
        let family = if hand.is_code { &theme.mono_font_family } else { &theme.font_family };
        let mut font = font(family.clone());
        if hand.is_strong {
            font.weight = FontWeight::SEMIBOLD;
        }
        let height = px_of((hand.size * self.viewport.scale * 2.).round() / 2.);
        let run = TextRun {
            len: words.len(),
            font,
            color: hand.colour,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        (window.text_system().shape_line(words.clone(), height, &[run], None), height * 1.25)
    }
}

#[expect(clippy::cast_possible_truncation, reason = "a screen's places are small, and drawn in f32")]
fn px_of(length: f64) -> Pixels {
    px(length as f32)
}

fn bounds_width(bounds: Bounds<Pixels>) -> f64 {
    f64::from(f32::from(bounds.size.width))
}

fn bounds_height(bounds: Bounds<Pixels>) -> f64 {
    f64::from(f32::from(bounds.size.height))
}

pub(crate) fn size_of(bounds: Bounds<Pixels>) -> Size {
    Size { width: bounds_width(bounds), height: bounds_height(bounds) }
}

fn grown(place: Rect, by: f64) -> Rect {
    Rect { x: place.x - by, y: place.y - by, width: place.width + by * 2., height: place.height + by * 2. }
}

/// What of a place is within another.
fn cut(place: Rect, within: Rect) -> Rect {
    let (x, y) = (place.x.max(within.x), place.y.max(within.y));
    let right = (place.x + place.width).min(within.x + within.width);
    let bottom = (place.y + place.height).min(within.y + within.height);
    Rect { x, y, width: (right - x).max(0.), height: (bottom - y).max(0.) }
}

/// How far a point is from the stretch between two others.
fn away(at: Point, a: Point, b: Point) -> f64 {
    let (across, down) = (b.x - a.x, b.y - a.y);
    let length = across * across + down * down;
    let along = if length > 0. { ((at.x - a.x) * across + (at.y - a.y) * down) / length } else { 0. }.clamp(0., 1.);
    (at.x - a.x - across * along).hypot(at.y - a.y - down * along)
}

fn ids(flow: &Flow) -> Vec<&str> {
    flow.states.iter().map(|state| &*state.id).collect()
}

/// The events a state has transitions on, as a line's id names them.
fn events<'a>(flow: &'a Flow, state: &str) -> Vec<&'a str> {
    let mut events: Vec<_> = flow
        .transitions
        .iter()
        .filter(|transition| transition.from == state)
        .map(|transition| transition.event.as_deref().unwrap_or("always"))
        .collect();
    events.dedup();
    events
}

/// Each name of now with the one it had before: its own where that was there, or else the one whose place it took.
fn renamed<'a>(then: &[&'a str], now: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    let mut pairs: Vec<_> = now.iter().filter(|name| then.contains(name)).map(|name| (*name, *name)).collect();
    let of = |names: &[&'a str], range: Range<usize>| names[range].to_vec();
    for op in similar::capture_diff_slices(Algorithm::Myers, then, now) {
        if matches!(op, DiffOp::Replace { .. }) && op.old_range().len() == op.new_range().len() {
            let both = of(then, op.old_range()).into_iter().zip(of(now, op.new_range()));
            // one that only moved is no new name
            pairs.extend(both.filter(|(was, is)| !now.contains(was) && !then.contains(is)).map(|(was, is)| (is, was)));
        }
    }
    pairs
}

/// A line of text holds no line's end.
fn one_line(text: &str) -> SharedString {
    text.split_whitespace().collect::<Vec<_>>().join(" ").into()
}

fn is_by_a_person(flow: &Flow, transition: &Transition) -> bool {
    flow.states.iter().any(|state| state.id == transition.from && state.by.as_deref() == Some("human"))
}

/// Whether the app itself takes the step.
fn is_the_app_s(state: &State) -> bool {
    state.by.is_none() && !state.ends
}

/// Who takes a step, as the panel says it.
pub(crate) fn taken_by(by: &str) -> SharedString {
    match by {
        "human" => words!("Graph.byPerson"),
        "ai" => words!("Graph.byAi"),
        "agent" => words!("Graph.byAgent"),
        "ci" => words!("Graph.byCi"),
        other => one_line(other),
    }
}

fn written_on(flow: &Flow, kind: Kind) -> Written {
    match kind {
        Kind::Start => Written { title: SharedString::default(), id: SharedString::default(), by: None },
        Kind::State(at) => {
            let state = &flow.states[at];
            let by = state.by.as_deref().map(taken_by);
            Written { title: one_line(&state.title), id: one_line(&state.id), by }
        }
        Kind::Missing(at) => {
            let target = flow.transitions[at].target.as_deref().unwrap_or_default();
            Written { title: one_line(target), id: words!("Graph.missing"), by: None }
        }
    }
}

/// The boxes and lines in the order they are read, with what is said of each.
fn named(flow: &Flow, graph: &Graph, layout: &Layout) -> Vec<Named> {
    let title = |at: usize| match graph.nodes[at].kind {
        Kind::State(state) => flow.states[state].title.clone(),
        Kind::Missing(at) => flow.transitions[at].target.clone().unwrap_or_default(),
        Kind::Start => String::new(),
    };
    let mut named = Vec::new();
    for (at, node) in graph.nodes.iter().enumerate() {
        let (said, description) = match node.kind {
            Kind::Start => continue,
            Kind::State(at) => {
                let state = &flow.states[at];
                let kinds = [
                    (flow.initial.as_ref() == Some(&state.id)).then(|| words!("Graph.start")),
                    state.by.as_deref().map(taken_by),
                    is_the_app_s(state).then(|| words!("Graph.byApp")),
                    state.ends.then(|| words!("Graph.final")),
                ];
                let id = (state.id != state.title).then(|| state.id.clone());
                let description = id.into_iter().chain(state.description.clone()).collect::<Vec<_>>().join("\n");
                (kinds.into_iter().flatten().collect(), (!description.is_empty()).then_some(description))
            }
            Kind::Missing(_) => (vec![words!("Graph.missing")], None),
        };
        let name = [title(at)].into_iter().chain(said.iter().map(ToString::to_string)).collect::<Vec<_>>().join(", ");
        named.push(Named {
            part: Part::Box(at),
            key: node.id.clone(),
            number: 0,
            name,
            description,
            place: layout.nodes[at],
        });

        for (line, edge) in graph.edges.iter().enumerate().filter(|(_, edge)| edge.from == at) {
            let Some(transition) = edge.transition.map(|at| &flow.transitions[at]) else { continue };
            let event = transition.event.clone().unwrap_or_else(|| words!("Graph.always").to_string());
            let mut name = words!("Graph.transition", event = event, from = title(at), to = title(edge.to)).to_string();
            if let Some(guard) = &transition.guard {
                name = format!("{name}, {guard}");
            }
            let route = &layout.edges[line];
            let middle = || {
                let at = route.points.get(route.points.len() / 2).copied().unwrap_or_default();
                Rect { x: at.x - 6., y: at.y - 6., width: 12., height: 12. }
            };
            named.push(Named {
                part: Part::Line(line),
                key: edge.id.clone(),
                number: 0,
                name,
                description: transition.say.clone(),
                place: route.label.unwrap_or_else(middle),
            });
        }
    }
    named
}

#[cfg(test)]
mod tests {
    use super::{Flag, Level, renamed};

    #[test]
    fn a_name_in_the_place_of_another_is_that_one_renamed() {
        for (then, now, pairs) in [
            (vec!["a", "b", "c"], vec!["a", "x", "c"], vec![("a", "a"), ("c", "c"), ("x", "b")]),
            (vec!["a", "b", "c"], vec!["x", "y", "c"], vec![("c", "c"), ("x", "a"), ("y", "b")]),
            // one that comes or goes is no new name
            (vec!["a", "b"], vec!["a", "x", "b"], vec![("a", "a"), ("b", "b")]),
            (vec!["a", "b", "c"], vec!["a", "c"], vec![("a", "a"), ("c", "c")]),
            // two for one: which it would be is not known
            (vec!["a", "b"], vec!["a", "x", "y"], vec![("a", "a")]),
            // two that changed places
            (vec!["a", "b"], vec!["b", "a"], vec![("a", "a"), ("b", "b")]),
            (vec![], vec!["a"], vec![]),
        ] {
            let mut found = renamed(&then, &now);
            found.sort_unstable();
            assert_eq!(found, pairs, "{then:?} to {now:?}");
        }
    }

    #[test]
    fn a_flag_counts_what_was_found_the_gravest_first() {
        let found = [(Level::Note, "c"), (Level::Error, "a"), (Level::Warning, "w"), (Level::Error, "b")];
        let flag = Flag::of(found.map(|(level, words)| (level, words.into())).to_vec()).expect("something was found");
        assert_eq!((flag.level, &*flag.count), (Level::Error, "2 errors, 1 warning, 1 note"));
        assert_eq!(flag.found, ["a", "b", "w", "c"]);
        assert_eq!(Flag::of(Vec::new()), None);
    }
}
