// delurio (dev): `delurio lsp` in VS Code (F(lsp.serve)), one server for each project of the workspace's folders, from
// the release the project's repository pins (server.js). A folder that is in a project is served as it is; one that
// holds several repositories has a server for each project under it (projects.js). A dev extension: it is run from this
// folder (README.md) and never published.
//
// - What runs, and from where, is said once in the output channel "delurio" and on the status bar.
// - In a folder VS Code does not trust, only a pinned release from the user's cache runs: never the folder's own
//   install, which waits for the trust (`onDidGrantWorkspaceTrust`).
// - When a delurio.yaml changes, comes or goes (an edit, a pull, a branch switch), the folder's projects are looked for
//   again and each one's server is chosen again: a change that moves to another release stops the old server and starts
//   the new one; else the server reads the pin itself (F(lsp.serve) `PIN_CHANGED`). The editor's unsaved text stays
//   either way.
// - The YAML extension (redhat.vscode-yaml) takes the graphs' schemas from the delurio that serves the folder
//   (schemas.js): no `delurio init`, and nothing written into the repository.
// - Where no `delurio` is on the PATH, the editor's terminals get one: the binary that serves a folder, which runs the
//   release the repository there pins (every delurio from 0.27.0 on does), from the extension's storage.
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const vscode = require('vscode');
const { LanguageClient } = require('vscode-languageclient/node');
const server = require('./server');
const schemas = require('./schemas');
const { projectsOf } = require('./projects');

/** the settings `delurio lsp` takes at `initialize` (crates/delurio-lsp/src/lib.rs `Init`) */
const CHECK_SETTINGS = ['pauseMs', 'unitMemoryMb', 'folderMemoryMb', 'folderThreads', 'saveOnlyAfterMs'];

/** each project's server, by the project's URI: `{ client, command, folder }`, `folder` the workspace folder's URI */
const running = new Map();
/** the projects nothing runs for, by the project's URI: the words that say why, said once */
const without = new Map();
/** the linked worktrees left for a file of theirs to be opened, by the workspace folder's URI: their paths */
const left = new Map();
/** the linked worktrees a file of which was opened: their paths */
const opened = new Set();
/** what is being done with the servers: one thing at a time */
let turn = Promise.resolve();
let output;
let status;
/** the extension's context: its storage, and the terminals' environment */
let extension;
/** the `delurio` the editor's terminals run, where one was given */
let terminalShim;

/** a line in the output channel "delurio", and in the extension host's log */
function say(line) {
  output.info(line);
  console.log(`delurio: ${line}`);
}

/** the user's own `delurio.server.path`: a workspace's setting would start a binary the folder names */
function serverPath(folder) {
  const inspected = vscode.workspace.getConfiguration('delurio', folder.uri).inspect('server.path');
  return inspected?.globalValue || undefined;
}

/** the check's settings the person gave: VS Code gives a number setting left unset as 0, which the server must not get */
function initializationOptions(folder) {
  const config = vscode.workspace.getConfiguration('delurio.check', folder.uri);
  const check = {};
  for (const name of CHECK_SETTINGS) {
    const i = config.inspect(name);
    const value = i?.workspaceFolderValue ?? i?.workspaceValue ?? i?.globalValue;
    if (typeof value === 'number') check[name] = value;
  }
  return { check };
}

function showStatus() {
  const shown = [...running.values()];
  if (shown.length === 0) {
    status.hide();
    return;
  }
  const labels = new Set(shown.map((r) => r.label));
  status.text = labels.size === 1 ? shown[0].label : `delurio (${shown.length} projects)`;
  status.tooltip = shown.map((r) => r.tooltip).join('\n');
  status.command = 'delurio.showOutput';
  status.show();
}

/** the delurio that serves the project at `root` of a workspace folder (server.js) */
function chooseFor(folder, root) {
  return server.choose({ folder: root, setting: serverPath(folder), trusted: vscode.workspace.isTrusted });
}

/** what a project is called in the output: the workspace folder's name, and its path under it */
function nameOf(folder, root) {
  const rel = path.relative(folder.uri.fsPath, root);
  return rel ? path.join(folder.name, rel) : folder.name;
}

/** a project nothing runs for: the words in the output, and in a message where `warning` is given; once for the same */
function nothingRuns(key, line, warning) {
  if (without.get(key) === line) return;
  without.set(key, line);
  say(line);
  if (warning) void vscode.window.showWarningMessage(`delurio: ${warning}`);
}

