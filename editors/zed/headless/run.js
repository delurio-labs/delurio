// The extension in a real Zed with no screen: it opens a folder of graphs, types, and presses the keys a person does.
// It does so twice, at once: in a repository whose delurio.yaml pins the server's release, and in one that has no
// delurio.yaml and is served by its own install of @delurio/cli.
//
// What it holds is read from what Zed and the language servers say to each other: that release serves the folder (it is
// started from the cache or the install the extension looks in, as a wrapper that writes the exchange down), a state no
// transition reaches is found as it is typed, F12 goes to a state, F2 renames it everywhere, a key no flow has is
// marked by Zed's own YAML server from delurio's schema, and a folder with no graphs gets the quiet server. Zed's
// edits stay in its buffers: the folder's files are the same bytes at the end.
//
//   DELURIO_TEST_SERVER=<a delurio that has lsp> [DELURIO_TEST_FOLDER=<a graphs folder>] node headless/run.js
//
// Linux, with zeditor (DELURIO_TEST_ZED=<its command line>), sway, wtype and grim on the PATH: Zed has no test host, so
// it is drawn to a sway of its own with no screen, and the last pictures are headless/last-pinned.png and
// headless/last-unpinned.png. Its data, its settings and its runtime folder are temporary: a Zed the person has open is
// not touched. The YAML server is fetched once into .zed-test/, at a version a week old or more.
'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync, spawn } = require('node:child_process');

const YAML_SERVER = 'yaml-language-server@1.23.0';
const WAIT = Number(process.env.DELURIO_TEST_WAIT_MS ?? 45_000);
const here = path.join(__dirname, '..');
const zed = process.env.DELURIO_TEST_ZED ?? 'zeditor';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** what `what` gives once it gives something; else, after WAIT, an error that says `why` */
async function until(what, why) {
  for (const end = Date.now() + WAIT; Date.now() < end; await sleep(100)) {
    const got = await what();
    if (got) return got;
  }
  throw new Error(`${why}: not within ${WAIT / 1000} s`);
}

/** the messages of one side of an exchange a wrapper wrote down */
function messages(file) {
  if (!fs.existsSync(file)) return [];
  const all = fs.readFileSync(file);
  const out = [];
  for (let at = 0; ; ) {
    const end = all.indexOf('\r\n\r\n', at);
    if (end < 0) return out;
    const length = Number(/content-length: (\d+)/i.exec(all.toString('latin1', at, end))[1]);
    if (all.length < end + 4 + length) return out;
    out.push(JSON.parse(all.toString('utf8', end + 4, end + 4 + length)));
    at = end + 4 + length;
  }
}

/** a program that runs `command` and, where it serves an editor, writes both sides down in `<to>.in` and `<to>.out` */
function wrapper(file, command, to) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const text = `#!/bin/sh
case "$*" in *--stdio*) tee -a '${to}.in' | ${command} "$@" | tee -a '${to}.out' ;; *) exec ${command} "$@" ;; esac
`;
  fs.writeFileSync(file, text, { mode: 0o755 });
}

/** the extension as Zed builds it, and the YAML server; the server under test */
function prepare() {
  const server = path.resolve(process.env.DELURIO_TEST_SERVER ?? assert.fail('DELURIO_TEST_SERVER=<a delurio that has lsp>'));
  execFileSync('cargo', ['build', '--quiet', '--locked', '--target', 'wasm32-wasip2'], { cwd: here, stdio: 'inherit' });
  const wasm = path.join(here, 'extension.wasm');
  const built = fs.readFileSync(path.join(here, 'target/wasm32-wasip2/debug/delurio_zed.wasm'));
  if (!fs.existsSync(wasm) || !fs.readFileSync(wasm).equals(built)) fs.writeFileSync(wasm, built);
  const tools = path.join(here, '.zed-test');
  if (!fs.existsSync(path.join(tools, 'node_modules'))) {
    execFileSync('npm', ['install', '--prefix', tools, '--ignore-scripts', '--no-audit', '--no-fund', YAML_SERVER], { stdio: 'inherit' });
  }
  return { server, tools };
}

