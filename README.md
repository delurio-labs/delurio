# delurio

The open checker and page of **delurio-graph/0**, a format for writing a product's flows, screens and API as one graph that people review in words, that is checked against the code, replayed on the real app and turned into tutorials. The format is [SPEC.md](SPEC.md).

`delurio` is the part a project's own CI runs. It reads graph files and nothing else: there is no account and no model, and no network but to fetch, once, the release a project pins. Only `delurio replay`, which has delurio's own engine walk the running app, needs delurio's service and a sign-in ([Replay the running app](#replay-the-running-app)); no other command does. It is written in Rust and ships as a binary, a container image and an npm package, all built from the same tag. [CHANGELOG.md](CHANGELOG.md) says what each release changed.

## Install

`delurio` is one program with no runtime of its own to install. Install it once, in any way, and run `delurio init` at
the root of a repository: the repository then pins the release its graphs are held to in one place, `delurio.yaml` (The
project's file, below), and whichever delurio runs there runs that release.

```sh
pnpm dlx @delurio/cli init # once: delurio.yaml and the editor's schemas; then: pnpm dlx @delurio/cli check
npx @delurio/cli init      # the same with npm
cargo install --locked --git https://github.com/delurio-labs/delurio --tag v<x.y.z> delurio   # then: delurio init, delurio check
```

or download the binary of your platform from the [releases](https://github.com/delurio-labs/delurio/releases) (Linux
x64 and arm64, glibc and musl; macOS arm64; Windows x64; each release lists their SHA-256 in `SHA256SUMS`), or
run the container image, pinned by its digest (the binary alone, `FROM scratch`):

```sh
docker run --rm -v "$PWD:/work" -w /work ghcr.io/delurio-labs/delurio@sha256:<digest> check graphs --strict
```

The npm package installs a prebuilt addon of your platform (one of the `@delurio/cli-<platform>` packages, chosen by
npm, with no install script) and needs Node 26 or later. A project needs no devDependency to check its graphs: `npx
@delurio/cli check` runs the release `delurio.yaml` pins, whichever version npx starts. With nothing installed, a bare
`delurio` is not a command. From 0.30.0 on, the npm package `delurio` is the same command line under its own name
(`alias/`: @delurio/cli at the same version), so `pnpm dlx delurio init` and `npx delurio check` work too.

Each of them can be checked against the release that built it:

- a binary: `sha256sum --check --ignore-missing SHA256SUMS`, with the release's `SHA256SUMS` beside it. After 0.29.0
  a release also says which workflow built it, at which tag:

  ```sh
  gh attestation verify <binary> --repo delurio-labs/delurio \
    --cert-identity https://github.com/delurio-labs/delurio/.github/workflows/release.yml@refs/tags/v<version>
  ```

- the npm packages carry npm provenance from the release workflow: `npm audit signatures` in the project that
  installed them;
- the image is signed with cosign by the repository's workflows:

  ```sh
  cosign verify ghcr.io/delurio-labs/delurio@sha256:<digest> \
    --certificate-oidc-issuer https://token.actions.githubusercontent.com \
    --certificate-identity-regexp '^https://github.com/delurio-labs/delurio/\.github/workflows/(release|image-sign)\.yml@'
  ```

## The project's file

`delurio.yaml`, at the repository's root, is the one place the release is written, with how the graphs are checked
(SPEC.md §14). The graph files do not say the release, and an editor's settings, a CI line or a package.json do not
repeat it. `delurio init` writes it where there is none:

```yaml
delurio: 0.33.0          # the exact release this repository's graphs are held to
graphs: [graphs]         # what check and page read when they are given no folder
check:
  strict: true           # as --strict
  baseline: graphs/delurio.baseline.sarif   # as --baseline; default: delurio.baseline.sarif beside the file
  app: .                 # as --app, the application's code; false: --no-app
  citations: [src, docs] # the files and folders whose citations of the graphs are held; none: no code is read
page:
  kit: kits/acme         # as --kit
  locale: en             # as --locale
```

Only `delurio` is required, and a flag given to a command wins over its key. A key the release does not know is an
error of the rule `config` at its line, which fails `--strict`; a file that is not YAML as a graph file is (SPEC.md §1),
or a `delurio` that is not one exact release, stops every command.

Every delurio from 0.27.0 on reads the file first, the nearest one from the folder it is given up to the repository's
root. Where it pins another release, the command runs that release with the same arguments and gives its exit code:

- from the user's cache, `~/.cache/delurio/cli/<version>/` (`$XDG_CACHE_HOME`; `~/Library/Caches/delurio` on macOS,
  `%LOCALAPPDATA%\delurio` on Windows; `DELURIO_CACHE` moves it), with no network once it is there;
