//! graph.js: `load`, and the readers of a graph's parts (graph.ts).

use delurio_core::graph::{
    self, CHECKABLE, Graph, OPENER, State, Ui, UiNode, alternatives, focus_after_walked, humanize, is_dialog, shown_in,
    title_of, transition_path,
};
use delurio_core::js::{self, Object, Value};
use napi::bindgen_prelude::*;
use napi_derive::napi;

use crate::conv::{ReadOut, exister, json, ok, parse, parse_opt, reader};
use crate::model::{NativeExploration, NativeModel};

/// a graph the addon holds for the JavaScript object it was read into (js/internal.js keeps the pair)
#[napi]
pub struct NativeGraph {
    pub(crate) g: Graph,
}

#[napi]
impl NativeGraph {
    /// a graph object a caller built (a copy of a loaded one, say), read from its JSON
    #[napi(constructor)]
    pub fn new(text: String) -> Result<Self> {
        let v = parse(&text)?;
        let field = |k: &str| v.get(k).cloned().unwrap_or(Value::Null);
        let dir = v.get("dir").map(js::to_js_string).unwrap_or_default();
        // the catalog's locale, where a caller lent the graph another one's catalog (`{ ...g, catalog, locale }`)
        let locale = v.get("locale").and_then(Value::as_str).map(str::to_string);
        Ok(NativeGraph { g: Graph { dir, flow: field("flow"), ui: field("ui"), catalog: field("catalog"), locale } })
    }

    /// the graph as the object `load` gave
    #[napi]
    pub fn json(&self) -> Result<String> {
        let mut o = Object::new();
        o.insert("dir", Value::from(self.g.dir.as_str()));
        o.insert("flow", self.g.flow.clone());
        o.insert("ui", self.g.ui.clone());
        o.insert("catalog", self.g.catalog.clone());
        if let Some(l) = &self.g.locale {
            o.insert("locale", Value::from(l.as_str()));
        }
        json(&Value::Object(o))
    }
}

/// any value of a graph file the addon holds for its JavaScript object (a flow, read once for many calls)
#[napi]
pub struct NativeValue {
    pub(crate) v: Value,
}

#[napi]
impl NativeValue {
    #[napi(constructor)]
    pub fn new(text: String) -> Result<Self> {
        Ok(NativeValue { v: parse(&text)? })
    }
}

/// OPENER and CHECKABLE
#[napi]
pub fn graph_constants() -> Result<String> {
    let mut o = Object::new();
    o.insert("OPENER", Value::from(OPENER));
    o.insert("CHECKABLE", Value::Array(CHECKABLE.iter().map(|s| Value::from(*s)).collect()));
    json(&Value::Object(o))
}

/// `load(dir, read, exists)`
#[napi]
pub fn load(dir: String, read: Function<String, ReadOut>, exists: Function<String, u32>) -> Result<NativeGraph> {
    let read = reader(&read);
    let exists = exister(&exists);
    ok(graph::load_with(&dir, &read, &exists)).map(|g| NativeGraph { g })
}

/// `alternatives(spec)`, as JSON
#[napi]
pub fn alternatives_of(spec: Option<String>) -> Result<String> {
    let spec = parse_opt(spec)?.unwrap_or(Value::Null);
    // `alternatives(undefined)` is `[undefined]` in the TypeScript: a list of one item that is no transition
    let out: Vec<Value> = alternatives(&spec).iter().map(|t| t.to_value()).collect();
    json(&out)
}

/// `titleOf(flow, state)`
#[napi]
pub fn title_of_state(flow: &NativeValue, state: String) -> String {
    title_of(graph::Flow(&flow.v), &state)
}

#[napi(js_name = "humanize")]
pub fn humanize_id(id: String) -> String {
    humanize(&id)
}

/// `maskedNodes(g, mask)`: the nodes a recording masks, those that hold a field of the flow's domain whose sensitivity
/// `mask` names (SPEC.md §4, §7), the domain looked up beside the graph as `check` finds it; graph.js checks `mask`
#[napi]
pub fn masked_nodes_of(g: &NativeGraph, mask: Vec<String>) -> Vec<String> {
    let domain = delurio_core::changes::flow_domain(&g.g, None);
    let mask: Vec<&str> = mask.iter().map(String::as_str).collect();
    delurio_core::holds::masked_nodes(&g.g, domain.as_ref(), &mask)
}

/// `catalogWords(g, key, values, locale)`: what a key's message shows with the values a walk has, as JSON:
/// `{ "text": .. }`, `{ "pattern": .. }` (a JavaScript regular expression's source), or null where the catalog has no
/// such message (SPEC.md §4, Catalog)
#[napi]
pub fn catalog_words_of(g: &NativeGraph, key: String, values: String, locale: Option<String>) -> Result<String> {
    let values = parse(&values)?;
    let empty = Object::new();
    let values = values.as_object().unwrap_or(&empty);
    let out = match delurio_core::message::catalog_words(&g.g, &key, values, locale.as_deref()) {
        None => Value::Null,
        Some(w) => {
            let mut o = Object::new();
            match w {
                delurio_core::message::Words::Text(t) => o.insert("text", Value::from(t.as_str())),
                delurio_core::message::Words::Pattern(p) => o.insert("pattern", Value::from(p.as_str())),
            };
            Value::Object(o)
        }
    };
    json(&out)
}

