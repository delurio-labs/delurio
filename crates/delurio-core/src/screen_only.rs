//! The variables of a flow that only its screens read (SPEC.md §2, A variable only the screens read): a disclosure's
//! "opened", toggled by its own summary and read only by the `when` of the words it folds away. Such a variable changes
//! no transition the flow can take, and nothing `check` judges reads it, so `check` explores the flow as if two
//! situations that differ only in such variables were one: it walks each such situation once, with the values the
//! variables had when it was first reached, which are their starting values. Every finding stays the same, its notes
//! included: the situations a breadth-first walk of the whole flow reaches first are those it reaches, in the same
//! order and by the same ways, and each finding is found at the first situation that has it, which no such variable
//! decides. One with `n` such variables of two values each is walked once where it was walked 2ⁿ times.
//!
//! A variable is one when:
//! - each transition whose effects change it (`set`, `havoc`, a value read from the row pressed) is under `on` of a
//!   state that runs no step, and every alternative under that event of that state goes back to that state, starts no
//!   flow, names only effects the flow has, which change no other variable, and has a guard that can never throw
//!   (`Model::pure`): what the alternatives do then differs only in the variables they change;
//! - no expression reads it, through the named guards it names, but the guards of those alternatives and the `when` of
//!   a node that sends no event, is no dialog and is no node `focus` or a `whenGone` names: no other transition's guard,
//!   no assertion, no `starts.given`, no `disabledWhen`, `checked` or `tone`;
//! - the flow's tutorial names neither it nor a node whose `when` reads it, as a word anywhere in tutorial.yaml.
//!
//! A flow that has an expression that does not parse, or a guard or an assertion that is no expression, has none.

use std::collections::{HashMap, HashSet};

use crate::expr::{identifiers, parse_expr};
use crate::graph::{Flow, Graph, Transition, alternatives, focus_targets, is_dialog};
use crate::js::{self, Value};
use crate::model::Model;

/// The places in the model's contexts of the variables an expression reads, through the named guards it names; None
/// when it, or a guard it names, does not parse.
pub fn reads_of(flow: Flow<'_>, m: &Model, src: &str) -> Option<Vec<usize>> {
    let vars: HashSet<&str> = m.vars.iter().map(String::as_str).collect();
    let names = reads(flow, src, &vars, &mut Vec::new())?;
    Some(m.vars.iter().enumerate().filter(|(_, v)| names.contains(v.as_str())).map(|(i, _)| i).collect())
}

/// the variables an expression reads, through the named guards it names; None when it, or a guard it names, does not
/// parse
fn reads(flow: Flow<'_>, src: &str, vars: &HashSet<&str>, seen: &mut Vec<String>) -> Option<HashSet<String>> {
    let e = parse_expr(src).ok()?;
    let mut out = HashSet::new();
    for name in identifiers(&e) {
        if vars.contains(name.as_str()) {
            out.insert(name);
        } else if let Some(guard) = flow.guard(&name) {
            if seen.contains(&name) {
                continue;
            }
            seen.push(name.clone());
            let inner = reads(flow, guard.as_str()?, vars, seen)?;
            out.extend(inner);
        }
    }
    Some(out)
}

/// what a transition holds as its effects, as the model reads them: a list's names, a string's characters
pub(crate) fn effect_names(t: &Transition<'_>) -> Vec<String> {
    let Transition::Full(v) = t else { return Vec::new() };
    match v.get("effect") {
        Some(Value::Array(items)) => items.iter().map(js::to_js_string).collect(),
        Some(Value::String(s)) => s.chars().map(String::from).collect(),
        _ => Vec::new(),
    }
}

/// The events of each state (`<state>|<event>`) under which some alternative changes a variable only the screens read
/// (`vars`, their places, as `screen_only` gives them): a disclosure's summary toggling its "opened". A walk that folds
/// those variables (SPEC.md §2) gives each only the value it starts with, so it takes such an alternative only from
/// that value, and whether one is ever taken is not what that walk says.
pub fn screen_only_groups(g: &Graph, m: &Model, vars: &[usize]) -> HashSet<String> {
    let names: HashSet<&str> = vars.iter().filter_map(|&i| m.vars.get(i)).map(String::as_str).collect();
    if names.is_empty() {
        return HashSet::new();
    }
    let flow = g.flow();
    let changes = |effect: &str| {
        flow.effect(effect).is_some_and(|e| {
            e.set().into_iter().flat_map(|o| o.iter()).any(|(k, _)| names.contains(k.as_str()))
                || e.havoc().iter().any(|h| names.contains(h))
        })
    };
    let mut out = HashSet::new();
    for (state, st) in flow.states() {
        for (event, spec) in st.on() {
            if alternatives(spec).iter().any(|a| effect_names(a).iter().any(|n| changes(n))) {
                out.insert(format!("{state}|{event}"));
            }
        }
    }
    out
}

/// The variables of a flow that only its screens read, by their places in the model's contexts, in the order of the
/// flow's context. `tutorial` is the text of the flow's tutorial.yaml, when it has one.
pub fn screen_only(g: &Graph, m: &Model, tutorial: Option<&str>) -> Vec<usize> {
    screen_only_names(g, m, tutorial)
        .map(|names| m.vars.iter().enumerate().filter(|(_, v)| names.contains(v.as_str())).map(|(i, _)| i).collect())
        .unwrap_or_default()
}

