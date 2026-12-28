//! What a state still needs of the context (SPEC.md §2, A value nothing reads any more). A variable whose value no rule
//! reads in a state, nor in any state the flow may go to from there before an effect gives it another, tells apart
//! nothing there: two situations of the state that differ only in such variables have the same findings and the same
//! ways on. The walk `check` makes (`Lazy::walk_live`) goes on from the first of them alone, which is the one each
//! finding would name anyway.

use std::collections::{HashMap, HashSet};

use crate::expr::{Expr, Op, parse_expr};
use crate::graph::{Flow, Graph, Transition, alternatives, shown_in};
use crate::js::Value;
use crate::model::Model;
use crate::screen_only::effect_names;

/// The reads of one state, collected as evaluation makes them: a side of an `and` or `or` that the state alone rules
/// out is not read. `whole` reads both sides, for an expression that is rewritten before it is evaluated.
struct Reads<'a> {
    flow: Flow<'a>,
    vars: &'a HashMap<&'a str, usize>,
    state: &'a str,
    whole: bool,
    /// the named guards read so far, and the value the state alone gives each
    guards: HashMap<String, Option<Value>>,
    live: Vec<bool>,
}

/// an expression that cannot be read: nothing is said of the flow then
struct Unread;

impl Reads<'_> {
    fn source(&mut self, src: &str, whole: bool) -> Result<(), Unread> {
        let e = parse_expr(src).map_err(|_| Unread)?;
        if self.whole != whole {
            self.whole = whole;
            self.guards.clear();
        }
        self.expr(&e).map(|_| ())
    }

    /// marks what evaluating `e` in the state may read, and gives its value where the state alone decides it
    fn expr(&mut self, e: &Expr) -> Result<Option<Value>, Unread> {
        Ok(match e {
            Expr::Lit { v } => Some(v.clone()),
            Expr::Id { name } if name == "state" => Some(Value::from(self.state)),
            Expr::Id { name } => {
                if let Some(&i) = self.vars.get(name.as_str()) {
                    self.live[i] = true;
                    return Ok(None);
                }
                if let Some(known) = self.guards.get(name) {
                    return Ok(known.clone());
                }
                let Some(guard) = self.flow.guard(name) else { return Ok(None) };
                // while it is read, a guard that names itself decides nothing
                self.guards.insert(name.clone(), None);
                let inner = parse_expr(guard.as_str().ok_or(Unread)?).map_err(|_| Unread)?;
                let v = self.expr(&inner)?;
                self.guards.insert(name.clone(), v.clone());
                v
            }
            Expr::List { items } => {
                let read = items.iter().map(|x| self.expr(x)).collect::<Result<Vec<_>, _>>()?;
                read.into_iter().collect::<Option<Vec<_>>>().map(Value::Array)
            }
            Expr::Not { e } => self.expr(e)?.map(|v| Value::Bool(!v.truthy())),
            Expr::And { l, r } | Expr::Or { l, r } => {
                let is_and = matches!(e, Expr::And { .. });
                let l = self.expr(l)?.map(|v| v.truthy());
                let decided = l.is_some_and(|l| l != is_and);
                if decided && !self.whole {
                    return Ok(Some(Value::Bool(!is_and)));
                }
                let r = self.expr(r)?.map(|v| v.truthy());
                if decided { Some(Value::Bool(!is_and)) } else { l.and(r).map(Value::Bool) }
            }
            Expr::Cmp { op, l, r } => {
                let (Some(l), Some(r)) = (self.expr(l)?, self.expr(r)?) else { return Ok(None) };
                let listed = || r.as_array().is_some_and(|items| items.iter().any(|y| y.strict_eq(&l)));
                Some(Value::Bool(match op {
                    Op::Eq => l.strict_eq(&r),
                    Op::Ne => !l.strict_eq(&r),
                    Op::In => listed(),
                    Op::NotIn => !listed(),
                }))
            }
        })
    }
}

