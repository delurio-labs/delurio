//! What `check` holds in ui.yaml beyond its schema (SPEC.md §4): `focus` and `returnsFocus` give the focus to a node
//! that is shown where the focus goes, `returnsFocus` starts at a dialog, the words a field's `value` takes from the
//! catalog are there, as every other node's are, and the flow's name for its users (`task`) is in every locale. That
//! `value`, `checked` and `script` sit only on the nodes they are for is the schema's; that a `focus` state exists and
//! that `checked` reads the context is the loader's. The port of ui-check.ts; `check_events`, which reads the
//! exploration, is the Rust checker's own.

use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

use indexmap::IndexSet;
use serde::Serialize;

use crate::expr::{identifiers, parse_expr, source, surely};
use crate::graph::{
    FocusTarget, Graph, Label, OPENER, State, UiNode, alternatives, focus_targets, is_dialog, is_row_place, shown_in,
};
use crate::js::{self, Object, Value};
use crate::lazy::Lazy;
use crate::modal::Modal;
use crate::model::{Exploration, Model, PathResult, path_to};
use crate::nodepath;
use crate::sources;
use crate::wireframe::read_message;

/// a problem in ui.yaml: its rule (`focus-not-shown`, `returns-focus-not-dialog`, `task-locale` or `role-missing`), where in ui.yaml
/// it is, and the words that say it; the fields in the order the TypeScript checker built them
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UiProblem {
    pub rule: &'static str,
    /// where in ui.yaml
    pub path: Vec<String>,
    pub element: String,
    pub message: String,
}

fn listed(xs: &[String]) -> String {
    match xs.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => xs.join(""),
    }
}

/// `a, b or c`
fn either(xs: &[String]) -> String {
    match xs.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => xs.join(""),
    }
}

/// each node `focus` gives the focus to, with its state, its place in ui.yaml and its element: one node, or each node
/// of a list, at its own place (SPEC.md §4, a list of nodes, the first drawn)
fn focus_entries(g: &Graph) -> Vec<(String, String, Vec<String>, String)> {
    let mut out = Vec::new();
    for (state, v) in g.ui().focus().into_iter().flat_map(|o| o.iter()) {
        let one = !v.is_array();
        for (j, node) in focus_targets(Some(v), true).into_iter().map(|(j, t)| (j, t.node)) {
            let (path, element) = if one {
                (vec!["focus".to_string(), state.clone()], format!("focus/{state}"))
            } else {
                (vec!["focus".to_string(), state.clone(), j.to_string()], format!("focus/{state}/{node}"))
            };
            out.push((state.clone(), node, path, element));
        }
    }
    out
}

/// the targets of a state's transitions, `always` first
fn ways(g: &Graph, s: &str) -> Vec<String> {
    let Some(st) = g.flow().state(s) else { return Vec::new() };
    let mut out: Vec<String> = st.always().iter().map(|a| a.target_text()).collect();
    for (_, spec) in st.on() {
        out.extend(alternatives(spec).iter().map(|a| a.target_text()));
    }
    out
}

/// the states the flow stops in after a transition out of `state` (on `event` only, when it is given): its targets, and
/// past a state with `always` the targets of that state, as far as they go
pub(crate) fn stops_after(g: &Graph, state: &str, event: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: IndexSet<String> = IndexSet::new();
    let mut todo: VecDeque<String> = match event {
        None => ways(g, state).into(),
        Some(e) => g
            .flow()
            .state(state)
            .and_then(|st| st.on_event(e))
            .map(|first| alternatives(first).iter().map(|a| a.target_text()).collect())
            .unwrap_or_default(),
    };
    while let Some(t) = todo.pop_front() {
        if !seen.insert(t.clone()) {
            continue;
        }
        if g.flow().state(&t).is_some_and(|st| st.value().get("always").is_some()) {
            todo.extend(ways(g, &t));
        } else {
            out.push(t);
        }
    }
    out
}

/// the states a dialog closes into: those the flow stops in after a state that shows it, and that do not show it
fn closes_into(g: &Graph, dialog: &str) -> Vec<String> {
    let Some(d) = g.ui().node(dialog) else { return Vec::new() };
    let mut out: IndexSet<String> = IndexSet::new();
    for s in g.flow().state_names() {
        if !shown_in(d, s) {
            continue;
        }
        for t in stops_after(g, s, None) {
            if !shown_in(d, &t) {
                out.insert(t);
            }
        }
    }
    out.into_iter().collect()
}

/// the states a press of a node leads to (SPEC.md §4, a pressed node that is gone): from each state that shows it, the
/// states the flow stops in after its event, past states with `always`; past a state that runs a step, the states the
/// step's outcomes lead to; and past a state entered by a transition that starts another flow (`starts`), the states
/// that flow's answers lead to, the events no node of the page sends; as far as these go, where the person can act
/// again
fn press_leads_to(g: &Graph, n: UiNode<'_>) -> Vec<String> {
    let Some(emits) = n.get("emits") else { return Vec::new() };
    // the event a node sends, as the key `on[emits ?? '']` looks up
    let sent = |v: &Value| if v.is_null() { String::new() } else { js::to_js_string(v) };
    let event = sent(emits);
    let flow = g.flow();
    let by_nodes: HashSet<String> = g.ui().nodes().filter_map(|(_, n)| n.get("emits").map(sent)).collect();
    // the transitions out of a state, on `event` only where it is given, else its `always` and its `on` that `on`
    // keeps: each target, and whether its transition starts another flow
    let out_of = |state: &str, event: Option<&str>, keep: &dyn Fn(&str) -> bool| -> Vec<(String, bool)> {
        let Some(st) = flow.state(state) else { return Vec::new() };
        let mut specs: Vec<&Value> = Vec::new();
        match event {
            Some(e) => specs.extend(st.on_event(e)),
            None => {
                specs.extend(st.value().get("always"));
                specs.extend(st.on().into_iter().filter(|(e, _)| keep(e)).map(|(_, spec)| spec));
            }
        }
        specs.into_iter().flat_map(alternatives).map(|a| (a.target_text(), a.starts().is_some())).collect()
    };
    let every = |_: &str| true;
    let answers = |e: &str| !by_nodes.contains(e);
    let mut todo: VecDeque<(String, bool)> = VecDeque::new();
    for s in flow.state_names() {
        if shown_in(n, s) {
            todo.extend(out_of(s, Some(&event), &every));
        }
    }
    let mut seen: HashSet<(String, bool)> = HashSet::new();
    let mut out: IndexSet<String> = IndexSet::new();
    while let Some((t, started)) = todo.pop_front() {
        if !seen.insert((t.clone(), started)) {
            continue;
        }
        let Some(st) = flow.state(&t) else { continue };
        // passed at once: where its transitions lead, a flow the way here started still waited for
        if st.value().get("always").is_some() {
            todo.extend(out_of(&t, None, &every).into_iter().map(|(x, s)| (x, s || started)));
            continue;
        }
        out.insert(t.clone());
        if st.invoke().is_some() {
            todo.extend(out_of(&t, None, &every));
        } else if started {
            todo.extend(out_of(&t, None, &answers));
        }
    }
    out.into_iter().collect()
}

/// the nodes that open a dialog: each is shown in a state that does not show the dialog, and sends an event that leads
/// from there to a state that shows it (SPEC.md §4, the node that opened a dialog)
pub(crate) fn openers_of(g: &Graph, dialog: &str) -> Vec<String> {
    let d = g.ui().node(dialog);
    let shows_dialog = |s: &str| d.is_some_and(|d| shown_in(d, s));
    let mut out: Vec<String> = Vec::new();
    for (id, n) in g.ui().nodes() {
        let Some(emits) = n.get("emits") else { continue };
        // the event a node sends, as the key `on[emits ?? '']` looks up
        let event = if emits.is_null() { String::new() } else { js::to_js_string(emits) };
        let opens = g.flow().state_names().into_iter().any(|s| {
            shown_in(n, s) && !shows_dialog(s) && stops_after(g, s, Some(&event)).iter().any(|t| shows_dialog(t))
        });
        if opens {
            out.push(id.to_string());
        }
    }
    out
}

/// a value as the key `nodes[v]` looks up, and as a template literal writes it (`undefined` for none)
fn key_text(v: Option<&Value>) -> String {
    v.map_or_else(|| "undefined".to_string(), js::to_js_string)
}

/// `basename(p, '.json')`
fn basename_json(p: &str) -> String {
    if p == ".json" {
        return String::new();
    }
    let base = nodepath::basename(p);
    match base.strip_suffix(".json") {
        Some(stem) if !stem.is_empty() => stem.to_string(),
        _ => base,
    }
}

