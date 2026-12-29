// The projects of an opened folder, each served by a `delurio lsp` of its own whose root is the project (F(lsp.serve)
// serves one folder): the folder itself where it is one or is in one, else those under it, for a folder that holds
// several repositories side by side. One server over all of them would read each project's source paths from the wrong
// root.
//
// - A folder is a project where it has a delurio.yaml, or a `graphs` folder with a flow in it (schemas.js `projectOf`).
// - They are looked for a few levels down only, never in node_modules or a folder whose name starts with a dot, never
//   through a symbolic link, and not under a project that was found.
// - A linked worktree (`git worktree add`) is a second checkout of a repository, and ten of them beside it would be ten
//   servers more: it is told apart (`linked`), and the extension serves it once a file of it is opened.
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const server = require('./server');
const schemas = require('./schemas');

/** how many levels under the opened folder a project is looked for: `<opened>/<group>/<repository>/<package>` */
const DEPTH = 3;

/** whether `folder` is the root of a linked worktree: its `.git` is a file that names the repository's `worktrees/` */
function isLinkedWorktree(folder) {
  try {
    return /^gitdir:.*[\\/]worktrees[\\/][^\\/]+\s*$/.test(fs.readFileSync(path.join(folder, '.git'), 'utf8'));
  } catch {
    return false; // no .git, or a repository's own folder
  }
}

/** the projects under `folder`, by path: `{ root, linked }` */
async function under(folder, depth, linked) {
  let entries;
  try {
    entries = await fs.promises.readdir(folder, { withFileTypes: true });
  } catch {
    return []; // a folder that cannot be read
  }
  const names = entries
    .filter((e) => e.isDirectory() && !e.name.startsWith('.') && !schemas.SKIPPED.has(e.name))
    .map((e) => e.name)
    .sort();
  const found = await Promise.all(
    names.map(async (name) => {
      const at = path.join(folder, name);
      const isLinked = linked || isLinkedWorktree(at);
      if (server.isFile(path.join(at, server.FILE)) || schemas.hasGraphs(path.join(at, schemas.DEFAULT_GRAPHS))) {
        return [{ root: at, linked: isLinked }];
      }
      return depth > 1 ? under(at, depth - 1, isLinked) : [];
    }),
  );
  return found.flat();
}

/**
 * The projects to serve for the opened `folder`: `[{ root, linked }]`. The folder itself where it is in a project, and
 * where no project is under it either (its server then says there is no pin); else the projects under it.
 */
async function projectsOf(folder) {
  const itself = [{ root: path.resolve(folder), linked: false }];
  if (schemas.projectOf(folder)) return itself;
  const below = await under(path.resolve(folder), DEPTH, false);
  return below.length > 0 ? below : itself;
}

module.exports = { DEPTH, isLinkedWorktree, projectsOf };
