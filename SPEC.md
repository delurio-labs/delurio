# delurio-graph/0

This is the format of a delurio graph, as the tools in this repository read it today. Everything in it is version 0: the format settles as delurio's own graphs and its first users (qauth among them) are written in it. A part that is still open says so and names the issue that tracks it. Nothing here is a proposal kept apart from the rest; what is written is what v0 is.

The tool behaviour behind each part (the page, the video, replay, anchors, kits, the revision diff) is described in `tools/graph-viz/README.md`. This file says what the files mean.

Where a standard already covers a part, the format uses it: JSON Schema and OpenAPI for the data and the API, WAI-ARIA for screens, ICU MessageFormat and BCP 47 for words, design tokens for kits, WebVTT for captions, SARIF for findings. What delurio adds is what ties them together: one graph whose flows, screens, pages and API are checked against each other, replayed on the real app and turned into tutorials. §12 lists every standard and what it is used for.

## 1. A graph and its files

A graph is a directory of YAML files. Every file starts with the same three keys:

```yaml
schema: delurio-graph/0
kind: flow            # flow | ui | domain | nav | binding | tutorial | kit | needs | gaps | claims
id: learning.enrollment
```

| Kind | File | What it says |
|---|---|---|
| `flow` | `flow.yaml` | the behaviour: states, events, transitions, a finite context, and guarantees the checker proves |
| `ui` | `ui.yaml` | what each state shows: the nodes of the screen, their roles, names, texts and the events they send |
| catalog | `catalog/<locale>.json` | the words of the UI, one file per locale |
| `domain` | `domain.yaml`, and any other file of the domain's directory (§5) | the data and the API: entities, actions, refusals, policies, invariants |
| `nav` | `nav.yaml` | the pages of an app, the ways between them, and who may open them |
| `binding` | `binding.yaml`, `binding.<variant>.yaml`, `<name>.binding.yaml` | how a flow maps onto a running app, for replay and recording |
| `tutorial` | `tutorial.yaml` | an end-user video written against a flow |
| `kit` | `kit.yaml` | how the UI components look in one product |
| `needs` | `needs.yaml` | what must exist for a flow's users, each need with the evidence that it does or why it does not yet (§13) |
| `gaps` | `needs.gaps.yaml` | every need of a product's flows that is missing (§13) |
| `claims` | `claims.yaml` | which flow covers each API operation and page of a product, or why none does (§15) |
| (generated) | `anchors.lock.yaml`, `viz/`, `video/`; a domain's `entities.generated.yaml` and `schemas.generated.yaml` (§5) | written by the tools; never by hand |
| `domain-extract` | `domain.extract.yaml`, in a domain's directory | which modules of the code `delurio extract` writes a part of the domain from (§5, Generated from the code); no part of the domain itself |
| (settings) | `delurio.yaml`, at the repository's root | the release its graphs are held to and how they are checked; not a graph (§14) |

A flow directory holds `flow.yaml`; a flow with screens also holds `ui.yaml` and the catalog that `ui.yaml` names. It may hold `domain.yaml`, `binding.yaml`, `tutorial.yaml` and `needs.yaml`; a product's `needs.gaps.yaml` sits at the root of its graphs (§13). A domain shared by several flows sits in its own directory and each flow names it by id (`domain: learning.api`). A directory holds one domain and a domain sits in one directory, in `domain.yaml` or split across several files (§5). A navigation graph is a directory with `nav.yaml` and its catalog.

A graph file is YAML 1.2 without anchors (`&name`), aliases (`*name`), tags (`!name`) or keys that are lists or maps: a value is written where it is used, and a key is a string. No graph needs them, and a YAML reader can take minutes over a small file that uses them, so a file with one cannot be loaded ("unsupported YAML", at its line). `@delurio/cli/yaml` reads a file this way. A tool that writes or reads graph files with a YAML 1.1 library, such as PyYAML, reads a bare `on`, `off`, `yes` or `no` (in any case: `On`, `NO`) as `true` or `false`, where YAML 1.2 reads a string: a state or a value so named is quoted (`"off"`), or the tool uses a YAML 1.2 reader such as ruamel.yaml.

A flow with no screen (an HTTP endpoint, a webhook, an MCP tool, a CI job) has no `ui.yaml`: it loads and is checked without one, and its page draws no screens. What such a step answers the outside world is written on its state as `response` (§2).

### Common keys

| Key | Meaning |
|---|---|
| `title`, `summary` | the graph in plain words, for people |
| `status` | `proposed`: written before or apart from the code, nobody has approved it. `captured`: read from existing code (capture mode, every element carries `source:`, §9). `approved`: the owner reviewed and accepted it. A graph gives it once, a domain in one of its files; an entity or an action written before its code, inside a captured domain, says `planned` (§5), and a planned state of a captured flow is a missing need's (§13) |
| `source` | on any element: `<repo-relative path>:<line>` or a bare `<path>`, the code that makes the element true. See §9 |

### Text

The graph is written in one language, given by the project. Titles, `say` sentences, descriptions and assertion sentences are in that language. Every word a user of the product sees lives in a catalog, one file per locale; the graph refers to it by key. Identifiers (states, events, guards, effects, nodes, catalog keys) are English camelCase; events are UPPER_SNAKE. An exit (a final state) may instead be named after what the outside world is told, in snake_case, followed by its cause when several exits tell the same thing: `signed_out`, `invalid_token.dpop_bound`, `invalid_token.expired`. A protocol's errors are snake_case, so its exits read as its errors do.

## 2. Flow (`kind: flow`)

```yaml
schema: delurio-graph/0
kind: flow
id: qauth.authorize
status: proposed
domain: qauth.authorize     # the domain this flow's `invoke`s and refusals come from
ui: qauth.authorize         # the UI graph of its screens
title: Authorize and ask for consent
summary: >-
  ...
scope: { shows: ..., world: open, outOfView: [..] }
claims: { <source>: ["POST /oauth/token"] }   # the operations and pages of the product it covers (§15)
decisions: { D1: { question: ..., recommend: ..., affects: [state, ..] } }
context: { name: { values: [..], initial: any | <value>, say: { <value>: <words> } } }
guards: { name: "<expression>" }
effects: { name: { set: { var: value }, havoc: [var] } }
failures: { <invoking state>: { from: <action>, <class>: [<refusal code>, ..] } }
main: { given: { var: value }, events: [EVENT, ..] }
initial: <state>
states: { <state>: { .. } }
assertions: [ { id, never: "<expression>", say, source } ]
```