pub fn check_ui(g: &Graph, warn: &mut dyn FnMut(&str)) -> Vec<UiProblem> {
    let ui = g.ui();
    let mut out: Vec<UiProblem> = Vec::new();
    let mut push = |rule: &'static str, path: Vec<String>, element: String, message: String| {
        out.push(UiProblem { rule, path, element, message });
    };
    // one node, or each node of a list (SPEC.md §4, a list of nodes, the first drawn), held as one node is
    for (state, node, path, element) in focus_entries(g) {
        match ui.node(&node) {
            None => push(
                "focus-not-shown",
                path,
                element,
                format!("focus.{state} names {node}, which is no node of ui.yaml"),
            ),
            Some(n) if !shown_in(n, &state) => push(
                "focus-not-shown",
                path,
                element,
                format!(
                    "focus.{state} gives the focus to {node}, which {state} does not show: a node has focus only where it is shown (its in and unless, SPEC.md §4)"
                ),
            ),
            Some(_) => {}
        }
    }
    for (i, e) in ui.edges().iter().enumerate() {
        let Some(rf) = e.value().get("returnsFocus") else { continue };
        // `const [dialog, node] = e.returnsFocus`: a list's first two items, a string's first two characters; any other
        // value (which the TypeScript checker could not take apart) is passed over
        let (dialog, node): (Option<Value>, Option<Value>) = match rf {
            Value::Array(items) => (items.first().cloned(), items.get(1).cloned()),
            Value::String(s) => {
                let mut chars = s.chars().map(|c| Value::String(c.to_string()));
                (chars.next(), chars.next())
            }
            _ => continue,
        };
        let dialog = key_text(dialog.as_ref());
        let path = vec!["edges".to_string(), i.to_string()];
        let element = format!("edges/returnsFocus/{dialog}");
        let d = ui.node(&dialog);
        if !is_dialog(d) {
            let what = if d.is_none() { "no node of ui.yaml" } else { "not a dialog" };
            push(
                "returns-focus-not-dialog",
                path,
                element,
                format!(
                    "returnsFocus starts at {dialog}, which is {what}: it starts at a page node whose role is dialog or alertdialog (SPEC.md §4)"
                ),
            );
            continue;
        }
        // one node, the nodes that open the dialog, or OPENER: whichever node opens it
        let opener = node.as_ref().is_some_and(|v| v.as_str() == Some(OPENER));
        let several = node.as_ref().is_some_and(Value::is_array) || opener;
        let targets: Vec<String> = match &node {
            _ if opener => openers_of(g, &dialog),
            Some(Value::Array(items)) => items.iter().map(js::to_js_string).collect(),
            other => vec![key_text(other.as_ref())],
        };
        if opener && targets.is_empty() {
            push(
                "focus-not-shown",
                path,
                element,
                format!(
                    "returnsFocus gives the focus of {dialog} back to the node that opened it, but no node opens it: none sends an event that leads from a state without the dialog to one that shows it (SPEC.md §4)"
                ),
            );
            continue;
        }
        let into = closes_into(g, &dialog);
        // the edge's whenGone: the node, or each node of a list, that has the focus where the one it names is gone
        // (SPEC.md §4, each dialog's own node where its opener is gone), shown, by its in and unless, in a state the
        // dialog closes into; one that is no node keeps the graph from loading, and one that is no name is the
        // schema's to say
        let v = e.value().get("whenGone");
        let one = !v.is_some_and(Value::is_array);
        let gone_to = focus_targets(v, false);
        let when_gone: Vec<(usize, &str, UiNode<'_>)> =
            gone_to.iter().filter_map(|(j, t)| ui.node(&t.node).map(|n| (*j, t.node.as_str(), n))).collect();
        for &(j, w, n) in &when_gone {
            if into.iter().any(|s| shown_in(n, s)) {
                continue;
            }
            let place = if into.is_empty() {
                format!("the dialog {dialog} never closes into a state the flow stops in")
            } else {
                format!("no state {dialog} closes into shows it ({})", listed(&into))
            };
            let mut at = vec!["edges".to_string(), i.to_string(), "whenGone".to_string()];
            let mut element = format!("edges/whenGone/{dialog}");
            if !one {
                at.push(j.to_string());
                element = format!("{element}/{w}");
            }
            push(
                "focus-not-shown",
                at,
                element,
                format!(
                    "whenGone gives the focus of {dialog} to {w} where the node its returnsFocus names is gone, but {place} (SPEC.md §4)"
                ),
            );
        }
        for t in &targets {
            let at = if several { format!("{element}/{t}") } else { element.clone() };
            let Some(target) = ui.node(t) else {
                push(
                    "focus-not-shown",
                    path.clone(),
                    at,
                    format!("returnsFocus gives the focus of {dialog} to {t}, which is no node of ui.yaml"),
                );
                continue;
            };
            if into.iter().any(|s| shown_in(target, s)) {
                continue;
            }
            // where the node is no longer drawn, the edge's whenGone, else focus.<state>, gives the focus (SPEC.md §4,
            // an opener that is gone): a node no state it closes into shows is held only where one of them has neither,
            // a whenGone shown there or a focus of its own
            let unsaid: Vec<String> = into
                .iter()
                .filter(|s| !when_gone.iter().any(|&(_, _, n)| shown_in(n, s)))
                .filter(|s| ui.focus().is_none_or(|f| f.get(s.as_str()).is_none()))
                .cloned()
                .collect();
            if !into.is_empty() && unsaid.is_empty() {
                continue;
            }
            let place = if into.is_empty() {
                format!("the dialog {dialog} never closes into a state the flow stops in")
            } else {
                let has = if unsaid.len() == 1 { "has" } else { "have" };
                let names: Vec<String> = when_gone.iter().map(|&(_, w, _)| w.to_string()).collect();
                let neither = if names.is_empty() {
                    "no focus.<state>, which gives".to_string()
                } else {
                    let does = if unsaid.len() == 1 { "does" } else { "do" };
                    format!("no focus.<state> and {does} not show {}, the edge's whenGone, which give", either(&names))
                };
                format!(
                    "no state {dialog} closes into shows it ({}), and {} {has} {neither} the focus where the node is no longer drawn",
                    listed(&into),
                    listed(&unsaid)
                )
            };
            let who = if opener { format!("back to {t}, which opens it,") } else { format!("to {t},") };
            push(
                "focus-not-shown",
                path.clone(),
                at,
                format!("returnsFocus gives the focus of {dialog} {who} but {place} (SPEC.md §4)"),
            );
        }
    }
    // a node's own whenGone and whenStays (SPEC.md §4, a pressed node that is gone, and one that stays): each node of
    // them shown, by its in and unless, in a state a press of the node leads to; one that is no node keeps the graph
    // from loading, and one on a node that sends no event is the schema's to say
    for (id, n) in ui.nodes() {
        let Some(emits) = n.get("emits") else { continue };
        let event = if emits.is_null() { String::new() } else { js::to_js_string(emits) };
        let mut leads: Option<Vec<String>> = None;
        for (key, fate) in [("whenGone", "is gone"), ("whenStays", "is still drawn")] {
            let Some(v) = n.get(key) else { continue };
            let one = !v.is_array();
            let leads = leads.get_or_insert_with(|| press_leads_to(g, n));
            for (j, t) in focus_targets(Some(v), false) {
                let (w, Some(wn)) = (t.node.as_str(), ui.node(&t.node)) else { continue };
                if leads.iter().any(|s| shown_in(wn, s)) {
                    continue;
                }
                let place = if leads.is_empty() {
                    format!("its event {event} leads to no state the flow stops in")
                } else {
                    format!("no state its event {event} leads to shows it ({})", listed(leads))
                };
                let mut at = vec!["nodes".to_string(), id.to_string(), key.to_string()];
                let mut element = format!("nodes/{id}/{key}");
                if !one {
                    at.push(j.to_string());
                    element = format!("{element}/{w}");
                }
                push(
                    "focus-not-shown",
                    at,
                    element,
                    format!(
                        "{key} of {id} gives the focus to {w} where {id}, pressed, {fate}, but {place} (SPEC.md §4)"
                    ),
                );
            }
        }
    }
    // a field's value in words of the catalog, held as every other node's words are
    let mut words = |v: Label<'_>, row: Option<&Object>| {
        // `[...(v.key === undefined ? [] : [v.key]), ...(v.oneOf ?? [])]`, each key as `g.catalog[key]` looks it up: a
        // list's items or a string's characters; any other value (which the TypeScript checker could not spread) is
        // passed over
        let mut keys: Vec<String> = v.value().get("key").map(js::to_js_string).into_iter().collect();
        match v.value().get("oneOf") {
            Some(Value::Array(items)) => keys.extend(items.iter().map(js::to_js_string)),
            Some(Value::String(s)) => keys.extend(s.chars().map(String::from)),
            _ => {}
        }
        for key in keys {
            // a message that is no string is read as missing
            let Some(message) = g.message(&key) else {
                warn(&format!("catalog key {key} is missing"));
                continue;
            };
            read_message(g, &key, message, v.params(), row, &mut *warn);
        }
    };
    for (_, n) in ui.nodes() {
        if let Some(v) = n.value_label() {
            // a repeat node's words for each of its sample rows, which its params may read (SPEC.md §4)
            match n.repeat().and_then(|r| ui.rows(r)) {
                Some(rows) => rows.iter().for_each(|row| words(v, row.as_object())),
                None => words(v, None),
            }
        }
    }
    // a control with no role: a screen reader, a replay and kit check find a field or an action by its WAI-ARIA role,
    // unless it says it is a native control WAI-ARIA gives no role (`native`), found by its name among its kind
    for (id, n) in ui.nodes() {
        let what = match n.kind() {
            Some("field") => "a field",
            Some("action") => "an action",
            _ => continue,
        };
        if n.get("role").is_some() || n.get("native").is_some() {
            continue;
        }
        push(
            "role-missing",
            vec!["nodes".to_string(), id.to_string()],
            format!("nodes/{id}"),
            format!(
                "{id} is {what} with no role: a screen reader, a replay and kit check find a control by its WAI-ARIA role (textbox, combobox, button, link, ...), and kit check holds only its name and state; a native control WAI-ARIA gives no role (a date, time or file input, a summary) says so with `native` (SPEC.md §4)"
            ),
        );
    }
    // the flow's name for its users, in the catalog of every locale, as the changes note is
    let task = ui.task().and_then(|t| t.get_str("key"));
    if let Some(task) = task
        && !ui.absent()
    {
        let catalog = ui.catalog().unwrap_or("");
        let locales: Vec<String> = match ui.value().get("locales") {
            None | Some(Value::Null) => vec![basename_json(catalog)],
            Some(Value::Array(items)) => items.iter().map(js::to_js_string).collect(),
            Some(Value::String(s)) => s.chars().map(String::from).collect(),
            Some(_) => Vec::new(), // not a list: the TypeScript checker could not go through it
        };
        for locale in locales {
            let file = nodepath::join(&[&g.dir, &nodepath::dirname(catalog), &format!("{locale}.json")]);
            let read = sources::read_text(&file).ok().and_then(|t| js::json_parse(&t).ok());
            let name = read.as_ref().and_then(|c| c.get_str(task));
            if name.is_some_and(|n| !js::trim(n).is_empty()) {
                continue;
            }
            push(
                "task-locale",
                vec!["task".to_string()],
                format!("task/{locale}"),
                format!("the flow's name for its users, {task}, is not in the {locale} catalog (SPEC.md §4)"),
            );
        }
    }
    // a node marked to yield to the focus another screen placed, where no rule gives it the focus; the targets are read
    // only for a graph that marks one
    let yielding: Vec<&str> = ui.nodes().filter(|(_, n)| n.yields_focus()).map(|(id, _)| id).collect();
    let given = if yielding.is_empty() { HashSet::new() } else { focus_given(g) };
    for id in yielding {
        if given.contains(id) {
            continue;
        }
        push(
            YIELDS_FOCUS_UNUSED,
            vec!["nodes".to_string(), id.to_string(), YIELDS_FOCUS.to_string()],
            format!("nodes/{id}/{YIELDS_FOCUS}"),
            format!(
                "{id} is marked {YIELDS_FOCUS}, but no rule gives it the focus: no page's initialFocus, returnsFocus, whenGone, whenStays or focus.<state> names it. The marker says where a node that is given the focus leaves it to another screen, so here it changes nothing (SPEC.md §4)"
            ),
        );
    }
    // a node marked to stay usable while a step runs, where no step shows it enabled, or whose event no state is held to
    for (id, n) in ui.nodes() {
        if !during_step(n) {
            continue;
        }
        let why = if n.emits() == Some(NAVIGATE) {
            "it sends NAVIGATE, the person leaving the page, which is possible in every state (SPEC.md §2)".to_string()
        } else if !g.flow().states().any(|(s, st)| step_shows_enabled(n, s, st)) {
            let by = if n.get("readOnlyIn").is_some() {
                "in, unless, disabledIn and readOnlyIn"
            } else {
                "in, unless and disabledIn"
            };
            format!("no state that runs a step (invoke) shows it enabled, by its {by}")
        } else {
            continue;
        };
        push(
            DURING_STEP_UNUSED,
            vec!["nodes".to_string(), id.to_string(), DURING_STEP.to_string()],
            format!("nodes/{id}/{DURING_STEP}"),
            format!(
                "{id} is marked {DURING_STEP}, but {why}: the marker keeps a node usable while its state's step runs, and holds its event where the step's outcome leads, so here it changes nothing (SPEC.md §4)"
            ),
        );
    }
    out
}

/// `focus.<state>` to a node that a modal dialog makes absent in every situation of the state the flow reaches: the
/// node is inert there, outside the dialog that has the focus (SPEC.md §4, A modal dialog), so it is focus-not-shown
pub fn check_modal_focus(g: &Graph, m: &Model, ex: &Exploration) -> Vec<UiProblem> {
    // one node, or each node of a list
    let entries = focus_entries(g);
    let modal = Modal::new(g, m, ex);
    if !modal.any() || entries.is_empty() {
        return Vec::new();
    }
    // for each entry: whether a situation of its state was reached, and the dialog that made the node absent in each
    // (None once one situation did not)
    let mut seen: Vec<(bool, Option<&str>)> = vec![(false, None); entries.len()];
    // each entry's state by its place among the walk's states, and whether its node is outside the modal dialogs; the
    // modal dialog a situation shows is read once for all its entries (Modal::behind, for each)
    let at_of: Vec<u32> = entries.iter().map(|(s, ..)| m.state_index(s)).collect();
    let outside: Vec<bool> = entries.iter().map(|(_, node, ..)| modal.is_outside(node)).collect();
    let mut ctx = Vec::new();
    for i in 0..ex.len() {
        let at = ex.state_at(i);
        let mut shown: Option<Option<&str>> = None;
        for k in 0..entries.len() {
            if at_of[k] != at || (seen[k].0 && seen[k].1.is_none()) {
                continue;
            }
            let behind = if outside[k] {
                *shown.get_or_insert_with(|| {
                    ex.ctx_into(i, &mut ctx);
                    modal.shown_modal(ex.state(i), &ctx)
                })
            } else {
                None
            };
            seen[k] = (true, if seen[k].0 { seen[k].1.and(behind) } else { behind });
        }
    }
    let mut out = Vec::new();
    for ((state, node, path, element), (reached, behind)) in entries.iter().zip(seen) {
        let (true, Some(dialog)) = (reached, behind) else { continue };
        out.push(UiProblem {
            rule: "focus-not-shown",
            path: path.clone(),
            element: element.clone(),
            message: format!(
                "focus.{state} gives the focus to {node}, which the modal dialog {dialog} makes absent wherever the flow is in {state}: while a modal dialog is shown, the nodes outside it are inert, and the focus is inside the dialog (SPEC.md §4)"
            ),
        });
    }
    out
}

/// `check_modal_focus` over the walk `check` makes (`crate::lazy`): the dialog of an entry is the one the first
/// situation of its state shows, as over every situation, where every situation shows one
pub fn check_modal_focus_walk(g: &Graph, m: &Model, lz: &Lazy) -> Vec<UiProblem> {
    if !lz.is_lazy() {
        return check_modal_focus(g, m, &lz.ex);
    }
    let entries = focus_entries(g);
    let modal = Modal::of_walk(g, m, lz);
    if !modal.any() || entries.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut ctx = Vec::new();
    for (state, node, path, element) in &entries {
        let at = m.state_index(state);
        let pairs = lz.in_state(at);
        if pairs.is_empty() || !modal.is_outside(node) {
            continue;
        }
        // a situation of the state that shows no modal dialog
        let mut bare = false;
        for &p in pairs {
            lz.ex.ctx_into(p as usize, &mut ctx);
            lz.each(m, p as usize, &ctx, &mut |s, c| modal.shown_modal(s, c).is_none(), &mut |_, _, none| {
                bare |= none;
                !bare
            });
            if bare {
                break;
            }
        }
        if bare {
            continue;
        }
        let Some((_, first)) = lz.first(m, pairs, &mut |s, c| Some(modal.shown_modal(s, c))) else { continue };
        let Some(dialog) = first.value else { continue };
        out.push(UiProblem {
            rule: "focus-not-shown",
            path: path.clone(),
            element: element.clone(),
            message: format!(
                "focus.{state} gives the focus to {node}, which the modal dialog {dialog} makes absent wherever the flow is in {state}: while a modal dialog is shown, the nodes outside it are inert, and the focus is inside the dialog (SPEC.md §4)"
            ),
        });
    }
    out
}

/// the node key of a node that takes the focus only where it is on nothing or on this graph's own screen (SPEC.md §4,
/// a node that yields to the focus another screen placed)
pub const YIELDS_FOCUS: &str = "yieldsFocus";

/// the rule of a node marked `yieldsFocus` that no focus rule gives the focus to (SPEC.md §4)
pub const YIELDS_FOCUS_UNUSED: &str = "yields-focus-unused";

