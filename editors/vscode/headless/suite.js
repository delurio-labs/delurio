// What the person sees in VS Code with the extension on a folder of graphs (run.js starts it): the server the user's
// setting names runs; a state typed that no transition reaches is found by the unit's check (T1) where it was typed;
// a target goes to its state; a rename of it writes every place that names it, as one edit; a key no flow has is
// found by the YAML extension, held to the server's own schemas with no `delurio init`. The edits stay in the buffer:
// it is reverted, the file on the disk is the same bytes at the end, and nothing is written beside the project file.
'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vscode = require('vscode');

const WAIT = Number(process.env.DELURIO_TEST_WAIT_MS ?? 180_000);

/** DELURIO_TEST_FLOW, else the smallest flow.yaml of the folder whose states name a target: a unit quick to check */
function flowToOpen(folder) {
  if (process.env.DELURIO_TEST_FLOW) return path.resolve(folder, process.env.DELURIO_TEST_FLOW);
  const found = [];
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      if (e.name.startsWith('.') || e.name === 'node_modules') continue;
      const p = path.join(dir, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.name === 'flow.yaml' && /target:\s*[A-Za-z]/.test(fs.readFileSync(p, 'utf8'))) found.push(p);
    }
  };
  walk(folder);
  found.sort((a, b) => fs.statSync(a).size - fs.statSync(b).size || a.localeCompare(b));
  assert.ok(found.length > 0, `no flow.yaml with a target under ${folder}`);
  return found[0];
}

/** what `what` gives once it gives something; else, after WAIT, an error with `why` and what `seen` gives */
async function until(what, why, seen = () => []) {
  const end = Date.now() + WAIT;
  for (;;) {
    const got = await what();
    if (got) return got;
    if (Date.now() > end) throw new Error([`${why}: not within ${WAIT / 1000} s`, ...seen()].join('\n  '));
    await new Promise((r) => setTimeout(r, 200));
  }
}

function log(line) {
  console.log(`  headless: ${line}`);
}

