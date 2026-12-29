// The projects of an opened folder (projects.js): the folder itself where it is in one, else each one under it, with a
// linked worktree told apart.
'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const { projectsOf } = require('../projects');

/** a temporary folder with `files` (a path ending in `/` is a folder) */
function tree(files) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'delurio-projects-ağaç 日本-'));
  for (const [rel, text] of Object.entries(files)) {
    const at = path.join(root, rel);
    fs.mkdirSync(rel.endsWith('/') ? at : path.dirname(at), { recursive: true });
    if (!rel.endsWith('/')) fs.writeFileSync(at, text);
  }
  return root;
}

const PIN = 'delurio: 0.28.0\n';

/** the projects found, by path from the folder; a linked worktree's with ` (linked)` */
async function found(root, folder = '.') {
  const projects = await projectsOf(path.join(root, folder));
  return projects.map((p) => `${path.relative(root, p.root) || '.'}${p.linked ? ' (linked)' : ''}`);
}

test('a folder of several repositories: each project under it, pinned or with its graphs alone', async () => {
  const root = tree({
    'backend/.git/': '',
    'backend/delurio.yaml': PIN,
    'backend/graphs/pay/flow.yaml': 'states: {}\n',
    'hub/.git/': '',
    'hub/graphs/delivery/expiry/flow.yaml': 'states: {}\n',
    'charts/graphs/readme.md': "another tool's graphs\n",
    'group/shop/apps/': '',
    'group/shop/web/delurio.yaml': PIN,
    'notes/todo.md': '',
  });
  assert.deepEqual(await found(root), ['backend', 'group/shop/web', 'hub'].map(path.normalize));
});

test('a folder that is in a project is served as it is, whatever is under it', async () => {
  const root = tree({ '.git/': '', 'delurio.yaml': PIN, 'graphs/edit/flow.yaml': '', 'examples/shop/delurio.yaml': PIN });
  assert.deepEqual(await found(root), ['.']);
  assert.deepEqual(await found(root, 'graphs/edit'), [path.normalize('graphs/edit')]);
  const unpinned = tree({ '.git/': '', 'graphs/edit/flow.yaml': '', 'examples/shop/delurio.yaml': PIN });
  assert.deepEqual(await found(unpinned), ['.']);
});

test('a folder with no project in it is served itself', async () => {
  assert.deepEqual(await found(tree({ 'src/a.js': '' })), ['.']);
});

test('not looked for: node_modules, a dot folder, under a found project, too deep, through a link', async () => {
  const root = tree({
    'app/delurio.yaml': PIN,
    'app/packages/inner/delurio.yaml': PIN,
    'node_modules/dep/delurio.yaml': PIN,
    '.cache/copy/delurio.yaml': PIN,
    'a/b/c/delurio.yaml': PIN,
    'a/b/d/e/delurio.yaml': PIN,
  });
  fs.symlinkSync(root, path.join(root, 'again'), 'dir');
  assert.deepEqual(await found(root), ['a/b/c', 'app'].map(path.normalize));
});

test('a linked worktree is told apart, and a submodule is not one', async () => {
  const root = tree({
    'app/.git/': '',
    'app/delurio.yaml': PIN,
    'app-wt/fix/.git': 'gitdir: /home/a/app/.git/worktrees/fix\n',
    'app-wt/fix/delurio.yaml': PIN,
    'app-wt/mono/.git': 'gitdir: /home/a/mono/.git/worktrees/mono\n',
    'app-wt/mono/web/delurio.yaml': PIN,
    'super/part/.git': 'gitdir: ../.git/modules/part\n',
    'super/part/delurio.yaml': PIN,
  });
  assert.deepEqual(
    await found(root),
    ['app', 'app-wt/fix (linked)', 'app-wt/mono/web (linked)', 'super/part'].map(path.normalize),
  );
  // opened itself, it is the folder
  assert.deepEqual(await found(root, 'app-wt/fix'), [path.normalize('app-wt/fix')]);
});