/// every node a rule of SPEC.md §4, Focus, may give the focus to: a page's `initialFocus`, a `returnsFocus` (one node,
/// each of a list, or each node that opens the dialog for `opener`) and its edge's `whenGone`, a node's own `whenGone`
/// and `whenStays`, and `focus.<state>`
fn focus_given(g: &Graph) -> HashSet<String> {
    let ui = g.ui();
    let mut out: HashSet<String> = focus_entries(g).into_iter().map(|(_, node, _, _)| node).collect();
    for (_, n) in ui.nodes() {
        out.extend(n.initial_focus().map(str::to_string));
        out.extend(n.when_gone().into_iter().chain(n.when_stays()).map(|t| t.node));
    }
    for e in ui.edges() {
        out.extend(e.when_gone().into_iter().map(|t| t.node));
        match e.returns_focus() {
            Some((dialog, FocusTarget::One(OPENER))) => out.extend(openers_of(g, dialog)),
            Some((_, FocusTarget::One(t))) => {
                out.insert(t.to_string());
            }
            Some((_, FocusTarget::Any(list))) => out.extend(list.into_iter().map(str::to_string)),
            None => {}
        }
    }
    out
}

/// the node key that keeps a node usable while its state's step runs, its event handled once the step ends, by the
/// state the step's outcome enters (SPEC.md §4)
pub const DURING_STEP: &str = "duringStep";

/// the rule of a node marked `duringStep` where the marker can change nothing (SPEC.md §4)
pub const DURING_STEP_UNUSED: &str = "during-step-unused";

/// whether a node is marked to stay usable while a step runs: `duringStep: true`
pub fn during_step(n: UiNode<'_>) -> bool {
    matches!(n.get(DURING_STEP), Some(Value::Bool(true)))
}

/// whether a state runs a step: it has `invoke`, and ends with DONE or FAIL.<class> (SPEC.md §2, Events)
fn runs_step(st: State<'_>) -> bool {
    st.invoke().is_some()
}

/// whether a state that runs a step shows a node, by its `in` and `unless`, and does not disable it by `disabledIn` or
/// make it read-only by `readOnlyIn`
fn step_shows_enabled(n: UiNode<'_>, state: &str, st: State<'_>) -> bool {
    runs_step(st) && !st.is_final() && shown_in(n, state) && !takes_no_input(n, state)
}

/// whether a node takes no input in a state, whatever the context: it is disabled there (`disabledIn`), or a field
/// shown read-only there (`readOnlyIn`), which keeps its value and its focus and sends no event (SPEC.md §4)
pub fn takes_no_input(n: UiNode<'_>, state: &str) -> bool {
    n.disabled_in().contains(&state) || n.read_only_in().contains(&state)
}

/// whether an event ends a step: DONE, or FAIL.<class> (SPEC.md §2, Events)
fn is_outcome(event: &str) -> bool {
    event == "DONE" || event == "FAIL" || event.starts_with("FAIL.")
}

/// the rule of a node whose event a state that shows it enabled does not handle (SPEC.md §4)
pub const EVENT_UNHANDLED: &str = "event-unhandled";

/// the person leaving the page (SPEC.md §2, Events), which is possible in every state
const NAVIGATE: &str = "NAVIGATE";

/// A node that sends an event (`emits`) in a state that shows it and does not disable it, and that has no transition on
/// that event: where in ui.yaml, what it is about, its words, and, when the node's `when` or `disabledWhen` decided it,
/// the way to the first situation that shows it enabled. For a node marked `duringStep` in a state that runs a step, it
/// is the state the step's outcome leads to that does not handle the event (`lands`), and the way is always given: to
/// that state, through the situation of the step that shows the node enabled.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unhandled {
    pub node: String,
    pub state: String,
    pub event: String,
    /// where in ui.yaml: the node
    pub path: Vec<String>,
    pub element: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reached: Option<PathResult>,
    /// for a node marked `duringStep`: the state the step's outcome stops in, which shows the node enabled and does not
    /// handle its event; `reached` is the way there
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lands: Option<String>,
}

/// a (node, state) pair that may be one, until a situation of the state shows the node enabled; `marked` when the
/// node is marked `duringStep` and the state runs a step, so that its event is held where the step's outcome leads
#[derive(Debug, Clone, Copy)]
struct Pending<'a> {
    node: &'a str,
    n: UiNode<'a>,
    state: &'a str,
    event: &'a str,
    when: Option<&'a str>,
    disabled_when: Option<&'a str>,
    marked: bool,
}

/// A repeat node's `disabledWhen` that reads the node's place among the rows (`repeat.first`, `repeat.last`,
/// `repeat.index`; SPEC.md §4), as it holds in every row. The rows are the app's: however many it draws, a press may
/// come from any row, so the node is disabled in a situation only where its `disabledWhen` holds whatever the row's
/// place (`surely`). Returns None for any other node or expression, which is read as it is.
pub(crate) fn every_row(n: UiNode<'_>, disabled_when: Option<&str>) -> Option<String> {
    let src = disabled_when.filter(|_| n.repeat().is_some())?;
    let e = parse_expr(src).ok()?;
    identifiers(&e).iter().any(|name| is_row_place(name)).then(|| source(&surely(&e, &is_row_place, true)))
}

/// An expression a node gives under `key`: Some(None) when it gives none, None when it is no string (the schema's to
/// report, and not read here)
pub(crate) fn expression<'a>(n: UiNode<'a>, key: &str) -> Option<Option<&'a str>> {
    match n.get(key) {
        None => Some(None),
        Some(Value::String(s)) => Some(Some(s.as_str())),
        Some(_) => None,
    }
}

/// whether an expression made ready holds in a situation; None when it cannot be made ready or throws there
fn holds<F: Fn(&str, &[u16]) -> crate::error::Result<bool>>(
    t: &crate::error::Result<F>,
    state: &str,
    ctx: &[u16],
) -> Option<bool> {
    t.as_ref().ok().and_then(|test| test(state, ctx).ok())
}

/// whether a node that its state shows and does not disable, by its `in`, `unless`, `disabledIn` and `readOnlyIn`, is
/// shown enabled in a situation of that state: its `when` holds there and its `disabledWhen` does not; None when either
/// throws there
pub(crate) fn enabled_in<F: Fn(&str, &[u16]) -> crate::error::Result<bool>>(
    (when, disabled_when): &(Option<crate::error::Result<F>>, Option<crate::error::Result<F>>),
    state: &str,
    ctx: &[u16],
) -> Option<bool> {
    let shown = when.as_ref().map_or(Some(true), |t| holds(t, state, ctx))?;
    let disabled = disabled_when.as_ref().map_or(Some(false), |t| holds(t, state, ctx))?;
    Some(shown && !disabled)
}

/// a situation, as a walk of a press made while a step runs keeps it: its state and its context
type Situation = (Rc<str>, Box<[u16]>);

/// a situation the flow stops in once a step ends: its state and context, and the outcomes (DONE, FAIL.<class>) taken
/// to it from the step the press was made in
#[derive(Debug, Clone)]
struct Stop {
    state: Rc<str>,
    ctx: Box<[u16]>,
    events: Vec<Rc<str>>,
}

/// The situations a step's outcomes (DONE, FAIL.<class>) lead to from one of its situations, past states with
/// `always`, which are passed at once, and but the exits, whose page is outside the flow: the same for every node, so
/// made once for each situation of a step. The steps are the ones the exploration took, so none throws.
fn outcome_stops(g: &Graph, m: &Model, state: &str, ctx: &[u16]) -> Vec<Stop> {
    let mut out = Vec::new();
    let mut seen: HashSet<Situation> = HashSet::new();
    // the step's situation, and those past states with `always`, each with the outcomes taken to it
    let mut todo: VecDeque<Stop> = VecDeque::new();
    todo.push_back(Stop { state: Rc::from(state), ctx: Box::from(ctx), events: Vec::new() });
    while let Some(Stop { state: s, ctx: c, events }) = todo.pop_front() {
        let passing = g.flow().state(&s).is_some_and(|st| st.0.get("always").is_some());
        for step in m.steps(&s, &c).unwrap_or_default() {
            // a state with `always` is passed at once; a step's other events leave it before it ends
            let follows = match step.event.as_deref() {
                None => passing,
                Some(e) => !passing && is_outcome(e),
            };
            let Some(next) = g.flow().state(&step.target).filter(|_| follows) else { continue };
            if next.is_final() {
                continue;
            }
            let mut way = events.clone();
            way.extend(step.event);
            if next.0.get("always").is_some() {
                if seen.insert((step.target.clone(), step.ctx.clone())) {
                    todo.push_back(Stop { state: step.target, ctx: step.ctx, events: way });
                }
                continue;
            }
            out.push(Stop { state: step.target, ctx: step.ctx, events: way });
        }
    }
    out
}

/// what a stop does with a press made while a step ran: handles it (a transition on its event in its `on`), or shows
/// the node disabled or not at all (`Done`), runs a step of its own that shows the node enabled, where the press waits
/// again (`Waits`), or shows it enabled and does not handle it (`Left`). A `when` or a `disabledWhen` that throws there
/// decides nothing.
enum Judged {
    Done,
    Waits,
    Left,
}

fn judge(g: &Graph, event: &str, enabled: &dyn Fn(&str, &[u16]) -> Option<bool>, stop: &Stop) -> Judged {
    let Some(st) = g.flow().state(&stop.state) else { return Judged::Done };
    if st.on_event(event).is_some() || enabled(&stop.state, &stop.ctx) != Some(true) {
        Judged::Done
    } else if runs_step(st) {
        Judged::Waits
    } else {
        Judged::Left
    }
}

/// Where a press of a node marked `duringStep`, made in a situation of a state that runs a step and shows it enabled,
/// is handled (SPEC.md §4): once the step ends, in the situations its outcomes lead to (`stops`, from
/// `outcome_stops`). Each is done with it, or runs a step of its own and shows the node enabled, and then the press
/// waits again, for that step's outcomes, onward. The first situation that leaves it unhandled, and the outcomes taken
/// to it; None when there is none. `waited` holds the situations of steps the press waited in again on the walks for
/// this node and state: each is walked once, so that a cycle of steps ends, and a walk that found nothing leaves those
/// it passed walked to their end.
fn lands_unhandled(
    g: &Graph,
    m: &Model,
    event: &str,
    enabled: &dyn Fn(&str, &[u16]) -> Option<bool>,
    stops: &[Stop],
    waited: &mut HashSet<Situation>,
) -> Option<(String, Vec<String>)> {
    let left = |s: &Stop| Some((s.state.to_string(), s.events.iter().map(|e| e.to_string()).collect()));
    let mut todo: VecDeque<Stop> = VecDeque::new();
    for stop in stops {
        match judge(g, event, enabled, stop) {
            Judged::Done => {}
            Judged::Waits => todo.push_back(stop.clone()),
            Judged::Left => return left(stop),
        }
    }
    while let Some(stop) = todo.pop_front() {
        if !waited.insert((stop.state.clone(), stop.ctx.clone())) {
            continue;
        }
        for next in outcome_stops(g, m, &stop.state, &stop.ctx) {
            let next = Stop { events: stop.events.iter().cloned().chain(next.events).collect(), ..next };
            match judge(g, event, enabled, &next) {
                Judged::Done => {}
                Judged::Waits => todo.push_back(next),
                Judged::Left => return left(&next),
            }
        }
    }
    None
}

/// Every node whose event (`emits`) a state that shows it enabled does not handle, once per node and state, in the
/// order of the nodes and then of the states (SPEC.md §4). A node is shown enabled in a situation (a state and a
/// context) the exploration reached when the state is in its `in` and not in its `unless`, its `when` holds in that
/// context, the state is not in its `disabledIn` nor, for a field, its `readOnlyIn` (a read-only field takes no input,
/// so it sends no event there), and its `disabledWhen` does not hold there. The state handles the
/// event when it has a transition on it in its `on`. Flows have no nested states and no transitions outside their
/// states (SPEC.md §2, Several flows), so a state's `on` is all it handles. Three are not held (SPEC.md §2):
/// - `NAVIGATE`, the person leaving the page, which is always possible: a node that sends it is never one;
/// - an exit (`type: final`), which has no transitions: what a node on its page does is outside the flow (a new run, or
///   another flow);
/// - a state with `always`, which is passed at once (and §4 Focus: "a state with `always` is passed at once"), so
///   nothing is pressed there.
///
/// A node marked `duringStep` stays usable while a step runs, and its event is handled once the step ends: in a state
/// that runs a step (`invoke`), the state need not handle it, and the situations the step's outcomes lead to are held
/// instead (`lands_unhandled`), from each situation of the step that shows the node enabled.
///
/// The exploration is `check`'s own: a flow whose exploration fails does not load, and none of its rules is read; one
/// that has no situation (no start) reaches no state, and, as for its assertions, nothing is found. A `when` or a
/// `disabledWhen` that does not parse keeps the graph from loading; one that throws in a situation decides nothing, and
/// the pair is passed over.
pub fn check_events(g: &Graph, m: &Model, ex: &Exploration) -> Vec<Unhandled> {
    let pending = pending_of(g);
    if pending.is_empty() {
        return Vec::new();
    }
    events_over(g, m, ex, pending)
}

