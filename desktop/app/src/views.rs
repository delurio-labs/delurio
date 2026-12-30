//! The views of a folder's window: the text of the file in front, or the graph of the flow it is of
//! (F(desktop.local.edit) `showText`, `showGraph`). The graph is drawn from what the version that judges the file reads
//! (`delurio/model`), so it is never another flow than the findings are about.

use delurio_desktop_layout::{Flow, NotRead};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window,
    base::{Tab, Tabs},
    component::ActiveTheme as _,
    prelude::FluentBuilder as _,
    px,
};
use serde_json::json;

use crate::{pinned::Standing, window::MainView, words::words};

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
        if let Some(file) = self.front_file() {
            file.update(cx, |file, cx| file.show_view(view, cx));
        }
        self.read_flow(cx);
    }

    /// Has the graph view show the flow of the file in front as it is now. One question at a time.
    pub(crate) fn read_flow(&mut self, cx: &mut Context<'_, Self>) {
        if self.view != View::Graph {
            return;
        }
        if self.flow_asked.is_asked {
            self.flow_asked.again = true;
            return;
        }
        let Some((path, text, caret)) = self.caret(cx) else { return };
        let Some(graph) = self.front_file().and_then(|file| file.read(cx).graph().cloned()) else { return };
        let Some(language) = self.judge_of(&path).cloned() else {
            let words = match self.standing(cx).1.awaited() {
                Some(version) => words!("Views.waiting", version = version),
                None => words!("Problems.notChecked"),
            };
            return graph.update(cx, |graph, cx| graph.say(words, cx));
        };
        let asked = language.update(cx, |language, _| {
            language.see(&path, &text);
            language.ask_about_or_why(&path, "delurio/model", json!({ "position": caret }))
        });
        self.flow_asked.is_asked = true;
        cx.spawn(async move |view, cx| {
            let answer = asked.await;
            // a window closed meanwhile draws nothing
            let _ = view.update(cx, |view, cx| {
                view.flow_asked.is_asked = false;
                let standing = view.standing(cx).1;
                let flow = answer.map_err(SharedString::from).and_then(|answer| {
                    if answer.is_null() {
                        return Err(words!("Problems.notCheckedYet"));
                    }
                    Flow::read(answer).map_err(|error| match (error, standing.version()) {
                        (NotRead::OtherVersion(_), Some(version)) => words!("Views.outside", version = version),
                        (error, _) => error.to_string().into(),
                    })
                });
                graph.update(cx, |graph, cx| match flow {
                    Ok(flow) => {
                        graph.show(flow, cx);
                        if let Standing::BeforeLsp(version) = &standing {
                            graph.set_note(Some(words!("Views.beforeLsp", version = version)), cx);
                        }
                    }
                    Err(why) => graph.say(why, cx),
                });
                if std::mem::take(&mut view.flow_asked.again) {
                    view.read_flow(cx);
                }
            });
        })
        .detach();
    }
}