async function start(folder, root) {
  const uri = vscode.Uri.file(root);
  const key = uri.toString();
  const chosen = chooseFor(folder, root);
  const where = nameOf(folder, root);
  // a message names the project where the folder holds several
  const named = (words) => (root === folder.uri.fsPath ? words : `${where}: ${words}`);
  const pinned = chosen.pin?.version
    ? `${path.basename(chosen.pin.file)} pins ${chosen.pin.version}`
    : chosen.pin?.error ?? 'no pin';
  if (chosen.waits) {
    nothingRuns(key, `${where}: ${pinned}; the folder's own delurio (${chosen.waits}) runs once VS Code trusts the folder`);
    return;
  }
  if (chosen.missing) {
    nothingRuns(key, `${where}: ${chosen.missing}`, named(chosen.missing));
    return;
  }
  const probe = await server.hasLsp(chosen.command);
  if (!probe.lsp) {
    const words = `${chosen.command} (${server.from(chosen)}) has no delurio lsp: the release that has it is newer than the pin`;
    nothingRuns(key, `${where}: ${pinned}; ${words}`, named(words));
    return;
  }
  without.delete(key);
  const client = new LanguageClient(
    'delurio',
    `delurio (${where})`,
    { command: chosen.command, args: ['lsp', '--stdio'], options: { cwd: root } },
    {
      documentSelector: [
        { scheme: 'file', language: 'yaml', pattern: `${uri.fsPath}/**/*` },
        { scheme: 'file', language: 'json', pattern: `${uri.fsPath}/**/*` },
      ],
      // the server's root (`initialize`'s workspaceFolders)
      workspaceFolder: { uri, name: path.basename(root), index: folder.index },
      outputChannel: output,
      initializationOptions: initializationOptions(folder),
    },
  );
  running.set(key, {
    client,
    command: chosen.command,
    folder: folder.uri.toString(),
    label: chosen.pin?.version ? `delurio ${chosen.pin.version}` : 'delurio (no pin)',
    tooltip: `${where}: ${pinned}; ${chosen.command}, from ${server.from(chosen)}`,
  });
  say(`${where}: ${pinned}; runs ${chosen.command} lsp, from ${server.from(chosen)}`);
  showStatus();
  try {
    await client.start();
    const info = client.initializeResult?.serverInfo;
    if (info) say(`${where}: the server is ${info.name} ${info.version}`);
    giveTerminalCommand(chosen.command);
  } catch (e) {
    say(`${where}: the server did not start: ${e?.message ?? e}`);
    running.delete(key);
    showStatus();
  }
}

/**
 * `delurio` in the editor's terminals, where the PATH has none: a command in the extension's storage that runs
 * `command`, put first on the PATH of the terminals opened from now on. A delurio on the PATH is left alone.
 */
function giveTerminalCommand(command) {
  if (!extension || server.onPath()) return;
  const bin = path.join(extension.globalStorageUri.fsPath, 'bin');
  const win = process.platform === 'win32';
  const shim = path.join(bin, win ? 'delurio.cmd' : 'delurio');
  const text = win ? `@"${command}" %*\r\n` : `#!/bin/sh\nexec '${command.replaceAll("'", "'\\''")}' "$@"\n`;
  try {
    fs.mkdirSync(bin, { recursive: true });
    fs.writeFileSync(shim, text, { mode: 0o755 });
  } catch (e) {
    say(`no delurio for the terminals: ${shim} cannot be written: ${e.message}`);
    return;
  }
  const env = extension.environmentVariableCollection;
  env.description = 'delurio: the release the folder pins, as `delurio`';
  env.prepend('PATH', bin + path.delimiter);
  terminalShim = shim;
  say(`the editor's terminals run ${command} as delurio (${shim})`);
}

async function stop(key) {
  const r = running.get(key);
  running.delete(key);
  showStatus();
  if (r) await r.client.stop().catch(() => undefined);
}

/** `work` once what is being done is done: two changes at once, or two open folders with one project, start it once */
function inTurn(work) {
  turn = turn.then(work).catch((e) => say(`the servers were not chosen: ${e?.message ?? e}`));
  return turn;
}

/**
 * A server for each project of the folder, and none for one that is gone: a project whose binary is the one running
 * keeps its server, unless `again`. A linked worktree waits for a file of it to be opened.
 */
function serve(folder, again = false) {
  return inTurn(async () => {
    const of = folder.uri.toString();
    const found = await projectsOf(folder.uri.fsPath);
    const waits = found.filter((p) => p.linked && !opened.has(p.root)).map((p) => p.root);
    if (waits.length > 0 && waits.join() !== left.get(of)?.join()) {
      const names = waits.map((root) => path.relative(folder.uri.fsPath, root)).join(', ');
      say(`${folder.name}: linked worktrees, each served once a file of it is opened: ${names}`);
    }
    left.set(of, waits);
    const roots = new Map(
      found.filter((p) => !waits.includes(p.root)).map((p) => [vscode.Uri.file(p.root).toString(), p.root]),
    );
    const stays = (key, r) => !again && roots.has(key) && chooseFor(folder, roots.get(key)).command === r.command;
    const ends = [...running].filter(([key, r]) => r.folder === of && !stays(key, r)).map(([key]) => key);
    await Promise.all(ends.map(stop));
    if (again) for (const key of roots.keys()) without.delete(key);
    await Promise.all([...roots].filter(([key]) => !running.has(key)).map(([, root]) => start(folder, root)));
  });
}

