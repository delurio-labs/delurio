//! The views of a folder's window: the text of the file in front, or the flow it is of as a graph or as its screens
//! (F(desktop.local.edit) `showText`, `showGraph`, `showDesign`). Both are drawn from what the version that judges the
//! file reads (`delurio/model`, `delurio/screens`), so they are never of another flow than the findings are about.

use std::{collections::BTreeMap, time::SystemTime};

use delurio_desktop_layout::{Flow, NotRead, Screens};
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    base::{Tab, Tabs},
    component::{ActiveTheme as _, input::Rope},
    prelude::FluentBuilder as _,
    px,
};
use lsp_types::DiagnosticSeverity;
use serde_json::{Value, json};

use crate::{
    agents_view::AgentsView,
    design_view::{self, At, DesignView},
    graph_view::{Did, Finding, GraphView, Source},
    language::Language,
    panels::FilePanel,
    pinned::Standing,
    replay::{self, Replay},
    scene::Level,
    spans::Spans,
    tongue,
    window::MainView,
    words::words,
};

/// One view of the flow at the caret.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// The files' text.
    #[default]
    Text,
    /// The flow's states and transitions, drawn.
    Graph,
    /// The flow's screens, as wireframes.
    Design,
}

impl View {
    const ALL: [Self; 3] = [Self::Text, Self::Graph, Self::Design];

    pub(crate) fn name(self) -> SharedString {
        match self {
            Self::Text => words!("Views.text"),
            Self::Graph => words!("Views.graph"),
            Self::Design => words!("Views.design"),
        }
    }
}

/// A screen of the whole folder, in the place of its files. They stay behind it as they are, edits and all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Who works in the repository, F(desktop.agents.watch).
    Agents,
    /// Every graph of the folder, those agents are at work on first, F(desktop.graphs.overview).
    Graphs,
}

impl Screen {
    const ALL: [Self; 2] = [Self::Agents, Self::Graphs];

    pub(crate) fn name(self) -> SharedString {
        match self {
            Self::Agents => words!("Views.agents"),
            Self::Graphs => words!("Views.graphs"),
        }
    }
}

/// What a tab of the title bar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shows {
    View(View),
    Screen(Screen),
}

impl Shows {
    fn name(self) -> SharedString {
        match self {
            Self::View(view) => view.name(),
            Self::Screen(screen) => screen.name(),
        }
    }
}

/// The view that shows a file's flow in the place of its text.
#[derive(Clone)]
pub(crate) enum Drawing {
    Graph(Entity<GraphView>),
    Design(Entity<DesignView>),
}

impl Drawing {
    /// What the server is asked for it.
    fn method(&self) -> &'static str {
        match self {
            Self::Graph(_) => "delurio/model",
            Self::Design(_) => "delurio/screens",
        }
    }

    /// How often the person chose something in it, or nothing.
    fn choices(&self, cx: &App) -> usize {
        match self {
            Self::Graph(graph) => graph.read(cx).choices(),
            Self::Design(design) => design.read(cx).choices(),
        }
    }

    /// What takes the keyboard in the detail beside it, all of it and its title, while there is one.
    pub(crate) fn detail_place(&self, cx: &App) -> Option<(FocusHandle, FocusHandle)> {
        match self {
            Self::Graph(graph) => graph.read(cx).detail_place(),
            Self::Design(design) => design.read(cx).detail_place(),
        }
    }

    pub(crate) fn into_element(self) -> AnyElement {
        match self {
            Self::Graph(graph) => graph.into_any_element(),
            Self::Design(design) => design.into_any_element(),
        }
    }

    /// Says why there is nothing to draw, in its place.
    fn say(&self, words: SharedString, cx: &mut App) {
        match self {
            Self::Graph(graph) => graph.update(cx, |graph, cx| graph.say(words, cx)),
            Self::Design(design) => design.update(cx, |design, cx| design.say(words, cx)),
        }
    }

    /// Says something over it.
    fn set_note(&self, words: SharedString, cx: &mut App) {
        match self {
            Self::Graph(graph) => graph.update(cx, |graph, cx| graph.set_note(Some(words), cx)),
            Self::Design(design) => design.update(cx, |design, cx| design.set_note(Some(words), cx)),
        }
    }

    /// Says why it is of the text as it was.
    fn keep(&self, why: SharedString, cx: &mut App) {
        match self {
            Self::Graph(graph) => graph.update(cx, |graph, cx| graph.keep(why, cx)),
            Self::Design(design) => design.update(cx, |design, cx| design.keep(why, cx)),
        }
    }
}

