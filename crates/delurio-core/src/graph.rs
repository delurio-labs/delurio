//! A graph as `load` reads it from its folder: flow.yaml, ui.yaml and the catalog ui.yaml names (SPEC.md §2-§4). The
//! port of graph.ts. The files' values are kept as they were read (`Value`), every key included, and read through the
//! views below (`Flow`, `State`, `Transition`, `Ui`, `UiNode`, `Label`, `UiEdge`), which give a key of the wrong type
//! as absent: the `schema` rule reports such a file, and the other rules read it as if the key were not there.

use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::error::{Error, ErrorKind, ErrorPlace, Result};
use crate::expr::{identifiers, parse_expr, reads_too_much};
use crate::js::{self, Object, Value};
use crate::nodepath;
use crate::sources;
use crate::yaml::{line_and_column, read_yaml};

/// a flow, its screens and their words
#[derive(Debug, Clone, PartialEq)]
pub struct Graph {
    pub dir: String,
    pub flow: Value,
    pub ui: Value,
    pub catalog: Value,
    /// the language the catalog is in, whose plural rules its messages read (SPEC.md §4, Catalog): None for the catalog
    /// ui.yaml names, whose file is named by its locale; a caller that lends the graph another locale's catalog says
    /// which
    pub locale: Option<String>,
}

impl Graph {
    pub fn flow(&self) -> Flow<'_> {
        Flow(&self.flow)
    }
    pub fn ui(&self) -> Ui<'_> {
        Ui(&self.ui)
    }
    /// the catalog's message for a key, when it is a string
    pub fn message(&self, key: &str) -> Option<&str> {
        self.catalog.get_str(key)
    }
    /// the locale of the catalog: `locale` when it is given, else the name of the catalog's file (`catalog/tr.json`
    /// is `tr`)
    pub fn catalog_locale(&self) -> String {
        if let Some(l) = &self.locale {
            return l.clone();
        }
        let file = nodepath::basename(self.ui().catalog().unwrap_or(""));
        file.strip_suffix(".json").unwrap_or(&file).to_string()
    }
    /// the catalog's file, from the graph's folder: the one ui.yaml names, or, for another locale's catalog, the file
    /// of that locale beside it
    pub fn catalog_file(&self) -> String {
        let named = self.ui().catalog().unwrap_or("").to_string();
        match &self.locale {
            None => named,
            Some(l) => nodepath::join(&[&nodepath::dirname(&named), &format!("{l}.json")]),
        }
    }
}

/// the strings of a list value; a value that is no list is an empty one, an item that is no string is left out
pub fn strings(v: Option<&Value>) -> Vec<&str> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}

/// `v ?? fallback` read as a string: the value when it is a string
fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get_str(key)
}

/// a key's value unless it is null: what `x.key ?? ...` reads
pub fn given<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key).filter(|x| !x.is_null())
}

#[derive(Debug, Clone, Copy)]
pub struct Flow<'a>(pub &'a Value);

impl<'a> Flow<'a> {
    pub fn value(&self) -> &'a Value {
        self.0
    }
    pub fn id(&self) -> Option<&'a str> {
        str_of(self.0, "id")
    }
    /// the id as a template literal writes it (`undefined` when there is none)
    pub fn id_text(&self) -> String {
        self.0.get("id").map_or_else(|| "undefined".to_string(), js::to_js_string)
    }
    pub fn title(&self) -> Option<&'a str> {
        str_of(self.0, "title")
    }
    pub fn status(&self) -> Option<&'a str> {
        str_of(self.0, "status")
    }
    pub fn summary(&self) -> Option<&'a str> {
        str_of(self.0, "summary")
    }
    pub fn domain(&self) -> Option<&'a str> {
        str_of(self.0, "domain")
    }
    pub fn initial(&self) -> Option<&'a str> {
        str_of(self.0, "initial")
    }
    /// `flow.states`
    pub fn states_object(&self) -> Option<&'a Object> {
        self.0.get_object("states")
    }
    /// `Object.entries(flow.states)`; after `load`, every state is a map
    pub fn states(&self) -> impl Iterator<Item = (&'a str, State<'a>)> + 'a {
        self.states_object().into_iter().flat_map(|o| o.iter().map(|(k, v)| (k.as_str(), State(v))))
    }
    /// `Object.keys(flow.states)`
    pub fn state_names(&self) -> Vec<&'a str> {
        self.states_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default()
    }
    /// `flow.states[name]`
    pub fn state(&self, name: &str) -> Option<State<'a>> {
        self.states_object().and_then(|o| o.get(name)).map(State)
    }
    pub fn has_state(&self, name: &str) -> bool {
        self.state(name).is_some()
    }
    /// `flow.context` (an object after `load`)
    pub fn context(&self) -> impl Iterator<Item = (&'a str, ContextVar<'a>)> + 'a {
        self.0.get_object("context").into_iter().flat_map(|o| o.iter().map(|(k, v)| (k.as_str(), ContextVar(v))))
    }
    pub fn context_var(&self, name: &str) -> Option<ContextVar<'a>> {
        self.0.get_object("context").and_then(|o| o.get(name)).map(ContextVar)
    }
    pub fn has_context_var(&self, name: &str) -> bool {
        self.0.get_object("context").is_some_and(|o| o.contains_key(name))
    }
    /// `flow.guards`: guard name -> expression
    pub fn guards(&self) -> impl Iterator<Item = (&'a str, &'a Value)> + 'a {
        self.0.get_object("guards").into_iter().flat_map(|o| o.iter().map(|(k, v)| (k.as_str(), v)))
    }
    pub fn guard(&self, name: &str) -> Option<&'a Value> {
        self.0.get_object("guards").and_then(|o| o.get(name))
    }
    pub fn has_guard(&self, name: &str) -> bool {
        self.0.get_object("guards").is_some_and(|o| o.contains_key(name))
    }
    /// `flow.effects`
    pub fn effects(&self) -> impl Iterator<Item = (&'a str, Effect<'a>)> + 'a {
        self.0.get_object("effects").into_iter().flat_map(|o| o.iter().map(|(k, v)| (k.as_str(), Effect(v))))
    }
    pub fn effect(&self, name: &str) -> Option<Effect<'a>> {
        self.0.get_object("effects").and_then(|o| o.get(name)).map(Effect)
    }
    /// `flow.assertions ?? []`
    pub fn assertions(&self) -> Vec<&'a Value> {
        self.0.get_array("assertions").map(|a| a.iter().collect()).unwrap_or_default()
    }
    /// `flow.main`: a list of events, or `{ given, events }`
    pub fn main(&self) -> Option<&'a Value> {
        self.0.get("main")
    }
    pub fn decisions(&self) -> Option<&'a Object> {
        self.0.get_object("decisions")
    }
    pub fn scope(&self) -> Option<&'a Value> {
        self.0.get("scope")
    }
}

#[derive(Debug, Clone, Copy)]
pub struct State<'a>(pub &'a Value);

