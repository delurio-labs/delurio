// The one program of delurio's that runs a project's own code (SPEC.md §5, Generated from the code). `delurio extract`
// hands it to the project's Node on stdin, under Node's permission model: no network, no child process, no write, no
// read outside the repository, and an environment that holds none of the caller's variables. It imports the modules the
// configuration names, reads the tables with the project's own drizzle-orm and the schemas with its own zod, and prints
// what they declare as one JSON document. Names, types, order and YAML are the caller's (names.rs, build.rs).
import { existsSync, readFileSync, statSync, writeSync } from 'node:fs';
import { registerHooks, stripTypeScriptTypes } from 'node:module';
import { relative, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

// `request` is declared on the line node.rs writes above this program: the root, and the modules of each part

// stdout is the answer's alone: what a module prints as it loads goes to stderr, at once, as this program ends itself
process.stdout.write = process.stderr.write = (chunk, encoding, done) => {
  put(2, typeof chunk === 'string' ? Buffer.from(chunk) : chunk);
  const called = typeof encoding === 'function' ? encoding : done;
  if (called) process.nextTick(called);
  return true;
};

/** an error whose words are the person's to read, with no stack */
class Said extends Error {}

// ---- modules ----

const TYPESCRIPT = /\.[mc]?tsx?$/;
const TRIED = ['.ts', '.tsx', '.mts', '.js', '.mjs', '.cjs', '.json', '/index.ts', '/index.tsx', '/index.js'];
/** a specifier that says which module it is imported from (`projects`) */
const FROM = 'delurio-from:';
/** the project's own modules that were loaded, in the order Node loaded them */
const loaded = [];

const isFile = (path) => existsSync(path) && statSync(path).isFile();

// Node leaves out what is written as a type (`import type`), and nothing else. The TypeScript compiler also leaves out an
// import that only types use, written without `type`, as most projects write some; these two do so too.

/** the module without the named imports its code never uses: they named types */
function withoutTypeImports(code) {
  const IMPORT = /^import\s*\{([^}]*)\}\s*from\s*(['"][^'"\n]+['"])\s*;?/gm;
  // a name that a comment on lines of its own says is not a use
  const rest = code.replace(IMPORT, '').replace(/^[ \t]*\/\*[\s\S]*?\*\/|^[ \t]*\/\/.*$/gm, '');
  return code.replace(IMPORT, (whole, names, from) => {
    const all = names.split(',').map((name) => name.trim()).filter(Boolean);
    const used = all.filter((name) => {
      const local = name.split(/\s+as\s+/).at(-1);
      return new RegExp(`(?<![\\w$])${local.replaceAll('$', '\\$')}(?![\\w$])`).test(rest);
    });
    if (used.length === all.length) return whole;
    // the lines stay where they are, so an error's line is the file's
    const lines = '\n'.repeat(whole.split('\n').length - 1);
    return (used.length > 0 ? `import { ${used.join(', ')} } from ${from};` : '') + lines;
  });
}

/** exports, as `undefined`, of the types a module exports: another may export them again without saying `type` */
function typeExports(written) {
  const values = new Set();
  for (const m of written.matchAll(/^export\s+(?:declare\s+|abstract\s+|async\s+)*(?:const|let|var|class|function\s*\*?)\s+([\w$]+)/gm)) values.add(m[1]);
  for (const m of written.matchAll(/^export\s*\{([^}]*)\}/gm)) {
    for (const name of m[1].split(',')) values.add(name.trim().split(/\s+as\s+/).at(-1));
  }
  const types = new Set();
  for (const m of written.matchAll(/^export\s+(?:declare\s+)?(?:type|interface)\s+([\w$]+)/gm)) if (!values.has(m[1])) types.add(m[1]);
  if (types.size === 0) return '';
  return `\nconst $delurioType = undefined; export { ${[...types].map((name) => `$delurioType as ${name}`).join(', ')} };\n`;
}

