// What the person sees with a folder open that holds several repositories (run.js lays it out): a server for each
// project, whose root is the project and not the open folder; none for a linked worktree until a file of it is opened,
// and then one more.
'use strict';

const assert = require('node:assert/strict');
const path = require('node:path');
const vscode = require('vscode');

const WAIT = Number(process.env.DELURIO_TEST_WAIT_MS ?? 180_000);

exports.run = async function run() {
  const folder = process.env.DELURIO_TEST_FOLDER;
  const api = await vscode.extensions.getExtension('delurio-labs.delurio-dev').activate();
  const served = () => {
    const up = api.running().filter((r) => r.client.isRunning());
    return up.map((r) => path.relative(folder, vscode.Uri.parse(r.project).fsPath).split(path.sep).join('/')).sort();
  };
  const until = async (wanted) => {
    const end = Date.now() + WAIT;
    while (served().join() !== wanted.join()) {
      if (Date.now() > end) throw new Error(`served: ${served().join()}, not ${wanted.join()}, within ${WAIT / 1000} s`);
      await new Promise((r) => setTimeout(r, 200));
    }
    console.log(`  headless: served: ${wanted.join(', ')}`);
  };
  await until(['pinned', 'unpinned']);

  // each server answers for its own project: the outline of a flow, from one server
  const outline = async (project) => {
    const doc = await vscode.workspace.openTextDocument(path.join(folder, project, process.env.DELURIO_TEST_FLOW));
    await vscode.window.showTextDocument(doc);
    const end = Date.now() + WAIT;
    for (;;) {
      const symbols = await vscode.commands.executeCommand('vscode.executeDocumentSymbolProvider', doc.uri);
      if (symbols?.length > 0) return symbols;
      if (Date.now() > end) throw new Error(`${project}: no outline within ${WAIT / 1000} s`);
      await new Promise((r) => setTimeout(r, 200));
    }
  };
  const [one, other] = [await outline('pinned'), await outline('unpinned')];
  assert.deepEqual(one.map((s) => s.name), other.map((s) => s.name));

  await until(['pinned', 'unpinned']);
  await outline('worktrees/fix');
  await until(['pinned', 'unpinned', 'worktrees/fix']);
};
