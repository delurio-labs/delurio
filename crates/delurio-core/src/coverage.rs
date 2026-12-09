//! Coverage reports and the command that fails on what no walk reached (SPEC.md §7, Coverage; #4). A report says, per
//! flow, the states and the transitions that passing walks reached; `delurio coverage` reads one or more against the
//! flows' graphs and exits 2 when a state or a transition that a situation of the flow reaches is in none of them. A
//! report that is missing or does not read as one is an error, never a pass.

use indexmap::{IndexMap, IndexSet};

use crate::check::graph_dirs;
use crate::error::Result;
use crate::graph::load;
use crate::js::{self, Value};
use crate::lazy::Lazy;
use crate::model::{Config, Model, Step, explore, transitions_of};
use crate::needs::{planned, read_needs};
use crate::nodepath::{join2, resolve1};
use crate::screen_only::screen_only;

/// what a report's first key says it is
pub const COVERAGE_SCHEMA: &str = "delurio-coverage/0";

pub const COVERAGE_USAGE: &str =
    "  delurio coverage <flow dir | graphs dir>... --report <coverage.json> [--report <file>]...";

/// what walks reached of one flow: its states and its transitions (`<state>|<event or always>|<alternative>`)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reached {
    pub states: IndexSet<String>,
    pub transitions: IndexSet<String>,
}

/// Reads a coverage report: `{ "schema": "delurio-coverage/0", "flows": { "<flow id>": { "states": [..],
/// "transitions": [..] } } }`, and nothing else. Err, worded, when it is anything else.
pub fn read_report(text: &str) -> std::result::Result<IndexMap<String, Reached>, String> {
    let v = js::json_parse(text).map_err(|e| format!("not JSON: {e}"))?;
    let Value::Object(top) = &v else { return Err("not a JSON object".into()) };
    match top.get("schema").and_then(Value::as_str) {
        Some(COVERAGE_SCHEMA) => {}
        Some(other) => return Err(format!("its schema is {other}, not {COVERAGE_SCHEMA}")),
        None => return Err(format!("it has no schema: {COVERAGE_SCHEMA}")),
    }
    for (k, _) in top.iter() {
        if k != "schema" && k != "flows" {
            return Err(format!("it has a key {k}: a report has only schema and flows"));
        }
    }
    let Some(flows) = top.get("flows").and_then(Value::as_object) else {
        return Err("its flows is not an object of flow ids".into());
    };
    let mut out = IndexMap::new();
    for (id, f) in flows.iter() {
        let Value::Object(f) = f else { return Err(format!("flows.{id} is not an object")) };
        let mut reached = Reached::default();
        for (k, list) in f.iter() {
            let into = match k.as_str() {
                "states" => &mut reached.states,
                "transitions" => &mut reached.transitions,
                _ => return Err(format!("flows.{id} has a key {k}: a flow has only states and transitions")),
            };
            let Some(list) = list.as_array() else { return Err(format!("flows.{id}.{k} is not a list")) };
            for x in list {
                let Some(x) = x.as_str() else {
                    return Err(format!("flows.{id}.{k} holds something other than names"));
                };
                into.insert(x.to_string());
            }
        }
        for k in ["states", "transitions"] {
            if f.get(k).is_none() {
                return Err(format!("flows.{id} has no {k}"));
            }
        }
        out.insert(id.to_string(), reached);
    }
    Ok(out)
}

/// A report of what walks reached, as `read_report` reads it, its flows in the order given and their names in the
/// order they were reached.
pub fn write_report(flows: &IndexMap<String, Reached>) -> String {
    let mut f = js::Object::new();
    for (id, r) in flows {
        let mut one = js::Object::new();
        one.insert("states", Value::Array(r.states.iter().map(|s| Value::from(s.as_str())).collect()));
        one.insert("transitions", Value::Array(r.transitions.iter().map(|s| Value::from(s.as_str())).collect()));
        f.insert(id.clone(), Value::Object(one));
    }
    let mut top = js::Object::new();
    top.insert("schema", Value::from(COVERAGE_SCHEMA));
    top.insert("flows", Value::Object(f));
    format!("{}\n", js::stringify_pretty(&Value::Object(top), 2))
}