impl<'a> State<'a> {
    pub fn value(&self) -> &'a Value {
        self.0
    }
    pub fn title(&self) -> Option<&'a str> {
        str_of(self.0, "title")
    }
    pub fn description(&self) -> Option<&'a str> {
        str_of(self.0, "description")
    }
    /// `type`
    pub fn kind(&self) -> Option<&'a str> {
        str_of(self.0, "type")
    }
    pub fn is_final(&self) -> bool {
        self.kind() == Some("final")
    }
    /// `invoke` (any value: `st.invoke === undefined` asks whether the key is there)
    pub fn invoke(&self) -> Option<&'a Value> {
        self.0.get("invoke")
    }
    /// `Object.entries(st.on ?? {})`: event -> its transition spec
    pub fn on(&self) -> Vec<(&'a str, &'a Value)> {
        self.0.get_object("on").map(|o| o.iter().map(|(k, v)| (k.as_str(), v)).collect()).unwrap_or_default()
    }
    pub fn on_event(&self, event: &str) -> Option<&'a Value> {
        self.0.get_object("on").and_then(|o| o.get(event))
    }
    /// `st.always ?? []`
    pub fn always(&self) -> Vec<Transition<'a>> {
        self.0.get_array("always").map(|a| a.iter().map(Transition::of).collect()).unwrap_or_default()
    }
    pub fn redirect(&self) -> Option<&'a str> {
        str_of(self.0, "redirect")
    }
    pub fn code(&self) -> Option<&'a str> {
        str_of(self.0, "code")
    }
    pub fn carries(&self) -> Vec<&'a str> {
        strings(self.0.get("carries"))
    }
    pub fn leaves_page(&self) -> bool {
        self.0.get("leavesPage").and_then(Value::as_bool) == Some(true)
    }
    pub fn by(&self) -> Option<&'a str> {
        str_of(self.0, "by")
    }
    pub fn goal(&self) -> bool {
        self.0.get("goal").and_then(Value::as_bool) == Some(true)
    }
    pub fn includes(&self) -> Vec<&'a str> {
        strings(self.0.get("includes"))
    }
    pub fn response(&self) -> Option<&'a Object> {
        self.0.get_object("response")
    }
    pub fn source(&self) -> Option<&'a str> {
        str_of(self.0, "source")
    }
    /// `st.source !== undefined`
    pub fn has_source(&self) -> bool {
        self.0.get("source").is_some()
    }
}

/// one way out of a state: `alternatives` of graph.ts gives a string spec as `{ target }`
#[derive(Debug, Clone, Copy)]
pub enum Transition<'a> {
    Target(&'a str),
    Full(&'a Value),
}

impl<'a> Transition<'a> {
    pub fn of(v: &'a Value) -> Self {
        match v {
            Value::String(s) => Transition::Target(s),
            _ => Transition::Full(v),
        }
    }
    pub fn target(&self) -> Option<&'a str> {
        match self {
            Transition::Target(t) => Some(t),
            Transition::Full(v) => v.get_str("target"),
        }
    }
    /// the target as a template literal writes it, and the key `flow.states[w.target]` looks up
    pub fn target_text(&self) -> String {
        match self {
            Transition::Target(t) => (*t).to_string(),
            Transition::Full(v) => v.get("target").map_or_else(|| "undefined".to_string(), js::to_js_string),
        }
    }
    fn field(&self, key: &str) -> Option<&'a Value> {
        match self {
            Transition::Target(_) => None,
            Transition::Full(v) => v.get(key),
        }
    }
    pub fn guard(&self) -> Option<&'a str> {
        self.field("guard").and_then(Value::as_str)
    }
    pub fn effect(&self) -> Vec<&'a str> {
        strings(self.field("effect"))
    }
    pub fn say(&self) -> Option<&'a str> {
        self.field("say").and_then(Value::as_str)
    }
    /// `starts` (any value: `w.starts === undefined` asks whether the key is there)
    pub fn starts(&self) -> Option<&'a Value> {
        self.field("starts")
    }
    /// the transition as JavaScript holds it after `alternatives`: `{ target }` for a string spec
    pub fn to_value(&self) -> Value {
        match self {
            Transition::Target(t) => Value::Object(Object::from_iter([("target", Value::from(*t))])),
            Transition::Full(v) => (*v).clone(),
        }
    }
}

/// `alternatives(spec)`: a spec's transitions, a list of alternatives or one
pub fn alternatives(spec: &Value) -> Vec<Transition<'_>> {
    match spec {
        Value::Array(items) => items.iter().map(Transition::of).collect(),
        v => vec![Transition::of(v)],
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ContextVar<'a>(pub &'a Value);

impl<'a> ContextVar<'a> {
    pub fn value(&self) -> &'a Value {
        self.0
    }
    /// `values`: scalars
    pub fn values(&self) -> Vec<&'a Value> {
        self.0.get_array("values").map(|a| a.iter().collect()).unwrap_or_default()
    }
    /// `initial`: `any` or a scalar
    pub fn initial(&self) -> Option<&'a Value> {
        self.0.get("initial")
    }
    /// `say`: value -> plain words
    pub fn say(&self) -> Option<&'a Object> {
        self.0.get_object("say")
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Effect<'a>(pub &'a Value);

impl<'a> Effect<'a> {
    pub fn set(&self) -> Option<&'a Object> {
        self.0.get_object("set")
    }
    pub fn havoc(&self) -> Vec<&'a str> {
        strings(self.0.get("havoc"))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Ui<'a>(pub &'a Value);

impl<'a> Ui<'a> {
    pub fn value(&self) -> &'a Value {
        self.0
    }
    /// the flow has no screens and no ui.yaml
    pub fn absent(&self) -> bool {
        self.0.get("absent").and_then(Value::as_bool) == Some(true)
    }
    pub fn id(&self) -> Option<&'a str> {
        str_of(self.0, "id")
    }
    pub fn catalog(&self) -> Option<&'a str> {
        str_of(self.0, "catalog")
    }
    pub fn kit(&self) -> Option<&'a str> {
        str_of(self.0, "kit")
    }
    /// `ui.kit !== undefined`
    pub fn has_kit(&self) -> bool {
        self.0.get("kit").is_some()
    }
    pub fn samples(&self) -> Option<&'a Object> {
        self.0.get_object("samples")
    }
    pub fn sample(&self, name: &str) -> Option<&'a Value> {
        self.samples().and_then(|o| o.get(name))
    }
    /// the rows the samples give a repeat's data (`samples.<data path>`, a list of maps of fields, SPEC.md §4): None
    /// when they give none, or an empty list, and the node is drawn once
    pub fn rows(&self, data: &str) -> Option<&'a [Value]> {
        self.sample(data).and_then(Value::as_array).filter(|rows| !rows.is_empty()).map(Vec::as_slice)
    }
    pub fn nodes_object(&self) -> Option<&'a Object> {
        self.0.get_object("nodes")
    }
    /// `Object.entries(ui.nodes)`
    pub fn nodes(&self) -> impl Iterator<Item = (&'a str, UiNode<'a>)> + 'a {
        self.nodes_object().into_iter().flat_map(|o| o.iter().map(|(k, v)| (k.as_str(), UiNode(v))))
    }
    /// `ui.nodes[id]`
    pub fn node(&self, id: &str) -> Option<UiNode<'a>> {
        self.nodes_object().and_then(|o| o.get(id)).map(UiNode)
    }
    pub fn locales(&self) -> Vec<&'a str> {
        strings(self.0.get("locales"))
    }
    /// `ui.changes`
    pub fn changes(&self) -> Option<&'a Value> {
        self.0.get("changes")
    }
    /// `ui.task`
    pub fn task(&self) -> Option<&'a Value> {
        self.0.get("task")
    }
    /// `ui.focus`: state -> a target, or a list of targets (`focus_targets`)
    pub fn focus(&self) -> Option<&'a Object> {
        self.0.get_object("focus")
    }
    /// `ui.edges ?? []`
    pub fn edges(&self) -> Vec<UiEdge<'a>> {
        self.0.get_array("edges").map(|a| a.iter().map(UiEdge).collect()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct UiNode<'a>(pub &'a Value);

