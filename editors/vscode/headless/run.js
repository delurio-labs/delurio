// The extension in a real VS Code with no screen: it opens a folder of graphs, and the suite (suite.js) holds what the
// person sees there: a finding as they type, go to definition, and rename. Nothing is written to the folder: the
// suite's edits stay in the editor's buffer and are reverted.
//
//   DELURIO_TEST_SERVER=<a delurio that has lsp> [DELURIO_TEST_FOLDER=<a graphs folder>] [DELURIO_TEST_FLOW=<its flow.yaml>] \
//     node headless/run.js
//
// DELURIO_TEST_FOLDER is the CLI's examples/notes unless given (delurio's own graphs: ~/delurio/graphs). VS Code
// 1.150.0 is fetched once into .vscode-test/. On Linux with no display, it draws to Xvfb where `xvfb-run` is on the
// PATH (`xvfb-run -a node headless/run.js`), else to Chromium's headless platform (`--ozone-platform=headless`).
'use strict';

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { runTests } = require('@vscode/test-electron');

/** a release a week old or more, as the repository's supply-chain rule asks of what it pins */
const VSCODE = '1.150.0';

async function main() {
  const server = process.env.DELURIO_TEST_SERVER;
  if (!server) throw new Error('DELURIO_TEST_SERVER=<a delurio that has lsp> (cargo build -p delurio: target/debug/delurio)');
  const folder = path.resolve(process.env.DELURIO_TEST_FOLDER ?? path.join(__dirname, '../../../examples/notes'));
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'delurio-vscode-'));
  // the user's settings: the server to start, and nothing saved behind the suite's back
  fs.mkdirSync(path.join(profile, 'user/User'), { recursive: true });
  fs.writeFileSync(
    path.join(profile, 'user/User/settings.json'),
    JSON.stringify({ 'delurio.server.path': path.resolve(server), 'files.autoSave': 'off', 'window.restoreWindows': 'none' }),
  );
  const display = process.platform === 'linux' && !process.env.DISPLAY && !process.env.WAYLAND_DISPLAY;
  try {
    const code = await runTests({
      version: VSCODE,
      extensionDevelopmentPath: path.join(__dirname, '..'),
      extensionTestsPath: path.join(__dirname, 'suite.js'),
      launchArgs: [
        folder,
        '--disable-extensions',
        `--user-data-dir=${path.join(profile, 'user')}`,
        `--extensions-dir=${path.join(profile, 'extensions')}`,
        ...(display ? ['--ozone-platform=headless', '--disable-gpu'] : []),
      ],
      extensionTestsEnv: {
        DELURIO_TEST_SERVER: path.resolve(server),
        DELURIO_TEST_FOLDER: folder,
        ...(process.env.DELURIO_TEST_FLOW ? { DELURIO_TEST_FLOW: process.env.DELURIO_TEST_FLOW } : {}),
      },
    });
    process.exitCode = code;
  } finally {
    fs.rmSync(profile, { recursive: true, force: true });
  }
}

main().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
