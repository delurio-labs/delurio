//! The accessibility and safety rules of a flow's screens that need no code to be checked (SPEC.md §4, Rules of the
//! screens; delurio#3): a dialog and a control have a name, a modal dialog that closes says where the focus goes, a destructive action
//! runs only once its confirmation is pressed, every node is shown in some situation, and a rule of `rules:` that says
//! what it `holds` is held. What `focus`, `returnsFocus` and `emits` say is `ui_check`'s.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::rc::Rc;

use indexmap::IndexMap;

use crate::error::Result;
use crate::graph::{
    FocusTarget, Graph, Label, OPENER, State, UiNode, alternatives, focus_after, is_dialog, is_modal, shown_in,
};
use crate::js::{self, Object, Value};
use crate::lazy::Lazy;
use crate::modal::Modal;
use crate::model::{Model, PathResult};
use crate::screen_only::{effect_names, reads_of};
use crate::ui_check::{UiProblem, enabled_in, every_row, expression, openers_of, stops_after, takes_no_input};
use crate::wireframe::label_words;

/// the rule of a dialog with no name, or whose name is a node that is no text it shows (SPEC.md §4)
pub const DIALOG_LABELLED: &str = "dialog-labelled";
/// the rule of an action or a field that nothing names: no `name` and no `text` (SPEC.md §4)
pub const ACCESSIBLE_NAME_MISSING: &str = "accessible-name-missing";
/// the rule of a modal dialog that closes into a state where nothing says what has the focus (SPEC.md §4)
pub const FOCUS_RETURN: &str = "focus-return";
/// the rule of a destructive action whose step runs with no confirmation pressed on the way (SPEC.md §4)
pub const DESTRUCTIVE_NEEDS_CONFIRM: &str = "destructive-needs-confirm";
/// the rule of a node that no situation shows (SPEC.md §4)
pub const NODE_NEVER_SHOWN: &str = "node-never-shown";
/// the rule of a `rules:` entry whose `holds` does not hold (SPEC.md §4)
pub const UI_RULE: &str = "ui-rule";

/// `holds: no-default-confirm`: no page gives its initial focus to an action that confirms or destroys
const NO_DEFAULT_CONFIRM: &str = "no-default-confirm";
/// `holds: label-in-name`: a node's visible text is in its accessible name (WCAG 2.2, 2.5.3)
const LABEL_IN_NAME: &str = "label-in-name";

fn node_path(id: &str, key: &str) -> Vec<String> {
    vec!["nodes".to_string(), id.to_string(), key.to_string()]
}

fn at_node(id: &str) -> Vec<String> {
    vec!["nodes".to_string(), id.to_string()]
}

/// the states a node is shown in, by its `in` and `unless`, in the order of the flow
fn shown_states<'a>(g: &'a Graph, n: UiNode<'_>) -> Vec<&'a str> {
    g.flow().states().map(|(s, _)| s).filter(|s| shown_in(n, s)).collect()
}

/// a state with `always`, which is passed at once: nothing is pressed there and no focus is said (SPEC.md §2, §4)
fn passed(st: State<'_>) -> bool {
    st.value().get("always").is_some()
}

/// Every dialog has a name, and one named by a node of its own is named by a text shown wherever the dialog is. The
/// `labelledBy` of `edges` draws the relation; the name a screen reader says is the node's own `name`.
pub fn check_dialog_names(g: &Graph) -> Vec<UiProblem> {
    let ui = g.ui();
    let mut out = Vec::new();
    for (id, n) in ui.nodes().filter(|(_, n)| is_dialog(Some(*n))) {
        let Some(name) = n.name() else {
            out.push(UiProblem {
                rule: DIALOG_LABELLED,
                path: at_node(id),
                element: format!("nodes/{id}/name"),
                message: format!(
                    "the dialog {id} has no name, so a screen reader says that a dialog opened and not which: name it by its title, name: {{ labelledBy: <text node> }} (SPEC.md §4)"
                ),
            });
            continue;
        };
        let Some(by) = name.labelled_by() else { continue };
        let why = match ui.node(by) {
            None => "is no node of ui.yaml".to_string(),
            Some(t) if t.kind() != Some("text") => "is not a text node".to_string(),
            Some(t) => {
                let without: Vec<&str> = shown_states(g, n).into_iter().filter(|s| !shown_in(t, s)).collect();
                if without.is_empty() {
                    continue;
                }
                format!("is not shown in {}, where the dialog is", without.join(", "))
            }
        };
        out.push(UiProblem {
            rule: DIALOG_LABELLED,
            path: node_path(id, "name"),
            element: format!("nodes/{id}/name"),
            message: format!(
                "the dialog {id} is named by {by}, which {why}: a dialog is named by a text it shows wherever it is shown (SPEC.md §4)"
            ),
        });
    }
    out
}

/// Every action and every field has a name: its `name`, or its `text`, which names it where it gives no `name`. A
/// `literal` of nothing but spaces is none. Whether a message of the catalog has words is `catalog-key-missing`'s.
pub fn check_control_names(g: &Graph) -> Vec<UiProblem> {
    let says = |l: Label<'_>| l.literal().is_none_or(|words| !words.trim().is_empty());
    let mut out = Vec::new();
    for (id, n) in g.ui().nodes() {
        let what = match n.kind() {
            Some(kind @ ("action" | "field")) => kind,
            _ => continue,
        };
        // a `name` that says nothing hides the text, as an empty name does in the browser's own reading
        let named = n.name().or_else(|| n.text()).is_some_and(says);
        if !named {
            out.push(UiProblem {
                rule: ACCESSIBLE_NAME_MISSING,
                path: at_node(id),
                element: format!("nodes/{id}/name"),
                message: format!(
                    "the {what} {id} has neither a text nor a name, so a screen reader says what kind of control it is and not what it does: give it a text, or, where it shows only an icon, a name (SPEC.md §4)"
                ),
            });
        }
    }
    out
}

