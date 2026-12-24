// What the Zed extension (src/lib.rs) cannot do in its sandbox, run with Zed's Node: which delurio serves a folder, and
// the schemas its files are held to. Both are the VS Code extension's own answers: server.js and schemas.js are its
// files, which the extension writes beside this one.
//
//   node host.js choose <folder>                                 what Zed starts for the folder, as JSON
//   node host.js settings <server> <folder> <storage> <binary>   what Zed's YAML or JSON server is told of the schemas,
//                                                                as JSON (null: nothing); <binary> '' is the pinned one
//   node host.js idle                                            the language server of a folder with no graphs
//
// - A folder with no delurio.yaml and no flow.yaml is not delurio's. Zed starts an extension's server in every folder
//   where a YAML or a JSON file is opened, and an error there would stay in its status bar; so such a folder gets a
//   server that offers nothing (`idle`), where VS Code does not start the extension at all.
// - Zed asks nothing of an extension before the person trusts the folder, so the folder's own install may run.
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const { pathToFileURL } = require('node:url');
const server = require('./server');
const schemas = require('./schemas');

/** folders no graphs are looked for in */
const SKIPPED = new Set(['node_modules', 'target', 'dist', 'build', 'vendor']);
/** how many folders are looked in before a folder is said to have no graphs */
const MOST_FOLDERS = 20_000;

/** whether a flow.yaml or a delurio.yaml is in `folder` or under it, the nearest folders first */
function hasGraphs(folder) {
  const queue = [folder];
  for (let i = 0; i < queue.length && i < MOST_FOLDERS; i++) {
    let entries;
    try {
      entries = fs.readdirSync(queue[i], { withFileTypes: true });
    } catch {
      continue; // a file opened alone, or a folder that cannot be read
    }
    for (const e of entries) {
      if (e.isFile() && (e.name === 'flow.yaml' || e.name === server.FILE)) return true;
      if (e.isDirectory() && !e.name.startsWith('.') && !SKIPPED.has(e.name)) queue.push(path.join(queue[i], e.name));
    }
  }
  return false;
}

/** what Zed starts for `folder`: `{ start: { command, args } }`, or `{ missing }` with the words that say why nothing */
async function choose(folder) {
  const chosen = server.choose({ folder, trusted: true });
  if (!chosen.pin && !hasGraphs(folder)) {
    return { start: { command: process.execPath, args: [__filename, 'idle'] } };
  }
  if (chosen.missing) return { missing: chosen.missing };
  if (!(await server.hasLsp(chosen.command)).lsp) {
    return {
      missing: `${chosen.command} (${server.from(chosen)}) has no delurio lsp: the release that has it is newer than the pin`,
    };
  }
  return { start: { command: chosen.command, args: ['lsp', '--stdio'] } };
}

/**
 * `folder` as the start of a glob, in each form a server compares a file in: as it is written (the JSON server), and
 * percent-encoded, as in the URI the editor sent (the YAML server). A character that a glob reads as its own, or that
 * one editor encodes and another does not, is `*`, which stays within its folder's name.
 */
function globsOf(folder) {
  const parts = folder
    .replace(/^[A-Z]:/, (drive) => drive.toLowerCase())
    .split(path.sep)
    .map((name) => name.split(/[^\p{L}\p{M}\p{N} ._~-]/u));
  const written = parts.map((name) => name.join('*')).join('/');
  const encoded = parts.map((name) => name.map(encodeURIComponent).join('*')).join('/');
  return [...new Set([written, encoded])];
}

/**
 * What Zed's own server `target` is told, so that it holds the graphs of the project `folder` is in to the schemas of
 * the delurio that serves it (`binary`, or the one server.js chooses): the files schemas.js names, as globs. The YAML
 * server takes these before SchemaStore's. null where delurio has nothing to say.
 */
function settings({ target, folder, storage, binary, said = () => undefined }) {
  const chosen = server.choose({ folder, setting: binary || undefined, trusted: true });
  if (!chosen.pin || !chosen.command) return null;
  const got = schemas.schemasOf(chosen.command, storage);
  if (got.error) {
    said(got.error);
    return null;
  }
  const url = (name) => pathToFileURL(path.join(got.dir, name)).toString();
  const under = (folders, names) => folders.flatMap(globsOf).flatMap((at) => names.map((name) => `${at}/**/${name}`));
  const root = [path.dirname(chosen.pin.file)];
  const graphs = schemas.graphFolders(chosen.pin.file);
  if (target === 'yaml-language-server') {
    const bindings = under(root, ['binding.yaml', 'binding.*.yaml', '*.binding.yaml']);
    return {
      yaml: {
        schemas: {
          [url(schemas.GRAPH)]: [...under(graphs, ['*.yaml']), ...bindings],
          [url(schemas.CONFIG)]: under(root, [server.FILE]),
        },
      },
    };
  }
  if (target === 'json-language-server') {
    return { json: { schemas: [{ fileMatch: under(graphs, ['catalog/*.json']), url: url('catalog.schema.json') }] } };
  }
  return null;
}

/** a language server that offers nothing, until the editor shuts it down or goes */
function idle(input = process.stdin, output = process.stdout) {
  let read = Buffer.alloc(0);
  const send = (message) => {
    const body = Buffer.from(JSON.stringify({ jsonrpc: '2.0', ...message }));
    output.write(`Content-Length: ${body.length}\r\n\r\n`);
    output.write(body);
  };
  const answer = ({ id, method }) => {
    if (method === 'exit') process.exit(0);
    if (id === undefined || method === undefined) return; // a notification, or an answer
    if (method === 'initialize') {
      send({ id, result: { capabilities: {}, serverInfo: { name: 'delurio (no graphs in this folder)' } } });
    } else if (method === 'shutdown') {
      send({ id, result: null });
    } else {
      send({ id, error: { code: -32601, message: `no graphs in this folder: ${method} is not answered` } });
    }
  };
  input.on('data', (chunk) => {
    read = Buffer.concat([read, chunk]);
    for (;;) {
      const end = read.indexOf('\r\n\r\n');
      if (end < 0) return;
      const length = Number(/content-length:\s*(\d+)/i.exec(read.toString('latin1', 0, end))?.[1]);
      if (!Number.isInteger(length)) process.exit(1); // not the protocol
      const start = end + 4;
      if (read.length < start + length) return;
      const body = read.toString('utf8', start, start + length);
      read = read.subarray(start + length);
      answer(JSON.parse(body));
    }
  });
  input.on('end', () => process.exit(0));
}

async function main([command, ...words]) {
  const say = (answer) => process.stdout.write(JSON.stringify(answer));
  if (command === 'choose') return say(await choose(words[0]));
  if (command === 'settings') {
    const [target, folder, storage, binary] = words;
    return say(settings({ target, folder, storage, binary, said: (line) => console.error(line) }));
  }
  if (command === 'idle') return idle();
  throw new Error(`host.js has no command ${command}`);
}

if (require.main === module) {
  main(process.argv.slice(2)).catch((e) => {
    console.error(e);
    process.exitCode = 1;
  });
}

module.exports = { hasGraphs, choose, globsOf, settings };
