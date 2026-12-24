// What host.js answers the Zed extension: the delurio VS Code would start, a quiet server for a folder with no graphs,
// and the schemas for Zed's own servers. It is run as the extension lays it out: beside server.js and schemas.js.
'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawn, spawnSync } = require('node:child_process');
const { after, test } = require('node:test');
const { fileURLToPath } = require('node:url');

const made = [];
after(() => made.forEach((dir) => fs.rmSync(dir, { recursive: true, force: true })));

/** a temporary folder with `files` (a path ending in `/` is a folder) */
function folder(files) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'delurio-zed-ağaç 日本-'));
  made.push(root);
  for (const [rel, text] of Object.entries(files)) {
    const at = path.join(root, rel);
    fs.mkdirSync(rel.endsWith('/') ? at : path.dirname(at), { recursive: true });
    if (!rel.endsWith('/')) fs.writeFileSync(at, text, { mode: 0o755 });
  }
  return root;
}

/** the scripts as src/lib.rs writes them (its SCRIPTS) */
const read = (rel) => fs.readFileSync(path.join(__dirname, '..', rel), 'utf8');
const HOST = path.join(
  folder({
    'host.js': read('host.js'),
    'server.js': read('../vscode/server.js'),
    'schemas.js': read('../vscode/schemas.js'),
    'package.json': '{ "type": "commonjs" }\n',
  }),
  'host.js',
);

/** a delurio whose `--help` names `delurio lsp`, or not, and whose init writes the schemas, as a release's does */
const release = (lsp) => `#!/bin/sh
if [ "$1" = init ]; then
  mkdir -p .delurio/schemas && cd .delurio/schemas && echo 0.28.0 > .release
  for s in graph config catalog; do echo '{}' > $s.schema.json; done
else
  echo "  delurio check <graphs folder>..."${lsp ? '; echo "  delurio lsp [--stdio]"' : ''}
fi
`;

/** host.js run as the extension runs it, with a cache of releases and a PATH of its own */
function host(words, { cache = folder({}), PATH = '' } = {}) {
  const env = { DELURIO_CACHE: cache, HOME: cache, PATH: [PATH, '/usr/bin', '/bin'].filter(Boolean).join(path.delimiter) };
  const ran = spawnSync(process.execPath, [HOST, ...words], { encoding: 'utf8', env });
  assert.equal(ran.status, 0, ran.stderr);
  return JSON.parse(ran.stdout);
}

const unix = { skip: process.platform === 'win32' };

test('a pinned folder starts that release from the cache, from a folder inside the repository too', unix, () => {
  const cache = folder({ 'cli/0.28.0/delurio': release(true) });
  const repo = folder({ '.git/': '', 'delurio.yaml': 'delurio: 0.28.0\n', 'graphs/edit/flow.yaml': '' });
  const start = { command: path.join(cache, 'cli/0.28.0/delurio'), args: ['lsp', '--stdio'] };
  for (const at of ['', 'graphs/edit', 'graphs/edit/flow.yaml']) {
    assert.deepEqual(host(['choose', path.join(repo, at)], { cache }), { start });
  }
});

test('where the pinned release is not on the machine, or has no delurio lsp, the words say so', unix, () => {
  const repo = folder({ '.git/': '', 'delurio.yaml': 'delurio: 0.27.0\n' });
  assert.match(host(['choose', repo]).missing, /^delurio\.yaml pins delurio 0\.27\.0, which is not on this machine: run/);
  const cache = folder({ 'cli/0.27.0/delurio': release(false) });
  assert.match(host(['choose', repo], { cache }).missing, /\(the user cache of releases\) has no delurio lsp/);
});

test('graphs with no pin take the delurio on the PATH, and a folder with no graphs never does', unix, () => {
  const PATH = folder({ delurio: release(true) });
  const graphs = folder({ '.git/': '', 'apps/web/graphs/edit/flow.yaml': '' });
  assert.equal(host(['choose', graphs], { PATH }).start.command, path.join(PATH, 'delurio'));
  assert.match(host(['choose', graphs]).missing, /^no delurio here/);
  const none = folder({ '.git/': '', 'compose.yaml': '', 'node_modules/x/flow.yaml': '', '.cache/flow.yaml': '' });
  assert.deepEqual(host(['choose', none], { PATH }).start, { command: process.execPath, args: [HOST, 'idle'] });
});

