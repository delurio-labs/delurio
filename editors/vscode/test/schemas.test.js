// The editor's schemas with no `delurio init` (schemas.js): which files of a pinned repository are held to which
// schema, and the schemas written once per binary, by the binary itself, outside the repository.
'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { pathToFileURL } = require('node:url');
const schemas = require('../schemas');

/** a repository in a temporary folder, with `files` (a path ending in `/` is a folder) */
function repo(files) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'delurio-vscode-şema 日本-'));
  for (const [rel, text] of Object.entries({ '.git/': '', ...files })) {
    const at = path.join(root, rel);
    if (rel.endsWith('/')) {
      fs.mkdirSync(at, { recursive: true });
    } else {
      fs.mkdirSync(path.dirname(at), { recursive: true });
      fs.writeFileSync(at, text, { mode: 0o755 });
    }
  }
  return root;
}

/** a delurio whose `init` writes the schemas as a release from 0.27.0 on does, and counts its runs in `count` */
function fakeRelease(count) {
  return [
    '#!/bin/sh',
    '[ "$1" = init ] && [ "$2" = --no-switch ] || exit 1',
    'mkdir -p .delurio/schemas',
    'echo "{}" > .delurio/schemas/graph.schema.json',
    'echo "{}" > .delurio/schemas/config.schema.json',
    'echo 9.9.9 > .delurio/schemas/.release',
    'echo "delurio: 9.9.9" > delurio.yaml',
    `echo ran >> '${count}'`,
    '',
  ].join('\n');
}

/** a release before 0.27.0: its init writes no schemas */
const olderRelease = '#!/bin/sh\necho "wrote delurio.yaml"\n';

test('the graphs folders are the project file`s, from its folder; else graphs', () => {
  const root = repo({});
  const file = path.join(root, 'delurio.yaml');
  const folders = (text) => {
    fs.writeFileSync(file, text);
    return schemas.graphFolders(file).map((f) => path.relative(root, f));
  };
  const two = ['graphs', 'apps/engine/test'];
  assert.deepEqual(folders('delurio: 0.28.0\ngraphs: [graphs, "apps/engine/test"] # two\n'), two);
  assert.deepEqual(folders("delurio: 0.28.0\ngraphs: 'docs/graphs'\n"), ['docs/graphs']);
  const block = 'delurio: 0.28.0\ngraphs:\n  - graphs # the product\n  - kit\ncheck:\n  strict: true\n';
  assert.deepEqual(folders(block), ['graphs', 'kit']);
  assert.deepEqual(folders('delurio: 0.28.0\ncheck:\n  strict: true\n'), ['graphs']);
});

test('a graph under the graphs folders, a binding anywhere and the project file have a schema; nothing else', () => {
  const root = repo({ 'delurio.yaml': 'delurio: 0.28.0\ngraphs: [graphs]\n' });
  const project = schemas.projectOf(path.join(root, 'graphs/edit'));
  const of = (rel) => schemas.schemaNameOf(path.join(root, rel), project);
  assert.equal(of('delurio.yaml'), schemas.CONFIG);
  assert.equal(of('graphs/edit/flow.yaml'), schemas.GRAPH);
  assert.equal(of('graphs/domain.yaml'), schemas.GRAPH);
  assert.equal(of('test/dev/binding.yaml'), schemas.GRAPH);
  assert.equal(of('test/dev/binding.ci.yaml'), schemas.GRAPH);
  assert.equal(of('test/dev/edit.binding.yaml'), schemas.GRAPH);
  // SchemaStore keeps the rest: a workflow, a compose file, a YAML file beside the graphs
  assert.equal(of('.github/workflows/ci.yaml'), null);
  assert.equal(of('compose.yaml'), null);
  assert.equal(of('graphsmore/flow.yaml'), null);
  assert.equal(of('graphs/catalog/en.json'), null);
});

test('with no project file, the graphs folder is the default one, where it has a flow in it', () => {
  const flow = 'kind: flow\n';
  const root = repo({ 'graphs/flows/edit/flow.yaml': flow, 'apps/web/package.json': '{}', 'compose.yaml': '' });
  const project = { root, graphs: [path.join(root, 'graphs')] };
  for (const at of ['.', 'graphs/flows/edit', 'apps/web']) assert.deepEqual(schemas.projectOf(path.join(root, at)), project);
  const of = (rel) => schemas.schemaNameOf(path.join(root, rel), project);
  assert.equal(of('graphs/flows/edit/flow.yaml'), schemas.GRAPH);
  assert.equal(of('graphs/nav/nav.yaml'), schemas.GRAPH);
  assert.equal(of('compose.yaml'), null);
  // a package of a monorepo with graphs of its own; another tool's `graphs`; a repository above this one
  const own = repo({ 'graphs/a/flow.yaml': flow, 'packages/b/graphs/c/flow.yaml': flow });
  assert.equal(schemas.projectOf(path.join(own, 'packages/b/graphs/c')).root, path.join(own, 'packages/b'));
  assert.equal(schemas.projectOf(repo({ 'graphs/latency.yaml': 'panels: []\n' })), null);
  const above = repo({ 'graphs/a/flow.yaml': flow, 'other/.git/HEAD': '', 'other/compose.yaml': '' });
  assert.equal(schemas.projectOf(path.join(above, 'other')), null);
});