- or else it fetches the binary of the platform once from the release's GitHub release, with `curl` over HTTPS, and
  keeps it only once it matches the release's `SHA256SUMS` and, for a release after 0.29.0, once its
  `attestation.sigstore.json` says that this repository's `release.yml` built it at the tag of that version.
  `DELURIO_RELEASES` names a mirror with the same layout, `<mirror>/v<version>/<asset>`, an HTTPS address or a folder,
  which holds that file too.

A release that cannot be had (no network, no such release, none for this platform, a checksum or an attestation that
does not hold) runs
nothing in its place: the command exits 1, naming the file, its line, the release and why. `--no-switch` runs the
delurio at hand instead, and says on stderr that it is not the pinned one. A release older than 0.27.0 does not read the
file, and is given its settings as flags. The container image holds the binary alone, with no `curl`: run the image of
the release the file pins.

So a CI needs no version of its own, and the pin moves in one place. A package.json that still names `@delurio/cli`, for
its JavaScript API (As a library), is not the pin; where it names another release than the file, `check` says so in a
note.

## Check every graph

```sh
npx @delurio/cli check                  # the folders and the settings of delurio.yaml
npx @delurio/cli check graphs --strict  # or the folders and flags given
```

Several folders may be given (`check graphs examples`); a graph under two of them is checked once.

- **Findings:** one line each, in the GNU error format that compilers, editors and CI logs read:

  ```
  graphs/billing/billing.payment/flow.yaml:176:7: error: restricted-only-when-retries-ran-out is broken: … [assertion-violated]
  graphs/billing/billing.payment/flow.yaml:176:7: note: start: role = manager, paid = false
  graphs/billing/billing.payment/flow.yaml:176:7: note: step 1: RETRIES_RAN_OUT
  ```

- **SARIF:** `--format sarif --output delurio.sarif` writes SARIF 2.1.0 for code scanning. The same input gives the same bytes.
- **Baseline:** `--baseline <sarif>` fails only on errors that are new since an earlier run; a graph that cannot be loaded fails it, new or not.

| Exit | Meaning |
|---|---|
| 0 | every graph loads, and under `--strict` nothing is wrong |
| 1 | a graph cannot be loaded, or is written for a newer format than this version reads |
| 2 | under `--strict`: a guarantee is broken, a state cannot be reached or has no way out, a catalog key is missing from a locale, a catalog message is not ICU MessageFormat or a sample is missing, the main story cannot be walked, a node is shown enabled where its event is not handled, a tutorial no longer matches its flow, a writing flow has no changes note, a domain names an entity or a field it does not have, a flow invokes an action or lists a failure code its domain does not have, a policy names one, a `source:` anchor names a file or a line that is not there, a need's evidence is not there or a product's gaps and its needs disagree… |

## What a product must have: needs and gaps

A flow draws what the product does and may leave the rest out, so a feature that is missing is simply not drawn. Beside the flow, `needs.yaml` lists what must exist for its users, as a closed list: each need names its evidence (the code, a test, a scenario of a binding that walks it, the states and nodes it is drawn as, a setting a deployment gives), or says that it is `missing`, and why. Every missing need of a product is listed in one file at the root of its graphs, `needs.gaps.yaml` (SPEC.md §13). [`examples/notes/restore/needs.yaml`](examples/notes/restore/needs.yaml) has three needs that are met and one gap.

```
examples/notes/restore/needs.yaml:47:5: note: need says-when-it-is-erased is missing: archived notes are not erased yet; … [need-gap]
delurio check: 5 graphs, 0 errors, 0 warnings, 1 gap of 4 needs; exit 0
```

`check --strict` fails where evidence names what is not there (a file, a line, a name, a scenario, a state, a node), where a missing need is not in the gaps, and where the gaps list a need that is met or that no flow has. A gap that is listed fails nothing: it is counted, and given as a note. So a product built in phases is written whole, the planned parts included, while its CI stays green, and the gaps only shrink: a need that is met must leave the list, and a new gap is a line added to it, which a review reads. Evidence paths, and every `source:` anchor, are relative to the repository root, the folder `check` runs in; `--app <dir>` names another, and `--no-app` checks the graphs without the code: what they name of it is not looked for, and the output says how much that was.

## A flow for every operation and page: claims

A feature nobody drew fails no check either. `claims.yaml`, at the root of a product's graphs, names its OpenAPI documents and the route trees TanStack Router generates, and gives each operation and page one entry: the flows that cover it, or a class that says why none does (`resource`, `stateless`, `system`, or `pending` with an issue and a day). `check` then fails on an operation or a page with no entry, on an entry for something that is gone, and on a flow that does not list its entry back (SPEC.md §15).

In a pull request, `claims --base` also fails on a pending entry the change adds, and on code that a graph names with `source:` and that changed while the graph did not:

```yaml
- uses: actions/checkout@v7
  with: { fetch-depth: 0 }
- run: npx @delurio/cli claims graphs --base "origin/$GITHUB_BASE_REF" --description "$GITHUB_EVENT_PATH"
```