A flow is a statechart, and its meaning is a subset of SCXML's (W3C Recommendation, 2015). A transition in `on` is an SCXML transition with an event, `always` is a list of eventless transitions, a list of transitions is tried in document order, `invoke` and `type: final` mean what they mean in SCXML, a guard is a `cond` and an effect an `<assign>`; `DONE` and `FAIL.<class>` stand for SCXML's `done.invoke` and `error` events. A flow can therefore be written out as SCXML; that export is [#9](https://github.com/delurio-labs/delurio/issues/9).

### Context

The context is a set of variables, each with a finite list of `values`. `initial: any` makes the checker start from every value; a fixed `initial` starts from that one. `say` gives each value in plain words, for the sentence that describes a starting situation. Keep contexts small: a variable stands for the few cases that change behaviour, not for the data itself.

### Guards and effects

A guard is a named expression (§3). It may name context variables, other guards and `state`.

An effect changes the context when a transition is taken: `set` gives variables new values, `havoc` lets variables take any value of their domain (the checker branches into each), for a change made elsewhere that the flow cannot know in advance.

### States

| Key | Meaning |
|---|---|
| `title`, `description` | the state in words |
| `by` | who does the step: `human`, `ai`, `agent` or `ci`, or an actor of the flow's domain (§5, Actors), such as another system whose requests the state waits for. A server step with no actor has none |
| `goal: true` | the state the flow is for, the one it keeps returning to (for flows that never end) |
| `includes: [..]` | what the step covers beyond its title |
| `invoke` | the step runs something: `{ action: <domain action> }`, `{ flow: <flow id> }` (another flow runs and this one waits for its outcome), or `{ external: <name> }` |
| `on` | event → transition (below) |
| `always` | an ordered list of transitions taken at once, with no event. The first whose guard holds is taken; the list must cover every context (the checker fails otherwise) |
| `type: final` | an exit; it has no transitions. Its id may be `<snake_case>` or `<error>.<cause>` (§1, Text) |
| `redirect`, `code`, `carries` | on an exit of a web protocol flow: `redirect: success \| error \| never`, the error `code`s, and what a success carries back |
| `leavesPage: true` | on an exit: the person left (closed the page, went elsewhere) |
| `response` | on a step with no screen: what the outside world sees, as data: `status`, `code`, `redirect`, `headers`, `body`, or the fields of a tool's answer. The page shows it beside the step, and a replay over HTTP holds the answer to it (§7) |
| `source` | the code that makes the state true |

A transition is a target state id, or `{ target, guard, effect: [..], say, by, starts, neverTaken, source }`, or a list of those: the first whose guard holds is taken. `say` is the transition in words; `by` is who sends its event, where that is another party than the state's `by`, given as a state's is; `starts` is under "Several flows" below; `neverTaken: <why>` says that no situation takes it though it is written, and why (below, Assertions and the checker).

### Events

- A state with `invoke` ends with `DONE` (success) or a failure: `FAIL`, or `FAIL.<class>` where its failures are told apart, the class a key under `failures` for that state; `failures.<state>.from` names the domain action, and each class lists the refusal codes of that action it stands for, or the transport codes `network`, `timeout` and `5xx` (§5). A state that runs an action or something external (`invoke: { action }`, `{ external }`) handles both, `DONE` and a failure; `check` gives an error (`effect-needs-failure`) at one that does not, as a step that fails with no way on leaves the flow stuck there. A state that waits for another flow (`invoke: { flow }`) goes on by that flow's outcomes, under whatever events it names them.
- `NAVIGATE` is the person leaving the page.
- An event caused by someone else (a course team, a webhook, another flow) is an event like any other; its name and `say` make clear who causes it. Where the one who causes it is another program, such as a merchant's backend or a person's wallet app, the domain names it as an actor (§5, Actors) and `by` names that actor: the state's `by` where its step is that party's, a transition's own `by` where one event of the state comes from another party. An event of the server's own, such as a time that runs out, has no `by` of its own; its name and `say` tell it.

**Who takes a step, and what the server calls.** `by` and `invoke: { external }` are two things. `by` names who takes the step: the events that leave the state are theirs, a press or a request they send. `invoke: { external: <name> }` is a call the server makes and waits for, and `DONE` and the failures are that call's outcome. A webhook the server posts to another system is an `external`; a request that system sends is a step `by` it; the same system may be both, in one flow or in two. An `external` may name an actor of the domain, and the page then gives the actor's title; any other name is the free name it was, such as the server's own store.

```yaml
awaitingWallet:
  title: Wait for the wallet's answer
  by: wallet                # the wallet posts its answer
  on:
    PRESENTATION_POSTED: verifying
    WALLET_ERROR: declined
    CANCEL: { target: cancelling, by: merchantBackend }
    EXPIRED: expired          # the server's own clock
notifying:
  title: Tell the merchant the result
  invoke: { external: merchantWebhook }   # the server posts, and waits for 2xx
  on: { DONE: notified, FAIL: retrying }
```

### Main story, scope, decisions

- `main` is the story the page tells first and the path a tutorial and a replay take by default: the events, in order, from the `given` start. A plain list of events means no `given`. `--strict` fails when the events cannot be walked. Without `main`, the first success exit that passes a screen is the main story.
- `scope` says what the view shows (`shows`) and how to read what it does not draw. `world: open` means that what is not drawn is not ruled out; only `assertions` and `outOfView` are binding. `world: closed` means the flow is complete. What must exist for the flow's users, whether the flow draws it or not, is in its needs (§13).
- `decisions` are the questions still open in this flow, each with a recommendation and the states it affects.

### Assertions and the checker

A configuration is a state together with a value for every context variable. The checker starts from every initial configuration and follows every transition whose guard holds, applying its effects, breadth first. An `always` state moves on at once. Every reachable configuration is visited once.

**A variable only the screens read.** Whether a disclosure is opened is a variable that its summary toggles and that only the `when` of the words it folds away reads (`opened: { values: [false, true], initial: false }`, with `TOGGLE: [{ guard: "not opened", target: page, effect: [open] }, { target: page, effect: [close] }]`). Each such variable doubles the configurations the checker visits, while none of them changes what the flow can do. So the checker leaves such variables out of what tells two configurations apart: a configuration that differs from one already visited only in them is not visited again, and each configuration it visits keeps the values they had when it was first reached, which are their starting values. Nothing the checker judges reads them, and each finding is found at the first configuration that has it, breadth first, so it finds the same as when it visits every configuration, the way to each finding included: the configurations it visits are the first of each kind that a walk of them all reaches, in the same order and by the same transitions. A variable is one when:

- each transition whose effects change it is under `on` of a state that runs no step (`invoke`), and every transition on that event in that state goes back to that state, starts no flow (`starts`), names only effects the flow has, which change no other variable, and has a guard that cannot throw (one that names only variables, guards and `state`, §3);
- no expression reads it, itself or through a guard it names, but the guards of those transitions and the `when` of a node that sends no event, is no dialog and is not given the focus by `focus` (§4): no other guard, no assertion, no `starts.given`, no node's `disabledWhen`, `checked` or `tone`;
- the flow's tutorial (§7) names neither it nor a node whose `when` reads it, anywhere in tutorial.yaml.

A graph says nothing for it: the checker finds such variables from what the graph says, and a variable that something else reads is visited in every value, as before. With `n` of them, two values each, a configuration is visited once where it was visited up to 2ⁿ times, once for each of their values. A replay, and `explore` and `cover` in `@delurio/cli/model`, visit every configuration, as before. Decided on 30 Nov 2026 ("Checker ucuzlayınca"), when three "How it works" disclosures of delurio's own rehber.install took its check from 4.4 GB to 12 GB. The page walks as `check` does: its diagram, its ways, its stories and its guarantees are those of the whole walk, which reaches the same first situations; its counts of situations, the whole and those of each rule of an `always`, are of situations told apart by all but those variables, and where it leaves any out, the count of the whole says so. Decided on 1 Dec 2026, when rehber.install's page outgrew 6 GB.

**A starting value read only where it is needed.** A variable that may start with any of its values (`initial: any`) multiplies the starts: delurio's own review.approve starts 21 million times, once for each combination of such values, and a walk of every start visits 55 million configurations, though most of those values are read late, by one guard or one assertion, or never. So the checker does not give such a variable its starting value until an expression reads it: it walks one configuration that stands for each value not read yet; where the walk reads one (a guard, an `always` rule), it goes on from as many configurations as the variable has values, each with that value from the start; and where a rule it checks reads one (an assertion, a node's `when`, a `starts.given`, a tutorial's `given`), it answers for each value apart. Nothing it judges reads a value it has not given, and each finding is found where a walk of every start finds it: at the first configuration that has it, breadth first, with the starts in their order (the first variable slowest), of all the configurations each one walked stands for, with that configuration's own start and its own way. So it finds the same as when it walks every start, the start and the way to each finding included, and the main story (`main`) starts where it did. A graph says nothing for it, and nothing in a graph changes for it. Where the checker cannot walk so (two values of a variable written alike, a state or a value whose name holds a character the walk keys on), or a rule read over such a walk fails, it walks every start, as before. A replay, and `explore` and `cover` in `@delurio/cli/model`, visit every start, as before. Decided on 3 Dec 2026 ("sembolik yürüyüş (CLI)"), when review.approve's check took about 150 s and 4.2 GB, over letting the graphs say `havoc` where they mean any value: a graph does not change to make its check cheaper. The page walks as `check` does: its diagram, its ways, its stories and its guarantees are those of the walk of every start; its counts of situations, the whole and those of each rule of an `always`, are of the configurations the walk makes, each standing for every starting value not read on the way to it, and where it leaves any unread, the count of the whole says so.

**A value nothing reads any more.** A variable goes on holding its value after the last expression that reads it: a filter of a list the flow has left, the outcome of a step already answered. Two configurations of a state that differ only in such variables have the same findings and the same ways on. So `check` goes on from the first of them alone. For each state it takes the variables nothing reads there (no guard and no `starts.given` of its transitions, no assertion where the state leaves it open, no `when`, `disabledWhen`, `checked` or `tone` of a node the state shows, and none a tutorial names) nor in any state the flow may go to from it before an effect gives the variable another value. The configuration it goes on from is the first a walk of them all reaches, so each finding, its start and the way to it are those of that walk, as they are above. A graph says nothing for it. The revision diff walks so too, and leaves out what only the screens read, as it asks nothing of them; the page does not. The diff's counts of situations, of starts and of moves are of the configurations it walks.

Each assertion is `never: <expression>`: it holds when no reachable configuration satisfies the expression. A violation is reported with the shortest event path from a starting situation. Under `--strict` a violated assertion exits 2.

`check` gives an error (`state-unreachable`) for a state that no reachable configuration is in: no transition leads to it, or those that do are never taken from a start. It gives one (`state-no-way-out`) for a state that is not an exit (`type: final`) and has no `on`, `always` or `invoke`, so that a flow that reaches it stops there without ending. Both are given at the state and fail `--strict`; the page marks an unreachable state too.

It gives an error (`transition-never-taken`) for a transition of a reached state that no reachable configuration takes: its guard holds in none of the configurations in its state, or wherever it holds a transition before it is taken. `check` says which: the guard that never holds, or the transition before it that is taken where it does. The page draws it "(never taken)", with the words of its `neverTaken` where it gives them. A transition the model means to keep all the same says why: `neverTaken: <why>`, such as the last rule of an `always` that covers what the rules before it already cover wherever the state is reached. `check` does not fail on one that says so, and gives the same error if a configuration takes it after all, so that the words never outlive what they say. A transition that leaves an unreachable state is `state-unreachable`'s, and is not given again. One that only opens or closes what the screens fold away (a variable only the screens read, above) is not held to it, as the checker gives such a variable only the value it starts with.

It gives an error (`duplicate-exit-response`) for two exits that tell the outside world the same, with the same cause in their names (`<error>.<cause>`, §1, Text), or none in either: their `response` is the same, its `status`, `code`, `redirect`, `headers` and `body` or a tool's fields, with the exit's own `code` where the response gives none. The caller cannot tell them apart, so they are one exit, or each is named by its cause: `invalid_token.expired` and `invalid_token.dpop_bound` both answer `401` with `invalid_token`. An exit with no `response` is not compared. Each of the three is given at its place in flow.yaml and fails `--strict`. Decided in [#2](https://github.com/delurio-labs/delurio/issues/2), for a project that gates its pull requests on its graphs (QAuth's flow rules).

`cover` in `@delurio/cli/model` gives event paths that together pass every reachable state (`states`), take every reachable transition (`transitions`), or both (`all`), from the same starts the checker explores (or the ones a replay is bound to). Each path is a shortest way to the state or transition it is kept for, so it repeats a state only on the way to something not yet covered, as a retry loop is walked only as many times as a transition further on needs; the longest are kept first, and a path that covers nothing new is left out: a small set, never every path. Each has an id, a hash of its start and its transitions, and lists what it covers, states and transitions in the order the path passes them. The same flow gives the same paths in the same order. With `maxSteps`, no path takes more steps: a state or a transition whose shortest way is longer is left out. The result lists what no path covers (`unreached`), each with why (`why`): a state no transition leads to, or whose transitions in are never taken; a transition that leaves a state no situation reaches; one whose guard holds in no situation that reaches its state, such as a guard whose two conditions exclude each other; one that the alternatives (or the rules) before it take wherever its guard holds; one the walk may not take (a replay's steps it cannot drive); and one whose shortest way is longer than `maxSteps`. A replay walks the paths (`--cover`, §7), and what its walks reached is a coverage report, which `delurio coverage` holds to the flow (§7, Coverage).

### Several flows

Nested, parallel and history states are not part of v0, and a flow that uses them does not load. A process that runs beside another is its own flow:

- `invoke: { flow: <id> }`: this flow waits for the other one's outcome.
- `starts: { flow: <flow id>, given: { <variable>: <expression> } }` on a transition: this flow starts the other one and does not wait. `given` is what the started flow begins with: each value is an expression over this flow's context (§3), read where the transition is taken, after its effects; a constant is quoted (`from: "'repo'"`). The other flow's influence back on this flow is written as an event or an effect here. The checker finds the started flow by its id among the graphs beside this one (under the nearest folder called `graphs`) and checks that every situation in which the transition is taken gives each variable a value the started flow can begin with: one of its `values`, and its `initial` when that is fixed. A started flow that is not written yet is a note, not a failure, and is checked once it is. Decided on 22 Oct 2026; the form came with delurio.project.create.

## 3. Expressions

Guards and assertions are interpreted, never evaluated as code:

```
or  and  not  ==  !=  in  not in  ( )  [lists]  'strings'  numbers  true  false  null  names
```

A name is a context variable, a named guard or `state`. Every variable has a finite domain, so the checker can visit every reachable configuration. The same language is used by `nav.yaml` (over facts) and `ui.yaml` (`when`).

An expression nests at most 100 levels deep, and a deeper one does not parse. Each `not`, `and`, `or`, comparison and list is a level over its parts, so a chain `a or b or c` has one for each `or`; a list of values (`state in ['a', 'b']`) is one level however long it is. Parentheses and lists open at once are at most 100 too.

A named guard is read again each time an expression names it, and so are the guards it names in turn, at most nine deep. One that reads more than 10,000 names and values that way is refused: guards that each name the next a dozen times multiply until no check ends.

The language is delurio's own. CEL, JSONata or SCXML's ECMAScript data model can name values that have no finite list, and then the checker could no longer visit every configuration.

## 4. UI (`kind: ui`)

```yaml
schema: delurio-graph/0
kind: ui
id: qauth.authorize
flow: qauth.authorize
status: proposed
catalog: catalog/en.json
locales: [en]
kit: ../kit                 # optional: the kit the screens are drawn with
samples: { client: "Acme Notes" }   # values for catalog parameters, on the page and in videos
changes: { key: Changes.note }      # optional: what the flow changes and what follows, in its users' words; or { missing: <why> }
task: { key: Authorize.task }       # optional: the flow's name as its users know it
focus: { <state>: <target> | [<target>, ..] }   # optional: the node that has focus once a step has led into the state; of a list, the first it draws
nodes: { <node>: { .. } }
edges: [ { labelledBy: [node, node] }, { triggers: [node, state] }, { returnsFocus: [dialog, node | [node, ..] | opener], whenGone: target | [target, ..] } ]
rules: [ { id, rule, holds } ]      # optional `holds`: what `check` holds for the rule (Rules of the screens, below)
```

| Node key | Meaning |
|---|---|
| `type` | `page`, `text`, `action`, `field`, `list`, `status`, `alert` |
| `component` | a kit-neutral component: `Page`, `Heading`, `Text`, `Button`, `LinkButton`, `TextField`, `Checkbox`, `Radio`, `Select`, `List`, `ListItem`, `Status`, `Alert`. A kit maps it to the product's own (§8). A `TextField`'s, a `Checkbox`'s, a `Radio`'s and a `Select`'s `text` is its label, and the control is named by it. A `Checkbox` (role `checkbox` or `switch`) and a `Radio` (role `radio`) say whether they are checked with `checked`; a `Select` (role `combobox`, the HTML `<select>`) is a choice of one option, and its `value` is the option it shows chosen. A `ListItem` whose role is `checkbox` or `radio`, in a `List` whose role is `group` or `radiogroup`, still says the same |
| `role` | the ARIA role the node exposes |
| `intent` | for actions: `confirm`, the answer that lets an action run; `destructive`, an action that removes, ends or refuses something, and opens a question before it does (Rules of the screens, below); `dismiss`, leaving without acting; `secondary` |
| `name` | the accessible name: `{ key, params }` from the catalog, `{ labelledBy: <node> }`, `{ literal }`, or `{ oneOf: [keys] }` |
| `text` | the visible text, same forms. Kept apart from `name` so that "the visible text is in the name" (WCAG 2.5.3) is checkable |
| `in`, `unless` | the flow states the node is shown in, and those it is not |
| `when` | a guard or context flag that must hold for the node to show |
| `neverShown` | why no situation the flow reaches shows the node, which is written all the same (Rules of the screens, below) |
| `disabledIn` | states where the node is shown but disabled |
| `disabledWhen` | an expression over the context (§3): where it holds, the node is shown but disabled, in any state that shows it. A repeat node's may read its place among the rows (Rows of a repeat, below) |
| `readOnlyIn` | on a field: states where it is shown read-only, keeping its value and its focus and taking no input, as a field does while its form is sent (What a control holds, below) |
| `emits` | the event the node sends when pressed |
| `duringStep: true` | in a state that runs a step (`invoke`): the node stays usable while the step runs, and its event is handled once the step ends, by the state the step's outcome leads to (below) |
| `whenGone` | on a node that sends an event: the node that has focus when it was pressed and the state the flow lands in no longer draws it, or a list of nodes, the first drawn (Focus, a pressed node that is gone, below) |
| `whenStays` | on a node that sends an event: the node that has focus when it was pressed and the state the flow lands in still draws it, such as the first row a Show older added, or a list, the first drawn (Focus, a pressed node that stays, below) |
| `initialFocus` | on a page: the node that has focus when it opens (Focus, below) |
| `yieldsFocus: true` | the node takes the focus, by whichever rule gives it, only where the focus is on nothing or on this graph's own screen; where an element of another's screen holds it, such as the product's that a guide is drawn beside, the focus stays there (Focus, a node that yields to the focus another screen placed, below) |
| `repeat` | the node is drawn once per item of this data (`request.scopes`): once per row the samples give it (Rows of a repeat, below) |
| `frame` | for a page: whether it may be framed (`never`) |
| `value` | on a field: what it holds when it is shown, until someone types in it: `{ key, params }`, `{ literal }` or `{ oneOf }`; `{ literal: "" }` is an empty field |
| `holds` | the field of the flow's domain whose value the node shows, or a control takes: `<Entity>.<field>`. A node that holds a field whose `sensitivity` the binding's `mask` names, `credential` unless it says, is masked wherever the flow's screens are recorded (§7) |
| `checked` | on a node whose role is `checkbox`, `menuitemcheckbox`, `menuitemradio`, `option`, `radio` or `switch`: whether it is checked (an `option`: selected) when it is shown, as an expression over the context (§3), or `true` or `false` |
| `tone` | how the node looks in a state: `neutral`, `info`, `success`, `warning` or `danger`, or a map from these to expressions over the context (§3), of which the first that holds wins (Tone, below) |
| `script` | on a page: how much of it works without JavaScript. `optional`: the page and its actions; `actions`: the page is drawn and read without it, and only its actions need it. Without `script`, the page needs JavaScript |
| `source` | the code that draws it |

`task` is a catalog message that names the flow as its users know it, in their words and their language: "Edit a note", "Invite a member". Rehber names the task by it in the page's language, and a list of tasks or a video's title can show it. The graph's `title` is in the graph's language, for the people who write and review it; `task` is in every locale. `check` gives an error (`task-locale`) where `task`'s key is missing from, or empty in, the catalog of any locale. A flow without `task` is not held to one; a tool that names it to its users then has no words of theirs for it.

`changes` is a catalog message that tells the flow's users, in their own words, what the flow changes and what follows from it: what is created, sent, charged or removed, who sees it, and whether it can be undone. Rehber shows it before it guides the flow and again at the step that makes the change, and it guides a flow whose steps write something only when the flow has one (rehber.install, rehber.guide; Taha, 24 Oct 2026: "readonly olmayan her akış için nelerin değişeceğini ve ne etkilerinin olacağını okuyabilecekleri bi not olsun"). The step that makes the change is found from the graph: the one that leads into a step invoking an action that writes. `check` gives an error (`changes-note-missing`) for a flow whose steps invoke a writing action of its domain and whose ui has no `changes`, and one (`changes-note-locale`) for a `changes` key missing from any locale's catalog.

An app may have no such message yet, and a captured graph describes the app as it is (§11). Such a flow says why its note is missing instead of giving one: `changes: { missing: "<why>" }`, such as `missing: the app does not say what an import changes yet`. Its steps that write are then not guided: Rehber guides it as a writing flow without a note (above). The missing note is a gap of the flow, as a missing need is (§13): `check` gives it at `missing`, with its words, as a finding of its own (`changes-note-gap`) at the level `note` in text and in SARIF, which fails nothing, and the summary line counts it (`1 missing changes note`). So each note that is missing is a line that a review reads, and a writing flow that says neither fails as before. Decided on 16 Nov 2026 (d-1116-11).

**A `GET` that a policy lists**, or another call whose method reads (`HEAD`, `OPTIONS`, `TRACE`, §5), writes only when it does more than record its call. A policy names everything its actor may do, reads and writes together, so its `write` says what some of the actions of its `do` write, not that each of them does; and a `GET` reads (§5). Such a `GET` writes when one of its `sideEffects` is other than an audit record, `audit:<event>`. An audit record is what the service keeps of the call itself, who read what and when, as a server keeps its access log (RFC 9110 §9.2.1): it is no change that the flow's users make or are told of. So a flow that only reads, through a `GET` that writes an audit record each time it is called, needs no changes note, and one whose `GET` also writes something else, such as the session a sign-in callback opens (`sideEffects: ["a session for the person"]`), still does. An action whose method is not one that reads, and a step inside the service, write as before, whatever their side effects: an audit record beside a write is still a write. Decided on 16 Nov 2026 (d-1116-12).

A `role` is a WAI-ARIA 1.2 role, and `name` is the accessible name that Accessible Name and Description Computation 1.2 gives the node; `kit check` reads both from the browser's accessibility tree. A node of type `field` or `action` with no `role` is a warning of `check` (`role-missing`): a screen reader, a replay and `kit check` find a control by its role, and `kit check` holds such a node's name and state but cannot hold its role. Some HTML controls have no WAI-ARIA role at all (HTML-AAM gives them none): an `<input>` of type `date`, `time`, `datetime-local`, `month`, `week`, `file` or `color`, and a `<summary>`. A field or an action that is one says which with `native` (`native: date`) instead of a `role`: `role-missing` does not apply to it, a `role` beside it is an error of the schema, and a replay and `kit check` find it by its name among controls of that kind.

A node is shown in a state when the state is in `in`, not in `unless`, and `when` holds. `edges` records relations the page and the checks use: a node labelled by another, an action that leads to a state, the node a dialog gives the focus back to. What `check` holds of every graph's screens, and of a rule in `rules` that says what it `holds`, is under Rules of the screens, below.

**A modal dialog makes the rest of the page absent.** A dialog, a page node whose role is `dialog` or `alertdialog` (Focus, below), is modal unless it says `modal: false`. While a modal dialog is open, the rest of the page is inert: out of the accessibility tree, and out of reach of the pointer and the keyboard, as HTML's `<dialog>` opened with `showModal()` and WAI-ARIA's `aria-modal="true"` make it, and as the dialog pattern of the ARIA Authoring Practices Guide asks. So in a situation (§2) that shows a modal dialog, by its `in`, `unless` and `when`, each node outside it is read as absent, as if the state were not in the node's `in`. A node is outside the modal dialogs when some situation the flow reaches shows it and shows no modal dialog, as the page behind a dialog is shown before the dialog opens; a node shown only where a modal dialog is shown is inside one: the dialog's own heading and buttons, or a notice that several dialogs share. So the page's nodes need not be taken out of the `in` of the states that show a dialog over the page, nor out of the situations in which a drawer drawn by the context is open (a drawer with `when: "detail == 'open'"`). A dialog with `modal: false`, such as a guide's box beside the element it points to, leaves the page as it is. Where two modal dialogs are shown at once, the graph does not say which is on top, and neither makes the other's nodes absent; a graph that stacks dialogs says what the lower one hides by `in` and `when`. A replay does not look for a node that a modal dialog makes absent; under `--absent` it checks that the node is out of the accessibility tree, inert or not there at all (§7), and not that it is out of sight, as the page may still be seen behind the dialog's backdrop. The page draws each state's screen as before, the page behind a dialog included. `check` reads the rule wherever it reasons about what a situation shows, and holds a graph that needs such a node where it is absent as it holds one that needs a node its state does not show: `event-unhandled` (below) does not hold a state to the event of a node that a modal dialog makes absent there, as it cannot be pressed; `focus.<state>` to a node that a modal dialog makes absent in every situation of the state that the flow reaches (each node of a list) is `focus-not-shown`; and a tutorial step that presses such a node is `tutorial-mismatch` (§7). Each of the last two is an error, as the graph then says that a node has the focus, or is pressed, where its own screens make it unreachable. Decided on 30 Nov 2026.

### Focus

A page that opens gives the focus to its `initialFocus`. `focus` and `returnsFocus` say where it goes after that, when someone acts or a step ends. A page opens when the flow enters a state that shows it from a state that does not, or starts in a state that shows it, however the browser got there: by a step inside the app, or by loading the page anew (a link from an e-mail, a reload, the way back from another site). Its `initialFocus` holds in both; an app that leaves the focus at the document's start after a load does not meet it. The flow moves from one state it stops in to the next: a state with `always` is passed at once, so the focus is never said there. When the flow moves from one state into another, the node that has focus in the new state is the first of these that applies:

1. the node of `{ returnsFocus: [<dialog>, <node>] }` in `edges`, when the dialog closes (the state before shows it and the new one does not) and the node is still drawn in the new state (an opener that is gone, below). The dialog is a page node whose role is `dialog` or `alertdialog`, and the node is usually the one that opened it, as the dialog pattern of the ARIA Authoring Practices Guide asks. Where several nodes open the same dialog, the second item is the list of them, `[<dialog>, [<node>, ..]]`, or `opener`, `[<dialog>, opener]`: the focus goes back to the node that opened the dialog this time, one of those listed for a list (opener, below);
2. the edge's `whenGone`, `{ returnsFocus: [<dialog>, <node>], whenGone: <node> }`, when the dialog closes, the node `returnsFocus` names is no longer drawn in the new state, and the new state draws the `whenGone` node, or, for a list, the first of the list it draws (an opener that is gone, and a list of nodes, below);
3. the node pressed's own `whenGone`, `<node>: { .., emits: <EVENT>, whenGone: <node> }`, when no dialog closes on the move, the node pressed is not drawn in the new state, and the new state draws a node of its `whenGone`: the first such node (a pressed node that is gone, below); or, where the node pressed is still drawn, its `whenStays` so (a pressed node that stays, below);
4. the `initialFocus` of a page that opens and has one; when a dialog opens over a page, the dialog's;
5. `focus.<state>`, the node that has focus when the flow enters that state from another one: on a page that stays open, the alert a failed step shows, or the status that says a step is done; for a list, the first of the list it draws (a list of nodes, below).

When none applies, and when the flow moves from a state to itself, the graph says nothing of the focus, but for the third rule: a press that leaves the flow in the state it was in still says, by the node pressed, where its focus goes. `focusAfter` in `@delurio/cli/graph` gives this order. It reads what a state shows by `in` and `unless` alone; a walk, which knows where a `when` does not hold, hands it the nodes that are not drawn in the new state (`gone`) and in the state before (`absent`). So a dialog whose `when` did not hold in the state before was not open, and does not close on the move.

The node that opened a dialog is the one pressed to open it: a node shown in the state before the dialog opened, whose `emits` is the event of the transition into the state that shows the dialog (past states with `always`). A dialog that edits any of four fields, each with its own Edit button, gives the focus back to the Edit button that was pressed. The graph cannot say which one that was, as the four lead to the same state; a replay knows the node it pressed, and gives it to `focusAfter` as its fourth argument. Without it, `focusAfter` gives the one node of a list that the new state shows, and nothing for `opener` or for a list of which the new state shows several. `opener` is a word of the format, not a node: no node is called `opener`. A replay checks, in each state it stops in, that the node the graph gives has the focus: the browser's focused element is that node, found by its role and name or by its binding (§7).

**An opener that is gone.** A step may take away the node the focus would go back to: the "⋯" of a member's row, gone with the row once the member is removed, or a finding's Dismiss button, which a dismissed finding no longer draws. Where the node that `returnsFocus` names is no longer drawn in the state the flow lands in, the first rule does not apply, and the rules after it do: the edge's `whenGone` (below), else the `initialFocus` of a page that opens, else `focus.<state>`, such as the notice that says the member was removed (`focus: { teamPage: removedNote }`). It is what the dialog pattern of the ARIA Authoring Practices Guide asks when the element that opened a dialog no longer exists: the focus goes to another element that follows from what was done. A node is no longer drawn where the new state does not show it, by its `in`, `unless` and `when`, and, for a node drawn once per row (`repeat`), where its element on the row the dialog was opened from has left the page, as the row a step removes takes its elements with it, while the node still draws the other rows. The graph knows what `in` and `unless` say; a replay knows the rest: it reads `when` over the context it has walked to, and it knows the element it pressed to open the dialog, or opened the pressed node from (a node's `before`, §7), and whether that element is still in the page. `focusAfter` takes as its fifth argument the nodes the walk found no longer drawn there (`gone`), and gives the focus as if the new state did not show them; for a list of which the new state shows none, it gives the rules after the first, with or without the node pressed. Decided on 30 Nov 2026.

**Each dialog's own node where its opener is gone.** `focus.<state>` names one node for a state, and several dialogs may close into the same state, each taking away something else: removing a member takes away the member's row, cancelling an invitation takes away the invitation's, and each leaves the focus on what follows from it, the notice that says the member was removed or the one that says the invitation was cancelled. `focus.<state>` can say one of these. So the edge of each dialog says its own: `{ returnsFocus: [removeDialog, memberMenu], whenGone: removedNote }`, beside `{ returnsFocus: [cancelDialog, invitationMenu], whenGone: cancelledNote }`. `whenGone` is a node of the page, or a list of them (below); on an edge, it is only on a `returnsFocus` (a node that sends an event may carry one of its own, a pressed node that is gone, below). When the dialog closes, the focus goes to the node that `returnsFocus` names, if it is still drawn in the new state, as above; else to the edge's `whenGone` node, if the new state draws it: shows it by its `in` and `unless`, and, as for every node, a replay reads its `when` and gives it to `focusAfter` among the nodes `gone` where it does not hold; else the rules after, unchanged: the `initialFocus` of a page that opens, else `focus.<state>`. A dialog whose `returnsFocus` names a list, or `opener`, goes to its `whenGone` wherever the node it would give the focus back to is gone; where the graph cannot say which node that is (`opener`, or a list of which the new state draws several, with no node pressed), it says nothing, as before. `focusAfter` keeps its arguments and gives the `whenGone` node as it gives a `returnsFocus`, from the dialog that closes (`by: 'returnsFocus'`), so a replay that already gives it the nodes it found gone follows; the `whenGone` node, where its `when` does not hold, is one of them. Decided on 1 Dec 2026.

**A list of nodes, the first drawn.** A state may be entered in several ways, each leaving the focus on a different node. The members page (`teamPage`) is entered after approving a request to join, declining one, resending an invitation, or finding that the invitation was gone meanwhile, and each draws the note of what just happened, `approvedNote`, `requestDeclinedNote`, `resentNote` or `goneAlert`, each by its own `when` (`when: "notice == 'approved'"`), so that one is drawn; the focus goes to the one drawn. One node cannot say it, so `focus.<state>` and `whenGone`, an edge's or a node's, take a node or a list of nodes: `focus: { teamPage: [goneAlert, approvedNote, requestDeclinedNote, resentNote] }`, `whenGone: [pausedStatus, waitingStatus]`. The focus goes to the first node of the list that the new state draws: the state shows it by its `in` and `unless`, and it is not among the nodes `gone` that a replay gives `focusAfter`, where the replay puts each node whose `when` does not hold over the context it has walked to. A `whenGone` list none of whose nodes is drawn gives way to the rules after it, as a single `whenGone` node does; a `focus.<state>` list none of whose nodes is drawn says nothing of the focus. A single node is read as before. `focusAfter` keeps its arguments. Decided on 1 Dec 2026.

**A pressed node that is gone.** A step need not close a dialog to take away the node that was pressed, and the screen then gives the focus to what follows. On the members page, Send again on an invitation that ran out moves its row to the open invitations, and the note that says it was sent takes the focus; Resend on an open invitation runs the same step and leaves the same note, but keeps its row and its button, which keep the focus, so `focus.<state>` cannot tell the two apart. On a review, Replay, pressed with no dialog, gives way to "Replaying…", which takes the focus. So a node that sends an event (`emits`) may say where the focus goes when it was pressed and is gone: `sendAgain: { .., emits: SEND_AGAIN, whenGone: resentNote }`, `replay: { .., emits: REPLAY, whenGone: replayingStatus }`, one node or a list, of which the first drawn (above). It applies when no dialog closes on the move (where one does, the dialog's `returnsFocus` and its edge's `whenGone` say, and the node pressed is the one that opened it, whose own `whenGone` is not read), and the node pressed is not drawn in the state the flow lands in: the state does not show it by its `in` and `unless`, or a replay found it gone, as for an opener that is gone: its `when` does not hold, or, for a node drawn once per row (`repeat`), its element on the row pressed has left the page. Then the focus goes to the first node of its `whenGone` that the new state draws, before the `initialFocus` of a page that opens and `focus.<state>`; where it draws none, those rules apply as before. The node pressed is the one whose press led to the move, through the step the press started, and past a state that waits for a flow the press started (`starts`), up to where that flow's answer leads: a replay gives it to `focusAfter` as its fourth argument, as it gives the node that opened a dialog, with the nodes it found gone. `focusAfter` keeps its arguments, and gives such a node by `focus`, from the node pressed (`from`). Decided on 1 Dec 2026.

**A pressed node that stays.** A press may leave its node where it was and still move the focus: Show older on a security page reads a page of older events and adds them below, and the first event it added takes the focus, as the "load more" pattern of the ARIA Authoring Practices Guide asks; Show older itself stays while older events are left. Neither `whenGone` (the node is not gone) nor `focus.<state>` (every way into the state) can say it. So a node that sends an event may also say where the focus goes when it was pressed and is still drawn in the state the flow lands in: `whenStays`, one target or a list of which the first drawn (above), with `whenGone` beside it for where it is gone: `more: { .., emits: MORE, whenStays: { node: auditItem, row: firstAdded }, whenGone: { node: auditItem, row: firstAdded } }`. It is read as `whenGone` is, where no dialog closes on the move, and only where the node pressed is still drawn there. A press that leaves the flow in the state it was in, as a list read further back in place may, is a move all the same for both keys. `check` holds `whenStays` as it holds a node's `whenGone`. Decided on 1 Dec 2026.

**A row a step added, and a drawn flow's own focus.** Where a list of nodes takes a node, `focus.<state>`, an edge's `whenGone` and a node's `whenGone` and `whenStays` take a target, which is a node or one of two objects. `{ node: <repeat node>, row: firstAdded }` is the first row of a node drawn once per row (`repeat`) that the step which led to the move added: the first, in the page's order, of the rows the new state draws that the state before did not; a replay compares the rows before the press with those after. A step that added none leaves the target not drawn, and the next of the list, or the rules after, say. `{ node: <node>, drawn: initialFocus }` is, in a node that holds another flow's screen (a binding's `draws`, §7), the node that flow gives the focus to as that screen opens: the `initialFocus` of the drawn flow's page shown in the state `draws` maps the move's state to. A guide that draws an app's form in its own dialog gives the focus, on each screen, to the form's own first field where the form's graph names one, and else to the dialog's heading: `focus: { screen: [{ node: screenPart, drawn: initialFocus }, dialogTitle] }`, and its Back gives it back to that field from its review (`back: { .., whenGone: [{ node: screenPart, drawn: initialFocus }, dialogTitle] }`). The drawing graph cannot name that field, which is the drawn flow's; a replay finds it through the binding's `draws`, and where the drawn page has no `initialFocus` the target is not drawn. `focusAfter` gives a row target with `row: 'firstAdded'` and a drawn flow's with `drawn: 'initialFocus'` beside its `node`. A row of a node with no `repeat` keeps the graph from loading. Decided on 1 Dec 2026.

**A node that yields to the focus another screen placed.** A graph's screen may be drawn beside another's, as a guide's boxes stand beside the product they guide (a dialog with `modal: false`, above), and some of its boxes open on their own, after the person acted on the product rather than on the guide: the box that says the task is done, once the last step is taken; the one that says the next step is not on the screen; a step's words, or the status that waits for the person's choice, after the product loaded a page anew. Where the product then puts the focus on an element of its own, such as the Order button just pressed, the title of a dialog it opened, or the heading its new page gives the focus to, the box leaves it there: taking it would move the person away from where they acted, as Success Criteria 3.2.1 and 3.2.2 of WCAG 2.2 keep a change of focus to what the person asked for. Where the focus is on nothing, the document's body, as after the element that held it was taken away, or in the guide itself, as after another of its boxes closed, the box takes it as its rules say. The rules above cannot say this: an `initialFocus` holds however a page opens, and a `when` reads the flow's context, which holds nothing of where another graph's screen put the focus, nor is that element a node of this graph. So a node may say that it gives way: `doneText: { .., yieldsFocus: true }`. Wherever a rule of the five above gives the focus to such a node, whether as a page's `initialFocus`, a `whenGone` or `whenStays`, a `returnsFocus` or `focus.<state>`, it has the focus only where, as the flow lands, the focus is on nothing or on this graph's own screen: one of its nodes, or an element inside one of its pages that the state before or the new one draws. Where the focus is on any other element, it stays on that element, and the graph says nothing more of it, as the element is not its own. The other graph's own rules say where its focus is, in its own walk. A node with no `yieldsFocus` takes the focus as before, whatever holds it, as a box the person opened from the guide's own button does. `focusAfter` gives the node as before, and adds `yields: true` where the node yields. A replay that finds the focus elsewhere than on the node then holds only that it is on an element that is neither the document's body nor this graph's own (§7). Where the node is not drawn in the state the flow lands in, the key changes nothing, and the rules give way as they did. `check` gives a warning (`yields-focus-unused`) for a node marked so that no rule of the five gives the focus to, as the marker then changes nothing. Decided on 3 Dec 2026, on Taha's words of 1 Dec 2026, "ekranın doğru yaptığı bir şeyi graph gösterebiliyorsa elbette göstermeli" ("if the graph can show something the screen does right, of course it should"): Rehber's boxes that open on their own had to drop their `initialFocus`, because it held over the product's focus.

A state that `focus` names that is not a state of the flow, and a `whenGone`, an edge's or a node's, that is not a node of the page (or a node of its list that is not), keep the graph from loading; the schema takes a node's `whenGone` and `whenStays` only on a node that sends an event. `check` gives an error (`focus-not-shown`) where `focus` gives the focus to a node its state does not show (by `in` and `unless`; a replay reads `when`), a `returnsFocus` to a node no state the dialog closes into shows, unless each of those states shows a node of the edge's `whenGone` or has a `focus`, either of which gives the focus there as the node is gone (the error names those that have neither), a `whenGone` to a node no state the dialog closes into shows, or a node's own `whenGone` or `whenStays` to a node that no state its event leads to shows (from each state that shows the node, the states the flow stops in after its event, past states with `always`; past a step it starts, the states the step's outcomes lead to; and past a state entered by a transition that starts another flow (`starts`), the states that flow's answers lead to: its transitions on the events no node of the page sends); and one (`returns-focus-not-dialog`) where a `returnsFocus` starts at a node that is not a dialog. For a list, each node it lists is held so, at its place in the list, whether the list is a `returnsFocus`'s, a `whenGone` or a `focus.<state>`; for `opener`, each node that opens the dialog, and a dialog that no node opens is `focus-not-shown` too.

`check` gives an error (`event-unhandled`) where a node that sends an event (`emits`) is shown and enabled in a state that does not handle it: in a situation the checker reaches (§2), the state is in the node's `in` and not in its `unless`, its `when` holds, the state is not in its `disabledIn` (nor, for a field, in its `readOnlyIn`), its `disabledWhen` does not hold, no modal dialog makes it absent there (above), and the state has no transition on the event in its `on`. Pressing the node there sends an event after which the flow says nothing, such as a Save button left enabled while the save runs. Each state that shows such a node disables it or handles its event. Three are not held, by what §2 says of them: a node that sends `NAVIGATE`, the person leaving the page, which is always possible; an exit (`type: final`), which has no transitions, so what a node on its page does is outside the flow (a new run of it, or another flow); and a state with `always`, which is passed at once, so nothing is pressed there. It is given once per node and state, at the node; where the node's `when` or `disabledWhen` decides it, its notes give the way from a start to the first situation that shows it enabled, as for a broken assertion.

A node may be meant to stay usable while a step runs, such as a link to sign out beside a form being saved, or a plan's other buttons while a payment is taken: the app lets it be pressed, and acts on the press once the step is over. `duringStep: true` on the node says so, and its event is handled after the step: in a state that runs a step (`invoke`), the state need not handle it, and the state the step's outcome leads to does. So `check` holds, from each situation of the step that shows the node enabled, every situation its `DONE` and its `FAIL.<class>` lead to, past states with `always`: there the state handles the event, or shows the node disabled or not at all, or is an exit; or it runs a step of its own and shows the node enabled, and the press waits again, for that step's outcome, and is held where that leads. A step that leads back to one already walked is not walked twice. Where none of these holds, the error (`event-unhandled`) is given for the step's state, as before, and says the outcome and the state the press is left in; its notes give the way to that state through the step. In a state the person is in, and in a step whose state handles the event, the marker changes nothing. It is what UML 2.5.1 calls a deferred event (a State's `deferrableTrigger`): each state that runs a step defers the node's event, until the flow stops in one that does not. A replay does not press a node while a step runs: in the step's state it checks what the state shows, a marked node enabled as the graph shows it, and then waits for the step's outcome (§7, `call`), so the marker changes nothing a replay does. A node marked so is a warning of `check` (`during-step-unused`) where the marker can change nothing: no state that runs a step shows it, by `in` and `unless`, or every one that does disables it (`disabledIn`), or it sends `NAVIGATE`. On a node that sends no event the `schema` rule refuses it.

### Rules of the screens

Some of what makes a screen safe to use, and usable with a keyboard or a screen reader, can be read from the graph before there is any code. `check` holds each of these on every graph; `focus-not-shown` and `event-unhandled` (Focus, above) are two more of them. Each is an error at the node it is about.

**A dialog has a name** (`dialog-labelled`). A page node whose role is `dialog` or `alertdialog` has a `name`, as the dialog pattern of the ARIA Authoring Practices Guide asks: without one a screen reader says that a dialog opened and not which. Where the name is `{ labelledBy: <node> }`, that node is a `text` that is shown in every state that shows the dialog (by `in` and `unless`). A name of the catalog, or a `literal`, is a name too.

**A control has a name** (`accessible-name-missing`). A node of type `action` or `field` has a `text` or a `name`: with neither, a screen reader says "button" and not what it does, and a person who speaks to the computer has nothing to say. A button that shows only an icon has a `name`. The `name` wins where there are both, so an empty one (a `literal` of nothing, or of spaces) is no name even beside a `text`.

**A dialog that closes says where the focus goes** (`focus-return`). When a modal dialog closes, the element that had the focus is gone, and unless the app gives the focus to another, a keyboard starts again at the top of the page. So for each state a modal dialog closes into, one of the focus rules gives the focus to a node the state shows, by its `in` and `unless`: the node `returnsFocus` names, its `whenGone`, the `initialFocus` of a page that opens, or `focus.<state>`. It is given once per dialog and state. An exit (`type: final`) is not held, nor a dialog with `modal: false`; a `returnsFocus` that is wrong itself is given as `focus-not-shown` or `returns-focus-not-dialog` alone.

**A destructive action runs only once it is confirmed** (`destructive-needs-confirm`). `intent: destructive` marks the action that opens the question, such as Delete in a list; the node that answers it yes, in the dialog, has `intent: confirm`, and the one that answers no `intent: dismiss`. A `destructive` node has `emits`. `check` follows every way the flow takes after the node is pressed, and none may enter the action's step before a node with `intent: confirm` is pressed: not straight from the press, not by another button or event of the question, and not by its dismissal.

- The action's step is the one a confirmation leads to: a state that runs (`invoke`) an action of the domain that writes, or something external. A step before the question that only prepares it, such as one that counts what a deletion takes along, is not held. Where no way asks at all, the first step that may change something is the action's; an action of the domain that only reads changes nothing.
- A press is a confirmation where every action that can be pressed there and sends the event has `intent: confirm`. A field that sends the same event, as Enter in a form does, says no more than the button.
- A way ends at an exit, at the page the node is on, where what is pressed next is another action, and past what a dismissal leads to. A flow that is started (`starts`) or waited for (`invoke: { flow }`) is held by its own graph.
- The error's notes give the way from a start to the step, as for a broken assertion.

`check` cannot know that an action destroys something: an action without the mark is not held.

**Every node is shown in some situation** (`node-never-shown`). A node that no situation the flow reaches shows is a mistake in its `in` or its `when`, or is left from a screen that changed: it has no state (an empty `in`, or an `unless` that takes every state of it away), or its `when` holds in none of the situations of its states. A node whose states are all unreachable is not given, as each of those is `state-unreachable`. What a press opens that stays in its state, such as a disclosure, counts as opened wherever a transition opens it. A node that is written for a reason though nothing shows it says why: `neverShown: <why>`, such as the parts of a feature that is not built yet, or the words under a disclosure whose press the flow does not follow. `check` does not fail on it, and gives the same error if a situation shows it after all, so that the words never outlive what they say, as with a transition's `neverTaken` (§2).

**A rule of the graph's own** (`ui-rule`). `rules` says, in words, what the screens must keep. One that also says what it `holds` is checked:

| `holds` | What `check` holds |
|---|---|
| `no-default-confirm` | no page's `initialFocus` is an action whose `intent` is `confirm` or `destructive`, so that Enter, pressed as the page opens, runs nothing |
| `label-in-name` | where a node gives both a `text` and a `name`, the words of its text are in its name, side by side, in every locale, so that a person who speaks to the computer can say what they see (WCAG 2.2, 2.5.3 Label in Name). Case and punctuation do not count |

A rule without `holds` is for the reader, and no tool checks it.

### What a control holds, and pages without JavaScript

`value` is what a field holds when it is shown, until someone types in it. It takes the forms of a node's words except `labelledBy`: `{ key, params }` from the catalog, `{ literal }`, or `{ oneOf }`, and `{ literal: "" }` is an empty field. A replay compares it in each state that shows the field, up to the step at which its walk types in that field. `checked` says whether a control is checked, or for an `option` selected, in each state that shows it: an expression over the context there (§3), or `true` or `false`. A control someone checks during the flow is checked by an event, and the expression reads what that event's effect sets; one that the flow finds already checked is said over the context, such as the radio of the role a member already has (`checked: "role == 'admin'"`). A replay compares it in each state that shows the node. On a node drawn more than once (`repeat`, or words given as `oneOf`), `value` and `checked` hold for each control it draws; controls that differ are written as separate nodes, except the items of a repeat whose `checked` reads its row (`row.<field>`, below), such as the options of a radio group, one of which is chosen.

`disabledIn` lists the states in which a node is shown but disabled. `disabledWhen` disables it by what the context holds, in every state that shows it: a Continue button disabled until a VAT number is typed (`disabledWhen: "not vatGiven"`, where typing it is an event whose effect sets `vatGiven`), or until a box is ticked (`disabledWhen: "not accepted"`, beside the box's `checked: accepted`). A node is disabled where either says so. A replay compares it in each situation it stops in, from the context it has walked to there. A `disabledWhen` that does not parse, or names anything but a variable, a guard or `state`, keeps the graph from loading, as `checked` does, and so does such a `when`.

`readOnlyIn` lists the states in which a field is shown read-only: it keeps its value and can have the focus, and a person can read it and select its words but not change them. A disabled field cannot have the focus, is passed over by the keyboard, and is left out of what its form sends. So a form that is being sent keeps its fields read-only rather than disabled, and the focus stays where it was and what was typed stays readable: `readOnlyIn: [inviting]` on the address of an invitation being sent, beside its Send button's `disabledIn: [inviting]`. HTML says it with the `readonly` attribute of an `<input>` or a `<textarea>`, WAI-ARIA with `aria-readonly="true"`; both are the readonly property of the browser's accessibility tree, which a replay reads. A replay compares it in each situation it stops in, as it compares `disabledIn`: in a state of `readOnlyIn` the field is read-only and not disabled, and in another state that shows it, it is not read-only. Where its `disabledWhen` holds, the field is disabled, and only that is compared. A read-only field takes no input, so it sends no event there: `event-unhandled` (above) does not hold such a state to its event, and a tutorial that presses it there stops (`tutorial-mismatch`, §7). A field can be read-only where its role takes `aria-readonly` (WAI-ARIA 1.2: `checkbox`, `columnheader`, `combobox`, `grid`, `gridcell`, `listbox`, `radiogroup`, `rowheader`, `searchbox`, `slider`, `spinbutton`, `switch`, `textbox` and `treegrid`), or where it is a native date or time input (`native: date`, `time`, `datetime-local`, `month` or `week`). A state of `readOnlyIn` that is not a state of the flow, and a state that is in both `disabledIn` and `readOnlyIn`, keep the graph from loading. Decided on 30 Nov 2026.

`script` on a page says how much of it works without JavaScript. With `script: optional` the page and its actions work without it: its forms are posted and its links followed by the browser itself, and JavaScript only adds to them. With `script: actions` the page is drawn and can be read without JavaScript, as a page rendered on the server is, but its actions need it. Without `script` the page needs JavaScript, and the graph says nothing of it without. A replay with `--no-js` (§7) walks the flow a second time with JavaScript off. In a state whose page is `optional` it checks what the state shows, as on the first walk, and takes the next step there. In a state whose page is `actions` it checks what the state shows, and takes no step from it: the walk ends there, as it does where a step leads to a page without `script`.

While scripts do not run, an action of a page marked `actions` is not there, or it is there disabled and says why. A control that looks ready and does nothing when pressed, a dead button, does not meet this. The app may leave the control out of the page it draws on the server and add it when its script runs, or draw it disabled (`disabled`, or `aria-disabled="true"`) with an accessible description that gives the reason, such as that it needs JavaScript (a `<noscript>` note that `aria-describedby` points at). So in such a state the `--no-js` walk checks each action node the state shows (`type: action`): it is not visible, or it is disabled and its accessible description (Accessible Name and Description Computation 1.2) is not empty. One that is visible and enabled, or disabled with no description, is a mismatch.

`holds` says which field of the flow's domain (§5) a node holds: the value a text shows, such as a client's name in a heading, or the value a field takes, such as a password or an API key typed into it. It names an entity of the domain and one of its fields, `<Entity>.<field>`, as `references` names an entity. So the screens say where a value the domain marks with `sensitivity` is shown or typed, and a tool that records them knows what to keep out: a recording masks every node that holds a field whose `sensitivity` the binding's `mask` names, `credential` unless it says (§7). `check` holds each `holds` to the domain the flow names, found as for `invoke` (§5): an entity the domain does not have, a field the entity does not have, or a domain that is not found beside the flow, is an error (`holds-unknown`) at the `holds`; an entity none of whose files gives `fields` yet is not held to them. `maskedNodes(g, mask)` in `@delurio/cli/graph` names the nodes of a graph that a recording masks, in the order of `nodes`, for the binding's `mask` (`[credential]` when it is left out).

The `schema` rule refuses `value` on a node that is not a field, `checked` on a node of another role, `readOnlyIn` on a node that is not a field that can be read-only, `script` on a node that is not a page, and a node called `opener`. A `checked`, a `when` or a `disabledWhen` expression that does not parse, or names neither a variable, a guard nor `state`, keeps the graph from loading. A `value` from the catalog is held as a node's text is (`catalog-key-missing`, `sample-missing`).

### Tone

`tone` says how a node looks in a state, beside what it says: `neutral`, `info`, `success`, `warning` or `danger`. It is one word in every state that shows the node, `tone: danger`, or a map from words to expressions over the context (§3), `tone: { danger: "clock == 'lastFive'", warning: "clock == 'lastQuarter'" }`: in each situation the node takes the first word, in the order written, whose expression holds there, and no tone where none holds. An exam's countdown that turns red in its last five minutes is the second form. The words are those design systems share for the weight of a message: Bootstrap names its colours for it info, success, warning and danger, and Carbon its notifications info, success, warning and error; `neutral` is a tone that stands out from none of them. WAI-ARIA has none, as how a node looks is not in the accessibility tree: a tone changes neither a node's role nor its name, and neither `kit check` nor a replay reads it. So a tone is never all a node says (WCAG 2.2, 1.4.1 Use of Color): what it shows in a colour, its words say too, such as "5 minutes left", and where it matters to someone who does not see it, so does its role, as `alert` and `status` do. A `tone` expression that does not parse, or names anything but a variable, a guard or `state`, keeps the graph from loading, as `checked` does; a word that is not a tone is an error of the schema.

The page draws a fixed tone and names it among the node's annotations (`tone danger`). A map is named there as `tone danger when clock == 'lastFive'`, as `when` is, and the page, which draws each state once rather than each situation, draws it in no tone. The video stage draws the tone of the situation it shows: `renderStageScreen` in `@delurio/cli/wireframe` takes that situation's context as its sixth argument, a name and its value each, and picks the first word that holds; without it, only a fixed tone is drawn. The fixed components draw a tone as the class `wf-tone-<word>`, whose styles (`TONE_CSS` of the same module) a page adds only when a node of its flow has a tone; a kit draws it with its `{tone}` slot (§8).

### Rows of a repeat

A node with `repeat` stands for each item of its data. `samples` may give those items as rows, under the data's name: a list of maps, one per item, each holding the item's fields as strings, numbers or booleans.

```yaml
samples:
  question.options: [ { id: a, text: "Four" }, { id: b, text: "Three" } ]
nodes:
  options: { type: list, component: List, role: radiogroup, name: { labelledBy: question }, in: [answering] }
  option:
    type: field
    component: ListItem
    role: radio
    repeat: question.options
    text: { key: Exam.option, params: { option: row.text } }
    checked: "row.id == answer"
    in: [answering]
    emits: CHOOSE
```

Such a node is drawn once per row, in their order: on the page, on the tutorial stage, and in the screens `kit check` draws, which expect each element it draws (`index` counts them, as it counts a ListItem's texts). A param that reads `row.<field>` (`params: { option: row.text }`) fills its placeholder with that field of each row; where the row has no such field, the placeholder takes the sample of its name, as it does on every other node. Only a repeat node reads rows: a node drawn once has no row of its own, so its placeholders take the samples by their names even when its params name a field of some data. Without rows the node is drawn once, as before.

A repeat node's `checked` may read its row as well, `checked: "row.id == answer"`: which option of a radio group is chosen, by what the context holds. A page draws each state's screen once, for all the situations that show it, so it draws only `checked: true`. A screen drawn for one situation, as the tutorial stage draws each step, reads `checked` over that situation's context and each row (`renderStageScreen`'s `ctx` in `@delurio/cli/wireframe`). `row.<field>` in the `checked` of a node without `repeat` keeps the graph from loading, as any other name that is not a variable or a guard does.

A repeat node's `disabledWhen` may read the place of the row it is drawn for among the rows it draws: `repeat.first` and `repeat.last`, true in the first row and in the last, and `repeat.index`, the row's number, from 1. So a list whose rows can be moved says that the first row's Move up is disabled and the other rows' are not (`disabledWhen: repeat.first`), and the same of the last row's Move down (`disabledWhen: repeat.last`), beside what the context says (`disabledWhen: "saving or repeat.first"`). A replay checks such a node on each element its locator finds, in the order of the page: the first is row 1, and the last is the last row. A row's fields are not read there: the rows the samples give illustrate the screens, and which of the app's rows holds which value only the app's data says, while a row's place is on the page. The flow does not know how many rows the app draws, so a press may come from any of them: where `check` holds a node's event to the states that show it enabled (`event-unhandled`, above), a `disabledWhen` that reads the place disables the node in a situation only where it holds in every row. The place is read as unknown there, and `not`, `and` and `or` keep what the rest decides, as in Kleene's three-valued logic: `saving or repeat.first` disables it where `saving` holds, and `repeat.first` alone nowhere. `repeat.first`, `repeat.last` or `repeat.index` in the `disabledWhen` of a node without `repeat`, and `row.<field>` in any `disabledWhen`, keep the graph from loading.

A transition whose event a repeat node sends may set a variable from the row that was pressed: `effects: { choose: { set: { answer: row.id } } }`, the effect of the transition on `CHOOSE`. The flow alone does not say which row is pressed, and the sample rows illustrate the screens: they are not the app's data and never decide what the flow can reach. So the checker lets such a variable take any of its values, as `havoc` does (§2), whether the samples give rows or not, and every row the app may draw is among the situations it explores. A tutorial says which row it presses (`row`, §7), and takes the case that row gives.

Adjacent nodes, in the order of `nodes`, that share the same `repeat` are drawn as one row per item, side by side: the number of an entry in a list of questions beside its state, or the cells of a table's row. A List holds, besides the ListItems after it, the rows of the nodes after it that share a repeat: each row is one item of the list, and a ListItem that begins a row is that item, with the other nodes beside its words. A List whose role is `table` or `grid` draws its items row by row: the header cells after it (role `columnheader`) form its header row, and the rows of the repeat nodes after them are the table's rows. The first node that is none of these ends the list, as before. A lone repeat node outside a list is drawn once per row, as it was drawn once. With a kit each node keeps its own template, and the rows are drawn around them; a table's row is an element of role `row`, so a kit draws a table with elements of roles `table` and `cell` (`<div role="table">`), not with `<table>`, out of which the HTML parser moves the rows. The expected accessibility tree gives the same rows. Decided on 22 Nov 2026, with rows in the samples and `checked` and effects that read the row.

### Catalog

A JSON object from key to an ICU MessageFormat message: the syntax of the catalogs apps already keep (ICU, FormatJS, next-intl), so a captured catalog is copied as it is. The tools read each message as ICU's MessageFormat reads it, wherever they read one: the page and the tutorial stage draw it, `kit check` and a replay expect it, and `check` holds it. An argument takes its value from the node's `params`, which name sample or data values, by the argument's name (a sample, or a field of the row a repeat node is drawn for, Rows of a repeat, below):

- `{name}`, and an argument of ICU's other types that write one value (`{name, number}`, `{name, date, short}`; `time`, `spellout`, `ordinal`, `duration`), is the value as it is given: the sample's own words, as the screen is to show them, so the tools write no number or date in a locale's way.
- `{name, plural, ..}` chooses one of its cases by the value read as a number (digits, with a `-` and a fraction after a `.` or without): the case `=<n>` of that number, else the case of the number's plural category in the catalog's language, by the plural rules of CLDR (`zero`, `one`, `two`, `few`, `many`, `other`), else `other`. `offset:<n>` is taken from the number before its category is found, and a `#` in the chosen case is the number less the offset. `{name, selectordinal, ..}` is read the same way, by CLDR's ordinal rules (1st, 2nd, 3rd). So `{count, plural, one {# finding} other {# findings}}` says "1 finding" and "9 findings" in English.
- `{name, select, ..}` chooses the case named by the value, else `other`.

Every plural, selectordinal and select has an `other`. A message may hold arguments in its cases, and a `#` is the number only in a plural's own cases. An apostrophe quotes as in ICU (its default, `DOUBLE_OPTIONAL`): `''` is one apostrophe, and one before `{` or `}`, or before `#` in a plural's case, starts words that run to the next one, so `'{ navigate }'` is the words `{ navigate }`; any other apostrophe is itself, as in `Taha'nın`.

Each locale's catalog is read by its own language's rules, its language being the locale its file is named by: an English plural with `one` and `other`, a Polish one with `few` and `many` too, and a Turkish catalog that writes `{count} bulgu` with no plural at all say the same words, and `check` does not compare their cases. A case of a category the language never gives is never chosen. A walk knows some values (its binding's samples and data) and not others, and expects what a message shows from what it knows: the case a plural's number or a select's value chooses, and where it does not know it, any of the cases. A number it does not know, a plural's (its `#`) or a `number` argument's, is any number, as the samples and ICU write one: digits, after a sign or not, grouped by threes or not (`1,234`, `1.234`, `1 234`), with a fraction or not; any other value it does not know is any text. So a group of flows named `{count, plural, one {# flow} other {# flows}}` is told from a row named "Edit this flow". `catalogWords(g, key, values, locale)` in `@delurio/cli/graph` gives the words, or a regular expression that each form matches. Decided on 30 Nov 2026 ("CLI'da çoğul desteği"), as delurio's own panel said "1 findings".

`check` holds every message a screen uses to ICU MessageFormat: one that is not, such as an argument that is not closed, a plural with no `other`, an argument named by words with a space or a sign in them (`{"a": 1}`), or a type ICU's MessageFormat does not have (the deprecated `choice`), is an error (`catalog-message-invalid`) at its key in its catalog, in each locale's catalog, and the page draws it as words with its `{name}`s filled. Each argument a message names, in every one of its cases, is held to a sample value as a placeholder is (`sample-missing`, below), and so is a plural's value that is no number. MessageFormat 2 (Unicode, stable since CLDR 47) is read when an app's own catalog is written in it.

One file per locale; `ui.yaml` names the one the page uses (`catalog`), and `locales` lists every locale its screens are written in, each in a file of its own beside that one, `<locale>.json`. A `ui.yaml` that names no catalog, or names one that is not there or is not JSON, cannot be loaded. `check` holds every locale's catalog to the same words: a key that a screen uses (a node's `name`, `text` or `value`) and that a locale's catalog lacks is an error (`catalog-key-missing`) at the key in `ui.yaml`, and so is a locale of `locales` whose file is not there. A placeholder with no sample value (`sample-missing`) is looked for in the catalog `ui.yaml` names. A locale is a BCP 47 tag, in the file name (`en.json`, `tr.json`, `pt-BR.json`) and in `locales` and `locale`.

## 5. Domain (`kind: domain`)

```yaml
schema: delurio-graph/0
kind: domain
id: qauth.authorize
entities:
  Client:
    fields:
      id: { type: string }
      redirectUris: { type: array, items: { type: string, format: uri, pattern: "^https://" } }
      secret: { type: string, sensitivity: credential }
    lifecycle: [ "none -> active: ..." ]
  Consent:
    key: [userId, clientId]
    required: [userId, clientId, scopes]
    fields:
      userId: { type: string }
      clientId: { type: string, references: Client }
      scopes: { type: array, items: { type: string } }
policies:
  - { actor: end-user, needs: session, where: "...", read: [..], write: [Consent], do: [decide] }
actions:
  decide:
    route: POST /authorize/consent
    needs: session
    body: { type: object, required: [decision], properties: { decision: { enum: [allow, deny] } } }
    result: { returns: Consent }
    sideEffects: [audit:consent.decided]
    refusals: { CSRF_MISMATCH: { status: 403, redirect: never } }
invariants:
  - { id: redirect-uri-exact, rule: "...", spec: RFC 6749 §3.1.2.3 }
```

**The data.** An entity's `fields` give each field as a JSON Schema (2020-12), and `required` lists the fields that must be present: an entity is the JSON Schema `{ type: object, properties: <fields>, required: <required> }`. `null` is a type like any other: an optional time is `{ type: [string, "null"], format: date-time }`, and an enum that may be empty lists `null` among its values. A `body` or a `result` written out is a JSON Schema too. An entity may carry `examples`, JSON Schema's own keyword: records of it as the app keeps them, each an object of its fields (decided on 1 Nov 2026). delurio adds these keywords, which a JSON Schema validator leaves alone:

| Keyword | On | Meaning |
|---|---|---|
| `key` | an entity | the fields that identify it; `[id]` when left out |
| `references` | a field | it holds the key of another entity |
| `unique` | a field | `true`, or `case-insensitive` |
| `sensitivity` | a field | `credential`, `personal` or `internal`: what may be shown, logged or kept |
| `lifecycle` | an entity | its states, as `from -> to: why` sentences |
| `table` | an entity | the database table that holds it, with its schema's name where it has one (`auth.users`) |
| `refs` | an entity | its foreign keys by name: `fields` (its own), `target` (an entity), `targetFields` (where they are not the target's key), `cardinality` (`many-to-one`, `one-to-one`), `onDelete` and `onUpdate` in SQL's words |
| `indexes` | an entity | what is unique together or under a condition, by the index's name: `fields` (a field's name, or `{ sql }`), `unique`, `nullsNotDistinct`, `where` (its predicate, SQL) |
| `checks` | an entity | its check constraints by name, each its SQL |
| `column` | a field | where it is stored: the column's `name` and SQL `type`, its `default` and what it is `generated` from as SQL, and `setBy: app` where the application fills it in |

A capture may carry more words of its own on a field (`owner`, `note`, `editableBy`, `matching`, `opaque`). They are kept and compared, and no tool reads them.

An entity, an action, a refusal and an invariant may carry `note`: the author's own words, which no tool reads. An invariant the code does not keep is still written, with `holds: false` and the `finding` that reports it: the finding's id in the graph's report, such as `MS-7`. A capture describes the code, so the invariant says what should hold and the finding says where it does not. Decided on 25 Oct 2026.

**The API.** An action with a `route` (`METHOD /path`) is one OpenAPI 3.1 operation: its name is the `operationId`, `needs` its security requirement, `query` (a JSON Schema object) its query parameters, `body` its request body, `result` its response (`returns` an entity, a `redirect`, a `status`, or a JSON Schema), and each refusal one more response. When a refusal has a body, it is RFC 9457 problem details with the refusal code as its `type`. So a domain can be written out as an OpenAPI document, and an app that publishes its own is held to the graph by it (The app's OpenAPI documents, below). An action with `serverFn` is a server function (below), and an action with neither is a step inside the service. `needs`, `policies`, `sideEffects`, `refusals.<code>.redirect` and `invariants` are delurio's own: no standard says who may do what to which data, or what must always hold.

**Server functions.** Full-stack frameworks let a product's own pages call code on its server as if it were a function: TanStack Start's `createServerFn`, or React's server functions. The framework gives each one an address of its own and makes the call from the product's pages; it is not a public HTTP API, and nothing else is meant to call it. Such an action says so with `serverFn` and its HTTP method, `GET` or `POST`, in place of a route:

```yaml
actions:
  readNote: { serverFn: GET, needs: session, body: { type: object, required: [id] }, result: { returns: Note } }
  restoreNote: { serverFn: POST, needs: session, body: { type: object, required: [id] }, result: { returns: Note } }
```

- `GET` reads: it changes nothing, so the framework may call it ahead of time (a page's loader, a preload) or keep its answer. `POST` may write, and every server function that changes something is one.
- Its input is its `body`, whatever its method: a framework puts a `GET`'s input in the address under a name of its own, so a server function has no `query`. `needs`, `result`, `refusals` and `sideEffects` mean what they mean for a route. The function is reached over HTTP like any request, so what it `needs` is checked by the function itself, never only by the page that calls it.
- It is no OpenAPI operation: the document a domain is written out as leaves it out (below), and it has no `operationId`.
- An action has a route or `serverFn`, never both. An address that the browser itself opens, such as a link in an e-mail, a sign-in callback, or a link that sends the browser on to another site, keeps its `route` even when a server function answers it: the address is what is called, and others may link to it, so it is part of the API.

`check` gives an error (`server-fn-http`) at the `serverFn` of an action that also has a `route`, a `query` or an `operationId`, in whichever of the domain's files each is given, with a note where the other key is; a method other than `GET` or `POST` is a `schema` error. Decided on 12 Nov 2026.

This form was decided on 22 Oct 2026. Graphs captured before it may still give fields as `{ kind: text }`; they are converted when a tool first reads fields.

**Several files.** A domain may be split across the files of its directory: every `*.yaml` there that says `kind: domain` is a part of it (a file named for another kind, such as `flow.yaml`, never is). Each part starts with `schema`, `kind` and the domain's `id`, and the parts are read as one domain, `domain.yaml` first and then the others by name:

- maps merge key by key, at any depth: one file may give an entity's fields, and another add its actions or mark one of its fields `sensitivity: credential`;
- the lists `policies` and `invariants` join, in that order; an invariant's `id` is given once;
- any other value (a string, a number, `true`, a list such as `required` or `lifecycle`) is given in one file only.

A value given in two files is an error of `check` at the second one's line (`domain-twice`); so is a file whose id is not its directory's domain, and a domain whose files sit in two directories (`domain-place`). A split keeps a large domain one entity per file, and lets a part generated from the code ([#6](https://github.com/delurio-labs/delurio/issues/6)) and a part written by hand sit side by side (Generated from the code, below). Decided on 1 Nov 2026.

**Named schemas.** A domain may give JSON Schemas names of their own under `schemas`, for what is neither an entity nor one action's alone. A `body`, a `query`, a `result`, a field or another schema takes one with JSON Schema's own `$ref`, from the domain's root: `body: { $ref: "#/schemas/SignUp" }`. One that names no schema of the domain is an error (`schema-unknown`).

**Generated from the code** (decided on 25 Dec 2026, d-1225-77). Tables and request schemas are in the code already, and a hand copy of them drifts. `delurio extract` writes that part of a domain from the code: each Drizzle table (`drizzle-orm/pg-core`) an entity, each exported Zod 4 schema one of `schemas`. Which modules, and what their things are called, is said in `domain.extract.yaml` in the domain's directory:

```yaml
schema: delurio-graph/0
kind: domain-extract
id: shop
drizzle:
  modules: [libs/db/src/schema/*.ts]    # from the application's root; * is any part of a name, ** any folders
  casing: snake_case                    # only where the app gives drizzle() a casing
  strip: [shop_]                        # taken off the start of a table's and a column's name
  singular: true                        # shop_orders is Order; true when left out
  names: { shop_staff: Employee }       # an entity's name, by its table, where the rules give another
  refs: { shop_orders.placed_by: buyer }   # a ref's name, by its table and column
  except: [shop_migrations]             # tables left out
  types: { xid8: { type: string } }     # the JSON Schema of a column type delurio does not know
zod:
  modules: [apps/api/src/schemas/*.ts]
  names: { loginBody: SignIn }          # signUpSchema is SignUp by itself
  except: [internalSchema]
```

- It writes `entities.generated.yaml` and `schemas.generated.yaml` beside that file, each with a header that says so. They are parts of the domain like its others (Several files, above), so what the code does not say, a `sensitivity`, a `lifecycle`, an action, is written by hand in another file and merges with them; a value both give is `domain-twice`. An entity generated from a table has the table's fields: a field that another file adds to it is an error (`field-not-generated`), as its name is mistyped or the code no longer has it, and what it says, such as a `sensitivity`, would be on nothing. One that is written before its column says so, `planned: <why>` (Planned parts, below); what the app computes and no column holds belongs to the `result` of the action that gives it. The command overwrites no file that lacks its header. The same code gives the same bytes: entities, refs, indexes, checks and schemas are in the order of their names, fields in the order of the code.
- An entity's name is its table's, without what `strip` takes, singular, in PascalCase; a field's is its key in the code; a ref's its column's, without `_id`. Two things of one name, and a name in the file that the code has nothing for, stop the run.
- A field's JSON Schema is its value as the application holds it, written as JSON: a `timestamp` read as a `Date` is a `date-time`, a `bigint` an `integer`. `jsonb` takes any value, since the table does not say more. A field that is unique alone says `unique`; what is unique together, or under a condition, is one of `indexes`. An index that is neither unique nor partial is about speed and is left out.
- A schema is the input side: what a caller may send, before defaults and transforms. What JSON Schema cannot say is kept as far as it goes and marked where it is, `$comment: "unrepresentable: transform"` (or `refinement`, `preprocess`, `date`, ...), and stops nothing.
- `delurio extract --check` writes nothing: it prints the difference between the files and the code as a unified diff and exits 2 where there is any, 0 where there is none, and 1 where it could not run. A CI runs it beside `check`.

`extract` is the one command that runs the application's code, since a Drizzle table or a Zod schema is known only by loading it; `check`, `page`, `lsp` and the rest never do. It loads the modules in a Node of its own (26 or later, with the project's own `drizzle-orm` and `zod`) that has no environment variables, no network, no writes, no child processes, and reads only the application's folder. Node calls these permissions a guard against mistakes, not against malicious code: run it on code you would run the tests of. Node strips a module's types and does nothing more, so an `enum`, a `namespace` with values or a parameter property on the way (TypeScript's `erasableSyntaxOnly`) is refused with the file's name, and `paths` of a tsconfig are not known to it.

**Planned parts** (decided on 16 Nov 2026, d-1116-19). A domain gives its `status` once, so a captured domain, read from the code, cannot say `proposed` of the part that is written before its code: an action that no route answers yet, an entity that no table holds. Such an entity or action says `planned`, with why or where that is tracked, as a missing need says `missing` (§13):

```yaml
actions:
  registerInPerson:
    route: POST /lessons/{id}/in-person/registration
    planned: the second phase builds it (#12)
```

`planned` is on the entity or the action itself, wherever it is given in a split domain, so it says what is not built however the files are cut, and it goes when the part is built, where its `source:` comes. A field may say it too: it is how a file written by hand adds a field to an entity generated from the code (above), and once the generated file has the field, its `planned` is an error (`planned-built`). A planned entity or action names no code: one that gives both is an error of `check` at its `planned` (`planned-built`), with a note where its `source` is, so the mark cannot outlive the code. What a planned action holds (its refusals, its fields) is planned with it; a refusal of it that shared code already answers may still name that code. Any domain may give `planned`; in a domain that is `proposed` as a whole it says nothing more. A refusal or a policy cannot say it.

**The app's OpenAPI documents** (decided on 15 Dec 2026, d-1215-35). The graph says what the API is; an app that generates an OpenAPI document from its code, as FastAPI and NestJS do, says what its code does. `check` holds the one to the other in both directions, as anchors hold the graph to the code (§9): every route of the graph is an operation of the documents, and every operation of the documents is the route of an action. A domain names the documents at the top, each by a name of its own:

```yaml
# graphs/bridge/merchant.yaml
schema: delurio-graph/0
kind: domain
id: bridge
openapi:
  merchant: api/openapi/merchant.v1.json
actions:
  create_payment:
    route: POST /v1/payments
    needs: merchantKey
    body: { type: object, required: [amount], properties: { amount: { type: integer } } }
    result: { returns: Payment, status: 201 }
    refusals:
      AMOUNT_INVALID: { status: 422 }
```

- A document is a file of the application, read from its repository root as an anchor is (§9): JSON or YAML, OpenAPI 3.0 or 3.1. `openapi` is a map, so in a split domain each file may name its own documents (Several files, below). The graph still writes what it holds: a document is held to the graph, and is not read in its place.
- An action finds its operation by its route: the method, and the address, which is the path of the document's first server (`servers[0].url`; none is `/`) followed by the key of `paths`. A path parameter matches any other (`{id}` and `:id` alike), and their names are then held to be the same. An address that two documents both have is held in each.
- Only what the graph writes is held. An action that gives no `body` or no `result` is held by its route, its `operationId`, its refusals and its `needs`; a schema that gives no `format` is not held to the document's. A JSON Schema is compared by its `type`, `properties`, `required`, `enum` and `const`, `format` and `items`, after each `$ref`, of the document or to a schema of the domain, is read: `nullable: true` (OpenAPI 3.0), `anyOf` with `{ type: "null" }` (as Pydantic writes it) and a `type` or an `enum` that lists `null` say the same. `title`, `description`, `examples`, `default`, `x-` keys and delurio's own keywords are not compared.

| Rule | The graph | The documents |
|---|---|---|
| `openapi-unreadable` | a document `openapi` names | is there, is JSON or YAML, and is OpenAPI 3.0 or 3.1 |
| `openapi-route` | an action with a `route` that is not `planned` | have an operation at its method and address, its path parameters named the same |
| `openapi-planned-built` | an action that is `planned` | have no operation at its route yet: once one is built, take out `planned` |
| `openapi-operation-id` | the action's `operationId`, else its name | is the operation's `operationId`, when it gives one |
| `openapi-operation-unbound` | the domain's actions | have no operation that is not the route of one of them |
| `openapi-schema` | `body`; `query`; `result` as a JSON Schema, or the fields of the entity it `returns` | the request body; the query parameters, as an object of them; the success response (its `status`, else a 3xx for a `redirect`, else the first 2xx), each field of which is a field of the entity, of the same schema |
| `openapi-credential` | a field of `sensitivity: credential` of the entity a result `returns` | is not in the success response, unless it is `writeOnly` there |
| `openapi-refusal` | each refusal's `status` and code | the operation answers the status (as itself, `4XX` or `default`); where the response's problem details list their codes (an `enum` or a `const` of `type` or `code`), the refusal's code is among them and each of them is a refusal with that status; and each `4xx` the operation answers is the status of a refusal, the `422` FastAPI gives an operation that takes input included |
| `openapi-security` | `needs` | an action that needs something has a security requirement (the operation's, else the document's), and one that needs nothing has none, or one that may be met with nothing (`{}`) |

Each finding is in the file that gives what it is about, at its line: the route, the key, the refusal's `status`, or for an operation that no action has, the document's name in `openapi`. Each fails `--strict` from the release that first gives it, and only a domain that names a document is held at all. Which security scheme a word of `needs` stands for is not held. Under `--no-app` no document is opened, and they are counted with what else was not looked for (§10).

**Written out.** `delurio openapi <domain folder> [--output <file>]` writes the domain, all its files read as one, as an OpenAPI 3.1 document, as JSON; the same domain gives the same bytes. An action with a route that is not planned is an operation at it: its `operationId` is its own or its name, its path parameters are strings, its `query` its query parameters, its `body` the request body, its `result` the success response (its `status`, else `303` for a `redirect`, else `200`), the entity it `returns` by its schema in `components.schemas`. `needs` is a security requirement of a scheme of that name (a `needs` in words is made one name, each character a name cannot hold a `-`), written as HTTP bearer, since the graph does not say how the app takes it. The refusals with a status are one response each status, RFC 9457 problem details (`application/problem+json`) whose `type` lists their codes; those with none are the `default` response. Each entity is a schema of `components.schemas`: its fields as `properties` and its `required`, delurio's keywords as `x-delurio-<keyword>` (`column`, where it is stored, left out), a schema of `schemas` that something takes beside them (as `<name>Schema` where an entity has its name), and a field of `sensitivity: credential` is `writeOnly`, so no response gives it. An address that two actions share, as two apps of one domain may, is written once, for the first of them. The document so written binds back with nothing to report, but for such an address. What has no OpenAPI counterpart is left out: server functions, steps inside the service, planned actions, `policies`, `sideEffects`, `invariants` and a refusal's `redirect`.

`check` validates every file of a domain against its schema and reads its files as one, the `changes` rule (§4) reads its actions (one writes when the method of its route or its server function is not one that reads, `GET`, `HEAD`, `OPTIONS` or `TRACE`, the safe methods of RFC 9110 §9.2.1; when a policy lets someone `write` with it, or when it is a step inside the service that returns an entity; a call by a method that reads and that a policy lists writes only when it does more than record its call, §4), the revision diff compares it, anchors lock its `source:` keys, and the page of a flow that names it lists what each of its steps calls and how: an HTTP operation and its route, a server function and its method, or a step inside the service. `check` also reads the domain a flow names, and holds the names the flow gives to it (The names a flow gives, below). Checking secrets (`sensitivity`) is [#5](https://github.com/delurio-labs/delurio/issues/5); what a policy lets an actor do is held where a step names the actor (Actors, below). That a flow covers every API operation and page is held by the claims (§15).

**The names it gives.** A domain's names are its own: `check` holds each name a domain gives to what the domain has, all its files read as one, and gives each finding in the file that gives the name, at its line. An action's `result.returns`, and a `references` on a field of an entity or anywhere in a `body`, a `query`, a `result` or a refusal's `body`, name an entity of the domain, as the keywords above say; one that names no entity of it is an error (`entity-unknown`), and so is a ref's `target`. Where another domain among the graphs checked has an entity of that name, a note says where: a domain does not name another one's entities, and a large one is split across the files of its directory instead (Several files, above). So a name that only another domain has is an error too, with that note (decided on 16 Nov 2026, d-1116-13). An entity's `key` and `required`, the `fields` of its refs and its indexes, and a ref's `targetFields` in its target, name fields; one that is not a field of the entity is an error (`field-unknown`), and an entity none of whose files gives `fields` yet is not held to them. A policy's `do` names actions of the domain, and its `read` and `write` name entities; one that names what the domain does not have is an error (`policy-unknown`).

**The names a flow gives.** A flow's names are held to its domain as the domain's own are. A state's `invoke: { action }` names an action of the domain the flow names, and so does `failures.<state>.from`; one that names no action of it is an error (`invoke-unknown`), and so is a flow whose states invoke actions while the domain it names is not found beside it (under the nearest folder called `graphs`). Each class under `failures.<state>` lists codes of that action's `refusals` (§2), or transport codes (below); any other code is an error (`refusal-unknown`). A state that invokes an `external` or a `flow` is not held to the domain. Decided on 16 Nov 2026 (d-1116-10): these fail `--strict` from the release that first gives them, with no release in which they only warn.

**Actors.** The parties that act on a domain from outside it may be named under `actors`, each by an identifier (§1, Text), with its `kind`, a `title` in words, and a `note` if wanted. `kind` is one of the four a state's `by` gives (`human`, `ai`, `agent`, `ci`), or `system`: another program, such as a merchant's backend, a person's wallet app or the receiver of a webhook. An actor's name is none of the four. In a split domain, `actors` merges as every map does, so each file may give the actors of its part.

```yaml
actors:
  merchantBackend: { kind: system, title: the merchant's backend }
  merchantWebhook: { kind: system, title: the merchant's webhook receiver }
  wallet: { kind: system, title: the person's wallet app }
policies:
  - { actor: merchantBackend, needs: merchantKey, do: [createRequest, readResult, cancelRequest] }
  - { actor: wallet, do: [postPresentation] }
```

- A state's or a transition's `by` (§2) names one of the four kinds or an actor of the domain its flow names. A name that is neither is an error of `check` (`actor-unknown`), at the `by`; so is an actor named while the flow's domain is not found beside it. The page draws a step by an actor as a step of the actor's kind, a `system` in a box of its own, with the actor's title, and the revision diff says who by its title.
- A domain that gives `actors` names each policy's `actor` among them; one that is not is `policy-unknown`. A domain with no `actors` keeps its policies' actors in words, as before, and they are not held.
- A step by an actor is held to what the actor may do (`actor-not-allowed`). Where a state or a transition is `by` an actor, the request that actor sends is the action the step calls: the state's own `invoke: { action }`, and that of each state an event it sends leads to (`DONE` and the failures are the outcome of a call, which nobody sends). Where that action has a `route` or a `serverFn`, a policy for the actor lists it in `do`; one that does not is the error, at the `by`. A step inside the service (an action with neither) is the server's own, which no outside party calls, and is not held. The four kinds are not held, as nothing names which of a domain's policies is theirs.

Nothing else changes for a graph that gives no actors: its `by`s are the four kinds, and its `external`s and its policies' actors free names. Decided on 15 Dec 2026 (d-1215-36), for a bridge whose steps are taken by a merchant's backend and a person's wallet, which `by` could not name.

**Transport codes.** A call can fail without the action answering it with a code of its own: nothing comes back, or the server fails. Three codes stand for these failures, and a failure class may list them though the action has no refusal of that name:

| Code | The call fails because |
|---|---|
| `network` | no answer comes back: the address cannot be reached, the network is down, or the connection breaks before the answer |
| `timeout` | the answer does not come within the time the caller waits for it |
| `5xx` | the server answers with a status from 500 to 599 that is not one of the action's refusals: it failed, or it is not available |

They are the only ones. A failure that the action answers with a code of its own, such as a protocol's `server_error` or a service's `UNAVAILABLE`, is one of its refusals, as `UNAVAILABLE` and `server_error` are in `examples/qauth-authorize`. An action may also give a refusal one of these three names, and that refusal is then its own.

## 6. Navigation (`kind: nav`)

```yaml
kind: nav
schema: delurio-graph/0
id: shop-landing
title: Landing
status: captured
locale: tr
catalog: catalog/tr.json
summary: ...
frames: { site: { title: ..., menu: Footer } }
facts: { role: { values: [..], say: .. } }
sets: { staffRoles: [..] }
guards: { name: "<expression over facts>" }
personas: { visitor: { title, say, facts: { .. } } }
pages: { start: { route: /, title: <catalog key>, kind: screen, frame: site, source, opensFor, refusal, byAddress } }
entries: [ { from: <page> | frame:<frame> | [..], to: <page>, how: menu, label: <catalog key>, when, clicks, data, back } ]
goals: [ { id, say, page, for: [persona], within: <clicks> } ]
notModeled: [ "..." ]
```

- A **frame** is the chrome around a page (a menu, a top bar). An entry `from: frame:<f>` is on every page of that frame.
- A **page** has a `kind`: `screen`, `placeholder`, `missing`, `redirect` or `external`. `opensFor` is the guard under which it opens; `refusal` says in words how it says no. A page called `start` is required.
- A page's `route` is the path it opens at. In it, `{name}` stands for one segment of the path, a parameter (`:name` is read the same), and `{...name}` for any number of segments: a catch-all, the page that any other address below it lands on, such as `/{...path}` for the page that says nothing is there, or `/docs/{...slug}`.
- A page that nothing in the app links to, such as a sign-in page that another site sends people to or a page that any unknown address lands on, says `byAddress: true`: people open it by its address, typed or followed from outside the app, such as a link in an e-mail. A persona whom no way from `start` brings there reaches it so, with no clicks, and goes on from it by its entries; a page that only such a way reaches is counted from it. So such a page is not unreachable: the persona views, the navigation page and the revision diff say "by its address" where they give the way, and a way from `start`, where there is one, stays as it is. Decided on 16 Nov 2026 (d-1116-14).
- An **entry** is a way from page to page: `how` is `auto`, `menu`, `picker`, `user`, `link` or `button`; `when` is the guard under which it is offered; `data: true` means it needs an item to exist (a row to click).
- A **persona** is a fixed set of facts, so no search is needed: the tool works out each persona's view, menu and reachable pages, and checks every goal (the page is reached within the clicks).
- A `nav.yaml` may `extends` a generated `nav.extracted.yaml`: the generated pages and entries come first, and the hand-written file adds to them or overrides single fields.
- `source` says where a graph was read from: the application's `repo`, the `commit`, its `app` folder, the file of its `menu`, and `locales`, its message file or a list of every file it reads, `{locale}` standing for the locale in each path. `extract` says how the extractor reads the application: its `adapter`, the `names` and `titles` it gives pages, the `locales` it copies into the catalog, and `entries`, fields laid over a generated entry, which the hand-written file cannot change otherwise. `entries` is keyed by an entry's ends, as an entry is cited (`<from>-><to>`, followed by its `how` or its label where two share their ends), and gives `when`, `data`, `label`, `how`, `back` or `clicks`, or `skip: <why>` to leave the entry out.

## 7. Binding (`kind: binding`) and tutorial (`kind: tutorial`)

A **binding** ties a flow to a running app for replay and recording: `apps` (base addresses), `browser`, `data` (JSON or dotenv sources, read again after each command, secrets masked in reports), `vars` (values given in the binding), `signIn`, `accounts`, `scenarios` (each a `given` start, the account, the page to `open`, `setup` and `teardown`, `vars`, `javaScript: false` for a walk with JavaScript off, `enter`, the way the walk comes in, and `then`, how a step that leaves a variable to chance comes out; over HTTP, the `walks` it sends, the `request` it sends in place of the events', or `skip` with a reason), `events` (the actions that cause an event no node on screen sends), `effects` (the checks of what a step changes outside the screen), `states` (a URL glob or a text a state must show, the server `call` a step makes or a request the page makes, `storage`, what the page's storage holds, the account `as` whose screen it is, and `before` actions) and `nodes` (a locator for a node that role and name cannot find, or `before` actions such as opening a menu, in every state or by state, `count` for how many elements it finds, `near`, the element it is drawn beside, `draws`, another flow's screen it holds, or `skip` with a reason). It may `extends` a shared binding. An action is one of `goto`, `reload`, `click`, `fill`, `attach`, `key`, `waitUrl`, `waitText`, `waitResponse`, `run` (a command, with `expect`), `WebAuthn.addCredential` (a passkey for the browser), and any action may carry `as`; a `click`, a `fill` or an `attach` may be `optional`. A locator is `frame`, `role`, `name`, `text`, `label`, `testId`, `css`, `hasText`, `within`, `nth`; `nth` takes one of what the rest finds, from 0 for the first, and a negative one counts from the end, -1 for the last (the row a step has just added); `frame` is the CSS selector of the iframe the element is drawn in, such as a payment provider's hosted form, and is looked in first; a string between slashes is a regular expression.

`schemas/binding.schema.json` gives every key a replay reads, of a flow's binding and of a navigation graph's (one with `nav`, `setup`, `personas`, `frames`, `pages` or `entries`). `check` holds `binding.yaml`, a variant of it beside it named `binding.<variant>.yaml` (`binding.noSessions.yaml`), and a shared binding named `<name>.binding.yaml`, to it, as it holds every graph file to its kind's schema (rule `schema`): a key that is not one, such as a misspelt `scenarios` that a replay would pass over, a value of the wrong kind, an action with two verbs or none, `expect` without `run`, a state's `fail` without its `call`, and a `setup` that does more than run commands. A file that `extends` another may leave out what that one gives, so the schema asks only for `kind`. What the binding names in the graph, a state, an event, a node, a context variable, an account, is held to it when a replay loads the binding: `replay --check` loads it and plans its walks with no browser and no app.

**What a recording masks.** A recording, a video made from it, and a replay's screenshots never show the value of a node that holds a field whose `sensitivity` the binding's `mask` names (§4, `holds`; §5). `mask` is a list of the sensitivities `credential`, `personal` and `internal`; left out, it is `[credential]`. `mask: [credential, personal]` also keeps people's names and addresses out, for a recording made on an app whose data is real; `mask: []` masks nothing, for a tutorial filmed with an account and a password made up for it, whose fields it shows being filled. In every frame and every screenshot of a state that shows such a node, each element its locator finds is blurred, so that what it shows or what is typed into it cannot be read, whether or not the value came from the binding's `data`. A node that is not shown in a state is not looked for there. A recorder that cannot find such a node's element where its state shows it does not leave it unmasked: the step fails, as a node not found does.

`fill` types its value into a field. A native `<select>` cannot be typed in, so on one `fill` chooses the option whose visible text is the value; a value that no option shows fails the step, and the failure lists the options there are. `attach` gives a file input its files, in one of two forms. `attach: { <locator>, file: <path> | [<path>, ..] }` gives it fixtures, each a path relative to the binding's file and inside its folder: a path that is absolute, that climbs above the folder with `..`, that does so once its `{placeholders}` are filled in, or that is a link to a file outside the folder is refused. `attach: { <locator>, run: [<command>, <argument>, ..], fileName: <name>, mimeType: <media type> }` gives it what a helper writes to its standard output, as a file of that name: `run` is the command and its arguments, as a list, run with no shell, and the file's media type is `mimeType`, or else follows from the name's extension. Where the locator finds something other than an `<input type="file">`, such as a button drawn over a hidden input, the replay presses it and gives the files to the file chooser it opens.

`WebAuthn.addCredential: { rpId, credentialId, privateKey, userHandle, resident, signCount }` gives the browser it is done in a passkey, so that a walk can sign in by passkey (WebAuthn): a request of the app for one (`navigator.credentials.get()`) is answered by it, with no prompt. It is named after the command that does it, Add Credential of the WebDriver extension of the W3C's Web Authentication, which Chromium's DevTools Protocol calls `WebAuthn.addCredential`; the dot is part of the action's name, as it is of an event's (`FAIL.network`), so the action is written `{ WebAuthn.addCredential: { rpId, .. } }`. The first time a browser of the walk does it (the scenario's own, or an account's own browser by `as`), the replay adds a virtual authenticator to that browser: a platform authenticator (CTAP 2, transport `internal`) that keeps discoverable credentials, verifies the user, and answers each request at once, as a person who touches the sensor would. A passkey added to it stays as long as that browser does, and one with the `credentialId` of a passkey it already holds takes that one's place. `rpId` is the relying party id the passkey is for, a domain such as `id.example.test`, never an address with a scheme or a path. `credentialId` is the credential's id, `privateKey` its private key, an ECDSA P-256 key in PKCS #8, and `userHandle` the user handle it is kept for (WebAuthn's `user.id`), at most 64 bytes; each is written in base64url (RFC 4648 §5, without padding), as WebAuthn writes them. `resident`, `true` when it is left out, says that the passkey is a discoverable credential, found with no user named, which always has a user handle; `resident: false` is a credential the app names when it asks (`allowCredentials`), as a security key's is. `signCount` is the signature counter the passkey starts from; left out, it has none, and every assertion gives 0, as a passkey synced between devices does, so that a passkey added again on every walk is not taken for a copy. Each value may be a `{placeholder}` (below): the app's server must already hold the credential's public key, so the scenario's `setup` typically registers it there and writes the rest to a source of `data`. A report never shows the private key, wherever it was read from. A browser that has no virtual authenticator, such as one not built on Chromium (whose DevTools Protocol gives one, `WebAuthn.addVirtualAuthenticator` and `WebAuthn.addCredential`), fails the walk at the action, and the report says that the browser cannot hold a passkey: the walk never goes on without it, as a sign-in by passkey would then wait for a prompt that no one answers. A passkey the authenticator refuses, such as a private key that is not a P-256 key in PKCS #8, fails the step as any action that fails does. The `schema` rule refuses a `WebAuthn.addCredential` without `rpId`, `credentialId` or `privateKey`, a resident one without `userHandle`, an `rpId` with a `/`, a `:` or a space in it, a `credentialId`, `privateKey` or `userHandle` that is neither base64url nor holds a placeholder, a `userHandle` longer than 64 bytes, a `signCount` below 0, and any other key in it. Decided on 30 Nov 2026.

`as: <account>` on an action does it in that account's own browser, with its own cookies, opened and signed in the first time it is used: a step another person takes, such as a second member who approves or an invitee who accepts, is bound to actions `as` that person, and the walk goes on in the first browser after them. A state may carry `as` too: its screen is that person's, so it is checked, and its nodes are pressed, in their browser, while a state without `as` is the scenario's own account's. A state's `before: [actions]` runs when the walk reaches the state, before it is checked, such as that person opening the link an e-mail brought them. So a step another person takes after arriving by a mailed link is bound to its state: `as` the invitee, `before` opening the link. `effects: { <id>: [actions] }` checks what a step leaves outside the screen, such as an e-mail sent or a row written. `<id>` is an effect of the flow (§2) or an action of its domain (§5): the actions run after the walk takes a transition that applies that effect, or after a state that invokes that action ends with `DONE`. They are checks, typically a `run` with `expect` that reads a mail catcher's API or queries the database, and one that fails is a mismatch at that step.

`count: <number | "{data.path}">` on a node says how many elements its locator finds, as a number or a value of the binding's data: for a `repeat` node (§4), how many items it shows, and for any other node, how many there are, such as four radios and no fifth. Without it a `repeat` node shows at least one item, and more are accepted. `call: <url glob>` on a state names the server call its `invoke` makes. The replay holds the call until it has checked what the state shows, so a step in progress (its status, the controls in `disabledIn`) is seen as it is, and then lets it go; on a walk through `FAIL.<class>` it compares the call's HTTP status with the `status` of the refusals that the class stands for (§2, `failures`; §5). A state that invokes none of the flow's actions may name a `call` too: a request the page makes while the state is shown, such as one the browser sends to another server, or the one a script makes as the page loads. The replay holds it in the same way, until it has checked what the state shows, and then lets it go. `status` on it, a number or a list of numbers, is the HTTP status its answer has; an answer with another, or no such request while the walk is at the state, is a mismatch at that state. A recording holds the same calls and makes them fail as a replay does, from the same binding: a step that takes `FAIL.<class>` is filmed with its call made to fail as the state's `fail` says, and a step that shows a state whose call runs, such as a progress dialog read and its Cancel pressed while users are updated, is filmed with the call held until the step is over, then let go, or made to fail where the step gives the failure. A scenario with `javaScript: false` is walked with JavaScript off, through the pages marked `script` (§4).

A node's `before` is done before the node is pressed, such as opening the menu it sits in. It is a list of actions, done in every state that presses the node, or a map from states to such lists, where the node is reached another way in another state, such as a row's menu opened from the list and already open on the row's own page: `before: { listPage: [ { click: { role: button, name: Actions } } ], rowPage: [] }`. In a state the map names, its list is done; in a state it leaves out, nothing is. A key of the map that is not a state of the flow keeps the binding from loading.

`settle: { quiet, max, time }` says when a replay reads a screen: once the page has been still for `quiet` milliseconds (400), waiting for that at most `max` (the binding's `browser.timeout`, which it never passes). `time` says whose time the page lives in. `real`, the default, is the wall clock. `virtual` is the replay's own: between its waits the page's time follows real time, and while it waits for the page (to settle, for a node that may come late) it passes the page's idle time at once, its timers run, and no real time goes by while nothing the page draws from is in flight. A request in flight is waited for in real time. What the app does on its server (an AI's job, CI, something outside) still takes real time, so what may come late after such a step is waited for in real time. A page whose script waits for time inside one task (a loop on `performance.now()`) does not end in virtual time.

`optional: true` on a `click`, a `fill` or an `attach` says that the app may not ask for it, such as a notice shown on some visits only, closed before the walk goes on. Once the page is still (the binding's `settle`), the walk looks for the action's element once, without waiting for it further. Where it is there, the action is done as any other, and a failure of it, such as the element disabled or an option that a `<select>` does not have, fails the step. Where it is not there, the action is passed over and the walk goes on. A passed-over action is never silent: the step's report lists it as passed over, naming its locator. `optional` on any other action is an error of the schema.

`storage` on a state says what the page's storage holds when the state is checked: `session`, the tab's `sessionStorage`, and `local`, its `localStorage`, each of the origin of the page the state is shown on, in the browser whose screen it is (`as`). Each is a map from a key glob (`*` stands for any run of characters) to what the keys it matches hold. `absent` says that no key it matches is there, such as the values a page wrote into a form and was to clear (`storage: { session: { 'rehber:*': absent } }`); any other value says that a key it matches is there and that each key it matches holds that value: a text, its `{placeholders}` filled in, or a regular expression between slashes. A stored value that is the word absent itself is matched by `/^absent$/`. What does not hold is a mismatch at that state; a storage that the state does not name is not read.

`near: <locator>` on a node says where it is drawn: beside the element the locator finds, such as a guide's box drawn at the button it points to. In every state that shows the node, each element its own locator finds is at most 24 CSS pixels from the element that `near` finds, measured between their border boxes as the page lays them out: the shortest distance between the two boxes, 0 where they overlap or one holds the other. `near` finds one element; finding none or several, or a node drawn farther away, is a mismatch at that state.

`draws: { flow: <flow dir>, bind: <its binding>, given: { .. }, states: { <state>: <its state> } }` on a node says that it holds another flow's screen, drawn by something other than that flow's own page, such as a guide that draws an app's form in a dialog of its own. The node's own locator, which it then gives, finds the one element that holds the screen, and the node's own role, name and text are not checked. In each state that shows the node, the replay checks inside that element the nodes of the drawn flow's state that `states` maps the state to, or, for a state that `states` leaves out, of the drawn flow's first screen: its initial state, past the states it leaves by itself. Each is checked as a replay of that flow checks it (§4: its role, name and text, whether it is disabled, what a field holds and whether a control is checked), over the drawn flow's context that `given` gives, read from that flow's catalog in the walk's language, and found through `bind`'s `nodes` where it gives them; which node has the focus is the drawing flow's to say, and is not checked there. Under `--absent`, a node of the drawn flow that the state does not show is not visible inside the element. The paths are relative to the binding's file. A drawn flow that does not load, a key of `states` that is not a state of this flow or a value that is not one of the drawn flow's, and a `given` that names what is not a variable of the drawn flow, keep the binding from loading.

The binding's `data` is read when a walk starts, after its `setup`, and again after each `run`, so a command can hand the next action a value it has just written, such as the link or the code of an e-mail that it read from a mail catcher. A source whose file does not exist yet is allowed: the walk fails, naming the file, only when an action uses a value of it (`{<source>.<path>}`) while the file is still missing.

Each command a binding runs, a `run` action wherever it is or an `attach`'s helper, may run for 180 seconds. `commands: { timeout: <seconds> }` gives the binding's commands another time: more than 0 and at most 1800 (30 minutes), so that a time written in milliseconds (`180000`) is refused rather than waited for. A command that runs past its time is stopped with every process it started: they are sent SIGTERM, and whatever of them still runs 5 seconds later SIGKILL. It then fails as a command that exits with an error does, and the report says that it ran over its time. Work that takes longer, such as building the app or loading a whole copy of a database, belongs before the replay, not in a walk.

A `{placeholder}` in a binding's string, such as an address, a value an action types or a locator's name, is filled from the first of these that gives it: `{walk}`, the walk's own id; a variable of the scenario's `vars`, or a field of its account; an app of `apps`; a value of `data` (`{<source>.<path>}`); and `{locale}` and `{lang}`, the locale the browser runs in and its language alone (`tr-TR` and `tr`), which is the binding's `browser.locale`, the replay's `--locale`, or the language of the tutorial a recording is told in (below). So one `open: '{app}/{lang}/settings/users'` serves every language a flow is replayed or filmed in. A placeholder that none of these gives fails the walk at the action that uses it, and so does `{locale}` or `{lang}` where no locale is given.

A walk reads every screen in one language: the binding's `browser.locale`, a BCP 47 tag the browser is set to, or the replay's `--locale`. Each screen is checked against the flow's catalog of that language (§4), found by the whole tag first and then by its language alone: `tr-TR` reads `catalog/tr.json`, and `pt-BR` reads `pt-BR.json` before `pt.json`. Where the flow has no catalog of that locale, the app shows its pages in a language it has (a player, say, plays a video in the first language it was made in, and says so), and each screen is checked against the flow's catalog of the language the page itself is in: the `lang` of its root element (`<html lang>`), found the same way. A page with no `lang`, or in a language the flow has no catalog of either, is checked against the catalog `ui.yaml` names, and the report says so. A flow the walk enters (`enter`), a flow a node draws (`draws`) and a navigation graph are read in the walk's language, and have no such fallback: a locale one of them has no catalog of is refused. `--locale` may be given more than once: the walks are made in each locale, each with a report of its own. A walk keeps to its language: after a step that switches the app's language, the next screens are still read in the walk's; a walk read in its page's language reads the next screens in the language the page is in then. Without either, the screens are read against the catalog `ui.yaml` names. A recording runs the browser in the language its tutorial is told in (the tutorial's `locale`), as `--locale` runs a walk, and finds the app's nodes by the flow's catalog of that language, so that a tutorial told in English does not look for "Apply" on a page opened in Turkish. Where the binding's `browser.locale` is of the same language, it is kept, with its region; where the flow has no catalog in the tutorial's language, the app is filmed in the binding's locale, and the video tool says so. That a walk falls back on its page's language was decided on 30 Nov 2026.

`browser.ignoreHTTPSErrors: true` opens a page served with a certificate no authority signed, such as an app on a self-signed `https` origin in development; without it, such a page fails the walk.

What a person types, or what a scenario's `setup` put in place, the graph may leave to chance (`havoc`, §2), while on the app it is what the scenario made it. So a walk keeps, through a `havoc`, the value its scenario's `given` gives each variable that starts from any value: a refusal is walked from a scenario that types the invalid value, and a way that needs the value changed there is not bound from that scenario (it is listed as not bound), rather than walked from one that set up the opposite. A variable that starts from a fixed value takes the values the `havoc` allows, as in the graph.

A scenario's `then` says how a step that leaves a variable to chance comes out on its walks, where the app decides it, such as which step of a guide is its last, or what a dialog starts with each time it opens. It is a map from an effect whose `havoc` (§2) leaves a variable to chance, to one of two forms. A list, `then: { <effect>: [ { <variable>: <value>, .. }, .. ] }`, is read in order, one entry each time the walk takes a transition that applies that effect: with `then: { next: [ { lastStep: false }, { lastStep: true } ] }`, the first `next` leaves the guide short of its last step and the second brings it there. One entry, a map in place of the list, `then: { <effect>: { <variable>: <value>, .. } }`, holds every time the walk applies the effect, however often: with `then: { dialogOpens: { movingOff: false } }`, a source dialog opens on the source the project has each time it opens, the second time as the first. So it says what no list can of a step that a walk takes as often as its ways need, such as a dialog opened again after a refusal. An effect has one form or the other, as a key has one value. An entry gives values only to variables that the effect's `havoc` lists, each one of its values, and through that `havoc` those variables take them; a variable the entry leaves out, and every variable once a list has run out, keeps its value, as above. So a path is walked from the scenario only where each of its transitions agrees with the values the scenario gives, and one that needs other values is not bound from it, with that reason. A `then` that names an effect the flow does not have, a variable its `havoc` does not list, or a value that is not one of the variable's, keeps the binding from loading, and `check` gives an error (`binding-then`) at it in each binding beside the flow that binds it (`flow`). `thenEntry`, `thenEntries` and `thenProblems` in `@delurio/cli/graph` read a scenario's `then` as a replay does. The entry that holds every time was decided on 30 Nov 2026 ("Her açılışta geçen then").

Where several nodes on the screen send the event a step takes, such as two radios of one choice, the binding's `events.<EVENT>` says which is pressed, when it gives one; otherwise the first of them in `ui.yaml` that the state shows enabled is pressed.

The **replay** walks a flow on the app through its binding and checks each state it stops in: the nodes the graph shows there (their role, name and text, whether they are disabled, which one has the focus, what a field holds and whether a control is checked, §4), the state's `url` and `text`, and the `effects` of the step that led there. Where the node that has the focus yields (`yieldsFocus`, §4), the replay holds that the focus is on it, or else on an element that is neither the document's body nor the graph's own: one of its nodes, or one inside a page of it that the state before or the new one draws. `replay <flow dir> --bind <binding>` walks the main story (§2). `--to <state>` walks the shortest way to that state that the binding can drive. `--cover states` walks paths that together pass every reachable state, and `--cover transitions` paths that together take every reachable transition, from the binding's scenarios and through the steps it can drive (§2, `cover`). Under `--cover` every scenario of the binding is walked at least once. A path is walked from the first scenario, in the order of the file, that starts where it starts. A scenario that no path is walked from, as it starts where another does (the same `given`, with other data or another account) or reaches nothing the others do not, gets one walk of its own: of the paths that `cover` gives from its start alone, the one that covers the most, or its first screen when it can drive no step. That walk covers nothing new, and its id is that path's with the scenario's name. So one binding holds every scenario of a flow. `--scenario <name>`, given once or more, keeps the walks to those scenarios of the binding, with the other choices as they are (`--cover`, `--to`); a name the binding does not have is refused. The main story is walked from the scenario that starts where it starts, and when none of those given does, it is listed as not bound, with that reason. `--no-js` walks the pages marked `script` a second time with JavaScript off: those marked `optional` with their actions, those marked `actions` read only, their actions absent or disabled with a reason (§4). `--absent` also checks that a node the graph does not show in a state is not visible there; without it, the replay checks only what the graph shows, and a node it leaves out of a state may be there or not. A node that a modal dialog makes absent (§4) is not looked for either, and under `--absent` it is checked to be out of the accessibility tree, inert or not there, rather than out of sight. An exit may open another page of the same frame: another address, not only another `#fragment`, or a document loaded anew since the screen checked before it. There `--absent` leaves out what that page draws as well, and the step's report names what it left out: the frame's chrome, the nodes that the screen before showed outside every page node it showed (a menu, a bar, a sidebar beside the page's main content), and a node found by a landmark's role alone, such as a bare `role: main`, which matches the next page's own. A node of the flow's page that is still there, its heading, a field, its dialog, or a landmark found by its name, is still a mismatch, and on an exit that stays on the page nothing is left out. A state or a node that only missing needs are drawn as is planned, not built: every walk leaves it out, and the replay lists it with those needs (§13).

**A flow with no screen is replayed over HTTP**, with no browser: an HTTP endpoint, a token exchange, a redirect. Its binding's scenarios need no `open`, as no page is opened, and its events, its states' `before`, its effects and its scenarios' `setup` and `teardown` do two things only: `run` a command, and send a `request`. `request: { method, url, query, headers, form, json, body, follow }` sends one request: `method` is `GET` unless it says; `url` is the whole address, its app included (`{api}/oauth/token`), or a path from `/` on the binding's first app (`/oauth/token`), as a navigation graph's page is opened (§6); `query` and `headers` are maps of texts, and a parameter of `query` or of `form` that is a list is sent once for each of its values (`return_to=/a&return_to=/b`); the body is one of `form` (sent as `application/x-www-form-urlencoded`), `json` and `body` (a text, sent as it is); and every text in it is a `{placeholder}`. Each walk keeps its own cookies, as a browser keeps them: what an answer sets is sent with the walk's later requests to the same host and path, after the request's own `Cookie` header where it gives one, so a binding does not send a cookie back by hand. A redirect is not followed unless `follow: true`, so that a redirect is a state the walk sees: `/authorize` answering `302` to the app's callback is a state of the authorization flow.

`keep: { <name>: <where> }` beside a `request` or a `run` keeps a value for the walk's later steps, a `{<name>}` from then on. Of a request's answer, `<where>` is `status`, `location`, `location.query.<name>` (the `code` of a redirect), `header.<name>`, `cookie.<name>` (the cookie of that name the walk holds once the answer is in, whether this answer set it or one before), `body.<path>` (of its JSON), or `{ css, attribute }`: the first element of its HTML that the CSS selector finds, the value of its `attribute`, or its text where `attribute` is left out (`{ css: 'form input[name="csrf_token"]', attribute: value }`, the value a form posts back). Of a command, it is `stdout`, its output without the last line break. An answer that has none, such as a refusal, keeps nothing, and a later request that needs the value fails and says which answer did not have it. A name kept may not be an app's or a data source's; from the step that keeps it, it takes the place of a var of its name. `repeat: <n>` beside a `request` or a `run` does it that many times, a number or a `{placeholder}` that gives one (`repeat: "{loginRateLimit}"`, a rate limit used up before the walk). No report shows a value kept, nor any value of a dotenv source.

On a flow replayed over HTTP, a scenario's `as` names the account whose fields the walk's texts use (`{account.email}`), and the walk signs in only where the scenario says `signIn: true`: before its setup, by the binding's `signIn`, whose requests go with the walk's own cookies, so the session they open goes with its later requests. `vars`, of the binding or of a scenario (over the binding's, name by name), give values in the binding itself: a text, a number, true or false, or a map or a list of them (`vars: { pkce: { verifier: .., challenge: .. } }`, used as `{pkce.challenge}`). Each is filled where it is used, so a scenario's var may name a value its setup keeps (`resumePath: "{returnTo}"`), or give one that a walk which does not send the request keeping it needs (`csrfToken: anything`).

A scenario's `request` is merged over every request its walks' events send, and not over its setup's: `query`, `form`, `headers` and `json` key by key, any other key in the event's place, and a key set to `null` is left out (`request: { headers: { Authorization: null } }` sends none). It is how a scenario makes a guard true by what it sends: a wrong password, a token of another kind, a host the app does not know. `walks: [[<EVENT>, ..], ..]` lists a scenario's walks, each the events it sends in order from the scenario's start; the steps between that the server takes on its own (`always`, `DONE`) pass by themselves. It is for walks that planning would not tell apart, as they start where another scenario starts, such as a form posted with no page before it (`walks: [[SUBMIT]]`). A scenario that lists its walks is walked along them on every replay of the binding, beside the walks the replay plans, and no planned walk starts from it. `check` holds each walk to the flow (rule `binding-walks`): an event that no state of the flow takes, or that the binding's `events` do not bind, fails, and so does a `{<name>}` the binding keeps somewhere that a request of the walk uses before any step of it keeps it, unless a var gives it. `skip: <why>` keeps a scenario's start and says why no walk from it can be made on the app, such as a store that a replay cannot make fail: a walk planned from it is reported not bound, with the reason, and the scenario has no other key but `given`.

The app a replay drives is already running, and its settings and its data are the project's: they are set before the replay, by the job that starts the app, or by a setup's commands, such as emptying a cache before each walk. A scenario that needs the app with other settings starts its own by commands, or is skipped with why.

The walks are planned as on screens, from the same scenarios; each state the walk reaches that has a `response` (§2) is held to the answer of the walk's last request. `status` is a number, the same as the answer's, or a class such as `4xx`. `code` is found where the standards put it: the body's `error`, `code` or `type` (RFC 6749 §5.2; a problem type, RFC 9457, names the code by its fragment or its last segment), the `error` of the address the answer redirects to (RFC 6749 §4.1.2.1), or the `error` of `WWW-Authenticate` (RFC 6750 §3). `redirect`, an address or a path, is the answer's `Location`, its query aside, since it carries one-time values. Each header of `headers` is there, with the value given or that value with parameters after it (`text/html` is `text/html; charset=utf-8`). A `body` that is a map is the answer's JSON, field by field, and a field it has that the graph does not declare fails: its value is not shown, as it may be a token. A `body` that is a text is the answer's text. A `response` often says a value in words, such as `x-ratelimit-reset: the seconds until the window resets`: the binding's `states.<state>.response` gives the value the answer is held to, as a number, a text, or a regular expression between slashes (`{ headers: { x-ratelimit-reset: "/^\\d+$/" } }`), and `redirect` as an address glob; what it leaves out is read from the graph. A `status` or a `redirect` in words with no value from the binding is not bound. A state with no `response` is passed. A walk that meets an answer the graph does not give stops at that state, and the report names it, as a walk on screens stops at a screen that does not match; the report is the same.

A request whose method is not `GET`, `HEAD` or `OPTIONS` writes, and a replay that would send one refuses to start unless it is told that the app may take it (`--writes`): an app a replay creates users and clients in is never assumed to be a throwaway one. Replaying over HTTP was decided on 9 Dec 2026 ("delurio'ya bağlı olanlar delurio'da yapılıp bitmedi mi? bitmemişse delurio'ya bunlar için kartları açmamız gerek", d-1209-22).

`enter` says how a scenario's walk comes into the flow, after the scenario opens its page (`open`). `enter: { nav: <nav graph dir>, bind: <nav binding>, entry: <from>-><to> }` presses that entry of a navigation graph (§6), found as its own replay finds it (below), its menu opened first, and the address must become the route of the entry's page; `bind` may be left out when the entry's label alone finds it. `enter: { flow: <graph dir>, bind: <its binding>, given: { .. }, event: <EVENT> }` walks another flow from `given`, by the shortest way its binding can drive, to the transition on `<EVENT>` whose `starts` names this flow (§2, Several flows), and checks its screens on the way; what that `starts` hands over must be this scenario's own `given`. The paths are relative to the binding's file. On arrival the focus must be on the `initialFocus` of the entered flow's first screen, past its rules and server calls, and the flow's own walk then goes on from its initial state, so that every walk of the flow can begin where a person comes in.

A binding may tie a navigation graph (§6) to the app instead of a flow. It names the graph with `nav: <id>` in place of `flow`, has the keys a flow's binding has for the app (`root`, `commands`, `extends`, `apps`, `browser`, `data`, `signIn`, `accounts`), and gives `samples` for the `:params` of the routes; a page is opened at the first app and its route. Without `personas`, each persona of the graph signs in as the account named like it. `personas.<persona>: { as, setup }` lets one account stand for several personas: `as` names the account, and `setup`, commands (`run`) done before that persona's visits, gives the account the persona's facts, such as its role. A `setup` at the top, also commands only, runs once before the first persona, for instance to sign the people up. The other keys say where the replay finds what the graph names, and each may be left out. `frames.<frame>` gives `find`, the frame's chrome, where its `menu` entries are; `page`, where a page of the frame draws its own entries (`link`, `button`); and `user` and `picker`, each `{ open: [actions], find }`: what opens the person's menu or the switcher, and the open menu, where their entries are found. `pages.<page>` gives `refusal`, a locator for the words in which the page says no (the graph says them in prose, so a refusal is checked only with one); `shows`, what proves the page opened, absent when it refuses; `samples`, the `:params` of its route for this page, over the binding's own, so that two pages on one route open at items of their own (a revision in review and one decided); `serial`, the personas or accounts that open the page one at a time while their other visits go at once, for a page that holds something for one person at a time, such as an editor's lock: a visit that opens the page, or may follow an entry to it, waits until the persona before has left it; or `skip` with a reason. Proposed 30 Nov 2026 and approved 30 Nov 2026. `entries.<from>-><to>` is keyed by the entry's ends, as a code comment cites it (`N:<from>-><to>`), `<from>` being a page or `frame:<frame>`, followed by its `how` or its label key where two entries share their ends (`frame:workspace->start picker`). It gives a locator for the entry's element, where its label is not its accessible name or the entry needs an item (`data: true`); `skip` with a reason; or `follow`. Without a locator in the binding, an entry is found by its label, as the accessible name of what its `how` draws: a link (`menu`, `link`), a button (`button`) or a menu item (`user`, `picker`), in the frame's `find`, its `page` or the open menu.

`replay <nav graph dir> --bind <binding>` opens every page the binding can open, as every persona it binds, and checks what the graph says that persona meets there: the page stays at the address it was opened at, and it opens, or refuses where its `opensFor` does not hold (its `refusal` shown and its `shows` not); each bound frame's chrome is there on the frame's pages and absent on the others; and each entry of the page or of its frame is shown where its `when` holds for the persona and absent where it does not. An entry that needs an item is checked only where the binding gives its locator. `--persona <id>` and `--page <id>`, each given once or more, keep the walk to those personas and pages. `--follow` also takes each entry shown, once per persona, and checks that it lands on its page's route; a `button` acts, so it is taken only with `follow: true`, and `follow: false` keeps an entry from being taken at all (one that signs out or deletes). `--no-setup` skips the top-level `setup` and uses the people of the last run again. `--locale`, once or more, reads the pages in that language: the entries' labels from the navigation graph's catalog of it, found as a flow's is.

A pull request need not replay every flow: `affected` (§9) says which flows and navigation graphs a change touches, each with why, and a CI replays those.

**The gallery** (`gallery`). A flow's gallery is every state of it that has a screen, reached on the running app by the binding and captured in each theme at each width, scanned for WCAG 2.2 AA, and held to a picture of the same state that the project committed, its baseline. A state no walk reaches is reported as not reached, and one whose screen is not the graph's as different: neither counts as captured. `gallery` in a flow's binding says how it is taken; each key may be left out, and so may `gallery` itself:

| Key | What it says | Left out |
|---|---|---|
| `themes` | 1 to 8 themes: `light`, `dark`, or a map with a `name` (lower-case letters, digits and dashes, at most 32) and what the browser is set to: `colorScheme` (`light`, `dark`, `no-preference`), `forcedColors` (`active`, `none`), `contrast` (`more`, `no-preference`), and `htmlClass`, the classes `<html>` is given in an app whose theme is a class | `[light]` |
| `widths` | 1 to 8 window widths, in CSS pixels | `browser.width` |
| `height` | the window's height, in CSS pixels | `browser.height` |
| `fullPage` | `true` captures the whole page, `false` the window alone | `true` |
| `threshold` | how far a channel of a pixel's colour may move, from 0 to 1, before the pixel counts as changed | `0.1` |
| `maxDiffRatio` | the share of its pixels, from 0 to 1, that may have changed in a capture that is still its baseline's | `0` |
| `baseline` | the folder of the baselines, relative to the binding's file | `gallery/<flow id>` beside the binding |

```yaml
gallery:
  themes: [light, dark, { name: contrast, forcedColors: active }]
  widths: [390, 1280]
  baseline: ../baselines/shop.pay
```

A baseline is the file `<state>/<theme>-<width>.png` of that folder. The folder is inside the repository, every symbolic link on the way to it or in it followed; one that leads out is neither read nor written, and the gallery cannot run. No two flows have the same folder. A capture of another size than its baseline has changed, and one with no baseline is new; either fails the gallery until the baselines are updated. Updating them makes each capture its state's baseline once every flow asked for is walked, and takes away those of states, themes and widths the gallery no longer has; a state that was not captured keeps the ones it had. `delurio replay --gallery` takes a gallery (README.md, Replay the running app). `schemas/binding.schema.json` holds the key since 29 Dec 2026.

A **tutorial** is written against a flow: `title`, `audience`, `locale`, `appName`, `voice`, `stage`, the `scenario` (the starting context), and `steps`. A step is `intro`, `chapter`, `show <state>`, `cut <state>` or `cut { state, scenario, given }` (jump, through a scenario the binding names), `reveal`/`focus` (nodes), `press <node>`, `after`, `then`, `card { title, body }`, `end <state>` (the exit the flow ends at, or the screen the video closes on), and `say`. Every step is replayed on the flow, so a tutorial that no longer matches the graph stops at that step. `{word}` in `say` is a sample value or a node's visible text.

`then { <variable>: <value> }` says how a step comes out where an effect leaves it to chance (`havoc`, §2): what the host answered, what a folder held. Of the cases the step's transitions can take, the step takes the one in which these variables have these values. A step without `then` takes the model's first case, and a `then` that no case of the step matches stops the tutorial at that step. So a tutorial can go the way a person meets most, such as a host that lists their repositories, when the graph also allows every other answer.

`row: <n>` on a step that presses a repeat node (§4) says which of the node's sample rows it presses, counted from 1: `{ press: option, row: 2 }` presses the second option. Of the cases the press can take, the step takes the one in which each variable that the transition's effects set from the row (`row.<field>`) has that row's value. `check` stops the tutorial at that step (`tutorial-mismatch`) when `row` is not a whole number from 1, the step presses no node, the node has no `repeat`, the samples give it no rows or fewer than `n`, the row lacks a field the effects read, or no case of the press has the row's value, such as a value its variable does not have. A press on a repeat node without `row` takes the model's first case, as a step without `then` does.

A press, or an event a step gives with `after`, may lead into server steps, states with no screen, which pass on their own along their normal way (a transition with no event, then `DONE`) to the next screen. A state that moves on at once (`always`, §2) is passed in the same way, along the first of its transitions whose guard holds, whatever it shows, such as a form whose fields are checked while its Save is still drawn: the flow is never left there, so it is no screen a step shows. Where the event the step gives next with `after` (its first, after the press; the next in its list, after one of its events) is one that a server step on the way handles another way than its normal one, such as a failure (`FAIL.<class>`, §2) or a refusal, the walk may stop at that server step and take it there: `{ press: send, after: FAIL.network }` shows the screen a send that got no answer leads to, where the send's normal way ends on the screen that says it was sent. An opening card's (`intro`) first event is taken in the same way at the server steps the flow passes from its start, so a failure that comes before the first screen, such as a page whose data cannot be loaded, is given there. Of the places that handle the event, the screen the way ends on and then each server step on the way, the walk takes the first from which the step's events lead to the state the next step shows (its `show` or its `end`): where two server steps in a row each handle a failure, each to a screen of its own, such as a page that reads a registry and then a saved value, the tutorial shows either. Where none of them leads there, or the next step names no state, the event is taken at the screen when it handles it, else at the first server step that does. An event that neither the screen nor a server step on the way handles stops the tutorial (`tutorial-mismatch`). The video walks the flow the same way.

`cut: { state, scenario, given }` says which situation a cut jumps to, where its state alone leaves it open: `scenario`, the binding's scenario a recording reaches it through, and `given`, a value for each variable it names, such as `cut: { state: editing, given: { locked: false } }` for a user who is not locked. The step's words and checks are planned from that situation, and a recording films it there, so the two agree. `cut: <state>` takes the first situation the flow reaches in the state, with the nodes the step reveals shown, and a recording plans it where its binding reaches the state.

`at: <seconds>` on a step that presses a node says when the press comes, counted from the step's start. Without it, on a screen that shows a dialog (a node whose role is `dialog` or `alertdialog`, §4), the press comes once the step's `say` has been said, so that the dialog is read before the press closes it; elsewhere it comes early in the step. A step on a dialog's screen that focuses nothing shows the whole dialog: its title, its words and its buttons. Before a video is made, the video tool warns, on the narration's timings, of a dialog on screen for under 2 seconds, of one that no step focuses or shows whole, and of a press that closes a dialog while its step is still being said.

`stage` says what the video shows: the flow's screens (`screen`, the default), or its diagram (`diagram`), for a flow with no screens, such as two programs talking or a job in the background. On the diagram the camera goes from state to state, and the tutorial's own way is drawn as the story, whether or not it is the flow's `main` story; the diagram holds every transition, failures included. No state is passed on its own there: `show <state>` and `end <state>` walk the flow to their state along its normal way (a transition with no event, then `DONE`) and stop the tutorial when that way does not reach it, and every other event is given with `after`. `press`, `reveal` and `focus` point at nodes a diagram does not have, and stop it too. An `end` on the diagram needs no `card`; one it has is shown after the ending.

`check` reads the `tutorial.yaml` beside a flow and replays it on the flow as the video does, from the start its `scenario` gives: a value of its list for each variable that starts from any value, and none that differs from a fixed `initial`. On the screens, a step that shows no screen, or a state that moves on at once (above), passes on its own along its normal way (a transition with no event, then `DONE`), and one with no such way waits for an event given with `after`; on the diagram, `show` and `end` walk as above. A tutorial that no longer matches its flow is an error (`tutorial-mismatch`) that fails `--strict`, at the step where it stops: its `flow` is not the flow beside it; a step names a state, a node, an event, a variable or a value the graph does not have, or a `{word}` that is neither a sample value nor a node with visible text; `show` names a state the flow is not in; `cut` is neither a state nor `{ state, scenario, given }`, or names a state no reachable situation is in, with the values its `given` names and the nodes it `reveal`s shown (a `scenario` is the binding's, which `check` does not read: it narrows nothing there); `press` names a node the state does not show, or disables, or shows read-only, or that a modal dialog makes absent there (§4), or that sends no event the state handles; `after` names an event the state does not handle, nor a server step the step passes (above); `reveal` or `focus` names a node the step's screen does not show, or `focus` one shown only `when` something holds and not revealed; `end` names a state the flow is not in, or, given no state, the flow is not at an exit; or a `then` matches no case of its step. Every name is looked for on every step, and the steps are replayed once all are found.

A tutorial planned from the graph, such as the video tool's tutorials that together film every screen of a flow, says the graph's own words: the flow's `title`, a state's `title`, a transition's `say`. A `{name}` there is said as its sample value (§4, `samples`), or else as the bare name, such as an address in a title (`the user's form opens at form/{pk}`), and it no longer keeps the flow from being planned. `check` warns of each such name that neither a sample value nor a node gives (`prose-placeholder`), at the title or the transition that says it; the warning fails nothing, `--strict` included.

A video is an MP4 file. Its captions are WebVTT (`tutorial.vtt`, what an HTML `<track>` plays, with `tutorial.srt` beside it), and its chapters a WebVTT chapters track (`chapters.vtt`). Every video delurio publishes is marked as AI-made in three ways, none of which can be turned off: a first card that says the whole video is made with AI, an imperceptible watermark in the sound and the picture, and signed, time-stamped provenance metadata (C2PA). The watermark and the metadata are the machine-readable marking that Art. 50(2) of the EU AI Act asks of a system that generates synthetic audio and video, and the Commission's Code of Practice of 10 June 2026 describes. The disclosure is there because every voice is made from real people's recordings and may resemble one of them, which Art. 50(4) treats as a deep fake to disclose; a catalogue voice is no different from a cloned one in that, and delurio cannot tell which listener would recognise which voice (Taha, 24 Oct 2026: "Klon olmayan sesler de gerçek insan sesinden"). It opens the video, since Art. 50(5) asks for it at the latest at the first exposure, and no label is burnt into the picture after it (Taha, 25 Oct 2026: "en başta 'videonun tamamı' diye belirtip yazsak yetmez mi"); a clip cut from the middle loses the card but keeps the watermark and the metadata. A video's maker may draw its own mark in a corner of the picture, for the whole video. That mark is not the AI label, and neither is a draft's stamp (below): the first card is the disclosure, and nothing but that mark and the stamp is burnt into the picture. A lawyer is to confirm this reading. delurio's video tool adds both to every video it makes; the certificate that signs the metadata is not on the C2PA trust list yet.

A **draft** is a review copy of a video, made for the person who asked for it, and it is never published: no player, page or embed plays it. It keeps the first card and the watermark in the sound, and leaves out only the watermark in the picture. In its place a visible stamp on every frame shows the maker's mark, the word for draft in the video's language, the time of the frame in the video and the draft's id, and its signed metadata assert that it is a draft. A video published once its draft is approved carries all three marks, as every published video does, and no stamp.

### Coverage

A **coverage report** says, of each flow, the states and the transitions that passing walks reached: walks of a replay, or the project's own tests that drive the app and write what they passed. It is JSON, and has nothing else:

```json
{
  "schema": "delurio-coverage/0",
  "flows": {
    "example.signIn": {
      "states": ["choosing", "sending", "entering"],
      "transitions": ["choosing|EMAIL|0", "sending|SENT|0"]
    }
  }
}
```

A flow is named by its `id`; a transition as `cover` names it, `<state>|<event or always>|<alternative>`, the alternative's place in its list from 0. A replay writes one, `coverage.json` beside its report, of the walks that passed: a walk that failed reached nothing, not even the states it passed before the step that failed.

`delurio coverage <flow dir | graphs dir>... --report <file>...` reads one or more reports together and holds each flow under the folders to them: every state that a situation of the flow is in, and every transition one takes, from every start, as `check` walks it (§2), must be in a report. It prints, per flow, how many states and transitions were reached of how many, and names each one that was not. A flow that no report names reached nothing. What only missing needs are drawn as is left out (§13), as a replay takes no step into it, and so is what only a step into it leads to; the command lists those states as planned. A name a report gives that the flow does not have, as a report of another revision of it has, is said in a note and counts for nothing.

| Exit | Meaning |
|---|---|
| 0 | the reports reach every state and transition of every flow |
| 1 | a report is missing, is not JSON, has another `schema`, or has a key, a list or a name other than these; a folder holds no flow, or a flow does not load: never a pass |
| 2 | a state or a transition of a flow is in no report; each is named |

Decided on 9 Dec 2026 ([#4](https://github.com/delurio-labs/delurio/issues/4)), for a project's CI to fail on a state or a transition that no test reaches.

## 8. Kit (`kind: kit`)

A kit says how the components of `ui.yaml` look in one product: `tokens` and `dark` (design tokens files in the Design Tokens Format Module 2025.10 of the W3C Design Tokens Community Group), `css` (scoped to the screen), and per component a `template` with slots (`{text}`, `{name}`, `{intent}`, `{id}`, `{children}`, `{tone}`), flags (`{?disabled}..{/disabled}`, `named`, `conditional`, `checked`: a node whose `checked` is `true`), `roles`, `intents` and `tones`; and the kit's `tones` and `fonts`. A kit is data: nothing in it runs or is fetched. `kit check` proves that every node keeps the role, the name and the disabled state the graph expects.

**Tones.** A template's `{tone}` gives the node's tone (§4), as `{intent}` gives its intent. `tones` maps each tone to the word the slot gives: at the top of kit.yaml for every component, `tones: { danger: mds-text--danger, warning: mds-text--warning, default: "" }`, and in a component for its own, which it reads first. `default` is the word for a node without a tone, or whose map holds no word in the situation drawn. Without `tones` the slot gives the tone itself, `danger`, and nothing for a node without one. A kit that has `tones` gives an entry for every tone that a node drawn with a template that has `{tone}` may take, its fixed one or any of its map, whether or not the screen drawn shows it: one it lacks is drawn as `default`, and is an error of `check` (`kit-uncovered`), as an intent that `intents` lacks is. A template without `{tone}` draws no tone and is held to none. A key of `tones` that is neither a tone nor `default` keeps the kit from loading.

**Fonts.** As a kit fetches nothing, a font its CSS names is drawn only where the machine that draws the screens has it, unless the kit carries it. `fonts` lists the files it carries, `{ family, file, weight, style, unicodeRange }` each: `file` is a woff2, woff, ttf or otf file in the kit's folder, given relative to it; `weight` a number from 1 to 1000, a range of two (`100 900`, a variable font's), `normal` or `bold`; `style` `normal`, `italic` or `oblique`; `unicodeRange` the code points the file draws, as CSS writes them (`U+0000-00FF, U+0131`). The page and the video stage embed each file in an `@font-face`, as a data: URL, once whatever the number of screens. A font is carried only when its licence allows it to be embedded, as the SIL Open Font License does. A file is embedded when it is at most 2 MiB, and while the kit's files together are at most 8 MiB, which four variable fonts of about 1.5 MB each fit. A file that is not in the kit's folder (an absolute path, a path that climbs out of it with `..`, or a link to a file outside it) is not read; it, and one that is not there, is not a file, is not by its first bytes the format its name says, or is too large, is not embedded: an error of `check` (`kit-font`) at its entry, once however many flows draw with the kit, and a warning of `page`. An entry whose `family` is not a name a CSS string holds, or whose `weight`, `style` or `unicodeRange` is none of the above, keeps the kit from loading. `check` warns (`kit-font-unembedded`), once, of each family that the kit's CSS draws in first, the first of the stack a `font-family` or `font` declaration gives, through the custom properties it reads from the tokens or the CSS, that is neither a family of `fonts` nor a generic family (`serif`, `sans-serif`, `monospace`, `cursive`, `fantasy`, `system-ui`, `math`, `emoji`, `fangsong` and the `ui-` families): the screens are drawn in it only where the machine has it. The rest of a stack is its fallbacks, and is not held. `kitFamilies` in `@delurio/cli/kit` lists the families a kit carries, so that a tool that draws its screens in a browser can ask which it drew.

## 9. Source anchors

`source: <path>:<line>` on a state, a transition, a guard, a node, an entity or an action names the code that makes it true, relative to the application's repository root. A bare `<path>` anchors a whole file. In capture mode every element carries one; in create mode an element carries one when the code already exists. `check` reports a state of a captured flow that names no code (`source-missing`). An exit may leave it out: the transition into it names the code, and an exit such as the person leaving the page has no code of its own. So may a state that only missing needs name (§13), which is drawn before it is built.

**Every anchor resolves.** `check` holds every anchor to the code, wherever it is written: the file it names exists and is a file, and its line, when it names one, is within the file, from 1 to the file's last line. One that does not is an error (`source-unresolved`), at the anchor: a file that is not there, a folder, or a line past the file's end, as a writer's line number that was off gives. The path is read from the application's repository root, as a need's evidence is (§13): the folder `check --app` names, or else the folder `check` runs in, as a CI runs it at the root of the repository it checked out. An anchor of a navigation graph is read from that root too, whatever its `source.app` says; where the path is there under `source.app`, the finding says so. An anchor is a `source` that a graph file's schema gives as one (`sourceAnchor` in `schemas/`), in a flow, its screens, a navigation graph or a domain: a key `source` that means something else, such as a navigation graph's own `source`, a sample value or a field of a record, is none. A need's evidence is held by its own rule (`evidence-unresolved`, §13).

`anchors.lock.yaml`, generated beside the graph, records what each anchor pointed at (the line, its neighbours' hashes, the commit). The check finds every line again and says whether it is unchanged, moved, changed, gone or ambiguous.

**Citations in words.** A `path:line` in a graph's words (a `description`, a `say`, a `note`, a `rule`, a need's `missing`) is not an anchor: no tool keeps it in step with the code, and `anchors.lock.yaml` does not record it. It still cites the code, so `check` holds it to the code as a warning (`citation-unresolved`), which fails nothing: a file that is not there, or a line past its end. Words are not parsed, so only a token that reads as a path from the repository's root is looked at: a folder that the root has, any folders below it, a file with an extension, then `:` and the line, or a range `:<first>-<last>`, whose last line is held. `app/page.tsx:12`, which names no folder of the root, is not looked at, nor is an address or a comment. A sample value, a record of an entity and a need's evidence are not words.

**What a change touches.** `affected --base <ref>` says which graphs a change touches, so that a CI checks or replays only those. The change runs from the merge base of `<ref>` and `--head` to `--head`, or to the working tree with the files git does not ignore. Each graph it touches is listed with every reason it is touched, and each changed file that touches no graph is listed too. A change touches a graph by:

- its own files: any file in the graph's folder, its bindings and catalogs included. `viz/`, `video/` and `anchors.lock.yaml` are written by the tools and touch nothing, nor do a product's gaps (`needs.gaps.yaml`), its claims (`claims.yaml`), the baseline at the top of the graphs folder (`delurio.baseline.sarif`), a hidden file, or words for people (`.md`, `.mdx`, `.txt`, `.rst`, `LICENSE`, `NOTICE`).
- an anchor: a changed file that an anchor of the graph's files names. An anchor that names a line is touched when a hunk of the change covers that line on either side, or adds or removes lines right beside it: the reason is line-precise. An anchor that names a whole file, an anchor on a file that is added, deleted or renamed, and an anchor on a file whose changed lines are not known are touched at file level. An anchor of the domain touches the flows that invoke the action it is on; one on an entity, the flows that invoke an action naming the entity; one on a policy, the flows that invoke an action the policy lists; one on an invariant, the flows that invoke an action it names; any other, every flow of the domain. A citation in words is no anchor, and touches nothing.
- an OpenAPI document (§5): a changed file that a domain names in `openapi` is an anchor of the actions whose routes it has, at file level, and touches the flows that invoke them; one that cannot be read at the head touches every flow of the domain.
- its domain (§5): the flows that invoke an action the change adds, removes or changes, an action that names a changed entity or that a policy reading or writing it lists, an action that a changed policy lists, or an action that a changed invariant names. A change to another key of the domain (not its `title`, `summary`, `status`, `description`, `source`, `notes` or `decisions`) touches every flow of it, and so does a domain that is new or whose files before the change do not load.
- a binding (§7), anywhere in the repository: its graph. A change to a binding that others `extends` touches each graph they bind. A helper of a binding touches the binding's graph: a file that its commands (`run`), its data sources (`json`, `dotenv`) or its attachments (`file`) name, else a file in the binding's folder, else a file in the folder its commands run from (`root`). Each graph is given the closest of these ties only. A binding whose scenario `enter`s through a graph, or one of whose nodes `draws` a flow (§7, proposed on 23 Nov 2026), is touched when that graph's own files change.
- a shared file: a catalog or a kit that a graph names outside its own folder touches every graph that names it.

What is not known touches every graph, and the answer says why: the base or the head is not a commit, or the two have no merge base; the list of changed files was cut short; a graph file does not load; or a file in the graphs folder belongs to no graph. A file of a graph that the change removes touches nothing. `--all` touches every graph. `--json` gives the answer as `delurio-affected/0`: `base` (the merge base) and `head`, `all` (why every graph is touched, or null), `graphs` (each with its `id`, `dir`, `kind`, `reasons` and `bindings`, the repository's bindings of it; a reason has its `rule`, the changed `file`, `precision` for an anchor, and what it `say`s), `untouched` (how many graphs are not touched), `unmapped` (the changed files that touch no graph) and `changed` (how many files changed). `affected` exits 0 when it answers, and 1 when it cannot run: no `--base`, an option without its value, a folder that is not a git checkout, or a graphs folder outside it.

## 10. Checks and findings

| Exit | Meaning |
|---|---|
| 0 | the graph loads and, under `--strict`, nothing is wrong |
| 1 | the graph cannot be loaded: a YAML error, unsupported YAML (§1), an unknown state, an unknown name in an expression or one that does not parse, a non-exhaustive `always`, an unsupported construct, a `ui.yaml` that names no catalog or a catalog that is not there or not JSON (§4), or a project's file that cannot be read or pins a release that cannot be had (§14) |
| 2 | under `--strict`: an assertion is violated, a state no situation reaches or a state that is no exit and has no way out (§2), a catalog key is missing from a locale's catalog or a sample value from the samples, a component has no renderer, the kit does not cover a component or a tone or a font file it lists cannot be embedded (§8), the main story cannot be walked, the focus goes to a node that is not shown or a `returnsFocus` does not start at a dialog, a node is shown enabled in a state that does not handle its event, a dialog has no name or closes without saying where the focus goes, a destructive action runs with no confirmation, a node is never shown and does not say why, or a rule of the screens does not hold what it says (§4), a domain's files clash, a server function has what only a route has, a domain names an entity or a field it does not have, a policy names an action or an entity its domain does not have, or an actor it does not have where it gives `actors`, a `by` names neither a kind nor an actor of its flow's domain, a step by an actor calls an action that no policy for the actor lets it do, or a flow invokes an action its domain does not have, names a domain that is not found, or lists a failure code that is neither a refusal of its action nor a transport code, or a node holds a field its flow's domain does not have (§4), or a planned entity or action names its code, or a domain and the app's OpenAPI documents disagree (§5), a tutorial no longer matches its flow (§7), a state of a captured flow names no code or an anchor does not resolve (§9), or a need's evidence does not resolve, a need that is not missing names none, or a product's gaps and its needs disagree (§13), or the project's file has a key or a value its release does not take (§14) |

**Where the code is.** What a graph names of the application is read from the application's repository root: the folder `check --app <dir>` names, or else `check.app` of the project's file or that file's folder (§14), or else the folder `check` runs in, as a CI runs it at the root of the repository it checked out. That is every `source:` anchor and every citation in words (§9), a need's `source`, `test` and `setting`, a `scenario` whose binding is named by its path (§13), and the OpenAPI documents a domain names (§5). A check that has a project's graphs without its code, such as the panel's check of a graphs folder alone, says `--no-app`: none of these is looked for, and rather than a finding for each, the output says once how many were not, on a line before the summary in text and as a notification of the run (`toolExecutionNotifications`, at the level `note`) in SARIF, as `check examples --no-app` gives it:

```
delurio check: note: --no-app: 0 source anchors, 0 citations in words and 7 pieces of evidence name files of the application, which are not here, and were not looked for (SPEC.md §10)
```

Once a domain names an OpenAPI document, the documents are counted on the same line: `… 7 pieces of evidence and 4 OpenAPI documents name files of the application …`. So are the files the sources of the claims name (§15), once a product has claims.

Everything else is checked as before, the graph's own evidence included: a need's `state` and `node`, and a scenario of the flow's own `binding.yaml`. `--app` and `--no-app` are not given together.

A graph that cannot be loaded is a finding of the rule `load`, at its place: the file and the line of what it is about (the transition that goes to a state that does not exist, the guard that does not parse, the `catalog` of `ui.yaml`), or the line and column a parser gave. The other graphs are checked as usual.

**As text.** A finding is one line in the GNU error format, which compilers, editors and most CI logs read:

```
graphs/panel/nav/nav.yaml:42:5: error: the menu entry opens a page that refuses [menu-refused]
graphs/product/flow.yaml:88:7: note: step 2: CODE_CHANGED from developing, with replayed = false
```

`error` fails under `--strict` and `warning` does not; the `note` lines after a finding give its path or the places it relates to. A gap of a product (§13), and a changes note that a flow says is missing (§4), is a finding at the level `note`, which fails nothing. With `--baseline`, an error the base run had is printed as a `warning`, as it fails nothing, but a `load` error fails the run however often it was seen and is printed as an `error`. The summary on the last line counts the findings at the levels they are printed at; once a flow has needs, the gaps among them (§13); and the changes notes that flows say are missing (§4). On GitHub a problem matcher turns these lines into annotations on the pull request, at no cost and on pull requests from forks too.

**As SARIF.** `--format sarif` writes SARIF 2.1.0 (OASIS), which code scanning on GitHub, GitLab and Azure DevOps, SonarQube and the SARIF viewer for VS Code read. A finding of a graph fills every part of SARIF it has:

| delurio | SARIF |
|---|---|
| the tool, its version and every rule: id, title, description, help page, default level | `tool.driver` and its `rules` |
| a rule that stands for a WCAG success criterion | `taxonomies` (WCAG 2.2), linked from the rule by `relationships` |
| a finding: its rule, level, message, file, line and column | `result`: `ruleId`, `level`, `message`, `locations[0].physicalLocation` with its `region` |
| the graph element it is about: a state, a node, a page, an action | `logicalLocations`, e.g. `qauth.authorize/states/consent` |
| the guard or the assertion involved, the app code a `source:` names | `relatedLocations`; the graph's files under the base `SRCROOT`, the app's under `APPROOT` |
| the path that breaks an assertion, reaches a node shown enabled where its event is not handled, or runs a destructive action with no confirmation (§4): the start, each event, the context at each step, the steps inside an invoked flow | `codeFlows[].threadFlows[].locations`, with `state` for the context and `nestingLevel` for the invoked flow |
| the flow itself, and the path drawn on it | `run.graphs` and `result.graphTraversals` |
| the same finding in a later run, though its lines moved | `fingerprints` (`delurio/v1`: from the rule, the graph and the element, not the line) |
| a finding dismissed with a reason (`finding.triage`) | `suppressions`, with `justification` |
| a gap: a need that is missing and listed (§13), or a changes note that is missing (§4) | a `result` of the rule `need-gap`, or `changes-note-gap`, at `level: note` |
| new, unchanged or gone since a base run (`--baseline <file>`) | `baselineState` |
| a replay mismatch: the screenshot, the trace, the HTTP exchange | `attachments`, `webRequest`, `webResponse` |
| a mechanical fix, such as an anchor's new line | `fixes` |
| the finding's page in the panel; the issue it was sent to | `hostedViewerUri`; `workItemUris` |
| the files read, with their hashes; the repository and the commit | `artifacts`; `versionControlProvenance` |
| the exit code; a file that cannot be loaded; what `--no-app` did not look for | `invocations` with `exitCode`; a result of the rule `load` and a `toolExecutionNotification`; a `toolExecutionNotification` at `note` |
| which graph and which check, so that uploads stay apart | `automationDetails.id` |
| the messages in Turkish (`--locale tr`) | `run.language` and a `translations` component |

The same input gives the same bytes: no times, no random ids, results in a fixed order. Every file written is valid against the OASIS schema.

There is no other machine format: no JSON of delurio's own, and nothing that only one CI reads. A converter for a CI that reads neither (GitLab's Code Quality report, Bitbucket's Code Insights) is written when a customer needs it, outside the checker. The public, pinned, offline CLI that gives both outputs is `@delurio/cli`, built from this repository; what its first release left out is [#1](https://github.com/delurio-labs/delurio/issues/1).

## 11. Writing a graph

- Model the few cases that change behaviour; a guard over hundreds of permission codes is wrong.
- Quote a YAML list item that contains `: `, or YAML reads it as a map. Quote a value inside `{ }` that contains `, ` too, or YAML cuts it there and reads the rest as a key: `{ type: final, title: "Paid, and sent" }`.
- Say every rule that must hold as an assertion; do not leave it implied by the drawing.
- In capture mode, describe what the code does today: no new feature, no fix. An invariant the code breaks is modelled as the code has it and reported, not written as an assertion that fails.
- One process, one flow. A process that runs beside another starts it (`starts:`) or waits for it (`invoke: { flow }`).
- The graph files do not say which release of delurio holds them: `delurio.yaml` does, in one place (§14). `schema: delurio-graph/0` names the format, not a release.

## 12. The standards it builds on

Where a standard covers a part, delurio uses it rather than writing its own. Surveyed on 22 Oct 2026.

| Standard | Used for | How |
|---|---|---|
| YAML 1.2 | every graph file | as it is |
| JSON Schema 2020-12 | the fields of entities, bodies and results (§5); a schema of every kind of graph file, so that editors check and complete them (#1) | as it is, plus the keywords of §5 |
| OpenAPI 3.1 | an action with a route is an operation (§5); a server function is not | a domain is held to the app's documents (3.0 or 3.1) and written out as one (§5) |
| RFC 9457, problem details | the body of a refusal (§5) | as it is |
| RFC 8785, JSON Canonicalization Scheme | the digest of a clause (§16; approved 25 Dec 2026, d-1225-120) | as it is |
| SCXML (W3C, 2015) | what a flow means (§2) | a subset; export: #9 |
| WAI-ARIA 1.2, Accessible Name and Description Computation 1.2 | roles, names and checked states in `ui.yaml` (§4) | as they are |
| ARIA Authoring Practices Guide (W3C WAI) | where the focus goes when a dialog opens and closes (§4) | its dialog pattern, as it is |
| WCAG 2.2 | the UI rules (#4), and their taxonomy in SARIF (§10) | as it is |
| ICU MessageFormat; MessageFormat 2 | catalog messages (§4) | simple arguments today; MF2 when an app uses it |
| BCP 47 | locale names (§4) | as it is |
| Design Tokens Format Module 2025.10 (W3C community group) | kit tokens (§8) | as it is |
| WebVTT (W3C) | captions and chapters of videos (§7) | as it is; SRT beside it |
| C2PA and an imperceptible watermark | marking every AI-made video (§7), under Art. 50 of the EU AI Act | #12 |
| SARIF 2.1.0 (OASIS) | findings for machines (§10) | every part a finding has |
| GNU error format | findings as text (§10) | as it is |
| OAuth 2.0 and 2.1 (draft), RFC 9700, OpenID Connect Core, RP-Initiated Logout and Back-Channel Logout, the MCP authorization spec | signing in, signing out and agents' authority, through QAuth | cited with `spec:`, never written again |
| Model Context Protocol | the tools agents use | as it is |
| HTML custom elements | `<delurio-player>`, `<delurio-rehber>` | as they are |
| SPDX | the licence identifiers of the packages | as it is |
| Semantic Versioning | the versions of the CLI (#1) | as it is |

delurio's own, because no standard covers them: one graph whose flows, screens, pages and API are checked against each other; the checker and the guarantees it proves; the expression language (§3); navigation graphs (§6); bindings and tutorials (§7); source anchors (§9); needs and gaps (§13); the revision diff in words.

## 13. Needs and gaps

A flow draws what it does, and `world: open` (§2) leaves out the rest: what is not drawn is not ruled out. So nothing holds a product to what its users need: a feature that is missing is simply not drawn, and no check fails. A flow's needs are a closed list of what must exist for its users, each need with the evidence that it does, or with why it does not yet. The needs that are missing are the product's gaps, listed in one file. A product built in phases is so written whole, the phases to come included: its check passes while every gap is listed, and fails on a gap that is not, or on one that is met and still listed.

### A flow's needs (`kind: needs`)

```yaml
schema: delurio-graph/0
kind: needs
id: example.restoreNote
status: proposed
needs:
  - id: restore-from-its-page
    need: The owner of an archived note restores it from the note's own page, and it is active again.
    evidence:
      - state: restoring
      - node: restore
      - source: app/notes.js
        name: restoreNote
      - test: app/notes.test.js
        name: restores an archived note
      - scenario: owner
  - id: only-its-owner
    need: Only the note's owner reads and restores it; to anyone else it is no note at all.
    evidence:
      - source: app/notes.js:12
      - setting: NOTES_SESSION_SECRET
        in: .env.example
  - id: says-when-it-is-erased
    need: The page of an archived note says how long the note is kept before it is erased.
    evidence:
      - node: keptFor
    missing: archived notes are not erased yet; the second phase erases them
```

A flow's needs are in `needs.yaml`, in the flow's folder beside `flow.yaml`, and its `id` is the flow's. A need has:

| Key | Meaning |
|---|---|
| `id` | the need's id in its flow, kebab-case |
| `need` | what must exist, in a sentence of the graph's language, from the users' side: what they can do, or what they are told |
| `evidence` | what shows that it exists (below) |
| `missing` | that it does not exist yet, and why or where that is tracked: words, an issue, a finding's id |
| `note` | the author's own words, which no tool reads |

A need without `missing` is met, and its evidence names at least one thing outside the graph: a `source`, a `test`, a `scenario` or a `setting`. What the graph draws (`state`, `node`) says where the need is drawn, and alone shows nothing built. A need with `missing` is a gap. It may name evidence too: where it is drawn, and what exists of it so far.

A missing need's `state` and `node` name only what is not built yet: the states and the nodes that will be drawn for it, such as the page that is planned. A tool that walks the flow on the app leaves out every state and node that only missing needs name (below), so a built one named there would not be walked. A gap that is about something built, such as an error page that has no `<main>` yet, names it in its `need` or its `note` (`note: the error page, errorPage, has no main landmark`), not as its evidence. A state of a captured flow that names its code (`source:`, §9) is built, and `check` warns at a missing need's `state` that names one (`need-names-built`). A state of a captured flow that only missing needs name is not built: it names no code, and `source-missing` (§9) does not ask it for one (decided on 16 Nov 2026, d-1116-20). Needs are written from what the flow's users need, never from what the product does today, so a need the product does not meet yet is written all the same, with `missing`. A list is therefore `proposed` or `approved`, never `captured` (§1).

| Evidence | What it says | It resolves when |
|---|---|---|
| `source: <path>:<line>`, `source: <path>` | the code that makes the need true, an anchor as in §9 | the file exists and has that line; with `name`, the file holds the name |
| `test: <path>` | a test of the need | the file exists; with `name`, the file holds the test's name as it is written: in quotes, or a test function's name |
| `scenario: <scenario>` | a scenario of a binding (§7) that walks the need on the app | the binding exists, binds this flow, and has that scenario, its `extends` included; without `binding`, the binding is the flow's own `binding.yaml` |
| `state: <state>` | a state of the flow the need is drawn as | the flow has that state |
| `node: <node>` | a node of the flow's screens the need is drawn as | the flow's `ui.yaml` has that node |
| `setting: <NAME>` | an environment variable a deployment sets for the need | a line of the file `in` names sets it and is not commented out: `NAME=` or `export NAME=`, as a dotenv file has it, or `NAME:` or `- NAME=`, as the `environment` of a Compose file has it |

A `source` or a `test` may say what its file holds (`name`), and a `scenario` which binding it is in (`binding: <path>`); a `setting` names the file that sets it (`in: <path>`). A file holds a name when the name is in it and is not part of a longer word. Every path is relative to the application's repository root, as a `source:` anchor's is (§9): the folder `check --app` names, or else the folder `check` runs in, as a CI runs it at the root of the repository it checked out. Under `--no-app` (§10) the evidence that names a file by its path, a `source`, a `test`, a `setting` and a `scenario` with `binding`, is not looked for. A piece of evidence is of one kind; a need names as many as it has.

Evidence shows that something exists, not that it is right or that it passes. A test is run, and a scenario replayed, by the CI that runs them. Whoever writes and approves the list names only a test or a scenario that walks the need as its users meet it.

### A product's gaps (`kind: gaps`)

```yaml
schema: delurio-graph/0
kind: gaps
id: example.notes
gaps:
  example.restoreNote: [says-when-it-is-erased]
```

`needs.gaps.yaml` lists every need of a product's flows that says `missing`: under each flow's id, the ids of its needs. Its `id` is the product's. It sits at the root of the product's graphs, `graphs/needs.gaps.yaml`, and covers the flows under its folder: a flow's gaps are listed in the nearest `needs.gaps.yaml` in its folder or above it, up to the root of its repository (the first folder that holds `.git`).

### What the tools do with them

`check` reads every `needs.yaml` and `needs.gaps.yaml` under the folders it is given, validates each against its schema (`schema`), and holds them to each other and to what they name:

- `evidence-unresolved`, at a piece of evidence that does not resolve: a file that is not there, a line past the file's end, a name the file does not hold, a binding that is not there or binds another flow, a scenario it does not have, a state or a node the flow does not have, a setting no line of its file sets. So evidence that goes away takes its need with it.
- `need-no-evidence`, at a need that is not missing and whose evidence names only what the graph draws.
- `need-names-built`, a warning, at a missing need's `state` that names a state of a captured flow that names its code (`source:`), so is built.
- `need-unlisted`, at a need that is missing and that its gaps file does not list, or that has no gaps file above it.
- `gap-met`, at an entry of a gaps file whose need is met now; `gap-unknown`, at an entry that names a flow or a need that no `needs.yaml` under the file's folder has.
- `need-twice`, at a need whose id is given earlier in its file; `needs-place`, at a `needs.yaml` that is beside no flow, or whose `id` is not the id of the flow beside it.

Each but `need-names-built`, a warning, is an error, and fails `--strict` (exit 2). A gap that is listed fails nothing: it is a finding of its own, `need-gap`, at the need's `missing`, with its words, at the level `note` in text and in SARIF. Once a flow has needs, the summary line counts the gaps among them:

```
examples/notes/restore/needs.yaml:47:5: note: need says-when-it-is-erased is missing: archived notes are not erased yet; … [need-gap]
delurio check: 5 graphs, 0 errors, 0 warnings, 1 gap of 4 needs; exit 0
```

So the gaps only shrink on their own. A need that is met leaves the list, or `gap-met` fails; a need cannot become a gap unless the list says so, or `need-unlisted` fails. Each new gap is therefore a line added to `needs.gaps.yaml`, which the review of that change reads. With `--baseline` (§10), a gap the base run did not have is `new` in SARIF, and the summary says how many are new: `2 gaps of 4 needs (1 new)`.

A tool that walks a flow on the app leaves out what only missing needs are drawn as, rather than failing on it: the states and the nodes that a need with `missing` names as its evidence, and that no met need names. A replay (§7) takes no step into such a state: a walk that would ends before it, and `--cover` keeps no path to it. It does not look for such a node, and it lists what it left out with the needs' ids. A tutorial (§7) whose steps show such a state or node is not made into a video until those needs are met. `check` replays a tutorial on the flow itself, where the planned parts are drawn, and holds it as before. `planned` in `@delurio/cli/needs` gives the planned states and nodes of a flow, each with the needs it waits on.

A graph with no `needs.yaml` is checked as before. Decided on 15 Nov 2026.

## 14. The project's file (`delurio.yaml`)

*Decided 18 Dec 2026 (d-1217-108, "onayla"), proposed 17 Dec 2026.* A repository says which delurio its graphs are held to, and how they are checked,
in one file: `delurio.yaml`. It is the one place the version is written. The graph files do not say it, an editor's
settings, a CI line or a package.json do not repeat it, and every tool reads it from there: the CLI, the editor
(through `delurio init`), `delurio lsp` and the panel.

```yaml
# delurio.yaml
delurio: 0.27.0          # the exact release this repository's graphs are held to
graphs: [graphs]         # the graphs folders, from this file's folder
check:
  strict: true
  baseline: graphs/delurio.baseline.sarif
  app: .                 # where the code is (§10), from this file's folder; false: --no-app
page:
  kit: kits/acme
  locale: en
```

**The file.** YAML as a graph file is (§1: no anchors, aliases, tags or complex keys), held to
`schemas/config.schema.json` of the release it pins. It is read as data and nothing in it runs: a tool reads it without
running any of the repository's code. It is not a graph: `check` does not load it, though it sits in a graphs folder.

**Where it is.** A command looks for it from the folder it is given (the first graphs folder, or else the working
directory) upward, the nearest one winning, up to the folder that holds `.git` (a folder or a file) or the file
system's root. A repository has one, at its root; a monorepo whose products are held to different releases has one at
each product's root, and each holds for the folders under it. No file is found: the commands run as without it, with
their flags and their defaults, and nothing is pinned.

**Its keys.** Only `delurio` is required.

| Key | Value | Without it |
|---|---|---|
| `delurio` | the release, exact: `x.y.z`, with a pre-release after it if any (`1.0.0-rc.1`); no range, no tag, no path | (required) |
| `graphs` | a folder or a list of folders, from the file's folder | `graphs` |
| `check.strict` | `true` or `false`, as `--strict` | `false` |
| `check.baseline` | a SARIF file, from the file's folder, as `--baseline` | `<folder>/delurio.baseline.sarif` where it exists |
| `check.app` | a folder, from the file's folder, as `--app`; `false` as `--no-app` | the file's folder |
| `check.citations` | the files and folders whose citations of the graphs are held (§16; approved 25 Dec 2026, d-1225-120) | no code is read for citations |
| `page.kit`, `page.locale` | as `page --kit`, `page --locale` | as the flags' |

A flag given to a command wins over the file's key for that run, and folders given to it win over `graphs`. A key the
pinned release does not know is an error of the rule `config` at its line, as a mistyped key in a graph is; a file that
does not parse, or a `delurio` that is not one exact version, is a `load` error at its line, and no command runs on it.

**The version that runs.** Every release from this one on reads `delurio` before it does anything else. Where it names
another release, the command runs that release instead, with the same arguments, and its exit code is the command's:

- from the user's cache, `$XDG_CACHE_HOME/delurio/cli/<version>/` (`~/Library/Caches/delurio` on macOS,
  `%LOCALAPPDATA%\delurio` on Windows; `DELURIO_CACHE` moves it), and once a release is there no network is needed;
- or else it fetches it once from the GitHub release `v<version>` of delurio-labs/delurio over HTTPS: the binary of
  the platform, which every release since 0.11.0 carries, checked against that release's `SHA256SUMS` and, for a release
  after 0.29.0, against its attestation (`attestation.sigstore.json`: this repository's workflow built it, at the
  release's tag) before it is kept or run. `DELURIO_RELEASES` names a mirror with the same layout: a mirror belongs to a machine or an
  organisation, not to a project, so it is not a key of the file;
- a release that cannot be had (no network, no such release, none built for this platform, a checksum or an attestation
  that does not hold) runs nothing, never another version: exit 1, naming the file, its line, the release and why;
- a pinned release older than this one does not read the file: it is given the file's settings as flags.

Nothing of the repository runs: only a release's own binary, never a folder's `node_modules`. `--no-switch` runs the
delurio at hand instead, and says on stderr that it is not the pinned one:

```
delurio 0.28.0 runs here (--no-switch), but delurio.yaml:1 pins 0.27.0: its graphs are held to 0.27.0's rules
```

**How it is installed.** Once, in any way: the npm package `@delurio/cli` (`npx @delurio/cli check`, or a global
install), `cargo install`, a release's binary, or the container image. Whichever version that is, it runs the one the
repository pins, so a CI needs no version of its own and a repository needs no devDependency to check its graphs. A
package.json that still names `@delurio/cli` (a product that uses its JavaScript API) is not the pin; where it names an
exact version other than the file's, `check` says so in a note, since that product's API and its graphs' checker are
then two releases.

**The editor.** `delurio init [<graphs folder>...]` writes `delurio.yaml` where there is none: its own version, the
folders, `check.strict: true` and the baseline where the folder holds one. It never moves a pin that is written. It
writes the pinned release's schemas into `.delurio/schemas/`, adds `.delurio/` to `.gitignore`, and points VS Code's
`.vscode/settings.json` at them (`./.delurio/schemas/graph.schema.json`, `catalog.schema.json` and `config.schema.json`
for `delurio.yaml`), keeping its other settings and the patterns a delurio schema already has there: it adds only its own
that are missing. The settings name no version. In a repository where `.delurio/` exists, every command keeps
`.delurio/schemas/` the pinned release's, so the editor moves when the pin moves, offline once the release is in the
cache. `delurio lsp` reads the same file and puts its diagnostic on the `delurio` line when it does not serve the pinned
release.

**The panel.** The panel reads the file through the host's API, at the commit whose graphs it reads, nearest to the
project's graphs folder: it checks with the release `delurio` names and the baseline `check.baseline` names, and runs
nothing of the repository. A repository with no file is checked with the panel's own release, and the panel says so.

## 15. Claims: a flow for every operation and page

A graph that nobody drew fails no check. `claims.yaml`, at the root of a product's graphs, names what lists the product's API operations and pages, and gives each of them one entry: the flows that cover it, or why no flow does.

```yaml
schema: delurio-graph/0
kind: claims
id: shop
sources:
  api: { openapi: [api/openapi.json, api/admin.yaml] }   # one path or several, read as one API
  web: { tanstack: web/src/routeTree.gen.ts }
claims:
  api:
    POST /v1/sign-in: { flows: [shop.signIn] }
    GET /v1/notes/{id}: { resource: Note }
    GET /v1/keys: { stateless: the public keys }
    GET /v1/health: { system: the load balancer's health check }
    POST /v1/admin/import: { pending: { issue: 12, until: 2027-03-31 } }
  web:
    /sign-in: { flows: [shop.signIn] }
    /files/{...path}: { system: static files }
```

It covers the flows under its folder. A flow's claims file is the nearest at or above the flow's folder, up to the repository's root. A domain's file may be named `claims.yaml` too; its `kind` says which it is.

**Sources.** Each source has a name and one adapter, and its paths start from the application's root (§10):

- `openapi`: OpenAPI 3 documents, JSON or YAML, read as §5 reads them. An entry is `METHOD /path`, with the path of the document's first server in front.
- `tanstack`: the route tree TanStack Router generates (`routeTree.gen.ts`), read as text; nothing of it runs. Its routes are the paths a link may go to (`FileRoutesByTo`), so a layout is not one of its own. An entry is the path alone, as the tree gives no method, in the spelling of §6: `$id` is `{id}`, `$` is `{...path}` and `{-$locale}` is `{locale?}`.

Entries are compared without the names of their parameters. A source knows only what its files list: an address that an app's own server answers outside its route tree is in none, unless an OpenAPI document has it.

**Classes.** An entry has exactly one:

| Class | Meaning |
|---|---|
| `flows: [<flow id>, ..]` | these flows cover it, and each lists it back |
| `resource: <Entity>` | it reads or writes one entity of a domain and has no steps to draw |
| `stateless: <why>` | it answers the same whatever happened before |
| `system: <why>` | it is for machines or operations: a health check, metrics, static files |
| `pending: { issue, until }` | a flow is owed: the issue that tracks it and the day it is due. The day is for people; no check reads the clock |

A flow lists back what it covers in `claims` of its `flow.yaml`, by source: `claims: { api: ["POST /v1/sign-in"], web: [/sign-in] }`. An operation is also listed back by a flow that invokes the action whose `route` it is.

**What `check` holds:**

| Rule | Level | Fails when |
|---|---|---|
| `claims-source` | error | a source's file is not there or cannot be read; what that source lists is then not known, and its entries are not held to it |
| `claim-missing` | error | an operation or a page of a source has no entry |
| `claim-gone` | error | an entry is for something its source no longer has or cannot have, or its source is not in `sources` |
| `claim-twice` | error | two entries are for the same operation or page |
| `claim-flow-unknown` | error | an entry names a flow that is not under the file's folder |
| `claim-unlisted` | error | a flow that an entry names does not list it back, or a flow lists one that the claims do not give it |
| `claim-entity-unknown` | error | `resource` names an entity no domain has |
| `claim-pending` | note | never: each pending entry is a note, and the summary counts them, `3 pending claims` |

**What a change must answer.** `delurio claims [<graphs folder>...] --base <ref>` reads the change from the merge base of `<ref>` and `--head` (or the working tree), as `affected` does (§9), and fails on two things:

- `claim-pending-added`: an entry is pending that was not before the change. Pending entries only shrink. A claims file that is new, or that had no `sources` before, starts with the ones it has.
- `graph-untouched`: the change touches code that a `source:` of a graph names, as precisely as `affected` reads an anchor, and changes no file of that graph (a file the tools write and words for people do not count). A domain is held the same way, by its own files. Where the graph is still right, the change's description says so on a line of its own, with a reason of at least 10 characters:

```
Graph: unchanged — the handler only moved to its own function
```

`--description <file>` gives the description, as text or as the event GitHub gives a workflow (`"$GITHUB_EVENT_PATH"`, whose pull request's body is read). A line inside an HTML comment is a template's and says nothing. The line answers for every graph of the change, and never for a pending entry. `delurio claims` exits 0 when nothing is left to answer, 2 when something is, and 1 when it cannot say, such as when the base is not a commit (a CI's checkout needs the history: `fetch-depth: 0`) or a graph does not load. Decided on 25 Dec 2026.

## 16. Citations: naming a part of a graph from outside it

*Proposed 25 Dec 2026 and approved the same day (d-1225-120, "onayla").* Code, a test, a document or a pull request that does what a
graph says names the part it rests on: a **citation**. It names the part and never a line, so a line added to a graph
moves no citation. An anchor (§9) goes the other way, from a graph to the code.

```ts
// The Approve button is drawn only for one who may decide (F(review.approve) `mayDecide`), and the server
// refuses the rest itself (D:approveRevision.NOT_ALLOWED).
```

### How a citation is written

| Form | Cites | Example |
|---|---|---|
| `F(<flow>)` | a flow | `F(review.approve)` |
| `` F(<flow>) `<name>` `` | a part of the flow: a state, an event, a guard or an assertion; else a context variable, an effect, a node of its screens or a need | `` F(review.approve) `mayDecide` `` |
| `` F(<flow>) `<state>/<EVENT>` `` | what one state does on one event | `` F(account.close) `keeping/FAIL` `` |
| `` F(<flow>) `<variable>/<value>` `` | one value of a context variable | `` F(videos.produce) `tutorial/writing` `` |
| `D:<action>`, `D:<Entity>`, `D:<invariant>` | an action, an entity or an invariant of a domain | `D:acceptFinding`, `D:Finding`, `D:project-only-to-members` |
| `D:<action>.<REFUSAL>`, `D:<action>.policy` | one refusal of the action; the policies whose `do` lists it | `D:connectRepo.LIST_EXPIRED`, `D:startAiJob.policy` |
| `D:<Entity>.<field>`, `D:<Entity>.lifecycle` | a field of the entity; its lifecycle | `D:Finding.status`, `D:Finding.lifecycle` |
| `N:<page>` | a page of a navigation graph, or its guard, fact, persona, set or goal of that name | `N:account`, `N:canManage` |
| `N:frame:<frame>`, `N:<from>-><to>` | a frame; the entries from one page or frame to another | `N:frame:workspace`, `N:projectSettings->export` |
| `` F(<flow>) `<section>` ``, `D:<section>`, `N:<section>` | a top-level key of the graph, whole | `` F(repo.publish) `assertions` ``, `D:policies`, `N:entries` |

**Which graph.** A flow is named by its `id`, or by the end of it after a dot: `F(review.approve)` is
`delurio.review.approve`. An `id` that is the name given wins; an end that two flows share names neither, and more of
the `id` is written: `F(admin.client-sessions)`, not `F(client-sessions)`. `D:` and `N:` look in every domain and every
navigation graph of the project. A name that two of them have says which, the graph named as a flow is, with a `/` after
it: `N:desktop/settings` is the page `settings` of the navigation graph `delurio.desktop`. A citation may always say it.

**Which part.** A flow's name is looked for in this order, and the first that has it is cited: its states, events, guards
and assertions; its context variables; its effects; the nodes of its screens; its needs; its top-level keys. A flow
often gives one name to a state and the page that draws it, to a variable and the effect that sets it, or to an
assertion and the need it answers, and the bare name is then the flow's own part. The others are cited with the key they
are written under, `nodes/`, `needs/`, `context/` or `effects/`: `` F(review.approve) `nodes/revisionPage` ``. Only a name
that two of the first four have is ambiguous, and says which with `states/`, `events/`, `guards/` or `assertions/`:
`` F(sign-in) `guards/lockedOut` ``. Under `D:` and `N:`, an action, an entity and an invariant are told apart by how they
are spelled (§1, Text); a name that is still two things in one graph is ambiguous, and one of them is renamed.

**In a text.** A citation starts where no letter, digit, `_`, `$`, `.` or `-` stands before it, so `CSRF_TOKEN:x` holds
none. The name of a flow's part follows its flow after one space or one line break, in backticks; what else follows is
the writer's own words. Each citation names one part: of `` F(a.b) `one`, `two` `` only `one` is read, so the second is
written with its flow again. A name with a `*` in it, such as `` `FAIL.*` ``, is a pattern for the reader: its flow is
held, and the name is not. A form with its blank unfilled, `N:frame:<frame>`, cites nothing.

### Asking for a clause: `delurio cite`

A **clause** is a part of a graph that a citation names, but not a whole flow and not a section. `delurio cite` gives a
clause's text as the graph has it now, so that whoever writes the code reads the rule itself and not their memory of it.

```
$ delurio cite 'F(review.approve) `mayDecide`'
F(review.approve) `mayDecide`: a guard of delurio.review.approve
graphs/panel/review.approve/flow.yaml:216
text sha256:c2269453…b60fecac, as committed in a13c662d
steps: revisionPage

  mayDecide: "reviewer or (reader == 'author' and authorMay)"

reading kept for session 3d718ec2
```

`delurio cite <citation>... [--graphs <folder>]... [--session <id>] [--json]`

**What it takes.** One citation or more, each one argument. The backticks may be left out, as a shell runs what stands
between them: `delurio cite "F(review.approve) mayDecide"`. The graphs are the folders `--graphs` names, or else the
project's file's (§14), read from the working copy, unsaved edits of an editor not included.

**What it gives**, for each citation, in the order asked:

- the kind of the clause and the `id` of its graph;
- its place, the file and the line where it starts now: for finding it, never for citing it;
- its text: its own lines of the file, comments included, and for a node the messages its keys have in the catalog
  `ui.yaml` names. `D:<action>.policy`, an event with no state and an entry may be written in several places; each is
  given, with its place;
- its version: the digest of the text (below), and the commit the checkout is at where that commit has the same text;
  where it does not, `not committed`;
- the steps it leads to: a state itself; for an event the states that handle it; for a guard, an effect or a variable the
  states whose transitions use it, through another guard included; for a node the states that show it; for an assertion
  the states it names; for a need the states and nodes of its evidence; for an action, its refusals and its policy the
  states of every flow that invoke it. For anything else, or where none is found, `steps: none known`, and never a guess.

A whole flow or a section is given as an index: its title and the names of its parts by kind, with no text, and no
reading is kept.

**The digest** is the SHA-256 of the clause as data: its graph's `id`, its kind, its name and its value, as JSON in the
canonical form of RFC 8785 (JCS). So it changes when what the clause says changes, and not with a comment, a line moved,
a quote or an indent, nor with another part of the file. `source` anchors are left out of the value, as code that moves
changes no rule; a node's messages are part of it. A part the clause only names, as a state names its guards, is a clause
of its own with its own digest.

**The reading.** A citation written after a change looks the same as one the change was made on. So `cite` keeps that the
clause was read: the session, the graph, the kind, the name, the digest, and the time. It keeps no text, no command and
no file's content. The session is `--session`, or else `DELURIO_SESSION`, or else the variable by which an agent program
that delurio knows names its session (README.md lists them). With no session, as when a person asks in a terminal, no
reading is kept and nothing is missing. The record is in the person's own state folder on the machine, outside the
repository and readable by their account alone; delurio sends none of it anywhere, and a reading is erased after 90 days.
Its file is delurio's own and no part of this format. A reading shows that the clause was given to the session, not that
the change was decided by it.

A record that cannot be written stops nothing: the text is given, the last line says `reading not kept: <why>`, and the
exit is the same.

**`--json`** writes `delurio-cite/0`: `clauses`, one for each citation in order, each with `citation`, `graph`, `kind`,
`name`, `places` (`file`, `line`, `endLine`, `text`), `messages`, `digest`, `commit` (or null), `steps` (each `flow` and
`state`) and `read` (`kept`, and `why` where it is not); an index has `title` and `parts` in place of `digest`, `steps` and `read`.
One that is not given has `error` and `nearest`. `kind` is `step`, `event`, `guard`, `assertion`, `node`, `need`,
`variable`, `effect`, `action`, `refusal`, `policy`, `entity`, `field`, `lifecycle`, `invariant`, `page`, `frame`,
`entry`, `fact`, `persona`, `set` or `goal`; an index's is `flow` or `section`.

| Exit | Meaning |
|---|---|
| 0 | every citation is given, whether or not its reading was kept |
| 1 | it cannot run: no citation, no graphs, an unknown option, or a graph that a citation needs does not load. A graph that none needs is not loaded |
| 2 | a citation names nothing, or two things: it is said on stderr, with the names nearest to it or the spellings that tell the two apart; the others are given |

### What `check` holds

`check` holds a citation to the graphs: that what it names is there, and is one thing. It does not say that the code does
what the clause says; a replay, a test or a reviewer does.

**In code, where the project asks.** `check.citations` in `delurio.yaml` (§14) lists the files and folders whose
citations are held, from the file's folder; an entry that starts with `!` leaves its files out, such as a test that writes
wrong citations on purpose. Without it no code is read, since `F(x)` and `D:` mean other things in other projects:

```yaml
check:
  citations: [apps, libs, docs, "!libs/server/src/graph-citations.test.ts"]
```

Of a folder, the files git does not ignore are read, as text: strings and code are read as comments are. A file that is
not UTF-8 or is over 2 MiB is not read, and `check` says in a note how many it left out. An entry that is not there is an
error of the rule `config`. The graphs are all those of the project's file, whatever folders the run was given.

| Rule | In code | Fails when |
|---|---|---|
| `citation-unknown` | error | the citation names no graph, or no part of the graph it names; the message gives the nearest names |
| `citation-ambiguous` | error | the name is two graphs' or two parts'; the message gives the spelling of each |
| `citation-line` | error | it cites a line: `D:933`, `N:23-40`, `F(repo.publish):96` |

Each is given at the citation in its file, which in SARIF is under `APPROOT`, and fails `--strict`.

**In a graph's own words** (a `description`, a `say`, a `note`, a `rule`, a need's `missing`) a citation is read always,
with no setting, by the same three rules as warnings, which fail nothing, as a `path:line` there is (§9). A YAML comment
is not read.

Under `--no-app` (§10) the code is not here: its citations are not looked for, and the one line of `--no-app` says so. A
check of one part of a folder, as an editor runs while someone types, does not read them either; the whole folder's does.

`check` reads no record of readings: whether a session read a clause is no property of the graphs, and a CI has no
record. `affected` (§9) is unchanged: a changed file that cites a graph does not touch it.