/// For each state, by its place in the flow, the variables whose value nothing reads there or later, by their places in
/// the model's contexts: not a guard, an assertion, a `starts.given` nor a node the state shows, and not in a state the
/// flow may go to from it before an effect of the way gives the variable another value. `tutorial` is the text of the
/// flow's tutorial.yaml, whose words may name a variable in any state. None when an expression of the graph cannot be
/// read: nothing is left out then.
pub fn unread(g: &Graph, m: &Model, tutorial: Option<&str>) -> Option<Vec<Vec<usize>>> {
    unread_but(g, m, tutorial, true)
}

/// `unread` for a reader that asks nothing of the screens, as the revision diff's walk: what only a node reads is left
/// out too.
pub fn unread_by_flow(g: &Graph, m: &Model) -> Option<Vec<Vec<usize>>> {
    unread_but(g, m, None, false)
}

fn unread_but(g: &Graph, m: &Model, tutorial: Option<&str>, screens: bool) -> Option<Vec<Vec<usize>>> {
    let flow = g.flow();
    let vars: HashMap<&str, usize> = m.vars.iter().enumerate().map(|(i, v)| (v.as_str(), i)).collect();
    let words: HashSet<&str> =
        tutorial.map(|t| t.split(|c: char| !(c.is_alphanumeric() || c == '_')).collect()).unwrap_or_default();
    let named: Vec<bool> = m.vars.iter().map(|v| words.contains(v.as_str())).collect();
    let given_by = |a: &Transition<'_>| -> Vec<bool> {
        let mut out = vec![false; m.vars.len()];
        for effect in effect_names(a).iter().filter_map(|n| flow.effect(n)) {
            let set = effect.set().into_iter().flat_map(|o| o.iter()).map(|(k, _)| k.as_str());
            for i in set.chain(effect.havoc()).filter_map(|k| vars.get(k)) {
                out[*i] = true;
            }
        }
        out
    };
    let mut live: Vec<Vec<bool>> = Vec::new();
    // the ways out of each state: the place of the state each leads to, and the variables its effects give a value
    let mut ways: Vec<Vec<(usize, Vec<bool>)>> = Vec::new();
    for (state, st) in flow.states() {
        let mut r = Reads { flow, vars: &vars, state, whole: false, guards: HashMap::new(), live: named.clone() };
        let mut out = Vec::new();
        let alts: Vec<Transition<'_>> =
            st.always().into_iter().chain(st.on().into_iter().flat_map(|(_, spec)| alternatives(spec))).collect();
        for a in &alts {
            if let Transition::Full(v) = a {
                match v.get("guard") {
                    None => {}
                    Some(Value::String(src)) => r.source(src, false).ok()?,
                    Some(_) => return None,
                }
            }
            let given = a.starts().and_then(|s| s.get_object("given"));
            for (_, v) in given.into_iter().flat_map(|o| o.iter()) {
                if let Value::String(src) = v {
                    r.source(src, false).ok()?;
                }
            }
            out.push((m.state_index(&a.target_text()) as usize, given_by(a)));
        }
        for a in flow.assertions() {
            r.source(a.get("never").and_then(Value::as_str)?, false).ok()?;
        }
        for (_, n) in g.ui().nodes().filter(|(_, n)| screens && shown_in(*n, state)) {
            if let Some(Value::String(src)) = n.get("when") {
                r.source(src, false).ok()?;
            }
            let tones = n.get("tone").and_then(Value::as_object).into_iter().flat_map(|t| t.iter()).map(|(_, v)| v);
            for v in ["disabledWhen", "checked"].iter().filter_map(|k| n.get(k)).chain(tones) {
                if let Value::String(src) = v {
                    r.source(src, true).ok()?;
                }
            }
        }
        live.push(r.live);
        ways.push(out);
    }
    // a value is read later when a way out keeps it and the state it leads to reads it, there or later
    let mut moved = true;
    while moved {
        moved = false;
        for s in (0..live.len()).rev() {
            for (target, given) in &ways[s] {
                let there = live.get(*target)?;
                let more: Vec<usize> = (0..given.len()).filter(|&i| there[i] && !given[i] && !live[s][i]).collect();
                for i in more {
                    live[s][i] = true;
                    moved = true;
                }
            }
        }
    }
    Some(live.into_iter().map(|l| (0..l.len()).filter(|&i| !l[i]).collect()).collect())
}