/// What the window does about what the person did in a file's drawing.
type Hear<V, D> = fn(&mut MainView, &Entity<FilePanel>, &Entity<V>, &D, &mut Window, &mut Context<'_, MainView>);

/// What a server said of a flow.
enum Answer {
    Graph(Flow),
    Design(Screens),
}

/// Where the caret was as a flow was asked for.
struct Caret {
    path: SharedString,
    text: Rope,
    byte: usize,
    place: lsp_types::Position,
    /// How often the person had chosen something in the drawing.
    choices: usize,
}

/// The question about the flow in front.
#[derive(Default)]
pub(crate) struct Asked {
    is_asked: bool,
    /// Something changed since, so it is asked once more after its answer.
    again: bool,
}

impl MainView {
    /// The tabs that choose the view, or a screen of the folder.
    pub(crate) fn view_tabs(&self, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let shown = self.screen.map_or(Shows::View(self.view), Shows::Screen);
        let all = View::ALL.map(Shows::View).into_iter().chain(Screen::ALL.map(Shows::Screen));
        let tab = |(at, shows): (usize, Shows)| {
            let is_shown = shows == shown;
            Tab::new(("view", at))
                .selected(is_shown)
                // counted from 1 here, unlike a menu's items
                .set_position(at + 1, View::ALL.len() + Screen::ALL.len())
                .accessibility_label(shows.name())
                .px_2()
                .py(px(3.))
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().transparent)
                .text_sm()
                // which one is shown is not said by colour alone
                .when(is_shown, |tab| tab.bg(cx.theme().accent).border_color(cx.theme().foreground))
                .hover(|style| style.bg(cx.theme().accent))
                .focus(|style| style.border_color(cx.theme().ring))
                .child(shows.name())
                .on_click(cx.listener(move |this, _, window, cx| match shows {
                    Shows::View(view) => this.show_view(view, window, cx),
                    Shows::Screen(screen) => this.show_screen(screen, window, cx),
                }))
        };
        let tabs = Tabs::new("views").aria_label(words!("Views.name"));
        tabs.flex().flex_none().gap_1().px_2().children(all.enumerate().map(tab))
    }

    /// The view that is shown.
    #[must_use]
    pub fn view(&self) -> View {
        self.view
    }

    /// Shows a view of the file in front, and moves the keyboard to it.
    pub(crate) fn show_view(&mut self, view: View, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.leave_screen(cx);
        self.view = view;
        self.show_view_of_front(cx);
        self.go_to_file(window, cx);
        cx.notify();
    }

    /// The screen in the place of the files, while one is there.
    #[must_use]
    pub fn screen(&self) -> Option<Screen> {
        self.screen
    }

    /// F(desktop.local.edit) `SHOW_AGENTS` and `SHOW_GRAPHS`: shows a screen of the folder, and moves the keyboard to it.
    pub(crate) fn show_screen(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.screen != Some(screen) {
            self.leave_screen(cx);
            self.screen = Some(screen);
            match screen {
                Screen::Agents => self.agents.update(cx, AgentsView::show),
                Screen::Graphs => self.graphs.update(cx, |graphs, cx| graphs.show(window, cx)),
            }
        }
        self.go_to_screen(screen, window, cx);
        cx.notify();
    }

    /// What the window's content is called while a screen is shown.
    pub(crate) fn page(&self, screen: Screen, cx: &App) -> SharedString {
        match screen {
            Screen::Agents => words!("Agents.page", folder = self.folder().name()),
            Screen::Graphs => self.graphs.read(cx).page(),
        }
    }

    /// Moves the keyboard to a screen's title.
    pub(crate) fn go_to_screen(&self, screen: Screen, window: &mut Window, cx: &mut App) {
        let title = match screen {
            Screen::Agents => self.agents.read(cx).title().clone(),
            Screen::Graphs => self.graphs.read(cx).title().clone(),
        };
        title.focus(window, cx);
    }

    /// F(desktop.agents.watch) `SHOW_VIEW`: brings the files back, in the view they were in.
    pub(crate) fn leave_screen(&mut self, cx: &mut Context<'_, Self>) {
        match self.screen.take() {
            Some(Screen::Agents) => self.agents.update(cx, AgentsView::hide),
            Some(Screen::Graphs) => self.graphs.update(cx, |graphs, _| graphs.hide()),
            None => {}
        }
        cx.notify();
    }

    /// Has the file in front shown in the view chosen.
    pub(crate) fn show_view_of_front(&mut self, cx: &mut Context<'_, Self>) {
        let view = self.view;
        if let Some(file) = self.front_file().cloned() {
            match file.update(cx, |file, cx| file.show_view(view, cx)) {
                Some(Drawing::Graph(graph)) => self.listen(&file, &graph, Self::hear_of_graph, cx),
                Some(Drawing::Design(design)) => self.listen(&file, &design, Self::hear_of_design, cx),
                None => {}
            }
        }
        self.show_replay_in_drawing(cx);
        self.read_flow(cx);
    }

    /// Has the graph in front offer a replay, and show what the last one found while that is of its text.
    pub(crate) fn show_replay_in_drawing(&self, cx: &mut Context<'_, Self>) {
        let Some(file) = self.front_file() else { return };
        let Some(Drawing::Graph(graph)) = file.read(cx).drawing() else { return };
        let path = graph.read(cx).source().map(|source| source.path.clone());
        // what does not judge the file says nothing of its flow
        let is_judged = self.standing(cx).1.awaited().is_none();
        let offer = path.as_ref().filter(|_| is_judged).map(|_| {
            let is_saved = !self.files().iter().any(|file| file.read(cx).is_edited(cx));
            let words = if is_saved { words!("Replay.here") } else { words!("Replay.saveAndHere") };
            let file = file.read(cx);
            (words, file.is_in_question() || file.is_saving())
        });
        let replay = self.replay.as_ref().map(|replay| replay.read(cx));
        let replay = replay.filter(|replay| path.as_ref() == Some(replay.file()));
        let (results, is_of_it) = (replay.and_then(Replay::results), replay.is_some());
        let replay = self.replay.clone().filter(|_| is_of_it);
        let step = replay.and_then(|replay| replay.update(cx, |replay, _| replay.take_step()));
        graph.update(cx, |graph, cx| {
            graph.offer_replay(offer, cx);
            graph.set_results(results, cx);
            if let Some(step) = step {
                graph.open(&step, cx);
                graph.bring_into_view(&[&step], cx);
            }
        });
    }

    /// Hears what the person does in a file's drawing.
    fn listen<V: EventEmitter<D>, D: Clone + 'static>(
        &self,
        file: &Entity<FilePanel>,
        drawing: &Entity<V>,
        hear: Hear<V, D>,
        cx: &mut Context<'_, Self>,
    ) {
        let (window, file) = (self.window(), file.downgrade());
        cx.subscribe(drawing, move |_, drawing, did: &D, cx| {
            let (view, file, did) = (cx.weak_entity(), file.clone(), did.clone());
            // the window is free again once what it was told of is over
            cx.defer(move |cx| {
                // a window closed meanwhile shows no text
                let _ = window.update(cx, |_, window, cx| {
                    let Some(file) = file.upgrade() else { return };
                    let _ = view.update(cx, |view, cx| hear(view, &file, &drawing, &did, window, cx));
                });
            });
        })
        .detach();
    }

    /// Puts the caret where what was chosen in a file's graph is, or shows the text there.
    fn hear_of_graph(
        &mut self,
        file: &Entity<FilePanel>,
        graph: &Entity<GraphView>,
        did: &Did,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match did {
            // no act is told of a flow's own view
            Did::Picked(None) | Did::OpenedAct(_) => {}
            Did::AskedForReplay => {
                let Some(title) = graph.read(cx).flow_title() else { return };
                if let Some(source) = graph.read(cx).source() {
                    replay::ask(cx.entity(), source.path.clone(), title, window, cx);
                }
            }
            Did::Picked(Some(place)) => {
                // the graph of a flow's screens is of another file than its text, and the caret stays in the one in front
                // nor does it go to a place of a text that is no more
                let is_of_text = graph.read(cx).source().is_some_and(|source| self.is_as_read(source, cx));
                if is_of_text && self.file_at(place.uri.as_str(), cx).as_ref() == Some(file.read(cx).path()) {
                    let caret = file.update(cx, |file, cx| {
                        file.go_to(place.range, cx);
                        file.caret(cx)
                    });
                    graph.update(cx, |graph, _| graph.set_followed(caret));
                }
            }
            Did::AskedForText(place) => {
                self.view = View::Text;
                cx.notify();
                self.go_to_place(place.uri.as_str(), place.range, window, cx);
            }
        }
    }

    /// The same, of its screens.
    fn hear_of_design(
        &mut self,
        file: &Entity<FilePanel>,
        design: &Entity<DesignView>,
        did: &design_view::Did,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match did {
            design_view::Did::Picked(None) => {}
            design_view::Did::Picked(Some(place)) => {
                // as in the graph: a place of another file, or of a text that is no more, leaves the caret where it is
                let is_of_text = place.path == *file.read(cx).path()
                    && design.read(cx).source().is_some_and(|source| {
                        source.files().any(|of| of.path == place.path && self.has_text(&of.path, &of.text, cx))
                    });
                if is_of_text {
                    let caret = file.update(cx, |file, cx| {
                        file.go_to(place.range, cx);
                        file.caret(cx)
                    });
                    design.update(cx, |design, _| design.set_followed(caret));
                }
            }
            design_view::Did::AskedForText(place) => {
                self.view = View::Text;
                cx.notify();
                self.go_to_range(&place.path, Some(place.range), window, cx);
            }
        }
    }

    /// Has the drawing show the flow of the file in front as it is now, at the caret. One question at a time.
    pub(crate) fn read_flow(&mut self, cx: &mut Context<'_, Self>) {
        if self.view == View::Text {
            return;
        }
        if self.flow_asked.is_asked {
            self.flow_asked.again = true;
            return;
        }
        let Some((path, text, place)) = self.caret(cx) else { return };
        let Some(file) = self.front_file().map(|file| file.read(cx)) else { return };
        let (Some(drawing), byte) = (file.drawing(), file.caret(cx)) else { return };
        let (file, choices) = (self.front_file().map(Entity::downgrade), drawing.choices(cx));
        let Some(language) = self.judge_of(&path).cloned() else {
            let words = match self.standing(cx).1.awaited() {
                Some(version) => words!("Views.waiting", version = version),
                None => words!("Problems.notChecked"),
            };
            return drawing.say(words, cx);
        };
        let asked = language.update(cx, |language, _| {
            language.see(&path, &text);
            language.ask_about_or_why(&path, drawing.method(), json!({ "position": place }))
        });
        self.flow_asked.is_asked = true;
        let caret = Caret { path, text, byte, place, choices };
        cx.spawn(async move |view, cx| {
            let answer = asked.await;
            // a window closed meanwhile draws nothing
            let Ok((answer, closed, texts)) = view.update(cx, |view, cx| {
                let answer = view.answer_in(&drawing, &language, answer, cx);
                // the flow's texts may be of files that are not open
                let texts = answer.as_ref().map_or_default(|answer| view.texts_of(answer, &language, cx));
                (answer, view.read_closed(texts.iter(), cx), texts)
            }) else {
                return;
            };
            let closed = closed.await;
            let _ = view.update(cx, |view, cx| {
                view.flow_asked.is_asked = false;
                match answer {
                    Ok(answer) => {
                        let texts = texts.into_iter().map(|path| {
                            // the one in front may have gone on since the question
                            let is_asked_of = path == caret.path;
                            let text =
                                if is_asked_of { Ok(caret.text.clone()) } else { view.text_of(&path, &closed, cx) };
                            Some((path, text.ok()?))
                        });
                        let texts: Vec<_> = texts.collect();
                        let file = file.and_then(|file| file.upgrade());
                        let is_there = file.is_some_and(|file| file.read(cx).caret(cx) == caret.byte);
                        // or else the answer is of where the caret was, and another question is due
                        view.flow_asked.again |= !is_there;
                        match (&drawing, answer) {
                            (Drawing::Graph(graph), Answer::Graph(flow)) => {
                                show_graph(graph, flow, texts, &caret, is_there, cx);
                            }
                            (Drawing::Design(design), Answer::Design(screens)) => {
                                show_design(design, screens, texts, &caret, is_there, cx);
                            }
                            // each is asked its own
                            _ => {}
                        }
                        if let Standing::BeforeLsp(version) = view.standing(cx).1 {
                            drawing.set_note(words!("Views.beforeLsp", version = version), cx);
                        }
                        view.show_found_in_drawing(cx);
                        view.show_replay_in_drawing(cx);
                    }
                    Err(Undrawn::Refused(why)) => drawing.keep(why, cx),
                    Err(Undrawn::Unknown(why)) => drawing.say(why, cx),
                }
                if std::mem::take(&mut view.flow_asked.again) {
                    view.read_flow(cx);
                }
            });
        })
        .detach();
    }

    /// What a server answered for a drawing, or why it is none.
    fn answer_in(
        &self,
        drawing: &Drawing,
        language: &Entity<Language>,
        answer: Result<Value, String>,
        cx: &Context<'_, Self>,
    ) -> Result<Answer, Undrawn> {
        let answer = answer.map_err(|why| Undrawn::Refused(language.read(cx).plainly(&why).into()))?;
        if answer.is_null() {
            return Err(Undrawn::Unknown(words!("Problems.notCheckedYet")));
        }
        let read = match drawing {
            Drawing::Graph(_) => Flow::read(answer).map(Answer::Graph),
            Drawing::Design(_) => Screens::read(answer).map(Answer::Design),
        };
        read.map_err(|error| {
            Undrawn::Unknown(match (error, self.standing(cx).1.version()) {
                (NotRead::OtherVersion(_), Some(version)) => words!("Views.outside", version = version),
                (error, _) => error.to_string().into(),
            })
        })
    }

    /// The files whose texts what is drawn is in: the flow's own first, then the one of its screens.
    fn texts_of(&self, answer: &Answer, language: &Entity<Language>, cx: &Context<'_, Self>) -> Vec<SharedString> {
        match answer {
            Answer::Graph(flow) => {
                let place = flow.states.iter().find_map(|state| state.place.as_ref());
                place.and_then(|place| self.file_at(place.uri.as_str(), cx)).into_iter().collect()
            }
            Answer::Design(screens) => {
                let flow = language.read(cx).plainly(&screens.file);
                let ui = flow.strip_suffix("flow.yaml").map(|folder| format!("{folder}ui.yaml"));
                std::iter::once(flow).chain(ui).map(Into::into).collect()
            }
        }
    }

    /// Whether a file open here still has the text a flow was read from.
    fn is_as_read(&self, source: &Source, cx: &Context<'_, Self>) -> bool {
        self.has_text(&source.path, &source.text, cx)
    }

    /// Whether a file has this text on screen, or is not open.
    fn has_text(&self, path: &SharedString, text: &Rope, cx: &Context<'_, Self>) -> bool {
        self.file(path, cx).is_none_or(|file| file.read(cx).editor().read(cx).text() == text)
    }

    /// Has the drawing in front show what was found in its flow's texts.
    pub(crate) fn show_found_in_drawing(&self, cx: &mut Context<'_, Self>) {
        match self.front_file().and_then(|file| file.read(cx).drawing()) {
            None => {}
            Some(Drawing::Graph(graph)) => {
                // of a text that went on, the places are not those of the drawing: they come with the next one
                let Some(source) = graph.read(cx).source().filter(|source| self.is_as_read(source, cx)) else { return };
                let findings = self.found_in(&source.path, cx);
                graph.update(cx, |graph, cx| graph.set_findings(findings, cx));
            }
            Some(Drawing::Design(design)) => {
                let Some(source) = design.read(cx).source() else { return };
                if source.files().all(|file| self.has_text(&file.path, &file.text, cx)) {
                    let of_file = |file: &design_view::File| (file.path.clone(), self.found_in(&file.path, cx));
                    let findings: BTreeMap<_, _> = source.files().map(of_file).collect();
                    design.update(cx, |design, cx| design.set_findings(findings, cx));
                }
            }
        }
    }

    fn found_in(&self, path: &SharedString, cx: &Context<'_, Self>) -> Vec<Finding> {
        let now = SystemTime::now();
        let found = self.judge_of(path).map_or(&[][..], |judge| judge.read(cx).found(path));
        let findings = found.iter().map(|found| Finding {
            at: found.range.start,
            level: match found.severity {
                DiagnosticSeverity::ERROR => Level::Error,
                DiagnosticSeverity::WARNING => Level::Warning,
                _ => Level::Note,
            },
            words: found.words(now).into(),
        });
        findings.collect()
    }
}