/// each node that sends an event and each state that shows it, takes its input and has no transition on the event
fn pending_of(g: &Graph) -> Vec<Pending<'_>> {
    let mut pending: Vec<Pending<'_>> = Vec::new();
    for (node, n) in g.ui().nodes() {
        let Some(event) = n.emits().filter(|&e| e != NAVIGATE) else { continue };
        let (Some(when), Some(disabled_when)) = (expression(n, "when"), expression(n, "disabledWhen")) else {
            continue;
        };
        let marked = during_step(n);
        for (state, st) in g.flow().states() {
            let passed = st.is_final() || st.0.get_array("always").is_some();
            if passed || !shown_in(n, state) || takes_no_input(n, state) || st.on_event(event).is_some() {
                continue;
            }
            pending.push(Pending { node, n, state, event, when, disabled_when, marked: marked && runs_step(st) });
        }
    }
    pending
}

fn events_over<'a>(g: &'a Graph, m: &Model, ex: &Exploration, pending: Vec<Pending<'a>>) -> Vec<Unhandled> {
    // a node outside a modal dialog the situation shows is absent there, so it is not pressed (SPEC.md §4)
    let modal = Modal::new(g, m, ex);
    // a repeat node's disabledWhen that reads its place among the rows disables it only where it holds in every row:
    // the flow does not know how many rows the app draws, so a row in which it does not hold may always be there
    let disabled_srcs: Vec<Option<String>> = pending.iter().map(|p| every_row(p.n, p.disabled_when)).collect();
    // each one's expressions made ready once; one that does not parse is passed over
    let testers: Vec<_> = pending
        .iter()
        .zip(&disabled_srcs)
        .map(|(p, every)| (p.when.map(|s| m.tester(s)), every.as_deref().or(p.disabled_when).map(|s| m.tester(s))))
        .collect();
    let mut open: Vec<bool> = testers
        .iter()
        .map(|(w, d)| w.as_ref().is_none_or(Result::is_ok) && d.as_ref().is_none_or(Result::is_ok))
        .collect();
    let mut left = open.iter().filter(|&&o| o).count();
    let mut hit: Vec<Option<usize>> = vec![None; pending.len()];
    // for a marked pair: where the press lands unhandled, and the outcomes taken there; and the steps it waited in
    let mut lands: Vec<Option<(String, Vec<String>)>> = vec![None; pending.len()];
    let mut waited: Vec<HashSet<Situation>> = vec![HashSet::new(); pending.len()];
    // the pairs pending in each state, by the state's place in the exploration, found the first time it is reached
    let mut at_state: Vec<Option<Vec<usize>>> = Vec::new();
    let mut ctx = Vec::new();
    let mut i = 0;
    while i < ex.len() && left > 0 {
        let at = ex.state_at(i) as usize;
        if at_state.len() <= at {
            at_state.resize(at + 1, None);
        }
        let here = at_state[at].get_or_insert_with(|| {
            let state = ex.state(i);
            (0..pending.len()).filter(|&k| pending[k].state == state).collect()
        });
        if !here.is_empty() {
            ex.ctx_into(i, &mut ctx);
        }
        let state = ex.state(i);
        // where the step's outcomes lead from here, for the nodes marked duringStep; made once for them all
        let mut stops: Option<Vec<Stop>> = None;
        for &k in here.iter() {
            if !open[k] {
                continue;
            }
            let p = &pending[k];
            let here = enabled_in(&testers[k], state, &ctx).map(|e| e && modal.behind(p.node, state, &ctx).is_none());
            match here {
                // a press while the step runs waits for its outcome: held where that leads, from every situation
                Some(true) if p.marked => {
                    let enabled = |s: &str, c: &[u16]| {
                        let shown = shown_in(p.n, s) && !takes_no_input(p.n, s);
                        let enabled = if shown { enabled_in(&testers[k], s, c) } else { Some(false) };
                        enabled.map(|e| e && modal.behind(p.node, s, c).is_none())
                    };
                    let stops = stops.get_or_insert_with(|| outcome_stops(g, m, state, &ctx));
                    if let Some(l) = lands_unhandled(g, m, p.event, &enabled, stops, &mut waited[k]) {
                        hit[k] = Some(i);
                        lands[k] = Some(l);
                        open[k] = false;
                        left -= 1;
                    }
                }
                Some(true) => {
                    hit[k] = Some(i);
                    open[k] = false;
                    left -= 1;
                }
                Some(false) => {}
                // an expression that throws here decides nothing for the pair
                None => {
                    open[k] = false;
                    left -= 1;
                }
            }
        }
        i += 1;
    }
    let mut out = Vec::new();
    for ((p, h), l) in pending.iter().zip(hit).zip(lands) {
        let Some(h) = h else { continue };
        out.push(unhandled(g, p, path_to(m, ex, h), l));
    }
    out
}

/// what `check_events` says of a node and a state that shows it enabled and leaves its event unhandled: `way` is the
/// way to the first situation that shows it so, and `lands` where a press made while the step runs lands unhandled, and
/// the outcomes taken to it
fn unhandled(g: &Graph, p: &Pending<'_>, way: PathResult, lands: Option<(String, Vec<String>)>) -> Unhandled {
    {
        let l = lands;
        let Pending { node, state, event, when, disabled_when, .. } = *p;
        // a disabledWhen read in every row (every_row) does not hold in some row the app may draw
        let rows = if every_row(p.n, disabled_when).is_some() { " in every row" } else { "" };
        let cond = match (when, disabled_when) {
            (None, None) => String::new(),
            (Some(w), None) => format!(" (where its when, {w}, holds)"),
            (None, Some(d)) => format!(" (where its disabledWhen, {d}, does not hold{rows})"),
            (Some(w), Some(d)) => format!(" (where its when, {w}, holds and its disabledWhen, {d}, does not{rows})"),
        };
        let in_step = g.flow().state(state).is_some_and(runs_step);
        let (message, reached, lands) = match l {
            Some((lands, after)) => {
                let message = format!(
                    "node {node} sends {event}, and {state} shows it enabled{cond} while its step runs; it is marked {DURING_STEP}, so a press there is handled once the step ends, but after {} the flow stops in {lands}, which shows it enabled and has no on.{event}: where a step's outcome leads, a node marked {DURING_STEP} has its event handled, or is disabled (disabledIn, disabledWhen) or not shown (SPEC.md §4)",
                    after.join(", then ")
                );
                let mut way = way;
                way.events.extend(after);
                (message, Some(way), Some(lands))
            }
            None => {
                let marker = if in_step {
                    format!(
                        ", or, as the state runs a step, marked {DURING_STEP}, so that its event is handled where the step's outcome leads"
                    )
                } else {
                    String::new()
                };
                let message = format!(
                    "node {node} sends {event}, and {state} shows it enabled{cond} but has no on.{event}: a node shown and not disabled can be pressed, so the state handles its event, or the node is disabled there (disabledIn, disabledWhen) or not shown{marker} (SPEC.md §4)"
                );
                let reached = (when.is_some() || disabled_when.is_some()).then_some(way);
                (message, reached, None)
            }
        };
        Unhandled {
            node: node.to_string(),
            state: state.to_string(),
            event: event.to_string(),
            path: vec!["nodes".to_string(), node.to_string()],
            element: format!("nodes/{node}/emits/{event}/{state}"),
            message,
            reached,
            lands,
        }
    }
}

/// a node's situation that a search over the lazy walk stops at: one that shows it enabled and leaves its event
/// unhandled (and, for a node marked duringStep, where the press lands unhandled), or one whose expressions throw,
/// which decides nothing
enum Pressed {
    Left(Option<(String, Vec<String>)>),
    Nothing,
}

