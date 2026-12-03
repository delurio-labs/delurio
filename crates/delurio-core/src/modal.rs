//! A modal dialog makes the rest of the page absent (SPEC.md §4, A modal dialog): in a situation that shows one, each
//! node outside it is read as absent, as if the state were not in its `in`. A dialog is modal unless it says
//! `modal: false`. A node is outside the modal dialogs when some situation the flow reaches shows it and shows no modal
//! dialog, as the page behind a dialog is shown before the dialog opens; a node shown only where a modal dialog is
//! shown is inside one, such as the dialog's own buttons, or a notice several dialogs share. Where two modal dialogs
//! are shown at once, neither makes the other's nodes absent, as the graph does not say which is on top.

use std::collections::HashMap;

use indexmap::IndexMap;

use crate::error::Result;
use crate::graph::{Graph, UiNode, is_modal, shown_in};
use crate::lazy::Lazy;
use crate::model::{Exploration, Model};
use crate::screen_only::{reads_of, screen_only};

/// a node's `when` made ready over the context, or None when it has none
type Test<'a> = Option<Box<dyn Fn(&str, &[u16]) -> Result<bool> + 'a>>;

/// what a state shows by its nodes' `in` and `unless`: the modal dialogs, and the other nodes still to be found
/// outside them; None for a state that shows a modal dialog in every situation (one with no `when`)
type Showing = Option<(Vec<usize>, Vec<usize>)>;

/// A flow's modal dialogs, and the nodes that some situation shows with none of them shown: those a modal dialog makes
/// absent wherever it is shown.
pub struct Modal<'a> {
    nodes: Vec<(&'a str, UiNode<'a>, Test<'a>)>,
    /// the places of the modal dialogs in `nodes`
    modals: Vec<usize>,
    /// for each node, whether a situation the flow reaches shows it and shows no modal dialog
    outside: Vec<bool>,
    /// each node's place in `nodes`
    at: HashMap<&'a str, usize>,
}

impl<'a> Modal<'a> {
    /// The modal dialogs of a graph, and the nodes outside them, from the situations of its exploration. A `when` that
    /// throws in a situation shows nothing there.
    pub fn new(g: &'a Graph, m: &'a Model, ex: &Exploration) -> Modal<'a> {
        let nodes: Vec<(&'a str, UiNode<'a>, Test<'a>)> = g
            .ui()
            .nodes()
            .map(|(id, n)| {
                let test: Test<'a> = n.when().and_then(|w| m.tester(w).ok()).map(|t| Box::new(t) as _);
                (id, n, test)
            })
            .collect();
        let modals: Vec<usize> = (0..nodes.len()).filter(|&k| is_modal(Some(nodes[k].1))).collect();
        let at = nodes.iter().enumerate().map(|(k, (id, _, _))| (*id, k)).collect();
        let mut modal = Modal { outside: vec![false; nodes.len()], nodes, modals, at };
        if modal.modals.is_empty() {
            return modal;
        }
        // for each state, once: the modal dialogs its `in` and `unless` show, and the other nodes they show; a state
        // that shows a modal dialog with no `when` shows one in every situation, and is passed over
        let mut by_state: Vec<Option<Showing>> = Vec::new();
        let mut ctx = Vec::new();
        for i in 0..ex.len() {
            let at = ex.state_at(i) as usize;
            if by_state.len() <= at {
                by_state.resize(at + 1, None);
            }
            let state = ex.state(i);
            let here = by_state[at].get_or_insert_with(|| {
                let dialogs: Vec<usize> =
                    modal.modals.iter().copied().filter(|&k| shown_in(modal.nodes[k].1, state)).collect();
                if dialogs.iter().any(|&k| modal.nodes[k].2.is_none()) {
                    return None;
                }
                let others: Vec<usize> = (0..modal.nodes.len())
                    .filter(|k| !modal.modals.contains(k) && shown_in(modal.nodes[*k].1, state))
                    .collect();
                Some((dialogs, others))
            });
            let Some((dialogs, others)) = here else { continue };
            others.retain(|&k| !modal.outside[k]);
            if others.is_empty() {
                continue;
            }
            ex.ctx_into(i, &mut ctx);
            if dialogs.iter().any(|&k| modal.shown(k, state, &ctx)) {
                continue;
            }
            others.retain(|&k| {
                let shown = modal.shown(k, state, &ctx);
                if shown {
                    modal.outside[k] = true;
                }
                !shown
            });
        }
        modal
    }

