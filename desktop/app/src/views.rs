//! The views of a folder's window: the text of the file in front, or the graph of the flow it is of
//! (F(desktop.local.edit) `showText`, `showGraph`). The graph is drawn from what the version that judges the file reads
//! (`delurio/model`), so it is never another flow than the findings are about.

use std::time::SystemTime;

use delurio_desktop_layout::{Flow, NotRead};
use gpui_kit::{
    Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
    base::{Tab, Tabs},
    component::ActiveTheme as _,
    prelude::FluentBuilder as _,
    px,
};
use lsp_types::DiagnosticSeverity;
use serde_json::{Value, json};

use crate::{
    graph_view::{Did, Finding, GraphView, Source},
    language::Language,
    panels::FilePanel,
    pinned::Standing,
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
}

impl View {
    const ALL: [Self; 2] = [Self::Text, Self::Graph];

    pub(crate) fn name(self) -> SharedString {
        match self {
            Self::Text => words!("Views.text"),
            Self::Graph => words!("Views.graph"),
        }
    }
}

/// The question about the flow in front.
#[derive(Default)]
pub(crate) struct Asked {
    is_asked: bool,
    /// Something changed since, so it is asked once more after its answer.
    again: bool,
}

impl MainView {
    /// The tabs that choose the view.
    pub(crate) fn view_tabs(&self, cx: &Context<'_, Self>) -> impl IntoElement + use<> {
        let tab = |(at, view): (usize, View)| {
            let is_shown = view == self.view;
            Tab::new(("view", at))
                .selected(is_shown)
                // counted from 1 here, unlike a menu's items
                .set_position(at + 1, View::ALL.len())
                .accessibility_label(view.name())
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
                .child(view.name())
                .on_click(cx.listener(move |this, _, window, cx| this.show_view(view, window, cx)))
        };
        let tabs = Tabs::new("views").aria_label(words!("Views.name"));
        tabs.flex().flex_none().gap_1().px_2().children(View::ALL.into_iter().enumerate().map(tab))
    }

    /// The view that is shown.
    #[must_use]
    pub fn view(&self) -> View {
        self.view
    }

    /// Shows a view of the file in front, and moves the keyboard to it.
    pub(crate) fn show_view(&mut self, view: View, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.view = view;
        self.show_view_of_front(cx);
        self.go_to_file(window, cx);
        cx.notify();
    }

