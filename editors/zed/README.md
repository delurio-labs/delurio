# delurio (dev): `delurio lsp` in Zed

A dev extension, installed from this folder and never published: it starts `delurio lsp` for each folder Zed opens and
gives Zed what it answers, the findings as one types (T0), on a pause (T1, the unit's check) and on save (T2, the
folder's), with go to definition, references, hover, the outline, completion and rename (F2). It is the VS Code
extension's twin (`editors/vscode`): the two choose the same delurio for a folder, with the same code.

## Installing it

Zed builds a dev extension itself, with the Rust that [rustup](https://rustup.rs) installs.

1. In Zed, run `zed: install dev extension` from the command palette and choose this folder (`editors/zed`).
2. Put delurio before Zed's own YAML server in your settings (`zed: open settings file`):

   ```json
   { "languages": { "YAML": { "language_servers": ["delurio", "..."] } } }
   ```

   Zed asks for a rename from the first server that offers one, and the YAML server offers one for YAML's anchors: in
   Zed's own order F2 on a state goes to it, and nothing is renamed. In a folder with no graphs delurio offers nothing,
   and F2 is the YAML server's again.
3. In a window that was open already, run `editor: restart language server` in a graph file, or start Zed again: a YAML
   server that was running takes the schemas when it starts.

After a pull that changes this folder or `editors/vscode`, press Rebuild on the extension in `zed: extensions`.

## Which delurio it starts

The release the folder's repository pins in `delurio.yaml` (SPEC.md §14), as the table in
[`editors/vscode/README.md`](../vscode/README.md) says for a folder VS Code trusts. Zed starts no language server, and
asks an extension for nothing, in a folder you have not trusted.

- It fetches nothing, and starts no other release for a pinned folder. Where the pinned one is not on the machine, or
  is older than `delurio lsp`, Zed's status bar says "Failed to run delurio", and a click on it says why, and how to get
  the release.
- Open the repository, or a folder in it: a folder above several repositories is served by none of their pins, as in VS
  Code.
- A folder with no `delurio.yaml` and no `flow.yaml` gets a server that offers nothing: Zed starts an extension's server
  wherever a YAML or a JSON file is opened, and an error there would stay in the status bar.
- When `delurio.yaml` moves to another release (an edit, a pull, a branch switch), the server that runs says which
  release to start, and serves nothing more: run `editor: restart language server`, and the extension chooses again. VS
  Code's does this by itself; a Zed extension is not told of a file's change.

## The schemas, with no `delurio init`

Zed's own YAML server holds every YAML file under the `graphs` folders `delurio.yaml` names, every binding and
`delurio.yaml` itself to the schemas of the delurio that serves the folder, before SchemaStore's (so a `flow.yaml` is
not held to Estuary Flow's catalog). In a repository with no `delurio.yaml`, served by its own `@delurio/cli` or the
`delurio` on the PATH, that is its `graphs` folder, where it has a `flow.yaml` in it. Its JSON server holds the catalogs
(`catalog/*.json`) to theirs, which VS Code's extension cannot do. The schemas are that binary's own, written once into
the extension's folder in Zed's data, and nothing is written into the repository.

## Settings

A build of the CLI rather than a release, in your settings; Zed then starts it with these words, and does not ask the
extension:

```json
{ "lsp": { "delurio": { "binary": { "path": "/path/to/target/debug/delurio", "arguments": ["lsp", "--stdio"] } } } }
```

How the server's checks run, as the VS Code extension's `delurio.check.*` settings, only those you set:

```json
{ "lsp": { "delurio": { "initialization_options": { "check": { "pauseMs": 500, "folderThreads": 2 } } } } }
```

Zed's terminals get no `delurio` from the extension, which cannot give them one: `pnpm dlx @delurio/cli <command>`.

## How it is made

Zed runs an extension in a sandbox that reads no file outside the extension's own folder, neither the user's cache of
releases nor a `delurio.yaml` above the folder that is open. So `src/lib.rs` runs `host.js` with Zed's own Node, beside
the VS Code extension's `server.js` and `schemas.js`, which are built into the extension from `editors/vscode`: a change
there changes both. `delurio lsp` itself is started by Zed, with nothing between the two.

## Tests

```sh
npm test                                                                # which delurio starts; the quiet server; the schemas
DELURIO_TEST_SERVER=<a delurio that has lsp> npm run test:headless      # in Zed, with no screen (Linux: sway, wtype, grim)
DELURIO_TEST_SERVER=… DELURIO_TEST_FOLDER=<a graphs folder> npm run test:headless
cargo clippy --target wasm32-wasip2 --locked -- -D warnings             # and cargo fmt --check
node ../../tests/supply-chain/crates-age.mjs Cargo.lock
```

The headless test opens a copy of the folder (the CLI's `examples/notes` unless given) as a repository pinned to the
server's release, and as one with no `delurio.yaml` and an install of its own, each in a Zed whose data and settings are
temporary, and presses the keys a person does: a state typed that no transition reaches is found where it was typed, F12
goes to a state, F2 renames it everywhere, a key no flow has is marked by Zed's YAML server from delurio's own schema,
and a folder with no graphs gets the quiet server. The files on the disk are the same at the end.
