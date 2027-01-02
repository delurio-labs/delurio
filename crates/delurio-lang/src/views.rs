//! What the graph and design views draw (the desktop editor's plan, §5.3 "The views", §6, §7.1), asked of the server
//! that judges the folder so that a view draws what the pinned version reads: `delurio/model`, the flow at the caret
//! as its states and transitions, each with its place in flow.yaml, and `delurio/screens`, its screens, each state that
//! shows a node with its wireframe and what each node must expose (delurio-core's `wireframe::screens`, as the flow's
//! page draws them; kit screens come with G3).
//!
//! Each answer says the version of its shape (`MODEL_VERSION`), and the server says it at `initialize`: an app draws
//! the versions it knows, and says the desktop needs updating for the others (F(desktop.local.edit) `modelFits`).
//!
//! The flow at the caret is the one of the file's folder (flow.yaml, ui.yaml, its catalog, needs.yaml, tutorial.yaml,
//! a binding beside it), or the one a binding binds wherever it is. Its state at the caret is the state named there,
//! or in flow.yaml the state whose block holds the caret: the graph view selects it, the design view shows its screen.

use std::ops::Range as Span;

use serde::Serialize;

use delurio_core::graph::{self, Flow, alternatives};
use delurio_core::nodepath;
use delurio_core::schemas::{SchemaKind, schema_kind_of};
use delurio_core::wireframe::{self, Screen};

use crate::find::Location;
use crate::index::{Index, Kind, Role, Scope};
use crate::t0::T0;
use crate::workspace::{Snapshot, key};

/// the version of the shapes `delurio/model` and `delurio/screens` answer with: raised when a field changes its
/// meaning or goes, not when one is added
pub const MODEL_VERSION: u32 = 1;