exports.run = async function run() {
  const folder = process.env.DELURIO_TEST_FOLDER;
  const api = await vscode.extensions.getExtension('delurio-labs.delurio-dev').activate();
  // the repository's root, where `delurio init` would write .delurio/ and .vscode/settings.json
  let root = folder;
  while (!fs.existsSync(path.join(root, 'delurio.yaml')) && path.dirname(root) !== root) root = path.dirname(root);
  const beside = () => ['.delurio', '.vscode/settings.json'].map((f) => fs.existsSync(path.join(root, f)));
  const besideBefore = beside();
  const file = flowToOpen(folder);
  const before = fs.readFileSync(file);
  log(`${path.relative(folder, file)} in ${folder}`);
  const doc = await vscode.workspace.openTextDocument(file);
  const editor = await vscode.window.showTextDocument(doc);
  const running = await until(() => api.running().find((r) => r.client.isRunning()), 'the server runs');
  assert.equal(running.command, process.env.DELURIO_TEST_SERVER);
  const info = running.client.initializeResult.serverInfo;
  log(`the server is ${info.name} ${info.version}`);

  // a finding as one types: a state no transition reaches, which the unit's check finds on a pause (T1)
  const lines = doc.getText().split('\n');
  const statesAt = lines.findIndex((l) => /^states:\s*(#.*)?$/.test(l));
  assert.ok(statesAt >= 0, 'the flow has states:');
  const indent = /^\s*/.exec(lines[statesAt + 1])[0] || '  ';
  const name = 'headlessUnreached';
  const typedAt = Date.now();
  await editor.edit((e) => e.insert(new vscode.Position(statesAt + 1, 0), `${indent}${name}:\n${indent}${indent}title: Başsız 日本\n`));
  const shown = () =>
    vscode.languages.getDiagnostics(doc.uri).map((d) => `${d.range.start.line + 1}:${d.range.start.character + 1} ${d.code} (${d.source}) ${d.message}`);
  const found = await until(
    () => vscode.languages.getDiagnostics(doc.uri).find((d) => d.code === 'state-unreachable' && d.message.includes(name)),
    'the unit check finds the state no transition reaches',
    shown,
  );
  assert.match(String(found.source), / T1$/);
  assert.deepEqual([found.range.start.line, found.range.start.character], [statesAt + 1, indent.length]);
  log(`finding ${found.code} (${found.source}) ${Date.now() - typedAt} ms after the key`);

  // go to definition: the first target's state, at its key
  const text = doc.getText();
  const m = /target:\s*([A-Za-z]\w*)/.exec(text);
  const at = doc.positionAt(m.index + m[0].length - m[1].length + 1);
  const defs = await vscode.commands.executeCommand('vscode.executeDefinitionProvider', doc.uri, at);
  assert.equal(defs.length, 1, `one definition of ${m[1]}`);
  const def = defs[0];
  const target = def.targetUri ?? def.uri;
  const range = def.targetSelectionRange ?? def.range;
  assert.equal(target.fsPath, doc.uri.fsPath);
  assert.match(doc.lineAt(range.start.line).text, new RegExp(`^\\s+${m[1]}:`));
  log(`definition of ${m[1]} at line ${range.start.line + 1}`);

  // rename: every place that names it, as one edit; not applied
  // a name of the same form: an exit's is snake_case (SPEC.md §1)
  const to = /[_.]/.test(m[1]) ? `${m[1]}_renamed` : `${m[1]}Renamed`;
  const edit = await vscode.commands.executeCommand('vscode.executeDocumentRenameProvider', doc.uri, at, to);
  const edits = edit.entries().flatMap(([uri, es]) => es.map((e) => ({ uri, e })));
  assert.ok(edits.length >= 2, `the key and a target: ${edits.length}`);
  assert.ok(edits.every(({ e }) => e.newText === to));
  assert.ok(edits.some(({ uri, e }) => uri.fsPath === doc.uri.fsPath && e.range.start.line === range.start.line));
  log(`rename of ${m[1]}: ${edits.length} places in ${new Set(edits.map(({ uri }) => uri.fsPath)).size} files`);

  // nothing written: the buffer is reverted, the file is the same bytes, and the finding goes with the text
  await vscode.commands.executeCommand('workbench.action.files.revert');
  assert.equal(doc.isDirty, false);
  assert.ok(fs.readFileSync(file).equals(before), 'the file on the disk is unchanged');
  await until(
    () => !vscode.languages.getDiagnostics(doc.uri).some((d) => d.message.includes(name)),
    'the finding goes once the text is reverted',
  );
  log('reverted; the file is unchanged');

  // the schemas with no `delurio init`: a key no flow has, typed at the top, is found by the YAML extension, held to
  // the schemas the server itself wrote into the extension's storage, not to SchemaStore's flow.yaml
  assert.equal(api.schemasGiven, true, 'the YAML extension takes the schemas');
  const key = 'headlessNoSuchKey';
  const keyTypedAt = Date.now();
  await editor.edit((e) => e.insert(new vscode.Position(0, 0), `${key}: 1\n`));
  const bySchema = await until(
    () =>
      vscode.languages
        .getDiagnostics(doc.uri)
        .find((d) => String(d.source).startsWith('yaml-schema') && d.message.includes(key)),
    "the YAML extension holds the flow to delurio's schema",
    shown,
  );
  assert.equal(bySchema.range.start.line, 0);
  assert.match(String(bySchema.source), /delurio/);
  assert.doesNotMatch(String(bySchema.source), /schemastore/i);
  log(`schema finding "${bySchema.message}" (${bySchema.source}) ${Date.now() - keyTypedAt} ms after the key`);
  await vscode.commands.executeCommand('workbench.action.files.revert');
  assert.ok(fs.readFileSync(file).equals(before), 'the file on the disk is unchanged');
  assert.deepEqual(beside(), besideBefore, 'no .delurio/ and no .vscode/settings.json written beside delurio.yaml');
  log(`nothing written beside ${path.join(root, 'delurio.yaml')}`);

  // `delurio` in the editor's terminals, where the PATH has none: it runs the server's binary
  const dirs = (process.env.PATH ?? '').split(path.delimiter).filter(Boolean);
  const onPath = dirs.some((d) => fs.existsSync(path.join(d, 'delurio')));
  if (!onPath && process.platform !== 'win32') {
    const shim = api.terminalCommand();
    assert.ok(shim, 'the terminals get a delurio');
    const help = require('node:child_process').spawnSync(shim, ['--help'], { encoding: 'utf8' });
    assert.match(`${help.stdout}${help.stderr}`, /^\s*delurio lsp\b/m);
    log(`the terminals' delurio is ${shim}`);
  }
};
