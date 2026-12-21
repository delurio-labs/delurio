// Which delurio serves a folder (server.js): the pin found as the CLI finds it, the pinned release from the user's
// cache, the folder's own install only in a folder VS Code trusts, and a binary without `delurio lsp` never started.
'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');
const server = require('../server');

/** a repository in a temporary folder, with `files` (a path ending in `/` is a folder) */
function repo(files) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'delurio-vscode-ağaç 日本-'));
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

/** a delurio that answers `--help` as a release with `delurio lsp` does, or as one before it */
const withLsp = '#!/bin/sh\necho "usage:" >&2\necho "  delurio check <graphs folder>..." >&2\necho "  delurio lsp [--stdio]" >&2\n';
const withoutLsp = '#!/bin/sh\necho "usage:" >&2\necho "  delurio check <graphs folder>..." >&2\nexit 0\n';

test('the pin is the nearest delurio.yaml up to the repository root, read as data', () => {
  const root = repo({ 'delurio.yaml': '# the release\ndelurio: 0.28.0 # pinned\ngraphs: [graphs]\n', 'graphs/edit/': '' });
  assert.deepEqual(server.findPin(path.join(root, 'graphs/edit')), { file: path.join(root, 'delurio.yaml'), version: '0.28.0' });
  // a nearer one wins; none above the repository's root is read
  fs.writeFileSync(path.join(root, 'graphs/delurio.yaml'), "delurio: '0.27.0'\n");
  assert.equal(server.findPin(path.join(root, 'graphs/edit')).version, '0.27.0');
  const inner = repo({});
  assert.equal(server.findPin(inner), null);
  fs.writeFileSync(path.join(root, 'graphs/delurio.yaml'), 'delurio: [\n');
  assert.match(server.findPin(path.join(root, 'graphs')).error, /pins no release delurio can read/);
});

test('the user cache of releases is where the CLI keeps it', () => {
  assert.equal(server.cacheRoot({ DELURIO_CACHE: '/c', HOME: '/h' }, 'linux'), '/c');
  assert.equal(server.cacheRoot({ XDG_CACHE_HOME: '/x', HOME: '/h' }, 'linux'), '/x/delurio');
  assert.equal(server.cacheRoot({ HOME: '/h' }, 'linux'), '/h/.cache/delurio');
  assert.equal(server.cacheRoot({ HOME: '/h' }, 'darwin'), '/h/Library/Caches/delurio');
  assert.equal(server.cachedRelease('/h/.cache/delurio', '0.28.0', 'linux'), '/h/.cache/delurio/cli/0.28.0/delurio');
});

test('a pinned folder is served by that release from the cache, trusted or not', () => {
  const cache = repo({ 'cli/0.28.0/delurio': withLsp });
  const root = repo({ 'delurio.yaml': 'delurio: 0.28.0\n', 'node_modules/.bin/delurio': withLsp, 'node_modules/@delurio/cli/package.json': '{"version":"0.28.0"}' });
  const env = { DELURIO_CACHE: cache, PATH: '' };
  for (const trusted of [true, false]) {
    const chosen = server.choose({ folder: root, trusted, env, platform: 'linux' });
    assert.equal(chosen.command, path.join(cache, 'cli/0.28.0/delurio'));
    assert.equal(chosen.from, 'cache');
  }
});

test("the folder's own install at the pinned version runs only once the folder is trusted", () => {
  const root = repo({ 'delurio.yaml': 'delurio: 0.28.0\n', 'node_modules/.bin/delurio': withLsp, 'node_modules/@delurio/cli/package.json': '{"version":"0.28.0"}' });
  const env = { DELURIO_CACHE: repo({}), PATH: '' };
  assert.deepEqual(server.choose({ folder: root, trusted: false, env, platform: 'linux' }).waits, path.join(root, 'node_modules/.bin/delurio'));
  const trusted = server.choose({ folder: root, trusted: true, env, platform: 'linux' });
  assert.equal(trusted.from, 'folder');
  // at another version than the pin: not started, and the words say how to get the pinned one
  fs.writeFileSync(path.join(root, 'node_modules/@delurio/cli/package.json'), '{"version":"0.27.0"}');
  const missing = server.choose({ folder: root, trusted: true, env, platform: 'linux' });
  assert.equal(missing.command, undefined);
  assert.match(missing.missing, /^delurio\.yaml pins delurio 0\.28\.0, which is not on this machine: run `pnpm dlx @delurio\/cli check`/);
});

test('with no pin: the trusted folder\'s own install, else the PATH\'s; a user\'s setting comes first', () => {
  const bin = repo({ 'delurio': withLsp });
  const env = { DELURIO_CACHE: repo({}), PATH: bin };
  const bare = repo({});
  assert.deepEqual(server.choose({ folder: bare, trusted: false, env, platform: 'linux' }), { command: path.join(bin, 'delurio'), from: 'path', pin: null });
  const own = repo({ 'node_modules/.bin/delurio': withLsp });
  assert.equal(server.choose({ folder: own, trusted: true, env, platform: 'linux' }).from, 'folder');
  assert.ok(server.choose({ folder: own, trusted: false, env, platform: 'linux' }).waits);
  assert.equal(server.choose({ folder: own, setting: '/opt/delurio', trusted: false, env, platform: 'linux' }).from, 'setting');
  assert.match(server.choose({ folder: bare, trusted: true, env: { PATH: '' }, platform: 'linux' }).missing, /^no delurio here/);
});

test('a binary is started only where its --help names delurio lsp', { skip: process.platform === 'win32' }, async () => {
  const bins = repo({ 'new/delurio': withLsp, 'old/delurio': withoutLsp });
  assert.equal((await server.hasLsp(path.join(bins, 'new/delurio'))).lsp, true);
  assert.equal((await server.hasLsp(path.join(bins, 'old/delurio'))).lsp, false);
  assert.equal((await server.hasLsp(path.join(bins, 'none/delurio'))).lsp, false);
});