impl<'a> UiNode<'a> {
    /// `whenGone`, on a node that sends an event: the node, or the list of nodes of which the first drawn, that has the
    /// focus when this node was pressed and the state the flow lands in no longer draws it (SPEC.md §4, a pressed node
    /// that is gone)
    pub fn when_gone(&self) -> Vec<FocusTo> {
        focus_targets(self.0.get("whenGone"), false).into_iter().map(|(_, t)| t).collect()
    }
    /// `whenStays`, on a node that sends an event: the node, or the list of nodes of which the first drawn, that has the
    /// focus when this node was pressed and the state the flow lands in still draws it (SPEC.md §4, a pressed node that
    /// stays), such as the first row Show older added
    pub fn when_stays(&self) -> Vec<FocusTo> {
        focus_targets(self.0.get("whenStays"), false).into_iter().map(|(_, t)| t).collect()
    }
    pub fn value(&self) -> &'a Value {
        self.0
    }
    /// `type`
    pub fn kind(&self) -> Option<&'a str> {
        str_of(self.0, "type")
    }
    pub fn component(&self) -> Option<&'a str> {
        str_of(self.0, "component")
    }
    pub fn role(&self) -> Option<&'a str> {
        str_of(self.0, "role")
    }
    pub fn intent(&self) -> Option<&'a str> {
        str_of(self.0, "intent")
    }
    pub fn name(&self) -> Option<Label<'a>> {
        self.0.get("name").filter(|v| v.is_object()).map(Label)
    }
    pub fn text(&self) -> Option<Label<'a>> {
        self.0.get("text").filter(|v| v.is_object()).map(Label)
    }
    pub fn value_label(&self) -> Option<Label<'a>> {
        self.0.get("value").filter(|v| v.is_object()).map(Label)
    }
    /// `in`
    pub fn in_states(&self) -> Vec<&'a str> {
        strings(self.0.get("in"))
    }
    pub fn unless(&self) -> Vec<&'a str> {
        strings(self.0.get("unless"))
    }
    pub fn when(&self) -> Option<&'a str> {
        str_of(self.0, "when")
    }
    pub fn disabled_in(&self) -> Vec<&'a str> {
        strings(self.0.get("disabledIn"))
    }
    /// `readOnlyIn`: the states where a field is shown read-only, keeping its value and its focus (SPEC.md §4)
    pub fn read_only_in(&self) -> Vec<&'a str> {
        strings(self.0.get("readOnlyIn"))
    }
    pub fn disabled_when(&self) -> Option<&'a str> {
        str_of(self.0, "disabledWhen")
    }
    pub fn emits(&self) -> Option<&'a str> {
        str_of(self.0, "emits")
    }
    pub fn initial_focus(&self) -> Option<&'a str> {
        str_of(self.0, "initialFocus")
    }
    /// `yieldsFocus: true`: the node takes the focus, by whichever rule gives it, only where the focus is on nothing or
    /// on this graph's own screen, and leaves it where an element of another's screen holds it (SPEC.md §4, a node that
    /// yields to the focus another screen placed)
    pub fn yields_focus(&self) -> bool {
        matches!(self.0.get("yieldsFocus"), Some(Value::Bool(true)))
    }
    pub fn repeat(&self) -> Option<&'a str> {
        str_of(self.0, "repeat")
    }
    pub fn frame(&self) -> Option<&'a str> {
        str_of(self.0, "frame")
    }
    /// `checked`: true / false, or an expression over the context
    pub fn checked(&self) -> Option<&'a Value> {
        self.0.get("checked")
    }
    pub fn script(&self) -> Option<&'a str> {
        str_of(self.0, "script")
    }
    pub fn source(&self) -> Option<&'a str> {
        str_of(self.0, "source")
    }
    /// any key, as it was read
    pub fn get(&self, key: &str) -> Option<&'a Value> {
        self.0.get(key)
    }
    /// `tone`: one of the words, or the words each with the expression over the context under which the node takes it,
    /// in their order; a word that is none of them, or an expression that is no string, is passed over (the schema's to
    /// report)
    pub fn tone(&self) -> Option<Tone<'a>> {
        match self.0.get("tone")? {
            Value::String(w) => TONES.contains(&w.as_str()).then_some(Tone::Fixed(w.as_str())),
            Value::Object(o) => Some(Tone::When(
                o.iter()
                    .filter_map(|(w, e)| Some((w.as_str(), e.as_str()?)))
                    .filter(|(w, _)| TONES.contains(w))
                    .collect(),
            )),
            _ => None,
        }
    }
}

/// the words a node's `tone` takes (SPEC.md §4): how it looks, never all it says (WCAG 2.2, 1.4.1 Use of Color)
pub const TONES: [&str; 5] = ["neutral", "info", "success", "warning", "danger"];

/// a node's `tone`: one word in every state that shows it, or the first word whose expression holds there
#[derive(Debug, Clone, PartialEq)]
pub enum Tone<'a> {
    Fixed(&'a str),
    When(Vec<(&'a str, &'a str)>),
}

/// a node's words: a catalog key and its params, the node that labels it, a literal, or one of several keys
#[derive(Debug, Clone, Copy)]
pub struct Label<'a>(pub &'a Value);

impl<'a> Label<'a> {
    pub fn value(&self) -> &'a Value {
        self.0
    }
    pub fn key(&self) -> Option<&'a str> {
        str_of(self.0, "key")
    }
    pub fn params(&self) -> Option<&'a Object> {
        self.0.get_object("params")
    }
    pub fn labelled_by(&self) -> Option<&'a str> {
        str_of(self.0, "labelledBy")
    }
    pub fn literal(&self) -> Option<&'a str> {
        str_of(self.0, "literal")
    }
    /// `literal !== undefined`
    pub fn has_literal(&self) -> bool {
        self.0.get("literal").is_some()
    }
    pub fn one_of(&self) -> Option<Vec<&'a str>> {
        self.0.get("oneOf").filter(|v| v.is_array()).map(|v| strings(Some(v)))
    }
}

/// where a returnsFocus gives the focus back: one node, any of a list, or the node that opened the dialog
#[derive(Debug, Clone, PartialEq)]
pub enum FocusTarget<'a> {
    One(&'a str),
    Any(Vec<&'a str>),
}

#[derive(Debug, Clone, Copy)]
pub struct UiEdge<'a>(pub &'a Value);

fn pair(v: Option<&Value>) -> Option<(&str, &str)> {
    let a = v?.as_array()?;
    Some((a.first()?.as_str()?, a.get(1)?.as_str()?))
}

impl<'a> UiEdge<'a> {
    pub fn value(&self) -> &'a Value {
        self.0
    }
    pub fn labelled_by(&self) -> Option<(&'a str, &'a str)> {
        pair(self.0.get("labelledBy"))
    }
    pub fn triggers(&self) -> Option<(&'a str, &'a str)> {
        pair(self.0.get("triggers"))
    }
    /// `returnsFocus: [dialog, target]`
    pub fn returns_focus(&self) -> Option<(&'a str, FocusTarget<'a>)> {
        let a = self.0.get("returnsFocus")?.as_array()?;
        let dialog = a.first()?.as_str()?;
        let target = match a.get(1)? {
            Value::String(s) => FocusTarget::One(s),
            Value::Array(items) => FocusTarget::Any(items.iter().filter_map(Value::as_str).collect()),
            _ => return None,
        };
        Some((dialog, target))
    }
    /// `whenGone`, on a `returnsFocus` edge: the node, or the list of nodes of which the first drawn, that has the
    /// focus when the dialog closes and the node its `returnsFocus` names is no longer drawn (SPEC.md §4, each
    /// dialog's own node where its opener is gone; a list of nodes, the first drawn). An item that is no name is the
    /// schema's to say, and is passed over.
    pub fn when_gone(&self) -> Vec<FocusTo> {
        focus_targets(self.0.get("whenGone"), false).into_iter().map(|(_, t)| t).collect()
    }
}

/// where the focus may go (SPEC.md §4, Focus): a node; or, in an object, a row of a repeat node (`row: firstAdded`, the
/// first row the step that led to the move added) or, in a node that holds another flow's screen, the node that flow
/// gives the focus to as that screen opens (`drawn: initialFocus`)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusTo {
    pub node: String,
    pub row: Option<String>,
    pub drawn: Option<String>,
}

impl FocusTo {
    /// the focus given to it, by `by`, from `from`
    pub fn given(&self, by: FocusBy, from: Option<&str>) -> FocusAfter {
        FocusAfter {
            node: self.node.clone(),
            by,
            from: from.map(str::to_string),
            row: self.row.clone(),
            drawn: self.drawn.clone(),
            yields: false,
        }
    }
}