/// Shows a flow in a graph, at the caret when that is still where it was.
fn show_graph(
    graph: &Entity<GraphView>,
    mut flow: Flow,
    texts: Vec<Option<(SharedString, Rope)>>,
    caret: &Caret,
    is_there: bool,
    cx: &mut App,
) {
    let source = texts.into_iter().next().flatten().map(|(path, text)| {
        let words = text.to_string();
        let (spans, tongue) = (Spans::of(&flow, &words), tongue::of_file(&path, &words));
        Source { path, text, spans, tongue }
    });
    graph.update(cx, |graph, cx| {
        let step = flow.at.take();
        graph.show_from(flow, source, cx);
        if is_there && graph.choices() == caret.choices {
            graph.follow(caret.byte, step, cx);
        } else if is_there {
            // what was chosen meanwhile goes before it
            graph.set_followed(caret.byte);
        }
    });
}

/// The same of its screens.
fn show_design(
    design: &Entity<DesignView>,
    mut screens: Screens,
    texts: Vec<Option<(SharedString, Rope)>>,
    caret: &Caret,
    is_there: bool,
    cx: &mut App,
) {
    let mut texts = texts.into_iter();
    let (flow, ui) = (texts.next().flatten(), texts.next().flatten());
    let source = flow.map(|flow| design_view::Source::new(flow, ui));
    let node = source.as_ref().and_then(|source| source.node_at(&caret.path, caret.place));
    let at = node.map_or_else(|| At::Step(screens.at.take()), At::Node);
    design.update(cx, |design, cx| {
        design.show(screens, source, cx);
        if is_there && design.choices() == caret.choices {
            design.follow(caret.byte, &at, cx);
        } else if is_there {
            design.set_followed(caret.byte);
        }
    });
}

/// Why no flow came.
enum Undrawn {
    /// The server does not read the text as it is now.
    Refused(SharedString),
    /// What there is to draw is not known: a drawing from before says nothing of it.
    Unknown(SharedString),
}