/** a workspace folder that is closed: its servers stop */
function close(folder) {
  return inTurn(async () => {
    const of = folder.uri.toString();
    left.delete(of);
    await Promise.all([...running].filter(([, r]) => r.folder === of).map(([key]) => stop(key)));
  });
}

async function serveAll(again = false) {
  await Promise.all((vscode.workspace.workspaceFolders ?? []).map((folder) => serve(folder, again)));
}

const restartAll = () => serveAll(true);

/** a project's file changed, came or went: each folder it may say something of looks again at what serves it */
async function repinned(uri) {
  for (const folder of vscode.workspace.workspaceFolders ?? []) {
    const file = uri.fsPath;
    const at = folder.uri.fsPath;
    // the file is in the folder, or above it in its repository
    if (file.startsWith(at + path.sep) || at.startsWith(path.dirname(file) + path.sep)) await serve(folder);
  }
}

/** a document was opened: the linked worktree it is in, where that was left for it, is served from now on */
function openedDocument(document) {
  if (document.uri.scheme !== 'file' || !['yaml', 'json'].includes(document.languageId)) return;
  for (const folder of vscode.workspace.workspaceFolders ?? []) {
    const root = left.get(folder.uri.toString())?.find((r) => document.uri.fsPath.startsWith(r + path.sep));
    if (!root || opened.has(root)) continue;
    opened.add(root);
    void serve(folder);
  }
}

/** the YAML extension's schema of each graph file, from the delurio that serves its folder (schemas.js) */
async function giveSchemas(context) {
  const yaml = vscode.extensions.getExtension('redhat.vscode-yaml');
  if (!yaml) {
    say(
      "the YAML extension (redhat.vscode-yaml) is not installed: the graphs' keys have no completion or hover from " +
        "delurio's schemas; install it, and they follow the release the folder pins",
    );
    return false;
  }
  const api = await yaml.activate();
  const told = new Set();
  const requestSchema = schemas.contributor({
    storage: context.globalStorageUri.fsPath,
    serving: (dir) => {
      const folder = vscode.workspace.getWorkspaceFolder(vscode.Uri.file(dir));
      const chosen = server.choose({
        folder: dir,
        setting: folder ? serverPath(folder) : undefined,
        trusted: vscode.workspace.isTrusted,
      });
      return chosen.command;
    },
    said: (line) => {
      if (!told.has(line)) say(line);
      told.add(line);
    },
  });
  const given = api?.registerContributor?.('delurio', requestSchema, () => undefined);
  say(
    given
      ? "the YAML extension takes the graphs' schemas from the delurio that serves each folder"
      : 'the YAML extension took no schema contributor',
  );
  return Boolean(given);
}

async function activate(context) {
  extension = context;
  output = vscode.window.createOutputChannel('delurio', { log: true });
  status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Right, 100);
  const watcher = vscode.workspace.createFileSystemWatcher(`**/${server.FILE}`);
  context.subscriptions.push(
    output,
    status,
    watcher,
    watcher.onDidCreate(repinned),
    watcher.onDidChange(repinned),
    watcher.onDidDelete(repinned),
    vscode.workspace.onDidSaveTextDocument((d) => path.basename(d.uri.fsPath) === server.FILE && repinned(d.uri)),
    vscode.workspace.onDidOpenTextDocument(openedDocument),
    vscode.commands.registerCommand('delurio.restart', restartAll),
    vscode.commands.registerCommand('delurio.showOutput', () => output.show()),
    vscode.workspace.onDidGrantWorkspaceTrust(restartAll),
    vscode.workspace.onDidChangeConfiguration((e) => e.affectsConfiguration('delurio') && restartAll()),
    vscode.workspace.onDidChangeWorkspaceFolders(async (e) => {
      await Promise.all(e.removed.map(close));
      // every folder, not the added alone: a project of one that closed may be another's too
      await serveAll();
    }),
  );
  const schemasGiven = await giveSchemas(context).catch((e) => {
    say(`the YAML extension took no schemas: ${e?.message ?? e}`);
    return false;
  });
  await serveAll();
  vscode.workspace.textDocuments.forEach(openedDocument);
  // for the headless test (headless/): what runs for each project, and whether the YAML extension takes the schemas
  return {
    running: () => [...running.entries()].map(([project, r]) => ({ project, command: r.command, client: r.client })),
    schemasGiven,
    terminalCommand: () => terminalShim,
  };
}

async function deactivate() {
  await turn;
  await Promise.all([...running.values()].map((r) => r.client.stop().catch(() => undefined)));
  running.clear();
}

module.exports = { activate, deactivate };
