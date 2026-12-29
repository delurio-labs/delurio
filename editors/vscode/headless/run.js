// The extension in a real VS Code with no screen: it opens a folder of graphs, and the suite (suite.js) holds what the
// person sees there: a finding as they type, go to definition, and rename. Nothing is written to the folder: the
// suite's edits stay in the editor's buffer and are reverted. Then a folder that holds several repositories
// (several.js), and the package `node package.js` makes, installed as a person installs it.
//
//   DELURIO_TEST_SERVER=<a delurio that has lsp> [DELURIO_TEST_FOLDER=<a graphs folder>] [DELURIO_TEST_FLOW=<its flow.yaml>] \
//     node headless/run.js
//
// DELURIO_TEST_FOLDER is the CLI's examples/notes unless given (delurio's own graphs: ~/delurio/graphs). A folder no
// delurio.yaml pins is copied as the graphs of a repository pinned to the server's release, as `delurio init` would
// pin it, and nothing else of it is written. VS Code 1.150.0 and the YAML extension (redhat.vscode-yaml 2.0.0, from
// Open VSX, its bytes checked) are fetched once into .vscode-test/. On Linux with no display, it draws to Xvfb where
// `xvfb-run` is on the PATH (`xvfb-run -a node headless/run.js`), else to Chromium's headless platform
// (`--ozone-platform=headless`). DELURIO_TEST_CODE=<a VS Code or Cursor binary> runs that editor instead, and
// DELURIO_TEST_CODE_CLI=<its command line> installs the YAML extension where it is not VS Code's `bin/code` (Cursor's
// `bin/cursor`).
'use strict';

const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const { runTests, downloadAndUnzipVSCode, resolveCliPathFromVSCodeExecutablePath } = require('@vscode/test-electron');
const server = require('../server');
const schemas = require('../schemas');

/** a release a week old or more, as the repository's supply-chain rule asks of what it pins */
const VSCODE = '1.150.0';

/** the YAML extension the schemas are given to: its last release, 16 Oct 2026, and its bytes */
const YAML = {
  version: '2.0.0',
  url: 'https://open-vsx.org/api/redhat/vscode-yaml/2.0.0/file/redhat.vscode-yaml-2.0.0.vsix',
  sha256: '4bba62ccda962b720dcb0829e85cf4109c94e86653dcd39fd7500c3687ad8c60',
};

/** the YAML extension's package, fetched once into .vscode-test/ and checked */
async function yamlExtension() {
  const file = path.join(__dirname, '..', '.vscode-test', `redhat.vscode-yaml-${YAML.version}.vsix`);
  if (!fs.existsSync(file)) {
    const res = await fetch(YAML.url);
    if (!res.ok) throw new Error(`${YAML.url}: ${res.status}`);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(`${file}.part`, Buffer.from(await res.arrayBuffer()));
    fs.renameSync(`${file}.part`, file);
  }
  const sum = crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
  if (sum !== YAML.sha256) throw new Error(`${file}: sha256 ${sum}, not ${YAML.sha256}`);
  return file;
}

/** the folder to open: as given where a delurio.yaml pins it, else a pinned repository with a copy of it as graphs */
function pinnedFolder(folder, serverBinary, profile) {
  if (server.findPin(folder)) return folder;
  const release = schemas.schemasOf(serverBinary, path.join(profile, 'release')).release;
  if (!release) throw new Error(`${serverBinary} gives no release: a delurio from 0.27.0 on`);
  const repo = path.join(profile, 'repo');
  fs.mkdirSync(path.join(repo, '.git'), { recursive: true });
  fs.writeFileSync(path.join(repo, server.FILE), `delurio: ${release}\ngraphs: [graphs]\n`);
  fs.cpSync(folder, path.join(repo, 'graphs'), { recursive: true });
  return path.join(repo, 'graphs');
}

/** a folder of repositories side by side with the graphs of `folder`: one pinned, one not, and a linked worktree */
function severalRepositories(folder, serverBinary, profile) {
  const { release } = schemas.schemasOf(serverBinary, path.join(profile, 'release'));
  const root = path.join(profile, 'several');
  for (const [name, git, pinned] of [
    ['pinned', null, true],
    ['unpinned', null, false],
    ['worktrees/fix', `gitdir: ${path.join(root, 'pinned/.git/worktrees/fix')}\n`, true],
  ]) {
    const repo = path.join(root, name);
    fs.cpSync(folder, path.join(repo, 'graphs'), { recursive: true });
    if (git) fs.writeFileSync(path.join(repo, '.git'), git);
    else fs.mkdirSync(path.join(repo, '.git'));
    if (pinned) fs.writeFileSync(path.join(repo, server.FILE), `delurio: ${release}\ngraphs: [graphs]\n`);
  }
  return root;
}

