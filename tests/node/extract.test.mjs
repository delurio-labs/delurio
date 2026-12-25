// `delurio extract` on a small project (fixtures/extract): its Drizzle tables and its Zod schemas read in a Node of
// their own, with the project's drizzle-orm and zod, and the committed files held to them (SPEC.md §5, Generated from
// the code). What names, types and refs are made of is tested in crates/delurio-extract; here, what needs the packages.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const fixture = join(root, 'tests/node/fixtures/extract');
// the checkout's own bin, or the installed package's where these run in a project that has it
const bin = [join(root, 'js/cli.js'), join(root, 'node_modules/@delurio/cli/js/cli.js')].find((file) => existsSync(file));

function delurio(args, { cwd = root, env = {} } = {}) {
  const run = spawnSync(process.execPath, [bin, ...args, '--no-switch'], { cwd, env: { ...process.env, ...env }, encoding: 'utf8' });
  return { code: run.status, out: run.stdout, err: run.stderr };
}

/** the project, copied to a folder of its own with the packages it needs, and what `change` makes of it */
function project(t, change = {}) {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'delurio-extract-')));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  cpSync(fixture, join(dir, 'app'), { recursive: true });
  mkdirSync(join(dir, 'node_modules'));
  for (const name of ['drizzle-orm', 'zod']) cpSync(join(root, 'node_modules', name), join(dir, 'node_modules', name), { recursive: true });
  const config = join(dir, 'app/graphs/shop/domain.extract.yaml');
  writeFileSync(config, readFileSync(config, 'utf8').replaceAll('tests/node/fixtures/extract/', 'app/'));
  for (const [file, edit] of Object.entries(change)) {
    const path = join(dir, file);
    writeFileSync(path, edit(existsSync(path) ? readFileSync(path, 'utf8') : ''));
  }
  return dir;
}
const generated = (dir, name) => readFileSync(join(dir, 'app/graphs/shop', `${name}.generated.yaml`), 'utf8');

test('the committed files are what the code declares', () => {
  const run = delurio(['extract', join(fixture, 'graphs'), '--check']);
  assert.equal(run.code, 0, run.out + run.err);
  assert.match(run.out, /3 entities, 2 schemas: the generated files are what the code declares/);
});

test('tables, refs, a partial unique index with its predicate, a transform marked', () => {
  const entities = readFileSync(join(fixture, 'graphs/shop/entities.generated.yaml'), 'utf8');
  assert.match(entities, /^ {4}table: shop_orders$/m);
  assert.match(entities, /customer: \{ fields: \[customerId\], target: Customer, cardinality: many-to-one, onDelete: cascade \}/);
  // on one line, the value in place, the columns by their names
  assert.match(entities, /orders_one_open: \{ fields: \[customerId, state\], unique: true, where: "cancelled_at IS NULL AND state = 'open'" \}/);
  assert.match(entities, /orders_total_positive: "total >= 0"/);
  // a plain index says nothing of the data
  assert.doesNotMatch(entities, /orders_customer:/);
  const schemas = readFileSync(join(fixture, 'graphs/shop/schemas.generated.yaml'), 'utf8');
  assert.match(schemas, /tag: \{ anyOf: .*\$comment: "unrepresentable: transform" \}/);
  assert.match(schemas, /since: \{ \$comment: "unrepresentable: date" \}/);
  // a schema is what goes in: a default is not asked for
  assert.match(schemas, /required: \[email, password, terms\]/);
});

test('the generated part and the hand-written one are one domain that passes the check', () => {
  const run = delurio(['check', join(fixture, 'graphs'), '--strict']);
  assert.equal(run.code, 0, run.out + run.err);
});

test('two runs write the same bytes, and a second one writes nothing', (t) => {
  const dir = project(t);
  rmSync(join(dir, 'app/graphs/shop/entities.generated.yaml'));
  rmSync(join(dir, 'app/graphs/shop/schemas.generated.yaml'));
  const first = delurio(['extract', 'app/graphs'], { cwd: dir });
  assert.equal(first.code, 0, first.err);
  assert.match(first.out, /wrote app\/graphs\/shop\/entities\.generated\.yaml\nwrote app\/graphs\/shop\/schemas\.generated\.yaml/);
  const bytes = [generated(dir, 'entities'), generated(dir, 'schemas')];
  const second = delurio(['extract', 'app/graphs'], { cwd: dir });
  assert.equal(second.code, 0, second.err);
  assert.doesNotMatch(second.out, /wrote/);
  assert.deepEqual([generated(dir, 'entities'), generated(dir, 'schemas')], bytes);
});