Where the graph is still right, the pull request says so on a line of its description: `Graph: unchanged — <reason>`.

## A graph's page

```sh
npx @delurio/cli page examples/qauth-authorize --out viz/qauth-authorize
```

The page shows the flow in words: its main story, every way it ends, its guarantees and whether they hold, its screens as wireframes, what each step calls (an HTTP operation, a server function of the product's own pages, or a step inside the service), and its diagram, which opens fitted to the window and moves like a design tool's canvas (drag to move, Ctrl or ⌘ + scroll or a pinch to zoom, Shift+1 to fit). `examples/qauth-authorize` is a small graph to try it on.

Given a folder of graphs instead, it writes the page of every graph under it, each at its own path, and `index.html` listing them all with what their check found:

```sh
npx @delurio/cli page graphs --out viz
```

## Draw the screens with your product's look: a kit

A kit (SPEC.md §8) says how the components of `ui.yaml` look in one product, so that the page and the videos draw its screens as the product does rather than as plain wireframes. It is data, in a folder of its own: nothing in it runs or is fetched. [`examples/notes/kit`](examples/notes/kit) is a small kit to start from, which the screens of `examples/notes` are drawn with.

1. Copy `examples/notes/kit` beside your graphs (`graphs/kit/`) and give it your own `id` (lowercase letters, digits and dashes) and `title`.
2. Name it from each `ui.yaml` whose screens it draws, by its path from that graph's folder: `kit: ../kit`. `page --kit <path>` draws with another kit for one run, and `--kit none` draws the plain wireframes.
3. Put your design tokens in `tokens.json`, in the W3C Design Tokens format (2025.10): groups nest, a token has `$value`, `$type` is inherited from its group, and `"{color.accent}"` is an alias. Each token becomes a CSS custom property named by its path: `color.accent` is `--color-accent`, `font.size-body` is `--font-size-body`. `dark.json` gives the same names other values for a dark page; a name that `tokens.json` lacks is refused.
4. Write the CSS in `kit.css`, from the tokens. It is scoped to the drawn screen: `&` is the screen itself, a rule never reaches the rest of the page, `:root`, `html` and `body` are refused as they never match there, and only `@media`, `@supports` and `@container` may wrap rules. Nothing is fetched: `url()` takes only `data:` addresses.
5. Give each component its screens use a `template`, one HTML element or a few, filled per node:
   - slots: `{text}`, the node's visible text; `{name}`, its accessible name; `{id}`, the node's id; `{intent}`, the word `intents` gives its intent (`confirm`, `destructive`, `dismiss`, `secondary`, and `default` for a node with none); `{children}`, the items of a `List`; `{tone}`, the word `tones` gives the node's tone (`neutral`, `info`, `success`, `warning`, `danger`, and `default` for a node with none), from the component's `tones` or else the kit's own, at the top of `kit.yaml`;
   - flags, each a section that opens and closes in the same place: `{?disabled}..{/disabled}` where the node is disabled, `{!disabled}..{/disabled}` where it is not, `{?named}` where the graph gives an accessible name other than the visible text (so `aria-label="{name}"` goes inside it), and `{?conditional}` where the node shows only when a flag holds;
   - `roles`: a template of its own for a node whose ARIA role differs, such as a `Button` drawn as a link or a `ListItem` that is a checkbox or a radio;
   - a `List`'s and a `ListItem`'s template is one element, which the page marks with the node it draws.

   Templates take no `<script>`, `<style>`, `<iframe>`, `<form>` or event handler, and no address other than one inside the page (`#…`) or, for `src`, a `data:image`. Write the roles, names and disabled states the graph expects: a `<button>` for a button, a `<label>` around a field, `aria-label="{name}"` where it is named.

`Page` has no template: it is the screen itself, styled with `&`, and a dialog is a page node whose role is `dialog`, drawn as its screen. A component a screen uses that the kit has no template for, or an intent with no word in `intents`, is drawn with the fixed component and reported (`kit-uncovered`), which fails `--strict`. A kit that cannot be read, such as a template that is not well-formed or a token that refers to one no file defines, keeps every graph that names it from loading.

A kit fetches nothing, so the screens are drawn in the fonts its CSS names only where the machine that draws them has them installed, unless the kit carries them. List them in `fonts`, each a file in the kit's folder whose licence allows it to be embedded (the SIL Open Font License does), and the page and the video embed them:

```yaml
fonts:
  - { family: Instrument Sans, file: fonts/InstrumentSans.woff2, weight: "400 700" }
  - { family: Literata, file: fonts/Literata.woff2, weight: "200 900" }
```

A file is a woff2, woff, ttf or otf file of at most 2 MiB, and a kit's files are at most 8 MiB together. One that is not there, not in the kit's folder, or not a font is an error of `check` (`kit-font`); a family the kit's CSS draws in first that it does not carry is a warning (`kit-font-unembedded`), SPEC.md §8.

## Write a graph in an editor

The npm package ships a JSON Schema (2020-12) for each kind of graph file in `schemas/`: `flow`, `ui`, `nav` (also `nav.extracted.yaml`), `domain`, `catalog`, `needs`, `gaps` (`needs.gaps.yaml`), `claims` (`claims.yaml`) and `binding` (`binding.yaml` and a shared `<name>.binding.yaml`), and `graph.schema.json`, which holds any YAML graph file to the schema of the kind its `kind` names. With them an editor completes keys, explains each one from SPEC.md on hover, and marks a typo, a value of the wrong kind, or a title cut short by a comma inside `{ }`.

The editor has to be told which files they are. Told nothing, VS Code's YAML extension takes a schema from SchemaStore by the file's name or its folder: every `flow.yaml` is then held to Estuary Flow's catalog ("Property states is not allowed"), and a graph in a folder named `tasks`, `profiles` or `policies` to another tool's schema. A schema the workspace names in `yaml.schemas` wins over SchemaStore's. `delurio init` tells it: it writes the schemas of the release `delurio.yaml` pins into `.delurio/schemas/`, adds `.delurio/` to `.gitignore`, and writes these keys into `.vscode/settings.json`, keeping its other settings and the patterns a delurio schema already has there (yours stay, and only a missing one of these is added; an entry that names another copy of a delurio schema moves to these):

```json
{
  "yaml.schemas": {
    "./.delurio/schemas/graph.schema.json": ["graphs/**/*.yaml", "**/binding.yaml", "**/binding.*.yaml", "**/*.binding.yaml"],
    "./.delurio/schemas/config.schema.json": ["**/delurio.yaml"]
  },
  "json.schemas": [
    { "fileMatch": ["graphs/**/catalog/*.json"], "url": "./.delurio/schemas/catalog.schema.json" }
  ]
}
```

The settings name no version. Every command keeps `.delurio/schemas/` the pinned release's, so the editor holds a graph to the rules `check` holds it to, offline, and moves when the pin moves; after a clone, `delurio init` writes them once more (it never moves a pin that is written). `graphs/**/*.yaml` is every file of the folder, whatever it is named, a domain split across files and a binding beside its flow included; the bindings' own names cover those kept elsewhere. Graphs in other folders are named to it, or in `graphs` of `delurio.yaml`: `npx @delurio/cli init graphs apps/web/test`. A settings file with comments or a trailing comma, which VS Code takes, is not rewritten: init prints the keys to put in it. A graph file outside these names its schema on its first line, `# yaml-language-server: $schema=<the schema's path>`, which any editor on the YAML language server reads. `check` reports the same as the editor, as errors of the rule `schema` that fail `--strict`, and finds what a schema cannot see, such as a state that does not exist or a catalog key that is missing.

The whole check comes into the editor too, through `delurio lsp`, a language server over stdio for any editor or agent that speaks the Language Server Protocol. It serves the folder it is started in with its findings in three tiers: each file's own as one types (T0), the whole check of the flow being edited on a pause in typing (T1), and the folder's on save (T2), each saying its tier, and a T1 or T2 finding older than the text saying its age. It answers go to definition and references for every id a graph names, hover, the outline, completion and rename (F2). Its version is the folder's: it serves a folder whose `delurio.yaml` pins its own release, or none (every finding then says so), and serves nothing for one that pins another release but a message and one finding on the pin's line that name the release to start. It fetches nothing. The checks run in child processes held to their memory, so a check that outgrows it says so in one finding and the server serves on. An agent that saves at every edit gives it three settings in `initializationOptions`: `check.onSave: "unit"` checks the saved file's flow alone (T1) rather than the folder, `findings.least: "warning"` leaves out the notes, such as a need not met yet, and `findings.stale: "hide"` takes a finding older than the text back until its check has run again, rather than sending it again with its age. `editors/vscode` in this repository is a dev extension that starts it in VS Code, from the release the folder pins: it also gives VS Code's YAML extension that release's schemas, so a repository needs no `delurio init` and has nothing written into it for them, and gives the editor's terminals a `delurio` where the PATH has none. `editors/zed` does the same in Zed, where the JSON catalogs are held to their schema too and the terminals are left as they are.

Next to the editor, keep the pages open and current:

```sh
npx @delurio/cli page graphs --serve      # http://127.0.0.1:4600/, written again and reloaded on every save
```

`--watch` writes the pages again on every change without serving them. `--serve` listens on 127.0.0.1 only and serves the written pages and nothing else; when a save leaves a graph that cannot be loaded, the open page says why until the next good save.

## Write the domain from the code

```sh
npx @delurio/cli extract           # writes entities.generated.yaml and schemas.generated.yaml
npx @delurio/cli extract --check   # in CI: a diff and exit 2 where the code has moved on
```

Where the app has Drizzle tables or Zod 4 schemas, a part of its domain is in the code already. A `domain.extract.yaml` in the domain's folder names the modules:

```yaml
schema: delurio-graph/0
kind: domain-extract
id: shop
drizzle: { modules: [libs/db/src/schema/*.ts], strip: [shop_] }
zod: { modules: [apps/api/src/schemas/*.ts] }
```

`extract` then writes the entities (fields, refs, unique and partial indexes, check constraints) and the named schemas, and what only a person knows stays in the domain's other files (SPEC.md §5, Generated from the code). Keep the generated files out of your formatter, or `--check` reads its changes as drift.

It is the only command that runs your code: it loads those modules in a Node 26 or later of its own, with no environment variables, no network, no writes and no child processes. That guards against mistakes, not against malicious code.

## What a revision changes, in words

```sh
npx @delurio/cli diff examples/qauth-authorize --base origin/main
```

This prints Markdown for a pull request. It covers what the flow does differently (found by running both revisions) and what changed in the graph.

A domain that several flows call is said once. `delurio diff graphs/domain --base origin/main` compares the domain's folder alone: what changed in the API it describes. Given `--without-domain`, a flow's diff says in one line that the domain it shares changed, and leaves what changed to the domain's own diff. A domain beside the flow belongs to that flow, so its changes stay in the flow's diff.

## What a change touches

```sh
npx @delurio/cli affected --base origin/main
```

This says which graphs the change since the merge base with `origin/main` touches, each with why, and which changed files touch none, so that a CI checks or replays only the flows a pull request touches. On the notes example, with its graphs in `graphs/` and an anchor `source: app/notes.js:30` on the state `restoring`, a change to that line, to the action `editNote` and to a page of words gives:

```
2 graphs touched since 970359efe630 by 3 changed files; 1 not touched
  graphs/edit (example.editNote), not bound
    - graphs/domain/note.yaml changes the action editNote, which it invokes
  graphs/restore (example.restoreNote)
    - line 30 of app/notes.js changed: the anchor of states.restoring in flow.yaml [line-precise]
touching no graph: docs/notes.md
```

A graph is touched by its own files, by a `source:` anchor on a line the change touches (or on a file it touches, where the anchor names the whole file), by an action of its domain that it invokes, by its bindings and the files they use, and by a catalog or a kit it shares with other graphs. What cannot be known, such as a base with no merge base or a graph file that does not load, touches every graph and says so (SPEC.md §9). Without `--head <ref>` the change runs to the working tree; `--graphs <dir>` names the graphs folder (default `graphs`), `--repo <dir>` the checkout, and `--json` writes the answer for machines.

## Cite the graphs from the code

Code, a test or a document that does what a graph says names the part it rests on, by its name and never by a line, so a
line added to a graph moves nothing (SPEC.md §16):

```ts
// The Approve button is drawn only for one who may decide (F(review.approve) `mayDecide`), and the server
// refuses the rest itself (D:approveRevision.NOT_ALLOWED).
```

`F(<flow>)` names a flow, by its `id` or the end of it after a dot, and what follows in backticks a part of it; `D:` an
action, an entity or an invariant of a domain; `N:` a page, a guard or an entry of a navigation graph. `delurio cite`
gives what one names, as the graph has it now, so whoever writes the code, a person or an agent, reads the rule itself:

```
$ delurio cite "D:archiveNote.NOT_FOUND" --graphs examples/notes
D:archiveNote.NOT_FOUND: a refusal of example.notes
examples/notes/domain/note.yaml:24
text sha256:1f485710…304492b1, as committed in 871b516a
steps: F(example.archiveNote) `archiving`

  NOT_FOUND: { status: 404 }
```

A shell runs what stands between backticks, so they may be left out: `delurio cite "F(review.approve) mayDecide"`. A
name that is not there is answered with the names nearest to it (exit 2), and `--json` writes `delurio-cite/0`.

`check` holds the citations: one that names nothing (`citation-unknown`), two things (`citation-ambiguous`) or a line
(`citation-line`) is an error in the code that `check.citations` of `delurio.yaml` lists, and a warning in a graph's own
words, which are always read. Without the key no code is read. An entry that starts with `!` leaves its files out.

**What `cite` keeps.** Asked by an agent, `cite` notes on this machine that the session was given the clause: the
session, the graph, the kind, the name, the digest and the time, and no text, command or file. The session is
`--session <id>`, or else the first of these that is set:

| Variable | Set by |
|---|---|
| `DELURIO_SESSION` | you, for any other program |
| `CLAUDE_CODE_SESSION_ID` | Claude Code; a subagent has its parent's, so give it `--session` to tell the two apart |
| `CODEX_THREAD_ID` | Codex |

With none of them, as in a person's terminal, nothing is kept. The notes are in `readings.jsonl` of your own state folder
(`$XDG_STATE_HOME/delurio`, or `~/.local/state/delurio`; `~/Library/Application Support/delurio` on macOS;
`%LOCALAPPDATA%\delurio` on Windows), readable by your account alone. delurio sends them nowhere, and one older than 90
days is erased the next time `cite` runs. Delete the file whenever you like.

## Keep what agents did, and what it rests on

An agent that works in a repository with graphs can say what it did as it does it, and the person whose machine it is can
read, later, which step of which graph each change is about and what it rests on. The agent uses `delurio act`:

```
$ delurio act change examples/notes/app/notes.js --graphs examples/notes --for Ada --job "Restore older notes too"
a2ba0ac428f6d0142 kept: changed code in examples/notes/app/notes.js:21 (restoreNote)
  steps: F(example.restoreNote) `restoring`
  a2ba0ac428f6d0142.1 rests on D:restoreNote
```

| Command | Keeps |
|---|---|
| `act change <path>...` | that it changed these files, as they differ from the last commit or from `--since <commit>`; a change of a graph and one of code are an act each |
| `act review <citation>...` | that it compared the repository, or the files of `--at <path>`, with these parts of the graphs |
| `act evidence <act> <citation>...` | what an act rests on: a part of a graph. A change of a graph follows a need, `--word "<their words>" --by <who> --when <time>`, or `--app "<what it does today>"` |
| `act judge <evidence> agrees\|differs\|silent` | whether the repository does what the evidence says. A session does not judge its own change, only its own review |
| `act end [<act>...]` | that these acts, or all of the session's, are over |

**The step is never guessed.** The changed lines of a graph are in a step, or in what steps use; changed code cites a part
of a graph (above) that leads to one. Where nothing does, the step is kept as unknown and the agent is asked, once, for
what the act rests on. Nothing waits for its answer: a record that cannot be written, or a repository without graphs, is
said on stderr and exits 0. What is refused exits 2, a name that no graph has with the nearest ones.

**Who acts** is what the command or the environment says, and is shown as said: it proves nothing.

| Option | Variable | Says |
|---|---|---|
| `--session` | `DELURIO_SESSION`, or the agent program's own (above) | the session; needed |
| `--agent` | `DELURIO_AGENT` | the agent program; needed but in Claude Code and Codex |
| `--parent` | `DELURIO_PARENT_SESSION` | the session that started this one |
| `--for` | `DELURIO_FOR` | the person it works for |
| `--job` | `DELURIO_JOB` | what it was asked to do |
| `--why` | | why it did this |

The person reads with `delurio acts`, which lists the acts of the repository in all its worktrees, newest first:

```
$ delurio acts show a2ba0ac428f6d0142 --graphs examples/notes
a2ba0ac428f6d0142: changed code, 2026-12-30 19:59 (at work)
  Claude Code, for Ada, as it said
  job: Restore older notes too
  session 3d718ec2
  in /home/ada/notes, at c7c3e5c8
  examples/notes/app/notes.js:21 (restoreNote)
  steps: F(example.restoreNote) `restoring`

a2ba0ac428f6d0142.1 rests on D:restoreNote, which the code cites
  is it there: yes
  read before: yes
  still the same: yes
  does the repository do it: yes, by an agent
```

The four answers are told from the graphs as they are now in the act's worktree (in yours once that is gone), and are kept
nowhere. `read before` is yes only where the session asked `delurio cite` for the same text before the act.

- `delurio acts on "D:restoreNote"` lists every act that rests on a part of a graph: look before you change it.
- `delurio acts shares` counts the acts whose step is known, and those whose evidence holds: every part of a graph they
  rest on is there, is the same, and was found to be what the repository does.
- `delurio acts erase --all`, `--repository` or `--folder <worktree>` erases acts, with their evidence and their sessions'
  readings. It does not run in an agent's session.

**What is kept** is in `acts.jsonl`, beside the readings of `cite`: names, places, digests, times, and the words given as a
job, a reason or evidence. No file's content, no diff, no command and no conversation is in it. It is readable by your
account alone, delurio sends it nowhere, and an act is erased 90 days after it ended. Nothing is kept unless `delurio act` is
run, or an agent runs `delurio replay`. `--json` writes `delurio-act/0`, `delurio-acts/0` and `delurio-acts-shares/0`.

### Let the agent program tell it

An agent need not run `delurio act change` itself: Claude Code and Codex run a command of yours as their agent works, and
`delurio act hook` keeps what they tell it. For Claude Code, in the project's `.claude/settings.json`:

```json
{
  "hooks": {
    "PostToolUse": [
      {
        "matcher": "Edit|Write|NotebookEdit|Bash|Read",
        "hooks": [{ "type": "command", "command": "delurio act hook", "timeout": 10 }]
      }
    ],
    "SessionEnd": [{ "hooks": [{ "type": "command", "command": "delurio act hook" }] }]
  }
}
```

For Codex, the same in the project's `.codex/hooks.json`, with the matcher `apply_patch|Bash`; Codex runs it once you have
trusted it (`/hooks`). Where `delurio` is not on the agent's `PATH`, write how it is run in both places:
`npx delurio act hook --command "npx delurio"`. The options that say who acts, such as `--for`, are taken too.

| The agent | The record |
|---|---|
| edits a file of a repository with graphs | an act of that edit alone, whatever else the file has uncommitted, in the worktree the file is in. A file that git ignores is left out |
| changes files with a shell command | an act of what Claude Code found the command changed: always where your own or your organization's settings turn on `bashEditDiffEnabled` (a project's cannot), else only in some of its modes. A command that brings a commit's files (`git pull`, `git checkout`) is nobody's edit. Codex tells no such changes |
| opens a graph, with its own tool or a shell command | that it read each part of the graph whose whole text it was shown |
| runs `delurio replay`, with the hook or without | an act of its own, ended with the replay: the states it walked, and at each whether the app was as the graph says |
| ends its session | the end of its acts. Those of a session that died are ended by the next one that writes |