/// `check_events` over the walk `check` makes (`crate::lazy`): for each node and state, the first situation, as over
/// every situation, that shows the node enabled and leaves its event unhandled
pub fn check_events_walk(g: &Graph, m: &Model, lz: &Lazy) -> Vec<Unhandled> {
    if !lz.is_lazy() {
        return check_events(g, m, &lz.ex);
    }
    let pending = pending_of(g);
    if pending.is_empty() {
        return Vec::new();
    }
    let modal = Modal::of_walk(g, m, lz);
    let disabled_srcs: Vec<Option<String>> = pending.iter().map(|p| every_row(p.n, p.disabled_when)).collect();
    let testers: Vec<_> = pending
        .iter()
        .zip(&disabled_srcs)
        .map(|(p, every)| (p.when.map(|s| m.tester(s)), every.as_deref().or(p.disabled_when).map(|s| m.tester(s))))
        .collect();
    let mut out = Vec::new();
    for (k, p) in pending.iter().enumerate() {
        let (w, d) = &testers[k];
        if !(w.as_ref().is_none_or(Result::is_ok) && d.as_ref().is_none_or(Result::is_ok)) {
            continue;
        }
        let found = lz.first(m, lz.in_state(m.state_index(p.state)), &mut |state, ctx| {
            let here = enabled_in(&testers[k], state, ctx).map(|e| e && modal.behind(p.node, state, ctx).is_none());
            match here {
                Some(true) if p.marked => {
                    let enabled = |s: &str, c: &[u16]| {
                        let shown = shown_in(p.n, s) && !takes_no_input(p.n, s);
                        let enabled = if shown { enabled_in(&testers[k], s, c) } else { Some(false) };
                        enabled.map(|e| e && modal.behind(p.node, s, c).is_none())
                    };
                    let stops = outcome_stops(g, m, state, ctx);
                    lands_unhandled(g, m, p.event, &enabled, &stops, &mut HashSet::new())
                        .map(|l| Pressed::Left(Some(l)))
                }
                Some(true) => Some(Pressed::Left(None)),
                Some(false) => None,
                None => Some(Pressed::Nothing),
            }
        });
        if let Some((_, f)) = found
            && let Pressed::Left(lands) = &f.value
        {
            out.push(unhandled(g, p, lz.path(m, &f), lands.clone()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{Error, Result};
    use crate::graph::load_with;
    use crate::model::explore;

    // A flow whose editing page sends SAVE, TOGGLE and BACK_TO_LIST: SAVE leads to saving, where the step runs and busy
    // is true, and past checking (an `always`) to the exit saved, or to failed, where the person may retry; BACK_TO_LIST
    // leaves for the exit left. ready starts from either value; lost is reached by nothing.
    const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: t
initial: editing
context:
  ready: { values: [false, true], initial: any }
  busy: { values: [false, true], initial: false }
effects:
  start: { set: { busy: true } }
states:
  editing:
    on:
      SAVE: { target: saving, effect: [start] }
      TOGGLE: editing
      BACK_TO_LIST: left
  saving:
    invoke: { action: save }
    on:
      DONE: checking
      FAIL: failed
  failed:
    by: human
    on:
      RETRY: saving
  checking:
    always: [saved]
  saved: { type: final }
  left: { type: final }
  lost:
    on:
      SAVE: saving
";

    /// a graph of a flow and one node, `button`, given as the keys of its map in ui.yaml
    fn load_for(flow: &str, node: &str) -> Result<Graph> {
        let ui = format!(
            "schema: delurio-graph/0\nkind: ui\nid: t\nflow: t\ncatalog: catalog/en.json\nnodes:\n  button: {{ type: action, role: button, {node} }}\n"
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

    /// the pairs found for one node of a flow, each as (node, state, event)
    fn found_in(flow: &str, node: &str) -> Vec<Unhandled> {
        let g = load_for(flow, node).expect("the graph loads");
        let m = Model::new(g.flow.clone());
        let ex = explore(&m, None, None).expect("the flow explores");
        check_events(&g, &m, &ex)
    }

    fn found_for(node: &str) -> Vec<Unhandled> {
        found_in(FLOW, node)
    }

    fn states_for(node: &str) -> Vec<String> {
        found_for(node).into_iter().map(|u| u.state).collect()
    }

    #[test]
    fn a_node_shown_and_enabled_where_its_event_is_not_handled() {
        let found = found_for("emits: SAVE, in: [editing, saving]");
        assert_eq!(found.len(), 1);
        let u = &found[0];
        assert_eq!((u.node.as_str(), u.state.as_str(), u.event.as_str()), ("button", "saving", "SAVE"));
        assert_eq!(u.path, ["nodes", "button"]);
        assert_eq!(u.element, "nodes/button/emits/SAVE/saving");
        assert_eq!(
            u.message,
            "node button sends SAVE, and saving shows it enabled but has no on.SAVE: a node shown and not disabled can be pressed, so the state handles its event, or the node is disabled there (disabledIn, disabledWhen) or not shown, or, as the state runs a step, marked duringStep, so that its event is handled where the step's outcome leads (SPEC.md §4)"
        );
        assert_eq!(u.reached, None);
        assert_eq!(u.lands, None);
        // shown only where SAVE is handled
        assert!(states_for("emits: SAVE, in: [editing]").is_empty());
        // `unless` takes saving out of `in`
        assert!(states_for("emits: SAVE, in: [editing, saving], unless: [saving]").is_empty());
    }

    #[test]
    fn a_node_disabled_in_the_state_is_not_held_to_it() {
        assert!(states_for("emits: SAVE, in: [editing, saving], disabledIn: [saving]").is_empty());
        assert_eq!(states_for("emits: SAVE, in: [editing, saving], disabledIn: [editing]"), ["saving"]);
    }

    #[test]
    fn a_field_read_only_in_the_state_takes_no_input_there() {
        // a field kept read-only while its form is sent sends no event there, as a disabled one does not (SPEC.md §4)
        assert!(states_for("emits: SAVE, in: [editing, saving], readOnlyIn: [saving]").is_empty());
        assert_eq!(states_for("emits: SAVE, in: [editing, saving], readOnlyIn: [editing]"), ["saving"]);
        // a press while a step runs: the field read-only where the step's failure leads is not held there
        assert!(
            steps_for("emits: NOTE, in: [viewing, saving, failed], readOnlyIn: [failed], duringStep: true").is_empty()
        );
    }

    /// a graph of FLOW whose ui.yaml has the nodes given, and `focus` as written
    fn load_nodes(focus: &str, nodes: &str) -> Graph {
        let ui = format!(
            "schema: delurio-graph/0\nkind: ui\nid: t\nflow: t\ncatalog: catalog/en.json\nfocus: {focus}\nnodes:\n{nodes}"
        );
        let read = |file: &str| -> Result<String> {
            match file {
                "flow.yaml" => Ok(FLOW.to_string()),
                "ui.yaml" => Ok(ui.clone()),
                "catalog/en.json" => Ok("{}".to_string()),
                _ => Err(Error::graph(format!("no {file}"), None)),
            }
        };
        load_with("t", &read, &|file| matches!(file, "flow.yaml" | "ui.yaml" | "catalog/en.json"))
            .expect("the graph loads")
    }

    // the page's Save, and a dialog shown while the save runs
    const BEHIND: &str = "  page: { type: page, role: main, in: [editing, saving] }
  button: { type: action, role: button, in: [editing, saving], emits: SAVE }
  wait: { type: page, role: dialog, in: [saving] }
  waitText: { type: status, role: status, in: [saving] }
";

    #[test]
    fn a_node_outside_a_modal_dialog_is_not_pressed() {
        let found = |nodes: &str| {
            let g = load_nodes("{}", nodes);
            let m = Model::new(g.flow.clone());
            let ex = explore(&m, None, None).expect("the flow explores");
            check_events(&g, &m, &ex).into_iter().map(|u| u.state).collect::<Vec<_>>()
        };
        // the dialog makes the page behind it absent while the save runs: its Save is not pressed there
        assert!(found(BEHIND).is_empty());
        // a dialog that is not modal leaves it as it is
        assert_eq!(found(&BEHIND.replace("role: dialog,", "role: dialog, modal: false,")), ["saving"]);
        // with no dialog, as before
        assert_eq!(found(&BEHIND.replace("role: dialog,", "role: region,")), ["saving"]);
    }

    #[test]
    fn the_focus_a_state_gives_to_a_node_behind_a_modal_dialog_is_not_shown() {
        let said = |focus: &str, nodes: &str| {
            let g = load_nodes(focus, nodes);
            let m = Model::new(g.flow.clone());
            let ex = explore(&m, None, None).expect("the flow explores");
            check_modal_focus(&g, &m, &ex).into_iter().map(|p| (p.element, p.message)).collect::<Vec<_>>()
        };
        assert_eq!(
            said("{ saving: button }", BEHIND),
            [(
                "focus/saving".to_string(),
                "focus.saving gives the focus to button, which the modal dialog wait makes absent wherever the flow is in saving: while a modal dialog is shown, the nodes outside it are inert, and the focus is inside the dialog (SPEC.md §4)".to_string()
            )]
        );
        assert!(said("{ saving: waitText }", BEHIND).is_empty());
        assert!(said("{ saving: button }", &BEHIND.replace("role: dialog,", "role: dialog, modal: false,")).is_empty());
        // a dialog shown in some situations of the state only: the focus may be on the page in the others
        let when = BEHIND.replace("in: [saving] }\n  waitText", "in: [saving], when: ready }\n  waitText");
        assert!(said("{ saving: button }", &when).is_empty());
        // each node of a list is held so, at its place in the list
        let found = said("{ saving: [waitText, button] }", BEHIND);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "focus/saving/button");
    }

    #[test]
    fn a_node_disabled_by_the_context_is_held_where_it_is_not() {
        // busy is true in every situation of saving
        assert!(states_for("emits: SAVE, in: [editing, saving], disabledWhen: busy").is_empty());
        // ready is true in some: the first one is given, with its way there
        let found = found_for("emits: SAVE, in: [editing, saving], disabledWhen: \"not ready\"");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].state, "saving");
        assert!(
            found[0].message.contains("saving shows it enabled (where its disabledWhen, not ready, does not hold)")
        );
        let reached = found[0].reached.as_ref().expect("the way there is given");
        assert_eq!(reached.events, ["SAVE"]);
        assert_eq!(js::stringify(&Value::Object(reached.start.clone())), r#"{"ready":true}"#);
    }

    #[test]
    fn a_repeat_node_disabled_by_its_place_among_the_rows_is_held_in_every_row() {
        // the first row's button is disabled, the others are not: saving, which does not handle SAVE, shows it enabled
        let found = found_for("emits: SAVE, in: [editing, saving], repeat: items, disabledWhen: repeat.first");
        assert_eq!(found.iter().map(|u| u.state.as_str()).collect::<Vec<_>>(), ["saving"]);
        assert!(
            found[0]
                .message
                .contains("saving shows it enabled (where its disabledWhen, repeat.first, does not hold in every row)"),
            "{}",
            found[0].message
        );
        // what the context decides still decides: busy in every situation of saving disables it in every row
        assert!(
            states_for("emits: SAVE, in: [editing, saving], repeat: items, disabledWhen: \"busy or repeat.last\"")
                .is_empty()
        );
        assert_eq!(
            states_for(
                "emits: SAVE, in: [editing, saving], repeat: items, disabledWhen: \"busy and repeat.index == 1\""
            ),
            ["saving"]
        );
        assert!(
            states_for(
                "emits: SAVE, in: [editing, saving], repeat: items, disabledWhen: \"not (not busy and repeat.first)\""
            )
            .is_empty()
        );
    }

    #[test]
    fn only_a_repeat_node_reads_its_place_among_the_rows() {
        let Err(e) = load_for(FLOW, "emits: SAVE, in: [editing], disabledWhen: repeat.first") else {
            panic!("a node without repeat that reads repeat.first loads");
        };
        assert!(
            e.message.contains("names repeat.first, which is not a variable or a guard of the flow: a node reads its place among the rows (repeat.first, repeat.last, repeat.index) only when it has repeat"),
            "{}",
            e.message
        );
        let Err(e) = load_for(FLOW, "emits: SAVE, in: [editing], repeat: items, disabledWhen: row.locked") else {
            panic!("a disabledWhen that reads a field of the row loads");
        };
        assert!(e.message.contains("not its fields"), "{}", e.message);
    }

    #[test]
    fn a_node_shown_only_when_its_when_holds() {
        // not shown in saving, where busy is true
        assert!(states_for("emits: SAVE, in: [editing, saving], when: \"not busy\"").is_empty());
        let found = found_for("emits: SAVE, in: [editing, saving], when: ready");
        assert_eq!(found.iter().map(|u| u.state.as_str()).collect::<Vec<_>>(), ["saving"]);
        assert!(found[0].message.contains("saving shows it enabled (where its when, ready, holds)"));
        assert_eq!(found[0].reached.as_ref().map(|r| r.events.clone()), Some(vec!["SAVE".to_string()]));
        // both: shown when ready, disabled when busy, which saving always is
        assert!(states_for("emits: SAVE, in: [editing, saving], when: ready, disabledWhen: busy").is_empty());
    }

    #[test]
    fn a_state_that_handles_the_event() {
        // editing handles TOGGLE, saving does not
        assert!(states_for("emits: TOGGLE, in: [editing]").is_empty());
        assert_eq!(states_for("emits: TOGGLE, in: [editing, saving]"), ["saving"]);
        // a state with `always` is passed at once, and one no situation reaches is never shown
        assert!(states_for("emits: TOGGLE, in: [checking, lost]").is_empty());
        // one finding per node and state, in the order of the states
        assert_eq!(states_for("emits: TOGGLE, in: [failed, saving, editing]"), ["saving", "failed"]);
    }

    #[test]
    fn a_link_back_shown_in_states_that_do_not_handle_it() {
        // the link back to the list on every screen, which only editing handles: the step's failure, where the person
        // is (by: human), does not
        assert_eq!(states_for("emits: BACK_TO_LIST, in: [editing, saving, failed, saved]"), ["saving", "failed"]);
        assert!(states_for("emits: BACK_TO_LIST, in: [editing]").is_empty());
    }

    #[test]
    fn leaving_the_page_is_always_possible() {
        // NAVIGATE is the person leaving the page (SPEC.md §2): no state is held to it
        assert!(states_for("emits: NAVIGATE, in: [editing, saving, failed]").is_empty());
    }

    #[test]
    fn what_a_node_on_an_exit_does_is_outside_the_flow() {
        // an exit has no transitions (SPEC.md §2): a node its page shows starts a new run or another flow
        assert!(states_for("emits: SAVE, in: [saved, left]").is_empty());
        assert_eq!(states_for("emits: SAVE, in: [failed, saved, left]"), ["failed"]);
    }

    // A page that saves (saving) and pays in two steps (paying, then confirming), each a server step. saving's failure
    // leads to failed, where the person may retry; paying's success to confirming, whose success passes checking (an
    // `always`) to done once paid, and whose failure goes back to paying: a cycle of steps. viewing and failed handle
    // SIGN_OUT, viewing handles NOTE, and done is left by CLOSE.
    const STEPS: &str = "schema: delurio-graph/0
kind: flow
id: t
initial: viewing
context:
  paid: { values: [false, true], initial: false }
guards:
  isPaid: paid
effects:
  pay: { set: { paid: true } }
states:
  viewing:
    on:
      SAVE: saving
      UPGRADE: paying
      NOTE: viewing
      SIGN_OUT: out
  saving:
    invoke: { action: save }
    on:
      DONE: viewing
      FAIL: failed
  failed:
    by: human
    on:
      RETRY: saving
      SIGN_OUT: out
  paying:
    invoke: { action: pay }
    on:
      DONE: { target: confirming, effect: [pay] }
      FAIL: viewing
  confirming:
    invoke: { action: confirm }
    on:
      DONE: checking
      FAIL: paying
  checking:
    always:
      - { guard: isPaid, target: done }
      - viewing
  done:
    by: human
    on:
      CLOSE: viewing
  out: { type: final }
";

    fn steps_for(node: &str) -> Vec<String> {
        found_in(STEPS, node).into_iter().map(|u| u.state).collect()
    }

    #[test]
    fn a_press_while_a_step_runs_is_handled_where_its_outcome_leads() {
        // a link to sign out beside a form being saved: saving does not handle SIGN_OUT
        assert_eq!(steps_for("emits: SIGN_OUT, in: [viewing, saving, failed]"), ["saving"]);
        // marked, it is handled once the step ends: in viewing (DONE) and failed (FAIL), which both handle it
        assert!(steps_for("emits: SIGN_OUT, in: [viewing, saving, failed], duringStep: true").is_empty());
        assert_eq!(steps_for("emits: SIGN_OUT, in: [viewing, saving, failed], duringStep: false"), ["saving"]);
        // the marker is for a step: in a state the person is in, the state handles the event as before
        assert_eq!(steps_for("emits: SAVE, in: [viewing, failed], duringStep: true"), ["failed"]);
    }

    #[test]
    fn an_outcome_that_does_not_handle_the_event() {
        // NOTE is handled in viewing (DONE), not in failed (FAIL), which shows the node: the step is held to it there,
        // and failed, which the person is in, as before
        let found = found_in(STEPS, "emits: NOTE, in: [viewing, saving, failed], duringStep: true");
        assert_eq!(found.iter().map(|u| u.state.as_str()).collect::<Vec<_>>(), ["saving", "failed"]);
        let u = &found[0];
        assert_eq!(u.element, "nodes/button/emits/NOTE/saving");
        assert_eq!(u.lands.as_deref(), Some("failed"));
        assert_eq!(
            u.message,
            "node button sends NOTE, and saving shows it enabled while its step runs; it is marked duringStep, so a press there is handled once the step ends, but after FAIL the flow stops in failed, which shows it enabled and has no on.NOTE: where a step's outcome leads, a node marked duringStep has its event handled, or is disabled (disabledIn, disabledWhen) or not shown (SPEC.md §4)"
        );
        // the way is always given: to the step, and on through its outcome
        let reached = u.reached.as_ref().expect("the way there is given");
        assert_eq!(reached.events, ["SAVE", "FAIL"]);
        assert_eq!(found[1].lands, None);
        // disabled there, not shown there, or shown only when its when holds, which it does not there: nothing
        assert!(
            steps_for("emits: NOTE, in: [viewing, saving, failed], disabledIn: [failed], duringStep: true").is_empty()
        );
        assert!(steps_for("emits: NOTE, in: [viewing, saving], duringStep: true").is_empty());
        assert!(
            steps_for("emits: NOTE, in: [viewing, saving, failed], when: \"state != 'failed'\", duringStep: true")
                .is_empty()
        );
        assert!(
            steps_for(
                "emits: NOTE, in: [viewing, saving, failed], disabledWhen: \"state == 'failed'\", duringStep: true"
            )
            .is_empty()
        );
    }

    #[test]
    fn a_press_waits_through_steps_that_follow_and_a_cycle_of_them() {
        assert_eq!(steps_for("emits: SIGN_OUT, in: [viewing, paying, confirming]"), ["paying", "confirming"]);
        // paying leads to confirming, which runs a step and shows the node: the press waits again, through
        // confirming's failure back to paying (a cycle, walked once) and on to viewing, which handles it; confirming's
        // success passes checking to done, which does not show the node
        assert!(steps_for("emits: SIGN_OUT, in: [viewing, paying, confirming], duringStep: true").is_empty());
        // done shows NOTE and does not handle it: both steps lead there, past checking
        let found = found_in(STEPS, "emits: NOTE, in: [viewing, paying, confirming, done], duringStep: true");
        assert_eq!(found.iter().map(|u| u.state.as_str()).collect::<Vec<_>>(), ["paying", "confirming", "done"]);
        assert_eq!(found[0].lands.as_deref(), Some("done"));
        assert!(found[0].message.contains("but after DONE, then DONE the flow stops in done, which shows it enabled"));
        assert_eq!(
            found[0].reached.as_ref().map(|r| r.events.clone()),
            Some(vec!["UPGRADE".into(), "DONE".into(), "DONE".into()])
        );
        assert_eq!(found[1].lands.as_deref(), Some("done"));
        assert!(found[1].message.contains("but after DONE the flow stops in done"));
        assert_eq!(
            found[1].reached.as_ref().map(|r| r.events.clone()),
            Some(vec!["UPGRADE".into(), "DONE".into(), "DONE".into()])
        );
        assert_eq!(found[2].lands, None);
        assert!(
            steps_for("emits: NOTE, in: [viewing, paying, confirming, done], disabledIn: [done], duringStep: true")
                .is_empty()
        );
    }

    /// the problems check_ui gives for one node of STEPS
    fn problems_for(node: &str) -> Vec<UiProblem> {
        let g = load_for(STEPS, node).expect("the graph loads");
        check_ui(&g, &mut |_| {})
    }

    // A list of members: a row's "⋯" (rowMenu) opens a dialog that asks before removing; KEEP closes it back to the
    // list, and the removal's DONE closes it into removed, where the row is gone and a notice says so.
    const REMOVE: &str = "schema: delurio-graph/0
kind: flow
id: t
initial: listing
states:
  listing:
    on:
      REMOVE: asking
  asking:
    on:
      CONFIRM: removing
      KEEP: listing
  removing:
    invoke: { action: remove }
    on:
      DONE: removed
      FAIL: asking
  removed:
    on:
      REMOVE: asking
";

    /// a graph of REMOVE whose ui.yaml gives `focus` and `edges` as written, beside the list and its dialog
    fn removing(focus: &str, edges: &str) -> Graph {
        let ui = format!(
            "schema: delurio-graph/0
kind: ui
id: t
flow: t
catalog: catalog/en.json
focus: {focus}
nodes:
  list: {{ type: page, component: Page, role: main, in: [listing, asking, removing, removed], initialFocus: listTitle }}
  listTitle: {{ type: text, component: Heading, role: heading, in: [listing, asking, removing, removed] }}
  rowMenu: {{ type: action, component: Button, role: button, repeat: members, in: [listing, removed], emits: REMOVE }}
  oldMenu: {{ type: action, component: Button, role: button, in: [asking] }}
  removedNote: {{ type: status, component: Status, role: status, in: [removed] }}
  dialog: {{ type: page, component: Page, role: alertdialog, in: [asking, removing], initialFocus: title }}
  title: {{ type: text, component: Heading, role: heading, in: [asking, removing] }}
  confirm: {{ type: action, component: Button, role: button, in: [asking, removing], disabledIn: [removing], emits: CONFIRM }}
  keep: {{ type: action, component: Button, role: button, in: [asking, removing], disabledIn: [removing], emits: KEEP }}
edges: {edges}
"
        );
        let read = |file: &str| -> Result<String> {
            match file {
                "flow.yaml" => Ok(REMOVE.to_string()),
                "ui.yaml" => Ok(ui.clone()),
                "catalog/en.json" => Ok("{}".to_string()),
                _ => Err(Error::graph(format!("no {file}"), None)),
            }
        };
        load_with("t", &read, &|file| matches!(file, "flow.yaml" | "ui.yaml" | "catalog/en.json"))
            .expect("the graph loads")
    }

    /// what focus-not-shown says of a graph of REMOVE
    fn not_shown(focus: &str, edges: &str) -> Vec<String> {
        check_ui(&removing(focus, edges), &mut |_| {})
            .into_iter()
            .filter(|p| p.rule == "focus-not-shown")
            .map(|p| p.message)
            .collect()
    }

    #[test]
    fn where_the_node_a_dialog_returns_the_focus_to_is_gone_focus_gives_it() {
        use crate::graph::{FocusBy, focus_after, focus_after_gone};
        let g = removing("{ removed: removedNote }", "[ { returnsFocus: [dialog, rowMenu] } ]");
        let at = |from: &str, to: &str, gone: &[&str]| {
            focus_after_gone(g.ui(), Some(from), to, Some("rowMenu"), gone).map(|f| (f.by, f.node))
        };
        let back = Some((FocusBy::ReturnsFocus, "rowMenu".to_string()));
        // kept: the row is there, and its "⋯" has the focus again
        assert_eq!(at("asking", "listing", &[]), back);
        // removed still shows rowMenu, for the other rows; a walk that finds the removed row's "⋯" gone gives the
        // focus by focus.removed, the notice that says so
        assert_eq!(at("removing", "removed", &[]), back);
        assert_eq!(at("removing", "removed", &["rowMenu"]), Some((FocusBy::Focus, "removedNote".to_string())));
        assert_eq!(focus_after(g.ui(), Some("removing"), "removed", Some("rowMenu")).map(|f| (f.by, f.node)), back);
        // a node the landing state does not show is not drawn there either: focus.<state> gives the focus, and
        // where there is none, the graph says nothing
        let g = removing("{ removed: removedNote }", "[ { returnsFocus: [dialog, oldMenu] } ]");
        let f = focus_after(g.ui(), Some("removing"), "removed", None).expect("the focus is said");
        assert_eq!((f.by, f.node.as_str()), (FocusBy::Focus, "removedNote"));
        assert_eq!(focus_after(g.ui(), Some("asking"), "listing", None), None);
        // a list of which the landing state draws none: whichever opened the dialog is gone
        let g = removing("{ removed: removedNote }", "[ { returnsFocus: [dialog, [rowMenu, oldMenu]] } ]");
        let f = focus_after_gone(g.ui(), Some("removing"), "removed", None, &["rowMenu"]).expect("the focus is said");
        assert_eq!((f.by, f.node.as_str()), (FocusBy::Focus, "removedNote"));
        let f = focus_after(g.ui(), Some("removing"), "removed", None).expect("the focus is said");
        assert_eq!((f.by, f.node.as_str()), (FocusBy::ReturnsFocus, "rowMenu"));
        // the one pressed, gone, and the one pressed, not drawn where the flow lands
        let f = focus_after_gone(g.ui(), Some("removing"), "removed", Some("rowMenu"), &["rowMenu"]);
        assert_eq!(f.map(|f| (f.by, f.node)), Some((FocusBy::Focus, "removedNote".to_string())));
        let f = focus_after(g.ui(), Some("removing"), "removed", Some("oldMenu"));
        assert_eq!(f.map(|f| (f.by, f.node)), Some((FocusBy::Focus, "removedNote".to_string())));
    }

    #[test]
    fn a_dialog_that_returns_the_focus_to_a_node_no_state_it_closes_into_shows() {
        let edges = "[ { returnsFocus: [dialog, oldMenu] } ]";
        // where every state the dialog closes into gives the focus by focus.<state>, a node that is gone there is no
        // error: the focus goes where focus says
        assert!(not_shown("{ removed: removedNote, listing: listTitle }", edges).is_empty());
        // where one of them does not, the focus is not said there
        assert_eq!(
            not_shown("{ removed: removedNote }", edges),
            [
                "returnsFocus gives the focus of dialog to oldMenu, but no state dialog closes into shows it (listing and removed), and listing has no focus.<state>, which gives the focus where the node is no longer drawn (SPEC.md §4)"
            ]
        );
        assert_eq!(
            not_shown("{}", edges),
            [
                "returnsFocus gives the focus of dialog to oldMenu, but no state dialog closes into shows it (listing and removed), and listing and removed have no focus.<state>, which gives the focus where the node is no longer drawn (SPEC.md §4)"
            ]
        );
        // a node a state it closes into shows is held as before, focus or not
        assert!(not_shown("{}", "[ { returnsFocus: [dialog, rowMenu] } ]").is_empty());
        assert!(not_shown("{ removed: removedNote }", "[ { returnsFocus: [dialog, rowMenu] } ]").is_empty());
    }

    #[test]
    fn where_the_node_a_dialog_returns_the_focus_to_is_gone_its_when_gone_has_it() {
        use crate::graph::{FocusBy, focus_after, focus_after_gone};
        let at = |g: &Graph, from: &str, to: &str, pressed: Option<&str>, gone: &[&str]| {
            focus_after_gone(g.ui(), Some(from), to, pressed, gone).map(|f| (f.by, f.node, f.from))
        };
        let given = |node: &str| Some((FocusBy::ReturnsFocus, node.to_string(), Some("dialog".to_string())));
        // the row's "⋯" gone with the member it removed: the notice that says so, before focus.removed
        let g = removing("{ removed: listTitle }", "[ { returnsFocus: [dialog, rowMenu], whenGone: removedNote } ]");
        assert_eq!(at(&g, "removing", "removed", Some("rowMenu"), &["rowMenu"]), given("removedNote"));
        assert_eq!(at(&g, "removing", "removed", None, &["rowMenu"]), given("removedNote"));
        // the "⋯" still there has it back, as before
        assert_eq!(at(&g, "removing", "removed", Some("rowMenu"), &[]), given("rowMenu"));
        assert_eq!(at(&g, "asking", "listing", Some("rowMenu"), &[]), given("rowMenu"));
        // a whenGone the landing state does not draw, by in and unless or as the walk found it, gives way to the rules
        // after: focus.<state>, where there is one
        assert_eq!(at(&g, "asking", "listing", Some("rowMenu"), &["rowMenu"]), None);
        let f = at(&g, "removing", "removed", Some("rowMenu"), &["rowMenu", "removedNote"]);
        assert_eq!(f, Some((FocusBy::Focus, "listTitle".to_string(), None)));
        // a node the landing state does not show, and the one pressed among a list, gone
        let g = removing("{}", "[ { returnsFocus: [dialog, oldMenu], whenGone: removedNote } ]");
        assert_eq!(
            focus_after(g.ui(), Some("removing"), "removed", None).map(|f| f.node).as_deref(),
            Some("removedNote")
        );
        assert_eq!(focus_after(g.ui(), Some("asking"), "listing", None), None);
        let g = removing("{}", "[ { returnsFocus: [dialog, [rowMenu, oldMenu]], whenGone: removedNote } ]");
        assert_eq!(at(&g, "removing", "removed", None, &["rowMenu"]), given("removedNote"));
        assert_eq!(at(&g, "removing", "removed", Some("rowMenu"), &["rowMenu"]), given("removedNote"));
        assert_eq!(at(&g, "removing", "removed", None, &[]), given("rowMenu"));
        // opener: the one pressed, else nothing the graph can say, as before
        let g = removing("{}", "[ { returnsFocus: [dialog, opener], whenGone: removedNote } ]");
        assert_eq!(at(&g, "removing", "removed", Some("rowMenu"), &["rowMenu"]), given("removedNote"));
        assert_eq!(at(&g, "removing", "removed", None, &["rowMenu"]), None);
        // a dialog that does not close: no focus is given back
        let g = removing("{}", "[ { returnsFocus: [dialog, rowMenu], whenGone: removedNote } ]");
        assert_eq!(at(&g, "asking", "removing", Some("rowMenu"), &["rowMenu"]), None);
    }

    #[test]
    fn a_when_gone_is_shown_where_its_dialog_closes() {
        // a whenGone some state the dialog closes into shows is held as a focus.<state> is, there
        assert!(not_shown("{}", "[ { returnsFocus: [dialog, rowMenu], whenGone: removedNote } ]").is_empty());
        // one none of them shows has the focus nowhere
        assert_eq!(
            not_shown("{}", "[ { returnsFocus: [dialog, rowMenu], whenGone: oldMenu } ]"),
            [
                "whenGone gives the focus of dialog to oldMenu where the node its returnsFocus names is gone, but no state dialog closes into shows it (listing and removed) (SPEC.md §4)"
            ]
        );
        let g = removing("{}", "[ { returnsFocus: [dialog, rowMenu], whenGone: oldMenu } ]");
        let p = check_ui(&g, &mut |_| {}).into_iter().find(|p| p.rule == "focus-not-shown").expect("it is said");
        assert_eq!(
            (p.path.join("."), p.element),
            ("edges.0.whenGone".to_string(), "edges/whenGone/dialog".to_string())
        );
        // a returnsFocus to a node no state the dialog closes into shows: each of those states shows the whenGone or has
        // a focus of its own
        let edges = "[ { returnsFocus: [dialog, oldMenu], whenGone: removedNote } ]";
        assert!(not_shown("{ listing: listTitle }", edges).is_empty());
        assert_eq!(
            not_shown("{ removed: listTitle }", edges),
            [
                "returnsFocus gives the focus of dialog to oldMenu, but no state dialog closes into shows it (listing and removed), and listing has no focus.<state> and does not show removedNote, the edge's whenGone, which give the focus where the node is no longer drawn (SPEC.md §4)"
            ]
        );
        assert_eq!(
            not_shown("{}", "[ { returnsFocus: [dialog, oldMenu], whenGone: title } ]"),
            [
                "whenGone gives the focus of dialog to title where the node its returnsFocus names is gone, but no state dialog closes into shows it (listing and removed) (SPEC.md §4)",
                "returnsFocus gives the focus of dialog to oldMenu, but no state dialog closes into shows it (listing and removed), and listing and removed have no focus.<state> and do not show title, the edge's whenGone, which give the focus where the node is no longer drawn (SPEC.md §4)"
            ]
        );
    }

    #[test]
    fn a_list_gives_the_focus_to_the_first_of_it_the_state_draws() {
        use crate::graph::{FocusBy, focus_after_gone};
        let at = |g: &Graph, from: &str, to: &str, gone: &[&str]| {
            focus_after_gone(g.ui(), Some(from), to, Some("rowMenu"), gone).map(|f| (f.by, f.node))
        };
        let back = |node: &str| Some((FocusBy::ReturnsFocus, node.to_string()));
        let said = |node: &str| Some((FocusBy::Focus, node.to_string()));
        // a whenGone list: the first node the landing state draws, passing over those it does not show and those the
        // walk found gone; none drawn gives way to the rules after, as one node does
        let g = removing(
            "{ removed: [oldMenu, removedNote, listTitle] }",
            "[ { returnsFocus: [dialog, rowMenu], whenGone: [oldMenu, removedNote, listTitle] } ]",
        );
        assert_eq!(at(&g, "removing", "removed", &["rowMenu"]), back("removedNote"));
        assert_eq!(at(&g, "removing", "removed", &["rowMenu", "removedNote"]), back("listTitle"));
        assert_eq!(at(&g, "asking", "listing", &["rowMenu"]), back("listTitle"));
        assert_eq!(at(&g, "removing", "removed", &[]), back("rowMenu"));
        // a focus.<state> list: the first it draws, and nothing where none is drawn
        let g = removing("{ removed: [oldMenu, removedNote, listTitle] }", "[ { returnsFocus: [dialog, rowMenu] } ]");
        assert_eq!(at(&g, "removing", "removed", &["rowMenu"]), said("removedNote"));
        assert_eq!(at(&g, "removing", "removed", &["rowMenu", "removedNote"]), said("listTitle"));
        assert_eq!(at(&g, "removing", "removed", &["rowMenu", "removedNote", "listTitle"]), None);
        // one node is given as before, whatever the walk found
        let g = removing("{ removed: removedNote }", "[ { returnsFocus: [dialog, rowMenu] } ]");
        assert_eq!(at(&g, "removing", "removed", &["rowMenu", "removedNote"]), said("removedNote"));
    }

    #[test]
    fn each_node_of_a_list_is_held_as_one_node_is() {
        let problems = |focus: &str, edges: &str| -> Vec<(String, String, String)> {
            check_ui(&removing(focus, edges), &mut |_| {})
                .into_iter()
                .filter(|p| p.rule == "focus-not-shown")
                .map(|p| (p.path.join("."), p.element, p.message))
                .collect()
        };
        let edges = "[ { returnsFocus: [dialog, rowMenu] } ]";
        assert!(problems("{ removed: [removedNote, listTitle] }", edges).is_empty());
        assert_eq!(
            problems("{ removed: [removedNote, oldMenu, nosuch] }", edges),
            [
                (
                    "focus.removed.1".to_string(),
                    "focus/removed/oldMenu".to_string(),
                    "focus.removed gives the focus to oldMenu, which removed does not show: a node has focus only where it is shown (its in and unless, SPEC.md §4)".to_string()
                ),
                (
                    "focus.removed.2".to_string(),
                    "focus/removed/nosuch".to_string(),
                    "focus.removed names nosuch, which is no node of ui.yaml".to_string()
                ),
            ]
        );
        // each node of a whenGone list some state the dialog closes into shows
        assert_eq!(
            problems("{}", "[ { returnsFocus: [dialog, rowMenu], whenGone: [removedNote, title] } ]"),
            [(
                "edges.0.whenGone.1".to_string(),
                "edges/whenGone/dialog/title".to_string(),
                "whenGone gives the focus of dialog to title where the node its returnsFocus names is gone, but no state dialog closes into shows it (listing and removed) (SPEC.md §4)".to_string()
            )]
        );
        // a state the dialog closes into is met by any node of the list it shows
        assert!(
            problems("{}", "[ { returnsFocus: [dialog, oldMenu], whenGone: [removedNote, listTitle] } ]").is_empty()
        );
        let found = problems(
            "{ removed: listTitle }",
            "[ { returnsFocus: [dialog, oldMenu], whenGone: [removedNote, title] } ]",
        );
        assert_eq!(
            found.iter().map(|p| p.2.as_str()).collect::<Vec<_>>(),
            [
                "whenGone gives the focus of dialog to title where the node its returnsFocus names is gone, but no state dialog closes into shows it (listing and removed) (SPEC.md §4)",
                "returnsFocus gives the focus of dialog to oldMenu, but no state dialog closes into shows it (listing and removed), and listing has no focus.<state> and does not show removedNote or title, the edge's whenGone, which give the focus where the node is no longer drawn (SPEC.md §4)"
            ]
        );
    }

    // Invitations: an open one's Resend sends it again and keeps its row; a ran-out one's Send again (sendAgain) moves
    // its row to the open ones, and the note that says so takes the focus. Both run the same step; ask opens a dialog.
    const RESEND: &str = "schema: delurio-graph/0
kind: flow
id: t
initial: listing
states:
  listing:
    on:
      RESEND: resending
      SEND_AGAIN: resending
      ASK: asking
      NOPE: listing
  resending:
    invoke: { action: resend }
    on:
      DONE: listing
      FAIL: listing
  asking:
    on:
      KEEP: listing
";

    /// a graph of RESEND whose page is shown in `page_in`, whose sendAgain says `when_gone`, with `focus` as written
    fn resending(page_in: &str, when_gone: &str, focus: &str) -> Graph {
        let ui = format!(
            "schema: delurio-graph/0
kind: ui
id: t
flow: t
catalog: catalog/en.json
focus: {focus}
nodes:
  page: {{ type: page, component: Page, role: main, in: {page_in}, initialFocus: title }}
  title: {{ type: text, component: Heading, role: heading, in: [listing, resending, asking] }}
  resend: {{ type: action, component: Button, role: button, repeat: open, in: [listing, resending], disabledIn: [resending], emits: RESEND }}
  sendAgain: {{ type: action, component: Button, role: button, repeat: expired, in: [listing, resending], disabledIn: [resending], emits: SEND_AGAIN, whenGone: {when_gone} }}
  resentNote: {{ type: status, component: Status, role: status, in: [listing] }}
  working: {{ type: status, component: Status, role: status, in: [resending] }}
  ask: {{ type: action, component: Button, role: button, in: [listing], emits: ASK, whenGone: resentNote }}
  dialog: {{ type: page, component: Page, role: alertdialog, in: [asking], initialFocus: keep }}
  keep: {{ type: action, component: Button, role: button, in: [asking], emits: KEEP }}
  orphan: {{ type: action, component: Button, role: button, in: [asking], emits: NOPE, whenGone: title }}
edges:
  - {{ returnsFocus: [dialog, ask] }}
"
        );
        let read = |file: &str| -> Result<String> {
            match file {
                "flow.yaml" => Ok(RESEND.to_string()),
                "ui.yaml" => Ok(ui.clone()),
                "catalog/en.json" => Ok("{}".to_string()),
                _ => Err(Error::graph(format!("no {file}"), None)),
            }
        };
        load_with("t", &read, &|file| matches!(file, "flow.yaml" | "ui.yaml" | "catalog/en.json"))
            .expect("the graph loads")
    }

    #[test]
    fn a_pressed_node_that_the_step_takes_away_gives_the_focus_to_its_when_gone() {
        use crate::graph::{FocusBy, focus_after_gone};
        let all = "[listing, resending, asking]";
        let at = |g: &Graph, from: Option<&str>, to: &str, pressed: &str, gone: &[&str]| {
            focus_after_gone(g.ui(), from, to, Some(pressed), gone).map(|f| (f.by, f.node, f.from))
        };
        let own = |node: &str| Some((FocusBy::Focus, node.to_string(), Some("sendAgain".to_string())));
        // Send again: its row moved away with it, and the first of its whenGone the page draws has the focus
        let g = resending(all, "[working, resentNote]", "{}");
        assert_eq!(at(&g, Some("resending"), "listing", "sendAgain", &["sendAgain"]), own("resentNote"));
        assert_eq!(at(&g, Some("resending"), "listing", "sendAgain", &["sendAgain", "resentNote"]), None);
        // still drawn (another ran-out row), or a node that says no whenGone (Resend): nothing more, as before
        assert_eq!(at(&g, Some("resending"), "listing", "sendAgain", &[]), None);
        assert_eq!(at(&g, Some("resending"), "listing", "resend", &["resend"]), None);
        // before focus.<state>, and before the initialFocus of a page that opens
        let g = resending(all, "resentNote", "{ listing: title }");
        assert_eq!(at(&g, Some("resending"), "listing", "sendAgain", &["sendAgain"]), own("resentNote"));
        let f = at(&g, Some("resending"), "listing", "sendAgain", &["sendAgain", "resentNote"]);
        assert_eq!(f, Some((FocusBy::Focus, "title".to_string(), None)));
        let g = resending("[listing, asking]", "resentNote", "{}");
        assert_eq!(at(&g, Some("resending"), "listing", "sendAgain", &["sendAgain"]), own("resentNote"));
        let f = at(&g, Some("resending"), "listing", "sendAgain", &[]);
        assert_eq!(f, Some((FocusBy::InitialFocus, "title".to_string(), Some("page".to_string()))));
        // where a dialog closes on the move, its edge says, and the node's own whenGone does not
        let g = resending(all, "resentNote", "{}");
        assert_eq!(at(&g, Some("asking"), "listing", "ask", &["ask"]), None);
        // a page loaded anew: nothing was pressed on it
        let f = at(&g, None, "listing", "sendAgain", &["sendAgain"]);
        assert_eq!(f, Some((FocusBy::InitialFocus, "title".to_string(), Some("page".to_string()))));
    }

    #[test]
    fn a_dialog_whose_when_did_not_hold_does_not_close() {
        use crate::graph::{FocusBy, focus_after_walked};
        let g = resending("[listing, resending, asking]", "resentNote", "{}");
        let (dialog, _) = (g.ui().nodes())
            .find(|(_, n)| is_dialog(Some(*n)) && shown_in(*n, "asking") && !shown_in(*n, "listing"))
            .expect("asking shows a dialog that listing does not");
        let at = |gone: &[&str], absent: &[&str]| {
            focus_after_walked(g.ui(), Some("asking"), "listing", Some("sendAgain"), gone, absent)
                .map(|f| (f.by, f.node))
        };
        let own = Some((FocusBy::Focus, "resentNote".to_string()));
        // open where the press was, the dialog closes on the move, and the node's own whenGone does not say
        assert_ne!(at(&["sendAgain"], &[]), own);
        // the walk found it not drawn there: no dialog closes, and the pressed node's whenGone has the focus
        assert_eq!(at(&["sendAgain"], &[dialog]), own);
    }

    #[test]
    fn a_pressed_node_s_when_gone_is_shown_where_its_event_leads() {
        let said = |when_gone: &str| -> Vec<(String, String, String)> {
            check_ui(&resending("[listing, resending, asking]", when_gone, "{}"), &mut |_| {})
                .into_iter()
                .filter(|p| p.rule == "focus-not-shown")
                .map(|p| (p.path.join("."), p.element, p.message))
                .collect()
        };
        // the event leads to the step's state and, past the step, to the page again: resentNote is shown there. Ask's
        // leads to its dialog only, which gives the focus back by its edge when it closes: its own whenGone is never
        // used, and the check says so; orphan's event leads nowhere
        let ask = (
            "nodes.ask.whenGone".to_string(),
            "nodes/ask/whenGone".to_string(),
            "whenGone of ask gives the focus to resentNote where ask, pressed, is gone, but no state its event ASK leads to shows it (asking) (SPEC.md §4)".to_string(),
        );
        let orphan = (
            "nodes.orphan.whenGone".to_string(),
            "nodes/orphan/whenGone".to_string(),
            "whenGone of orphan gives the focus to title where orphan, pressed, is gone, but its event NOPE leads to no state the flow stops in (SPEC.md §4)".to_string(),
        );
        assert_eq!(said("resentNote"), [ask.clone(), orphan.clone()]);
        assert_eq!(said("[working, resentNote]"), [ask.clone(), orphan.clone()]);
        assert_eq!(
            said("[resentNote, keep]"),
            [
                (
                    "nodes.sendAgain.whenGone.1".to_string(),
                    "nodes/sendAgain/whenGone/keep".to_string(),
                    "whenGone of sendAgain gives the focus to keep where sendAgain, pressed, is gone, but no state its event SEND_AGAIN leads to shows it (resending and listing) (SPEC.md §4)".to_string()
                ),
                ask,
                orphan
            ]
        );
    }

    // An audit log: Show older (older) reads a page further back and stays while older events are left; the first event
    // it added takes the focus. A guide's stage (stage) holds another flow's screen; Replay asks another flow (it starts
    // it), which answers ACCEPTED, and its line (running) takes the focus.
    const OLDER: &str = "schema: delurio-graph/0
kind: flow
id: t
initial: viewing
states:
  viewing:
    on:
      MORE: loading
      AGAIN: viewing
      REPLAY: { target: asking, starts: { flow: other } }
  loading:
    invoke: { action: readOlder }
    on:
      DONE: viewing
  asking:
    on:
      ACCEPTED: viewing
      LEAVE: viewing
";

    /// a graph of OLDER with `older`'s keys, `replay`'s, `focus` and the node `extra` as written
    fn older(keys: &str, replay: &str, focus: &str, extra: &str) -> Result<Graph> {
        let ui = format!(
            "schema: delurio-graph/0
kind: ui
id: t
flow: t
catalog: catalog/en.json
focus: {focus}
nodes:
  page: {{ type: page, component: Page, role: main, in: [viewing, loading], initialFocus: title }}
  title: {{ type: text, component: Heading, role: heading, in: [viewing, loading] }}
  item: {{ type: text, component: ListItem, role: listitem, repeat: events, in: [viewing, loading] }}
  older: {{ type: action, component: Button, role: button, in: [viewing, loading], disabledIn: [loading], emits: MORE{keys} }}
  again: {{ type: action, component: Button, role: button, in: [viewing], emits: AGAIN, whenStays: {{ node: item, row: firstAdded }} }}
  replay: {{ type: action, component: Button, role: button, in: [viewing], emits: REPLAY{replay} }}
  running: {{ type: status, component: Status, role: status, in: [viewing] }}
  stage: {{ type: text, component: Text, in: [viewing] }}
  leave: {{ type: action, component: Button, role: button, in: [asking]{extra} }}
"
        );
        let read = |file: &str| -> Result<String> {
            match file {
                "flow.yaml" => Ok(OLDER.to_string()),
                "ui.yaml" => Ok(ui.clone()),
                "catalog/en.json" => Ok("{}".to_string()),
                _ => Err(Error::graph(format!("no {file}"), None)),
            }
        };
        load_with("t", &read, &|file| matches!(file, "flow.yaml" | "ui.yaml" | "catalog/en.json"))
    }

    #[test]
    fn a_pressed_node_that_stays_gives_the_focus_to_its_when_stays() {
        use crate::graph::{FocusBy, focus_after_gone};
        let keys = ", whenStays: { node: item, row: firstAdded }, whenGone: [{ node: item, row: firstAdded }, title]";
        let g = older(keys, "", "{}", "").expect("the graph loads");
        let at = |from: &str, to: &str, pressed: &str, gone: &[&str]| {
            focus_after_gone(g.ui(), Some(from), to, Some(pressed), gone)
                .map(|f| (f.by, f.node, f.from.unwrap_or_default(), f.row.unwrap_or_default()))
        };
        let row = |from: &str| Some((FocusBy::Focus, "item".to_string(), from.to_string(), "firstAdded".to_string()));
        // Show older stays: the first event it added; gone (the oldest reached), the same, by its whenGone
        assert_eq!(at("loading", "viewing", "older", &[]), row("older"));
        assert_eq!(at("loading", "viewing", "older", &["older"]), row("older"));
        let title = Some((FocusBy::Focus, "title".to_string(), "older".to_string(), String::new()));
        assert_eq!(at("loading", "viewing", "older", &["older", "item"]), title);
        // still drawn and no row added: nothing more is said
        assert_eq!(at("loading", "viewing", "older", &["item"]), None);
        // a move from a state to itself, by the press: the pressed node still says
        assert_eq!(at("viewing", "viewing", "again", &[]), row("again"));
        assert_eq!(at("viewing", "viewing", "older", &["older"]), row("older"));
        assert_eq!(at("viewing", "viewing", "replay", &[]), None);
        // a drawn flow's own focus, first of a focus list, the title after it
        let g =
            older("", "", "{ viewing: [{ node: stage, drawn: initialFocus }, title] }", "").expect("the graph loads");
        let f = focus_after_gone(g.ui(), Some("loading"), "viewing", None, &[]).expect("the focus is said");
        assert_eq!((f.by, f.node.as_str(), f.drawn.as_deref()), (FocusBy::Focus, "stage", Some("initialFocus")));
        let f = focus_after_gone(g.ui(), Some("loading"), "viewing", None, &["stage"]).expect("the focus is said");
        assert_eq!((f.node.as_str(), f.drawn), ("title", None));
    }

    #[test]
    fn a_target_is_a_node_and_a_row_one_of_a_repeat_node() {
        let said = |keys: &str, focus: &str| {
            older(keys, "", focus, "").map(|_| ()).map_err(|e| (e.message, e.place.and_then(|p| p.path)))
        };
        assert!(said(", whenStays: [title, { node: item, row: firstAdded }]", "{}").is_ok());
        let path = |p: &[&str]| Some(p.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            said(", whenStays: [title, { node: itme, row: firstAdded }]", "{}"),
            Err((
                "ui node older: whenStays names the unknown node itme".to_string(),
                path(&["nodes", "older", "whenStays", "1"])
            ))
        );
        assert_eq!(
            said(", whenGone: { node: title, row: firstAdded }", "{}"),
            Err((
                "ui node older: whenGone names a row of title, which has no repeat: a row is of a node drawn once per row".to_string(),
                path(&["nodes", "older", "whenGone"])
            ))
        );
        assert_eq!(
            said("", "{ viewing: [title, { node: title, row: firstAdded }] }"),
            Err((
                "ui focus.viewing names a row of title, which has no repeat: a row is of a node drawn once per row"
                    .to_string(),
                path(&["focus", "viewing", "1"])
            ))
        );
        // an unknown node of focus.<state> is check's to say, as it always was
        assert!(said("", "{ viewing: [title, { node: itme, drawn: initialFocus }] }").is_ok());
    }

    #[test]
    fn a_press_is_followed_past_a_flow_it_starts_to_where_that_flow_s_answer_leads() {
        let problems = |replay: &str, extra: &str| -> Vec<String> {
            check_ui(&older("", replay, "{}", extra).expect("the graph loads"), &mut |_| {})
                .into_iter()
                .filter(|p| p.rule == "focus-not-shown")
                .map(|p| p.message)
                .collect()
        };
        // Replay starts the other flow and waits in asking; its answers lead back to viewing, where running is
        assert!(problems(", whenGone: running", "").is_empty());
        assert!(problems(", whenStays: [running]", "").is_empty());
        // an event a node of the page sends is the person's, not the other flow's answer: LEAVE is not followed, and
        // with ACCEPTED sent by a node too, nothing leads past asking
        let leave = ", emits: LEAVE";
        assert!(problems(", whenGone: running", leave).is_empty());
        let both = problems(", whenGone: running", ", emits: ACCEPTED");
        assert_eq!(
            both,
            ["whenGone of replay gives the focus to running where replay, pressed, is gone, but no state its event REPLAY leads to shows it (asking and viewing) (SPEC.md §4)";
                0]
        );
        assert_eq!(
            problems(", whenStays: stage, whenGone: leave", ""),
            ["whenGone of replay gives the focus to leave where replay, pressed, is gone, but no state its event REPLAY leads to shows it (asking and viewing) (SPEC.md §4)";
                0]
        );
    }

    #[test]
    fn the_marker_where_it_changes_nothing_is_a_warning() {
        let unused = |node: &str| -> Vec<String> {
            problems_for(node).into_iter().filter(|p| p.rule == DURING_STEP_UNUSED).map(|p| p.message).collect()
        };
        assert!(unused("emits: SIGN_OUT, in: [viewing, saving], duringStep: true").is_empty());
        assert!(unused("emits: NOTE, in: [viewing, failed]").is_empty());
        let found = problems_for("emits: NOTE, in: [viewing, failed], duringStep: true");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rule, "during-step-unused");
        assert_eq!(found[0].path, ["nodes", "button", "duringStep"]);
        assert_eq!(found[0].element, "nodes/button/duringStep");
        assert_eq!(
            found[0].message,
            "button is marked duringStep, but no state that runs a step (invoke) shows it enabled, by its in, unless and disabledIn: the marker keeps a node usable while its state's step runs, and holds its event where the step's outcome leads, so here it changes nothing (SPEC.md §4)"
        );
        // shown in a step, but disabled there, or read-only there
        assert_eq!(unused("emits: NOTE, in: [viewing, saving], disabledIn: [saving], duringStep: true").len(), 1);
        let read_only = unused("emits: NOTE, in: [viewing, saving], readOnlyIn: [saving], duringStep: true");
        assert_eq!(read_only.len(), 1);
        assert!(
            read_only[0].contains("shows it enabled, by its in, unless, disabledIn and readOnlyIn:"),
            "{}",
            read_only[0]
        );
        assert_eq!(unused("emits: NOTE, in: [viewing, saving], unless: [saving], duringStep: true").len(), 1);
        // leaving the page is possible in every state
        let navigate = unused("emits: NAVIGATE, in: [viewing, saving], duringStep: true");
        assert_eq!(navigate.len(), 1);
        assert!(navigate[0].contains("but it sends NAVIGATE, the person leaving the page"));
    }

    // A guide beside a product: the step's box shows a step; the product's own press ends the task, and the box that
    // says so opens on its own (doneBox, not modal), where the product may keep the focus on the button pressed.
    const GUIDE: &str = "schema: delurio-graph/0
kind: flow
id: t
initial: idle
states:
  idle:
    on:
      OPEN: stepShown
  stepShown:
    on:
      ACTED: donePage
      STOP: idle
  donePage:
    on:
      CLOSE: idle
";

    /// a graph of GUIDE whose doneText and stepText say `done` and `step` beside their keys
    fn guiding(done: &str, step: &str) -> Graph {
        let ui = format!(
            "schema: delurio-graph/0
kind: ui
id: t
flow: t
catalog: catalog/en.json
focus: {{ idle: launcher }}
nodes:
  launcher: {{ type: action, component: Button, role: button, in: [idle], emits: OPEN }}
  stepBox: {{ type: page, component: Page, role: dialog, modal: false, in: [stepShown], initialFocus: stepNote }}
  stepNote: {{ type: text, component: Text, in: [stepShown] }}
  stepText: {{ type: text, component: Text, in: [stepShown]{step} }}
  stop: {{ type: action, component: Button, role: button, in: [stepShown], emits: STOP }}
  doneBox: {{ type: page, component: Page, role: dialog, modal: false, in: [donePage], initialFocus: doneText }}
  doneText: {{ type: text, component: Text, in: [donePage]{done} }}
  close: {{ type: action, component: Button, role: button, in: [donePage], emits: CLOSE }}
"
        );
        let read = |file: &str| -> Result<String> {
            match file {
                "flow.yaml" => Ok(GUIDE.to_string()),
                "ui.yaml" => Ok(ui.clone()),
                "catalog/en.json" => Ok("{}".to_string()),
                _ => Err(Error::graph(format!("no {file}"), None)),
            }
        };
        load_with("t", &read, &|file| matches!(file, "flow.yaml" | "ui.yaml" | "catalog/en.json"))
            .expect("the graph loads")
    }

    #[test]
    fn a_node_that_yields_is_given_the_focus_as_before_and_says_so() {
        use crate::graph::{FocusBy, focus_after};
        let g = guiding(", yieldsFocus: true", "");
        // the done box opens: its initialFocus, which yields to the focus the product placed
        let f = focus_after(g.ui(), Some("stepShown"), "donePage", None).expect("the done box gives the focus");
        assert_eq!(
            (f.by, f.node.as_str(), f.from.as_deref(), f.yields),
            (FocusBy::InitialFocus, "doneText", Some("doneBox"), true)
        );
        // a node that does not say it takes the focus as before, whatever holds it
        let f = focus_after(g.ui(), Some("idle"), "stepShown", None).expect("the step's box gives the focus");
        assert_eq!((f.node.as_str(), f.yields), ("stepNote", false));
        let f = focus_after(g.ui(), Some("donePage"), "idle", None).expect("focus.idle gives the focus");
        assert_eq!((f.by, f.node.as_str(), f.yields), (FocusBy::Focus, "launcher", false));
        // without the key, the same node, not marked
        let g = guiding("", "");
        let f = focus_after(g.ui(), Some("stepShown"), "donePage", None).expect("the done box gives the focus");
        assert_eq!((f.node.as_str(), f.yields), ("doneText", false));
    }

    #[test]
    fn a_node_that_yields_where_no_rule_gives_it_the_focus_is_a_warning() {
        let unused = |done: &str, step: &str| -> Vec<UiProblem> {
            check_ui(&guiding(done, step), &mut |_| {}).into_iter().filter(|p| p.rule == YIELDS_FOCUS_UNUSED).collect()
        };
        assert!(unused(", yieldsFocus: true", "").is_empty());
        let found = unused(", yieldsFocus: true", ", yieldsFocus: true");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, ["nodes", "stepText", "yieldsFocus"]);
        assert_eq!(found[0].element, "nodes/stepText/yieldsFocus");
        assert!(found[0].message.starts_with("stepText is marked yieldsFocus, but no rule gives it the focus"));
    }
}