/// whether the graph says what has the focus once `dialog` has closed on a move from `from` into `to`: a node of its
/// `returnsFocus`, or of that edge's `whenGone`, that `to` shows, the `initialFocus` of a page that opens, or
/// `focus.<to>`
fn focus_said(g: &Graph, dialog: &str, from: &str, to: &str) -> bool {
    let ui = g.ui();
    let shown = |id: &str| ui.node(id).is_some_and(|n| shown_in(n, to));
    let by_edge = ui.edges().iter().any(|e| {
        let back = match e.returns_focus() {
            Some((d, target)) if d == dialog => match target {
                FocusTarget::One(OPENER) => openers_of(g, dialog).iter().any(|o| shown(o)),
                FocusTarget::One(t) => shown(t),
                FocusTarget::Any(list) => list.into_iter().any(shown),
            },
            _ => return false,
        };
        back || e.when_gone().iter().any(|t| shown(&t.node))
    });
    by_edge || focus_after(ui, Some(from), to, None).is_some()
}

/// Where a modal dialog closes, the graph says what has the focus next, in each state it closes into. An exit is not
/// held, as its page is outside the flow, nor is a dialog that is not modal, which need not hold the focus while it is
/// shown. `found` is what `check_ui` found: a dialog whose `returnsFocus` is wrong is told of that, once.
pub fn check_focus_return(g: &Graph, found: &[UiProblem]) -> Vec<UiProblem> {
    let mut out = Vec::new();
    for (id, n) in g.ui().nodes().filter(|(_, n)| is_modal(Some(*n))) {
        let edge = format!("edges/returnsFocus/{id}");
        if found.iter().any(|p| p.element == edge || p.element.starts_with(&format!("{edge}/"))) {
            continue;
        }
        // each state it closes into with nothing said, and the states it closes from so
        let mut unsaid: IndexMap<String, Vec<&str>> = IndexMap::new();
        for (from, st) in g.flow().states() {
            if passed(st) || !shown_in(n, from) {
                continue;
            }
            for to in stops_after(g, from, None) {
                let outside = g.flow().state(&to).is_none_or(|t| t.is_final());
                if !outside && !shown_in(n, &to) && !focus_said(g, id, from, &to) {
                    unsaid.entry(to).or_default().push(from);
                }
            }
        }
        for (to, from) in unsaid {
            out.push(UiProblem {
                rule: FOCUS_RETURN,
                path: at_node(id),
                element: format!("nodes/{id}/closes/{to}"),
                message: format!(
                    "the dialog {id} closes from {} into {to}, and nothing says what has the focus there: give it {{ returnsFocus: [{id}, <the node that opened it>] }} in edges, with whenGone where {to} does not show that node, or say focus.{to} (SPEC.md §4)",
                    from.join(", ")
                ),
            });
        }
    }
    out
}

