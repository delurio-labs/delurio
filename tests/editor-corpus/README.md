# The editor corpus

Flows, and what an editor draws of each. Two editors draw the same graphs: the desktop editor (`desktop/`) and the web
panel at delur.io. Both hold their code to these files, so that a flow looks the same in the two. The files are in the
npm package `@delurio/cli`, under `tests/editor-corpus`.

Each folder is a case:

| File | What it holds | Who is held to it |
| --- | --- | --- |
| `flow.yaml` | the flow | |
| `model.json` | what `delurio/model` answers of it, without the places in the text (`file`, `at`, `place`) | both editors |
| `graph.json` | the boxes and lines with their sizes, as ELK takes them; the word for `always` is "always" | both editors |
| `places.json` | where elkjs puts each, in `graph.json`'s order | both editors, to 0.01 of a pixel |

A new case is a folder with a `flow.yaml`. Every state has a `title`: for one without, `model.json` has the id in words.

```sh
cd desktop && WRITE_CORPUS=1 cargo test -p delurio-desktop-layout --test corpus   # model.json
node tests/editor-corpus/places.mjs --write                                       # places.json, from graph.json
```

`graph.json` is written by hand or taken from the panel, never from the desktop's own code: it is what holds the two
together. `tests/node/editor-corpus.test.mjs` holds `places.json` to the elkjs this package depends on.
