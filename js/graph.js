// A graph as `load` reads it from its folder: flow.yaml, ui.yaml and the catalog ui.yaml names (SPEC.md §2-§4), and
// the readers of its parts. The checker is the Rust one (crates/delurio-core/src/graph.rs), run in the addon.
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { GraphError, Trap, call, encode, json, native, nativeExploration, nativeGraph, nativeModel, nativeValue, placed, rememberGraph, warnings } from './internal.js';

export { GraphError, placed };

const constants = JSON.parse(native.graphConstants());

// in a returnsFocus, the node that was pressed to open the dialog (SPEC.md §4)
export const OPENER = constants.OPENER;

// the roles whose node may say whether it is `checked`
export const CHECKABLE = constants.CHECKABLE;

export const isDialog = (n) => native.isDialogNode(n === undefined ? undefined : JSON.stringify(n));

// the place of a transition in flow.yaml: `on.<event>`, the item of a list of alternatives, or an item of `always`
export function transitionPath(state, st, event, i) {
  return native.transitionPathOf(String(state), json(st ?? {}), event === null || event === undefined ? undefined : String(event), i);
}

// 'silentRedirect' -> 'Silent redirect'; used only when the graph gives no title
export function humanize(id) {
  return native.humanize(String(id));
}

export function titleOf(flow, state) {
  return native.titleOfState(nativeValue(flow), String(state));
}

// a node is shown in a state when the state is in its `in` and not in its `unless`
export function shownIn(n, state) {
  return native.shownInState(json(n ?? {}), String(state));
}

// The node that has focus once the flow has moved from the state `from` (null when it starts) into another state `to`
// (SPEC.md §4, Focus). `ui` is read as it is at the call.
// the sensitivities a field may have (SPEC.md §5), which a binding's `mask` names
const SENSITIVITIES = ['credential', 'personal', 'internal'];

// the nodes a recording masks: each node that holds a field of the flow's domain whose sensitivity `mask` names, the
// binding's (SPEC.md §4, §7): `credential` unless it says, and nothing for []. In the order of the ui's nodes; none
// when the domain is not found beside the graph.
export function maskedNodes(g, mask = ['credential']) {
  if (!Array.isArray(mask)) throw new TypeError('maskedNodes: mask is a list of sensitivities');
  for (const s of mask)
    if (!SENSITIVITIES.includes(s))
      throw new TypeError(`maskedNodes: ${String(s)} is not a sensitivity (${SENSITIVITIES.join(', ')})`);
  return native.maskedNodesOf(nativeGraph(g), [...mask]);
}

// What a catalog key's message shows with the values a walk has (SPEC.md §4, Catalog), for a replay to expect of a node's
// words and name: a string where every argument it shows has a value, else a RegExp that each form it may take matches
// (a plural or a select whose value is not given, any of its cases; a number not given, a plural's or a `number`
// argument's, any number; any other value not given, any text); null where
// the catalog has no such message. `values` maps an argument's name to its value; `locale`, the catalog's language,
// whose plural rules it reads, is `g.locale`, else the name of the catalog's file.
export function catalogWords(g, key, values = {}, locale = undefined) {
  if (values === null || typeof values !== 'object' || Array.isArray(values)) throw new TypeError('catalogWords: values is a map of names to values');
  const out = JSON.parse(native.catalogWordsOf(nativeGraph(g), String(key), json(values), locale === undefined || locale === null ? undefined : String(locale)));
  if (out === null) return null;
  return out.text !== undefined ? out.text : new RegExp(out.pattern);
}

// A scenario's `then` (SPEC.md §7), as a replay reads it: the entry for the time a walk applies `effect` after it has
// applied it `before` times (a list's next entry, none once it has run out, or the one entry that holds every time), or
// null; every entry it gives the effect; and what it names that the graph's flow does not have, each as { path, message }.
export function thenEntry(then, effect, before) {
  if (!Number.isInteger(before) || before < 0) throw new TypeError('thenEntry: before is how many times the effect was applied before');
  return JSON.parse(native.thenEntryOf(then === undefined || then === null ? undefined : json(then), String(effect), before));
}

export function thenEntries(then, effect) {
  return JSON.parse(native.thenEntriesOf(then === undefined || then === null ? undefined : json(then), String(effect)));
}

export function thenProblems(g, then) {
  return JSON.parse(native.thenProblemsOf(nativeGraph(g), json(then ?? null)));
}

// a dialog that makes the rest of the page absent while it is shown: every dialog but one that says `modal: false`
export const isModal = (n) => native.isModalNode(n === undefined ? undefined : JSON.stringify(n));

// The modal dialogs of a graph and the nodes outside them (SPEC.md §4, A modal dialog): `dialogs`, in the order of
// ui.yaml, and `outside`, each node that some situation shows with no modal dialog shown. Read over the situations of
// `ex`, an exploration of `m` that explore() gave, where it is given; else over every situation the flow reaches, as
// `check` reads it.
export function modalDialogs(g, m, ex) {
  const nx = ex === undefined || ex === null ? undefined : nativeExploration(ex);
  return JSON.parse(call(null, () => native.modalDialogsOf(nativeGraph(g), nativeModel(m), nx)));
}

// The modal dialog a situation shows, the first in ui.yaml, and the nodes it makes absent there: those of
// `modal.outside` (modalDialogs) that the state shows by their `in` and `unless`, read as if the state were not in
// their `in`. Null where the situation shows no modal dialog.
export function modalAbsent(g, m, modal, state, ctx) {
  const outside = [...(modal?.outside ?? [])].map(String);
  return JSON.parse(call(null, () => native.modalAbsentOf(nativeGraph(g), nativeModel(m), outside, String(state), encode(m, ctx))));
}

export function focusAfter(ui, from, to, pressed, gone, absent) {
  const nodes = (list, name) => {
    if (list === undefined || list === null) return undefined;
    if (!Array.isArray(list)) throw new TypeError(`focusAfter: ${name} is a list of nodes`);
    return list.map(String);
  };
  const [left, before] = [nodes(gone, 'gone'), nodes(absent, 'absent')];
  return JSON.parse(native.focusAfterStep(json(ui), from ?? undefined, String(to), pressed ?? undefined, left, before));
}

export function alternatives(spec) {
  if (spec === undefined) return [undefined];
  return JSON.parse(native.alternativesOf(json(spec)));
}

// `read` and `exists` take a path relative to `dir`; the revision diff passes ones that read a git revision instead of the disk
export function load(dir, read = (file) => readFileSync(join(dir, file), 'utf8'), exists = (file) => existsSync(join(dir, file))) {
  const t = new Trap();
  try {
    const n = call(t, () => native.load(String(dir), t.reader(read), t.exister(exists)));
    return rememberGraph(JSON.parse(n.json()), n);
  } finally {
    warnings();
  }
}