/// `thenEntry(then, effect, before)`: the entry of a scenario's `then` for the time a walk applies `effect` after
/// `before` times, as JSON, or null (SPEC.md §7)
#[napi]
pub fn then_entry_of(then: Option<String>, effect: String, before: u32) -> Result<String> {
    let then = parse_opt(then)?;
    let entry = delurio_core::then::then_entry(then.as_ref(), &effect, before as usize);
    json(&entry.map_or(Value::Null, |o| Value::Object(o.clone())))
}

/// `thenEntries(then, effect)`: every entry a scenario's `then` gives an effect, as JSON
#[napi]
pub fn then_entries_of(then: Option<String>, effect: String) -> Result<String> {
    let then = parse_opt(then)?;
    let out: Vec<Value> = delurio_core::then::then_entries(then.as_ref(), &effect)
        .into_iter()
        .map(|o| Value::Object(o.clone()))
        .collect();
    json(&out)
}

/// `thenProblems(g, then)`: what a scenario's `then` names that the graph's flow does not have, as JSON
/// (`[{ path, message }]`, SPEC.md §7)
#[napi]
pub fn then_problems_of(g: &NativeGraph, then: String) -> Result<String> {
    let then = parse(&then)?;
    let out: Vec<Value> = delurio_core::then::then_problems(g.g.flow(), &then)
        .into_iter()
        .map(|p| {
            let mut o = Object::new();
            o.insert("path", Value::Array(p.path.iter().map(|s| Value::from(s.as_str())).collect()));
            o.insert("message", Value::from(p.message.as_str()));
            Value::Object(o)
        })
        .collect();
    json(&out)
}

/// `shownIn(n, state)`
#[napi]
pub fn shown_in_state(node: String, state: String) -> Result<bool> {
    let n = parse(&node)?;
    Ok(shown_in(UiNode(&n), &state))
}

/// `isDialog(n)`
#[napi]
pub fn is_dialog_node(node: Option<String>) -> Result<bool> {
    let n = parse_opt(node)?;
    Ok(is_dialog(n.as_ref().filter(|v| v.is_object()).map(UiNode)))
}

/// `isModal(n)`: a dialog that makes the rest of the page absent while it is shown
#[napi]
pub fn is_modal_node(node: Option<String>) -> Result<bool> {
    let n = parse_opt(node)?;
    Ok(delurio_core::graph::is_modal(n.as_ref().filter(|v| v.is_object()).map(UiNode)))
}

/// `modalDialogs(g, m, ex)`: the graph's modal dialogs and the nodes outside them, as JSON `{ dialogs, outside }`
/// (SPEC.md §4): over the situations of `ex` where it is given, else over every situation the flow reaches, walked as
/// `check` walks it
#[napi]
pub fn modal_dialogs_of(g: &NativeGraph, m: &NativeModel, ex: Option<&NativeExploration>) -> Result<String> {
    let modal = match ex {
        Some(ex) => delurio_core::modal::Modal::new(&g.g, &m.m, &ex.ex),
        None => ok(delurio_core::modal::Modal::of_flow(&g.g, &m.m))?,
    };
    let mut o = Object::new();
    let list = |xs: Vec<&str>| Value::Array(xs.into_iter().map(Value::from).collect());
    o.insert("dialogs", list(modal.dialogs()));
    o.insert("outside", list(modal.outside_nodes()));
    json(&Value::Object(o))
}

/// `modalAbsent(g, m, modal, state, ctx)`: the first modal dialog a situation shows and the nodes of `outside` it
/// makes absent there, those the state shows by their `in` and `unless`, as JSON `{ dialog, absent }`; null where the
/// situation shows no modal dialog
#[napi]
pub fn modal_absent_of(
    g: &NativeGraph,
    m: &NativeModel,
    outside: Vec<String>,
    state: String,
    ctx: Uint16Array,
) -> Result<String> {
    let ex = delurio_core::model::Exploration::default();
    let modal = delurio_core::modal::Modal::new(&g.g, &m.m, &ex);
    let Some(dialog) = modal.shown_modal(&state, &ctx) else { return json(&Value::Null) };
    let ui = g.g.ui();
    let absent: Vec<Value> = outside
        .iter()
        .filter(|id| ui.node(id).is_some_and(|n| shown_in(n, &state)))
        .map(|id| Value::from(id.as_str()))
        .collect();
    let mut o = Object::new();
    o.insert("dialog", Value::from(dialog));
    o.insert("absent", Value::Array(absent));
    json(&Value::Object(o))
}

/// `focusAfter(ui, from, to, pressed, gone, absent)`, as JSON (null when nothing has the focus)
#[napi]
pub fn focus_after_step(
    ui: String,
    from: Option<String>,
    to: String,
    pressed: Option<String>,
    gone: Option<Vec<String>>,
    absent: Option<Vec<String>>,
) -> Result<String> {
    let ui = parse(&ui)?;
    let gone: Vec<&str> = gone.iter().flatten().map(String::as_str).collect();
    let absent: Vec<&str> = absent.iter().flatten().map(String::as_str).collect();
    match focus_after_walked(Ui(&ui), from.as_deref(), &to, pressed.as_deref(), &gone, &absent) {
        Some(f) => json(&f),
        None => Ok("null".into()),
    }
}

/// `transitionPath(state, st, event, i)`
#[napi]
pub fn transition_path_of(state: String, st: String, event: Option<String>, i: u32) -> Result<Vec<String>> {
    let st = parse(&st)?;
    Ok(transition_path(&state, State(&st), event.as_deref(), i as usize))
}
