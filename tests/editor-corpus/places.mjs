// Lays every case's graph.json out with elkjs, the engine of delurio's panel, and holds places.json to it.
//   node tests/editor-corpus/places.mjs [--write]
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const ELK = createRequire(import.meta.url)('elkjs/lib/elk.bundled.js');

export const cases = readdirSync(here, { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort();

export const read = (name, file) => JSON.parse(readFileSync(join(here, name, file), 'utf8'));

const rect = ({ x, y, width, height }) => ({ x, y, width, height });

/** The place of each box and line, in graph.json's order. */
export async function places(name) {
  const laid = await new ELK().layout(read(name, 'graph.json'));
  return {
    width: laid.width,
    height: laid.height,
    nodes: laid.children.map((node) => ({ id: node.id, ...rect(node) })),
    edges: laid.edges.map(({ id, sections: [section], labels: [label] = [] }) => ({
      id,
      points: [section.startPoint, ...(section.bendPoints ?? []), section.endPoint].map(({ x, y }) => ({ x, y })),
      label: label ? rect(label) : null,
    })),
  };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  for (const name of cases) {
    const text = `${JSON.stringify(await places(name), null, 2)}\n`;
    const file = join(here, name, 'places.json');
    if (process.argv.includes('--write')) writeFileSync(file, text);
    else if (readFileSync(file, 'utf8') !== text) {
      console.error(`${name}/places.json is not what elkjs gives`);
      process.exitCode = 1;
    }
  }
}