    /// Has the file in front shown in the view chosen.
    pub(crate) fn show_view_of_front(&mut self, cx: &mut Context<'_, Self>) {
        let view = self.view;
        if let Some(file) = self.front_file().cloned()
            && let Some(graph) = file.update(cx, |file, cx| file.show_view(view, cx))
        {
            let (window, file) = (self.window(), file.downgrade());
            cx.subscribe(&graph, move |_, graph, did, cx| {
                let (view, file, did) = (cx.weak_entity(), file.clone(), did.clone());
                // the window is free again once what it was told of is over
                cx.defer(move |cx| {
                    // a window closed meanwhile shows no text
                    let _ = window.update(cx, |_, window, cx| {
                        let Some(file) = file.upgrade() else { return };
                        let _ = view.update(cx, |view, cx| view.hear_of_graph(&file, &graph, &did, window, cx));
                    });
                });
            })
            .detach();
        }
        self.read_flow(cx);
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
            Did::Picked(None) => {}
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

    /// Has the graph view show the flow of the file in front as it is now, at the caret. One question at a time.
    pub(crate) fn read_flow(&mut self, cx: &mut Context<'_, Self>) {
        if self.view != View::Graph {
            return;
        }
        if self.flow_asked.is_asked {
            self.flow_asked.again = true;
            return;
        }
        let Some((path, text, place)) = self.caret(cx) else { return };
        let Some(file) = self.front_file().map(|file| file.read(cx)) else { return };
        let (Some(graph), caret) = (file.graph().cloned(), file.caret(cx)) else { return };
        let (file, choices) = (self.front_file().map(Entity::downgrade), graph.read(cx).choices());
        let Some(language) = self.judge_of(&path).cloned() else {
            let words = match self.standing(cx).1.awaited() {
                Some(version) => words!("Views.waiting", version = version),
                None => words!("Problems.notChecked"),
            };
            return graph.update(cx, |graph, cx| graph.say(words, cx));
        };
        let asked = language.update(cx, |language, _| {
            language.see(&path, &text);
            language.ask_about_or_why(&path, "delurio/model", json!({ "position": place }))
        });
        self.flow_asked.is_asked = true;
        let (asked_of, asked_text) = (path, text);
        cx.spawn(async move |view, cx| {
            let answer = asked.await;
            // a window closed meanwhile draws nothing
            let Ok(read) = view.update(cx, |view, cx| {
                let flow = view.flow_in(&language, answer, cx);
                // the flow's text may be of a file that is not open
                let text = flow.as_ref().ok().and_then(|flow| view.text_file_of(flow, cx));
                (flow, view.read_closed(text.iter(), cx), text)
            }) else {
                return;
            };
            let (flow, closed, text) = read;
            let closed = closed.await;
            let _ = view.update(cx, |view, cx| {
                view.flow_asked.is_asked = false;
                match flow {
                    Ok(mut flow) => {
                        let source = text.and_then(|path| {
                            // the one in front may have gone on since the question
                            let text =
                                if path == asked_of { asked_text } else { view.text_of(&path, &closed, cx).ok()? };
                            let words = text.to_string();
                            let (spans, tongue) = (Spans::of(&flow, &words), tongue::of_file(&path, &words));
                            Some(Source { path, text, spans, tongue })
                        });
                        let note = match view.standing(cx).1 {
                            Standing::BeforeLsp(version) => Some(words!("Views.beforeLsp", version = version)),
                            _ => None,
                        };
                        let file = file.and_then(|file| file.upgrade());
                        let is_there = file.is_some_and(|file| file.read(cx).caret(cx) == caret);
                        // or else the answer is of where the caret was, and another question is due
                        view.flow_asked.again |= !is_there;
                        graph.update(cx, |graph, cx| {
                            let step = flow.at.take();
                            graph.show_from(flow, source, cx);
                            if is_there && graph.choices() == choices {
                                graph.follow(caret, step, cx);
                            } else if is_there {
                                // what was chosen meanwhile goes before it
                                graph.set_followed(caret);
                            }
                            if note.is_some() {
                                graph.set_note(note, cx);
                            }
                        });
                        view.show_found_in_graph(cx);
                    }
                    Err(Undrawn::Refused(why)) => graph.update(cx, |graph, cx| graph.keep(why, cx)),
                    Err(Undrawn::Unknown(why)) => graph.update(cx, |graph, cx| graph.say(why, cx)),
                }
                if std::mem::take(&mut view.flow_asked.again) {
                    view.read_flow(cx);
                }
            });
        })
        .detach();
    }

    /// The flow a server answered with, or why there is none.
    fn flow_in(
        &self,
        language: &Entity<Language>,
        answer: Result<Value, String>,
        cx: &Context<'_, Self>,
    ) -> Result<Flow, Undrawn> {
        let answer = answer.map_err(|why| Undrawn::Refused(language.read(cx).plainly(&why).into()))?;
        if answer.is_null() {
            return Err(Undrawn::Unknown(words!("Problems.notCheckedYet")));
        }
        Flow::read(answer).map_err(|error| {
            Undrawn::Unknown(match (error, self.standing(cx).1.version()) {
                (NotRead::OtherVersion(_), Some(version)) => words!("Views.outside", version = version),
                (error, _) => error.to_string().into(),
            })
        })
    }

    /// Whether a file open here still has the text a flow was read from.
    fn is_as_read(&self, source: &Source, cx: &Context<'_, Self>) -> bool {
        self.file(&source.path, cx).is_none_or(|file| *file.read(cx).editor().read(cx).text() == source.text)
    }

    /// The file whose text a flow's steps are in.
    fn text_file_of(&self, flow: &Flow, cx: &Context<'_, Self>) -> Option<SharedString> {
        let place = flow.states.iter().find_map(|state| state.place.as_ref())?;
        self.file_at(place.uri.as_str(), cx)
    }

    /// Has the graph in front show what was found in its flow's text.
    pub(crate) fn show_found_in_graph(&self, cx: &mut Context<'_, Self>) {
        let graph = self.front_file().filter(|_| self.view == View::Graph);
        let Some(graph) = graph.and_then(|file| file.read(cx).graph()).cloned() else { return };
        // of a text that went on, the places are not those of the drawing: they come with the next one
        let Some(source) = graph.read(cx).source().filter(|source| self.is_as_read(source, cx)) else { return };
        let path = source.path.clone();
        let now = SystemTime::now();
        let found = self.judge_of(&path).map_or(&[][..], |judge| judge.read(cx).found(&path));
        let findings = found.iter().map(|found| Finding {
            at: found.range.start,
            level: match found.severity {
                DiagnosticSeverity::ERROR => Level::Error,
                DiagnosticSeverity::WARNING => Level::Warning,
                _ => Level::Note,
            },
            words: found.words(now).into(),
        });
        let findings = findings.collect();
        graph.update(cx, |graph, cx| graph.set_findings(findings, cx));
    }
}

/// Why no flow came.
enum Undrawn {
    /// The server does not read the text as it is now.
    Refused(SharedString),
    /// What there is to draw is not known: a drawing from before says nothing of it.
    Unknown(SharedString),
}