/// the values a variable the walk folds may hold in a situation, by their codes: those it starts with, and those the
/// effect of a transition of a reached state gives it; every value of its domain where an effect lets it be any, or reads it from the row pressed
fn values_held(g: &Graph, m: &Model, lz: &Lazy, var: usize) -> Vec<u16> {
    let (starts, _) = m.initial_choices();
    let mut out = starts.get(var).cloned().unwrap_or_default();
    let name = m.vars[var].as_str();
    let flow = g.flow();
    let used: BTreeSet<String> = flow
        .states()
        .filter(|(state, _)| lz.reached(state))
        .flat_map(|(_, st)| st.on())
        .flat_map(|(_, spec)| alternatives(spec))
        .flat_map(|a| effect_names(&a))
        .collect();
    for effect in used.iter().filter_map(|n| flow.effect(n)) {
        let any = effect.havoc().contains(&name);
        let set = effect.set().and_then(|o| o.get(name));
        if !any && set.is_none() {
            continue;
        }
        let given: Vec<u16> =
            m.codes_of(var).iter().copied().filter(|&c| set.is_some_and(|v| m.value_at(var, c).is(v))).collect();
        out.extend(if any || given.is_empty() { m.codes_of(var).to_vec() } else { given });
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// a node whose `when` is looked at in the situations of the states that show it, until it holds in one
struct Looked<'a> {
    id: &'a str,
    when: &'a str,
    states: Vec<&'a str>,
    /// the places of the variables the `when` reads that the walk keeps
    reads: Vec<usize>,
    /// each way to give the variables it reads and the walk folds their values; one that gives none where it reads none
    given: Vec<Vec<(usize, u16)>>,
    /// what the variables it reads held where it was looked at
    seen: HashSet<(u32, Vec<u16>)>,
    shown: bool,
}

/// Every node is shown in some situation the flow reaches: a state of its `in`, less its `unless`, where its `when`
/// holds. A node whose states are all reached by nothing is not told of here, as each of those is `state-unreachable`.
/// `fold` holds the variables the walk folds (`screen_only`), which only a press that stays in its state changes: the
/// walk gives them the values they start with, and a `when` that reads one is asked with each value it may hold. A node
/// that says why nothing shows it (`neverShown: <why>`), such as the words a disclosure opens where the flow does not
/// follow its press, is shown by none.
pub fn check_never_shown(g: &Graph, m: &Model, lz: &Lazy, fold: &[usize]) -> Vec<UiProblem> {
    let mut out = Vec::new();
    // the nodes some situation shows
    let mut shown: HashSet<&str> = HashSet::new();
    let mut looked: Vec<Looked<'_>> = Vec::new();
    for (id, n) in g.ui().nodes() {
        let states = shown_states(g, n);
        if states.is_empty() {
            if never_shown_why(n).is_none() {
                let why = if n.in_states().is_empty() {
                    "it has no in, the states that show it"
                } else {
                    "its unless takes away every state of its in"
                };
                out.push(UiProblem {
                    rule: NODE_NEVER_SHOWN,
                    path: at_node(id),
                    element: format!("nodes/{id}"),
                    message: format!("the node {id} is never shown: {why} (SPEC.md §4)"),
                });
            }
            continue;
        }
        let states: Vec<&str> = states.into_iter().filter(|s| lz.reached(s)).collect();
        if states.is_empty() {
            continue;
        }
        let Some(when) = n.when() else {
            shown.insert(id);
            continue;
        };
        // a `when` that does not parse keeps the graph from loading
        let Some(all) = reads_of(g.flow(), m, when) else { continue };
        let (folded, reads): (Vec<usize>, Vec<usize>) = all.into_iter().partition(|i| fold.contains(i));
        let mut given: Vec<Vec<(usize, u16)>> = vec![Vec::new()];
        for var in folded {
            let values = values_held(g, m, lz, var);
            given = given
                .iter()
                .flat_map(|w| values.iter().map(move |&c| w.iter().copied().chain([(var, c)]).collect()))
                .collect();
        }
        looked.push(Looked { id, when, states, reads, given, seen: HashSet::new(), shown: false });
    }
    let tests: Vec<_> = looked.iter().map(|l| m.tester(l.when).ok()).collect();
    let mut ctx = Vec::new();
    for (state, _) in g.flow().states() {
        let mut here: Vec<usize> =
            (0..looked.len()).filter(|&k| !looked[k].shown && looked[k].states.contains(&state)).collect();
        let at = m.state_index(state);
        for &p in lz.in_state(at) {
            if here.is_empty() {
                break;
            }
            lz.ex.ctx_into(p as usize, &mut ctx);
            here.retain(|&k| {
                let l = &mut looked[k];
                // the same values of what it reads give the same answer
                if !l.seen.insert((at, l.reads.iter().map(|&i| ctx[i]).collect())) {
                    return true;
                }
                for values in &l.given {
                    let mut c = ctx.clone();
                    for &(var, code) in values {
                        c[var] = code;
                    }
                    lz.each(
                        m,
                        p as usize,
                        &c,
                        // a `when` that throws in a situation decides nothing: the node is not said to be never shown
                        &mut |s, c| tests[k].as_ref().is_none_or(|t| t(s, c).unwrap_or(true)),
                        &mut |_, _, holds| {
                            l.shown |= holds;
                            !l.shown
                        },
                    );
                    if l.shown {
                        return false;
                    }
                }
                true
            });
        }
    }
    shown.extend(looked.iter().filter(|l| l.shown).map(|l| l.id));
    for (id, n) in g.ui().nodes().filter(|(id, _)| shown.contains(id)) {
        let Some(why) = never_shown_why(n) else { continue };
        out.push(UiProblem {
            rule: NODE_NEVER_SHOWN,
            path: node_path(id, "neverShown"),
            element: format!("nodes/{id}"),
            message: format!(
                "the node {id} says it is never shown ({why}), but a situation the flow reaches shows it; take out its neverShown (SPEC.md §4)"
            ),
        });
    }
    for Looked { id, when, states, .. } in looked.iter().filter(|l| !l.shown) {
        if g.ui().node(id).and_then(never_shown_why).is_some() {
            continue;
        }
        out.push(UiProblem {
            rule: NODE_NEVER_SHOWN,
            path: node_path(id, "when"),
            element: format!("nodes/{id}"),
            message: format!(
                "the node {id} is never shown: its when, {when}, holds in no situation the flow reaches in {}; take it out, or say why nothing shows it (neverShown: <why>) (SPEC.md §4)",
                states.join(", ")
            ),
        });
    }
    out
}

/// why a node says no situation shows it: its `neverShown`
fn never_shown_why(n: UiNode<'_>) -> Option<&str> {
    n.get("neverShown").and_then(Value::as_str).filter(|w| !js::trim(w).is_empty())
}

/// A destructive action whose step runs with no confirmation on the way: where in ui.yaml, what it is about, its words,
/// the way to the step from a start, and the step's state.
#[derive(Debug, Clone, PartialEq)]
pub struct Unconfirmed {
    pub problem: UiProblem,
    pub way: PathResult,
    pub state: String,
}

/// what a press of an event's nodes says of the way after it
#[derive(Clone, Copy, PartialEq)]
enum Press {
    /// only nodes with `intent: confirm` send it there: the person was asked, and answered
    Confirm,
    /// only nodes with `intent: dismiss` send it there: the person said no, and the way ends where that leads
    Dismiss,
    /// another node sends it, or none does (a step's outcome, a timer, another system)
    Other,
}

/// `Press` from the intents of the nodes that send an event in a state. A field that sends what a button sends (Enter
/// in a form) says no more than the button does.
fn press_of(senders: &[UiNode<'_>]) -> Press {
    let actions: Vec<Option<&str>> =
        senders.iter().filter(|n| n.kind() == Some("action")).map(|n| n.intent()).collect();
    let all = |intent: &str| !actions.is_empty() && actions.iter().all(|i| *i == Some(intent));
    if all("confirm") {
        Press::Confirm
    } else if all("dismiss") {
        Press::Dismiss
    } else {
        Press::Other
    }
}

/// a step (`invoke`) that a way enters: the state that runs it, and the events pressed or taken to it
struct Entered {
    state: Rc<str>,
    events: Vec<Rc<str>>,
}

/// a situation a way has been in: its state, its context, whether the question was answered, and whether the way goes on
type Walked = (Rc<str>, Box<[u16]>, bool, bool);

/// the steps the ways after one press of a destructive node enter: with no confirmation on the way, and after one
#[derive(Default)]
struct Ways {
    unasked: Vec<Entered>,
    asked: BTreeSet<Rc<str>>,
}

/// the expressions of a node that decide whether it is shown enabled: its `when` and its `disabledWhen`
type Shown<'a> = (
    Option<Result<Box<dyn Fn(&str, &[u16]) -> Result<bool> + 'a>>>,
    Option<Result<Box<dyn Fn(&str, &[u16]) -> Result<bool> + 'a>>>,
);

/// a node that sends an event, with its expressions made ready
struct Sender<'a> {
    id: &'a str,
    n: UiNode<'a>,
    event: &'a str,
    test: Shown<'a>,
}

struct Destructive<'a> {
    g: &'a Graph,
    m: &'a Model,
    modal: &'a Modal<'a>,
    senders: Vec<Sender<'a>>,
    /// the actions of the flow's domain that only read: a step that runs one changes nothing
    reads: &'a dyn Fn(&str) -> bool,
    /// the transitions that start another flow (`<state>|<event>|<alternative>`), whose own graph asks
    starts: HashSet<String>,
}

