// The certificates and keys of Sigstore that delurio checks a release's attestation against
// (crates/delurio-attest/src/trusted_root.json) are the ones Sigstore publishes now. When Sigstore replaces them, a
// delurio built with the old ones refuses the releases attested with the new, so none is released with old ones.
//   node tests/supply-chain/sigstore-root.mjs [--write]     --write takes Sigstore's into the file
// `gh attestation trusted-root` fetches them the way Sigstore says to (TUF): it checks the signatures of Sigstore's
// key holders, from the root that gh was built with.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual } from 'node:util';

const path = 'crates/delurio-attest/src/trusted_root.json';
const file = join(dirname(fileURLToPath(import.meta.url)), '..', '..', path);
const PUBLIC_LOG = 'https://rekor.sigstore.dev';

// one root a line: Sigstore's public one, and GitHub's own for private repositories, which has no public log
const roots = execFileSync('gh', ['attestation', 'trusted-root'], { encoding: 'utf8' })
  .split('\n')
  .filter((line) => line.trim() !== '')
  .map((line) => JSON.parse(line))
  .filter((root) => root.tlogs?.some((log) => log.baseUrl === PUBLIC_LOG));
if (roots.length !== 1) throw new Error(`gh gave ${roots.length} roots with the log ${PUBLIC_LOG}, not one`);
const [now] = roots;

if (process.argv.includes('--write')) {
  writeFileSync(file, `${JSON.stringify(now, null, 2)}\n`);
  console.log(`${path} is as Sigstore publishes it now: read what changed before you commit it`);
} else if (isDeepStrictEqual(JSON.parse(readFileSync(file, 'utf8')), now)) {
  console.log(`${path} is as Sigstore publishes it now`);
} else {
  console.log(`${path} is not what Sigstore publishes now: node tests/supply-chain/sigstore-root.mjs --write`);
  process.exitCode = 1;
}