/** the package installed in a profile of its own: the editor lists it */
function installPackage(cli, profile) {
  const vsix = path.join(profile, 'delurio-dev.vsix');
  const made = spawnSync(process.execPath, [path.join(__dirname, '../package.js'), vsix], { encoding: 'utf8' });
  if (made.status !== 0) throw new Error(`package.js: ${made.stderr}`);
  const args = [`--user-data-dir=${path.join(profile, 'installed-user')}`, `--extensions-dir=${path.join(profile, 'installed')}`];
  const shell = process.platform === 'win32';
  const install = spawnSync(cli, [...args, '--install-extension', vsix], { encoding: 'utf8', shell });
  const list = spawnSync(cli, [...args, '--list-extensions', '--show-versions'], { encoding: 'utf8', shell });
  const listed = list.stdout.split(/\r?\n/).find((l) => l.startsWith('delurio-labs.delurio-dev@'));
  if (!listed) throw new Error(`the package was not installed: ${install.stderr || install.stdout}\n${list.stdout}`);
  console.log(`  headless: installed ${listed} from its package`);
}

async function main() {
  const binary = process.env.DELURIO_TEST_SERVER;
  if (!binary) throw new Error('DELURIO_TEST_SERVER=<a delurio that has lsp> (cargo build -p delurio: target/debug/delurio)');
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'delurio-vscode-'));
  const given = path.resolve(process.env.DELURIO_TEST_FOLDER ?? path.join(__dirname, '../../../examples/notes'));
  const folder = pinnedFolder(given, path.resolve(binary), profile);
  // the YAML extension, alone in the profile's extensions
  const code = process.env.DELURIO_TEST_CODE ?? (await downloadAndUnzipVSCode(VSCODE));
  const cli = process.env.DELURIO_TEST_CODE_CLI ?? resolveCliPathFromVSCodeExecutablePath(code);
  const installed = spawnSync(
    cli,
    [
      `--user-data-dir=${path.join(profile, 'user')}`,
      `--extensions-dir=${path.join(profile, 'extensions')}`,
      '--install-extension',
      await yamlExtension(),
    ],
    { encoding: 'utf8', shell: process.platform === 'win32' },
  );
  if (installed.status !== 0) {
    throw new Error(`the YAML extension was not installed: ${installed.stderr || installed.stdout}`);
  }
  // the user's settings: the server to start, and nothing saved behind the suite's back
  fs.mkdirSync(path.join(profile, 'user/User'), { recursive: true });
  fs.writeFileSync(
    path.join(profile, 'user/User/settings.json'),
    JSON.stringify({ 'delurio.server.path': path.resolve(binary), 'files.autoSave': 'off', 'window.restoreWindows': 'none' }),
  );
  const display = process.platform === 'linux' && !process.env.DISPLAY && !process.env.WAYLAND_DISPLAY;
  const open = (at, suite, env) =>
    runTests({
      vscodeExecutablePath: code,
      extensionDevelopmentPath: path.join(__dirname, '..'),
      extensionTestsPath: path.join(__dirname, suite),
      launchArgs: [
        at,
        `--user-data-dir=${path.join(profile, 'user')}`,
        `--extensions-dir=${path.join(profile, 'extensions')}`,
        ...(display ? ['--ozone-platform=headless', '--disable-gpu'] : []),
      ],
      extensionTestsEnv: { DELURIO_TEST_SERVER: path.resolve(binary), DELURIO_TEST_FOLDER: at, ...env },
    });
  try {
    installPackage(cli, profile);
    const flow = process.env.DELURIO_TEST_FLOW;
    process.exitCode = await open(folder, 'suite.js', flow ? { DELURIO_TEST_FLOW: flow } : {});
    const notes = path.join(__dirname, '../../../examples/notes');
    const several = severalRepositories(notes, path.resolve(binary), profile);
    const exit = await open(several, 'several.js', { DELURIO_TEST_FLOW: 'graphs/archive/flow.yaml' });
    process.exitCode ||= exit;
  } finally {
    fs.rmSync(profile, { recursive: true, force: true });
  }
}

main().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