An act that lacks evidence, or a step, is asked for it once, in the answer to the edit: how it is given is said in full
the first time and again after an hour, and in a line in between. The hook always exits 0. What keeps it from its work it says on stderr, which the
agent is not shown, and the agent's work goes on. A subagent's acts are its session's, unless it was started with a
`DELURIO_SESSION` of its own.

## What the tests reached

```sh
npx @delurio/cli coverage graphs --report replay/coverage.json
```

This fails when a state or a transition of a flow is reached by no walk: a CI gate for "no state and no transition without a test". A coverage report says, per flow, the states and the transitions that passing walks reached (SPEC.md §7, Coverage); a replay writes one, and a project's own tests can write one too. Several reports are read together (`--report` again). On a sign-in by code whose tests never let the code be wrong three times:

```
fixture.retry: 5 of 6 states, 10 of 11 transitions reached
  not reached: state locked_out
  not reached: transition checking|always|3
2 states or transitions of 1 flow not reached by any walk
```

It exits 2 there, 0 when everything is reached, and 1 when a report is missing or is not one. Walks that reach everything come from `cover(m, 'all')` in `@delurio/cli/model`: a few short paths that together pass every state and take every transition, each listing what it covers, with why for anything no path can reach.

## Replay the running app

`check` holds the graphs to themselves; a replay holds the app to the graphs. `delurio replay` runs where the app runs, on a laptop or in a CI job, and has delurio's engine walk the app from there. It needs a project on [delur.io](https://delur.io); every other command stays free of any account.