/// The targets of a focus value, each with its place in the list (0 for one target): one target, or a list of them in
/// order, of which the first drawn has the focus (SPEC.md §4, a list of nodes, the first drawn). A target is a node's
/// name, or an object with its `node` and a `row` or a `drawn`; an item that is neither is the schema's to say, and is
/// passed over, but where `text` holds (a `focus.<state>`, which read any value as its text before), a value that is
/// not a list is read as its text.
pub fn focus_targets(v: Option<&Value>, text: bool) -> Vec<(usize, FocusTo)> {
    let one = |v: &Value| -> Option<FocusTo> {
        match v {
            Value::String(n) => Some(FocusTo { node: n.clone(), row: None, drawn: None }),
            Value::Object(o) => {
                let node = o.get("node").and_then(Value::as_str)?;
                let key = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
                Some(FocusTo { node: node.to_string(), row: key("row"), drawn: key("drawn") })
            }
            _ => None,
        }
    };
    match v {
        None => Vec::new(),
        Some(Value::Array(items)) => items.iter().enumerate().filter_map(|(j, x)| one(x).map(|t| (j, t))).collect(),
        Some(x) => match one(x) {
            Some(t) => vec![(0, t)],
            None if text => vec![(0, FocusTo { node: js::to_js_string(x), row: None, drawn: None })],
            None => Vec::new(),
        },
    }
}

/// in a returnsFocus, the node that was pressed to open the dialog, whichever it is (SPEC.md §4); no node is called so
pub const OPENER: &str = "opener";

/// the roles whose node may say whether it is `checked` (WAI-ARIA 1.2: the roles that support aria-checked)
pub const CHECKABLE: [&str; 6] = ["checkbox", "menuitemcheckbox", "menuitemradio", "option", "radio", "switch"];

/// the field a name reads of the row a repeat node is drawn for, or pressed with: `row.<field>` (SPEC.md §4)
pub fn row_field(name: &str) -> Option<&str> {
    name.strip_prefix("row.").filter(|f| !f.is_empty() && !f.contains('.'))
}

/// the places among the rows a repeat node's `disabledWhen` may read (SPEC.md §4): the first row, the last, and the
/// row's number, from 1
pub const ROW_PLACES: [&str; 3] = ["repeat.first", "repeat.last", "repeat.index"];

/// whether a name reads the place of the row a repeat node is drawn for among the rows it draws (`repeat.first`,
/// `repeat.last`, `repeat.index`; SPEC.md §4)
pub fn is_row_place(name: &str) -> bool {
    ROW_PLACES.contains(&name)
}

/// a page node drawn over another page, whose closing `returnsFocus` may give the focus back (SPEC.md §4)
pub fn is_dialog(n: Option<UiNode<'_>>) -> bool {
    n.is_some_and(|n| n.kind() == Some("page") && matches!(n.role(), Some("dialog" | "alertdialog")))
}

/// a dialog that makes the rest of the page absent while it is shown: every dialog but one that says `modal: false`
/// (SPEC.md §4, A modal dialog)
pub fn is_modal(n: Option<UiNode<'_>>) -> bool {
    is_dialog(n) && !matches!(n.and_then(|n| n.get("modal")), Some(Value::Bool(false)))
}

/// the file a graph names, read as YAML, a YAML error carrying the file it is in
fn read_graph_file(read: &dyn Fn(&str) -> Result<String>, file: &str) -> Result<Value> {
    read(file).and_then(|text| read_yaml(&text)).map_err(|e| e.placed(ErrorPlace::file(file)))
}

/// the place of a transition in flow.yaml: `on.<event>`, the item of a list of alternatives, or an item of `always`
pub fn transition_path(state: &str, st: State<'_>, event: Option<&str>, i: usize) -> Vec<String> {
    let Some(event) = event else { return vec!["states".into(), state.into(), "always".into(), i.to_string()] };
    let listed = st.on_event(event).is_some_and(Value::is_array);
    let mut path = vec!["states".to_string(), state.to_string(), "on".to_string(), event.to_string()];
    if listed {
        path.push(i.to_string());
    }
    path
}

static LINE_COLUMN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"line ([0-9]+) column ([0-9]+)").expect("the pattern compiles"));
static POSITION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"position ([0-9]+)").expect("the pattern compiles"));

/// a catalog: a JSON object, read from the file ui.yaml names; one that is not there, or is not JSON, keeps the graph
/// from loading, at the place that names it or at the place the JSON parser gave
fn read_catalog(read: &dyn Fn(&str) -> Result<String>, exists: &dyn Fn(&str) -> bool, ui: &Value) -> Result<Value> {
    let catalog = match ui.get_str("catalog") {
        Some(c) if !c.is_empty() => c,
        _ => {
            return Err(Error::graph(
                "ui.yaml names no catalog: it gives the words of its screens as catalog: catalog/<locale>.json (SPEC.md §4)",
                Some(ErrorPlace::at("ui.yaml", &[])),
            ));
        }
    };
    if !exists(catalog) {
        return Err(Error::graph(
            format!("the catalog {catalog} that ui.yaml names does not exist"),
            Some(ErrorPlace::at("ui.yaml", &["catalog"])),
        ));
    }
    let text = read(catalog).map_err(|e| {
        Error::graph(
            format!("the catalog {catalog} that ui.yaml names cannot be read: {}", e.message),
            Some(ErrorPlace::at("ui.yaml", &["catalog"])),
        )
    })?;
    js::json_parse(&text).map_err(|e| {
        let message = e.message;
        let mut place = ErrorPlace::file(catalog);
        if let Some(m) = LINE_COLUMN.captures(&message) {
            place.line = m[1].parse().ok();
            place.column = m[2].parse().ok();
        } else if let Some(m) = POSITION.captures(&message) {
            let at = line_and_column(&text, m[1].parse().unwrap_or(0));
            place.line = Some(at.line);
            place.column = Some(at.column);
        }
        Error::graph(format!("the catalog {catalog} is not JSON: {message}"), Some(place))
    })
}

static CAMEL: LazyLock<Regex> = LazyLock::new(|| Regex::new("([a-z0-9])([A-Z])").expect("the pattern compiles"));
static SEPARATORS: LazyLock<Regex> = LazyLock::new(|| Regex::new("[_.-]+").expect("the pattern compiles"));

/// 'silentRedirect' -> 'Silent redirect'; used only when the graph gives no title
pub fn humanize(id: &str) -> String {
    let words = CAMEL.replace_all(id, "${1} ${2}");
    let words = SEPARATORS.replace_all(&words, " ").to_lowercase();
    let mut chars = words.chars();
    match chars.next() {
        None => String::new(),
        Some(c) => c.to_uppercase().chain(chars).collect(),
    }
}

/// `flow.states[state].title ?? humanize(state)`
pub fn title_of(flow: Flow<'_>, state: &str) -> String {
    match flow.state(state).and_then(|s| given(s.0, "title")) {
        Some(Value::String(t)) => t.clone(),
        Some(v) => js::to_js_string(v),
        None => humanize(state),
    }
}

