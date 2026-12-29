// Which delurio serves a workspace folder: the release its repository pins (F(lsp.serve) `readingPin`; the desktop
// plan's §5.3), found as the CLI finds it and read as data. Nothing of the folder runs to read it.
//
// - Pinned: that release's own binary from the user's cache (`<cache>/cli/<version>/delurio`, where every delurio from
//   0.27.0 on keeps the release a repository pins), or else, in a folder VS Code trusts, the folder's own install of
//   @delurio/cli at that version (`node_modules/.bin/delurio`). Neither: nothing starts, and the words say how to get
//   it. No other release is started for a pinned folder, and nothing is fetched here.
// - Not pinned: the folder's own install, in a folder VS Code trusts, else the delurio on the PATH; the server then says
//   on every finding that there is no pin.
// - `delurio.server.path`, a user's setting (never a workspace's), names the binary itself, for a build of the CLI.
//
// A release older than `delurio lsp` treats `lsp` as no command: `--help` says whether a binary has it before it is
// started.
'use strict';

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFile } = require('node:child_process');

/** the project's file (SPEC.md §14) */
const FILE = 'delurio.yaml';

function isFile(p) {
  try {
    return fs.statSync(p).isFile();
  } catch {
    return false;
  }
}

/**
 * The repository's pin for `folder`: the nearest delurio.yaml at or above it, looked for up to the repository's root
 * (the folder that holds `.git`) or the file system's, as `delurio_core::config::find` looks. `null` where there is
 * none; `{ file, version }`, or `{ file, error }` where its `delurio:` cannot be read.
 */
function findPin(folder) {
  let at = path.resolve(folder);
  for (;;) {
    const file = path.join(at, FILE);
    if (isFile(file)) return readPin(file);
    const up = path.dirname(at);
    if (fs.existsSync(path.join(at, '.git')) || up === at) return null;
    at = up;
  }
}

/** the release a project's file pins: its top-level `delurio:`, a version */
function readPin(file) {
  let text;
  try {
    text = fs.readFileSync(file, 'utf8');
  } catch (e) {
    return { file, error: `${file} cannot be read: ${e.message}` };
  }
  const line = text.split(/\r?\n/).find((l) => /^delurio\s*:/.test(l));
  const m = line && /^delurio\s*:\s*(["']?)(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)\1\s*(?:#.*)?$/.exec(line);
  if (!m) return { file, error: `${file} pins no release delurio can read (its delurio: is not a version)` };
  return { file, version: m[2] };
}

/** the user's cache of releases, as the CLI keeps it (crates/delurio/src/project.rs `cache_root`) */
function cacheRoot(env = process.env, platform = process.platform) {
  const v = (k) => (env[k] ? env[k] : undefined);
  if (v('DELURIO_CACHE')) return path.resolve(v('DELURIO_CACHE'));
  if (platform === 'win32') return v('LOCALAPPDATA') && path.join(v('LOCALAPPDATA'), 'delurio');
  if (platform === 'darwin') return v('HOME') && path.join(v('HOME'), 'Library/Caches/delurio');
  const base = v('XDG_CACHE_HOME') ?? (v('HOME') && path.join(v('HOME'), '.cache'));
  return base && path.join(base, 'delurio');
}

/** a release's binary in the cache */
function cachedRelease(cache, version, platform = process.platform) {
  return path.join(cache, 'cli', version, platform === 'win32' ? 'delurio.exe' : 'delurio');
}

/** the folder's own install of @delurio/cli, at or above it up to the repository's root: its bin and its version */
function folderInstall(folder, platform = process.platform) {
  let at = path.resolve(folder);
  for (;;) {
    const bin = path.join(at, 'node_modules', '.bin', platform === 'win32' ? 'delurio.cmd' : 'delurio');
    if (isFile(bin)) {
      let version;
      try {
        version = JSON.parse(fs.readFileSync(path.join(at, 'node_modules/@delurio/cli/package.json'), 'utf8')).version;
      } catch {
        version = undefined;
      }
      return { command: bin, version };
    }
    const up = path.dirname(at);
    if (fs.existsSync(path.join(at, '.git')) || up === at) return null;
    at = up;
  }
}

/** `delurio` on the PATH */
function onPath(env = process.env, platform = process.platform) {
  const names = platform === 'win32' ? ['delurio.exe', 'delurio.cmd'] : ['delurio'];
  for (const dir of (env.PATH ?? '').split(path.delimiter).filter(Boolean)) {
    for (const name of names) {
      if (isFile(path.join(dir, name))) return path.join(dir, name);
    }
  }
  return null;
}

/**
 * What serves `folder`: `{ command, from, pin }` (`from`: setting, cache, folder or path), or `{ waits, pin }` where
 * only the folder's own install would do and VS Code does not trust the folder yet, or `{ missing, pin }` with the
 * words that say how to get one.
 */
function choose({ folder, setting, trusted, env = process.env, platform = process.platform }) {
  const pin = findPin(folder);
  if (setting) return { command: setting, from: 'setting', pin };
  const own = folderInstall(folder, platform);
  if (pin?.version) {
    const cache = cacheRoot(env, platform);
    const cached = cache && cachedRelease(cache, pin.version, platform);
    if (cached && isFile(cached)) return { command: cached, from: 'cache', pin };
    if (own && own.version === pin.version) {
      return trusted ? { command: own.command, from: 'folder', pin } : { waits: own.command, pin };
    }
    return {
      pin,
      missing:
        `${path.basename(pin.file)} pins delurio ${pin.version}, which is not on this machine: run ` +
        `\`pnpm dlx @delurio/cli check\` (or \`npx @delurio/cli check\`) in the folder once (any delurio from ` +
        `0.27.0 on keeps the pinned release in ${cache ?? 'the user cache'}), ` +
        `or install @delurio/cli ${pin.version} in it`,
    };
  }
  // no pin, or one that cannot be read: the server says which, on the pin's line
  if (own) return trusted ? { command: own.command, from: 'folder', pin } : { waits: own.command, pin };
  const found = onPath(env, platform);
  if (found) return { command: found, from: 'path', pin };
  return { pin, missing: 'no delurio here: install @delurio/cli, or pin a release in delurio.yaml' };
}

/** whether a binary has `delurio lsp`: its `--help` names it (a release before it has no such command) */
function hasLsp(command) {
  return new Promise((resolve) => {
    execFile(command, ['--help'], { timeout: 15000, cwd: os.tmpdir(), windowsHide: true }, (error, stdout, stderr) => {
      if (error && error.code === 'ENOENT') return resolve({ lsp: false, said: `${command} cannot be run` });
      const said = `${stdout}${stderr}`;
      resolve({ lsp: /^\s*delurio lsp\b/m.test(said), said });
    });
  });
}

/** where a chosen binary comes from, in words */
function from(chosen) {
  return {
    setting: 'delurio.server.path',
    cache: 'the user cache of releases',
    folder: "the folder's own @delurio/cli",
    path: 'the PATH',
  }[chosen.from];
}

module.exports = { FILE, isFile, findPin, readPin, cacheRoot, cachedRelease, folderInstall, onPath, choose, hasLsp, from };
