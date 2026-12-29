// schemas/graph.schema.json, the one schema an editor gives a whole folder of graphs: it chooses each file's schema by
// the file's `kind`, from beside it. It must choose a schema for every kind a YAML schema of the package takes, and
// the one that takes it, and it ships in the package with them.
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { test } from 'node:test';

// the package as this test resolves it: the checkout, or the copy npm installed
const schemas = join(dirname(createRequire(import.meta.url).resolve('@delurio/cli/package.json')), 'schemas');
const read = (name) => JSON.parse(readFileSync(join(schemas, name), 'utf8'));
const graph = read('graph.schema.json');

// every value a schema lets a file's own `kind` take: at its root, or in the $defs its root's then and else choose (the
// nav's and the binding's), and not the `kind` of what a file holds, such as an actor's
function kindsOf(schema) {
  const roots = [schema, ...[schema.then, schema.else].flatMap((x) => (x?.$ref?.startsWith('#/$defs/') ? [schema.$defs[x.$ref.slice(8)]] : []))];
  return new Set(roots.flatMap(({ properties }) => [properties?.kind?.const, ...(properties?.kind?.enum ?? [])]).filter((k) => typeof k === 'string'));
}

// the kind each branch of graph.schema.json tests for, and the schema it chooses for it
const branches = graph.allOf.map((b) => [b.if.properties.kind.const, b.then.$ref]);

test('graph.schema.json reads each schema from beside it', () => {
  assert.equal(graph.$id, undefined, 'an $id would read the schemas from there, not from beside it');
  for (const [, ref] of branches) assert.ok(existsSync(join(schemas, ref)), `${ref} is beside graph.schema.json`);
});

test('no schema names a release as its own address', () => {
  // an $id held the release that first had the schema, so two releases' schemas had one identity
  for (const f of readdirSync(schemas).filter((f) => f.endsWith('.schema.json'))) assert.equal(read(f).$id, undefined, f);
});

test('graph.schema.json chooses a schema for every kind, the one that takes it', () => {
  // config.schema.json holds delurio.yaml, the project's file, which is no graph and has no kind (SPEC.md §14)
  const yamlSchemas = readdirSync(schemas).filter((f) => f.endsWith('.schema.json') && !['graph.schema.json', 'catalog.schema.json', 'config.schema.json'].includes(f));
  const taken = new Set(yamlSchemas.flatMap((f) => [...kindsOf(read(f))]));
  assert.deepEqual(new Set(branches.map(([kind]) => kind)), taken);
  assert.equal(new Set(branches.map(([kind]) => kind)).size, branches.length, 'one branch for each kind');
  for (const [kind, ref] of branches) assert.ok(kindsOf(read(ref)).has(kind), `${ref} takes kind: ${kind}`);
  assert.deepEqual(new Set(branches.map(([, ref]) => ref)), new Set(yamlSchemas), 'every YAML schema is chosen for a kind');
});

test('each branch is chosen only by a file that names its kind', () => {
  for (const b of graph.allOf) {
    assert.deepEqual(Object.keys(b).sort(), ['if', 'then']);
    assert.deepEqual(b.if.required, ['kind']);
    assert.deepEqual(Object.keys(b.if.properties), ['kind']);
    assert.deepEqual(Object.keys(b.if.properties.kind), ['const']);
    assert.deepEqual(Object.keys(b.then), ['$ref']);
  }
});