test('a binary writes its schemas once, outside the repository; one that writes none is told once', () => {
  const root = repo({ 'delurio.yaml': 'delurio: 9.9.9\n', 'graphs/edit/flow.yaml': 'kind: flow\n' });
  const tools = repo({});
  const count = path.join(tools, 'count');
  const release = path.join(tools, 'delurio');
  fs.writeFileSync(release, fakeRelease(count), { mode: 0o755 });
  const storage = fs.mkdtempSync(path.join(os.tmpdir(), 'delurio-vscode-storage-'));
  const told = [];
  const requestSchema = schemas.contributor({ storage, serving: () => release, said: (l) => told.push(l) });

  const flow = pathToFileURL(path.join(root, 'graphs/edit/flow.yaml')).toString();
  const url = requestSchema(flow);
  assert.ok(url.startsWith(pathToFileURL(storage).toString()), url);
  assert.ok(url.endsWith('/graph.schema.json'));
  assert.equal(fs.readFileSync(new URL(url), 'utf8').trim(), '{}');
  const config = requestSchema(pathToFileURL(path.join(root, 'delurio.yaml')).toString());
  assert.equal(config.replace(/config\.schema/, 'graph.schema'), url);
  assert.equal(fs.readFileSync(count, 'utf8'), 'ran\n', 'init ran once');
  assert.deepEqual(told, []);
  // nothing written into the repository; the scratch folder is gone
  assert.deepEqual(fs.readdirSync(root).sort(), ['.git', 'delurio.yaml', 'graphs']);
  assert.deepEqual(fs.readdirSync(path.join(storage, 'schemas')).length, 1);

  // no schema for a file delurio does not hold; in a repository with no project file, the same for its graphs
  assert.equal(requestSchema(pathToFileURL(path.join(root, 'compose.yaml')).toString()), undefined);
  const unpinned = repo({ 'graphs/edit/flow.yaml': 'kind: flow\n' });
  assert.equal(requestSchema(pathToFileURL(path.join(unpinned, 'graphs/edit/flow.yaml')).toString()), url);
  assert.equal(requestSchema(pathToFileURL(path.join(unpinned, 'compose.yaml')).toString()), undefined);
  assert.equal(requestSchema('untitled:Untitled-1'), undefined);

  // a release before 0.27.0: no schema, said once, not run again
  const older = path.join(tools, 'delurio-older');
  fs.writeFileSync(older, olderRelease, { mode: 0o755 });
  const fromOlder = schemas.contributor({ storage, serving: () => older, said: (l) => told.push(l) });
  assert.equal(fromOlder(flow), undefined);
  assert.equal(fromOlder(flow), undefined);
  assert.equal(told.length, 1);
  assert.match(told[0], /wrote no schemas: a release before 0\.27\.0/);

  // nothing serves the folder: no schema
  assert.equal(schemas.contributor({ storage, serving: () => undefined })(flow), undefined);
});

// the real release, where DELURIO_TEST_SERVER names one (a build, or ~/.cache/delurio/cli/<version>/delurio)
test('a real delurio writes every schema of its release', { skip: !process.env.DELURIO_TEST_SERVER }, () => {
  const storage = fs.mkdtempSync(path.join(os.tmpdir(), 'delurio-vscode-storage-'));
  const got = schemas.schemasOf(path.resolve(process.env.DELURIO_TEST_SERVER), storage);
  assert.ok(got.dir, got.error);
  assert.match(got.release, /^\d+\.\d+\.\d+/);
  for (const name of ['graph', 'flow', 'ui', 'domain', 'nav', 'catalog', 'needs', 'gaps', 'binding', 'config']) {
    JSON.parse(fs.readFileSync(path.join(got.dir, `${name}.schema.json`), 'utf8'));
  }
  assert.deepEqual(fs.readdirSync(path.join(storage, 'schemas')), [path.basename(got.dir)], 'no scratch folder left');
});
