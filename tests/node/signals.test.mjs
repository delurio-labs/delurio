// Ctrl+C, and the signal a CI cancels a job with, end `delurio replay` run through the package's bin, and what it
// started with it: the command runs in Node's process, whose own handlers of the two signals must not be in its way
// (crates/delurio-node/src/lib.rs). No panel is asked: the app started here never answers.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { cpSync, existsSync, mkdtempSync, readFileSync, realpathSync, rmSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import test from 'node:test';
import { setTimeout as wait } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
// the checkout's own bin, or the installed package's where these run in a project that has it
const bin = [join(root, 'js/cli.js'), join(root, 'node_modules/@delurio/cli/js/cli.js')].find((file) => existsSync(file));

/** `done()`, asked until it holds, 20 s at most */
async function until(what, done) {
  const deadline = Date.now() + 20_000;
  while (!done()) {
    assert.ok(Date.now() < deadline, `not within 20 s: ${what()}`);
    await wait(50);
  }
}

/** an address of this machine that nothing listens on */
async function silent() {
  const server = createServer().listen(0, '127.0.0.1');
  await once(server, 'listening');
  const { port } = server.address();
  server.close();
  await once(server, 'close');
  return `http://127.0.0.1:${port}`;
}

function runs(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

for (const signal of ['SIGINT', 'SIGTERM']) {
  test(`${signal} ends a replay and the app it started`, { skip: process.platform === 'win32' && 'Windows has no such signals' }, async (t) => {
    const dir = realpathSync(mkdtempSync(join(tmpdir(), 'delurio-signals-')));
    cpSync(join(root, 'examples/notes'), join(dir, 'graphs/notes'), { recursive: true });
    const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@example.test', '-c', 'commit.gpgsign=false', ...args], { cwd: dir });
    git('init', '--quiet');
    git('add', '.');
    git('commit', '--quiet', '--no-verify', '--message', 'the graphs');

    const pidFile = join(dir, 'app.pid');
    const args = ['replay', '--project', 'x', '--start', 'echo $$ > app.pid; exec sleep 60', '--ready', await silent(), '--no-switch'];
    const replay = spawn(process.execPath, [bin, ...args], { cwd: dir, env: { ...process.env, HOME: dir }, stdio: ['ignore', 'pipe', 'pipe'] });
    let said = '';
    for (const stream of [replay.stdout, replay.stderr]) stream.setEncoding('utf8').on('data', (text) => (said += text));
    let app;
    t.after(() => {
      replay.kill('SIGKILL');
      if (app && runs(app)) process.kill(app, 'SIGKILL');
      rmSync(dir, { recursive: true, force: true });
    });
    const ended = () => replay.exitCode !== null || replay.signalCode !== null;

    await until(() => `the app started\n${said}`, () => ended() || (existsSync(pidFile) && readFileSync(pidFile, 'utf8').endsWith('\n')));
    assert.ok(!ended(), `the replay ended before the signal: ${said}`);
    app = Number(readFileSync(pidFile, 'utf8'));

    replay.kill(signal);
    await until(() => `the replay ended\n${said}`, ended);
    assert.equal(replay.exitCode, 130, said);
    await until(() => 'the app it started ended', () => !runs(app));
  });
}