registerHooks({
  // a project's bundler takes an import with no extension, and Node does not: the file it means is looked for
  resolve(specifier, context, next) {
    if (specifier.startsWith(FROM)) {
      const [name, parentURL] = JSON.parse(decodeURIComponent(specifier.slice(FROM.length)));
      return next(name, { ...context, parentURL });
    }
    if (/^\.{0,2}\/.*\.json$/.test(specifier) && context.importAttributes?.type === undefined && !context.conditions.includes('require')) {
      // a bundler asks for no `with { type: 'json' }`, and Node does
      return { ...next(specifier, context), importAttributes: { type: 'json' } };
    }
    try {
      return next(specifier, context);
    } catch (error) {
      if (/^\.{0,2}\//.test(specifier) && context.parentURL?.startsWith('file:')) {
        const base = fileURLToPath(new URL(specifier, context.parentURL));
        // `./a.js` written for the `./a.ts` it is compiled from
        const source = base.replace(/\.([mc]?)js$/, '.$1ts');
        const found = [source, ...TRIED.map((end) => base + end)].find(isFile);
        if (found) return next(pathToFileURL(found).href, context);
      } else if (/^(@[^/]+\/)?[^@./#][^/]*\/.*[^/]$/.test(specifier) && !specifier.startsWith('node:')) {
        // a file inside a package with no `exports`
        for (const end of ['.js', '/index.js']) {
          try {
            return next(specifier + end, context);
          } catch {
            // the error of the import as it was written is the one that is said
          }
        }
      }
      throw error;
    }
  },
  load(url, context, next) {
    if (!url.startsWith('file:') || !TYPESCRIPT.test(url.replace(/[?#].*$/, ''))) return next(url, context);
    const file = fileURLToPath(url);
    if (!file.includes(`${sep}node_modules${sep}`)) loaded.push(file);
    let source;
    try {
      const written = readFileSync(file, 'utf8');
      source = withoutTypeImports(stripTypeScriptTypes(written)) + typeExports(written);
    } catch (error) {
      if (error?.code !== 'ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX' && error?.code !== 'ERR_INVALID_TYPESCRIPT_SYNTAX') throw error;
      const why = String(error.message).split('\n')[0];
      throw new Said(`${shown(file)}: ${why}: Node runs TypeScript by leaving the types out, so this file needs syntax that only takes types away (tsconfig's erasableSyntaxOnly)`);
    }
    return { format: /\.cts$/.test(file) ? 'commonjs' : 'module', source, shortCircuit: true };
  },
});

/** a file as a graph's anchor names it: from the repository's root, with `/` */
const shown = (file) => relative(request.root, file).split(sep).join('/');

/** a package as the project's module `file` would import it: its own copy, never one of delurio's */
async function projects(specifier, file) {
  try {
    return await import(`${FROM}${encodeURIComponent(JSON.stringify([specifier, pathToFileURL(file).href]))}`);
  } catch (error) {
    if (error?.code !== 'ERR_MODULE_NOT_FOUND' && error?.code !== 'ERR_PACKAGE_PATH_NOT_EXPORTED') throw error;
    throw new Said(`${shown(file)}: ${specifier} is not installed where this module would import it from`, { cause: error });
  }
}

async function importing(file) {
  try {
    return await import(pathToFileURL(file).href);
  } catch (error) {
    if (error instanceof Said) throw error;
    const denied = error?.code === 'ERR_ACCESS_DENIED';
    const why = denied
      ? `it needs ${error.permission ?? 'what extract does not allow'}${error.resource ? ` (${error.resource})` : ''} as it loads, and extract runs a module with no network, no other program, no write and no read outside the repository`
      : String(error?.message ?? error).split('\n')[0];
    throw new Said(`${shown(file)}: cannot be loaded: ${why}`, { cause: error });
  }
}

/** every value the modules export, once, with the file that declares it and the name it is exported by there */
async function exported(files, wanted) {
  const found = new Map();
  for (const file of files) {
    const names = await importing(file);
    for (const [name, value] of Object.entries(names)) {
      if (!wanted(value)) continue;
      const seen = found.get(value);
      if (!seen) found.set(value, { name, file, value });
      // a module exports it by its own name, and `default` only where it has no other
      else if (seen.name === 'default') found.set(value, { name, file: seen.file, value });
    }
  }
  // an index that exports another file's value: the file that declares it, where one that was loaded does
  for (const file of new Set(loaded)) {
    const text = readFileSync(file, 'utf8');
    for (const entry of found.values()) {
      if (entry.file === file || !new RegExp(`^export (const|let|var) ${entry.name.replaceAll('$', '\\$')}\\b`, 'm').test(text)) continue;
      const names = await importing(file);
      if (names[entry.name] === entry.value) entry.file = file;
    }
  }
  return [...found.values()];
}

// ---- Drizzle ----

const kindOf = (value) => value?.constructor?.[Symbol.for('drizzle:entityKind')];
/** whether a value is a Drizzle entity of the kind, or of one made from it, whichever copy of drizzle-orm made it */
function isKind(value, kind) {
  for (let c = value?.constructor; c; c = Object.getPrototypeOf(c)) {
    if (Object.hasOwn(c, Symbol.for('drizzle:entityKind')) && c[Symbol.for('drizzle:entityKind')] === kind) return true;
  }
  return false;
}
const IS_TABLE = Symbol.for('drizzle:IsDrizzleTable');
const isTable = (value) => typeof value === 'object' && value !== null && value[IS_TABLE] === true;

/** the words Postgres reserves: a column of one of these names is quoted in SQL */
const RESERVED = new Set(
  `all analyse analyze and any array as asc asymmetric authorization binary both case cast check collate collation column
   concurrently constraint create cross current_catalog current_date current_role current_schema current_time
   current_timestamp current_user default deferrable desc distinct do else end except false fetch for foreign freeze from
   full grant group having ilike in initially inner intersect into is isnull join lateral leading left like limit localtime
   localtimestamp natural not notnull null offset on only or order outer overlaps placing primary references returning right
   select session_user similar some symmetric system_user table tablesample then to trailing true union unique user using
   variadic verbose when where window with`.split(/\s+/),
);
const quoted = (name) => (/^[a-z_][a-z0-9_]*$/.test(name) && !RESERVED.has(name) ? name : `"${name.replaceAll('"', '""')}"`);
/** SQL on one line; what is inside quotes stays as it is */
const oneLine = (text) => text.replace(/('(?:[^']|'')*'|"(?:[^"]|"")*")|\s+/g, (_, kept) => kept ?? ' ').trim();

async function tables({ modules, casing }) {
  const found = await exported(modules, isTable);
  if (found.length === 0) return [];
  const pg = await projects('drizzle-orm/pg-core', found[0].file);
  const orm = await projects('drizzle-orm', found[0].file);
  const dialect = new pg.PgDialect(casing ? { casing } : undefined);
  dialect.escapeName = quoted;
  const sql = (value) => oneLine(dialect.sqlToQuery(value.inlineParams(), 'indexes').sql);
  const nameOf = (column) => dialect.casing?.getColumnCasing?.(column) ?? column.name;
  const tableName = (table) => ({ name: orm.getTableName(table), schema: table[Symbol.for('drizzle:Schema')] ?? null });

  return found.map(({ name: exportName, file, value: table }) => {
    if (!isKind(table, 'PgTable')) {
      throw new Said(`${shown(file)}: ${exportName} is a ${kindOf(table) ?? 'table'}: extract reads the tables of Postgres (drizzle-orm/pg-core)`);
    }
    const config = pg.getTableConfig(table);
    const columns = Object.entries(orm.getTableColumns(table));
    // an index's columns are copies that keep the name the column was written with
    const byName = new Map(columns.map(([, column]) => [column.name, column]));
    const names = (list) => list.map(nameOf);

    return {
      export: exportName,
      file: shown(file),
      ...tableName(table),
      columns: columns.map(([key, column]) => ({
        key,
        name: nameOf(column),
        type: column.getSQLType(),
        reads: String(column.dataType),
        values: column.enumValues?.length ? [...column.enumValues] : null,
        notNull: column.notNull === true,
        primary: column.primary === true,
        unique: column.isUnique === true,
        ...defaultOf(column),
      })),
      primaryKeys: config.primaryKeys.map((key) => names(key.columns)),
      uniques: config.uniqueConstraints.map((u) => ({
        name: u.getName?.() ?? u.name,
        columns: names(u.columns),
        nullsNotDistinct: u.nullsNotDistinct === true,
      })),
      foreignKeys: config.foreignKeys.map((key) => {
        const { columns: from, foreignColumns } = key.reference();
        return {
          columns: names(from),
          to: tableName(foreignColumns[0].table),
          toColumns: names(foreignColumns),
          onDelete: key.onDelete ?? null,
          onUpdate: key.onUpdate ?? null,
        };
      }),
      indexes: config.indexes.map(({ config: index }) => ({
        name: index.name ?? null,
        unique: index.unique === true,
        on: index.columns.map((on) => (isKind(on, 'SQL') ? { sql: sql(on) } : { column: nameOf(byName.get(on.name) ?? on) })),
        where: index.where ? sql(index.where) : null,
      })),
      checks: config.checks.map((check) => ({ name: check.name, sql: sql(check.value) })),
    };
  });

  function defaultOf(column) {
    const out = {};
    if (column.generated !== undefined) {
      const as = typeof column.generated.as === 'function' ? column.generated.as() : column.generated.as;
      out.generated = isKind(as, 'SQL') ? sql(as) : String(as);
    } else if (column.generatedIdentity !== undefined) {
      out.identity = true;
    } else if (column.default !== undefined) {
      if (isKind(column.default, 'SQL')) out.defaultSql = sql(column.default);
      else out.default = plain(column.default);
    } else if (column.defaultFn !== undefined || column.onUpdateFn !== undefined) {
      out.defaultByApp = true;
    }
    return out;
  }
}

/** a default as JSON keeps it: a date as its instant, a bigint as its digits' number */
function plain(value) {
  if (typeof value === 'bigint') return Number.isSafeInteger(Number(value)) ? Number(value) : String(value);
  return JSON.parse(JSON.stringify(value, (_, v) => (typeof v === 'bigint' ? String(v) : v)) ?? 'null');
}

// ---- Zod ----

const isSchema = (value) => typeof value === 'object' && value !== null && value._zod?.def !== undefined;

/** what a Zod type holds that JSON Schema cannot say, by the type's own name */
const NO_JSON = new Set(['bigint', 'symbol', 'undefined', 'void', 'date', 'map', 'set', 'transform', 'nan', 'custom', 'function', 'promise']);

/** why a schema says less than the code holds: `transform`, `refinement`, or the type that has no JSON Schema */
function unsaid(schema) {
  const { def } = schema._zod;
  const why = [];
  if (def.type === 'pipe') {
    if (def.in._zod.def.type === 'transform') why.push('preprocess');
    if (def.out._zod.def.type === 'transform') why.push('transform');
  } else if (NO_JSON.has(def.type)) {
    why.push(def.type);
  }
  if (def.type !== 'custom' && def.checks?.some((c) => c._zod.def.check === 'custom')) why.push('refinement');
  return why;
}

async function schemas({ modules }) {
  const found = await exported(modules, isSchema);
  const out = [];
  for (const { name, file, value } of found) {
    const { toJSONSchema } = await projects('zod/v4/core', file);
    const schema = toJSONSchema(value, {
      io: 'input',
      target: 'draft-2020-12',
      unrepresentable: 'any',
      override({ zodSchema, jsonSchema }) {
        const why = unsaid(zodSchema);
        if (why.length > 0) {
          const before = jsonSchema.$comment?.startsWith(MARK) ? jsonSchema.$comment.slice(MARK.length).split(', ') : [];
          jsonSchema.$comment = MARK + [...new Set([...before, ...why])].join(', ');
        }
      },
    });
    out.push({ export: name, file: shown(file), schema });
  }
  return out;
}
const MARK = 'unrepresentable: ';

// ---- the answer ----

const answer = (document) => put(1, Buffer.from(JSON.stringify(document)));

/** all of the bytes, however little a pipe takes at once */
function put(to, bytes) {
  for (let at = 0; at < bytes.length; ) {
    try {
      at += writeSync(to, bytes, at);
    } catch (error) {
      if (error?.code !== 'EAGAIN') throw error;
    }
  }
}

try {
  const document = {};
  if (request.drizzle) document.tables = await tables(request.drizzle);
  if (request.zod) document.schemas = await schemas(request.zod);
  answer(document);
  // a module that opened a timer or a pool as it loaded does not keep this running
  process.exit(0);
} catch (error) {
  if (error instanceof Said) answer({ error: error.message });
  else answer({ error: `the reader failed: ${error?.stack ?? error}` });
  process.exit(0);
}
