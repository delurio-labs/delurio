// Every crate Cargo.lock pins was published at least 7 days before this run (the project's supply-chain rule: a new
// version waits a week; an exact newer one only for a security fix, listed in crates-age.allow with its reason).
//   node tests/supply-chain/crates-age.mjs [Cargo.lock]
import { readFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const lock = readFileSync(process.argv[2] ?? join(here, '..', '..', 'Cargo.lock'), 'utf8');
const allowFile = join(here, 'crates-age.allow');
// lines `<name> <version> <why>`
const allowed = new Map(
  (existsSync(allowFile) ? readFileSync(allowFile, 'utf8') : '')
    .split('\n')
    .filter((l) => l.trim() !== '' && !l.startsWith('#'))
    .map((l) => {
      const [name, version, ...why] = l.trim().split(/\s+/);
      return [`${name} ${version}`, why.join(' ')];
    }),
);
const packages = [...lock.matchAll(/\[\[package\]\]\nname = "([^"]+)"\nversion = "([^"]+)"\nsource = "registry\+https:\/\/github\.com\/rust-lang\/crates\.io-index"/g)].map((m) => ({ name: m[1], version: m[2] }));
const week = 7 * 24 * 3600 * 1000;
const now = Date.now();
let young = 0;
// The registry's index says when each version was published (`pubtime`, which Cargo's own publish-age rule reads). It
// is made to be asked for every crate; crates.io's API answers 429 to a lockfile of hundreds.
const indexPath = (name) => {
  const n = name.toLowerCase();
  if (n.length <= 2) return `${n.length}/${n}`;
  return n.length === 3 ? `3/${n[0]}/${n}` : `${n.slice(0, 2)}/${n.slice(2, 4)}/${n}`;
};
// a dropped connection or a busy server is asked again, five times in all
const ask = async (url) => {
  for (let attempt = 1; ; attempt++) {
    let why;
    try {
      const res = await fetch(url, { headers: { 'User-Agent': 'delurio-ci (supply-chain age check)' } });
      if (res.ok) return await res.text();
      why = new Error(`${url} answered ${res.status}`);
      if (res.status !== 429 && res.status < 500) attempt = 5;
    } catch (cause) {
      why = new Error(`${url} did not answer`, { cause });
    }
    if (attempt >= 5) throw why;
    await new Promise((r) => setTimeout(r, 500 * 2 ** attempt));
  }
};
const publishedAt = async ({ name, version }) => {
  const lines = (await ask(`https://index.crates.io/${indexPath(name)}`)).split('\n').filter((l) => l !== '');
  // the index leaves a version's build metadata in; the lockfile does too
  const created = Date.parse(lines.map((l) => JSON.parse(l)).find((v) => v.vers === version)?.pubtime);
  if (Number.isNaN(created)) throw new Error(`${name} ${version}: the index does not say when it was published`);
  return created;
};
const published = [];
for (let i = 0; i < packages.length; i += 16) {
  published.push(...(await Promise.all(packages.slice(i, i + 16).map(publishedAt))));
}
for (const [i, { name, version }] of packages.entries()) {
  const created = published[i];
  const days = (now - created) / (24 * 3600 * 1000);
  if (now - created >= week) continue;
  const why = allowed.get(`${name} ${version}`);
  if (why !== undefined) {
    console.log(`${name} ${version}: ${days.toFixed(1)} days old, allowed: ${why}`);
    continue;
  }
  young++;
  console.log(`${name} ${version}: published ${days.toFixed(1)} days ago; a version waits 7 days`);
}
console.log(`${packages.length} crates, ${young} younger than 7 days`);
process.exit(young === 0 ? 0 : 1);