fn screen_only_names<'a>(g: &'a Graph, m: &'a Model, tutorial: Option<&str>) -> Option<HashSet<&'a str>> {
    let flow = g.flow();
    let vars: HashSet<&str> = m.vars.iter().map(String::as_str).collect();
    // the variables each effect changes; an effect that names no variable changes none
    let mut changes: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (name, effect) in flow.effects() {
        let mut set: HashSet<&str> = HashSet::new();
        for (k, _) in effect.set().into_iter().flat_map(|o| o.iter()) {
            // a constant, or a value read from the row pressed, which lets it be any of its values
            if vars.contains(k.as_str()) {
                set.insert(k.as_str());
            }
        }
        set.extend(effect.havoc().into_iter().filter(|h| vars.contains(h)));
        changes.insert(name, set);
    }
    let mut candidates: HashSet<&str> = vars.clone();
    // the guards of the alternatives that change each variable, which may read it
    let mut own_groups: Vec<(HashSet<&str>, Vec<String>)> = Vec::new();
    let mut other_guards: Vec<String> = Vec::new();
    for (state, st) in flow.states() {
        if st.is_final() {
            continue;
        }
        let groups: Vec<(Option<&str>, Vec<Transition<'_>>)> = match st.0.get_array("always") {
            Some(always) => vec![(None, always.iter().map(Transition::of).collect())],
            None => st.on().into_iter().map(|(e, spec)| (Some(e), alternatives(spec))).collect(),
        };
        for (event, alts) in groups {
            // what the group's alternatives change, and their guards; a guard that is no string keeps every variable
            let mut changed: HashSet<&str> = HashSet::new();
            let mut guards: Vec<String> = Vec::new();
            let mut plain = event.is_some() && st.invoke().is_none();
            for a in &alts {
                if let Transition::Full(v) = a {
                    match v.get("guard") {
                        None => {}
                        Some(Value::String(src)) => {
                            guards.push(src.clone());
                            plain &= m.pure(src);
                        }
                        Some(_) => return None,
                    }
                    plain &= v.get("starts").is_none();
                }
                plain &= a.target_text() == state;
                for name in effect_names(a) {
                    match changes.get(name.as_str()) {
                        Some(vs) => changed.extend(vs.iter().copied()),
                        None => plain = false,
                    }
                }
            }
            if changed.is_empty() {
                other_guards.extend(guards);
                continue;
            }
            // a group that changes one variable only, and leaves the state and the rest as they are, is that
            // variable's own; any other group's changes keep each variable it changes in the walk
            if plain && changed.len() == 1 {
                own_groups.push((changed, guards));
            } else {
                for v in &changed {
                    candidates.remove(v);
                }
                other_guards.extend(guards);
            }
        }
    }
    let not = |src: &str, but: Option<&HashSet<&str>>, candidates: &mut HashSet<&str>| -> Option<()> {
        for v in reads(flow, src, &vars, &mut Vec::new())? {
            if but.is_none_or(|own| !own.contains(v.as_str())) {
                candidates.remove(v.as_str());
            }
        }
        Some(())
    };
    for src in &other_guards {
        not(src, None, &mut candidates)?;
    }
    for (own, guards) in &own_groups {
        for src in guards {
            not(src, Some(own), &mut candidates)?;
        }
    }
    for a in flow.assertions() {
        match a.get("never") {
            Some(Value::String(src)) => not(src, None, &mut candidates)?,
            _ => return None,
        }
    }
    for (_, st) in flow.states() {
        let alts: Vec<Transition<'_>> = match st.0.get_array("always") {
            Some(always) => always.iter().map(Transition::of).collect(),
            None => st.on().into_iter().flat_map(|(_, spec)| alternatives(spec)).collect(),
        };
        for a in alts {
            let given = a.starts().and_then(|s| s.get_object("given"));
            for (_, v) in given.into_iter().flat_map(|o| o.iter()) {
                if let Value::String(src) = v {
                    not(src, None, &mut candidates)?;
                }
            }
        }
    }
    // the screens: a node's `when` may read one only where the node sends no event, is no dialog and has no focus
    // given to it; nothing else of a node may
    let ui = g.ui();
    // the nodes focus names, and those a whenGone names, of a node or of an edge (SPEC.md §4)
    let mut focused: HashSet<String> = ui
        .focus()
        .into_iter()
        .flat_map(|f| f.values())
        .flat_map(|v| focus_targets(Some(v), true))
        .map(|(_, t)| t.node)
        .collect();
    focused.extend(ui.nodes().flat_map(|(_, n)| n.when_gone().into_iter().chain(n.when_stays())).map(|t| t.node));
    focused.extend(ui.edges().iter().flat_map(|e| e.when_gone()).map(|t| t.node));
    let mut by_screens: Vec<(&str, HashSet<String>)> = Vec::new();
    for (id, n) in ui.nodes() {
        if let Some(Value::String(src)) = n.get("when") {
            let passive = n.get("emits").is_none() && !is_dialog(Some(n)) && !focused.contains(id);
            if passive {
                by_screens.push((id, reads(flow, src, &vars, &mut Vec::new())?));
            } else {
                not(src, None, &mut candidates)?;
            }
        }
        for key in ["disabledWhen", "checked"] {
            if let Some(Value::String(src)) = n.get(key) {
                not(src, None, &mut candidates)?;
            }
        }
        if let Some(Value::Object(tone)) = n.get("tone") {
            for (_, src) in tone.iter() {
                if let Value::String(src) = src {
                    not(src, None, &mut candidates)?;
                }
            }
        }
    }
    // the tutorial: a variable it names, and one that a node it names reads
    if let Some(text) = tutorial {
        let words: HashSet<&str> = text.split(|c: char| !(c.is_alphanumeric() || c == '_')).collect();
        for (id, read) in &by_screens {
            if words.contains(id) {
                for v in read {
                    candidates.remove(v.as_str());
                }
            }
        }
        candidates.retain(|v| !words.contains(v));
    }
    Some(candidates)
}
