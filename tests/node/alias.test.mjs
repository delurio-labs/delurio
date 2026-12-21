// alias/: the npm package `delurio`, delurio's command line under its own name. It is @delurio/cli at the same
// version: a release stages it with the others, and `pnpm dlx delurio <command>` runs what `pnpm dlx @delurio/cli
// <command>` runs. In the checkout only: a project the package is installed into has no alias/.
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { test } from 'node:test';

const alias = new URL('../../alias/', import.meta.url);
const read = (url) => JSON.parse(readFileSync(url, 'utf8'));

test('the alias is @delurio/cli at its own version, and its bin', { skip: !existsSync(alias) }, () => {
  const main = read(new URL('../../package.json', import.meta.url));
  const pkg = read(new URL('package.json', alias));
  assert.equal(pkg.name, 'delurio');
  assert.equal(pkg.version, main.version, 'the version every package of a release has');
  assert.deepEqual(pkg.dependencies, { '@delurio/cli': main.version }, 'the same release, exactly, and nothing else');
  assert.deepEqual(pkg.bin, { delurio: 'cli.js' });
  assert.equal(pkg.license, main.license);
  assert.deepEqual(pkg.engines, main.engines);
  for (const f of pkg.files.filter((f) => !['LICENSE', 'NOTICE'].includes(f))) {
    assert.ok(existsSync(new URL(f, alias)), `${f} is in alias/`);
  }
  assert.match(readFileSync(new URL('cli.js', alias), 'utf8'), /^#!\/usr\/bin\/env node\n/);
});