```sh
delurio login
delurio replay --project <id> --start "pnpm dev" --ready localhost:5173
```

It replays every flow that has a binding (SPEC.md §7), or the ones named (`delurio replay shop.pay`), from the working tree as it is, uncommitted changes too. `--start` brings the app up and takes it down after, with everything it started. The exit code is one a CI can gate on: 0 every step matched, 1 one did not, 2 it could not run or was refused, 130 it was interrupted. `replay.md`, `replay.json` and `coverage.json` of each flow are written under `.delurio/replay/`.

`--gallery` takes the state gallery instead: every state of each flow with a screen, captured on the app in each theme and width the binding's `gallery` names (SPEC.md §7), scanned for WCAG 2.2 AA, and held to its baseline, a PNG committed in the repository.

```sh
delurio replay --project <id> --gallery --start "pnpm dev" --ready localhost:5173
delurio replay --project <id> --gallery --update-baselines   # the captures become the baselines: review and commit them
```

It exits 0 when every state is captured and each capture is its baseline's; 1 when a state is not reached, or a capture failed, changed or is new, and it names each. `--a11y fail` fails on a WCAG finding too, and `--a11y off` scans nothing; without it findings are only reported. With `--update-baselines` nothing is compared, and the baselines are written once every flow is walked: a run that could not finish or was interrupted changes none. A flow with several bindings is captured through one, which is said. `index.html`, `gallery.md`, `gallery.json` and the pictures of each flow go to `.delurio/gallery/<flow>/`, or to `<folder>/<flow>/` with `--out <folder>`. A CI job can upload that folder; GitHub's `actions/upload-artifact` leaves out folders whose name starts with a dot unless `include-hidden-files: true` is set.

