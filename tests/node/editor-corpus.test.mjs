// tests/editor-corpus: the places the desktop editor and the panel are held to are the ones elkjs gives, and the cases
// ship in the package.
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { test } from 'node:test';

import { cases, places, read } from '../editor-corpus/places.mjs';

test('there are cases', () => assert.ok(cases.length >= 7, `${cases}`));

for (const name of cases) {
  test(`${name}: places.json is what elkjs gives`, async () => {
    assert.deepEqual(read(name, 'places.json'), await places(name));
  });

  test(`${name} is in the package`, () => {
    // the package as this test resolves it: the checkout, or the copy npm installed
    const root = dirname(createRequire(import.meta.url).resolve('@delurio/cli/package.json'));
    for (const file of ['flow.yaml', 'model.json', 'graph.json', 'places.json']) {
      assert.ok(existsSync(join(root, 'tests/editor-corpus', name, file)), file);
    }
  });
}