    /// `Modal::new` over the walk `check` makes (`crate::lazy`): over every situation each of its pairs stands for, as
    /// far as the nodes' `when` read them
    pub fn of_walk(g: &'a Graph, m: &'a Model, lz: &Lazy) -> Modal<'a> {
        if !lz.is_lazy() {
            return Modal::new(g, m, &lz.ex);
        }
        let mut modal = Modal::new(g, m, &Exploration::default());
        if modal.modals.is_empty() {
            return modal;
        }
        let ex = &lz.ex;
        let mut by_state: Vec<Option<Showing>> = Vec::new();
        let mut ctx = Vec::new();
        for i in 0..ex.len() {
            let at = ex.state_at(i) as usize;
            if by_state.len() <= at {
                by_state.resize(at + 1, None);
            }
            let state = ex.state(i);
            let here = by_state[at].get_or_insert_with(|| {
                let dialogs: Vec<usize> =
                    modal.modals.iter().copied().filter(|&k| shown_in(modal.nodes[k].1, state)).collect();
                if dialogs.iter().any(|&k| modal.nodes[k].2.is_none()) {
                    return None;
                }
                let others: Vec<usize> = (0..modal.nodes.len())
                    .filter(|k| !modal.modals.contains(k) && shown_in(modal.nodes[*k].1, state))
                    .collect();
                Some((dialogs, others))
            });
            let Some((dialogs, others)) = here else { continue };
            others.retain(|&k| !modal.outside[k]);
            if others.is_empty() {
                continue;
            }
            ex.ctx_into(i, &mut ctx);
            // the nodes some situation of the pair shows with no modal dialog shown
            let mut found: Vec<usize> = Vec::new();
            let m_ref = &modal;
            lz.each(
                m,
                i,
                &ctx,
                &mut |state, c| {
                    if dialogs.iter().any(|&k| m_ref.shown(k, state, c)) {
                        return Vec::new();
                    }
                    others.iter().copied().filter(|&k| m_ref.shown(k, state, c)).collect::<Vec<usize>>()
                },
                &mut |_, _, shown| {
                    found.extend(shown);
                    true
                },
            );
            for k in found {
                modal.outside[k] = true;
            }
        }
        modal
    }

    /// The modal dialogs of a graph and the nodes outside them over every situation the flow reaches, found as `check`
    /// walks the flow: once for the variables only its screens read (`screen_only`, SPEC.md §2), and, for a node not
    /// found outside whose `when` reads one of them, again with those it reads kept apart, so that a node that only
    /// some value of them shows with no modal dialog shown is found outside too. The same as `Modal::new` over every
    /// situation (`explore`), which the tests hold, at the cost of the walk `check` makes.
    pub fn of_flow(g: &'a Graph, m: &'a Model) -> Result<Modal<'a>> {
        let fold = screen_only(g, m, None);
        let ex = Lazy::walk(m, &fold)?;
        let mut modal = Modal::of_walk(g, m, &ex);
        if modal.modals.is_empty() || fold.is_empty() {
            return Ok(modal);
        }
        // the nodes not found outside whose `when` reads a folded variable, by the folded variables they read
        let mut by_reads: IndexMap<Vec<usize>, Vec<usize>> = IndexMap::new();
        for (k, (_, n, _)) in modal.nodes.iter().enumerate() {
            if modal.modals.contains(&k) || modal.outside[k] {
                continue;
            }
            let Some(when) = n.when() else { continue };
            let read: Vec<usize> =
                reads_of(g.flow(), m, when).unwrap_or_default().into_iter().filter(|i| fold.contains(i)).collect();
            if !read.is_empty() {
                by_reads.entry(read).or_default().push(k);
            }
        }
        for (read, ks) in by_reads {
            let kept: Vec<usize> = fold.iter().copied().filter(|i| !read.contains(i)).collect();
            let apart = Lazy::walk(m, &kept)?;
            let other = Modal::of_walk(g, m, &apart);
            for k in ks {
                modal.outside[k] |= other.outside[k];
            }
        }
        Ok(modal)
    }

    /// the modal dialogs, in the order of ui.yaml
    pub fn dialogs(&self) -> Vec<&'a str> {
        self.modals.iter().map(|&k| self.nodes[k].0).collect()
    }

    /// the nodes outside the modal dialogs, in the order of ui.yaml: each that some situation shows with no modal
    /// dialog shown
    pub fn outside_nodes(&self) -> Vec<&'a str> {
        (0..self.nodes.len()).filter(|&k| self.outside[k]).map(|k| self.nodes[k].0).collect()
    }

    /// whether the node at `k` is shown in a situation: its state is in its `in` and not in its `unless`, and its
    /// `when` holds there
    fn shown(&self, k: usize, state: &str, ctx: &[u16]) -> bool {
        let (_, n, test) = &self.nodes[k];
        shown_in(*n, state) && test.as_ref().is_none_or(|t| t(state, ctx).unwrap_or(false))
    }

    /// the first modal dialog, in the order of ui.yaml, that a situation shows
    pub fn shown_modal(&self, state: &str, ctx: &[u16]) -> Option<&'a str> {
        self.modals.iter().find(|&&k| self.shown(k, state, ctx)).map(|&k| self.nodes[k].0)
    }

    /// The modal dialog that makes a node absent in a situation: one the situation shows, while the node is outside
    /// the modal dialogs (SPEC.md §4). None when no modal dialog is shown there, or the node is inside one.
    pub fn behind(&self, node: &str, state: &str, ctx: &[u16]) -> Option<&'a str> {
        if self.modals.is_empty() {
            return None;
        }
        let &k = self.at.get(node)?;
        if !self.outside[k] {
            return None;
        }
        self.shown_modal(state, ctx)
    }

    /// whether a node is outside the modal dialogs: some situation the flow reaches shows it and shows none of them
    pub fn is_outside(&self, node: &str) -> bool {
        self.at.get(node).is_some_and(|&k| self.outside[k])
    }

    /// whether a graph has a modal dialog at all
    pub fn any(&self) -> bool {
        !self.modals.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::graph::load_with;
    use crate::js::Value;
    use crate::model::{Scalar, explore};

    // A list of videos: its page, and a drawer that opens over it for one slot, drawn by the context (detail), with a
    // confirmation dialog of its own while a video is made (making); a notice the drawer and the dialog share; and a
    // guide's box that is not modal.
    const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: t
initial: listing
context:
  detail: { values: [closed, open], initial: closed }
effects:
  open: { set: { detail: open } }
  close: { set: { detail: closed } }
states:
  listing:
    on:
      OPEN: { target: listing, effect: [open] }
      CLOSE: { target: listing, effect: [close] }
      MAKE: making
      GUIDE: guided
  making:
    on:
      CONFIRM: listing
      KEEP: listing
  guided:
    on:
      DONE: listing
";

    const UI: &str = "schema: delurio-graph/0
kind: ui
id: t
flow: t
catalog: catalog/en.json
nodes:
  page: { type: page, role: main, in: [listing, making, guided] }
  title: { type: text, role: heading, in: [listing, making, guided] }
  open: { type: action, role: button, in: [listing, making, guided], emits: OPEN }
  drawer: { type: page, role: dialog, in: [listing, making], when: \"detail == 'open'\" }
  make: { type: action, role: button, in: [listing, making], when: \"detail == 'open'\", emits: MAKE }
  shared: { type: status, role: status, in: [listing, making], when: \"detail == 'open'\" }
  confirm: { type: page, role: alertdialog, in: [making] }
  yes: { type: action, role: button, in: [making], emits: CONFIRM }
  box: { type: page, role: dialog, in: [guided], modal: false }
  done: { type: action, role: button, in: [guided], emits: DONE }
";

    fn graph(ui: &str) -> Graph {
        let ui = ui.to_string();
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

    #[test]
    fn a_modal_dialog_makes_the_nodes_outside_it_absent() {
        let g = graph(UI);
        let m = Model::new(g.flow.clone());
        let ex = explore(&m, None, None).expect("the flow explores");
        let modal = Modal::new(&g, &m, &ex);
        assert!(modal.any());
        let open = m.encode(&[Scalar::of(&Value::from("open"))]).expect("encoded");
        let closed = m.encode(&[Scalar::of(&Value::from("closed"))]).expect("encoded");
        // the drawer closed: the page is all there is
        assert_eq!(modal.behind("title", "listing", &closed), None);
        // the drawer open, drawn by the context: the page behind it is absent, and its own nodes are there
        assert_eq!(modal.behind("title", "listing", &open), Some("drawer"));
        assert_eq!(modal.behind("open", "listing", &open), Some("drawer"));
        assert_eq!(modal.behind("make", "listing", &open), None);
        assert_eq!(modal.behind("drawer", "listing", &open), None);
        // the dialog over the drawer: the page is absent; the drawer, the notice it shares and the dialog's own
        // nodes are shown only where a modal dialog is, so neither makes the other's absent
        assert_eq!(modal.behind("title", "making", &open), Some("drawer"));
        assert_eq!(modal.behind("shared", "making", &open), None);
        assert_eq!(modal.behind("yes", "making", &open), None);
        assert_eq!(modal.behind("title", "making", &closed), Some("confirm"));
        // a dialog that says modal: false leaves the page as it is
        assert_eq!(modal.behind("title", "guided", &closed), None);
        assert_eq!(modal.behind("done", "guided", &closed), None);
        // no modal dialog at all
        let plain = graph(
            &UI.replace("role: dialog, in: [listing, making]", "role: dialog, modal: false, in: [listing, making]")
                .replace("role: alertdialog, in: [making]", "role: alertdialog, modal: false, in: [making]"),
        );
        let modal = Modal::new(&plain, &m, &ex);
        assert!(!modal.any());
        assert_eq!(modal.behind("title", "listing", &open), None);
    }
}