What leaves the machine, and what comes in:

- The machine only dials out, to `tunnel.delur.io` on 443, over TLS 1.3 with the X25519MLKEM768 key exchange or not at all. No port is opened on it.
- Through that connection the engine's browser reaches the addresses of the bindings' `apps` and of each `--allow <host:port>`, at most 20, and nothing else. They are printed first. A link-local or cloud metadata address is refused even when it is listed.
- The `flow.yaml`, `ui.yaml`, catalogs and bindings of the replayed flows are sent. A helper script or a data file never is.
- A binding's commands run here, read from the checkout, with no shell: the engine names a command by its number and sends no word of it.
- A value of a binding's `data` or `{env.NAME}` is sent only when a step asks for it by name, is masked in every report, and is not stored.
- `--no-pictures` keeps the pictures of failed steps on this machine alone.
- A gallery's captures are kept on this machine alone. A baseline is read from the checkout and sent for the comparison only when its capture is not the same file; delurio keeps neither.

With `--here` the engine walks the app on this machine instead, in a Chromium that is already on it, and no tunnel is opened:

```sh
delurio replay --project <id> --here --start "pnpm dev" --ready localhost:5173
```

- The engine is delurio's and closed. Its program is fetched once from the panel, over the same sign-in or CI token, and kept in delurio's cache (`DELURIO_CACHE`). It runs only when its Ed25519 signature is by the key in this command line, which is checked at every start. `DELURIO_ENGINE=<path>` runs a program that is on the machine already.
- It is given to some workspaces only for now, and is built for Linux on x86-64. Without `--here` the replay goes through the tunnel, as before.
- The Chromium is the one `CHROME` names, one on the `PATH`, or Playwright's.
- The bindings' commands and values stay on this machine. The panel gets the report alone: each step, what was expected and what was seen, with secrets masked and the app under its name in the binding instead of its address. `--pictures` sends the pictures of failed steps too; they are written under `.delurio/replay/` either way.
- `--gallery` is not taken on this machine yet.

