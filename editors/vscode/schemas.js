// The editor's schemas with no `delurio init` and nothing written into the repository: in a repository with a
// delurio.yaml, every YAML file under its graphs folders, every binding and delurio.yaml itself are held to the schemas
// of the delurio that serves the folder (server.js), given to the YAML extension (redhat.vscode-yaml) through its API.
//
// - The YAML extension asks its contributors before the settings and SchemaStore (yaml-language-server
//   `getSchemaForResource`: only a file's own modeline or `$schema` comes first). A flow.yaml is held to delurio's
//   flow, not to the catalog SchemaStore gives every file of that name, and the `.vscode/settings.json` an earlier
//   `delurio init` wrote changes nothing.
// - The schemas are the serving binary's own: it writes them once, with `delurio init --no-switch` in a scratch folder
//   of the extension's storage (every release from 0.27.0 on has it; about 10 ms), kept by the binary's path, size and
//   time, so a release or a build is asked once. A binary whose init writes none gives no schema, and the YAML
//   extension goes on as before.
// - The YAML extension asks for a file's schema with no wait, so the answer is read from the disk.
// - JSON catalogs are not covered: VS Code's JSON extension takes no contributor. `delurio init` still points
//   `.vscode/settings.json` at them, for those who want the files.
'use strict';

const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { pathToFileURL, fileURLToPath } = require('node:url');
const server = require('./server');

/** the schema of a graph file of any kind, which takes each kind's from beside it, and the project file's */
const GRAPH = 'graph.schema.json';
const CONFIG = 'config.schema.json';

/** the file in a release's schemas folder that names the release (crates/delurio-core/src/init.rs `RELEASE_MARK`) */
const RELEASE_MARK = '.release';

/** a binding, wherever it is: the names `delurio init` holds to the graph schema (init.rs `settings`) */
function isBinding(name) {
  if (!name.endsWith('.yaml')) return false;
  return name === 'binding.yaml' || name.startsWith('binding.') || name.endsWith('.binding.yaml');
}

/** the graphs folders a project's file names, from its folder (SPEC.md §14 `graphs`; default: graphs), absolute */
function graphFolders(pinFile) {
  let text = '';
  try {
    text = fs.readFileSync(pinFile, 'utf8');
  } catch {
    // unreadable: the default
  }
  const lines = text.split(/\r?\n/);
  const at = lines.findIndex((l) => /^graphs\s*:/.test(l));
  let named = [];
  if (at >= 0) {
    const value = lines[at].replace(/^graphs\s*:/, '').replace(/\s+#.*$/, '').trim();
    const unquote = (s) => s.trim().replace(/^(["'])(.*)\1$/, '$2');
    if (value.startsWith('[')) {
      named = value.replace(/^\[|\]$/g, '').split(',').map(unquote).filter(Boolean);
    } else if (value) {
      named = [unquote(value)];
    } else {
      for (const l of lines.slice(at + 1)) {
        const item = /^\s+-\s+(.*?)\s*(?:#.*)?$/.exec(l);
        if (item) named.push(unquote(item[1]));
        else if (/^\S/.test(l)) break;
      }
    }
  }
  if (named.length === 0) named = ['graphs'];
  const dir = path.dirname(pinFile);
  return named.map((g) => path.resolve(dir, g));
}

/** the schema `file` is held to, by its place in its project: GRAPH, CONFIG or none */
function schemaNameOf(file, pin) {
  const name = path.basename(file);
  if (name === server.FILE) return CONFIG;
  if (!name.endsWith('.yaml')) return null;
  const root = path.dirname(pin.file);
  const inside = (dir) => file.startsWith(dir + path.sep);
  if (graphFolders(pin.file).some(inside)) return GRAPH;
  if (isBinding(name) && inside(root)) return GRAPH;
  return null;
}

/** the folder of the schemas `command` writes, by the binary's path, size and time */
function keyOf(command) {
  const st = fs.statSync(command);
  return crypto.createHash('sha256').update(`${command}\0${st.size}\0${st.mtimeMs}`).digest('hex').slice(0, 16);
}

/**
 * The folder of the schemas `command` writes, under `storage`: written once, by `<command> init --no-switch` in a
 * scratch folder that is a repository of its own (so no project file above it is read). `{ dir, release }`, or
 * `{ error }` where the binary writes none.
 */
function schemasOf(command, storage, run = execFileSync) {
  let key;
  try {
    key = keyOf(command);
  } catch (e) {
    return { error: `${command} cannot be read: ${e.message}` };
  }
  const dir = path.join(storage, 'schemas', key);
  const mark = path.join(dir, RELEASE_MARK);
  if (fs.existsSync(path.join(dir, GRAPH)) && fs.existsSync(mark)) {
    return { dir, release: fs.readFileSync(mark, 'utf8').trim() };
  }
  fs.mkdirSync(path.join(storage, 'schemas'), { recursive: true });
  const scratch = fs.mkdtempSync(path.join(storage, 'schemas', `.${key}-`));
  try {
    fs.mkdirSync(path.join(scratch, '.git'));
    try {
      run(command, ['init', '--no-switch'], { cwd: scratch, timeout: 15000, stdio: 'pipe', windowsHide: true });
    } catch (e) {
      const said = `${e.stderr ?? ''}`.trim().split('\n')[0];
      return { error: `${command} init wrote no schemas${said ? `: ${said}` : ''}` };
    }
    const written = path.join(scratch, '.delurio', 'schemas');
    if (!fs.existsSync(path.join(written, GRAPH)) || !fs.existsSync(path.join(written, RELEASE_MARK))) {
      return { error: `${command} init wrote no schemas: a release before 0.27.0 has none to give` };
    }
    try {
      fs.renameSync(written, dir);
    } catch (e) {
      // another window wrote them first
      if (!fs.existsSync(path.join(dir, GRAPH))) throw e;
    }
    return { dir, release: fs.readFileSync(mark, 'utf8').trim() };
  } finally {
    fs.rmSync(scratch, { recursive: true, force: true });
  }
}

/**
 * The schema for a resource the YAML extension asks about (a URI), as a `file:` URL; undefined where delurio has none
 * for it. `serving(folder)` is the binary that serves the folder (server.choose's `command`), or undefined;
 * `said(line)` is told once of each binary that gives no schemas.
 */
function contributor({ storage, serving, said = () => undefined, run = execFileSync }) {
  /** the binaries, by path, size and time, that gave no schemas: not asked again */
  const failed = new Set();
  return function requestSchema(resource) {
    let file;
    try {
      file = fileURLToPath(resource);
    } catch {
      return undefined;
    }
    const pin = server.findPin(path.dirname(file));
    if (!pin) return undefined;
    const name = schemaNameOf(file, pin);
    if (!name) return undefined;
    const command = serving(path.dirname(file));
    if (!command) return undefined;
    let key;
    try {
      key = keyOf(command);
    } catch {
      return undefined;
    }
    if (failed.has(key)) return undefined;
    const got = schemasOf(command, storage, run);
    if (got.error) {
      failed.add(key);
      said(got.error);
      return undefined;
    }
    return pathToFileURL(path.join(got.dir, name)).toString();
  };
}

module.exports = { GRAPH, CONFIG, graphFolders, schemaNameOf, schemasOf, contributor };