/** one Zed on one repository: `pinned` by its delurio.yaml, or with none and its own install */
async function inZed({ server, tools }, pinned) {
  const kind = pinned ? 'pinned' : 'unpinned';
  const log = (line) => console.log(`  headless (${kind}): ${line}`);
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'delurio-zed-'));
  const at = (...p) => path.join(profile, ...p);
  const started = [];
  try {
    // a repository with a copy of the graphs, pinned to the server's release or with an install of it; and a folder
    // with no graphs
    const repo = at('ağaç 日本 (repo)');
    fs.mkdirSync(path.join(repo, '.git'), { recursive: true });
    execFileSync(server, ['init', '--no-switch'], { cwd: repo, stdio: 'pipe' });
    const release = /^delurio: (\S+)/m.exec(fs.readFileSync(path.join(repo, 'delurio.yaml'), 'utf8'))[1];
    for (const written of ['.delurio', '.gitignore', '.vscode']) fs.rmSync(path.join(repo, written), { recursive: true });
    if (pinned) fs.writeFileSync(path.join(repo, 'delurio.yaml'), `delurio: ${release}\ngraphs: [graphs]\n`);
    else fs.rmSync(path.join(repo, 'delurio.yaml'));
    const given = path.resolve(process.env.DELURIO_TEST_FOLDER ?? path.join(here, '../../examples/notes'));
    fs.cpSync(given, path.join(repo, 'graphs'), { recursive: true });
    fs.mkdirSync(at('plain'));
    fs.writeFileSync(at('plain/compose.yaml'), 'services: {}\n');

    // Zed's own folder: the extension as `zed: install dev extension` leaves it, a link; and the person's settings
    fs.mkdirSync(at('zed/extensions/installed'), { recursive: true });
    fs.symlinkSync(here, at('zed/extensions/installed/delurio'));
    fs.mkdirSync(at('zed/config'), { recursive: true });
    const home = pinned ? at('cache/cli', release) : path.join(repo, 'node_modules/.bin');
    wrapper(path.join(home, 'delurio'), `'${server}'`, at('delurio'));
    const yamlServer = path.join(tools, 'node_modules/yaml-language-server/bin/yaml-language-server');
    wrapper(at('yaml-server'), `'${process.execPath}' '${yamlServer}'`, at('yaml'));
    const settings = {
      auto_update: false,
      auto_install_extensions: { html: false },
      autosave: 'off',
      disable_ai: true,
      languages: { YAML: { format_on_save: 'off', language_servers: ['delurio', '...'] } },
      lsp: { 'yaml-language-server': { binary: { path: at('yaml-server'), arguments: ['--stdio'] } } },
      session: { trust_all_worktrees: true },
      telemetry: { diagnostics: false, metrics: false },
    };
    fs.writeFileSync(at('zed/config/settings.json'), JSON.stringify(settings));

    // the smallest flow whose states name a target, open at the first line under `states:`
    const flows = fs.globSync('**/flow.yaml', { cwd: repo }).map((f) => path.join(repo, f));
    const flow = flows
      .filter((f) => /^states:/m.test(fs.readFileSync(f, 'utf8')) && /target: *[A-Za-z]/.test(fs.readFileSync(f, 'utf8')))
      .sort((a, b) => fs.statSync(a).size - fs.statSync(b).size)[0];
    const before = fs.readFileSync(flow, 'utf8');
    const lines = before.split('\n');
    const states = lines.findIndex((l) => /^states:/.test(l));
    const targetLine = lines.findIndex((l, i) => i > states && /target: *[A-Za-z]/.test(l));
    const target = /target: *([A-Za-z][\w.-]*)/.exec(lines[targetLine]);
    const targetColumn = target.index + target[0].length - target[1].length;

    fs.mkdirSync(at('run'), { mode: 0o700 });
    fs.writeFileSync(at('sway.cfg'), 'output HEADLESS-1 resolution 1600x1000\nxwayland disable\ndefault_border none\n');
    const { DISPLAY: _x, WAYLAND_DISPLAY: _w, SWAYSOCK: _s, HYPRLAND_INSTANCE_SIGNATURE: _h, ...rest } = process.env;
    const env = { ...rest, XDG_RUNTIME_DIR: at('run'), DELURIO_CACHE: at('cache') };
    const run = (command, args, more = {}) => {
      const out = fs.openSync(at(`${path.basename(command)}.log`), 'a');
      const p = spawn(command, args, { env: { ...env, ...more }, stdio: ['ignore', out, out], detached: true });
      started.push(p);
      return p;
    };
    run('sway', ['-c', at('sway.cfg')], { WLR_BACKENDS: 'headless', WLR_LIBINPUT_NO_DEVICES: '1' });
    env.WAYLAND_DISPLAY = await until(() => fs.readdirSync(at('run')).find((f) => /^wayland-\d+$/.test(f)), 'sway starts');
    const open = (...what) => run(zed, ['--user-data-dir', at('zed'), ...what]);
    const picture = () => execFileSync('grim', [path.join(__dirname, `last-${kind}.png`)], { env });
    const press = (...keys) => execFileSync('wtype', ['-s', '150', ...keys, '-s', '150'], { env });
    const go = (line, column) => press('-M', 'ctrl', 'g', '-m', 'ctrl', '-s', '400', `${line}:${column}`, '-s', '200', '-k', 'Return');

    const sent = () => messages(at('delurio.in'));
    const said = () => messages(at('delurio.out'));
    const answer = async (method, why) => {
      const asked = await until(() => sent().findLast((m) => m.method === method), `Zed asks ${method}`);
      return until(() => said().find((m) => m.id === asked.id && !m.method), why);
    };
    /** the last findings a server gave the flow */
    const findings = (file) =>
      messages(file).findLast((m) => m.method === 'textDocument/publishDiagnostics' && decodeURIComponent(m.params.uri).endsWith(flow))
        ?.params.diagnostics ?? [];

    try {
      const from = Date.now();
      open('--foreground', repo, `${flow}:${states + 2}:1`);
      const info = await until(() => said().find((m) => m.result?.serverInfo), 'the release serves the folder');
      assert.deepEqual([info.result.serverInfo.name, info.result.serverInfo.version], ['delurio', release]);
      await until(() => sent().find((m) => m.method === 'textDocument/didOpen'), 'Zed opens the flow');
      log(`Zed started delurio ${release} from ${pinned ? 'the cache' : "the folder's install"}, ${Date.now() - from} ms after it was opened`);
      await sleep(1500);

      const typed = Date.now();
      press('  headlessUnreached: { title: Typed }', '-k', 'Return');
      const unreached = (d) => d.code === 'state-unreachable' && d.message.includes('headlessUnreached');
      const found = await until(() => findings(at('delurio.out')).find(unreached), 'delurio finds the state typed');
      assert.match(found.source, / T1$/);
      assert.equal(found.range.start.line, states + 1);
      log(`finding ${found.code} (${found.source}) ${Date.now() - typed} ms after the first key`);
      press('-M', 'ctrl', 'z', 'z', 'z', '-m', 'ctrl');

      go(targetLine + 1, targetColumn + 2);
      press('-k', 'F12');
      const places = [(await answer('textDocument/definition', 'delurio says where the state is')).result].flat();
      const place = places[0].targetSelectionRange ?? places[0].range;
      assert.match(lines[place.start.line], new RegExp(`^\\s+${RegExp.escape(target[1])}:`));
      log(`F12 on ${target[1]}: line ${place.start.line + 1}`);

      go(targetLine + 1, targetColumn + 2);
      const to = /_/.test(target[1]) ? `${target[1]}_renamed` : `${target[1]}Renamed`;
      press('-k', 'F2', '-s', '1200', '-M', 'ctrl', 'a', '-m', 'ctrl', to, '-s', '200', '-k', 'Return');
      const renamed = (await answer('textDocument/rename', 'delurio renames the state')).result;
      const files = renamed.documentChanges?.map((c) => c.edits) ?? Object.values(renamed.changes);
      assert.ok(files.flat().length >= 2 && files.flat().every((e) => e.newText === to), JSON.stringify(renamed));
      log(`F2 on ${target[1]}: ${files.flat().length} places in ${files.length} files`);

      go(1, 1);
      press('headlessNoSuchKey: 1', '-k', 'Return');
      const marked = await until(() => findings(at('yaml.out')).find((d) => d.message.includes('headlessNoSuchKey')), "Zed's YAML server marks the key");
      assert.match(marked.source, /delurio/);
      log(`"${marked.message}" (${marked.source})`);
      picture();

      open('-n', at('plain'), at('plain/compose.yaml'));
      const quiet = () => execFileSync('ps', ['-eo', 'args'], { encoding: 'utf8' }).includes(`${at('zed/extensions/work/delurio/host/host.js')} idle`);
      await until(quiet, 'a folder with no graphs gets the quiet server');
      log('a folder with no graphs gets the quiet server');
      assert.equal(fs.readFileSync(flow, 'utf8'), before, 'the flow on the disk is unchanged');
      const kept = ['.git', pinned ? 'delurio.yaml' : 'node_modules', 'graphs'].sort();
      assert.deepEqual(fs.readdirSync(repo).sort(), kept, 'nothing is written into the repository');
    } catch (e) {
      picture();
      const zedLog = fs.readFileSync(at(`${path.basename(zed)}.log`), 'utf8').split('\n');
      console.error(zedLog.filter((l) => /delurio|ERROR|panic/i.test(l)).slice(-25).join('\n'));
      throw e;
    }
  } finally {
    // each with its children: the process groups this run started, and no other
    for (const p of started.reverse()) {
      try {
        process.kill(-p.pid, 'SIGKILL');
      } catch {
        // gone
      }
    }
    if (process.env.DELURIO_TEST_KEEP) log(`kept ${profile}`);
    else fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  }
}

async function main() {
  const made = prepare();
  const ran = await Promise.allSettled([true, false].map((pinned) => inZed(made, pinned)));
  for (const { reason } of ran.filter((r) => r.status === 'rejected')) {
    console.error(reason);
    process.exitCode = 1;
  }
}

main();