/// a node is shown in a state when the state is in its `in` and not in its `unless`; `when` is read over the context
pub fn shown_in(n: UiNode<'_>, state: &str) -> bool {
    n.in_states().contains(&state) && !n.unless().contains(&state)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FocusBy {
    ReturnsFocus,
    InitialFocus,
    Focus,
}

/// the node that has focus after a move, and which part of ui.yaml gives it
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FocusAfter {
    pub node: String,
    pub by: FocusBy,
    /// the dialog that closed, the page that opened, or, by `focus`, the node pressed whose own `whenGone` or
    /// `whenStays` gave it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// `firstAdded`: the first row of the node, a repeat node, that the step that led here added
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    /// `initialFocus`: in the node, which holds another flow's screen, the node that flow gives the focus to as it opens
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawn: Option<String>,
    /// the node says `yieldsFocus`: it has the focus only where, as the flow lands, the focus is on nothing or on this
    /// graph's own screen; where an element of another's screen holds it, the focus stays there
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub yields: bool,
}

/// The node that has focus once the flow has moved from the state `from` (None when it starts) into another state
/// `to`, both states the flow stops in (SPEC.md §4, Focus): a dialog that closes gives it back to its `returnsFocus`
/// node when that node is still drawn in `to`, else to its edge's `whenGone` when `to` draws that (the first of a list
/// that `to` draws); else a page that opens gives it to its `initialFocus`, a dialog's before the page it covers; else
/// `focus.<to>` (one node, or the first of a list that `to` draws). None when the graph does not say, and on a move
/// from a state to itself.
/// `pressed` is the node that was pressed to open the dialog, which a replay knows and the graph does not: a
/// returnsFocus that lists several nodes, or says OPENER, gives the focus to it. Without it, a list gives the one node
/// of it that `to` shows; a list of which `to` shows none gives way to the rules after returnsFocus; and OPENER, or a
/// list of which `to` shows several, gives None. A node is drawn in `to` when `to` shows it, by its `in` and `unless`;
/// what else takes it away, a `when` that does not hold or a row the step removed, only a walk knows
/// (`focus_after_gone`, and `focus_after_walked` for the state the flow left).
pub fn focus_after(ui: Ui<'_>, from: Option<&str>, to: &str, pressed: Option<&str>) -> Option<FocusAfter> {
    focus_after_gone(ui, from, to, pressed, &[])
}

/// `focus_after`, where the walk found the nodes `gone` no longer drawn in `to` although `to` shows them by their `in`
/// and `unless`: a node whose `when` does not hold there, or one whose element the focus would go back to has left the
/// page, such as the "⋯" of a row the step removed (SPEC.md §4, an opener that is gone). A returnsFocus to a node that
/// is gone gives the focus to its edge's `whenGone`, where `to` draws that node (shown by its `in` and `unless`, and
/// not in `gone`; of a list, the first so drawn), and else gives way to the rules after it: a page's `initialFocus`,
/// then `focus.<to>`. The node a `whenGone` gives is given as a `returnsFocus` is, from the dialog that closes. A list
/// that `focus.<to>` gives has the focus on its first node so drawn, and none where none is; a single node is given
/// as it always was. Where no dialog closes on the move, and the node `pressed` is not drawn in `to` (by its `in` and
/// `unless`, or in `gone`), its own `whenGone` gives the focus, the first of it `to` draws, before a page's
/// `initialFocus` (SPEC.md §4, a pressed node that is gone): given by `focus`, from the node pressed.
/// The node given carries `yields` where it says `yieldsFocus` (SPEC.md §4, a node that yields to the focus another
/// screen placed): the walk then finds the focus on it, or on an element that is neither the body nor this graph's own.
pub fn focus_after_gone(
    ui: Ui<'_>,
    from: Option<&str>,
    to: &str,
    pressed: Option<&str>,
    gone: &[&str],
) -> Option<FocusAfter> {
    focus_after_walked(ui, from, to, pressed, gone, &[])
}

/// `focus_after_gone`, where the walk found the nodes `absent` not drawn in `from` although `from` shows them by their
/// `in` and `unless`: a dialog whose `when` did not hold there was not open, so it does not close on the move, and a
/// page that was not drawn there opens where `to` draws it. A dialog of `gone` closes on the move, as `to` no longer
/// draws it, and a page of `gone` does not open.
pub fn focus_after_walked(
    ui: Ui<'_>,
    from: Option<&str>,
    to: &str,
    pressed: Option<&str>,
    gone: &[&str],
    absent: &[&str],
) -> Option<FocusAfter> {
    let mut f = focus_by_rules(ui, from, to, pressed, gone, absent)?;
    f.yields = ui.node(&f.node).is_some_and(|n| n.yields_focus());
    Some(f)
}

/// `focus_after_walked`, by the five rules alone
fn focus_by_rules(
    ui: Ui<'_>,
    from: Option<&str>,
    to: &str,
    pressed: Option<&str>,
    gone: &[&str],
    absent: &[&str],
) -> Option<FocusAfter> {
    let shown =
        |id: &str, state: Option<&str>| -> bool { state.is_some_and(|s| ui.node(id).is_some_and(|n| shown_in(n, s))) };
    // still drawn where the flow lands: shown there, and not found gone by the walk
    let drawn = |id: &str| shown(id, Some(to)) && !gone.contains(&id);
    // drawn in the state the flow left: shown there, and not found absent by the walk
    let was_drawn = |id: &str| shown(id, from) && !absent.contains(&id);
    let first = |targets: Vec<FocusTo>| targets.into_iter().find(|t| drawn(&t.node));
    // the node pressed, where no dialog closes on the move, even into the state it left: its own whenGone where the move
    // took it away, its whenStays where it is still drawn, the first of it drawn (SPEC.md §4, a pressed node that is
    // gone, and one that stays); before a page's initialFocus and focus.<to>, and apart from a dialog's rules, which
    // apply only where a dialog closes
    let closes = from != Some(to) && ui.nodes().any(|(id, n)| is_dialog(Some(n)) && was_drawn(id) && !drawn(id));
    if let Some(p) = pressed.filter(|_| from.is_some() && !closes)
        && let Some(n) = ui.node(p)
        && let Some(t) = first(if drawn(p) { n.when_stays() } else { n.when_gone() })
    {
        return Some(t.given(FocusBy::Focus, Some(p)));
    }
    if from == Some(to) {
        return None;
    }
    let back = |node: &str, dialog: &str| FocusAfter {
        node: node.to_string(),
        by: FocusBy::ReturnsFocus,
        from: Some(dialog.to_string()),
        row: None,
        drawn: None,
        yields: false,
    };
    for e in ui.edges() {
        let Some((dialog, target)) = e.returns_focus() else { continue };
        if !is_dialog(ui.node(dialog)) {
            continue;
        }
        if !was_drawn(dialog) || drawn(dialog) {
            continue;
        }
        // where the node it names is gone: the edge's own whenGone, the first of it the flow lands where it is drawn
        let instead = first(e.when_gone()).map(|t| t.given(FocusBy::ReturnsFocus, Some(dialog)));
        if let FocusTarget::One(t) = &target
            && *t != OPENER
        {
            if drawn(t) {
                return Some(back(t, dialog));
            }
            if instead.is_some() {
                return instead;
            }
            continue;
        }
        // the node that opened the dialog: the one pressed, when the caller knows it, among those a list allows
        let allowed = |id: &str| match &target {
            FocusTarget::One(_) => true, // OPENER
            FocusTarget::Any(list) => list.contains(&id),
        };
        if let Some(p) = pressed {
            if allowed(p) && drawn(p) {
                return Some(back(p, dialog));
            }
            if instead.is_some() {
                return instead;
            }
            continue;
        }
        let candidates: Vec<&str> = match &target {
            FocusTarget::Any(list) => list.iter().copied().filter(|id| drawn(id)).collect(),
            FocusTarget::One(_) => Vec::new(),
        };
        if candidates.len() == 1 {
            return Some(back(candidates[0], dialog));
        }
        // no node of the list is drawn: whichever opened the dialog is gone, and its whenGone, else the rules after
        // this one, say
        if candidates.is_empty() && matches!(target, FocusTarget::Any(_)) {
            if instead.is_some() {
                return instead;
            }
            continue;
        }
        return None;
    }
    let opened: Vec<(&str, UiNode<'_>)> = ui
        .nodes()
        .filter(|(id, n)| n.kind() == Some("page") && n.0.get("initialFocus").is_some() && drawn(id) && !was_drawn(id))
        .collect();
    let page = opened.iter().find(|(_, n)| is_dialog(Some(*n))).or(opened.first());
    if let Some((id, n)) = page {
        let node = n.0.get("initialFocus").map(js::to_js_string).unwrap_or_default();
        return Some(FocusAfter {
            node,
            by: FocusBy::InitialFocus,
            from: Some((*id).to_string()),
            row: None,
            drawn: None,
            yields: false,
        });
    }
    from?;
    let v = ui.focus()?.get(to)?;
    // a list: the first of it that `to` draws, none where none is; one target is given as it always was
    let target = if v.is_array() {
        first(focus_targets(Some(v), true).into_iter().map(|(_, t)| t).collect())?
    } else {
        focus_targets(Some(v), true).into_iter().next()?.1
    };
    Some(target.given(FocusBy::Focus, None))
}

/// Node's message for a file that cannot be read, as `readFileSync` throws it
pub fn read_error(err: &std::io::Error, path: &str) -> String {
    let (code, words) = match err.kind() {
        std::io::ErrorKind::NotFound => ("ENOENT", "no such file or directory"),
        std::io::ErrorKind::PermissionDenied => ("EACCES", "permission denied"),
        std::io::ErrorKind::IsADirectory => return "EISDIR: illegal operation on a directory, read".to_string(),
        _ => return err.to_string(),
    };
    format!("{code}: {words}, open '{path}'")
}

/// a graph folder's file, read from its sources (`crate::sources`) as `readFileSync(join(dir, file), 'utf8')` reads it
pub fn read_file(dir: &str, file: &str) -> Result<String> {
    let path = nodepath::join2(dir, file);
    sources::read_text(&path).map_err(|e| Error::graph(read_error(&e, &path), None))
}

/// `existsSync(join(dir, file))`
pub fn file_exists(dir: &str, file: &str) -> bool {
    sources::exists(&nodepath::join2(dir, file))
}

/// `load(dir)`: the graph in a folder, read from its sources (`crate::sources`)
pub fn load(dir: &str) -> Result<Graph> {
    load_with(dir, &|file| read_file(dir, file), &|file| file_exists(dir, file))
}

fn names_outside(flow: Flow<'_>, expr: &str) -> std::result::Result<Vec<String>, String> {
    let names = identifiers(&*parse_expr(expr)?);
    Ok(names.into_iter().filter(|id| id != "state" && !flow.has_context_var(id) && !flow.has_guard(id)).collect())
}

/// `load(dir, read, exists)`: `read` and `exists` take a path relative to `dir`; the revision diff passes ones that
/// read a git revision instead of the disk
pub fn load_with(dir: &str, read: &dyn Fn(&str) -> Result<String>, exists: &dyn Fn(&str) -> bool) -> Result<Graph> {
    let mut flow = read_graph_file(read, "flow.yaml")?;
    let Some(f) = flow.as_object_mut() else {
        return Err(Error::graph(
            "flow.yaml is not a map of keys (SPEC.md §2)",
            Some(ErrorPlace::at("flow.yaml", &[])),
        ));
    };
    if !f.get("states").is_some_and(Value::is_object) {
        return Err(Error::graph(
            "flow.yaml has no states: a flow gives them as states: { <state>: { .. } } (SPEC.md §2)",
            Some(ErrorPlace::at("flow.yaml", &["states"])),
        ));
    }
    // a flow with no context, guards or effects leaves the key out; every reader expects an object
    for key in ["context", "guards", "effects"] {
        if f.get(key).is_none_or(Value::is_null) {
            f.insert(key, Value::Object(Object::new()));
        }
    }
    // a flow with no screens (an endpoint, a webhook, a CI job) has no ui.yaml and no catalog
    let mut ui = if exists("ui.yaml") {
        read_graph_file(read, "ui.yaml")?
    } else {
        let mut absent = Object::new();
        absent.insert("absent", Value::Bool(true));
        if let Some(id) = f.get("id") {
            absent.insert("id", id.clone());
        }
        absent.insert("catalog", Value::from(""));
        absent.insert("samples", Value::Object(Object::new()));
        absent.insert("nodes", Value::Object(Object::new()));
        Value::Object(absent)
    };
    let Some(u) = ui.as_object_mut() else {
        return Err(Error::graph("ui.yaml is not a map of keys (SPEC.md §4)", Some(ErrorPlace::at("ui.yaml", &[]))));
    };
    for key in ["nodes", "samples"] {
        if u.get(key).is_none_or(Value::is_null) {
            u.insert(key, Value::Object(Object::new()));
        }
    }
    let catalog = if Ui(&ui).absent() { Value::Object(Object::new()) } else { read_catalog(read, exists, &ui)? };

    let fl = Flow(&flow);
    let initial = flow.get("initial").map_or_else(|| "undefined".to_string(), js::to_js_string);
    if !fl.has_state(&initial) {
        return Err(Error::graph(
            format!("initial state {initial} does not exist"),
            Some(ErrorPlace::at("flow.yaml", &["initial"])),
        ));
    }
    if let Some((name, message)) = reads_too_much(fl.guards()) {
        return Err(Error::graph(message, Some(ErrorPlace::at("flow.yaml", &["guards", name]))));
    }
    for (name, st) in fl.states() {
        if !st.0.is_object() {
            return Err(Error::graph(
                format!("state {name} is not a map of keys: write it as {name}: {{ .. }} (SPEC.md §2)"),
                Some(ErrorPlace::at("flow.yaml", &["states", name])),
            ));
        }
        let nested = st.0.get("states").is_some();
        if nested || matches!(st.kind(), Some("parallel" | "history")) {
            return Err(Error::graph(
                format!("state {name}: nested, parallel and history states are not supported by graph-viz yet"),
                Some(ErrorPlace::at("flow.yaml", &["states", name, if nested { "states" } else { "type" }])),
            ));
        }
        let mut ways: Vec<(Option<&str>, usize, Transition<'_>)> =
            st.always().into_iter().enumerate().map(|(i, a)| (None, i, a)).collect();
        for (event, spec) in st.on() {
            ways.extend(alternatives(spec).into_iter().enumerate().map(|(i, a)| (Some(event), i, a)));
        }
        for (event, i, w) in ways {
            let path = transition_path(name, st, event, i);
            let at = |extra: &[&str]| {
                let mut p = path.clone();
                p.extend(extra.iter().map(|s| s.to_string()));
                Some(ErrorPlace { file: "flow.yaml".into(), path: Some(p), line: None, column: None })
            };
            let target = w.target_text();
            if !fl.has_state(&target) {
                return Err(Error::graph(format!("state {name} goes to {target}, which does not exist"), at(&[])));
            }
            let Some(starts) = w.starts() else { continue };
            let Some(started) = starts.get_str("flow") else {
                return Err(Error::graph(format!("state {name}: `starts` names no flow"), at(&["starts"])));
            };
            for (k, v) in starts.get_object("given").into_iter().flat_map(|o| o.iter()) {
                let Value::String(v) = v else { continue };
                let place = at(&["starts", "given", k]);
                match names_outside(fl, v) {
                    Err(message) => {
                        return Err(Error::graph(
                            format!("state {name} starts {started} with {k} = {v}: {message}"),
                            place,
                        ));
                    }
                    Ok(outside) => {
                        if let Some(id) = outside.first() {
                            return Err(Error::graph(
                                format!(
                                    "state {name} starts {started} with {k} = {v}: {id} is not a variable or a guard of this flow (a value is quoted: '{id}')"
                                ),
                                place,
                            ));
                        }
                    }
                }
            }
        }
    }
    let ui_view = Ui(&ui);
    for (id, node) in ui_view.nodes() {
        for key in ["in", "unless", "disabledIn", "readOnlyIn"] {
            for (i, s) in strings(node.get(key)).into_iter().enumerate() {
                if !fl.has_state(s) {
                    return Err(Error::graph(
                        format!("ui node {id} names the unknown state {s}"),
                        Some(ErrorPlace::at("ui.yaml", &["nodes", id, key, &i.to_string()])),
                    ));
                }
            }
        }
        // a disabled control takes no focus and is not read as a value, a read-only one keeps both: a state says one
        let disabled = node.disabled_in();
        if let Some((i, s)) = node.read_only_in().into_iter().enumerate().find(|(_, s)| disabled.contains(s)) {
            return Err(Error::graph(
                format!(
                    "ui node {id} is both disabled and read-only in {s}: a disabled field cannot have the focus and is not read as a value, while a read-only one keeps its value and its focus and takes no input, so a state is in one of disabledIn and readOnlyIn (SPEC.md §4)"
                ),
                Some(ErrorPlace::at("ui.yaml", &["nodes", id, "readOnlyIn", &i.to_string()])),
            ));
        }
        // `checked` is an expression over the context (SPEC.md §3), read when the node is shown; a repeat node's may
        // read the row it is drawn for (`row.<field>`)
        if let Some(Value::String(checked)) = node.checked() {
            let place = Some(ErrorPlace::at("ui.yaml", &["nodes", id, "checked"]));
            let repeat = node.repeat().is_some();
            match names_outside(fl, checked) {
                Err(message) => return Err(Error::graph(format!("ui node {id}: checked: {message}"), place)),
                Ok(outside) => {
                    if let Some(n) = outside.iter().find(|n| !repeat || row_field(n).is_none()) {
                        let row = if row_field(n).is_some() {
                            ": a node reads the row it is drawn for (row.<field>) only when it has repeat"
                        } else {
                            ""
                        };
                        return Err(Error::graph(
                            format!(
                                "ui node {id}: checked: {checked} names {n}, which is not a variable or a guard of the flow{row}"
                            ),
                            place,
                        ));
                    }
                }
            }
        }
        // `when` is an expression over the context too (SPEC.md §3, §4), read where the node is shown: one that does not
        // parse, or names what is not a variable, a guard or `state`, keeps the graph from loading, as `checked` does
        if let Some(Value::String(when)) = node.get("when") {
            let place = Some(ErrorPlace::at("ui.yaml", &["nodes", id, "when"]));
            match names_outside(fl, when) {
                Err(message) => return Err(Error::graph(format!("ui node {id}: when: {message}"), place)),
                Ok(outside) => {
                    if let Some(n) = outside.first() {
                        return Err(Error::graph(
                            format!(
                                "ui node {id}: when: {when} names {n}, which is not a variable or a guard of the flow"
                            ),
                            place,
                        ));
                    }
                }
            }
        }
    }
    for s in ui_view.focus().into_iter().flat_map(|o| o.keys()) {
        if !fl.has_state(s) {
            return Err(Error::graph(
                format!("ui focus names the unknown state {s}"),
                Some(ErrorPlace::at("ui.yaml", &["focus", s])),
            ));
        }
    }
    // the node a dialog gives the focus to where the one its returnsFocus names is gone is a node of the page, as a
    // state that focus names is a state of the flow (SPEC.md §4, each dialog's own node where its opener is gone)
    // the targets of a node's whenGone and whenStays and of an edge's whenGone are nodes of the page, as a state that
    // focus names is a state of the flow; and a row (`row: firstAdded`), there and in focus.<state>, is one of a node
    // that has repeat (SPEC.md §4, Focus)
    for (id, n) in ui_view.nodes() {
        for key in ["whenGone", "whenStays"] {
            focus_targets_load(ui_view, n.get(key), &["nodes", id, key], &format!("ui node {id}: {key}"), true)?;
        }
    }
    for (i, e) in ui_view.edges().iter().enumerate() {
        let i = i.to_string();
        let what = format!("ui edge {i}: whenGone");
        focus_targets_load(ui_view, e.value().get("whenGone"), &["edges", &i, "whenGone"], &what, true)?;
    }
    for (state, v) in ui_view.focus().into_iter().flat_map(|o| o.iter()) {
        focus_targets_load(ui_view, Some(v), &["focus", state], &format!("ui focus.{state}"), false)?;
    }
    disabled_when_reads(fl, ui_view)?;
    tone_reads(fl, ui_view)?;
    Ok(Graph { dir: dir.to_string(), flow, ui, catalog, locale: None })
}

/// a focus value's targets, as the graph loads (SPEC.md §4, Focus): a node that is not one of the page keeps it from
/// loading where `unknown` says so (a `focus.<state>`'s is check's to say, as it always was), and so does a row of a node
/// that has no repeat; each at its place, in the list where there is one
fn focus_targets_load(ui: Ui<'_>, v: Option<&Value>, at: &[&str], what: &str, unknown: bool) -> Result<()> {
    let listed = v.is_some_and(Value::is_array);
    for (j, t) in focus_targets(v, false) {
        let j = j.to_string();
        let mut path: Vec<&str> = at.to_vec();
        if listed {
            path.push(&j);
        }
        let said = match ui.node(&t.node) {
            None if unknown => format!("{what} names the unknown node {}", t.node),
            Some(n) if t.row.is_some() && n.repeat().is_none() => {
                format!("{what} names a row of {}, which has no repeat: a row is of a node drawn once per row", t.node)
            }
            _ => continue,
        };
        return Err(Error::graph(said, Some(ErrorPlace::at("ui.yaml", &path))));
    }
    Ok(())
}

/// each expression of a node's `tone` map is one over the context (SPEC.md §3, §4), read where the node is shown: one
/// that does not parse, or names what is not a variable, a guard or `state`, keeps the graph from loading, as `checked`
/// and `disabledWhen` do
fn tone_reads(flow: Flow<'_>, ui: Ui<'_>) -> Result<()> {
    for (id, node) in ui.nodes() {
        let Some(Value::Object(tones)) = node.get("tone") else { continue };
        for (word, expr) in tones.iter() {
            let Value::String(expr) = expr else { continue };
            let place = Some(ErrorPlace::at("ui.yaml", &["nodes", id, "tone", word]));
            match names_outside(flow, expr) {
                Err(message) => return Err(Error::graph(format!("ui node {id}: tone {word}: {message}"), place)),
                Ok(outside) => {
                    if let Some(n) = outside.first() {
                        return Err(Error::graph(
                            format!(
                                "ui node {id}: tone {word}: {expr} names {n}, which is not a variable or a guard of the flow"
                            ),
                            place,
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// a node's `disabledWhen` is an expression over the context (SPEC.md §3, §4), read where the node is shown: one that
/// does not parse, or names what is not a variable, a guard or `state`, keeps the graph from loading, as `checked` does.
/// A repeat node's may also read its place among the rows (`repeat.first`, `repeat.last`, `repeat.index`).
fn disabled_when_reads(flow: Flow<'_>, ui: Ui<'_>) -> Result<()> {
    for (id, node) in ui.nodes() {
        let Some(Value::String(expr)) = node.get("disabledWhen") else { continue };
        let repeat = node.repeat().is_some();
        match names_outside(flow, expr) {
            Err(message) => return Err(Error::graph(format!("ui node {id}: disabledWhen: {message}"), None)),
            Ok(outside) => {
                if let Some(n) = outside.iter().find(|n| !repeat || !is_row_place(n)) {
                    let why = if is_row_place(n) {
                        ": a node reads its place among the rows (repeat.first, repeat.last, repeat.index) only when it has repeat"
                    } else if repeat && row_field(n).is_some() {
                        ": a disabledWhen reads the row's place among the rows (repeat.first, repeat.last, repeat.index), not its fields, which only the app's data holds"
                    } else {
                        ""
                    };
                    return Err(Error::graph(
                        format!(
                            "ui node {id}: disabledWhen: {expr} names {n}, which is not a variable or a guard of the flow{why}"
                        ),
                        None,
                    ));
                }
            }
        }
    }
    Ok(())
}

/// whether an error is one that keeps a graph from loading (`loadError` of cli.ts): every error of this crate is
pub fn is_load_error(e: &Error) -> bool {
    matches!(e.kind, ErrorKind::Graph | ErrorKind::Model | ErrorKind::Kit | ErrorKind::Yaml)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a flow of two states, and one node, `button`, given as the keys of its map in ui.yaml
    fn load_node(node: &str) -> Result<Graph> {
        let flow = "schema: delurio-graph/0\nkind: flow\nid: t\ninitial: editing\ncontext:\n  ready: { values: [false, true], initial: any }\nguards:\n  canSave: ready\nstates:\n  editing: { on: { SAVE: saved } }\n  saved: { type: final }\n";
        let ui = format!(
            "schema: delurio-graph/0\nkind: ui\nid: t\nflow: t\ncatalog: catalog/en.json\nnodes:\n  button: {{ type: action, role: button, emits: SAVE, in: [editing], {node} }}\n"
        );
        let read = |file: &str| -> Result<String> {
            match file {
                "flow.yaml" => Ok(flow.to_string()),
                "ui.yaml" => Ok(ui.clone()),
                "catalog/en.json" => Ok("{}".to_string()),
                _ => Err(Error::graph(format!("no {file}"), None)),
            }
        };
        load_with("t", &read, &|file| matches!(file, "flow.yaml" | "ui.yaml" | "catalog/en.json"))
    }

    #[test]
    fn a_when_that_cannot_be_read_keeps_the_graph_from_loading() {
        // as a checked or a disabledWhen that cannot be read does (SPEC.md §4), at the node's when
        let at = Some(vec!["nodes".to_string(), "button".to_string(), "when".to_string()]);
        let e = load_node("when: \"ready ==\"").expect_err("it does not load");
        assert!(e.message.starts_with("ui node button: when: "), "{}", e.message);
        assert_eq!(e.place.as_ref().and_then(|p| p.path.clone()), at);
        let e = load_node("when: redy").expect_err("it does not load");
        assert_eq!(e.message, "ui node button: when: redy names redy, which is not a variable or a guard of the flow");
        assert_eq!(e.place.as_ref().and_then(|p| p.path.clone()), at);
        // a variable, a guard and `state` are read
        assert!(load_node("when: \"ready and canSave and state == 'editing'\"").is_ok());
    }

    #[test]
    fn a_field_is_read_only_in_states_of_the_flow_and_not_disabled_there_too() {
        assert!(load_node("readOnlyIn: [editing]").is_ok());
        assert!(load_node("disabledIn: [saved], readOnlyIn: [editing]").is_ok());
        let e = load_node("readOnlyIn: [edting]").expect_err("it does not load");
        assert_eq!(e.message, "ui node button names the unknown state edting");
        let at =
            |i: &str| Some(vec!["nodes".to_string(), "button".to_string(), "readOnlyIn".to_string(), i.to_string()]);
        assert_eq!(e.place.as_ref().and_then(|p| p.path.clone()), at("0"));
        // a disabled field takes no focus and is not read as a value; a read-only one keeps both (SPEC.md §4)
        let e = load_node("disabledIn: [editing], readOnlyIn: [saved, editing]").expect_err("it does not load");
        assert_eq!(
            e.message,
            "ui node button is both disabled and read-only in editing: a disabled field cannot have the focus and is not read as a value, while a read-only one keeps its value and its focus and takes no input, so a state is in one of disabledIn and readOnlyIn (SPEC.md §4)"
        );
        assert_eq!(e.place.as_ref().and_then(|p| p.path.clone()), at("1"));
    }

    #[test]
    fn a_when_gone_is_a_node_of_the_page() {
        // the node a dialog gives the focus to where the one its returnsFocus names is gone (SPEC.md §4)
        let load_edges = |edges: &str| {
            let flow = "schema: delurio-graph/0\nkind: flow\nid: t\ninitial: listing\nstates:\n  listing: { on: { ASK: asking } }\n  asking: { on: { KEEP: listing } }\n";
            let ui = format!(
                "schema: delurio-graph/0\nkind: ui\nid: t\nflow: t\ncatalog: catalog/en.json\nnodes:\n  list: {{ type: page, role: main, in: [listing] }}\n  ask: {{ type: action, role: button, emits: ASK, in: [listing] }}\n  note: {{ type: status, role: status, in: [listing] }}\n  dialog: {{ type: page, role: alertdialog, in: [asking] }}\n  keep: {{ type: action, role: button, emits: KEEP, in: [asking] }}\nedges: {edges}\n"
            );
            let read = |file: &str| -> Result<String> {
                match file {
                    "flow.yaml" => Ok(flow.to_string()),
                    "ui.yaml" => Ok(ui.clone()),
                    "catalog/en.json" => Ok("{}".to_string()),
                    _ => Err(Error::graph(format!("no {file}"), None)),
                }
            };
            load_with("t", &read, &|file| matches!(file, "flow.yaml" | "ui.yaml" | "catalog/en.json"))
        };
        assert!(load_edges("[ { returnsFocus: [dialog, ask], whenGone: note } ]").is_ok());
        let e = load_edges("[ { labelledBy: [dialog, keep] }, { returnsFocus: [dialog, ask], whenGone: nate } ]")
            .expect_err("it does not load");
        assert_eq!(e.message, "ui edge 1: whenGone names the unknown node nate");
        let at = Some(vec!["edges".to_string(), "1".to_string(), "whenGone".to_string()]);
        assert_eq!(e.place.as_ref().and_then(|p| p.path.clone()), at);
        // opener is a word of returnsFocus, and no node
        let e = load_edges("[ { returnsFocus: [dialog, ask], whenGone: opener } ]").expect_err("it does not load");
        assert_eq!(e.message, "ui edge 0: whenGone names the unknown node opener");
        // each node of a list, at its place in it
        assert!(load_edges("[ { returnsFocus: [dialog, ask], whenGone: [note, keep] } ]").is_ok());
        let e =
            load_edges("[ { returnsFocus: [dialog, ask], whenGone: [note, nate] } ]").expect_err("it does not load");
        assert_eq!(e.message, "ui edge 0: whenGone names the unknown node nate");
        let at = Some(vec!["edges".to_string(), "0".to_string(), "whenGone".to_string(), "1".to_string()]);
        assert_eq!(e.place.as_ref().and_then(|p| p.path.clone()), at);
        // a whenGone that is not a node's name is the schema's to say
        assert!(load_edges("[ { returnsFocus: [dialog, ask], whenGone: { node: note } } ]").is_ok());
    }

    #[test]
    fn a_node_s_when_gone_is_a_node_of_the_page() {
        // where the focus goes when the node pressed is gone (SPEC.md §4, a pressed node that is gone)
        assert!(load_node("whenGone: button").is_ok());
        assert!(load_node("whenGone: [button]").is_ok());
        let e = load_node("whenGone: savedNote").expect_err("it does not load");
        assert_eq!(e.message, "ui node button: whenGone names the unknown node savedNote");
        let at = Some(vec!["nodes".to_string(), "button".to_string(), "whenGone".to_string()]);
        assert_eq!(e.place.as_ref().and_then(|p| p.path.clone()), at);
        let e = load_node("whenGone: [button, savedNote]").expect_err("it does not load");
        let at = Some(vec!["nodes".to_string(), "button".to_string(), "whenGone".to_string(), "1".to_string()]);
        assert_eq!(e.place.as_ref().and_then(|p| p.path.clone()), at);
    }

    #[test]
    fn humanized_names() {
        assert_eq!(humanize("silentRedirect"), "Silent redirect");
        assert_eq!(humanize("code_issued.ok"), "Code issued ok");
        assert_eq!(humanize("aBC"), "A bc");
        assert_eq!(humanize(""), "");
    }

    #[test]
    fn guards_that_multiply_keep_the_graph_from_loading() {
        // each guard names the next `times` times, nine deep, in a file of a kilobyte
        let flow = |times: usize| {
            let guards: String = (0..9)
                .map(|i| {
                    let next = if i < 8 { format!("g{}", i + 1) } else { "x".to_string() };
                    format!("  g{i}: {}\n", vec![next; times].join(" and "))
                })
                .collect();
            format!(
                "schema: delurio-graph/0\nkind: flow\nid: t\ninitial: a\ncontext:\n  x: {{ values: [false, true], initial: true }}\nguards:\n{guards}states:\n  a: {{ on: {{ GO: {{ target: b, guard: g0 }} }} }}\n  b: {{ type: final }}\n"
            )
        };
        let load = |flow: String| {
            let read = move |file: &str| -> Result<String> {
                if file == "flow.yaml" { Ok(flow.clone()) } else { Err(Error::graph(format!("no {file}"), None)) }
            };
            load_with("t", &read, &|file| file == "flow.yaml")
        };
        let e = load(flow(12)).map(|_| ()).unwrap_err();
        assert_eq!(
            e.message,
            "guard g0 reads more than 10000 names and values, each guard it names followed every time it is named (SPEC.md §3)"
        );
        assert_eq!(e.place.and_then(|p| p.path), Some(vec!["guards".to_string(), "g0".to_string()]));
        // twice each is 512 reads, which a check runs in no time
        assert!(load(flow(2)).is_ok());
    }
}
