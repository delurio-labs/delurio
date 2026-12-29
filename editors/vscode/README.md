# delurio (dev): `delurio lsp` in VS Code

A dev extension, run from this folder and never published: it starts `delurio lsp` for each project VS Code opens and
gives VS Code what it answers, the findings as one types (T0), on a pause (T1, the unit's check) and on save (T2, the
folder's), with go to definition, references, hover, the outline, completion and rename (F2).

## Which delurio it starts

The release the folder's repository pins in `delurio.yaml` (SPEC.md §14), read as data: nothing of the folder runs to
read it.

| The folder | VS Code trusts it | It starts |
| --- | --- | --- |
| pins a release | either way | that release's own binary from the user cache of releases (`~/.cache/delurio/cli/<version>/`, where every delurio from 0.27.0 on keeps the release a repository pins) |
| pins a release not in the cache | yes | the folder's own `node_modules/.bin/delurio`, if it is @delurio/cli at that version |
| pins a release not in the cache | no | nothing until VS Code trusts the folder, when its own install would do |
| pins none | yes | the folder's own `node_modules/.bin/delurio`, else the `delurio` on the PATH |
| pins none | no | the `delurio` on the PATH |

It fetches nothing, and starts no other release for a pinned folder: where the pinned one is not on the machine, it
says how to get it (`pnpm dlx @delurio/cli check` in the folder once, or any delurio from 0.27.0 on, keeps it in the
cache). A release older than `delurio lsp` is not started: its `--help` names no `delurio lsp`, and the extension says
so. With no pin, the server says on every finding that there is none and which version gave it.

When a `delurio.yaml` changes, comes or goes (an edit, a pull, a branch switch), the folder's projects are looked for
again and their servers chosen again: one that moves to another release is stopped and the new one started. Unsaved text
stays.

What runs, and from where, is in the output channel **delurio** and on the status bar.

## A folder of several repositories

A folder that is in a project (a `delurio.yaml` at it or above it, up to the repository's root, or a `graphs` folder
with a flow in it) has one server, for the folder. One that is not, such as the folder a person's repositories are side
by side in, has a server for each project under it, whose root is the project: up to three levels down, never in
`node_modules`, `target`, `dist`, `build`, `vendor` or a folder whose name starts with a dot, nor through a symbolic
link. Each runs the release its own repository pins.

A linked worktree (`git worktree add`) is a second checkout of a repository, and there may be ten: each is served once a
file of it is opened. The output channel names them.

## The schemas, with no `delurio init`

The YAML extension (redhat.vscode-yaml) holds every YAML file under the `graphs` folders `delurio.yaml` names (default:
`graphs`; with no `delurio.yaml`, the `graphs` folder that has a `flow.yaml` in it), every binding (`binding.yaml`,
`binding.*.yaml`, `*.binding.yaml`) and `delurio.yaml` itself to the schemas of the delurio that serves the folder, so
its completion, hover and marks come from them (in the headless test, a key no flow has was marked 0.5 to 1.4 s after it
was typed). Nothing is run by hand and nothing is written into the repository:

- the extension gives the YAML extension each file's schema through its API, which comes before the workspace's
  `yaml.schemas` and SchemaStore's (so a `flow.yaml` is not held to Estuary Flow's catalog, and settings an earlier
  `delurio init` wrote change nothing);
- the schemas are that binary's own, written once into the extension's storage by `delurio init --no-switch` in a
  scratch folder there (every release from 0.27.0 on has it), so they move when the pin moves.

The YAML extension has to be installed; without it the output channel says so, and the language server works as
before. JSON catalogs are not covered (VS Code's JSON extension takes no schema from another extension): `delurio
init` still writes their setting, and the settings for other editors, for those who want the files.

## `delurio` in the terminals

Where no `delurio` is on the PATH, the editor's terminals opened from then on get one: a command in the extension's
storage that runs the binary serving the folder, which runs the release the repository pins. Outside the editor, with
nothing installed, the command is `pnpm dlx @delurio/cli <command>` or `npx @delurio/cli <command>`, and from 0.30.0
on also `pnpm dlx delurio <command>` (the npm package `delurio`, the same command line).

## Running it

```sh
cd editors/vscode && npm ci
code --install-extension redhat.vscode-yaml       # the schemas (Cursor: cursor --install-extension redhat.vscode-yaml)
code --extensionDevelopmentPath="$PWD" <a folder of graphs>
```

For every day, install its package and reload the window. VS Code does not load a folder linked into
`~/.vscode/extensions`: it reads the extensions it has from its own record.

```sh
code --install-extension "$(node package.js)" --force     # writes delurio-dev-<version>.vsix here; again after a pull
```

`package.js` puts the extension's files and the packages `npm ci` installed into the VSIX, fetches nothing and publishes
nothing. Cursor takes the package too (`cursor --install-extension`), or a link, which follows this folder as it
changes: `ln -s "$PWD" ~/.cursor/extensions/delurio-labs.delurio-dev`.

A build of the CLI rather than a release: the user setting `delurio.server.path` (`target/debug/delurio`). It is a
user's setting only: a folder's own settings cannot name a binary to start.

## Settings

- `delurio.server.path`: the binary to start, in place of the pinned release.
- `delurio.check.pauseMs` (500), `delurio.check.unitMemoryMb` (2,048), `delurio.check.folderMemoryMb` (4,096),
  `delurio.check.folderThreads` (2), `delurio.check.saveOnlyAfterMs` (2,000): how the server's checks run; only those
  set are sent.

## Tests

```sh
npm test                                                                        # what starts, for which project; schemas; the package
DELURIO_TEST_SERVER=../../target/debug/delurio npm test                         # and the schemas that binary writes
DELURIO_TEST_SERVER=../../target/debug/delurio npm run test:headless            # in VS Code, with no screen
DELURIO_TEST_SERVER=… DELURIO_TEST_FOLDER=~/delurio/graphs npm run test:headless # on delurio's own graphs
DELURIO_TEST_SERVER=… DELURIO_TEST_CODE=<cursor binary> DELURIO_TEST_CODE_CLI=<its bin/cursor> npm run test:headless
```

The headless test fetches VS Code 1.150.0 and the YAML extension (2.0.0, from Open VSX, its SHA-256 checked) once into
`.vscode-test/`, opens the folder (the CLI's `examples/notes` unless given; a folder no `delurio.yaml` pins is copied
as the graphs of a repository pinned to the server's release), and holds what the person sees: a state typed that no
transition reaches is found by the unit's check where it was typed, a target goes to its state, a rename of it writes
every place that names it, a key no flow has is marked by the YAML extension from delurio's own schema with no
`delurio init`, and the terminals' `delurio` runs the server's binary. Its edits stay in the buffer, which it reverts:
the folder's files are the same bytes at the end, and nothing is written beside `delurio.yaml`. It also opens a folder
of several repositories, where each has its server and a linked worktree gets one once a file of it is opened, and
installs the package as a person does. With no display, VS Code draws to Chromium's headless platform.
