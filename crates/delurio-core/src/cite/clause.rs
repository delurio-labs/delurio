//! What a citation gives (SPEC.md §16, Asking for a clause): a clause's places and text, its digest, a node's messages
//! and the steps it leads to; or, for a whole flow or a section, an index of its parts.

use indexmap::{IndexMap, IndexSet};

use super::graphs::{FLOW_KEYS, Graphs, Kind, Loaded, NAV_KEYS, Named, Part, domain_parts, entry_names, messages};
use super::graphs::{names_under, nav_parts, policy_names};
use super::{Space, graphs};
use crate::check::sha256_hex;
use crate::expr::{Expr, identifiers, parse_expr};
use crate::graph::{Effect, Flow, State, Transition, alternatives, shown_in};
use crate::js::{self, Object, Value};
use crate::yaml::{Node, array_index, parse_document};

/// where a clause is written: its own lines of a file, 1-based
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// absolute
    pub file: String,
    pub line: usize,
    pub end_line: usize,
    pub text: String,
}

/// a step a clause leads to
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Step {
    pub flow: String,
    pub state: String,
}

/// the lines of the value at `path`, from its key (or its list item) to its end, the comments inside it included
fn lines_of(part: &Part, path: &[String]) -> Option<Place> {
    let parsed = parse_document(&part.text);
    let mut node: Option<&Node> = parsed.doc.contents.as_ref();
    let mut span: Option<[usize; 2]> = None;
    for step in path {
        let (from, value) = match node {
            Some(Node::Map(map)) => {
                let pair = map.items.iter().find(|p| p.key_string() == *step)?;
                let key = pair.key.as_ref()?.range();
                (key, pair.value.as_ref())
            }
            Some(Node::Seq(seq)) => {
                let item = seq.items.get(array_index(step)?)?;
                (item.range(), Some(item))
            }
            // a value written elsewhere, by an alias: the alias's own place
            _ => break,
        };
        span = Some([from[0], value.map_or(from[1], |v| v.range()[1])]);
        node = value;
    }
    // no path: the whole file
    let [start, end] = span.unwrap_or([0, js::len16(&part.text)]);
    let first = parsed.line_pos(start).line;
    let end = parsed.line_pos(end);
    let lines: Vec<&str> = part.text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    // a block's end is the start of the line after it
    let mut last = if end.column == 1 && end.line > first { end.line - 1 } else { end.line }.min(lines.len());
    while last > first && lines[last - 1].trim().is_empty() {
        last -= 1;
    }
    let text = lines.get(first - 1..last)?.join("\n");
    Some(Place { file: part.file.clone(), line: first, end_line: last, text })
}

/// every place a clause is written in, in the order of its graph's files
pub fn places(named: &Named) -> Vec<Place> {
    let (g, hit) = (&*named.graph, &named.hit);
    let doc = match hit.kind {
        Kind::Node => g.ui.as_ref(),
        Kind::Need => g.needs.as_ref(),
        _ => Some(&g.doc),
    };
    let mut out: Vec<Place> = Vec::new();
    for part in doc.into_iter().flat_map(|d| &d.parts) {
        // a domain and a navigation graph may be several files, each with places of its own
        let paths: Vec<Vec<String>> = match g.space {
            Space::Flow => hit.paths.clone(),
            Space::Domain => same_kind(domain_parts(&part.value, &hit.name), hit.kind),
            Space::Nav => same_kind(nav_parts(&part.value, &hit.name), hit.kind),
        };
        for path in paths {
            if let Some(place) = lines_of(part, &path)
                && !out.contains(&place)
            {
                out.push(place);
            }
        }
    }
    out
}

fn same_kind(hits: Vec<graphs::Hit>, kind: Kind) -> Vec<Vec<String>> {
    hits.into_iter().filter(|h| h.kind == kind).flat_map(|h| h.paths).collect()
}

/// a value in the canonical form of RFC 8785 (JCS)
pub fn canonical(v: &Value) -> String {
    match v {
        Value::Array(items) => format!("[{}]", items.iter().map(canonical).collect::<Vec<_>>().join(",")),
        Value::Object(o) => {
            let mut entries: Vec<(&String, &Value)> = o.iter().collect();
            entries.sort_by(|(a, _), (b, _)| js::cmp_utf16(a, b));
            let member =
                |(k, v): (&String, &Value)| format!("{}:{}", js::stringify(&Value::from(k.as_str())), canonical(v));
            format!("{{{}}}", entries.into_iter().map(member).collect::<Vec<_>>().join(","))
        }
        scalar => js::stringify(scalar),
    }
}

