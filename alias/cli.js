#!/usr/bin/env node
// `delurio`, the npm name: @delurio/cli's command line, at the version this package depends on, run in this process.
// That release runs the one the repository's delurio.yaml pins, so `pnpm dlx delurio <command>` and `npx delurio
// <command>` do what `pnpm dlx @delurio/cli <command>` does. @delurio/cli exports no `./js/cli.js`, so its command line
// is found through its package.json and imported by its path.
import { createRequire } from 'node:module';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const require = createRequire(import.meta.url);
const manifest = require.resolve('@delurio/cli/package.json');
const { bin } = require(manifest);
await import(pathToFileURL(path.join(path.dirname(manifest), typeof bin === 'string' ? bin : bin.delurio)).href);
