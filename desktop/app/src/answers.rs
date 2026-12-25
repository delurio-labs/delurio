//! What the editor asks of the language server for the person: what a name is, where it is given, and what could stand at
//! the caret.

use std::rc::Rc;

use anyhow::Result;
use futures::future::join_all;
use gpui_kit::{
    App, Entity, Task, WeakEntity, Window,
    base::input::{CompletionProvider, DefinitionProvider, HoverProvider, ShowDocumentHandler},
    component::input::Rope,
};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionResponse, CompletionTextEdit, Hover, HoverContents, Location,
    LocationLink, ShowDocumentParams,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::{
    fold::{Fit, Typed},
    language::Language,
    panels::FilePanel,
    places,
    window::MainView,
};

/// How many of the names offered come with their words. The rest are reached by typing more of theirs.
const DESCRIBED: usize = 40;

/// The server's answers about one file, as the editor asks for them.
#[derive(Clone)]
struct Answers {
    language: WeakEntity<Language>,
    panel: WeakEntity<FilePanel>,
    file: String,
}

/// Has the editor of a file ask the folder's server, and open the files its answers lead to in `view`.
pub(crate) fn give(panel: &Entity<FilePanel>, language: &Entity<Language>, view: WeakEntity<MainView>, cx: &mut App) {
    let file = panel.read(cx).path().to_string();
    let answers = Rc::new(Answers { language: language.downgrade(), panel: panel.downgrade(), file });
    let editor = panel.read(cx).editor().clone();
    editor.update(cx, |editor, cx| {
        let lsp = editor.lsp_mut();
        lsp.hover_provider = Some(answers.clone());
        lsp.definition_provider = Some(answers.clone());
        lsp.completion_provider = Some(answers);
        lsp.show_document = Some(show_in(view));
        cx.notify();
    });
}

fn show_in(view: WeakEntity<MainView>) -> ShowDocumentHandler {
    Rc::new(move |place: &ShowDocumentParams, window: &mut Window, cx: &mut App| {
        let (view, uri, range) = (view.clone(), place.uri.clone(), place.selection);
        // once the editor that asks is free again: the place may be in it
        window.defer(cx, move |window, cx| {
            let _ = view.update(cx, |view, cx| view.go_to_place(uri.as_str(), range.unwrap_or_default(), window, cx));
        });
        true
    })
}

impl Answers {
    /// Asks the server about a place in the text on screen.
    fn ask<T: DeserializeOwned + 'static>(
        &self,
        what: &str,
        text: &Rope,
        byte: usize,
        cx: &mut App,
    ) -> Task<Option<T>> {
        let asked = self.language.update(cx, |language, _| {
            // a key asks before the edit it made is told
            language.see(&self.file, text);
            let place = json!({ "position": places::place_of(text, byte) });
            language.ask_about(&self.file, what, place)
        });
        let Ok(answer) = asked else { return Task::ready(None) };
        cx.spawn(async move |_| read(answer.await))
    }
}

/// The server's answer. It says null for none.
fn read<T: DeserializeOwned>(answer: Value) -> Option<T> {
    serde_json::from_value::<Option<T>>(answer).ok().flatten()
}

impl HoverProvider for Answers {
    fn hover(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<Result<Option<Hover>>> {
        let answer = self.ask::<Hover>("textDocument/hover", text, offset, cx);
        let (text, panel) = (text.clone(), self.panel.clone());
        cx.spawn(async move |cx| {
            let mut hover = answer.await;
            let words = hover.as_ref().and_then(|hover| match &hover.contents {
                HoverContents::Markup(words) => Some(words.value.clone()),
                _ => None,
            });
            // its file may be closed by now
            let _ = panel.update(cx, |panel, cx| panel.described(words.as_deref(), cx));
            if let Some(range) = hover.as_mut().and_then(|hover| hover.range.as_mut()) {
                *range = places::for_editor(&text, &places::bytes_of(&text, *range));
            }
            Ok(hover)
        })
    }
}

impl DefinitionProvider for Answers {
    fn definitions(&self, text: &Rope, offset: usize, _: &mut Window, cx: &mut App) -> Task<Result<Vec<LocationLink>>> {
        let answer = self.ask::<Vec<Location>>("textDocument/definition", text, offset, cx);
        let panel = self.panel.clone();
        cx.spawn(async move |cx| {
            let places = answer.await.unwrap_or_default();
            let _ = panel.update(cx, |panel, cx| panel.found_definitions(places.len(), cx));
            // the range stays as the server counts it: the file it is in may not be open yet
            let link = |place: Location| LocationLink {
                origin_selection_range: None,
                target_uri: place.uri,
                target_range: place.range,
                target_selection_range: place.range,
            };
            Ok(places.into_iter().map(link).collect())
        })
    }
}

impl CompletionProvider for Answers {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let answer = self.ask::<CompletionResponse>("textDocument/completion", text, offset, cx);
        let (text, language, panel) = (text.clone(), self.language.clone(), self.panel.clone());
        cx.spawn(async move |cx| {
            let items = match answer.await {
                Some(CompletionResponse::List(list)) => list.items,
                Some(CompletionResponse::Array(items)) => items,
                None => Vec::new(),
            };
            let mut items = fitting(items, &text, offset);
            let described = items.iter().take(DESCRIBED).map(|item| {
                let item = serde_json::to_value(item).unwrap_or_default();
                language.update(cx, |language, _| language.ask("completionItem/resolve", item)).ok()
            });
            let described: Vec<_> = described.flatten().collect();
            for (item, described) in items.iter_mut().zip(join_all(described).await) {
                if let Some(described) = read::<CompletionItem>(described) {
                    item.documentation = described.documentation;
                }
            }
            let _ = panel.update(cx, |panel, cx| {
                let names: Vec<_> = items.iter().map(|item| item.label.as_str()).collect();
                // while the server answered they may have typed on, and asked again
                if panel.caret(cx) == offset {
                    panel.offered(&names, cx);
                }
            });
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        // a word, or what the server names as coming before one; a line ended or text pasted asks for nothing
        let mut typed = new_text.chars();
        match (typed.next(), typed.next()) {
            (Some(c), None) => c.is_alphanumeric() || matches!(c, ':' | ' ' | '.' | '_' | '-'),
            _ => false,
        }
    }
}

/// Those of the names that go on from what is typed, those that begin with it first, with their places as the editor
/// counts them. None when all of the one name left is typed: there is nothing to choose, and Enter ends the line.
fn fitting(items: Vec<CompletionItem>, text: &Rope, caret: usize) -> Vec<CompletionItem> {
    let (mut first, mut then) = (Vec::new(), Vec::new());
    for mut item in items {
        let Some(CompletionTextEdit::Edit(edit)) = &mut item.text_edit else { continue };
        let bytes = places::bytes_of(text, edit.range);
        let typed = text.slice(bytes.start..caret.clamp(bytes.start, bytes.end)).to_string();
        edit.range = places::for_editor(text, &bytes);
        match Typed::new(&typed).fit(&item.label) {
            Some(Fit::Whole) => first.push((item, true)),
            Some(Fit::Start) => first.push((item, false)),
            Some(Fit::Inside) => then.push((item, false)),
            None => {}
        }
    }
    first.append(&mut then);
    if let [(_, true)] = first.as_slice() {
        return Vec::new();
    }
    first.into_iter().map(|(item, _)| item).collect()
}
