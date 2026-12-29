// The package an editor installs (package.js): what the extension requires is in it, and nothing of the tests'.
'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');
const { test } = require('node:test');
const { FILES, contents, zip } = require('../package');

const root = path.join(__dirname, '..');

test('every file of the extension that another requires is packaged', () => {
  for (const file of FILES.filter((f) => f.endsWith('.js'))) {
    const text = fs.readFileSync(path.join(root, file), 'utf8');
    for (const [, name] of text.matchAll(/require\('\.\/([^']+)'\)/g)) assert.ok(FILES.includes(`${name}.js`), `${file}: ${name}`);
  }
});

test('the zip has each file whole, under its name', () => {
  const files = [
    ['a.txt', Buffer.from('ağaç 日本 '.repeat(100))],
    ['b/boş.txt', Buffer.alloc(0)],
  ];
  const bytes = zip(files);
  let at = 0;
  for (const [name, text] of files) {
    assert.equal(bytes.toString('latin1', at, at + 4), 'PK\x03\x04');
    const [size, nameLength] = [bytes.readUInt32LE(at + 18), bytes.readUInt16LE(at + 26)];
    assert.equal(bytes.toString('utf8', at + 30, at + 30 + nameLength), name);
    const data = bytes.subarray(at + 30 + nameLength, at + 30 + nameLength + size);
    assert.deepEqual(zlib.inflateRawSync(data), text);
    assert.equal(bytes.readUInt32LE(at + 14), zlib.crc32(text));
    at += 30 + nameLength + size;
  }
  assert.equal(bytes.readUInt32LE(bytes.length - 6), at, 'the directory starts after the files');
});

const installed = fs.existsSync(path.join(root, 'node_modules/vscode-languageclient'));
test('the package has the extension at the release, its packages and no test tool', { skip: !installed && 'npm ci first' }, () => {
  const { version, entries } = contents();
  const byName = new Map(entries);
  const pkg = JSON.parse(byName.get('extension/package.json'));
  assert.equal(pkg.version, version);
  assert.ok(byName.has(`extension/${pkg.main}`));
  assert.match(byName.get('extension.vsixmanifest').toString(), new RegExp(`Id="delurio-dev" Version="${version}" Publisher="delurio-labs"`));
  const names = [...byName.keys()];
  assert.ok(names.includes('extension/node_modules/vscode-languageclient/package.json'));
  assert.ok(!names.some((n) => n.includes('@vscode/test-electron') || n.startsWith('extension/test/')));
});