/// What a flow's walks must reach: the states a situation of the flow is in and the transitions one takes, from every
/// start (as `check` walks it), but for what only missing needs are drawn as (SPEC.md §13), which no walk on the app
/// steps into; those are `planned`, each with the needs it waits on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expected {
    pub id: String,
    pub reached: Reached,
    /// the states left out as planned (and what only a step into one leads to), each with its needs
    pub planned: IndexMap<String, Vec<String>>,
    /// every state and every transition the flow has, reached or not
    pub states_of_flow: IndexSet<String>,
    pub transitions_of_flow: IndexSet<String>,
}

/// what the flow in `dir` must have reached
pub fn expected(dir: &str) -> Result<Expected> {
    let g = load(dir)?;
    let m = Model::new(g.flow.clone());
    let needs = read_needs(dir)?;
    let planned = planned(needs.as_ref()).states;
    let mut reached = Reached::default();
    if planned.is_empty() {
        let tutorial = std::fs::read_to_string(join2(dir, "tutorial.yaml")).ok();
        let folded = screen_only(&g, &m, tutorial.as_deref());
        let lz = Lazy::walk(&m, &folded)?;
        let names = m.flow().state_names();
        reached.states.extend(names.iter().filter(|s| lz.reached(s)).map(|s| s.to_string()));
        let taken: IndexSet<&str> = lz.ex.taken.iter().map(|t| &**t).collect();
        reached.transitions.extend(transitions_of(m.flow()).into_iter().filter(|t| taken.contains(t.as_str())));
    } else {
        // a walk on the app takes no step into a planned state, so what only such a step leads to is not walked either
        let keep = |_: &Config, s: &Step| !planned.contains_key(&*s.target);
        let ex = explore(&m, None, Some(&keep))?;
        let names = m.flow().state_names();
        reached.states.extend(names.iter().filter(|s| ex.at_state.contains_key(**s)).map(|s| s.to_string()));
        let taken: IndexSet<&str> = ex.taken.iter().map(|t| &**t).collect();
        reached.transitions.extend(transitions_of(m.flow()).into_iter().filter(|t| taken.contains(t.as_str())));
    }
    Ok(Expected {
        id: g.flow().id_text(),
        reached,
        planned: planned.clone(),
        states_of_flow: m.flow().state_names().iter().map(|s| s.to_string()).collect(),
        transitions_of_flow: transitions_of(m.flow()).into_iter().collect(),
    })
}

/// what one flow's walks did not reach of what they must: its states, then its transitions
pub fn missing(want: &Reached, got: Option<&Reached>) -> Vec<String> {
    let empty = Reached::default();
    let got = got.unwrap_or(&empty);
    let mut out: Vec<String> = want.states.iter().filter(|s| !got.states.contains(*s)).cloned().collect();
    out.extend(want.transitions.iter().filter(|t| !got.transitions.contains(*t)).cloned());
    out
}

fn flag_values<'a>(args: &'a [String], name: &str) -> Vec<&'a str> {
    args.iter()
        .enumerate()
        .filter(|(i, a)| *i > 0 && args[i - 1] == name && !a.starts_with("--"))
        .map(|(_, a)| a.as_str())
        .collect()
}

/// one flow, judged against the reports
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub want: Expected,
    /// what the reports say its walks reached; None when no report names it
    pub got: Option<Reached>,
    /// what it must have reached and they did not: its states, then its transitions
    pub missing: Vec<String>,
}

/// Every flow at or under `dirs`, judged against the reports `files` together. Err, worded, when a report is missing
/// or is no coverage report, when no flow is found, or when a flow does not load: never a pass.
pub fn judge(dirs: &[&str], files: &[&str]) -> std::result::Result<Vec<Judged>, String> {
    // every report, read whole before any flow is judged
    let mut got: IndexMap<String, Reached> = IndexMap::new();
    for file in files {
        let text = std::fs::read(file)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .map_err(|e| format!("{file}: the coverage report cannot be read: {e}"))?;
        let flows =
            read_report(&text).map_err(|why| format!("{file}: not a coverage report ({COVERAGE_SCHEMA}): {why}"))?;
        for (id, r) in flows {
            let into = got.entry(id).or_default();
            into.states.extend(r.states);
            into.transitions.extend(r.transitions);
        }
    }
    let mut flow_dirs: IndexSet<String> = IndexSet::new();
    for d in dirs {
        for g in graph_dirs(&resolve1(d)) {
            if std::path::Path::new(&join2(&g, "flow.yaml")).exists() {
                flow_dirs.insert(g);
            }
        }
    }
    if flow_dirs.is_empty() {
        return Err(format!("no flow under {}", dirs.join(", ")));
    }
    let mut out = Vec::new();
    for dir in &flow_dirs {
        let want = expected(dir).map_err(|e| format!("{dir}: {}", e.message))?;
        let got = got.get(&want.id).cloned();
        let missing = missing(&want.reached, got.as_ref());
        out.push(Judged { want, got, missing });
    }
    Ok(out)
}

