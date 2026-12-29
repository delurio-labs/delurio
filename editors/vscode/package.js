// Packages the extension as a VSIX, for `code --install-extension`: VS Code reads the extensions it has from its own
// record and does not load a folder linked into ~/.vscode/extensions. Nothing is fetched and nothing is published: the
// extension's files and the packages `npm ci` installed for it (none of the tests' own), as the lockfile lists them.
//
//   node package.js [<file.vsix>]      (default: delurio-dev-<version>.vsix here)
//
// The version is the repository's, so an editor says which release's extension it has.
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');

/** the extension's own files (test/package.test.js: every file one of them requires is here) */
const FILES = ['README.md', 'extension.js', 'projects.js', 'schemas.js', 'server.js'];

const xml = (s) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

/** a zip of `entries`, `[name, bytes]`, deflated; its times are all the format's first: the same files, the same bytes */
function zip(entries) {
  const DATE = (1 << 5) | 1; // 1 Jan 1980
  const UTF8 = 0x0800;
  const parts = [];
  const directory = [];
  let at = 0;
  for (const [name, bytes] of entries) {
    const file = Buffer.from(name);
    const data = zlib.deflateRawSync(bytes);
    // the fields a file's header and its entry in the directory share, from the version needed to the extra's length
    const shared = Buffer.alloc(26);
    shared.writeUInt16LE(20, 0);
    shared.writeUInt16LE(UTF8, 2);
    shared.writeUInt16LE(8, 4);
    shared.writeUInt16LE(DATE, 8);
    shared.writeUInt32LE(zlib.crc32(bytes), 10);
    shared.writeUInt32LE(data.length, 14);
    shared.writeUInt32LE(bytes.length, 18);
    shared.writeUInt16LE(file.length, 22);
    parts.push(Buffer.from('PK\x03\x04', 'latin1'), shared, file, data);
    const rest = Buffer.alloc(14); // no comment, disk 0, no attributes, and where the file's header is
    rest.writeUInt32LE(at, 10);
    directory.push(Buffer.from('PK\x01\x02\x14\x00', 'latin1'), shared, rest, file);
    at += 4 + shared.length + file.length + data.length;
  }
  const listed = Buffer.concat(directory);
  const end = Buffer.alloc(22);
  end.write('PK\x05\x06', 0, 'latin1');
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(listed.length, 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...parts, listed, end]);
}

/** every file under `folder`, by path from it with `/` */
function filesOf(folder) {
  return fs
    .readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile())
    .map((e) => path.relative(folder, path.join(e.parentPath, e.name)).split(path.sep).join('/'))
    .sort();
}

/** the packages the extension runs with, as the lockfile lists them */
function packagesOf(folder) {
  const { packages } = JSON.parse(fs.readFileSync(path.join(folder, 'package-lock.json'), 'utf8'));
  return Object.keys(packages).filter((at) => at && !packages[at].dev);
}

function manifest(pkg) {
  return `<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
  <Metadata>
    <Identity Language="en-US" Id="${xml(pkg.name)}" Version="${xml(pkg.version)}" Publisher="${xml(pkg.publisher)}"/>
    <DisplayName>${xml(pkg.displayName)}</DisplayName>
    <Description xml:space="preserve">${xml(pkg.description)}</Description>
    <Properties>
      <Property Id="Microsoft.VisualStudio.Code.Engine" Value="${xml(pkg.engines.vscode)}"/>
    </Properties>
  </Metadata>
  <Installation>
    <InstallationTarget Id="Microsoft.VisualStudio.Code"/>
  </Installation>
  <Dependencies/>
  <Assets>
    <Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true"/>
    <Asset Type="Microsoft.VisualStudio.Services.Content.Details" Path="extension/README.md" Addressable="true"/>
  </Assets>
</PackageManifest>
`;
}

/** the content type of each extension of a name in the package; a file with none is named itself */
function contentTypes(names) {
  const known = { json: 'application/json', js: 'application/javascript', md: 'text/markdown', vsixmanifest: 'text/xml' };
  const types = new Set();
  for (const name of names) {
    const ext = path.posix.extname(name).slice(1);
    types.add(
      ext
        ? `<Default Extension="${xml(ext)}" ContentType="${known[ext] ?? 'application/octet-stream'}"/>`
        : `<Override PartName="/${xml(name)}" ContentType="application/octet-stream"/>`,
    );
  }
  return `<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">${[...types].sort().join('')}</Types>
`;
}

/** the package's files, `[name, bytes]`, and its version */
function contents(folder = __dirname) {
  const { version } = JSON.parse(fs.readFileSync(path.join(folder, '../../package.json'), 'utf8'));
  const pkg = { ...JSON.parse(fs.readFileSync(path.join(folder, 'package.json'), 'utf8')), version };
  const files = [...FILES];
  for (const at of packagesOf(folder)) {
    if (!fs.existsSync(path.join(folder, at))) throw new Error(`${at} is not installed: run npm ci in ${folder}`);
    // a package inside another's node_modules is in the lockfile itself
    for (const f of filesOf(path.join(folder, at))) if (!f.startsWith('node_modules/')) files.push(`${at}/${f}`);
  }
  const entries = [
    ['extension.vsixmanifest', Buffer.from(manifest(pkg))],
    ['extension/package.json', Buffer.from(`${JSON.stringify(pkg, null, 2)}\n`)],
    ...files.map((f) => [`extension/${f}`, fs.readFileSync(path.join(folder, f))]),
  ];
  return { version, entries: [['[Content_Types].xml', Buffer.from(contentTypes(entries.map(([n]) => n)))], ...entries] };
}

if (require.main === module) {
  const { version, entries } = contents();
  const out = path.resolve(process.argv[2] ?? path.join(__dirname, `delurio-dev-${version}.vsix`));
  fs.writeFileSync(out, zip(entries));
  console.log(out);
}

module.exports = { FILES, contents, zip };