/// a clause's digest: the SHA-256 of its graph, its kind, its name and its value, as canonical JSON
pub fn digest(named: &Named) -> String {
    let data: Object = [
        ("graph", Value::from(named.graph.id.as_str())),
        ("kind", Value::from(named.hit.kind.as_str())),
        ("name", Value::from(named.hit.name.as_str())),
        ("value", named.hit.value.clone()),
    ]
    .into_iter()
    .collect();
    sha256_hex(canonical(&Value::Object(data)).as_bytes())
}

/// a node's messages, by their keys in the catalog
pub fn messages_of(named: &Named) -> Object {
    if named.hit.kind == Kind::Node { messages(&named.graph, &named.hit.value) } else { Object::new() }
}

/// the names an expression reads; none where it cannot be read
fn names_in(expr: &str) -> IndexSet<String> {
    parse_expr(expr).map(|e| identifiers(&e)).unwrap_or_default()
}

/// every transition of a state, by an event or at once
fn ways(st: State<'_>) -> Vec<Transition<'_>> {
    st.always().into_iter().chain(st.on().into_iter().flat_map(|(_, spec)| alternatives(spec))).collect()
}

/// the guard names that read `name`, itself first where it is one, through one another
fn readers(flow: Flow<'_>, name: &str) -> IndexSet<String> {
    let guards: Vec<(&str, IndexSet<String>)> =
        flow.guards().map(|(g, e)| (g, e.as_str().map(names_in).unwrap_or_default())).collect();
    let mut out = IndexSet::from([name.to_string()]);
    loop {
        let before = out.len();
        for (guard, reads) in &guards {
            if reads.iter().any(|r| out.contains(r)) {
                out.insert((*guard).to_string());
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// whether an effect sets the variable, frees it, or reads it (through a guard of `reads`) for another
fn effect_uses(effect: Effect<'_>, variable: &str, reads: &IndexSet<String>) -> bool {
    effect.havoc().contains(&variable)
        || effect.set().into_iter().flat_map(Object::iter).any(|(to, value)| {
            to == variable || value.as_str().is_some_and(|e| names_in(e).iter().any(|n| reads.contains(n)))
        })
}

/// the states an assertion compares `state` with
fn states_named(e: &Expr, flow: Flow<'_>, out: &mut IndexSet<String>) {
    fn literals(e: &Expr, flow: Flow<'_>, out: &mut IndexSet<String>) {
        let name = match e {
            Expr::Lit { v } => v.as_str(),
            Expr::Id { name } => Some(name.as_str()),
            Expr::List { items } => return items.iter().for_each(|x| literals(x, flow, out)),
            _ => None,
        };
        out.extend(name.filter(|n| flow.has_state(n)).map(str::to_string));
    }
    let is_state = |e: &Expr| matches!(e, Expr::Id { name } if name == "state");
    match e {
        Expr::Not { e } => states_named(e, flow, out),
        Expr::And { l, r } | Expr::Or { l, r } => {
            states_named(l, flow, out);
            states_named(r, flow, out);
        }
        Expr::Cmp { l, r, .. } if is_state(l) => literals(r, flow, out),
        Expr::Cmp { l, r, .. } if is_state(r) => literals(l, flow, out),
        _ => {}
    }
}

/// The steps a clause leads to, and a line for each flow that could not be read for them (SPEC.md §16, What it gives).
pub fn steps(named: &Named, all: &Graphs) -> (Vec<Step>, Vec<String>) {
    let (g, hit) = (&*named.graph, &named.hit);
    if g.space != Space::Flow {
        return invoking(named, all);
    }
    let flow = Flow(&g.doc.value);
    let taking = |uses: &dyn Fn(Transition<'_>) -> bool| -> Vec<String> {
        flow.states().filter(|(_, st)| ways(*st).into_iter().any(uses)).map(|(s, _)| s.to_string()).collect()
    };
    let states: Vec<String> = match hit.kind {
        Kind::Step => vec![hit.name.clone()],
        Kind::Event => {
            let named: IndexSet<String> = hit.paths.iter().filter_map(|p| p.get(1).cloned()).collect();
            named.into_iter().collect()
        }
        Kind::Guard => {
            let reads = readers(flow, &hit.name);
            taking(&|t| t.guard().is_some_and(|e| names_in(e).iter().any(|n| reads.contains(n))))
        }
        Kind::Effect => taking(&|t| t.effect().contains(&hit.name.as_str())),
        Kind::Variable => {
            let variable = hit.name.split('/').next().unwrap_or_default();
            let reads = readers(flow, variable);
            let used = |e: &str| names_in(e).iter().any(|n| reads.contains(n));
            taking(&|t| {
                let given = t.starts().and_then(|s| s.get_object("given"));
                t.guard().is_some_and(used)
                    || t.effect().iter().any(|e| flow.effect(e).is_some_and(|e| effect_uses(e, variable, &reads)))
                    || given.is_some_and(|g| g.values().filter_map(Value::as_str).any(used))
            })
        }
        Kind::Node => shown(g, &hit.name),
        Kind::Assertion => {
            let mut named = IndexSet::new();
            if let Some(e) = hit.value.get_str("never").and_then(|e| parse_expr(e).ok()) {
                states_named(&e, flow, &mut named);
            }
            named.into_iter().collect()
        }
        Kind::Need => {
            let mut named = IndexSet::new();
            for e in hit.value.get_array("evidence").into_iter().flatten() {
                named.extend(e.get_str("state").filter(|s| flow.has_state(s)).map(str::to_string));
                named.extend(e.get_str("node").map(|n| shown(g, n)).unwrap_or_default());
            }
            named.into_iter().collect()
        }
        _ => Vec::new(),
    };
    (states.into_iter().map(|state| Step { flow: g.id.clone(), state }).collect(), Vec::new())
}

/// the states that show a node
fn shown(g: &Loaded, node: &str) -> Vec<String> {
    let Some(n) = g.ui.as_ref().and_then(|u| u.value.get_object("nodes")).and_then(|o| o.get(node)) else {
        return Vec::new();
    };
    let n = crate::graph::UiNode(n);
    let flow = Flow(&g.doc.value);
    flow.state_names().into_iter().filter(|s| shown_in(n, s)).map(str::to_string).collect()
}

/// the steps of every flow that invoke the action a clause of a domain is, or is of
fn invoking(named: &Named, all: &Graphs) -> (Vec<Step>, Vec<String>) {
    if !matches!(named.hit.kind, Kind::Action | Kind::Refusal | Kind::Policy) {
        return (Vec::new(), Vec::new());
    }
    let action = named.hit.name.split('.').next().unwrap_or_default();
    let (flows, unread) = all.flows_with(action);
    let mut out = Vec::new();
    for (id, value) in &flows {
        let flow = Flow(value);
        if flow.domain() != Some(named.graph.id.as_str()) {
            continue;
        }
        for (state, st) in flow.states() {
            if st.invoke().and_then(|i| i.get_str("action")) == Some(action) {
                out.push(Step { flow: id.to_string(), state: state.to_string() });
            }
        }
    }
    (out, unread)
}

/// what an index gives of a whole flow or a section: its title, and the names of its parts by kind
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    pub title: Option<String>,
    pub parts: IndexMap<&'static str, Vec<String>>,
}

/// the kind of what is written under a key of a flow
fn kind_under(key: &str) -> Option<Kind> {
    Some(match key {
        "states" => Kind::Step,
        "events" => Kind::Event,
        "guards" => Kind::Guard,
        "assertions" => Kind::Assertion,
        "context" => Kind::Variable,
        "effects" => Kind::Effect,
        "nodes" => Kind::Node,
        "needs" => Kind::Need,
        _ => return None,
    })
}

/// a whole flow's index, or a section's
pub fn index(named: &Named) -> Index {
    let (g, hit) = (&*named.graph, &named.hit);
    let mut parts: IndexMap<&'static str, Vec<String>> = IndexMap::new();
    let mut add = |kind: Kind, names: Vec<String>| {
        if !names.is_empty() {
            parts.insert(kind.as_str(), names);
        }
    };
    let keys_of = |key: &str| -> Vec<String> {
        g.doc.value.get_object(key).map(|o| o.keys().cloned().collect()).unwrap_or_default()
    };
    let ids_of = |key: &str| -> Vec<String> {
        let items = g.doc.value.get_array(key).into_iter().flatten();
        items.filter_map(|x| x.get_str("id")).map(str::to_string).collect()
    };
    match (hit.kind, g.space) {
        (Kind::Flow, _) => {
            for key in FLOW_KEYS {
                if let Some(kind) = kind_under(key) {
                    add(kind, names_under(g, key));
                }
            }
        }
        (_, Space::Flow) => {
            if let Some(kind) = kind_under(&hit.name) {
                add(kind, names_under(g, &hit.name));
            }
        }
        (_, Space::Domain) => match hit.name.as_str() {
            "actions" => add(Kind::Action, keys_of("actions")),
            "entities" => add(Kind::Entity, keys_of("entities")),
            "invariants" => add(Kind::Invariant, ids_of("invariants")),
            "policies" => add(Kind::Policy, policy_names(&g.doc.value).into_iter().collect()),
            _ => {}
        },
        (_, Space::Nav) => match hit.name.as_str() {
            "frames" => add(Kind::Frame, keys_of("frames").iter().map(|f| format!("frame:{f}")).collect()),
            "entries" => add(Kind::Entry, entry_names(&g.doc.value).into_iter().collect()),
            "goals" => add(Kind::Goal, ids_of("goals")),
            key => {
                if let Some((key, kind)) = NAV_KEYS.iter().find(|(k, _)| *k == key) {
                    add(*kind, keys_of(key));
                }
            }
        },
    }
    Index { title: g.doc.value.get_str("title").map(str::to_string), parts }
}
