//! What the graph view draws: a flow's boxes and lines at their places, with the words on them. It is painted, not
//! made of an element a box: three hundred elements take a frame several times as long. Only what is in view is
//! painted, from far away without its words, and a second time, small, as the map in the corner.

use std::{collections::BTreeMap, sync::Arc};

use delurio_desktop_layout::{Flow, Graph, Kind, Layout, Point, Rect, State, Transition};
use gpui_kit::{
    App, Background, BorderStyle, Bounds, ContentMask, FontWeight, Hsla, PathBuilder, Pixels, SharedString, TextAlign,
    TextRun, Window, component::ActiveTheme as _, fill, font, point, px, quad, size, transparent_black,
};

use crate::{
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
/// How much is left of what the chosen step has nothing to do with.
const DIMMED: f32 = 0.3;

/// Something of the drawing that can be chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// A box, by its index in the graph.
    Box(usize),
    /// A line, by its index in the graph.
    Line(usize),
}

/// What the accessibility tree says of a part.
pub(crate) struct Named {
    pub(crate) part: Part,
    /// Its own name, which it keeps when the flow changes around it.
    pub(crate) key: String,
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    /// Where it is in the drawing. Of a line it is where its words are.
    pub(crate) place: Rect,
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
}

/// How a scene is seen.
pub(crate) struct Look<'a> {
    pub(crate) viewport: Viewport,
    pub(crate) chosen: Option<Part>,
    /// Where the keyboard is.
    pub(crate) keyboard: Option<Part>,
    /// What goes on at a step, by its id.
    pub(crate) marks: &'a BTreeMap<String, SharedString>,
}

impl Scene {
    pub(crate) fn new(flow: Flow, graph: Arc<Graph>, layout: Arc<Layout>) -> Self {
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
        let named = named(&flow, &graph, &layout);
        Self { flow, graph, layout, written, labels, reaches, named }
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
        if let Some(mark) = mark {
            let hand = Hand { size: 11., colour: cx.theme().primary_foreground, ..Hand::default() };
            let chip = Point { x: place.x + 4., y: place.y + place.height - 4. };
            brush.chip(mark, &hand, chip, (marked, marked), window, cx);
        }
    }

    /// Paints the whole of it small, without a word, and round the part in view a frame.
    pub(crate) fn paint_small(
        &self,
        viewport: Viewport,
        frame: Option<Rect>,
        marks: &BTreeMap<String, SharedString>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &App,
    ) {
        let theme = cx.theme();
        let brush = Brush { at: bounds.origin, viewport };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_layer(|window| {
                for route in &self.layout.edges {
                    brush.line(&route.points, theme.muted_foreground.opacity(0.5), 0., window);
                }
                for (node, place) in self.graph.nodes.iter().zip(&self.layout.nodes) {
                    let is_marked = self.step(node.kind).is_some_and(|id| marks.contains_key(id));
                    let least = 2. / viewport.scale;
                    let place = Rect { width: place.width.max(least), height: place.height.max(least), ..*place };
                    // a marked one is larger too, for whom the colour says nothing
                    let (place, colour) = match (is_marked, node.kind) {
                        (true, _) => (grown(place, 3. / viewport.scale), theme.primary),
                        (false, Kind::Missing(_)) => (place, theme.danger),
                        (false, _) => (place, theme.muted_foreground),
                    };
                    window.paint_quad(fill(brush.bounds(place), colour));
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
fn taken_by(by: &str) -> SharedString {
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
        named.push(Named { part: Part::Box(at), key: node.id.clone(), name, description, place: layout.nodes[at] });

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
                name,
                description: transition.say.clone(),
                place: route.label.unwrap_or_else(middle),
            });
        }
    }
    named
}