test('the server of a folder with no graphs offers nothing, and ends when Zed shuts it down or goes', async () => {
  const run = (messages, end) =>
    new Promise((resolve) => {
      const p = spawn(process.execPath, [HOST, 'idle']);
      let out = '';
      p.stdout.on('data', (d) => (out += d));
      p.on('close', (code) => resolve({ code, answers: out.split(/Content-Length: \d+\r\n\r\n/).slice(1).map((m) => JSON.parse(m)) }));
      const frames = messages.map((m) => {
        const body = JSON.stringify({ jsonrpc: '2.0', ...m });
        return `Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`;
      });
      // the bytes in two parts, cut inside a character: a message is read whole or not yet
      const bytes = Buffer.from(frames.join(''));
      const cut = bytes.indexOf(Buffer.from('ğ')) + 1;
      p.stdin.write(bytes.subarray(0, cut));
      setTimeout(() => (end ? p.stdin.end(bytes.subarray(cut)) : p.stdin.write(bytes.subarray(cut))), 50);
    });
  const start = [
    { id: 1, method: 'initialize', params: { rootUri: 'file:///ağaç' } },
    { method: 'initialized', params: {} },
    { id: 2, method: 'textDocument/hover', params: {} },
  ];
  const shut = await run([...start, { id: 'bye', method: 'shutdown' }, { method: 'exit' }], false);
  assert.equal(shut.code, 0);
  assert.deepEqual(shut.answers.map((a) => a.id), [1, 2, 'bye']);
  assert.deepEqual(shut.answers[0].result.capabilities, {});
  assert.equal(shut.answers[1].error.code, -32601);
  assert.equal(shut.answers[2].result, null);
  assert.equal((await run(start, true)).code, 0);
});

test("Zed's YAML and JSON servers get the schemas of the delurio that serves the folder", unix, () => {
  const cache = folder({ 'cli/0.28.0/delurio': release(true) });
  const repo = folder({ '.git/': '', 'delurio.yaml': 'delurio: 0.28.0\ngraphs: [graphs, web (new)]\n' });
  const storage = folder({});
  const ask = (server, at = repo, binary = '') => host(['settings', server, at, storage, binary], { cache });
  const yaml = Object.entries(ask('yaml-language-server').yaml.schemas);
  assert.deepEqual(yaml.map(([url]) => path.basename(fileURLToPath(url))), ['graph.schema.json', 'config.schema.json']);
  assert.ok(yaml.every(([url]) => fs.existsSync(fileURLToPath(url))));
  // as written, and percent-encoded: the servers compare one or the other
  const encoded = encodeURI(repo);
  assert.ok(yaml[0][1].includes(`${repo}/graphs/**/*.yaml`));
  assert.ok(yaml[0][1].includes(`${encoded}/graphs/**/*.yaml`));
  assert.ok(yaml[0][1].includes(`${repo}/web *new*/**/*.yaml`));
  assert.ok(yaml[0][1].includes(`${encoded}/web%20*new*/**/*.yaml`));
  assert.ok(yaml[0][1].includes(`${repo}/**/*.binding.yaml`));
  assert.deepEqual(yaml[1][1], [`${repo}/**/delurio.yaml`, `${encoded}/**/delurio.yaml`]);
  const [catalog] = ask('json-language-server').json.schemas;
  assert.equal(path.basename(fileURLToPath(catalog.url)), 'catalog.schema.json');
  assert.ok(catalog.fileMatch.includes(`${repo}/graphs/**/catalog/*.json`));
  // the binary the person's settings name serves in place of the pinned one; a folder with no graphs is told nothing
  const build = path.join(folder({ delurio: release(true) }), 'delurio');
  assert.notDeepEqual(ask('yaml-language-server', repo, build), ask('yaml-language-server'));
  assert.equal(ask('yaml-language-server', folder({ '.git/': '' })), null);
  // with no delurio.yaml, the graphs of a repository its own install serves
  const unpinned = folder({ '.git/': '', 'graphs/a/flow.yaml': '', 'node_modules/.bin/delurio': release(true) });
  const [graphs] = Object.values(ask('yaml-language-server', unpinned).yaml.schemas);
  assert.ok(graphs.includes(`${unpinned}/graphs/**/*.yaml`));
});