`delurio login` opens the browser; on a server with none it prints an address to open elsewhere and takes the code that page shows. The sign-in is kept in the system's keychain, or where there is none in a file only you can read (`DELURIO_KEYCHAIN=off` always uses the file). `delurio whoami` says who is signed in, and `delurio logout` removes it from the machine and asks the sign-in service to take it back, or says that it could not and where to end it.

A CI job holds no secret of delurio's: it proves itself with the CI's own short-lived token. The project must be connected to the job's repository.

```yaml
# GitHub Actions
permissions: { contents: read, id-token: write }
steps:
  - run: npx @delurio/cli replay --project <id> --start "pnpm start" --ready localhost:3000
```

```yaml
# GitLab CI
replay:
  id_tokens: { DELURIO_ID_TOKEN: { aud: https://app.delur.io } }
  script: npx @delurio/cli replay --project <id> --start "pnpm start" --ready localhost:3000
```

delurio takes the token of GitHub Actions and of GitLab CI on gitlab.com, the hosts a project connects to; another CI's is refused, Bitbucket Pipelines' and CircleCI's too. A pull request from a fork is not replayed yet.

## As a library

A tool built on the format can use the same loader and checker the CLI uses, from Node:

```ts
import { load } from '@delurio/cli/graph';
import { explore, Model } from '@delurio/cli/model';

const g = load('graphs/billing/billing.payment');
const configurations = explore(new Model(g.flow)).configs.length;
```