test('a column added to the code and not to the graph fails --check with the difference, and nothing is written', (t) => {
  const dir = project(t, {
    'app/db/schema.ts': (text) => text.replace("    name: text('name'),", "    name: text('name'),\n    phone: text('phone'),"),
  });
  // the fixture's own paths are the copy's
  delurio(['extract', 'app/graphs'], { cwd: dir });
  const schema = join(dir, 'app/db/schema.ts');
  writeFileSync(schema, readFileSync(schema, 'utf8').replace("    phone: text('phone'),", "    phone: text('phone'),\n    city: text('city'),"));
  const before = generated(dir, 'entities');
  const run = delurio(['extract', 'app/graphs', '--check'], { cwd: dir });
  assert.equal(run.code, 2, run.err);
  assert.match(run.out, /^--- a\/app\/graphs\/shop\/entities\.generated\.yaml\n\+\+\+ b\/app/);
  assert.deepEqual(run.out.split('\n').filter((l) => /^[-+] /.test(l)), [
    '+      city: { type: [string, "null"], column: { name: city, type: text } }',
  ]);
  assert.equal(generated(dir, 'entities'), before);
});

test("the project's code runs with no network, no write, no program and none of the environment", (t) => {
  const tried = {
    write: "import { writeFileSync } from 'node:fs'; writeFileSync(new URL('./written', import.meta.url), 'x');",
    program: "import { execFileSync } from 'node:child_process'; execFileSync('true');",
    outside: "import { readFileSync } from 'node:fs'; readFileSync('/etc/hostname');",
    network: "import { connect } from 'node:net'; await new Promise((done, fail) => connect(9, '127.0.0.1').on('error', fail));",
  };
  for (const [what, code] of Object.entries(tried)) {
    const dir = project(t, { 'app/db/schema.ts': (text) => `${code}\n${text}` });
    const run = delurio(['extract', 'app/graphs'], { cwd: dir });
    assert.equal(run.code, 1, `${what}: ${run.out}`);
    assert.match(run.err, /app\/db\/schema\.ts: cannot be loaded: it needs \w+.* as it loads, and extract runs a module with no network/, what);
    assert.ok(!existsSync(join(dir, 'app/db/written')));
  }
  const dir = project(t, {
    'app/db/schema.ts': (text) => `if (Object.keys(process.env).length > 0) throw new Error('sees ' + Object.keys(process.env));\nconsole.log('loading');\n${text}`,
  });
  const run = delurio(['extract', 'app/graphs'], { cwd: dir, env: { DATABASE_URL: 'postgres://secret', NODE_OPTIONS: '--no-warnings' } });
  assert.equal(run.code, 0, run.err);
  // what a module prints is no part of the answer
  assert.match(run.err, /loading/);
});

test('what stops a run says which file, and why', (t) => {
  const said = (change, words) => {
    const dir = project(t, change);
    const run = delurio(['extract', 'app/graphs', '--check'], { cwd: dir });
    assert.equal(run.code, 1, run.out);
    assert.match(run.err, words);
  };
  said({ 'app/db/types.ts': (text) => `${text}\nexport class Money { constructor(readonly amount: number) {} }\n` }, /app\/db\/types\.ts: TypeScript parameter property is not supported.*erasableSyntaxOnly/);
  said({ 'app/api/search.ts': () => "throw new Error('no key');" }, /app\/api\/index\.ts: cannot be loaded: no key/);
  said({ 'app/graphs/shop/domain.extract.yaml': (text) => text.replace('api/index.ts', 'api/gone.ts') }, /modules: app\/api\/gone\.ts finds no file/);
  said({ 'app/graphs/shop/domain.extract.yaml': (text) => text.replace('strip:', 'stirp:') }, /domain\.extract\.yaml:6:3: error: .*stirp.* \[schema\]/);
  said({ 'app/graphs/shop/entities.generated.yaml': () => 'schema: delurio-graph/0\nkind: domain\nid: shop\n' }, /entities\.generated\.yaml: is not a file delurio extract wrote/);
});
