//! The graph view: a flow's steps and transitions as a drawing that is moved and zoomed (F(desktop.local.edit)
//! `showGraph`). It is moved about as the panel's is, with the same keys. Whatever shows a flow shows it with this
//! view: it is told the flow, what goes on at its steps, and which of them to bring into view.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    sync::Arc,
};

use delurio_desktop_layout::{Flow, Graph, Kind, Point, Rect};
use gpui_kit::{
    AnyElement, App, Bounds, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, PinchEvent, Pixels,
    Render, Role, ScrollEvent, SharedString, StatefulInteractiveElement as _, Styled as _, Task, WeakEntity, Window,
    accesskit, actions,
    base::TestSupportExt as _,
    canvas,
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        live_region::LiveRegion,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use lsp_types::Location;

use crate::{
    drawing,
    scene::{Look, Part, Scene, size_of},
    steps::{Steps, Told},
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
    let here = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("tab", NextStep, here),
        KeyBinding::new("shift-tab", PreviousStep, here),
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

/// The person chose a step or a transition, or none any more. It has the place of what was chosen in the flow's text,
/// when the server gave one.
pub struct Picked(pub Option<Location>);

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
    held: Option<Held>,
    steps: Rc<RefCell<Steps>>,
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
            held: None,
            steps: Rc::default(),
        }
    }

    /// A small one: the whole flow with its marks, as one picture.
    #[must_use]
    pub fn small(cx: &mut Context<'_, Self>) -> Self {
        Self { is_small: true, ..Self::new(cx) }
    }

    /// Shows a flow. One that is shown already is looked at from where it was.
    pub fn show(&mut self, flow: Flow, cx: &mut Context<'_, Self>) {
        self.note = None;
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
                    Ok(layout) => view.take(Scene::new(flow, graph, layout)),
                    Err(error) => view.say(error.to_string(), cx),
                }
                cx.notify();
            });
        }));
    }

    /// Takes another scene in the place of the one shown. What was chosen stays so, when it is still there.
    fn take(&mut self, scene: Scene) {
        if let Some(before) = self.scene.take() {
            if before.flow.id == scene.flow.id {
                let key = |part| before.named.iter().find(|named| named.part == part).map(|named| &named.key);
                let same = |key: &String, part: Part| {
                    let is_box = |part| matches!(part, Part::Box(_));
                    scene.named.iter().position(|named| named.key == *key && is_box(named.part) == is_box(part))
                };
                self.chosen = self.chosen.and_then(|part| same(key(part)?, part)).map(|at| scene.named[at].part);
                let keyboard = before.named.get(self.keyboard).and_then(|named| same(&named.key, named.part));
                self.keyboard = keyboard.unwrap_or_default();
            } else {
                self.chosen = None;
                self.keyboard = 0;
                self.eye.viewport.set(None);
            }
        }
        self.scene = Some(Rc::new(scene));
    }

    /// Says why no flow is drawn, in its place.
    pub fn say(&mut self, words: impl Into<SharedString>, cx: &mut Context<'_, Self>) {
        self.scene = None;
        self.laying = None;
        self.chosen = None;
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

    /// Brings these steps into view together, from further away when they are far from each other.
    pub fn bring_into_view(&mut self, steps: &[&str], cx: &mut Context<'_, Self>) {
        if let Some(place) = self.scene.as_ref().and_then(|scene| scene.place_of(steps)) {
            self.eye.to_show.set(Some(place));
            cx.notify();
        }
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
        }
        if self.chosen == part {
            return cx.notify();
        }
        self.chosen = part;
        let place = part.and_then(|part| match part {
            Part::Box(at) => match scene.graph.nodes[at].kind {
                Kind::State(at) => scene.flow.states[at].place.clone(),
                Kind::Missing(at) => scene.flow.transitions[at].place.clone(),
                Kind::Start => None,
            },
            Part::Line(at) => scene.flow.transitions[scene.graph.edges[at].transition?].place.clone(),
        });
        cx.emit(Picked(place));
        cx.notify();
    }

    /// Moves the keyboard to one of the named parts, and brings that into view.
    fn go_to(&mut self, at: usize, cx: &mut Context<'_, Self>) {
        if let Some(named) = self.scene.as_ref().and_then(|scene| scene.named.get(at)) {
            self.keyboard = at;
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
            if is_small {
                return scene.paint_small(viewport, None, &marks, bounds, window, cx);
            }
            scene.paint(&Look { viewport, chosen, keyboard, marks: &marks }, bounds, window, cx);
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
        let (scene, marks, place) = (scene.clone(), self.marks.clone(), Rc::new(Cell::new(Bounds::default())));
        let painted = {
            let place = place.clone();
            canvas(
                move |bounds, _, _| place.set(bounds),
                move |bounds, (), window, cx| scene.paint_small(small, Some(seen), &marks, bounds, window, cx),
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
        let (chosen, keyboard, scale) = (self.chosen, self.keyboard, f64::from(window.scale_factor()));
        let view = cx.weak_entity();
        drawn.a11y_synthetic_children(move |builder| {
            let at = |size| eye.settle(&scene, size, false);
            let told = Told { scene: &scene, marks: &marks, chosen, keyboard, scale };
            steps.borrow_mut().push(&told, at, builder);
            let mut on = |action, act: fn(&mut Self, usize, &mut Window, &mut Context<'_, Self>)| {
                let view: WeakEntity<Self> = view.clone();
                builder.on_child_action(action, move |node, _, window, cx| {
                    // a node outlives its view by no frame
                    let _ = view.update(cx, |view, cx| {
                        let at = view.steps.borrow().named(node);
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

impl EventEmitter<Picked> for GraphView {}

impl Focusable for GraphView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for GraphView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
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
        let whole = div().relative().flex_1().min_h(px(0.)).child(self.drawn(&scene, window, cx));
        let whole = whole.when(!self.is_small, |whole| whole.children(self.map(&scene, cx)).child(self.controls(cx)));
        view.children(note).child(whole)
    }
}