/// what `delurio coverage` prints of the judged flows, line by line
pub fn coverage_lines(judged: &[Judged]) -> Vec<String> {
    let mut lines = Vec::new();
    let (mut short, mut flows_short) = (0usize, 0usize);
    for j in judged {
        let (want, not) = (&j.want, &j.missing);
        let n_states = want.reached.states.len();
        let n_trans = want.reached.transitions.len();
        let got_states = n_states - not.iter().filter(|x| !x.contains('|')).count();
        let got_trans = n_trans - not.iter().filter(|x| x.contains('|')).count();
        lines.push(format!(
            "{}: {got_states} of {n_states} states, {got_trans} of {n_trans} transitions reached{}",
            want.id,
            if j.got.is_none() { " (no report names it)" } else { "" }
        ));
        for x in not {
            let what = if x.contains('|') { "transition" } else { "state" };
            lines.push(format!("  not reached: {what} {x}"));
        }
        for (state, ids) in &want.planned {
            lines.push(format!("  planned, not walked: state {state} (waits on {})", ids.join(", ")));
        }
        // a name the flow does not have, as a report of another revision of it has: said, and not counted
        if let Some(r) = &j.got {
            for s in r.states.iter().filter(|s| !want.states_of_flow.contains(*s)) {
                lines.push(format!("  note: the report names state {s}, which the flow does not have"));
            }
            for t in r.transitions.iter().filter(|t| !want.transitions_of_flow.contains(*t)) {
                lines.push(format!("  note: the report names transition {t}, which the flow does not have"));
            }
        }
        if !not.is_empty() {
            short += not.len();
            flows_short += 1;
        }
    }
    if short > 0 {
        let s = |n: usize| if n == 1 { "" } else { "s" };
        lines.push(format!(
            "{short} state{} or transition{} of {flows_short} flow{} not reached by any walk",
            s(short),
            s(short),
            s(flows_short)
        ));
    }
    lines
}

/// `delurio coverage <dir>... --report <file>...`: 0 when the reports together reach every state and transition a
/// situation of each flow reaches, 2 when one is not reached (each is named), 1 when a report is missing or does not
/// read, or a graph does not load
pub fn coverage_main(args: &[String]) -> i32 {
    crate::yaml::parsing_once(|| coverage_run(args))
}

fn coverage_run(args: &[String]) -> i32 {
    let reports = flag_values(args, "--report");
    let dirs: Vec<&str> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| !a.starts_with("--") && !(*i > 0 && args[i - 1] == "--report"))
        .map(|(_, a)| a.as_str())
        .collect();
    if let Some(unknown) = args.iter().find(|a| a.starts_with("--") && *a != "--report") {
        eprintln!("unknown option {unknown}\nusage:\n{COVERAGE_USAGE}");
        return 1;
    }
    if dirs.is_empty() || reports.is_empty() {
        eprintln!("usage:\n{COVERAGE_USAGE}");
        return 1;
    }
    if let Some(d) = dirs.iter().find(|d| !std::path::Path::new(d).is_dir()) {
        eprintln!("{d} is not a folder\nusage:\n{COVERAGE_USAGE}");
        return 1;
    }
    match judge(&dirs, &reports) {
        Ok(judged) => {
            for line in coverage_lines(&judged) {
                println!("{line}");
            }
            if judged.iter().any(|j| !j.missing.is_empty()) { 2 } else { 0 }
        }
        Err(why) => {
            eprintln!("{why}");
            1
        }
    }
}