The entry points are `graph`, `model`, `story`, `wireframe`, `kit`, `edges`, `html`, `nav`, `expr`, `spine`, `yaml` and `needs`, each with its types. They run the checker's Rust code in a native addon: values go in and come out as plain JavaScript objects, callbacks (`load`'s readers, `explore`'s `keep`, `evaluate`'s lookup, the warnings) are called as the code reaches them, and errors are real `GraphError`, `ModelError` and `KitError` instances. `renderSpine` lays the diagram out with the package's own elkjs. Under Node's permission model a process that imports them needs `--allow-addons`, and a bundler must leave `@delurio/cli` (and `@delurio/cli-*`) external. `yaml` reads a graph file's text as the CLI does (`readYaml`), refusing what SPEC.md §1 rules out before the text is resolved; a server that reads graphs it was sent should read them with it. `needs` reads a flow's needs (`readNeeds`) and gives the states and nodes that only missing needs are drawn as (`planned`), which a tool that walks the flow on the app leaves out. While the version is 0.x their API may change in any minor release: pin an exact version.

The Rust crates are the same code for a Rust program: `delurio-core` (the graph, the model, every rule of `check`, its
findings as data (`check_folders`) and a folder checked in parts, each graph folder alone (`units`), all of it reading
an editor's unsaved buffers over the folder where it is given them (`sources`); `diff`, and the selection of `affected`, which takes the changed paths and the files of each side, so a program without a checkout can use it), `delurio-page` (the page), `delurio-extract` (`extract`), `delurio-replay` (`login` and `replay`) and `delurio` (the command line).

## Licence

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). The name "delurio" is not licensed with the code.