impl<'a> Destructive<'a> {
    fn new(g: &'a Graph, m: &'a Model, modal: &'a Modal<'a>, reads: &'a dyn Fn(&str) -> bool) -> Destructive<'a> {
        let made = |src: Option<&str>| {
            src.map(|s| m.tester(s).map(|t| Box::new(t) as Box<dyn Fn(&str, &[u16]) -> Result<bool> + 'a>))
        };
        let mut senders = Vec::new();
        for (id, n) in g.ui().nodes() {
            let Some(event) = n.emits() else { continue };
            // an expression that is no string is the schema's to report
            let (Some(when), Some(disabled)) = (expression(n, "when"), expression(n, "disabledWhen")) else { continue };
            let every = every_row(n, disabled);
            senders.push(Sender { id, n, event, test: (made(when), made(every.as_deref().or(disabled))) });
        }
        let mut starts = HashSet::new();
        for (state, st) in g.flow().states() {
            for (event, spec) in st.on() {
                for (i, a) in alternatives(spec).iter().enumerate() {
                    if a.starts().is_some() {
                        starts.insert(format!("{state}|{event}|{i}"));
                    }
                }
            }
        }
        Destructive { g, m, modal, senders, reads, starts }
    }

    /// whether a state runs a step that may change something: an action of the domain that is not a read, or something
    /// external. A flow it waits for (`invoke: { flow }`) has a graph of its own.
    fn changes(&self, st: State<'_>) -> bool {
        st.invoke().is_some_and(|i| i.get("flow").is_none() && !i.get_str("action").is_some_and(|a| (self.reads)(a)))
    }

    /// whether a node can be pressed in a situation: shown and enabled there, and behind no modal dialog; an expression
    /// that throws there takes nothing away
    fn pressable(&self, s: &Sender<'_>, state: &str, ctx: &[u16]) -> bool {
        shown_in(s.n, state)
            && !takes_no_input(s.n, state)
            && enabled_in(&s.test, state, ctx).unwrap_or(true)
            && self.modal.behind(s.id, state, ctx).is_none()
    }

    /// Whether some way after the node's event may enter a step with no confirmation, whatever the guards say: the ways
    /// the states alone allow, which are at least those a situation takes. Most graphs end here, with no walk.
    fn may_skip(&self, d: &Sender<'_>) -> bool {
        let flow = self.g.flow();
        let modals: Vec<UiNode<'_>> = self.g.ui().nodes().map(|(_, n)| n).filter(|n| is_modal(Some(*n))).collect();
        let plain = d.n.when().is_none() && d.n.disabled_when().is_none();
        let offered =
            |s: &str| plain && shown_in(d.n, s) && !takes_no_input(d.n, s) && !modals.iter().any(|n| shown_in(*n, s));
        let mut todo: VecDeque<(String, bool)> = VecDeque::new();
        for s in shown_states(self.g, d.n) {
            todo.extend(stops_after(self.g, s, Some(d.event)).into_iter().map(|t| (t, true)));
        }
        let mut seen: HashSet<(String, bool)> = HashSet::new();
        while let Some((s, on)) = todo.pop_front() {
            let Some(st) = flow.state(&s).filter(|st| !st.is_final()) else { continue };
            if !seen.insert((s.clone(), on)) {
                continue;
            }
            if self.changes(st) {
                return true;
            }
            if !on || offered(&s) {
                continue;
            }
            for (event, _) in st.on() {
                let here: Vec<&Sender<'_>> =
                    self.senders.iter().filter(|x| x.event == event && shown_in(x.n, &s)).collect();
                // where a `when` may hide the node that asks, another that sends the event may be the one pressed
                let sure = here.iter().all(|x| x.n.intent() == Some("confirm"));
                let nodes: Vec<UiNode<'_>> = here.iter().map(|x| x.n).collect();
                let press = press_of(&nodes);
                if press == Press::Confirm && sure {
                    continue;
                }
                todo.extend(stops_after(self.g, &s, Some(event)).into_iter().map(|t| (t, press != Press::Dismiss)));
            }
        }
        false
    }

    /// whether a situation is back on the page the node is on: its state shows it enabled, by the states alone, and no
    /// modal dialog covers it. Its `when` is not read, as what it offered may be done by then.
    fn back(&self, s: &Sender<'_>, state: &str, ctx: &[u16]) -> bool {
        shown_in(s.n, state) && !takes_no_input(s.n, state) && self.modal.behind(s.id, state, ctx).is_none()
    }

    /// The steps the ways after a press of the node in a situation enter, each way followed until the step a
    /// confirmation leads to, the page the node is on, what a dismissal leads to, or an exit. Where the press opens its
    /// question on that same page, by the context alone, a way is back once the node can be pressed again.
    fn ways(&self, d: &Sender<'_>, state: &str, ctx: &[u16]) -> Ways {
        struct At {
            state: Rc<str>,
            ctx: Box<[u16]>,
            asked: bool,
            /// whether the way goes on from here: a dismissal's ends where it leads
            on: bool,
            /// whether the question is on the node's own page, which the press took the node away from
            inline: bool,
            events: Vec<Rc<str>>,
        }
        let mut out = Ways::default();
        let mut todo: VecDeque<At> = VecDeque::new();
        let mut seen: HashSet<Walked> = HashSet::new();
        let flow = self.g.flow();
        for step in self.m.steps(state, ctx).unwrap_or_default() {
            if step.event.as_deref() == Some(d.event) && !self.starts.contains(&*step.taken) {
                let inline = self.back(d, &step.target, &step.ctx) && !self.pressable(d, &step.target, &step.ctx);
                let events = step.event.into_iter().collect();
                todo.push_back(At { state: step.target, ctx: step.ctx, asked: false, on: true, inline, events });
            }
        }
        while let Some(at) = todo.pop_front() {
            let Some(st) = flow.state(&at.state).filter(|st| !st.is_final()) else { continue };
            if !seen.insert((at.state.clone(), at.ctx.clone(), at.asked, at.on)) {
                continue;
            }
            let through = passed(st);
            if !through {
                if self.changes(st) {
                    if at.asked {
                        out.asked.insert(at.state);
                        continue;
                    }
                    out.unasked.push(Entered { state: at.state.clone(), events: at.events.clone() });
                }
                let waits = st.invoke().is_some_and(|i| i.get("flow").is_some());
                let back = if at.inline { Self::pressable } else { Self::back };
                if !at.on || waits || back(self, d, &at.state, &at.ctx) {
                    continue;
                }
            }
            for step in self.m.steps(&at.state, &at.ctx).unwrap_or_default() {
                if self.starts.contains(&*step.taken) {
                    continue;
                }
                let (mut asked, mut on) = (at.asked, at.on);
                if let Some(event) = step.event.as_deref() {
                    let here: Vec<&Sender<'_>> =
                        self.senders.iter().filter(|x| x.event == event && shown_in(x.n, &at.state)).collect();
                    let pressed: Vec<UiNode<'_>> =
                        here.iter().filter(|x| self.pressable(x, &at.state, &at.ctx)).map(|x| x.n).collect();
                    // the nodes that send it there are all disabled, or behind a dialog: nobody sends it
                    if !here.is_empty() && pressed.is_empty() {
                        continue;
                    }
                    match press_of(&pressed) {
                        Press::Confirm => asked = true,
                        Press::Dismiss => on = false,
                        Press::Other => {}
                    }
                }
                let events = at.events.iter().cloned().chain(step.event).collect();
                todo.push_back(At { state: step.target, ctx: step.ctx, asked, on, inline: at.inline, events });
            }
        }
        out
    }
}

/// what a state's step runs, in words: the action, or the external system
fn step_words(st: Option<State<'_>>) -> String {
    let invoke = st.and_then(|s| s.invoke());
    let of = |key: &str| invoke.and_then(|i| i.get(key)).map(js::to_js_string);
    of("action").or_else(|| of("external")).unwrap_or_else(|| "a step".to_string())
}

/// Every way from a press of a node with `intent: destructive` to the step it is for passes a press of a node with
/// `intent: confirm`. The graph says which step that is by the confirmation: the steps the ways lead to after one (the
/// first on each). Where no way after the press asks at all, it is the first step a way enters that may change
/// something. Each state that offers the node is held, and the first way in the walk's order that skips the question is
/// given, once for a node and a step.
pub fn check_destructive(g: &Graph, m: &Model, lz: &Lazy, reads: &dyn Fn(&str) -> bool) -> Vec<Unconfirmed> {
    if !g.ui().nodes().any(|(_, n)| n.intent() == Some("destructive")) {
        return Vec::new();
    }
    let modal = Modal::of_walk(g, m, lz);
    let rule = Destructive::new(g, m, &modal, reads);
    let action = |s: &str| g.flow().state(s).and_then(|st| st.invoke()).and_then(|i| i.get_str("action"));
    let mut out = Vec::new();
    for d in rule.senders.iter().filter(|s| s.n.intent() == Some("destructive")) {
        if !rule.may_skip(d) {
            continue;
        }
        let states: Vec<&str> =
            shown_states(g, d.n).into_iter().filter(|s| !takes_no_input(d.n, s) && lz.reached(s)).collect();
        // the steps a confirmation leads to, from every situation that offers the node
        let mut asked: BTreeSet<Rc<str>> = BTreeSet::new();
        let mut ctx = Vec::new();
        for s in &states {
            for &p in lz.in_state(m.state_index(s)) {
                lz.ex.ctx_into(p as usize, &mut ctx);
                lz.each(
                    m,
                    p as usize,
                    &ctx,
                    &mut |state, c| {
                        if rule.pressable(d, state, c) { rule.ways(d, state, c).asked } else { BTreeSet::new() }
                    },
                    &mut |_, _, found| {
                        asked.extend(found);
                        true
                    },
                );
            }
        }
        let its = |s: &str| {
            asked.is_empty()
                || asked.contains(s)
                || action(s).is_some_and(|a| asked.iter().any(|x| action(x) == Some(a)))
        };
        let mut told: HashSet<Rc<str>> = HashSet::new();
        for s in &states {
            let found = lz.first(m, lz.in_state(m.state_index(s)), &mut |state, c| {
                if !rule.pressable(d, state, c) {
                    return None;
                }
                rule.ways(d, state, c).unasked.into_iter().find(|e| its(&e.state))
            });
            let Some((_, found)) = found else { continue };
            let effect = found.value.state.clone();
            if !told.insert(effect.clone()) {
                continue;
            }
            let mut way = lz.path(m, &found);
            way.events.extend(found.value.events.iter().map(|e| e.to_string()));
            let by = found.value.events.iter().map(|e| e.to_string()).collect::<Vec<_>>().join(", then ");
            let how = if asked.is_empty() {
                "no node with intent: confirm is pressed on any way after it"
            } else {
                "no node with intent: confirm is pressed on that way"
            };
            out.push(Unconfirmed {
                problem: UiProblem {
                    rule: DESTRUCTIVE_NEEDS_CONFIRM,
                    path: at_node(d.id),
                    element: format!("nodes/{}/destructive/{effect}", d.id),
                    message: format!(
                        "{} is destructive, and from {s} {by} leads to {effect}, which runs {}, but {how}: a destructive action opens a question, and only the node that answers it, with intent: confirm, leads to the step (SPEC.md §4)",
                        d.id,
                        step_words(g.flow().state(&effect)),
                    ),
                },
                way,
                state: effect.to_string(),
            });
        }
    }
    out
}

/// `rules:` entries that say what they hold: each with its place, its id and its `holds`
fn held_rules<'a>(g: &'a Graph, holds: &str) -> Vec<(usize, &'a str)> {
    let rules = g.ui().value().get_array("rules").into_iter().flatten().enumerate();
    rules.filter(|(_, r)| r.get_str("holds") == Some(holds)).map(|(i, r)| (i, r.get_str("id").unwrap_or(""))).collect()
}

fn ui_rule(id: &str, about: &str, path: Vec<String>, message: String) -> UiProblem {
    UiProblem { rule: UI_RULE, path, element: format!("rules/{id}/{about}"), message }
}

/// the rules of `rules:` that `holds: no-default-confirm` names: no page's `initialFocus` is an action whose intent is
/// `confirm` or `destructive`, which a stray Enter would press
pub fn check_named_rules(g: &Graph) -> Vec<UiProblem> {
    let ui = g.ui();
    let mut out = Vec::new();
    for (_, rule) in held_rules(g, NO_DEFAULT_CONFIRM) {
        for (id, n) in ui.nodes() {
            let Some(first) = n.initial_focus() else { continue };
            let Some(intent) = ui.node(first).and_then(|f| f.intent()) else { continue };
            if matches!(intent, "confirm" | "destructive") {
                out.push(ui_rule(
                    rule,
                    &format!("nodes/{id}"),
                    node_path(id, "initialFocus"),
                    format!(
                        "the rule {rule} is broken: {id} gives its initialFocus to {first}, whose intent is {intent}, so a stray Enter presses it (SPEC.md §4)"
                    ),
                ));
            }
        }
    }
    out
}

/// words as WCAG 2.5.3 compares them: letters and digits in lower case, whatever stands between them read as one space
fn plain_words(s: &str) -> String {
    let lower = s.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    format!(" {} ", words.join(" "))
}

/// The rules of `rules:` that `holds: label-in-name` names: where a node gives both, its visible `text` is in its `name`
/// (WCAG 2.2, 2.5.3), in the words of the catalog the graph has now, whose locale is `locale`. A word a catalog lacks is
/// `catalog-key-missing`'s.
pub fn check_label_in_name(g: &Graph, locale: &str) -> Vec<UiProblem> {
    let rules = held_rules(g, LABEL_IN_NAME);
    if rules.is_empty() {
        return Vec::new();
    }
    let ui = g.ui();
    let mut out = Vec::new();
    for (id, n) in ui.nodes() {
        let (Some(name), Some(text)) = (n.name(), n.text()) else { continue };
        // the words of each sample row, which params may read
        let rows: Vec<Option<&Object>> = match n.repeat().and_then(|r| ui.rows(r)) {
            Some(rows) => rows.iter().map(Value::as_object).collect(),
            None => vec![None],
        };
        let broken = rows.into_iter().find_map(|row| {
            let texts = label_words(g, text, row)?;
            let names = match name.labelled_by() {
                Some(by) => vec![label_words(g, ui.node(by)?.text()?, row)?.join(" ")],
                None => label_words(g, name, row)?,
            };
            let paired = texts.len() == names.len();
            texts.into_iter().enumerate().find_map(|(i, t)| {
                let has = |n: &String| plain_words(n).contains(&plain_words(&t));
                let held = if paired { has(&names[i]) } else { names.iter().any(has) };
                let name = names.get(if paired { i } else { 0 }).cloned().unwrap_or_default();
                (!held).then_some((t, name))
            })
        });
        let Some((text, name)) = broken else { continue };
        for (_, rule) in &rules {
            out.push(ui_rule(
                rule,
                &format!("nodes/{id}/{locale}"),
                node_path(id, "name"),
                format!(
                    "the rule {rule} is broken: {id} shows \"{text}\", which its name in {locale}, \"{name}\", does not hold, so a person who says what they see does not press it (WCAG 2.2, 2.5.3; SPEC.md §4)"
                ),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::graph::load_with;
    use crate::screen_only::screen_only;

    // A list whose Delete opens a dialog that asks; the deletion fails back into it. `tried` is set by the failure, `how`
    // is a disclosure only the screens read, and `never` is a fact nothing changes.
    const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: t
initial: listing
context:
  tried: { values: [false, true], initial: false }
  how: { values: [closed, open], initial: closed }
  never: { values: [false, true], initial: false }
effects:
  try: { set: { tried: true } }
  unfold: { set: { how: open } }
states:
  listing:
    on:
      DELETE: asking
      HOW: { target: listing, effect: [unfold] }
  asking:
    on:
      CONFIRM: deleting
      CANCEL: listing
      SKIP: listing
  deleting:
    invoke: { action: remove }
    on:
      DONE: deleted
      FAIL: { target: asking, effect: [try] }
  deleted: { type: final }
";

    const UI: &str =
        "  page: { type: page, role: main, in: [listing, asking, deleting, deleted], initialFocus: remove }
  title: { type: text, in: [listing, asking, deleting, deleted] }
  remove: { type: action, role: button, intent: destructive, in: [listing, asking], emits: DELETE }
  ask: { type: page, role: alertdialog, name: { labelledBy: askTitle }, in: [asking, deleting] }
  askTitle: { type: text, in: [asking, deleting] }
  yes: { type: action, role: button, intent: confirm, in: [asking], emits: CONFIRM }
  no: { type: action, role: button, intent: dismiss, in: [asking], emits: CANCEL }
  failed: { type: alert, in: [asking], when: tried }
  words: { type: text, in: [listing], when: \"how == 'open'\" }
edges:
  - { returnsFocus: [ask, remove] }
";

    const CATALOG: &str = r#"{ "Remove": "Remove", "RemoveName": "Remove {what}", "Take": "Take {what} away" }"#;

    /// `text` with each edit made, every one of which finds what it replaces once
    fn edited(text: &str, edits: &[(&str, &str)]) -> String {
        edits.iter().fold(text.to_string(), |t, (from, to)| {
            assert_eq!(t.matches(from).count(), 1, "{from} is there once");
            t.replace(from, to)
        })
    }

    fn graph(flow: &[(&str, &str)], ui: &[(&str, &str)]) -> Graph {
        let flow = edited(FLOW, flow);
        let head = "schema: delurio-graph/0\nkind: ui\nid: t\nflow: t\ncatalog: catalog/en.json\nsamples: { what: Notes }\nnodes:\n";
        let ui = format!("{head}{}", edited(UI, ui));
        let read = |file: &str| -> Result<String> {
            match file {
                "flow.yaml" => Ok(flow.clone()),
                "ui.yaml" => Ok(ui.clone()),
                "catalog/en.json" => Ok(CATALOG.to_string()),
                _ => Err(Error::graph(format!("no {file}"), None)),
            }
        };
        load_with("t", &read, &|file| matches!(file, "flow.yaml" | "ui.yaml" | "catalog/en.json"))
            .expect("the graph loads")
    }

    fn elements(found: &[UiProblem]) -> Vec<&str> {
        found.iter().map(|p| p.element.as_str()).collect()
    }

    /// the ways found, over the walk of every start and over the one `check` makes, which are the same
    fn unconfirmed(g: &Graph, reads: &dyn Fn(&str) -> bool) -> Vec<(String, Vec<String>)> {
        let m = Model::new(g.flow.clone());
        let every = check_destructive(g, &m, &Lazy::every(&m, &[]).expect("the flow is walked"), reads);
        let lazy = check_destructive(g, &m, &Lazy::walk(&m, &[]).expect("the flow is walked"), reads);
        assert_eq!(every, lazy);
        every.into_iter().map(|u| (u.state, u.way.events)).collect()
    }

    fn found(flow: &[(&str, &str)], ui: &[(&str, &str)]) -> Vec<(String, Vec<String>)> {
        unconfirmed(&graph(flow, ui), &|_| false)
    }

    fn way(events: &[&str]) -> Vec<(String, Vec<String>)> {
        vec![("deleting".to_string(), events.iter().map(|e| e.to_string()).collect())]
    }

    fn never_shown(flow: &[(&str, &str)], ui: &[(&str, &str)]) -> Vec<UiProblem> {
        let g = graph(flow, ui);
        let m = Model::new(g.flow.clone());
        let fold = screen_only(&g, &m, None);
        let folded = check_never_shown(&g, &m, &Lazy::walk(&m, &fold).expect("the flow is walked"), &fold);
        assert_eq!(folded, check_never_shown(&g, &m, &Lazy::every(&m, &[]).expect("the flow is walked"), &[]));
        folded
    }

    #[test]
    fn a_dialog_is_named_by_a_text_it_shows() {
        let names = |ui: &[(&str, &str)]| check_dialog_names(&graph(&[], ui));
        assert!(names(&[]).is_empty());
        assert_eq!(elements(&names(&[(" name: { labelledBy: askTitle },", "")])), ["nodes/ask/name"]);
        // a name of its own words is a name
        assert!(names(&[("{ labelledBy: askTitle }", "{ key: Remove }")]).is_empty());
        let not_shown =
            names(&[("askTitle: { type: text, in: [asking, deleting] }", "askTitle: { type: text, in: [asking] }")]);
        assert!(not_shown[0].message.contains("is not shown in deleting"), "{}", not_shown[0].message);
        let no_text = names(&[("{ labelledBy: askTitle }", "{ labelledBy: yes }")]);
        assert!(no_text[0].message.contains("is not a text node"), "{}", no_text[0].message);
    }

    #[test]
    fn a_control_has_a_text_or_a_name() {
        // the yes of the dialog, with these words, among nodes that all have some
        let yes = |words: &str| {
            let to = format!("intent: confirm,{words} in: [asking]");
            let g = graph(
                &[],
                &[
                    ("intent: destructive, in", "intent: destructive, text: { key: Remove }, in"),
                    ("intent: confirm, in: [asking]", to.as_str()),
                    ("intent: dismiss, in", "intent: dismiss, name: { labelledBy: askTitle }, in"),
                ],
            );
            elements(&check_control_names(&g)).into_iter().map(str::to_string).collect::<Vec<_>>()
        };
        assert_eq!(yes(""), ["nodes/yes/name"]);
        assert_eq!(yes(" text: { literal: ' ' },"), ["nodes/yes/name"]);
        assert_eq!(yes(" text: { key: Remove }, name: { literal: '' },"), ["nodes/yes/name"]);
        assert!(yes(" text: { key: Remove },").is_empty());
        assert!(yes(" name: { literal: Remove },").is_empty());
        // a field is held as an action is, and a text is not
        let field = graph(&[], &[("yes: { type: action, role: button", "yes: { type: field, role: textbox")]);
        let found = check_control_names(&field);
        assert_eq!(elements(&found), ["nodes/remove/name", "nodes/yes/name", "nodes/no/name"]);
        assert!(found[1].message.contains("the field yes"), "{}", found[1].message);
    }

    #[test]
    fn a_modal_dialog_that_closes_says_what_has_the_focus() {
        let focus = |ui: &[(&str, &str)]| check_focus_return(&graph(&[], ui), &[]);
        const EDGE: &str = "  - { returnsFocus: [ask, remove] }\n";
        assert!(focus(&[]).is_empty());
        // listing is held, and the exit deleted is not
        assert_eq!(elements(&focus(&[(EDGE, "  - { labelledBy: [ask, askTitle] }\n")])), ["nodes/ask/closes/listing"]);
        assert!(focus(&[(EDGE, "  - { returnsFocus: [ask, opener] }\n")]).is_empty());
        // the node it names is not shown there, and its whenGone is, or is not
        let gone = |to: &str| focus(&[(EDGE, &format!("  - {{ returnsFocus: [ask, yes], whenGone: {to} }}\n"))]);
        assert!(gone("title").is_empty());
        assert_eq!(gone("askTitle").len(), 1);
        // focus.<state> says it too, and a dialog that is not modal is not held
        assert!(focus(&[(EDGE, "  - { labelledBy: [ask, askTitle] }\nfocus: { listing: title }\n")]).is_empty());
        let beside = [
            (EDGE, "  - { labelledBy: [ask, askTitle] }\n"),
            ("role: alertdialog,", "role: alertdialog, modal: false,"),
        ];
        assert!(focus(&beside).is_empty());
    }

    #[test]
    fn a_wrong_returns_focus_is_told_once() {
        let g = graph(&[], &[("[ask, remove]", "[ask, yes]")]);
        let first = crate::ui_check::check_ui(&g, &mut |_| {});
        assert_eq!(elements(&first), ["edges/returnsFocus/ask"]);
        assert!(check_focus_return(&g, &first).is_empty());
    }

    #[test]
    fn a_destructive_action_runs_only_once_it_is_confirmed() {
        assert!(found(&[], &[]).is_empty());
        // straight to the step
        assert_eq!(found(&[("DELETE: asking", "DELETE: deleting")], &[]), way(&["DELETE"]));
        // by a second way out of the question, and by the answer no
        assert_eq!(found(&[("SKIP: listing", "SKIP: deleting")], &[]), way(&["DELETE", "SKIP"]));
        assert_eq!(found(&[("CANCEL: listing", "CANCEL: deleting")], &[]), way(&["DELETE", "CANCEL"]));
        // a node that does not confirm sends the same event as the one that does
        let other = "  other: { type: action, role: button, in: [asking], emits: CONFIRM }\nedges:";
        assert_eq!(found(&[], &[("edges:", other)]), way(&["DELETE", "CONFIRM"]));
        // Enter in a field sends what the button sends
        let field = "  field: { type: field, role: textbox, in: [asking], emits: CONFIRM }\nedges:";
        assert!(found(&[], &[("edges:", field)]).is_empty());
        // no way asks at all, as the answer is not marked
        assert_eq!(found(&[], &[("intent: confirm, ", "")]), way(&["DELETE", "CONFIRM"]));
        // a node that is not destructive is not held
        assert!(found(&[("DELETE: asking", "DELETE: deleting")], &[("intent: destructive, ", "")]).is_empty());
    }

    #[test]
    fn a_way_no_situation_takes_is_none() {
        let guarded = |guard: &str| {
            let to = format!("SKIP: {{ target: deleting, guard: {guard} }}");
            found(&[("SKIP: listing", &to)], &[])
        };
        assert!(guarded("never").is_empty());
        // only once a deletion failed, which the person had confirmed: a second press skips the question
        assert_eq!(guarded("tried"), way(&["DELETE", "CONFIRM", "FAIL", "CANCEL", "DELETE", "SKIP"]));
    }

    #[test]
    fn a_step_that_only_prepares_the_question_is_not_the_effect() {
        let prepared = [
            ("DELETE: asking", "DELETE: counting"),
            (
                "  deleted: {",
                "  counting:\n    invoke: { external: api }\n    on: { DONE: asking, FAIL: listing }\n  deleted: {",
            ),
        ];
        assert!(found(&prepared, &[]).is_empty());
        // where nothing asks after it, a step of the domain that only reads is no effect, and any other is
        let reads =
            [("DELETE: asking", "DELETE: deleting"), ("FAIL: { target: asking, effect: [try] }", "FAIL: listing")];
        let g = graph(&reads, &[]);
        assert!(unconfirmed(&g, &|a| a == "remove").is_empty());
        assert_eq!(unconfirmed(&g, &|_| false), way(&["DELETE"]));
    }

    #[test]
    fn another_question_of_the_page_is_not_this_ones() {
        // the preview fails back to the list, where Delete is gone and another action asks for its own preview
        let flow = [
            ("DELETE: asking", "DELETE: previewing\n      SAVE: previewing"),
            (
                "  deleted: {",
                "  previewing:\n    invoke: { external: api }\n    on:\n      DONE: asking\n      FAIL: { target: listing, effect: [try] }\n  deleted: {",
            ),
        ];
        let save = "  save: { type: action, role: button, intent: confirm, in: [listing], emits: SAVE }\nedges:";
        let ui = [("emits: DELETE", "when: not tried, emits: DELETE"), ("edges:", save)];
        assert!(found(&flow, &ui).is_empty());
    }

    #[test]
    fn every_node_is_shown_in_some_situation() {
        assert!(never_shown(&[], &[]).is_empty());
        assert_eq!(elements(&never_shown(&[], &[("when: tried", "when: tried and not tried")])), ["nodes/failed"]);
        assert_eq!(elements(&never_shown(&[], &[("when: tried", "when: never")])), ["nodes/failed"]);
        assert_eq!(
            elements(&never_shown(&[], &[("in: [asking], when: tried", "in: [asking], unless: [asking]")])),
            ["nodes/failed"]
        );
        // a state no situation reaches is told of itself, and not once for each of its nodes
        assert!(never_shown(&[("DELETE: asking", "DELETE: listing")], &[]).is_empty());
        // what a press that stays in its state opens is shown once it is pressed, and never where nothing opens it
        assert_eq!(elements(&never_shown(&[("effect: [unfold]", "effect: []")], &[])), ["nodes/words"]);
    }

    #[test]
    fn a_node_never_shown_says_why_and_is_not_shown() {
        let why = |when: &str| {
            never_shown(&[], &[("when: tried", &format!("when: {when}, neverShown: the flow does not follow it"))])
        };
        assert!(why("never").is_empty());
        let shown = why("tried");
        assert_eq!(elements(&shown), ["nodes/failed"]);
        assert_eq!(shown[0].path, ["nodes", "failed", "neverShown"]);
    }

    #[test]
    fn a_rule_that_says_what_it_holds_is_held() {
        let rules = |holds: &str| {
            format!("  - {{ returnsFocus: [ask, remove] }}\nrules: [ {{ id: r, rule: words{holds} }} ]\n")
        };
        let with = |holds: &str, ui: &[(&str, &str)]| {
            let rules = rules(holds);
            let mut edits = vec![("  - { returnsFocus: [ask, remove] }\n", rules.as_str())];
            edits.extend(ui);
            graph(&[], &edits)
        };
        // the page's initial focus is a destructive action
        assert_eq!(elements(&check_named_rules(&with(", holds: no-default-confirm", &[]))), ["rules/r/nodes/page"]);
        let title = [("initialFocus: remove", "initialFocus: title")];
        assert!(check_named_rules(&with(", holds: no-default-confirm", &title)).is_empty());
        // a rule in words alone is the reader's
        assert!(check_named_rules(&with("", &[])).is_empty());
        let named = |name: &str| {
            let to =
                format!("emits: DELETE, text: {{ key: Remove }}, name: {{ key: {name}, params: {{ what: what }} }}");
            let g = with(", holds: label-in-name", &[("emits: DELETE", &to)]);
            elements(&check_label_in_name(&g, "en")).into_iter().map(String::from).collect::<Vec<_>>()
        };
        assert!(named("RemoveName").is_empty());
        assert_eq!(named("Take"), ["rules/r/nodes/remove/en"]);
    }

    #[test]
    fn words_are_compared_as_they_are_said() {
        let holds = |name: &str, text: &str| plain_words(name).contains(&plain_words(text));
        assert!(holds("Delete the note…", "delete"));
        assert!(holds("Sign out everywhere", "Sign out"));
        // whole words, side by side
        assert!(!holds("Undelete the note", "Delete"));
        assert!(!holds("Take Ada out", "Take out"));
    }
}
