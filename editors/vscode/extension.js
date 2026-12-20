// delurio (dev): `delurio lsp` in VS Code (F(lsp.serve)), one server for each workspace folder, from the release the
// folder's repository pins (server.js). A dev extension: it is run from this folder (README.md) and never published.
//
// - What runs, and from where, is said once in the output channel "delurio" and on the status bar.
// - In a folder VS Code does not trust, only a pinned release from the user's cache runs: never the folder's own
//   install, which waits for the trust (`onDidGrantWorkspaceTrust`).
// - When the pin changes (an edit of delurio.yaml, a pull, a branch switch), the folder's server is chosen again: a
//   change that moves to another release stops the old server and starts the new one; else the server reads the pin
//   itself (F(lsp.serve) `PIN_CHANGED`). The editor's unsaved text stays either way.
'use strict';

const path = require('node:path');
const vscode = require('vscode');
const { LanguageClient } = require('vscode-languageclient/node');
const server = require('./server');

/** the settings `delurio lsp` takes at `initialize` (crates/delurio/src/lsp/mod.rs `Init`) */
const CHECK_SETTINGS = ['pauseMs', 'unitMemoryMb', 'folderMemoryMb', 'folderThreads', 'saveOnlyAfterMs'];

/** each workspace folder's server, by the folder's URI: `{ client, command }` */
const running = new Map();
let output;
let status;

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
  const one = shown[0];
  status.text = one.label;
  status.tooltip = shown.map((r) => r.tooltip).join('\n');
  status.command = 'delurio.showOutput';
  status.show();
}

async function start(folder) {
  const key = folder.uri.toString();
  const chosen = server.choose({ folder: folder.uri.fsPath, setting: serverPath(folder), trusted: vscode.workspace.isTrusted });
  const where = folder.name;
  const pinned = chosen.pin?.version
    ? `${path.basename(chosen.pin.file)} pins ${chosen.pin.version}`
    : chosen.pin?.error ?? 'no pin';
  if (chosen.waits) {
    say(`${where}: ${pinned}; the folder's own delurio (${chosen.waits}) runs once VS Code trusts the folder`);
    return;
  }
  if (chosen.missing) {
    say(`${where}: ${chosen.missing}`);
    void vscode.window.showWarningMessage(`delurio: ${chosen.missing}`);
    return;
  }
  const probe = await server.hasLsp(chosen.command);
  if (!probe.lsp) {
    const words = `${chosen.command} (${server.from(chosen)}) has no delurio lsp: the release that has it is newer than the pin`;
    say(`${where}: ${pinned}; ${words}`);
    void vscode.window.showWarningMessage(`delurio: ${words}`);
    return;
  }
  const client = new LanguageClient(
    'delurio',
    `delurio (${where})`,
    { command: chosen.command, args: ['lsp', '--stdio'], options: { cwd: folder.uri.fsPath } },
    {
      documentSelector: [
        { scheme: 'file', language: 'yaml', pattern: `${folder.uri.fsPath}/**/*` },
        { scheme: 'file', language: 'json', pattern: `${folder.uri.fsPath}/**/*` },
      ],
      workspaceFolder: folder,
      outputChannel: output,
      initializationOptions: initializationOptions(folder),
    },
  );
  running.set(key, {
    client,
    command: chosen.command,
    label: chosen.pin?.version ? `delurio ${chosen.pin.version}` : 'delurio (no pin)',
    tooltip: `${where}: ${pinned}; ${chosen.command}, from ${server.from(chosen)}`,
  });
  say(`${where}: ${pinned}; runs ${chosen.command} lsp, from ${server.from(chosen)}`);
  showStatus();
  try {
    await client.start();
    const info = client.initializeResult?.serverInfo;
    if (info) say(`${where}: the server is ${info.name} ${info.version}`);
  } catch (e) {
    say(`${where}: the server did not start: ${e?.message ?? e}`);
    running.delete(key);
    showStatus();
  }
}

async function stop(folder) {
  const key = folder.uri.toString();
  const r = running.get(key);
  running.delete(key);
  showStatus();
  if (r) await r.client.stop().catch(() => undefined);
}

async function restart(folder) {
  await stop(folder);
  await start(folder);
}

async function restartAll() {
  await Promise.all((vscode.workspace.workspaceFolders ?? []).map(restart));
}

/** a project's file changed: each folder it may pin is chosen again, and restarted where another binary would serve */
async function repinned(uri) {
  for (const folder of vscode.workspace.workspaceFolders ?? []) {
    const file = uri.fsPath;
    const at = folder.uri.fsPath;
    // the file is in the folder, or above it in its repository
    if (!(file.startsWith(at + path.sep) || at.startsWith(path.dirname(file) + path.sep) || at === path.dirname(file))) {
      continue;
    }
    const chosen = server.choose({ folder: at, setting: serverPath(folder), trusted: vscode.workspace.isTrusted });
    const now = running.get(folder.uri.toString());
    if (now?.command !== chosen.command) {
      say(`${folder.name}: ${server.FILE} changed: the server is chosen again`);
      await restart(folder);
    }
  }
}

async function activate(context) {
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
    vscode.commands.registerCommand('delurio.restart', restartAll),
    vscode.commands.registerCommand('delurio.showOutput', () => output.show()),
    vscode.workspace.onDidGrantWorkspaceTrust(restartAll),
    vscode.workspace.onDidChangeConfiguration((e) => e.affectsConfiguration('delurio') && restartAll()),
    vscode.workspace.onDidChangeWorkspaceFolders(async (e) => {
      await Promise.all(e.removed.map(stop));
      await Promise.all(e.added.map(start));
    }),
  );
  await Promise.all((vscode.workspace.workspaceFolders ?? []).map(start));
  // for the headless test (test/headless): what runs for each folder
  return { running: () => [...running.entries()].map(([folder, r]) => ({ folder, command: r.command, client: r.client })) };
}

async function deactivate() {
  await Promise.all([...running.values()].map((r) => r.client.stop().catch(() => undefined)));
  running.clear();
}

module.exports = { activate, deactivate };
