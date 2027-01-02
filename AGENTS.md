# AGENTS.md

How a change is made in this repository, for the people and the coding agents who make one. [SPEC.md](SPEC.md) is the
format; [README.md](README.md) is what the commands do.

## Where things are

- `crates/delurio-core`: the checker, every rule of SPEC.md; it reads a folder through `sources` (the disk, or the disk
  with an editor's unsaved buffers over it), and checks a folder whole or in parts (`units`: each graph folder alone,
  and the files of none together).
- `crates/delurio-attest`: whether a fetched binary is delurio's own release, by its Sigstore attestation; the CLI and
  the desktop editor both ask it. It holds Sigstore's certificates and keys in `src/trusted_root.json`.
- `crates/delurio-record`: the record of what agents did, what each act rests on and whether that holds, and of the
  clauses they were given, in the person's own state folder; the CLI writes it and the desktop editor reads it. It keeps
  no content of any file.
- `crates/delurio-page`: a graph's page (the ELK layout, the watcher).
- `crates/delurio-extract`: `delurio extract`, a domain's part from Drizzle tables and Zod schemas. The one crate that runs
  a project's code, in a Node child with no environment, network or writes (`src/node.rs`); `src/reader.mjs` reports
  what the modules declare, and names, types and YAML are Rust's.
- `crates/delurio`: the `delurio` binary. `crates/delurio-node`: the npm package's addon.
- `crates/delurio-lang` (new with the desktop editor): the language engine behind `delurio lsp`; it does no I/O of its
  own and reads what it is given through `sources`.
- `crates/delurio-lsp`: the language server, `delurio lsp` over stdio; the desktop editor runs the same server on a
  thread of its own, so the two say the same of a folder.
- `crates/delurio-check` (new with the desktop editor): the whole check while an editor edits a folder, each in a child
  process: a unit's (T1) and the folder's (T2), given the editor's buffers that check reads, held to its memory
  (RLIMIT_DATA, `oom_score_adj`) and coalesced. The child is the binary's hidden `delurio __check`.
- `desktop/`: the desktop editor, a Cargo workspace of its own (below): `app` draws the window and its views, `source`
  opens a folder of graphs, reads, saves and watches its files, keeps the journal of unsaved edits and asks git about
  the folder, `layout` gives a flow's states and transitions their places in the graph view, `licences` writes the
  page of its crates' licences. `desktop/install-local` builds and installs it for one user, and
  `desktop/checks-by-hand.md` is what no test sees. Its workflow is `.github/workflows/desktop.yml`.
- `editors/vscode`: a dev extension that starts the pinned `delurio lsp` in VS Code (its README.md); never published.
- `editors/zed`: the same for Zed (its README.md): a Cargo workspace of its own, built to WebAssembly, which chooses the
  delurio and the schemas with `editors/vscode`'s `server.js` and `schemas.js`; never published.
- `tests/editor-corpus`: flows with what an editor draws of each, which the desktop editor's tests and the panel's hold
  their code to (its README.md); it ships in the npm package.
- `schemas/`, `examples/`, `js/`, `npm/`, `tests/`: the schemas the checker embeds, the examples its tests read, the
  npm package's JavaScript, its packages per platform, and the tests run outside Cargo.
- `alias/`: the npm package `delurio`, @delurio/cli at the same version under its own name (`pnpm dlx delurio init`).
  A release moves its version and its dependency with the others', and stages it after the main package, in a job of its
  own (`npm-alias` of `release.yml`) that can be run again alone.

## The bar a change passes

What `.github/workflows/ci.yml` runs, and so what a change runs before it is pushed. Read each one's whole output, not
its last lines.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked -p delurio
node tests/supply-chain/crates-age.mjs     # every crate Cargo.lock pins is a week old or more
node tests/supply-chain/npm-age.mjs        # and every npm package
npm run build && node --test tests/node/   # the addon and the module's API
```

A pull request says what it was verified on: the commands, and the systems.

## Commits

One change a commit, its subject `<area>: <what it does now>`, in words a reader of the history understands without the
diff (`delurio.yaml: the pinned release gets copies of the process's stdin, stdout and stderr`). A pull request is
merged by rebase. A release is its own pull request (the version and CHANGELOG.md), then a signed tag `v<version>`.

Before a release's pull request, the desktop's (`desktop-v<version>`) as the CLI's, `node
tests/supply-chain/sigstore-root.mjs` says whether the certificates and keys of Sigstore that delurio is built with are
still the ones Sigstore publishes; `--write` takes the new ones, in a commit of their own. A delurio built with old ones
refuses the releases attested with the new. CI warns of it, and `release.yml` publishes nothing from such a tag.

A package's first release from CI has one step before the tag: npm drops a trusted publisher that has not published
within 2 days of being made ([npm's docs](https://docs.npmjs.com/trusted-publishers)), and an expired one cannot be
renewed. So a maintainer deletes the package's trusted publisher on npmjs.com and makes it again (this repository,
`release.yml`, the environment `npm`) at most 2 days before the tag, and approves the staged package within them. A
package that has published once keeps its own.

## The desktop editor

Proposed 20 Dec 2026, with the editor's first pull request, and approved 21 Dec 2026 ("ekle", d-1220-76).

- **Its toolchain is its own.** The CLI's workspace (`members = ["crates/*"]`) stays on `rust-toolchain.toml`'s Rust
  and its small lockfile, and builds static binaries for six platforms. `desktop/` is outside `crates/`, with its own
  `Cargo.toml`, `Cargo.lock` and `rust-toolchain.toml` (GPUI needs the latest stable Rust), and reaches
  `delurio-core`, `delurio-page`, `delurio-lang`, `delurio-check`, `delurio-lsp` and `delurio-record` by path. GPUI
  and the desktop's crates never enter the root workspace: every CLI change would build them, and its lockfile and
  supply-chain checks would carry them.
- **One cargo build at a time on a machine.** A cold build of the desktop peaks near 6 GB with 12 jobs, and two builds
  at once outgrow a laptop; `desktop/.cargo/config.toml` limits its jobs and its debug info.
- **Its place in the bar.** A change to `desktop/` passes, on its own workflow (path-filtered to `desktop/` and the
  crates it uses): `cargo fmt --check`, clippy with warnings denied, `cargo test` with the headless UI tests, `cargo
  deny`, the editor corpus (`tests/editor-corpus/`, which the panel's tests run too), the feature check (a published
  build has neither `driver` nor `test-support`), the desktop's graphs checked, and a build on Linux, macOS and Windows.
  A change to a crate the desktop uses passes both bars. `desktop/Cargo.lock` names those crates' versions, so a release
  or a new dependency of theirs moves it too: `cargo update --workspace` in `desktop/`. The CLI's `ci.yml` and
  `release.yml` are not changed for it; the desktop's releases are tagged `desktop-v<version>`.
- **Citing the graphs.** Code cites a graph by name, never by line, so a line added to a graph moves no citation:
  `` F(<flow>) `<name>` `` a flow, and a state, event, guard or assertion of it (`` F(lsp.serve) `pinOther` ``);
  `N:desktop/<page>` a page of the desktop's navigation graph, `delurio.desktop` (`N:desktop/trustFolder`); a
  `source:` anchor in a graph names a file alone, with the function in a comment beside it.