/// a flow as the graph view draws it
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FlowModel {
    pub version: u32,
    pub id: Option<String>,
    pub title: Option<String>,
    /// its flow.yaml
    pub file: String,
    pub initial: Option<String>,
    /// in the order flow.yaml gives them
    pub states: Vec<StateModel>,
    /// each state's, in the order of its `on` and then its `always`; a list of alternatives one each
    pub transitions: Vec<TransitionModel>,
    /// the state at the caret
    pub at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StateModel {
    pub id: String,
    /// its `title`, else its id in words (`graph::title_of`)
    pub title: String,
    pub by: Option<String>,
    pub description: Option<String>,
    /// `type: final`: the flow ends here
    pub ends: bool,
    pub goal: bool,
    /// what it invokes: `action <name>` or `flow <id>`
    pub invokes: Option<String>,
    /// its key in flow.yaml
    pub place: Option<Location>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TransitionModel {
    pub from: String,
    /// None for one of `always`
    pub event: Option<String>,
    pub target: Option<String>,
    pub guard: Option<String>,
    pub effects: Vec<String>,
    pub say: Option<String>,
    /// its event's key in the state's `on`; for one of `always`, the state's key
    pub place: Option<Location>,
}

/// the screens of a flow as the design view shows them
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Screens {
    pub version: u32,
    pub id: Option<String>,
    /// the folder's flow.yaml
    pub file: String,
    /// each state that shows a node, in the order of the flow's states
    pub screens: Vec<Screen>,
    /// the state at the caret
    pub at: Option<String>,
    /// what a screen could not draw as the graph says (a catalog key missing, a sample value missing), in the order
    /// they were met
    pub warnings: Vec<String>,
}

/// the flow at a byte offset of a file (`delurio/model`); why not when the file is of no flow, or its flow.yaml is no
/// YAML
pub fn model(
    index: &Index,
    t0: &mut T0,
    snap: &Snapshot,
    path: &str,
    offset: Option<usize>,
) -> Result<FlowModel, String> {
    let path = key(path);
    let dir = flow_folder(index, snap, &path)?;
    let file = nodepath::join2(&dir, "flow.yaml");
    let value = t0.value(snap, &file).ok_or_else(|| format!("{file} is no YAML"))?;
    let flow = Flow(&value);
    let keys = State::keys(index, &file);
    let mut states = Vec::new();
    let mut transitions = Vec::new();
    for (id, st) in flow.states() {
        let place = keys.iter().find(|k| k.name == id).map(|k| Location { path: file.clone(), bytes: k.bytes.clone() });
        let invokes = st.invoke().and_then(|i| {
            i.get_str("action")
                .map(|a| format!("action {a}"))
                .or_else(|| i.get_str("flow").map(|f| format!("flow {f}")))
        });
        states.push(StateModel {
            id: id.to_string(),
            title: graph::title_of(flow, id),
            by: st.by().map(str::to_string),
            description: st.description().map(str::to_string),
            ends: st.is_final(),
            goal: st.goal(),
            invokes,
            place: place.clone(),
        });
        let events = keys.iter().find(|k| k.name == id).map_or(&[][..], |k| &k.events[..]);
        for (event, spec) in st.on() {
            let at =
                events.iter().find(|(e, _)| e == event).map(|(_, b)| Location { path: file.clone(), bytes: b.clone() });
            for t in alternatives(spec) {
                transitions.push(TransitionModel {
                    from: id.to_string(),
                    event: Some(event.to_string()),
                    target: t.target().map(str::to_string),
                    guard: t.guard().map(str::to_string),
                    effects: t.effect().into_iter().map(str::to_string).collect(),
                    say: t.say().map(str::to_string),
                    place: at.clone(),
                });
            }
        }
        for t in st.always() {
            transitions.push(TransitionModel {
                from: id.to_string(),
                event: None,
                target: t.target().map(str::to_string),
                guard: t.guard().map(str::to_string),
                effects: t.effect().into_iter().map(str::to_string).collect(),
                say: t.say().map(str::to_string),
                place: place.clone(),
            });
        }
    }
    Ok(FlowModel {
        version: MODEL_VERSION,
        id: flow.id().map(str::to_string),
        title: flow.title().map(str::to_string),
        at: offset.and_then(|o| state_at(index, snap, &dir, &path, o)),
        file,
        initial: flow.initial().map(str::to_string),
        states,
        transitions,
    })
}

/// the screens of the flow at a byte offset of a file (`delurio/screens`); why not when the file is of no flow, or
/// the flow does not load (its load error's first line, as `delurio check` says it)
pub fn screens(index: &Index, snap: &Snapshot, path: &str, offset: Option<usize>) -> Result<Screens, String> {
    let path = key(path);
    let dir = flow_folder(index, snap, &path)?;
    let g = snap.reading(|| graph::load(&dir)).map_err(|e| e.first_line().to_string())?;
    let mut warnings = Vec::new();
    let screens = wireframe::screens(&g, None, &mut |w: &str| warnings.push(w.to_string()));
    Ok(Screens {
        version: MODEL_VERSION,
        id: g.flow().id().map(str::to_string),
        file: nodepath::join2(&dir, "flow.yaml"),
        screens,
        at: offset.and_then(|o| state_at(index, snap, &dir, &path, o)),
        warnings,
    })
}

/// the folder of the flow a file is of: its own (a catalog's, the folder above catalog/), or the folder of the flow a
/// binding binds; it must hold a flow.yaml
fn flow_folder(index: &Index, snap: &Snapshot, path: &str) -> Result<String, String> {
    // a flow names others too, as those its transitions start, and is of none of them
    let is_binding = schema_kind_of(path) == Some(SchemaKind::Binding);
    let bound = match index.home(&Scope::Bound(path.into()), Kind::State) {
        Scope::Folder(dir) if is_binding => Some(dir.to_string()),
        _ => None,
    };
    let dir = nodepath::dirname(path);
    let candidates =
        [bound, Some(dir.clone()), (nodepath::basename(&dir) == "catalog").then(|| nodepath::dirname(&dir))];
    candidates
        .into_iter()
        .flatten()
        .find(|d| snap.text(&nodepath::join2(d, "flow.yaml")).is_some())
        .ok_or_else(|| format!("{path} is of no flow: no flow.yaml beside it, and it binds none"))
}

/// a state's key in flow.yaml and the keys of its `on`, from the index
struct State {
    name: String,
    bytes: Span<usize>,
    events: Vec<(String, Span<usize>)>,
}

impl State {
    /// flow.yaml's state keys in the order of the text, each with the event keys after it and before the next
    fn keys(index: &Index, file: &str) -> Vec<State> {
        let mut defs: Vec<_> = index
            .file(file)
            .iter()
            .filter(|s| s.role == Role::Definition && matches!(s.kind, Kind::State | Kind::Event))
            .collect();
        defs.sort_by_key(|s| s.bytes.start);
        let mut out: Vec<State> = Vec::new();
        for s in defs {
            match (s.kind, out.last_mut()) {
                (Kind::State, _) => {
                    out.push(State { name: s.name.to_string(), bytes: s.bytes.clone(), events: Vec::new() })
                }
                (_, Some(last)) => last.events.push((s.name.to_string(), s.bytes.clone())),
                _ => {}
            }
        }
        out
    }
}

/// the state at a byte offset of a file of the flow in `dir`: the state named there; in flow.yaml, else the state
/// whose block holds it (from its key to the next state's, while no line in between goes back to the file's top level)
fn state_at(index: &Index, snap: &Snapshot, dir: &str, path: &str, offset: usize) -> Option<String> {
    if let Some(s) = index.at(path, offset)
        && s.kind == Kind::State
        && index.home(&s.scope, s.kind) == Scope::Folder(dir.into())
    {
        return Some(s.name.to_string());
    }
    let file = nodepath::join2(dir, "flow.yaml");
    if path != file {
        return None;
    }
    let text = snap.text(&file)?;
    let block = State::keys(index, &file).into_iter().rev().find(|k| k.bytes.start <= offset)?;
    let between = text.get(block.bytes.end..offset)?;
    let left = between.split('\n').skip(1).any(|l| l.starts_with(|c: char| !c.is_whitespace() && c != '#'));
    (!left).then_some(block.name)
}
